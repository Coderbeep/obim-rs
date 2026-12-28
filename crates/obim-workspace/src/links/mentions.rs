//! Rendered links and PDF citations for indexing source documents.
use super::{Index, metadata_end};
use obim_core::{
    Session,
    markdown::{Markdown, PdfReference},
};
use pulldown_cmark::Parser;
use std::{ops::Range, path::Path, sync::Arc};

/// A passage needs a fragment and a second parameter. Parameter names
/// can be percent-encoded, so a literal search for "page" can miss one.
pub fn may_have_pdf_mentions(text: &str) -> bool {
    text.contains('&') && text.contains('#')
}

pub struct PdfMention<'a> {
    pub range: Range<usize>,
    pub reference: PdfReference,
    pub label: &'a str,
    pub heading: &'a str,
    pub line: usize,
}

/// Parse only complete, rendered passages. Use the same literal wiki
/// decoding and note-relative/rooted path rules as the workspace opener.
/// A single target suffices here. PDFs never match by stem or proximity.
pub fn pdf_mentions(
    text: &str,
    source: &Path,
    pdf: Arc<Path>,
    mut record: impl FnMut(PdfMention<'_>) -> bool,
) {
    if !may_have_pdf_mentions(text) {
        return;
    }
    let mut names = Index::default();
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
                obim_core::markdown::PdfFocus::Selection { .. }
                    | obim_core::markdown::PdfFocus::Quote { .. }
                    | obim_core::markdown::PdfFocus::Annotation(_)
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

pub struct Mention<'a> {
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
pub fn rendered_links(text: &str, mut record: impl FnMut(Mention<'_>) -> bool) {
    rendered_resources(text, false, |_, link| record(link))
}

pub fn rendered_resources(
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
}
