//! Resolve links against the original paths, then check the new spelling
//! against the complete destination index. Preserve untouched source bytes.
use super::{Index, decode, encode, metadata_end, relative_to_source, stem};
use crate::{Changes, Kind};
use obim_core::{
    Edit, Revision, Session, Snapshot,
    markdown::{Markdown, PdfReference},
};
use pulldown_cmark::Parser;
use ropey::Rope;
use std::{borrow::Cow, collections::HashMap, io, ops::Range, path::Path, sync::Arc};

/// The saved version and current buffer can have different references.
pub struct OpenNote<'a> {
    pub saved: &'a Rope,
    pub snapshot: &'a Snapshot,
    pub read_only: bool,
}

#[derive(Debug)]
pub struct ActiveUpdate {
    pub revision: Revision,
    pub saved: Rope,
    pub edits: Vec<Edit>,
}

/// Publish only the stored text to disk. Apply live edits through the
/// original revision so unsaved changes and their undo history stay local.
pub struct Repair {
    pub stored: Option<String>,
    pub live: Option<ActiveUpdate>,
}

/// Run the same format-specific planner against the saved and live sources.
/// If the file changed on disk or is read-only, abort before publishing any
/// part of a move that would need to alter that file.
pub fn plan_repair(
    previous: &str,
    open: Option<OpenNote<'_>>,
    edits_for: impl Fn(&str) -> Vec<Edit>,
) -> io::Result<Repair> {
    let edits = edits_for(previous);
    let content = apply(previous, &edits)?;
    let stored_changed = !edits.is_empty();
    let mut live = None;
    if let Some(active) = open {
        let buffer = active.snapshot.text();
        let live_edits = if buffer == active.saved && active.saved == previous {
            edits
        } else {
            let text = buffer.to_string();
            let edits = edits_for(&text);
            validate(&text, &edits)?;
            edits
        };
        if stored_changed || !live_edits.is_empty() {
            if active.read_only {
                return Err(io::Error::other(
                    "The open note is read only and needs link updates.",
                ));
            }
            if active.saved != previous {
                return Err(io::Error::other(
                    "The open note changed on disk. Save a separate copy or reopen it before moving files.",
                ));
            }
            live = Some(ActiveUpdate {
                revision: active.snapshot.revision,
                saved: Rope::from_str(&content),
                edits: live_edits,
            });
        }
    }
    Ok(Repair {
        stored: stored_changed.then(|| content.into_owned()),
        live,
    })
}

fn validate(text: &str, edits: &[Edit]) -> io::Result<()> {
    let mut end = 0;
    for edit in edits {
        let range = edit.range.start.0..edit.range.end.0;
        if range.start < end || text.get(range.clone()).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid workspace link edits.",
            ));
        }
        end = range.end;
    }
    Ok(())
}

fn apply<'a>(text: &'a str, edits: &[Edit]) -> io::Result<Cow<'a, str>> {
    validate(text, edits)?;
    if edits.is_empty() {
        return Ok(Cow::Borrowed(text));
    }
    let mut result = String::with_capacity(text.len());
    let mut start = 0;
    for edit in edits {
        result.push_str(&text[start..edit.range.start.0]);
        result.push_str(&edit.insert);
        start = edit.range.end.0;
    }
    result.push_str(&text[start..]);
    Ok(Cow::Owned(result))
}

struct Target<'a> {
    syntax: Range<usize>,
    range: Range<usize>,
    value: &'a str,
    wiki: bool,
    image: bool,
    angled: bool,
}

/// Both indexes include unchanged paths, since moving a third file can
/// create a new collision for a link whose source and target did not move.
pub struct MovePlan {
    files: HashMap<Arc<Path>, Arc<Path>>,
    before: Index,
    after: Index,
}

impl Index {
    /// Build a complete before/after mapping for a rename or move.
    /// Reject removed entries and collisions, which cannot be repaired.
    pub fn plan_moves(self, changes: &Changes) -> io::Result<MovePlan> {
        let mut after = Index::default();
        let mut files = HashMap::with_capacity(self.files.len());
        for from in &self.files {
            let to = changes
                .map(from)
                .ok_or_else(|| io::Error::other("A moved file is missing."))?;
            if !after.insert(to.clone()) {
                return Err(io::Error::other("Invalid or duplicate file destination."));
            }
            files.insert(from.clone(), to);
        }
        Ok(MovePlan {
            files,
            before: self,
            after,
        })
    }
}

impl MovePlan {
    /// Supply the same path mapping to other formats, such as JSON Canvas.
    pub fn destinations(&self) -> &HashMap<Arc<Path>, Arc<Path>> {
        &self.files
    }

    /// An unsaved, untitled note can refer to root PDF passages but
    /// does not yet have a directory of its own.
    pub fn draft_edits(&self, text: &str) -> Vec<Edit> {
        self.markdown_edits(Path::new(""), text)
    }

    fn wiki(&self, raw: &str) -> Option<(String, &Path)> {
        let named = self.before.wiki(raw)?;
        let [from] = named.matches else { return None };
        let to = self.files.get(from)?.as_ref();
        if from.as_ref() == to && self.after.wiki_reaches(raw, to) {
            return None;
        }
        let unique = self.after.short.get(&stem(to))?.len() == 1;
        let mut dest = if named.qualified || !unique {
            to.with_extension("").to_str()?.to_owned()
        } else {
            to.file_stem()?.to_str()?.to_owned()
        };
        // Wiki names resolve from the root, but the Markdown parser strips
        // leading slashes. Keep a directory component for a root duplicate.
        if !unique && !dest.contains('/') {
            dest.insert_str(0, "./");
        }
        if let Some(extension) = named.extension {
            dest.push('.');
            dest.push_str(&extension);
        }
        Some((dest, to))
    }

    fn destination(
        &self,
        source: &Path,
        name: &str,
        pdf: bool,
        target: &Target<'_>,
    ) -> Option<String> {
        let (image, wiki) = (target.image, target.wiki);
        let (before, relative_to_note) = self.before.file(source, name, pdf, image, wiki)?;
        let after = self.files.get(before)?.as_ref();
        let source_after = self.files.get(source).map_or(source, Arc::as_ref);
        // A third file can take precedence over a previously working link
        // even when neither the source nor its target moved.
        let reaches = |name| {
            self.after
                .file(source_after, name, pdf, image, wiki)
                .is_some_and(|(path, _)| path == after)
        };
        if before == after && source_after == source && reaches(name) {
            return None;
        }
        // Check the emitted spelling. A literal "%20" in a different
        // filename wins over the decoded space when the editor opens it.
        let spell = |path: &str| {
            if !wiki && (!target.angled || pdf || path.contains(['<', '>', '#'])) {
                encode(path)
            } else {
                path.to_owned()
            }
        };
        let mut dest = if name.starts_with('/') {
            format!("/{}", spell(after.to_str()?))
        } else if relative_to_note {
            spell(relative_to_source(source_after, after).to_str()?)
        } else {
            spell(after.to_str()?)
        };
        if relative_to_note
            && !dest.starts_with("../")
            && (name.starts_with("./") || (pdf && name.starts_with("../")) || !reaches(&dest))
        {
            dest.insert_str(0, "./");
        } else if !relative_to_note && !reaches(&dest) {
            if image {
                // A new sibling can shadow a root image. Relative image paths
                // work in both Markdown and wiki embeds.
                dest = spell(relative_to_source(source_after, after).to_str()?);
            } else if !dest.starts_with('/') && !pdf {
                dest.insert(0, '/');
            }
        }
        Some(dest)
    }

    fn edit(&self, source: &Path, text: &str, t: Target<'_>) -> Option<Edit> {
        let literal = &text[t.range.clone()];
        let raw = literal.trim_end();
        // Wiki PDF references retain literal percent sequences. Other links
        // use the parsed spelling, including wiki slash normalization.
        let value = if t.wiki && PdfReference::is_reference(t.value) {
            raw
        } else {
            t.value
        };
        let (target, fragment) = raw
            .split_once('#')
            .map_or((raw, ""), |(path, _)| (path, &raw[path.len()..]));
        if target.is_empty() {
            return None;
        }
        let name = value.split_once('#').map_or(value, |(name, _)| name);
        let pdf = Kind::file(Path::new(decode(name).as_ref())) == Kind::Pdf;
        let reference = pdf && PdfReference::is_reference(value);
        if source.as_os_str().is_empty() && (!reference || t.image) {
            return None;
        }
        let wiki_note = t.wiki && !t.image && !reference;
        if pdf && !wiki_note {
            if t.wiki && t.image {
                return None;
            }
            if !fragment.is_empty() {
                let params = t.value.split_once('#')?.1;
                // Obsolete/malformed PDF destinations must not turn into note links.
                let current = format!("file.pdf#{params}");
                if !reference || PdfReference::parse(&current).is_none() {
                    return None;
                }
            }
        }
        let (mut result, note_path) = if wiki_note {
            let (name, path) = self.wiki(name)?;
            (name, Some(path))
        } else {
            (self.destination(source, name, pdf, &t)?, None)
        };
        // The entire default quote link is reproducible. Refresh its
        // folder-qualified label too, but leave any human alias, alternative
        // syntax or hand-written parameter order intact.
        if reference
            && !t.image
            && !fragment.is_empty()
            && let Some(original) = if t.wiki {
                PdfReference::wiki_uri(raw).and_then(|uri| PdfReference::parse(&uri))
            } else {
                PdfReference::parse(value)
            }
            && let Some(focus) = original.focus.as_ref().filter(|f| f.is_quote())
            && PdfReference::passage_link(&original.path, original.page, Some(focus))
                .is_some_and(|link| link == text[t.syntax.clone()])
            && let Some(path) = self.files.get(Path::new(&original.path))
            && let Some(link) =
                PdfReference::passage_link(path.to_str()?, original.page, Some(focus))
        {
            return Some(Edit::new(t.syntax, link));
        }
        // Even a qualified wiki name can be ambiguous when .md and
        // .markdown coexist in one directory. Keep the exact file extension
        // in a Markdown link in that case, just as for reserved characters.
        if t.wiki
            && (result.contains(['#', '|', '[', ']', '^'])
                || (reference
                    && (result.contains('?')
                        || PdfReference::wiki_uri(&format!("{result}{fragment}")).is_none()))
                || note_path.is_some_and(|path| !self.after.wiki_reaches(&result, path)))
        {
            let inner = &text[t.syntax.start..t.syntax.end - 2];
            let label = inner.split_once('|').map_or(raw, |(_, alias)| alias);
            let mut escaped = String::new();
            for c in label.chars() {
                if c.is_ascii_punctuation() && !"./-".contains(c) {
                    escaped.push('\\');
                }
                escaped.push(c);
            }
            if let Some(path) = note_path {
                // A short wikilink can identify a nested note. Use the actual
                // resolved path and extension when switching to Markdown.
                result = path.to_str()?.to_owned();
            }
            let prefix = if t.image { "!" } else { "" };
            return Some(Edit::new(
                t.syntax,
                format!("{prefix}[{escaped}]({}{fragment})", encode(&result)),
            ));
        }
        if result == target {
            return None;
        }
        Some(Edit::new(
            t.range.start..t.range.start + target.len(),
            result,
        ))
    }

    /// Plan edits in the original UTF-8 coordinates of a Markdown note.
    /// The source is its path before the move. An empty path denotes a draft.
    pub fn markdown_edits(&self, source: &Path, text: &str) -> Vec<Edit> {
        if !text.contains('[') {
            return Vec::new();
        }
        let session = Session::new("links".into(), text);
        let doc = Markdown::parse(&session.snapshot());
        let body = metadata_end(text);
        let mut targets = (0..doc.spans.len())
            .filter_map(|i| doc.resource_target(i, &[]))
            .filter(|t| t.closed && t.syntax.start >= body)
            .map(|t| Target {
                syntax: t.syntax,
                range: t.range,
                value: t.destination,
                wiki: t.wiki,
                image: t.image,
                angled: t.angled,
            })
            .collect::<Vec<_>>();
        let mut edits = Vec::new();
        // Definitions have a separate source span in CommonMark. A reference's
        // visible label is never the place to edit its destination.
        let parser = Parser::new(&text[body..]);
        for (_, def) in parser.reference_definitions().iter() {
            let span = body + def.span.start..body + def.span.end;
            let Some((_, tail)) = text[span.clone()].split_once("]:") else {
                continue;
            };
            let raw = tail.trim_start();
            let angled = raw.starts_with('<');
            let start = span.end - raw.len() + usize::from(angled);
            let mut end = start;
            let mut escape = false;
            for c in text[start..span.end].chars() {
                if !escape && (if angled { c == '>' } else { c.is_whitespace() }) {
                    break;
                }
                end += c.len_utf8();
                escape = !escape && c == '\\';
            }
            if start < end {
                targets.push(Target {
                    syntax: span,
                    range: start..end,
                    value: &def.dest,
                    wiki: false,
                    image: false,
                    angled,
                });
            }
        }
        targets.sort_by_key(|t| (t.syntax.start, std::cmp::Reverse(t.syntax.end)));
        let mut parent = None;
        for t in targets {
            if let Some((end, wiki)) = parent
                && t.syntax.start < end
                && (wiki || t.wiki)
            {
                continue;
            }
            parent = Some((t.syntax.end, t.wiki));
            if let Some(edit) = self.edit(source, text, t) {
                edits.push(edit);
            }
        }
        edits.sort_by_key(|e| e.range.start.0);
        let mut end = 0;
        edits.retain(|edit| {
            if edit.range.start.0 < end {
                return false;
            }
            end = edit.range.end.0;
            true
        });
        edits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rewrite(text: &str, pairs: &[(&str, &str)]) -> String {
        let mut index = Index::default();
        let mut changes = Changes::default();
        for (old, new) in pairs {
            index.insert(Path::new(old).into());
            changes.record_move(old.into(), new.into());
        }
        let catalog = index.plan_moves(&changes).unwrap();
        let edits = catalog.markdown_edits(Path::new("Notes/source.md"), text);
        apply(text, &edits).unwrap().into_owned()
    }
    const NOTES: &[(&str, &str)] = &[
        ("Old/Principles of Diffusion Models.md", "New/Diffusion.md"),
        ("Notes/source.md", "Notes/source.md"),
        ("Other.md", "Other.md"),
    ];

    #[test]
    fn short_qualified_aliased_and_ambiguous_wiki_names() {
        assert_eq!(
            rewrite(
                "[[Principles of Diffusion Models]] [[Old/Principles of Diffusion Models#Training|My label]] [[ Principles of Diffusion Models.md ]]",
                NOTES
            ),
            "[[Diffusion]] [[New/Diffusion#Training|My label]] [[ Diffusion.md ]]"
        );
        assert_eq!(
            rewrite(
                "[[Same]] [[A/Same]]",
                &[("A/Same.md", "A/New.md"), ("B/Same.md", "B/Same.md")]
            ),
            "[[Same]] [[A/New]]"
        );
        assert_eq!(
            rewrite(
                "[[A]] [[B]]",
                &[("First/A.md", "First/B.md"), ("Second/B.md", "Second/B.md")]
            ),
            "[[First/B]] [[Second/B]]"
        );
        assert_eq!(
            rewrite("[[Same]] [[A/Same]]", &[("A/Same.md", "B/Same.md")]),
            "[[Same]] [[B/Same]]"
        );
    }

    #[test]
    fn new_collisions_preserve_both_moved_and_stationary_wiki_targets() {
        let cases = [
            ("Old.md", "light.md"),
            ("Notes/light.markdown", "Notes/light.markdown"),
        ];
        assert_eq!(
            rewrite(
                "[[Old.md#Heading|Root]] [[light|Local]] [[Notes/light]]",
                &cases
            ),
            "[[./light.md#Heading|Root]] [[Notes/light|Local]] [[Notes/light]]"
        );

        // The resolver ignores the extension on wikilinks. Even a directory
        // prefix cannot distinguish these two notes after the rename.
        let cases = [
            ("Notes/Old.md", "Notes/light.md"),
            ("Notes/light.markdown", "Notes/light.markdown"),
        ];
        assert_eq!(
            rewrite("[[Old#Section|First]] [[Notes/light|Second]]", &cases),
            "[First](Notes/light.md#Section) [Second](Notes/light.markdown)"
        );
    }

    #[test]
    fn newly_shadowed_file_references_use_the_original_target_and_keep_other_spelling() {
        let cases = [
            ("Notes/source.md", "Notes/source.md"),
            ("Notes/A.md", "Notes/A.md"),
            ("Other.md", "A.md"),
            ("chart.png", "chart.png"),
            ("photo.png", "Notes/chart.png"),
            ("Notes/safe note.md", "Notes/safe note.md"),
        ];
        let source = "[A](A.md#part \"Title\") ![Chart](chart.png) ![[chart.png|320]] [Safe](<safe note.md>)\n\n[ref]: A.md";
        let expected = "[A](./A.md#part \"Title\") ![Chart](../chart.png) ![[../chart.png|320]] [Safe](<safe note.md>)\n\n[ref]: ./A.md";
        assert_eq!(rewrite(source, &cases), expected);
    }

    #[test]
    fn collision_checks_use_the_spelling_seen_by_the_opener() {
        let cases = [
            ("Notes/source.md", "Notes/source.md"),
            ("Notes/A B.md", "Notes/A B.md"),
            ("Other.md", "A%20B.md"),
            ("Root.md", "Root.md"),
            ("Nested/Old.md", "Nested/Root.md"),
        ];
        assert_eq!(
            rewrite("[A](A%20B.md#top) [[/Root|B]]", &cases),
            "[A](./A%20B.md#top) [[./Root|B]]",
        );
    }

    #[test]
    fn code_metadata_comments_escapes_and_labels_are_inert() {
        let text = "\u{feff}---\r\nexample: '[[A]]'\r\n...\r\n`[[A]]`\r\n\r\n```md\r\n[[A]]\r\n```\r\n\r\n    [[A]]\r\n\r\n<!-- [[A]] -->\r\n\\[[A]] [[Missing]] [[[A]]](https://example.com) [[B|[other](A.md)]]";
        assert_eq!(rewrite(text, &[("A.md", "B.md")]), text);
    }

    #[test]
    fn definitions_titles_fragments_and_relative_paths() {
        let text = "[Read](../Old/Principles%20of%20Diffusion%20Models.md#Training \"Title\")\n[Root](/Old/Principles%20of%20Diffusion%20Models.md)\n[Angle](<../Old/Principles of Diffusion Models.md>)\n\n[ref]: ../Old/Principles%20of%20Diffusion%20Models.md\n[Web](https://example.com/Other.md)";
        assert_eq!(
            rewrite(text, NOTES),
            "[Read](../New/Diffusion.md#Training \"Title\")\n[Root](/New/Diffusion.md)\n[Angle](<../New/Diffusion.md>)\n\n[ref]: ../New/Diffusion.md\n[Web](https://example.com/Other.md)"
        );
        assert_eq!(
            rewrite(
                "[Other](../Other.md) [[Other]] ![test](./image.png)",
                &[
                    ("Notes/source.md", "Archive/Deep/source.md"),
                    ("Other.md", "Other.md"),
                    ("Notes/image.png", "Notes/image.png")
                ]
            ),
            "[Other](../../Other.md) [[Other]] ![test](../../Notes/image.png)"
        );
    }

    #[test]
    fn pdf_literal_wiki_names_versus_encoded_markdown_and_legacy_links() {
        let cases = [
            (
                "Papers/My%20Paper – 測試.pdf",
                "Archive/Final%20 – 結果.pdf",
            ),
            ("Papers/My Paper – 測試.pdf", "Papers/My Paper – 測試.pdf"),
            ("Notes/Local paper.pdf", "Notes/Local paper.pdf"),
            ("Notes/source.md", "Deep/Notes/source.md"),
        ];
        let wiki = "[[  Papers/My%20Paper – 測試.pdf#page=2&annotation=123R  | Exact alias ]]\r\n[[./Local paper.pdf#page=1&selection=0,0,0,4|Local]]";
        assert_eq!(
            rewrite(wiki, &cases),
            "[[  Archive/Final%20 – 結果.pdf#page=2&annotation=123R  | Exact alias ]]\r\n[[../../Notes/Local paper.pdf#page=1&selection=0,0,0,4|Local]]"
        );
        let text = "[[Paper.pdf#page=1&comment=old-id|Obsolete]] [[Paper.pdf#page=1&color=red]] [[Paper.pdf#Heading]] [[Paper.pdf]]";
        assert_eq!(
            rewrite(
                text,
                &[("Paper.pdf", "New.pdf"), ("Paper.pdf.md", "Other.md")]
            ),
            "[[Paper.pdf#page=1&comment=old-id|Obsolete]] [[Paper.pdf#page=1&color=red]] [[Other#Heading]] [[Other]]"
        );
        assert_eq!(
            rewrite(
                "[A](My%20Paper.pdf) [[My%20Paper.pdf#page=4|B]]",
                &[("My Paper.pdf", "B.pdf"), ("My%20Paper.pdf", "New.pdf")]
            ),
            "[A](B.pdf) [[New.pdf#page=4|B]]"
        );
    }

    #[test]
    fn pdf_passages_keep_alias_and_raw_parameter_separator() {
        let text = "[Passage](../Papers/Old%20Report.pdf#page=12&selection=3,2,8,10 \"Original title\")\n[Angle](<../Papers/Old%20Report.pdf#page=1&amp;annotation=123R>)\n\n[clip]: ../Papers/Old%20Report.pdf#page=12&selection=3,2,8,10";
        assert_eq!(
            rewrite(text, &[("Papers/Old Report.pdf", "Archive/Final (1).pdf")]),
            "[Passage](../Archive/Final%20%281%29.pdf#page=12&selection=3,2,8,10 \"Original title\")\n[Angle](<../Archive/Final%20%281%29.pdf#page=1&amp;annotation=123R>)\n\n[clip]: ../Archive/Final%20%281%29.pdf#page=12&selection=3,2,8,10"
        );
        assert_eq!(
            rewrite(
                "[[Paper.pdf#page=1&annotation=123R|Passage]]",
                &[("Paper.pdf", "Archive/Hash#paper.pdf")]
            ),
            "[Passage](Archive/Hash%23paper.pdf#page=1&annotation=123R)"
        );
    }

    #[test]
    fn short_wiki_names_become_unambiguous_markdown_for_reserved_names() {
        let cases = [
            ("Notes/source.md", "Notes/source.md"),
            ("Papers/Old.markdown", "Archive/Final#1.markdown"),
            ("Final#1.png", "Final#1.png"),
        ];
        assert_eq!(
            rewrite("[[Old#Section|My title]]", &cases),
            "[My title](Archive/Final%231.markdown#Section)"
        );
        assert_eq!(
            rewrite("[[Old]]", &cases),
            "[Old](Archive/Final%231.markdown)"
        );
    }

    #[test]
    fn pdf_relative_links_remain_relative_if_the_source_moves_beside_them() {
        let cases = [
            ("Notes/source.md", "Papers/source.md"),
            ("Papers/Paper.pdf", "Papers/Paper.pdf"),
            ("Paper.pdf", "Another.pdf"),
        ];
        assert_eq!(
            rewrite(
                "[A](../Papers/Paper.pdf#page=1) [B](Paper.pdf) [[../Papers/Paper.pdf#page=2|C]]",
                &cases
            ),
            "[A](./Paper.pdf#page=1) [B](Another.pdf) [[./Paper.pdf#page=2|C]]"
        );
    }

    #[test]
    fn wiki_aliases_do_not_create_nested_move_edits() {
        let cases = [
            (
                "Papers/My `draft` <final>.pdf",
                "Archive/New `draft` <final>.pdf",
            ),
            ("Other.pdf", "Renamed.pdf"),
        ];
        let alias = "*Literal* <tag> `code` [other](Other.pdf#page=1&annotation=456R)";
        assert_eq!(
            rewrite(
                &format!("[[Papers/My `draft` <final>.pdf#page=2&annotation=123R|{alias}]]"),
                &cases
            ),
            format!("[[Archive/New `draft` <final>.pdf#page=2&annotation=123R|{alias}]]")
        );
    }
}
