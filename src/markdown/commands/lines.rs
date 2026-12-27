//! CodeMirror line and group operations. Positions are
//! bytes. Whole-line changes keep the existing line separators verbatim.
use super::*;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Space,
    Word,
    Punctuation,
}

fn classify(s: &str) -> Class {
    let ch = s.chars().next().unwrap();
    if ch.is_whitespace() {
        Class::Space
    } else if ch.is_alphanumeric() || ch == '_' {
        Class::Word
    } else {
        Class::Punctuation
    }
}

fn group<'a>(chars: impl Iterator<Item = &'a str>, delete: bool) -> usize {
    let mut previous = None;
    let mut consumed = 0;
    for s in chars {
        let class = classify(s);
        if let Some(prev) = previous
            && prev != class
            && (delete || prev != Class::Space)
        {
            break;
        }
        // Deleting a group consumes a single separating space. Navigation
        // skips the whole run of whitespace before the next word.
        if !(delete && consumed == 0 && s == " ") {
            previous = Some(class);
        }
        consumed += s.len();
    }
    consumed
}

impl Markdown {
    pub fn group_boundary(&self, at: usize, right: bool, delete: bool) -> usize {
        if !self.source.is_char_boundary(at) {
            return at;
        }
        let line = self.line_at(at);
        let cell = self
            .table_at(at)
            .map(|(table, row, col)| table.content(self, row, col));
        let within_cell = cell.is_some();
        let bounds = cell.unwrap_or_else(|| self.lines[line].range.clone());
        let target = if right {
            if at >= bounds.end {
                if within_cell {
                    return at;
                }
                return self.lines.get(line + 1).map_or(at, |l| l.range.start);
            }
            at + group(self.source[at..bounds.end].graphemes(true), delete)
        } else {
            if at <= bounds.start {
                if within_cell || line == 0 {
                    return at;
                }
                return self.lines[line - 1].range.end;
            }
            at - group(self.source[bounds.start..at].graphemes(true).rev(), delete)
        };
        if let Some(unit) = self.cell_unit(target, right)
            && unit.start < target
            && target < unit.end
        {
            return if right { unit.end } else { unit.start };
        }
        target
    }

    pub(super) fn previous_indent(&self, at: usize) -> Option<usize> {
        let line = self.line_at(at);
        let start = self.lines[line].range.start;
        let before = &self.source[start..at];
        if before.is_empty()
            || before.len() >= 200
            || !before.bytes().all(|c| matches!(c, b' ' | b'\t'))
        {
            return None;
        }
        if before.ends_with('\t') {
            return Some(at - 1);
        }
        let spaces = before.bytes().rev().take_while(|&b| b == b' ').count();
        Some(at - (spaces - 1) % 4 - 1)
    }
}

// A block can contain many cursors. Construct the replacement once, then
// translate each endpoint, keeping separators intact for mixed line endings.
pub(super) struct LineMove {
    pub edit: Edit,
    end: usize,
    shift: isize,
    after_break: usize,
}
impl LineMove {
    pub fn plan(doc: &Markdown, first: usize, last: usize, down: bool, copy: bool) -> Option<Self> {
        let start = doc.lines[first].range.start;
        let end = doc.lines[last].range.end;
        let body = &doc.source[start..end];
        let eol = doc.newline(last);
        let (edit, shift, after_break) = if copy {
            let at = if down { start } else { end };
            let text = if down {
                format!("{body}{eol}")
            } else {
                format!("{eol}{body}")
            };
            let shift = if down { text.len() as isize } else { 0 };
            let next = end + doc.ending(last).len() + text.len();
            (Edit::new(at..at, text), shift, next)
        } else if down {
            let next = doc.lines.get(last + 1)?.range.clone();
            let text = format!("{}{}{body}", &doc.source[next.clone()], doc.ending(last));
            (
                Edit::new(start..next.end, text),
                (next.end - end) as isize,
                next.end + doc.ending(last + 1).len(),
            )
        } else {
            let prev = doc.lines.get(first.checked_sub(1)?)?.range.clone();
            let sep = doc.ending(first - 1);
            let text = format!("{body}{sep}{}", &doc.source[prev.clone()]);
            (
                Edit::new(prev.start..end, text),
                -((start - prev.start) as isize),
                prev.start + body.len() + sep.len(),
            )
        };
        Some(Self {
            edit,
            end,
            shift,
            after_break,
        })
    }

    pub fn map(&self, s: Selection) -> Selection {
        let at = |n: usize| {
            if n > self.end {
                self.after_break
            } else {
                n.checked_add_signed(self.shift).unwrap()
            }
        };
        Selection::range(at(s.anchor.offset.0), at(s.head.offset.0))
    }
}

impl Context<'_> {
    pub(super) fn lines(&self, cmd: Command) -> Option<Plan> {
        use Command::*;
        let doc = self.doc;
        let start = doc.lines[self.first].range.start;
        let end = doc.lines[self.last].range.end;
        let eol = doc.newline(self.last);
        let h = self.selection.head.offset.0;
        if let Some((table, row, col)) = self.cell() {
            let r = self.active_cell(table, row, col);
            return match cmd {
                SelectLine => Some(Plan::select(Selection::range(r.start, r.end))),
                DeleteLine => Some(Plan::type_at(r, "")),
                SplitLine => self.cell_replace("\n"),
                BlankLine => self.grid(AddRow),
                MoveLine { down, copy } => self.grid(if copy {
                    DuplicateRow
                } else if down {
                    MoveRowDown
                } else {
                    MoveRowUp
                }),
                Transpose => self.transpose(r),
                _ => None,
            };
        }
        match cmd {
            SelectLine => Some(Plan::select(Selection::range(
                start,
                end + doc.ending(self.last).len(),
            ))),
            SplitLine => Some(Plan::replace(
                self.range.clone(),
                eol,
                Selection::caret(self.range.start),
            )),
            BlankLine => {
                let line = doc.line_at(self.range.end);
                let text = doc.text(line);
                let prefix = &text[..text.len() - text.trim_start_matches([' ', '\t']).len()];
                let at = doc.lines[line].range.end;
                let from = if prefix == text {
                    at - prefix.len()
                } else {
                    at
                };
                Some(Plan::type_at(
                    from..at,
                    format!("{}{}", doc.newline(line), prefix),
                ))
            }
            Transpose => self.transpose(0..doc.source.len()),
            MoveLine { down, copy } => {
                let movement = LineMove::plan(doc, self.first, self.last, down, copy)?;
                let selection = movement.map(self.selection);
                Some(Plan {
                    edits: vec![movement.edit],
                    selection,
                })
            }
            DeleteLine => {
                let following = doc.lines.get(self.last + 1);
                let from = if self.first == 0 {
                    start
                } else {
                    doc.lines[self.first - 1].range.end
                };
                let to = if self.first == 0 {
                    end + doc.ending(self.last).len()
                } else {
                    end
                };
                let mut at = from;
                if let Some(line) = following {
                    let head_line = doc.line_at(h);
                    let col = doc.source[doc.lines[head_line].range.start..h]
                        .graphemes(true)
                        .count();
                    let value = &doc.source[line.range.clone()];
                    let advance = value
                        .grapheme_indices(true)
                        .nth(col)
                        .map_or(value.len(), |(i, _)| i);
                    at = line.range.start - (to - from) + advance;
                }
                (from < to).then(|| Plan::replace(from..to, "", Selection::caret(at)))
            }
            _ => None,
        }
    }

    fn transpose(&self, bounds: Range<usize>) -> Option<Plan> {
        let at = self.range.start;
        if !self.range.is_empty() || at <= bounds.start || at >= bounds.end {
            return None;
        }
        let source = &self.doc.source;
        let left = self.doc.cell_unit(at, false).map(|r| r.start).or_else(|| {
            source[bounds.start..at]
                .grapheme_indices(true)
                .next_back()
                .map(|(i, _)| bounds.start + i)
        })?;
        let right = self.doc.cell_unit(at, true).map(|r| r.end).or_else(|| {
            source[at..bounds.end]
                .graphemes(true)
                .next()
                .map(|s| at + s.len())
        })?;
        Some(Plan::type_at(
            left..right,
            format!("{}{}", &source[at..right], &source[left..at]),
        ))
    }
}
