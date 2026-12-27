//! Resolve against the pre-move namespace, then emit a minimal set of edits in
//! source byte coordinates. Never serialize Markdown or update plain text matches.
use super::{
    Folder, Kind, NoteKey,
    operations::{Active, ActiveUpdate, Changes},
    replace::Replacement,
};
use obim_native_editor::surface::{FolderMatch, FolderResources};
use obim_native_editor::{
    Edit, Session,
    markdown::{Markdown, PdfReference},
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use pulldown_cmark::Parser;
use ropey::Rope;
use std::sync::Arc;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    io,
    ops::Range,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub(super) struct Batch {
    pub notes: Vec<Replacement>,
    pub active: HashMap<NoteKey, ActiveUpdate>,
}

pub(super) fn prepare(
    root: &Folder,
    changes: &Changes,
    active: impl IntoIterator<Item = Active>,
) -> io::Result<Batch> {
    let active: HashMap<_, _> = active.into_iter().map(|a| (a.key.clone(), a)).collect();
    let mut catalog = Catalog::default();
    let mut notes = Vec::new();
    root.walk(|item| {
        if item.kind != Kind::Folder {
            if matches!(item.kind, Kind::Note | Kind::Canvas) {
                notes.push(item.path.clone());
            }
            catalog.insert(&item.path, changes.moved(&item.path));
        }
        true
    })?;
    notes.sort_unstable();
    let mut batch = Batch {
        notes: Vec::new(),
        active: HashMap::new(),
    };
    for path in notes {
        let file = root.regular(&path)?;
        if Kind::file(&path) == Kind::Canvas
            && file.metadata()?.len() > crate::standalone::media::TEXT_LIMIT
        {
            continue;
        }
        let inode = file.metadata()?.ino();
        let data = io::read_to_string(file);
        let previous = match data {
            Ok(text) if !text.contains('\0') => text,
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => continue,
            Err(e) => return Err(e),
        };
        let edits = catalog.edits(&path, &previous);
        let to = changes.moved(&path);
        let content = apply(&previous, &edits);
        if let Some(active) = active.get(&NoteKey::File(path.clone())) {
            let buffer = active.snapshot.text();
            let live_edits = if buffer == &active.saved && active.saved == previous.as_str() {
                edits.clone()
            } else {
                catalog.edits(&path, &buffer.to_string())
            };
            if !edits.is_empty() || !live_edits.is_empty() {
                if active.read_only {
                    return Err(io::Error::other(
                        "The open note is read only and needs link updates.",
                    ));
                }
                if active.saved != previous.as_str() {
                    return Err(io::Error::other(
                        "The open note changed on disk. Save a separate copy or reopen it before moving files.",
                    ));
                }
                batch.active.insert(
                    active.key.clone(),
                    ActiveUpdate {
                        revision: active.snapshot.revision,
                        saved: Rope::from_str(&content),
                        edits: live_edits,
                    },
                );
            }
        }
        if !edits.is_empty() {
            batch.notes.push(Replacement {
                from: path.to_path_buf(),
                to,
                inode,
                content: content.into_owned(),
                previous,
            });
        }
    }
    // A draft has only a workspace root. Use no real filename as its
    // location, and limit repairs to resources that resolve in this scope.
    for (key, draft) in active {
        if matches!(key, NoteKey::Draft(_)) && !draft.read_only {
            let text = draft.snapshot.text().to_string();
            let edits = catalog.edits(Path::new("."), &text);
            if !edits.is_empty() {
                batch.active.insert(
                    key,
                    ActiveUpdate {
                        revision: draft.snapshot.revision,
                        saved: draft.saved,
                        edits,
                    },
                );
            }
        }
    }
    for note in &batch.notes {
        note.check(root)?;
    }
    Ok(batch)
}

fn apply<'a>(text: &'a str, edits: &[Edit]) -> Cow<'a, str> {
    if edits.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut result = String::with_capacity(text.len());
    let mut start = 0;
    for edit in edits {
        result.push_str(&text[start..edit.range.start.0]);
        result.push_str(&edit.insert);
        start = edit.range.end.0;
    }
    result.push_str(&text[start..]);
    Cow::Owned(result)
}

#[derive(Default)]
struct Catalog {
    files: HashMap<Arc<Path>, Arc<Path>>,
    before: Names,
    after: Names,
}

pub(super) fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

fn normalized(base: &Path, path: &str) -> Option<PathBuf> {
    let mut result = base.to_owned();
    for piece in path.split(['/', '\\']) {
        match piece {
            "" | "." => (),
            ".." if !result.pop() => return None,
            ".." => (),
            _ => result.push(piece),
        }
    }
    Some(result)
}

fn relative(source: &Path, target: &Path) -> PathBuf {
    let from = source.parent().unwrap_or(Path::new(""));
    let common = from
        .iter()
        .zip(target.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let mut result = PathBuf::new();
    for _ in from.iter().skip(common) {
        result.push("..");
    }
    result.extend(target.iter().skip(common));
    result
}

fn decode(name: &str) -> Cow<'_, str> {
    percent_decode_str(name)
        .decode_utf8()
        .unwrap_or(Cow::Borrowed(name))
}

const URI: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'~')
    .remove(b'_')
    .remove(b'/');
pub(super) fn encode(path: &str) -> String {
    utf8_percent_encode(path, URI).to_string()
}

fn metadata_end(text: &str) -> usize {
    let Some((first, rest)) = text.split_once('\n') else {
        return 0;
    };
    if first.trim_start_matches('\u{feff}').trim_end() != "---" {
        return 0;
    }
    let mut end = text.len() - rest.len();
    for line in rest.split_inclusive('\n') {
        end += line.len();
        if matches!(line.trim_end(), "---" | "...") {
            return end;
        }
    }
    0
}

struct Target<'a> {
    syntax: Range<usize>,
    range: Range<usize>,
    value: &'a str,
    wiki: bool,
    image: bool,
    angled: bool,
}

/// The editor and the move planner use the same pre-edit namespace. Retain
/// actual paths rather than synthesizing spellings from the user's query.
#[derive(Default)]
struct Names {
    files: HashSet<Arc<Path>>,
    short: HashMap<String, Vec<Arc<Path>>>,
    full: HashMap<PathBuf, Vec<Arc<Path>>>,
}

struct Named<'a> {
    matches: &'a [Arc<Path>],
    qualified: bool,
    extension: Option<String>,
}

impl Names {
    fn insert(&mut self, path: Arc<Path>) {
        if Kind::file(&path) == Kind::Note {
            self.short
                .entry(stem(&path))
                .or_default()
                .push(path.clone());
            self.full
                .entry(path.with_extension(""))
                .or_default()
                .push(path.clone());
        }
        self.files.insert(path);
    }

    fn wiki(&self, raw: &str) -> Option<Named<'_>> {
        for name in [Cow::Borrowed(raw), decode(raw)] {
            let path = Path::new(&*name);
            let note = Kind::file(path) == Kind::Note;
            let name = if note {
                path.with_extension("")
            } else {
                path.to_owned()
            };
            let qualified = raw.contains('/') || name.components().count() > 1;
            let found = if qualified {
                self.full.get(&normalized(Path::new(""), name.to_str()?)?)
            } else {
                self.short.get(&name.to_str()?.to_lowercase())
            };
            if let Some(matches) = found {
                let extension = if note {
                    Some(path.extension()?.to_str()?.to_owned())
                } else {
                    None
                };
                return Some(Named {
                    matches,
                    qualified,
                    extension,
                });
            }
        }
        None
    }

    fn wiki_reaches(&self, raw: &str, target: &Path) -> bool {
        matches!(self.wiki(raw).map(|named| named.matches), Some([one]) if one.as_ref() == target)
    }

    /// The boolean indicates a note-relative path. Bare PDF links use the
    /// chosen root. Images prefer a sibling of the current note.
    fn file(
        &self,
        source: &Path,
        name: &str,
        pdf: bool,
        image: bool,
        wiki: bool,
    ) -> Option<(&Path, bool)> {
        if name.is_empty() || name.contains(':') || name.starts_with("//") {
            return None;
        }
        let rooted = name.starts_with('/');
        let explicit = name.starts_with("./") || name.starts_with("../");
        let parent = source.parent()?;
        if pdf {
            let path = if wiki {
                // Source wiki spans contain literal filenames, including
                // percent signs. Their projected URI is already encoded.
                PdfReference::wiki_uri(&format!("{name}#page=1"))?;
                Cow::Borrowed(name)
            } else {
                Cow::Owned(PdfReference::workspace_path(name)?)
            };
            let base = if explicit { parent } else { Path::new("") };
            let path = normalized(base, &path)?;
            return self
                .files
                .get(path.as_path())
                .map(|file| (file.as_ref(), explicit));
        }
        let decoded = decode(name);
        let first = name;
        let second = (decoded != name).then_some(decoded.as_ref());
        for option in std::iter::once(first).chain(second) {
            // Decoding an escaped slash or parent component must not change
            // the folder boundary selected by the literal spelling.
            if option != name
                && (option.matches('/').count() != name.matches('/').count()
                    || option.contains('\\')
                    || name
                        .split('/')
                        .zip(option.split('/'))
                        .any(|(before, after)| before != after && matches!(after, "." | "..")))
            {
                continue;
            }
            let root = normalized(Path::new(""), option);
            let local = normalized(parent, option);
            let candidates = if rooted {
                [(root, false), (None, false), (None, false)]
            } else if explicit {
                [(local, true), (None, false), (None, false)]
            } else if image {
                let attachment = (wiki && !option.contains('/'))
                    .then(|| parent.join("attachments").join(option));
                [(local, true), (attachment, true), (root, false)]
            } else {
                [(root, false), (local, true), (None, false)]
            };
            for (candidate, relative_to_note) in candidates {
                if let Some(path) = candidate
                    && let Some(file) = self.files.get(path.as_path())
                {
                    return Some((file, relative_to_note));
                }
            }
        }
        None
    }
}

/// A passage needs a fragment and a second parameter. Parameter names
/// can be percent-encoded, so a literal search for "page" can miss one.
pub(in crate::standalone::explorer) fn may_have_pdf_mentions(text: &str) -> bool {
    text.contains('&') && text.contains('#')
}

pub(in crate::standalone::explorer) struct PdfMention<'a> {
    pub range: Range<usize>,
    pub reference: PdfReference,
    pub label: &'a str,
    pub heading: &'a str,
    pub line: usize,
}

/// Parse only complete, rendered passages. Use the same literal wiki
/// decoding and note-relative/rooted path rules as the workspace opener.
/// A single target suffices here. PDFs never match by stem or proximity.
pub(in crate::standalone::explorer) fn pdf_mentions(
    text: &str,
    source: &Path,
    pdf: Arc<Path>,
    mut record: impl FnMut(PdfMention<'_>) -> bool,
) {
    if !may_have_pdf_mentions(text) {
        return;
    }
    let mut names = Names::default();
    names.insert(pdf);
    rendered_links(text, |link| {
        if !PdfReference::is_reference(link.destination) {
            return true;
        }
        let Some((raw, _)) = link.destination.split_once('#') else {
            return true;
        };
        let Some((path, _)) = names.file(source, raw, true, false, false) else {
            return true;
        };
        let Some(mut reference) = PdfReference::parse_workspace(link.destination) else {
            return true;
        };
        if !matches!(
            reference.focus,
            Some(
                obim_native_editor::markdown::PdfFocus::Selection { .. }
                    | obim_native_editor::markdown::PdfFocus::Quote { .. }
                    | obim_native_editor::markdown::PdfFocus::Annotation(_)
            )
        ) {
            return true;
        }
        reference.path = path.to_string_lossy().into_owned();
        record(PdfMention {
            line: link.line,
            range: link.range,
            reference,
            heading: link.heading,
            label: link.label,
        })
    });
}

pub(in crate::standalone::explorer) struct Mention<'a> {
    pub definition: Option<Range<usize>>,
    pub range: Range<usize>,
    pub destination: &'a str,
    pub wiki: bool,
    pub label: &'a str,
    pub heading: &'a str,
    pub line: usize,
}

/// Visible occurrences share the editor's syntax, including table escaping
/// and code and comment exclusions. Aliases can themselves look like links.
/// As in the move planner, only the outer link owns that source range.
pub(in crate::standalone::explorer) fn rendered_links(
    text: &str,
    mut record: impl FnMut(Mention<'_>) -> bool,
) {
    rendered_resources(text, false, |_, link| record(link))
}

pub(super) fn rendered_resources(
    text: &str,
    include_images: bool,
    mut record: impl FnMut(&Markdown, Mention<'_>) -> bool,
) {
    use pulldown_cmark::{Event, LinkType, Options, Tag};

    if !text.contains('[') || !text.contains(']') {
        return;
    }
    let doc = Markdown::parse(&Session::new("references".into(), text).snapshot());
    let body = metadata_end(text);
    let mut collect = |range: Range<usize>,
                       destination: &str,
                       wiki: bool,
                       label: &str,
                       definition: Option<Range<usize>>| {
        let heading = doc
            .headings
            .partition_point(|h| h.syntax.start <= range.start)
            .checked_sub(1)
            .map_or("", |i| text[doc.headings[i].label.clone()].trim());
        record(
            &doc,
            Mention {
                definition,
                line: doc.line_at(range.start) + 1,
                range,
                destination,
                wiki,
                heading,
                label: label.trim(),
            },
        )
    };
    let mut links = (0..doc.spans.len())
        .filter_map(|id| {
            let target = doc.resource_target(id, &[])?;
            (target.closed && target.syntax.start >= body).then_some((id, target))
        })
        .collect::<Vec<_>>();
    links.sort_unstable_by_key(|(_, link)| (link.syntax.start, std::cmp::Reverse(link.syntax.end)));
    let mut end = 0;
    links.retain(|(_, link)| {
        if link.syntax.start < end {
            return false;
        }
        end = link.syntax.end;
        true
    });
    for (id, link) in &links {
        if (include_images || !link.image)
            && !collect(
                link.syntax.clone(),
                link.destination,
                link.wiki,
                &text[doc.spans[*id].content.clone()],
                None,
            )
        {
            return;
        }
    }
    // Reference-style links have separate definitions. Only select the
    // occurrence and never count a label inside another link a second time.
    if text[body..].contains("]:") {
        let options = Options::ENABLE_TABLES
            | Options::ENABLE_MATH
            | Options::ENABLE_GFM
            | Options::ENABLE_TASKLISTS;
        let mut events = Parser::new_ext(&text[body..], options).into_offset_iter();
        while let Some((event, span)) = events.next() {
            let (kind, dest_url, id) = match event {
                Event::Start(Tag::Link {
                    link_type,
                    dest_url,
                    id,
                    ..
                }) => (link_type, dest_url, id),
                Event::Start(Tag::Image {
                    link_type,
                    dest_url,
                    id,
                    ..
                }) if include_images => (link_type, dest_url, id),
                _ => continue,
            };
            if !matches!(
                kind,
                LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
            ) {
                continue;
            }
            let definition = events
                .reference_definitions()
                .get(id.as_ref())
                .map(|def| body + def.span.start..body + def.span.end);
            let range = body + span.start..body + span.end;
            let at = links.partition_point(|(_, link)| link.syntax.end <= range.start);
            if links
                .get(at)
                .is_some_and(|(_, link)| link.syntax.start < range.end)
            {
                continue;
            }
            let syntax = &text[range.clone()];
            let label = syntax
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .map_or("", |s| s.rsplit_once("][").map_or(s, |(label, _)| label));
            if !collect(range, &dest_url, false, label, definition) {
                return;
            }
        }
    }
}

struct FolderIndex {
    root: Arc<Folder>,
    names: Names,
}

impl Folder {
    pub(in crate::standalone::explorer) fn resources_from_paths(
        self: &Arc<Self>,
        paths: impl IntoIterator<Item = Arc<Path>>,
    ) -> Arc<dyn FolderResources> {
        let mut names = Names::default();
        for path in paths {
            if path.to_str().is_some() {
                names.insert(path);
            }
        }
        Arc::new(FolderIndex {
            root: self.clone(),
            names,
        })
    }

    pub fn resource_index(
        self: &Arc<Self>,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Arc<dyn FolderResources>> {
        let mut names = Names::default();
        self.walk(|item| {
            // Files can insert a reference to any regular file. Record its
            // name for link status without extending which formats can open.
            if item.kind != Kind::Folder && item.path.to_str().is_some() {
                names.insert(item.path);
            }
            !cancelled()
        })?;
        if cancelled() {
            return Err(super::invalid());
        }
        Ok(Arc::new(FolderIndex {
            root: self.clone(),
            names,
        }))
    }
}

impl FolderResources for FolderIndex {
    fn root(&self) -> &Path {
        &self.root.path
    }

    fn lookup(&self, source: &Path, name: &str, wiki: bool, image: bool) -> FolderMatch<'_> {
        if name.is_empty()
            || name.len() > 4096
            || name.contains(['\\', ':'])
            || name.starts_with("//")
            || name.contains(char::is_control)
        {
            return FolderMatch::Missing;
        }
        let path = if wiki && !image {
            match self.names.wiki(name).map(|named| named.matches) {
                Some([one]) => Some(one.as_ref()),
                Some(many) => return FolderMatch::Ambiguous(many.len()),
                None => None,
            }
        } else {
            let pdf = Kind::file(Path::new(decode(name).as_ref())) == Kind::Pdf;
            self.names
                .file(source, name, pdf, image, wiki)
                .map(|(path, _)| path)
        };
        path.and_then(Path::to_str)
            .map_or(FolderMatch::Missing, FolderMatch::Found)
    }

    fn paths(&self) -> Option<Box<dyn Iterator<Item = &str> + '_>> {
        Some(Box::new(
            self.names.files.iter().filter_map(|path| path.to_str()),
        ))
    }

    fn open_note(&self, path: &Path) -> io::Result<std::fs::File> {
        if Kind::file(path) != Kind::Note || !self.names.files.contains(path) {
            return Err(super::invalid());
        }
        self.root.regular(path)
    }

    fn open_image(&self, path: &Path) -> io::Result<std::fs::File> {
        if !obim_native_editor::file_type::is_image_attachment(path)
            || !self.names.files.contains(path)
        {
            return Err(super::invalid());
        }
        self.root.regular(path)
    }
}

impl Catalog {
    fn insert(&mut self, from: &Path, to: PathBuf) {
        let from: Arc<Path> = from.into();
        let to: Arc<Path> = to.into();
        self.before.insert(from.clone());
        self.after.insert(to.clone());
        self.files.insert(from, to);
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
            spell(relative(source_after, after).to_str()?)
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
                dest = spell(relative(source_after, after).to_str()?);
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
        if source == Path::new(".") && (!reference || t.image) {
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

    fn edits(&self, source: &Path, text: &str) -> Vec<Edit> {
        if Kind::file(source) == Kind::Canvas {
            return crate::standalone::canvas::repair(text, &self.files);
        }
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
    #[test]
    fn only_rendered_pdf_passages_for_the_exact_file_are_citations() {
        let text = concat!(
            "---\nx: '[[P/Paper 1.pdf#page=1&annotation=1R]]'\n---\n",
            "[[P/Paper 1.pdf#page=2&annotation=13R|📖]]\n",
            "[Passage](../P/Paper%201.pdf#page=2&selection=0,0,1,1)\n",
            "[[P/Paper%201.pdf#page=3&annotation=4R|literal]]\n",
            "[[../P/Paper%201.pdf#page=4&annotation=4R|relative literal]]\n",
            "[rooted](/P/Paper%201.pdf#page=5&annotation=3R)\n",
            "[escaped](%2e%2e/P/Paper%201.pdf#page=6&annotation=3R)\n",
            "[[P/Paper 1.pdf#page=3]]\n",
            "[[P/Paper 1.pdf#page=3&selection=bad]]\n",
            "[[P/Paper 1.pdf#page=3&comment=x]]\n",
            "[[Other/Paper 1.pdf#page=3&annotation=1R]]\n",
            "![Poster](../P/Paper%201.pdf#page=2&annotation=7R)\n",
            "`[[P/Paper 1.pdf#page=2&annotation=3R]]`\n\n",
            "```\n[[P/Paper 1.pdf#page=2&annotation=3R]]\n```\n",
            "[[P/Paper 1.pdf#page=2&annotation=2R"
        );
        let find = |pdf: &str| {
            let mut found = Vec::new();
            pdf_mentions(
                text,
                Path::new("Notes/source.md"),
                Path::new(pdf).into(),
                |mention| {
                    assert_eq!(mention.reference.path, pdf);
                    found.push((
                        mention.range.start,
                        (&text[mention.range], mention.reference.page),
                    ));
                    true
                },
            );
            // The parser visits Markdown and wiki links in separate
            // passes. The panel groups occurrences by source position.
            found.sort_unstable_by_key(|r| r.0);
            found.into_iter().map(|(_, cite)| cite).collect::<Vec<_>>()
        };
        assert_eq!(
            find("P/Paper 1.pdf"),
            [
                ("[[P/Paper 1.pdf#page=2&annotation=13R|📖]]", 2),
                ("[Passage](../P/Paper%201.pdf#page=2&selection=0,0,1,1)", 2),
            ]
        );
        assert_eq!(
            find("P/Paper%201.pdf"),
            [
                ("[[P/Paper%201.pdf#page=3&annotation=4R|literal]]", 3),
                (
                    "[[../P/Paper%201.pdf#page=4&annotation=4R|relative literal]]",
                    4
                ),
            ]
        );
    }

    fn rewrite(text: &str, pairs: &[(&str, &str)]) -> String {
        let mut catalog = Catalog::default();
        for (old, new) in pairs {
            catalog.insert(Path::new(old), PathBuf::from(new));
        }
        let edits = catalog.edits(Path::new("Notes/source.md"), text);
        apply(text, &edits).into_owned()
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
