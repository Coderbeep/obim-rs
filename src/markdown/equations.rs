//! Obim's block delimiters can enclose blank lines or syntax that would
//! otherwise open headings. Keep pulldown's source coordinates by masking
//! completed equations byte-for-byte, leaving line breaks and quote prefixes.
use super::*;
use pulldown_cmark::{Event, Parser, Tag};
use std::borrow::Cow;
use std::collections::HashMap;

fn stripped(mut line: &str, depth: usize) -> Option<&str> {
    for _ in 0..depth {
        let after = line.trim_start_matches([' ', '\t']).strip_prefix('>')?;
        line = after.strip_prefix([' ', '\t']).unwrap_or(after);
    }
    Some(line)
}
fn opening(line: &str) -> Option<(usize, usize)> {
    let mut rest = line.trim_start_matches([' ', '\t']);
    let mut depth = 0;
    while let Some(text) = rest.strip_prefix('>') {
        rest = text.trim_start_matches([' ', '\t']);
        depth += 1;
    }
    if let Some(after) = rest
        .strip_prefix(['-', '*', '+'])
        .filter(|s| s.starts_with([' ', '\t']))
    {
        rest = after.trim_start_matches([' ', '\t']);
    } else {
        let next = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        if next.len() != rest.len()
            && let Some(s) = next
                .strip_prefix(['.', ')'])
                .filter(|s| s.starts_with([' ', '\t']))
        {
            rest = s.trim_start_matches([' ', '\t']);
        }
    }
    rest.starts_with("$$")
        .then_some((line.len() - rest.len(), depth))
}

pub(super) fn blocks<'s>(doc: &mut Markdown, source: &'s str, body: usize) -> Cow<'s, str> {
    if !source[body..].contains("$$") {
        return Cow::Borrowed(source);
    }
    let text = |i: usize| &source[doc.lines[i].range.clone()];
    let mut excluded = vec![false; doc.lines.len()];
    // Code, raw HTML and tables keep their own literal/inline rules.
    for (event, span) in
        Parser::new_ext(&source[body..], super::parse::options()).into_offset_iter()
    {
        if matches!(
            event,
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::Table(_))
        ) {
            let from = doc.line_at(body + span.start);
            let last = doc.line_at(body + span.end.saturating_sub(1));
            excluded[from..=last].fill(true);
        }
    }
    let mut ranges = vec![];
    let mut failed_until = HashMap::<usize, usize>::new();
    let mut i = doc.line_at(body);
    while i < doc.lines.len() {
        let first = i;
        let line = text(first);
        i += 1;
        if excluded[first] {
            continue;
        }
        let Some((at, depth)) = opening(line) else {
            continue;
        };
        let tail = &line[at + 2..];
        let (last, end) = if let Some(close) = tail.find("$$") {
            if !tail[close + 2..].trim().is_empty() {
                continue;
            }
            (first, at + close + 4)
        } else {
            // Cache failed lookahead at each quote depth. Repeated incomplete
            // openings on neighboring lines must not rescan the entire note.
            if first < *failed_until.get(&depth).unwrap_or(&0) {
                continue;
            }
            let mut j = i;
            let mut found = None;
            while j < doc.lines.len() {
                let Some(content) = stripped(text(j), depth) else {
                    break;
                };
                let trimmed = content.trim_matches([' ', '\t']);
                if trimmed == "$$" {
                    found = Some((j, text(j).trim_end_matches([' ', '\t']).len()));
                    break;
                }
                if trimmed.starts_with("\x60\x60\x60")
                    || trimmed.starts_with("~~~")
                    || trimmed.starts_with('>')
                        && trimmed.trim_start_matches(['>', ' ', '\t']) == "$$"
                {
                    break;
                }
                j += 1;
            }
            let Some(found) = found else {
                failed_until.insert(depth, j);
                continue;
            };
            found
        };
        let range = doc.lines[first].range.start + at..doc.lines[last].range.start + end;
        let content = range.start + 2..range.end - 2;
        let mut expression = String::new();
        for row in first..=last {
            let raw = text(row);
            let start = if row == first {
                at + 2
            } else {
                raw.len() - stripped(raw, depth).unwrap().len()
            };
            let end = if row == last { end - 2 } else { raw.len() };
            if row != first {
                expression.push('\n');
            }
            expression.push_str(&raw[start..end]);
        }
        ranges.push((first..last + 1, range, content, expression, depth));
        i = last + 1;
    }
    if ranges.is_empty() {
        return Cow::Borrowed(source);
    }
    let mut masked = source.as_bytes().to_vec();
    for (lines, range, content, expression, depth) in ranges {
        let start = range.start;
        let id = doc.push_span(
            Span {
                kind: Kind::Math {
                    display: true,
                    expression,
                },
                range,
                content,
                parent: None,
            },
            lines.clone(),
        );
        for i in lines.clone() {
            let line = &mut doc.lines[i];
            line.block = Block::Equation(id);
            let from = if i == lines.start {
                start
            } else {
                line.range.end - stripped(&source[line.range.clone()], depth).unwrap().len()
            };
            masked[from..line.range.end].fill(b'x');
        }
    }
    Cow::Owned(
        String::from_utf8(masked).expect("replacement starts and ends at character boundaries"),
    )
}

/// Lezer uses the first one or two dollars in each run, even beside
/// whitespace. Use CommonMark's text and math ranges as eligible source so
/// dollar signs in code, URLs and HTML attributes cannot open a delimiter.
/// When an outer expression closes, its rendered widget owns inner matches.
pub(super) fn inline(doc: &mut Markdown, source: &str, fragments: Vec<Range<usize>>) {
    let mut opens = Vec::<(usize, usize, usize)>::new();
    let mut pairs = Vec::new();
    let mut previous = None;
    for fragment in fragments {
        for (byte, _) in source[fragment.clone()].match_indices('$') {
            let at = fragment.start + byte;
            if source[..at].ends_with('$')
                || source.as_bytes()[..at]
                    .iter()
                    .rev()
                    .take_while(|b| **b == b'\\')
                    .count()
                    % 2
                    == 1
            {
                continue;
            }
            let row = doc.line_at(at);
            let line = &doc.lines[row];
            if matches!(
                line.block,
                Block::Metadata | Block::Code(_) | Block::Equation(_) | Block::TableSource
            ) {
                opens.clear();
                continue;
            }
            let width = if source[at + 1..].starts_with('$') {
                2
            } else {
                1
            };
            if let Some((prev_row, prev_at)) = previous {
                let split = if prev_row == row {
                    matches!(line.block, Block::Table(_)) && source[prev_at..at].contains('|')
                } else {
                    !(prev_row..=row).all(|i| {
                        let l = &doc.lines[i];
                        l.block == Block::Text
                            && l.item.is_none()
                            && l.quote_depth == line.quote_depth
                            && opening(&source[l.range.clone()]).is_none()
                            && !source[l.range.clone()]
                                .trim_matches(['>', ' ', '\t'])
                                .is_empty()
                    })
                };
                if split {
                    opens.clear();
                }
            }
            previous = Some((row, at));
            if let Some(i) = opens.iter().rposition(|(_, w, _)| *w == width) {
                let (start, _, n) = opens[i];
                opens.truncate(i);
                pairs.truncate(n);
                pairs.push((start, at, width));
            } else {
                opens.push((at, width, pairs.len()));
            }
        }
    }
    for (begin, end, width) in pairs {
        let first = doc.line_at(begin);
        let last = doc.line_at(end);
        let content = begin + width..end;
        let expression = source[content.clone()].to_owned();
        doc.push_span(
            Span {
                kind: Kind::Math {
                    display: width == 2,
                    expression,
                },
                content,
                range: begin..end + width,
                parent: None,
            },
            first..last + 1,
        );
    }
}

/// A widget can occupy more source than the TeX expression. In a block
/// quote its outside range starts before the first quote marker, while
/// editing preserves that marker and the closing delimiter's entire line.
#[derive(Debug)]
pub struct EquationTarget<'a> {
    pub range: Range<usize>,
    pub selection: Range<usize>,
    pub expression: &'a str,
    pub block: bool,
    pub display: bool,
}

#[derive(Debug)]
pub struct DiagramTarget<'a> {
    pub range: Range<usize>,
    pub source: &'a str,
    pub caret: usize,
    pub depth: u8,
}

impl Markdown {
    pub fn equation(&self, id: usize) -> Option<EquationTarget<'_>> {
        let span = self.spans.get(id)?;
        let Kind::Math {
            expression,
            display,
        } = &span.kind
        else {
            return None;
        };
        let first = self.line_at(span.range.start);
        let last = self.line_at(span.range.end);
        let block = matches!(self.lines[first].block,Block::Equation(i) if i==id);
        let mut range = span.range.clone();
        let mut selection = span.content.clone();
        if block {
            let prefix = &self.source[self.lines[first].range.start..span.range.start];
            let quoted = prefix.contains('>') && prefix.trim_matches([' ', '\t', '>']).is_empty();
            if quoted {
                range = self.lines[first].range.start..self.lines[last].range.end;
            }
            if last > first {
                selection.end = self.lines[last - 1].range.end;
                if selection.start < selection.end && selection.start == self.lines[first].range.end
                {
                    let line = &self.lines[first + 1];
                    selection.start = line.range.start;
                    if quoted {
                        let depth = prefix.matches('>').count();
                        if let Some(content) = stripped(self.text(first + 1), depth) {
                            selection.start = line.range.end - content.len();
                        }
                    }
                }
                selection.end = selection.end.max(selection.start);
            }
        }
        Some(EquationTarget {
            range,
            selection,
            expression,
            block,
            display: *display,
        })
    }

    pub fn diagram(&self, id: usize) -> Option<DiagramTarget<'_>> {
        let code = self.code.get(id)?;
        if !code.closed
            || !code.language.eq_ignore_ascii_case("mermaid")
            || code.lines.len() > 1002
            || code.body.trim().is_empty()
        {
            return None;
        }
        let first = code.lines.start;
        let last = code.lines.end - 1;
        let text = self.text(first);
        let mark = text.find(['~', '\x60'])?;
        let prefix = &text[..mark];
        let start = if prefix.trim_matches(['>', ' ', '\t']).is_empty() {
            0
        } else {
            mark
        };
        let range = self.lines[first].range.start + start..self.lines[last].range.end;
        if range.len() > 50_000
            && (range.len() > 150_000 || self.source[range.clone()].encode_utf16().count() > 50_000)
        {
            return None;
        }
        let line = &self.lines[first + 1].range;
        let body = code.body.split('\n').next().unwrap_or_default();
        let caret = if self.source[line.clone()].ends_with(body) {
            line.end - body.len()
        } else {
            line.start
        };
        Some(DiagramTarget {
            range,
            source: &code.body,
            caret,
            depth: prefix.matches('>').count().min(4) as u8,
        })
    }
}
