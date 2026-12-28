use super::*;
use crate::markdown::{Clipboard, Destination, serialize_destination};

pub(super) fn web_url(text: &str) -> Option<&str> {
    let candidate = crate::markdown::clipboard::trimmed(text);
    let (scheme, _) = candidate.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || candidate.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\')
        || !url::Url::parse(candidate).ok()?.has_host()
    {
        return None;
    }
    Some(candidate)
}

impl Context<'_> {
    fn link_syntax(&self) -> bool {
        let at = self.range.start;
        let fields = &self.doc.link_syntax;
        fields
            .get(fields.partition_point(|r| r.end <= at))
            .is_some_and(|r| r.contains(&at))
    }

    pub(super) fn literal(&self) -> bool {
        let at = self.range.start;
        let line = &self.doc.lines[self.first];
        let index = self.doc.html.partition_point(|r| r.end <= at);
        matches!(
            line.block,
            Block::Code(_) | Block::Metadata | Block::Equation(_)
        ) || self.doc.html.get(index).is_some_and(|r| r.contains(&at)) && !self.link_syntax()
            || line.spans.iter().any(|id| {
                let s = &self.doc.spans[*id];
                matches!(s.kind, Kind::Code | Kind::Math { .. }) && s.range.contains(&at)
            })
    }

    pub(super) fn paste_clipboard(&self, data: &Clipboard) -> Option<Plan> {
        if !self.literal()
            && let Some(table) = data.markdown_table()
        {
            return self.merge_table(&table).or_else(|| self.verbatim(&table));
        }
        if data.text.is_empty() {
            self.verbatim(data.fallback())
        } else {
            self.paste(&data.text, true)
        }
    }

    fn pasted_value(&self, range: Range<usize>, text: &str, suffix: usize) -> Option<Plan> {
        if let Some((table, row, col)) = self.cell() {
            let cell = self.active_cell(table, row, col);
            if range.start < cell.start || range.end > cell.end {
                return None;
            }
            let local = range.start - cell.start..range.end - cell.start;
            let (value, at) = table::replace(&self.doc.source[cell.clone()], local, text);
            let caret = cell.start + (at + suffix).min(value.len());
            if !value.is_char_boundary(caret - cell.start) {
                return None;
            }
            return Some(Plan::replace(cell, value, Selection::caret(caret)));
        }
        let at = range.start + text.len() + suffix;
        Some(Plan::replace(range, text, Selection::caret(at)))
    }

    fn retarget(&self, dest: Destination, url: &str, end: Option<usize>) -> Option<Plan> {
        let text = serialize_destination(url, dest.angled());
        let suffix = end.map_or(0, |end| end - dest.inner.end);
        self.pasted_value(dest.inner, &text, suffix)
    }

    fn paste_url(&self, url: &str, original: &str) -> Option<Plan> {
        let plain = || self.verbatim(original);
        if self.link_syntax() {
            return plain();
        }
        let line = &self.doc.lines[self.first];
        for &id in line.spans.iter().rev() {
            let span = &self.doc.spans[id];
            let Kind::Link { image, .. } = span.kind else {
                continue;
            };
            if span.range.start > self.range.start || span.range.end < self.range.end {
                continue;
            }
            if let Some(dest) = self.doc.inline_destination(span) {
                // A loose target containing spaces is a preview overlay.
                // Lezer does not include that suffix in its Link node.
                let loose = !dest.closed
                    || !dest.angled()
                        && self.doc.source[dest.inner.clone()].contains(char::is_whitespace);
                if loose
                    && (self.range.end > line.range.end
                        || self.range.start < span.content.end && self.range.end > span.content.end
                        || self.range == span.content && self.selected().contains('['))
                {
                    continue;
                }
                // With several ranges the label and target may both be
                // selected. Never change bytes outside this range.
                if self.single
                    && !loose
                    && !image
                    && (self.range == span.range || self.range == span.content)
                {
                    return self.retarget(dest, url, Some(span.range.end));
                }
                if self.range == dest.full || self.range == dest.inner && (!loose || dest.angled())
                {
                    return self.retarget(dest, url, None);
                }
            }
            // Partial URL, image alt, HTML autolink or wiki-link.
            return plain();
        }
        if self.range.end <= line.range.end {
            let before = &self.doc.source[line.range.start..self.range.start];
            if let Some(p) = before.rfind("](").or_else(|| {
                before
                    .rfind("]:")
                    .filter(|_| before.trim_start().starts_with('['))
            }) {
                let at = line.range.start + p + 2;
                let dest = Destination::parse(&self.doc.source[at..line.range.end], at);
                if self.range == dest.inner || self.range == dest.full {
                    return self.retarget(dest, url, None);
                }
                if self.range.end <= dest.full.end {
                    return plain();
                }
            }
        }
        if self.bare_url() {
            return plain();
        }
        let label = if self.cell().is_some() {
            table::decode(self.selected())
        } else {
            self.selected().to_owned()
        };
        let value = format!(
            "[{}]({})",
            escape_label(&label),
            serialize_destination(url, false)
        );
        self.pasted_value(self.range.clone(), &value, 0)
    }

    pub(super) fn paste(&self, text: &str, smart: bool) -> Option<Plan> {
        if text.is_empty() {
            return None;
        }
        if smart
            && !self.range.is_empty()
            && !self.literal()
            && let Some(url) = web_url(text)
        {
            return self.paste_url(url, text);
        }
        let normalized = text
            .replace('\t', "    ")
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        if self.single
            && smart
            && let Some(plan) = self.merge_table(&normalized)
        {
            return Some(plan);
        }
        self.insert_paste(normalized)
    }

    // The rich paste extension handles structured data before the editor's
    // tab expansion handler. This includes malformed delimited-only data.
    pub(super) fn verbatim(&self, text: &str) -> Option<Plan> {
        if text.is_empty() {
            return None;
        }
        self.insert_paste(text.replace("\r\n", "\n").replace('\r', "\n"))
    }

    fn insert_paste(&self, normalized: String) -> Option<Plan> {
        let text = if self.cell().is_some() {
            normalized
        } else {
            normalized.replace('\n', self.doc.newline(self.first))
        };
        self.pasted_value(self.range.clone(), &text, 0)
    }

    // Pulldown's autolinks have angle brackets. Lezer also recognizes
    // standalone URL and email tokens, including a selection inside one.
    fn bare_url(&self) -> bool {
        let line = &self.doc.lines[self.first];
        let at = self.range.start;
        let before = &self.doc.source[line.range.start..at];
        let separator =
            |c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '[' | ']');
        let from = before.rsplit(separator).next().unwrap_or("").len();
        let token = self.doc.source[at - from..line.range.end]
            .split(separator)
            .next()
            .unwrap_or("");
        let token = token.trim_start_matches(['(', '*', '_', '~']);
        let domain = if let Some(value) = ["https://", "http://", "www."]
            .iter()
            .find_map(|p| token.strip_prefix(p))
        {
            value.split(['/', ':', '?', '#']).next().unwrap_or("")
        } else if let Some((name, value)) = token.split_once('@')
            && !name.is_empty()
        {
            value.split('/').next().unwrap_or("")
        } else {
            return false;
        };
        let mut words = domain
            .trim_end_matches(['.', ',', ')', '!', '?', ';'])
            .rsplit('.');
        (0..2).all(|_| {
            words.next().is_some_and(|s| {
                !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
        })
    }
}
