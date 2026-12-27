use super::{Block, Kind, Markdown, table};
use crate::{Affinity, Selection, SelectionSet};
use std::ops::Range;

/// Source ranges stay absolute even inside table cells. Display ranges start at
/// zero in a single shaped paragraph. No UTF-16 indices leak out of layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayLine {
    pub source: Range<usize>,
    pub text: String,
    pub changes: Vec<Replacement>,
    pub decorations: Vec<Decoration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub source: Range<usize>,
    pub display: Range<usize>,
    pub object: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoration {
    pub display: Range<usize>,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Bold,
    Italic,
    Strike,
    Code,
    Link,
    // These decorations reserve space inside hidden delimiters. They are
    // exclusive to the interactive surface, never the clipboard projection.
    LinkPreview { external: bool },
    PdfReference,
    Unresolved,
    Ambiguous,
    Destination,
    Math,
    Marker,
    Callout,
    Task(bool),
    Bullet,
}

// Match the editor's visual cue for outgoing Markdown links. Validation
// and permission to open a target remain the host's responsibility.
fn external_label(destination: &str) -> bool {
    ["https://", "http://", "www.", "file://"]
        .iter()
        .any(|prefix| {
            destination.len() > prefix.len()
                && destination
                    .get(..prefix.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
        })
        && !destination.contains(char::is_whitespace)
}

impl DisplayLine {
    pub fn literal(doc: &Markdown, source: Range<usize>) -> Self {
        Self {
            text: doc.source[source.clone()].into(),
            source,
            changes: vec![],
            decorations: vec![],
        }
    }
    /// Project a logical line or a single table cell, revealing only affected
    /// constructs. The host can decline any object, leaving its source visible.
    pub fn project(
        doc: &Markdown,
        index: usize,
        source: Range<usize>,
        selection: &Range<usize>,
        object: impl FnMut(usize) -> bool,
    ) -> Self {
        let single = Selection::range(selection.start, selection.end).into();
        Self::project_many(doc, index, source, &single, object)
    }

    pub fn project_many(
        doc: &Markdown,
        index: usize,
        source: Range<usize>,
        selections: &SelectionSet,
        mut object: impl FnMut(usize) -> bool,
    ) -> Self {
        Self::project_objects(doc, index, source, selections, false, |id, live| {
            (!live && object(id)).then_some(("\u{fffc}".into(), None))
        })
    }

    // Text placeholders and images share a replacement range, so pointer
    // hits, selection and reveal continue to address the original source.
    pub(crate) fn project_objects(
        doc: &Markdown,
        index: usize,
        source: Range<usize>,
        selections: &SelectionSet,
        widgets: bool,
        mut object: impl FnMut(usize, bool) -> Option<(std::borrow::Cow<'static, str>, Option<Style>)>,
    ) -> Self {
        let line = &doc.lines[index];
        let active = selections.touches(&source);
        let mut changes = Vec::<(Range<usize>, std::borrow::Cow<'_, str>, Option<usize>)>::new();
        let mut styles = Vec::<(Range<usize>, Style)>::new();
        let mut code = Vec::new();
        let mut marker = |range: Range<usize>, show: bool| {
            if !range.is_empty() {
                if show {
                    styles.push((range, Style::Marker))
                } else {
                    changes.push((range, "".into(), None))
                }
            }
        };
        if let Some(q) = &line.quote
            && !matches!(line.block, Block::Heading(id) if doc.headings[id].underline.is_some() && doc.headings[id].lines.end == index+1)
        {
            // Only the marker and one optional space belong to the quote.
            // Extra indentation remains visible, including in nested lists.
            for (i, _) in doc.source[q.clone()].match_indices('>') {
                let at = q.start + i;
                let end = at + 1 + usize::from(doc.source[at + 1..q.end].starts_with([' ', '\t']));
                marker(at..end, active);
            }
        }
        if let Block::Heading(id) = line.block {
            let heading = &doc.headings[id];
            let show = selections.touches(&heading.syntax);
            if let Some(underline) = &heading.underline {
                if index + 1 == heading.lines.end {
                    marker(underline.clone(), show);
                }
            } else {
                marker(heading.syntax.start..heading.label.start, show);
                marker(heading.label.end..heading.syntax.end, show);
            }
        }
        if let Some(span) = &line.callout {
            if !active {
                marker(span.start..span.start + 2, false);
                marker(span.end - 1..span.end, false);
            }
            styles.push((
                span.clone(),
                if active {
                    Style::Marker
                } else {
                    Style::Callout
                },
            ));
        }
        if let Some(item) = &line.item {
            // Keep the task itself interactive while typing elsewhere in the item.
            if let Some((task, done)) = &item.task {
                if !selections.touches(&(item.marker.start..task.end)) {
                    changes.push((item.marker.start..task.end, "\u{fffc}".into(), None));
                    styles.push((item.marker.start..task.end, Style::Task(*done)));
                    if *done {
                        styles.push((item.content..source.end, Style::Strike))
                    }
                } else {
                    styles.push((item.marker.start..task.end, Style::Marker))
                }
            } else {
                if item.number.is_none() && !selections.touches(&item.marker) {
                    changes.push((item.marker.clone(), "•".into(), None));
                }
                styles.push((item.marker.clone(), Style::Bullet));
            }
        }
        // A loose destination may have been tokenized as ordinary text
        // with nested escapes before the full link was recognized. Reveal
        // those backslashes anywhere inside an active link or image.
        let mut active_links = Vec::new();
        let mut labels = Vec::new();
        for &id in &line.spans {
            let s = &doc.spans[id];
            if let Kind::Link {
                image,
                target,
                destination,
                ..
            } = &s.kind
            {
                if selections.touches(&s.range) {
                    active_links.push(&s.range);
                } else if !image
                    && target.closed
                    && !destination.is_empty()
                    && s.range.start >= source.start
                    && s.range.end <= source.end
                {
                    labels.push(doc.link_label(s));
                }
            }
        }
        active_links.sort_unstable_by_key(|r| r.start);
        labels.sort_unstable_by_key(|r| r.start);
        for &id in &line.spans {
            let span = &doc.spans[id];
            if span.range.end <= source.start || span.range.start >= source.end {
                continue;
            }
            // A link placeholder uses the literal label. Emphasis, code and
            // escapes inside that label are text, not extra decorations.
            if !matches!(span.kind, Kind::Link { .. }) {
                let pos = labels.partition_point(|r| r.start <= span.range.start);
                if pos > 0 && labels[pos - 1].end >= span.range.end {
                    continue;
                }
            }
            // A multi-line construct only contributes its local content and
            // delimiters. Never hide an unrelated cell or a missing resource.
            let reveal = selections.touches(&span.range);
            let mut content = span.content.clone();
            let style = match &span.kind {
                Kind::Bold => Style::Bold,
                Kind::Italic => Style::Italic,
                Kind::Strike => Style::Strike,
                Kind::Code => {
                    code.push(span.content.clone());
                    Style::Code
                }
                Kind::Math { display, .. } => {
                    if !reveal && let Some((text, style)) = object(id, false) {
                        if span.range.start >= source.start {
                            if let Some(style) = style {
                                styles.push((span.range.clone(), style));
                            }
                            changes.push((span.range.clone(), text, Some(id)));
                        } else {
                            changes.push((span.range.clone(), "".into(), None));
                        }
                    } else {
                        styles.push((span.range.clone(), Style::Math));
                        if reveal
                            && *display
                            && span.range.end <= source.end
                            && object(id, true).is_some()
                        {
                            // Anchor the result after the closing dollars
                            // without inserting a glyph into the editable line.
                            changes.push((span.range.end..span.range.end, "".into(), Some(id)));
                        }
                    }
                    continue;
                }
                Kind::Link {
                    destination,
                    image,
                    wiki,
                    target,
                } => {
                    if destination.is_empty() && (!target.angled() || *image) {
                        continue;
                    }
                    let target_end = span.range.end - usize::from(target.closed);
                    let active_ranges = selections.touching(&span.range);
                    if !target.closed
                        && (!reveal
                            || !wiki
                                && !active_ranges.iter().any(|s| {
                                    s.start() >= span.content.end + 2 && s.end() <= target_end
                                }))
                    {
                        continue;
                    }
                    let multiline = doc.line_at(span.range.start) != doc.line_at(span.range.end);
                    if !reveal
                        && *image
                        && (!wiki || Markdown::supports_wiki_image(destination))
                        && let Some((text, style)) = object(id, false)
                    {
                        // Inline objects occupy their opening line. A continued
                        // path contributes no additional object or text.
                        if span.range.start >= source.start {
                            if let Some(style) = style {
                                styles.push((span.range.clone(), style));
                            }
                            changes.push((span.range.clone(), text, Some(id)));
                        } else {
                            changes.push((span.range.clone(), "".into(), None));
                        }
                        continue;
                    }
                    if reveal || multiline && !image {
                        styles.push((span.range.clone(), Style::Marker));
                        styles.push((span.content.clone(), Style::Link));
                        let resource = doc.resource_target(id, active_ranges).unwrap();
                        styles.push((resource.range, Style::Destination));
                        continue;
                    }
                    if *image {
                        continue;
                    }
                    content = doc.link_label(span);
                    let badge = widgets
                        && span.range.start < content.start
                        && content.end < span.range.end
                        && super::PdfReference::is_reference(destination)
                        && super::PdfReference::parse(destination).is_some();
                    let mut text = doc.link_text(span);
                    let substituted = text != doc.source[content.clone()];
                    if badge
                        && let Some((before, digits)) = text.rsplit_once("p. ")
                        && !digits.is_empty()
                        && digits.bytes().all(|c| c.is_ascii_digit())
                    {
                        // Keep the copied page suffix together when wrapping.
                        // Preserve the character map for ordinary aliases.
                        let space = before.len() + 2;
                        if substituted {
                            text.to_mut().replace_range(space..space + 1, "\u{a0}");
                        } else {
                            let at = content.start + space;
                            changes.push((at..at + 1, "\u{a0}".into(), None));
                        }
                    }
                    if substituted {
                        changes.push((content.clone(), text, None));
                    }
                    if widgets && span.range.start < content.start && content.end < span.range.end {
                        let decoration = if badge {
                            Style::PdfReference
                        } else {
                            Style::LinkPreview {
                                external: !wiki && external_label(destination),
                            }
                        };
                        styles.push((span.range.clone(), decoration));
                    }
                    Style::Link
                }
                Kind::Escape => {
                    let inside = active_links.partition_point(|r| r.start <= span.range.start);
                    if !reveal && (inside == 0 || active_links[inside - 1].end < span.range.end) {
                        changes.push((span.range.start..span.content.start, "".into(), None))
                    }
                    continue;
                }
            };
            // Hide the delimiters but keep their source mapping. Inline
            // spacing and icons then participate in shaping and wrapping.
            let boxed = widgets
                && !reveal
                && matches!(style, Style::Code | Style::Link)
                && span.range.start >= source.start
                && span.range.end <= source.end
                && span.range.start < content.start
                && content.end < span.range.end
                && !content.is_empty();
            if boxed {
                changes.push((
                    span.range.start..content.start,
                    "\u{fffc}\u{2060}".into(),
                    None,
                ));
                changes.push((content.end..span.range.end, "\u{2060}\u{fffc}".into(), None));
                styles.push((
                    if style == Style::Code {
                        span.range.clone()
                    } else {
                        content
                    },
                    style,
                ));
                continue;
            }
            for part in [span.range.start..content.start, content.end..span.range.end] {
                if part.is_empty() {
                    continue;
                }
                if reveal {
                    styles.push((part, Style::Marker))
                } else {
                    changes.push((part, "".into(), None))
                }
            }
            styles.push((content, style));
        }
        if matches!(line.block, Block::Table(_)) {
            code.sort_by_key(|r| r.start);
            for (range, to) in
                table::substitutions(&doc.source[source.clone()], source.start, &code)
            {
                changes.push((range, to.into(), None));
            }
        }
        changes.sort_by_key(|(r, ..)| (r.start, !r.is_empty(), std::cmp::Reverse(r.end)));
        let mut out = Self {
            source: source.clone(),
            text: String::with_capacity(source.len()),
            changes: vec![],
            decorations: vec![],
        };
        let mut from = source.start;
        for (r, value, object) in changes {
            let local = r.start.max(source.start)..r.end.min(source.end);
            // Two decorations may hide intersecting delimiters (e.g.
            // [[A]](url)). Keep the union without duplicating a glyph.
            if local.start < from
                && local.end > from
                && value.is_empty()
                && let Some(previous) = out.changes.last_mut()
                && previous.display.is_empty()
                && previous.source.start <= local.start
            {
                previous.source.end = local.end;
                from = local.end;
                continue;
            }
            if (local.is_empty() && (!r.is_empty() || object.is_none())) || local.start < from {
                continue;
            }
            out.text.push_str(&doc.source[from..local.start]);
            let begin = out.text.len();
            out.text.push_str(&value);
            from = local.end;
            out.changes.push(Replacement {
                source: local,
                display: begin..out.text.len(),
                object,
            });
        }
        out.text.push_str(&doc.source[from..source.end]);
        for (r, style) in styles {
            let display = out.display_range(r);
            if !display.is_empty() {
                if matches!(style, Style::PdfReference | Style::LinkPreview { .. }) {
                    // A larger overlapping replacement can consume a slot.
                    let rendered = &out.text[display.clone()];
                    if !rendered.starts_with("\u{fffc}\u{2060}")
                        || !rendered.ends_with("\u{2060}\u{fffc}")
                    {
                        continue;
                    }
                }
                if style == Style::Callout {
                    // Recognized callout names are ASCII. Keep every byte
                    // offset intact while presenting the label in sentence case.
                    let label = &mut out.text[display.clone()];
                    label.make_ascii_lowercase();
                    if let Some(first) = label.get_mut(..1) {
                        first.make_ascii_uppercase();
                    }
                }
                out.decorations.push(Decoration { display, style })
            }
        }
        out
    }

    pub fn display_range(&self, r: Range<usize>) -> Range<usize> {
        self.to_display(r.start, Affinity::Left)..self.to_display(r.end, Affinity::Right)
    }

    pub fn to_display(&self, byte: usize, affinity: Affinity) -> usize {
        let at = byte.clamp(self.source.start, self.source.end);
        let i = self.changes.partition_point(|c| c.source.start < at);
        if i == 0 {
            return at - self.source.start;
        }
        let change = &self.changes[i - 1];
        if at < change.source.end {
            if affinity == Affinity::Left {
                change.display.start
            } else {
                change.display.end
            }
        } else {
            change.display.end + at - change.source.end
        }
    }

    pub fn to_source(&self, byte: usize, affinity: Affinity) -> usize {
        let at = byte.min(self.text.len());
        let i = self.changes.partition_point(|c| {
            c.display.start < at
                || (c.display.start == at && c.display.is_empty() && affinity == Affinity::Right)
        });
        if i == 0 {
            return self.source.start + at;
        }
        let change = &self.changes[i - 1];
        if at < change.display.end {
            if affinity == Affinity::Left {
                change.source.start
            } else {
                change.source.end
            }
        } else {
            change.source.end + at - change.display.end
        }
    }
}
