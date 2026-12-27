//! Search PDFKit's page string in literal and compatible forms. Only PDFKit
//! source offsets (UTF-16) cross back into selection and highlight geometry.
use regex::Regex;
use std::ops::Range;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Clone)]
pub(super) struct Query {
    literal: Regex,
    compatible: Regex,
}

fn dash(c: char) -> bool {
    matches!(
        c,
        '-' | '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' | '\u{ff0d}'
    )
}

pub(super) fn key(value: &str) -> String {
    let folded: String = value
        .nfkd()
        .filter(|&c| !is_combining_mark(c))
        .map(|c| if dash(c) { '-' } else { c })
        .nfkc()
        .collect();
    let value = if folded.trim().is_empty() {
        value
    } else {
        &folded
    };
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn pattern(value: &str) -> Option<Regex> {
    let literal = value
        .split_whitespace()
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(r"\s+");
    if literal.is_empty() || literal.len() > 4096 {
        return None;
    }
    regex::RegexBuilder::new(&literal)
        .case_insensitive(true)
        .build()
        .ok()
}

pub(super) fn query(value: &str) -> Option<Query> {
    let literal = pattern(value)?;
    let compatible = pattern(&key(value))?;
    Some(Query {
        literal,
        compatible,
    })
}

fn joins_line(after: &str) -> bool {
    let next = after.trim_start();
    let gap = &after[..after.len() - next.len()];
    gap.contains(['\n', '\r', '\u{2028}', '\u{2029}']) && next.starts_with(char::is_alphabetic)
}

// Expand a ligature or a mathematical letter to searchable characters, all
// pointing to the same complete source scalar, including combining marks.
fn projected(text: &str) -> impl Iterator<Item = (char, Range<usize>)> + '_ {
    let mut chars = text.char_indices().peekable();
    let mut offset = 0;
    let mut word = false;
    std::iter::from_fn(move || {
        loop {
            let (index, c) = chars.next()?;
            let start = offset;
            offset += c.len_utf16();
            if word && dash(c) && joins_line(&text[index + c.len_utf8()..]) {
                while let Some((_, space)) = chars.next_if(|(_, ch)| ch.is_whitespace()) {
                    offset += space.len_utf16();
                }
                word = false;
                continue;
            }
            word = c.is_alphanumeric();
            while let Some((_, mark)) = chars.next_if(|(_, ch)| is_combining_mark(*ch)) {
                offset += mark.len_utf16();
            }
            return Some((c, start..offset));
        }
    })
    .flat_map(|(c, span)| {
        c.nfkd()
            .filter(|&c| !is_combining_mark(c))
            .map(|c| if dash(c) { '-' } else { c })
            .nfkc()
            .map(move |c| (c, span.clone()))
    })
}

fn single(span: Range<usize>) -> Vec<Range<usize>> {
    std::iter::once(span).collect()
}

impl Query {
    pub(super) fn ranges(&self, text: &str, limit: usize) -> Vec<Vec<Range<usize>>> {
        let mut results = Vec::new();
        if limit == 0 {
            return results;
        }
        let (mut from, mut offset) = (0, 0);
        for found in self.literal.find_iter(text).take(limit) {
            let start = offset + text[from..found.start()].encode_utf16().count();
            from = found.end();
            offset = start + found.as_str().encode_utf16().count();
            let marks: usize = text[from..]
                .chars()
                .take_while(|&c| is_combining_mark(c))
                .map(char::len_utf16)
                .sum();
            results.push(single(start..offset + marks));
        }
        let same_pattern = self.literal.as_str() == self.compatible.as_str();
        if same_pattern && text.is_ascii() && !(text.contains('-') && text.contains(['\r', '\n'])) {
            return results;
        }

        // Revisit projected characters only on matching pages. This avoids
        // allocating an offset table for every UTF-8 byte in a long page.
        let folded: String = projected(text).map(|(ch, _)| ch).collect();
        if same_pattern && folded == text {
            return results;
        }
        let mut matches = self.compatible.find_iter(&folded).peekable();
        if matches.peek().is_none() {
            return results;
        }
        let literal_count = results.len();
        let mut position = 0;
        let mut spans: Vec<Range<usize>> = Vec::new();
        for (c, span) in projected(text) {
            let Some(found) = matches.peek() else { break };
            if position >= found.start() {
                if let Some(last) = spans.last_mut()
                    && span.start <= last.end
                {
                    last.end = span.end;
                } else {
                    // Omit a joined line's printed hyphen from the highlight.
                    spans.push(span);
                }
            }
            position += c.len_utf8();
            if position == found.end() {
                // Repeated letters in one printed ligature count as one hit.
                if results.len() == literal_count || results.last() != Some(&spans) {
                    results.push(std::mem::take(&mut spans));
                    if results.len() - literal_count == limit {
                        break;
                    }
                } else {
                    spans.clear();
                }
                matches.next();
            }
        }
        results.sort_by_key(|spans| (spans[0].start, spans.last().unwrap().end));
        results.dedup();
        results.truncate(limit);
        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatible_and_literal_hits_share_original_positions_in_page_order() {
        let text = "Itô Fokker–Planck ﬁeld Fokker-Planck";
        assert_eq!(query("Ito").unwrap().ranges(text, 8), [single(0..3)]);
        assert_eq!(query("Itô").unwrap().ranges(text, 8), [single(0..3)]);
        assert_eq!(query("field").unwrap().ranges(text, 8), [single(18..22)]);
        assert_eq!(
            query("Fokker-Planck").unwrap().ranges(text, 8),
            [single(4..17), single(23..36)]
        );
        assert_eq!(
            query("Fokker–Planck").unwrap().ranges(text, 1),
            [single(4..17)]
        );
        assert_eq!(
            query("value.*").unwrap().ranges("value+ value.*", 5),
            [single(7..14)]
        );
        assert_eq!(key("  Fôkker–Planck   ﬁeld "), key("Fokker-Planck field"));
    }

    #[test]
    fn line_end_hyphens_can_be_searched_literally_or_skipped() {
        let text = "vari-\r\n  ability varies";
        assert_eq!(
            query("variability").unwrap().ranges(text, 2),
            [vec![0..4, 9..16]]
        );
        assert_eq!(
            query("vari- ability").unwrap().ranges(text, 2),
            [single(0..16)]
        );
        for other in ["vari- ability", "vari-ability", "vari -\nability"] {
            assert!(query("variability").unwrap().ranges(other, 2).is_empty());
        }
        assert!(query("1234").unwrap().ranges("12-\n34", 1).is_empty());
    }

    #[test]
    fn supplementary_letters_ligatures_and_combining_marks_use_utf16() {
        let text = "A 😀 𝑥 ﬁ e\u{301} 😀";
        assert_eq!(
            query("😀").unwrap().ranges(text, 8),
            [single(2..4), single(13..15)]
        );
        assert_eq!(query("x").unwrap().ranges(text, 8), [single(5..7)]);
        assert_eq!(query("fi").unwrap().ranges(text, 8), [single(8..9)]);
        assert_eq!(query("e").unwrap().ranges(text, 8), [single(10..12)]);
        assert_eq!(query("xfi").unwrap().ranges("𝑥ﬁ", 8), [single(0..3)]);
        assert_eq!(query("f").unwrap().ranges("ﬀ", 8), [single(0..1)]);
        assert_eq!(
            query("f").unwrap().ranges("ﬀ ﬁ", 2),
            [single(0..1), single(2..3)]
        );
        assert_eq!(key("한글"), "한글");
        assert!(query("ᄒ").unwrap().ranges("한글", 2).is_empty());
        assert!(query("  ").is_none());
        assert!(query("x").unwrap().ranges(text, 0).is_empty());
    }
}
