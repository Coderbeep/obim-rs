use super::{Diagnostic, Lexer, inspect};
use crate::{ByteOffset, Edit, SelectionSet};

const MAX_ADDED: usize = 32 * 1024 * 1024;
const MAX_CHANGES: usize = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Format,
    Minify,
}

fn line_ending(text: &str) -> &'static str {
    match text.find(['\r', '\n']).map(|i| &text[i..]) {
        Some(s) if s.starts_with("\r\n") => "\r\n",
        Some(s) if s.starts_with('\r') => "\r",
        _ => "\n",
    }
}

fn remap(edits: &[Edit], selections: &SelectionSet) -> SelectionSet {
    // All changes are disjoint, in pre-edit coordinates. Give the left end
    // of a selection and a caret right affinity. Leave new whitespace just
    // beyond the selected value outside the selection.
    let mut delta = 0isize;
    let offsets: Vec<_> = edits
        .iter()
        .map(|edit| {
            delta += edit.insert.len() as isize - (edit.range.end.0 - edit.range.start.0) as isize;
            delta
        })
        .collect();
    let map = |at: usize, right: bool| {
        let n = edits.partition_point(|edit| {
            edit.range.end.0 < at || edit.range.end.0 == at && (right || !edit.range.is_empty())
        });
        let mut mapped = at;
        if let Some(edit) = edits.get(n)
            && edit.range.start.0 < at
        {
            mapped = edit.range.start.0 + if right { edit.insert.len() } else { 0 };
        }
        ByteOffset(
            mapped
                .checked_add_signed(if n == 0 { 0 } else { offsets[n - 1] })
                .unwrap(),
        )
    };
    selections
        .map(|mut range| {
            let start = range.start();
            range.anchor.offset = map(range.anchor.offset.0, range.anchor.offset.0 == start);
            range.head.offset = map(range.head.offset.0, range.head.offset.0 == start);
            Ok(range)
        })
        .unwrap()
}

type Plan = (Vec<Edit>, SelectionSet);

/// A plan is produced only for valid JSON. None denotes the explicit
/// whitespace budget, whereas a no-op produces a plan with zero edits.
pub fn changes(
    source: &str,
    mode: Layout,
    selection: &SelectionSet,
) -> Result<Option<Plan>, Diagnostic> {
    inspect(source)?;
    let mut lexer = Lexer::new(source);
    let mut edits: Vec<Edit> = Vec::new();
    let mut prev = None;
    let mut depth = 0;
    let mut added = 0;
    let mut count = 0;
    let mut lines = vec![line_ending(source).to_owned()];
    let mut positions = selection
        .ranges()
        .iter()
        .flat_map(|s| [s.start(), s.end()])
        .peekable();
    let mut can_append = false;
    loop {
        let from = lexer.at;
        let token = lexer.token()?;
        let to = token.start;
        let c = source.as_bytes().get(to).copied();
        let closes = matches!(c, Some(b'}' | b']'));
        depth -= usize::from(closes);
        let insert = if mode == Layout::Minify {
            ""
        } else if c.is_none() {
            &lines[0]
        } else if prev == Some(b':') {
            " "
        } else if prev == Some(b',') || matches!(prev, Some(b'{' | b'[')) != closes {
            while lines.len() <= depth {
                lines.push(format!("{}  ", lines.last().unwrap()));
            }
            &lines[depth]
        } else {
            ""
        };
        if &source[from..to] != insert {
            count += 1;
            added += insert.len().saturating_sub(to - from);
            if count > MAX_CHANGES || added > MAX_ADDED {
                return Ok(None);
            }
            // Applying hundreds of thousands of tiny edits to a rope is
            // expensive. Coalesce only between endpoints, copying untouched
            // tokens byte for byte. Never join across a caret or selection.
            while positions.next_if(|p| *p < from).is_some() {
                can_append = false;
            }
            let clear = positions.peek().is_none_or(|p| *p > to);
            if clear && can_append && source.len().saturating_mul(count) > 4_000_000 {
                let last = edits.last_mut().unwrap();
                last.insert.push_str(&source[last.range.end.0..from]);
                last.insert.push_str(insert);
                last.range.end = ByteOffset(to);
            } else {
                edits.push(Edit::new(from..to, insert));
            }
            can_append = clear;
        }
        if c.is_none() {
            let mapped = remap(&edits, selection);
            return Ok(Some((edits, mapped)));
        }
        depth += usize::from(matches!(c, Some(b'{' | b'[')));
        prev = c;
    }
}
