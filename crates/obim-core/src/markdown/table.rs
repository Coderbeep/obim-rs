//! Structural pipes and cell text are kept separate. An invalid or ragged
//! table stays editable as literal Markdown until it forms a complete grid.
use super::{Alignment, Markdown};
use std::ops::Range;

pub(super) const MAX_CELLS: usize = 2_500;
pub(super) const MAX_UNITS: usize = 2_000_000;

/// A rectangular selection uses byte positions in two cells of the same
/// table. Rows in this public coordinate space are document line numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells {
    pub anchor: usize,
    pub head: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rectangle {
    pub top: usize,
    pub bottom: usize,
    pub left: usize,
    pub right: usize,
}

impl Cells {
    pub fn rectangle(self, doc: &Markdown) -> Option<Rectangle> {
        let (table, row, col) = doc.table_at(self.anchor)?;
        let (other, r, c) = doc.table_at(self.head)?;
        if table.lines != other.lines {
            return None;
        }
        Some(Rectangle {
            top: row.min(r),
            bottom: row.max(r),
            left: col.min(c),
            right: col.max(c),
        })
    }
}
#[derive(Debug)]
pub struct Table {
    pub lines: Range<usize>,
    pub alignments: Vec<Alignment>,
    rows: Vec<Vec<Range<usize>>>,
}

impl Table {
    pub(super) fn parse(
        doc: &Markdown,
        source: &str,
        lines: Range<usize>,
        alignments: Vec<Alignment>,
    ) -> Option<Self> {
        if lines.len() < 2
            || alignments.is_empty()
            || alignments.len() * (lines.len() - 1) > MAX_CELLS
            || source[doc.lines[lines.start].range.start..doc.lines[lines.end - 1].range.end]
                .encode_utf16()
                .count()
                > MAX_UNITS
        {
            return None;
        }
        let mut widths = vec![3; alignments.len()];
        let mut rows = Vec::new();
        for index in lines.clone() {
            if doc.lines[index].quote.is_some() || doc.lines[index].item.is_some() {
                return None;
            }
            let cells = split(
                &source[doc.lines[index].range.clone()],
                doc.lines[index].range.start,
            );
            if cells.len() != alignments.len() {
                return None;
            }
            if index != lines.start + 1 {
                if index > lines.start && !source[doc.lines[index].range.clone()].contains('|') {
                    return None;
                }
                for (width, cell) in widths.iter_mut().zip(&cells) {
                    *width = (*width).max(source[cell.clone()].trim().encode_utf16().count());
                }
            }
            rows.push(cells);
        }
        if (widths.iter().sum::<usize>() + widths.len() * 3 + 2) * lines.len() > MAX_UNITS {
            return None;
        }
        Some(Self {
            lines,
            alignments,
            rows,
        })
    }

    pub fn cells(&self, line: usize) -> Option<&[Range<usize>]> {
        if self.delimiter() == line {
            return None;
        }
        self.rows
            .get(line.checked_sub(self.lines.start)?)
            .map(Vec::as_slice)
    }
    /// Exclude column padding. A live selection can extend this range to
    /// retain a space just entered before the next character is typed.
    pub fn content(&self, doc: &Markdown, line: usize, col: usize) -> Range<usize> {
        let r = &self.rows[line - self.lines.start][col];
        let raw = &doc.source[r.clone()];
        let text = raw.trim();
        if text.is_empty() {
            return r.start..r.start;
        }
        let start = r.start + raw.len() - raw.trim_start().len();
        start..start + text.len()
    }
    pub fn delimiter(&self) -> usize {
        self.lines.start + 1
    }

    pub fn last_row(&self) -> usize {
        if self.lines.len() == 2 {
            self.lines.start
        } else {
            self.lines.end - 1
        }
    }

    pub fn next_row(&self, line: usize, backwards: bool) -> Option<usize> {
        let next = if backwards {
            line.checked_sub(1)?
        } else {
            line + 1
        };
        let row = if next == self.delimiter() {
            if backwards { next - 1 } else { next + 1 }
        } else {
            next
        };
        self.lines.contains(&row).then_some(row)
    }

    pub fn separator(&self, col: usize) -> &Range<usize> {
        &self.rows[1][col]
    }
}

fn split(text: &str, start: usize) -> Vec<Range<usize>> {
    let line = text.trim();
    let base = start + text.len() - text.trim_start().len();
    let mut ranges = Vec::new();
    let mut slash = false;
    let mut from = 0;
    for (i, c) in line.char_indices() {
        if c == '|' && !slash {
            if i > 0 {
                ranges.push(cell(line, base, from..i));
            }
            from = i + 1;
        }
        slash = c == '\\' && !slash;
    }
    if from < line.len() {
        ranges.push(cell(line, base, from..line.len()));
    }
    ranges
}

fn cell(line: &str, base: usize, range: Range<usize>) -> Range<usize> {
    let raw = &line[range.clone()];
    let trimmed = raw.trim();
    let start = base + range.start;
    if trimmed.is_empty() {
        let at = start + raw.chars().next().map_or(0, char::len_utf8);
        let end = start
            + raw
                .len()
                .saturating_sub(usize::from(raw.ends_with([' ', '\t'])));
        return at..end.max(at);
    }
    // Preserve user-entered spaces. Only the single conventional padding
    // character on each side belongs to the table delimiters.
    let left = usize::from(raw.starts_with([' ', '\t']));
    let right = usize::from(raw.ends_with([' ', '\t']));
    start + left..start + raw.len() - right
}
const CODE_PREFIX: &str = "<br data-obim-code=\"";
const CODE_NEWLINE: &str = "<br data-obim-code=\"newline\">";
const CODE_LITERAL: &str = "<br data-obim-code=\"literal\">";
const PIPE: &str = "&#x007C;";
const AMP: &str = "&#x0026;";

/// Convert cell input to an inline serialized value. A literal backslash-pipe
/// and a bare pipe deliberately have different on-disk representations.
pub fn encode(text: &str) -> String {
    encode_with_caret(text, text.len()).0
}
fn encode_with_caret(text: &str, caret: usize) -> (String, usize) {
    let mut mapped = 0;
    let mut result = String::new();
    let spans = code_spans(text);
    let mut span = 0;
    let mut escaped = false;
    let mut rest = text;
    while !rest.is_empty() {
        let c = rest.chars().next().unwrap();
        let mut n = c.len_utf8();
        let offset = text.len() - rest.len();
        while span < spans.len() && spans[span].end <= offset {
            span += 1;
        }
        let code = spans.get(span).is_some_and(|r| r.contains(&offset));
        if code && rest.starts_with(CODE_PREFIX) {
            n = CODE_PREFIX.len();
            result.push_str(CODE_LITERAL);
        } else if c == '\n' || c == '\r' {
            n = if rest.starts_with("\r\n") { 2 } else { 1 };
            result.push_str(if code { CODE_NEWLINE } else { "<br>" });
        } else if !escaped && rest.starts_with("\\|") {
            result.push_str(PIPE);
            n = 2;
        } else if c == '|' {
            result.push_str("\\|")
        } else if rest.starts_with(PIPE) || rest.starts_with(AMP) {
            result.push_str(AMP)
        } else {
            result.push(c)
        }
        if offset < caret {
            mapped = result.len();
        }
        escaped = c == '\\' && !escaped && n == 1;
        rest = &rest[n..];
    }
    (result, mapped)
}

/// Substitutions carry their exact serialized range for selection and hit
/// testing. Code keeps its literal HTML-looking text.
pub(super) fn substitutions(
    text: &str,
    start: usize,
    code: &[Range<usize>],
) -> Vec<(Range<usize>, &'static str)> {
    let mut result = Vec::new();
    let mut rest = text;
    let mut escaped = false;
    while !rest.is_empty() {
        let pos = start + text.len() - rest.len();
        let i = code.partition_point(|c| c.end <= pos);
        let in_code = code.get(i).is_some_and(|c| c.contains(&pos));
        let c = rest.chars().next().unwrap();
        let change = if in_code && rest.starts_with(CODE_LITERAL) {
            Some((CODE_LITERAL.len(), CODE_PREFIX))
        } else if in_code && rest.starts_with(CODE_NEWLINE) {
            Some((CODE_NEWLINE.len(), "\n"))
        } else if !in_code && rest.starts_with("<br>") {
            Some((4, "\n"))
        } else if rest.starts_with(PIPE) {
            Some((PIPE.len(), "\\|"))
        } else if rest.starts_with(AMP) {
            Some((AMP.len(), "&"))
        } else if !escaped && rest.starts_with("\\|") {
            Some((2, "|"))
        } else {
            None
        };
        if let Some((n, to)) = change {
            result.push((pos..pos + n, to));
            rest = &rest[n..];
            escaped = false;
        } else {
            escaped = c == '\\' && !escaped;
            rest = &rest[c.len_utf8()..];
        }
    }
    result
}

// Match only complete runs. An unmatched backtick in a cell must not change
// how following line breaks are serialized. Index closing widths in one pass.
fn code_spans(text: &str) -> Vec<Range<usize>> {
    if !text.contains('\x60') || !text.contains(['\n', '\r']) && !text.contains("<br") {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut runs = Vec::new();
    let mut pos = 0;
    while let Some(n) = text[pos..].find('\x60') {
        let start = pos + n;
        let width = bytes[start..].iter().take_while(|c| **c == b'\x60').count();
        let escaped = bytes[..start]
            .iter()
            .rev()
            .take_while(|c| **c == b'\\')
            .count()
            % 2;
        pos = start + width;
        runs.push((start, pos, escaped, None));
    }
    let mut next = std::collections::HashMap::new();
    for (i, (start, end, escaped, close)) in runs.iter_mut().enumerate().rev() {
        let width = *end - *start;
        *close = next.get(&(width - *escaped)).copied();
        next.insert(width, i);
    }
    let mut spans = Vec::new();
    let mut index = 0;
    while index < runs.len() {
        if let Some(close) = runs[index].3 {
            spans.push(runs[index].1..runs[close].0);
            index = close;
        }
        index += 1;
    }
    spans
}

pub fn decode(serialized: &str) -> String {
    let code = code_spans(serialized);
    let mut result = String::new();
    let mut at = 0;
    for (range, to) in substitutions(serialized, 0, &code) {
        result.push_str(&serialized[at..range.start]);
        result.push_str(to);
        at = range.end;
    }
    result.push_str(&serialized[at..]);
    result
}

/// Translate a cell selection through the reversible codec. Only this cell
/// gets re-encoded. The rest of the table (even unusual padding) is untouched.
pub(super) fn replace(text: &str, selection: Range<usize>, insert: &str) -> (String, usize) {
    let parts = substitutions(text, 0, &code_spans(text));
    let decoded_offset = |offset: usize| {
        let mut delta = 0;
        for (r, value) in &parts {
            if offset <= r.start {
                break;
            }
            if offset < r.end {
                return r.start - delta;
            }
            delta += r.len() - value.len();
        }
        offset - delta
    };
    let mut decoded = decode(text);
    let at = decoded_offset(selection.start);
    let end = decoded_offset(selection.end);
    decoded.replace_range(at..end, insert);
    encode_with_caret(&decoded, at + insert.len())
}

impl Markdown {
    /// Treat a serialized escape or line break as one visible editing unit.
    pub fn cell_unit(&self, at: usize, right: bool) -> Option<Range<usize>> {
        let (table, row, col) = self.table_at(at)?;
        let cell = &table.cells(row)?[col];
        let text = &self.source[cell.clone()];
        if !text.contains(['\\', '&', '<']) {
            return None;
        }
        let local = at - cell.start;
        let (range, _) = substitutions(text, 0, &code_spans(text))
            .into_iter()
            .find(|(r, _)| {
                if right {
                    r.start <= local && local < r.end
                } else {
                    r.start < local && local <= r.end
                }
            })?;
        Some(cell.start + range.start..cell.start + range.end)
    }
}
