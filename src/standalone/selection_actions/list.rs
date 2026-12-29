//! Preserve the outline of the selected lines. A child starts under the
//! parent's text column, which moves as an ordered marker grows from 9 to 10.
use super::{Action, Markdown};
use obim_native_editor::markdown::Block;
use std::{fmt::Write, ops::Range};

// Repeat the closest existing list within this section. Only consider
// top-level rows outside the selection, stopping at headings and code.
pub(super) fn nearby(doc: &Markdown, first: usize, last: usize) -> Option<Action> {
    let mut above = doc.lines[..first]
        .iter()
        .rev()
        .take_while(|l| l.block == Block::Text)
        .fuse();
    let mut below = doc.lines[last + 1..]
        .iter()
        .take_while(|l| l.block == Block::Text)
        .fuse();
    for _ in 0..32 {
        for line in [above.next(), below.next()].into_iter().flatten() {
            if let Some(item) = &line.item
                && item.parent.is_none()
                && line.quote.is_none()
            {
                return Some(if item.task.is_some() {
                    Action::Checklist
                } else if item.number.is_some() {
                    Action::NumberedList
                } else {
                    Action::BulletList
                });
            }
        }
    }
    None
}

struct Level<'a> {
    indent: &'a str,
    column: usize,
    count: usize,
}

// Markdown can join numbered lists even across a blank line. Continue
// an ordinary sequence, then check the actual ordinals after parsing.
pub(super) fn preceding_count(doc: &Markdown, first: usize) -> usize {
    let Some(i) = (0..first).rev().find(|&i| !doc.text(i).trim().is_empty()) else {
        return 0;
    };
    let Some(mut item) = doc.lines[i].item.as_ref() else {
        return 0;
    };
    while let Some(parent) = item.parent {
        let Some(root) = doc.lines[parent].item.as_ref() else {
            return 0;
        };
        item = root;
    }
    if doc.lines[i].quote.is_none()
        && doc.source[item.marker.clone()].ends_with('.')
        && item.number == Some(item.ordinal as u32 + 1)
    {
        item.ordinal + 1
    } else {
        0
    }
}

pub(super) fn rewrite(text: &str, action: Action, preceding: usize) -> Option<String> {
    if text.is_empty() || text.ends_with(['\r', '\n']) {
        return None;
    }
    let mut result = String::new();
    let mut levels: Vec<Level<'_>> = Vec::new();
    let mut child_column = 0;
    for row in text.split_inclusive('\n') {
        let body = row.trim_start_matches([' ', '\t']);
        let indent = &row[..row.len() - body.len()];
        let label = body.strip_suffix("\r\n").unwrap_or(body);
        if label.trim().is_empty()
            || label.contains('\r')
            || ["[ ]", "[x]", "[X]"].iter().any(|&marker| {
                label
                    .strip_prefix(marker)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
            })
        {
            return None;
        }
        // A dedent must return to a previous level. In particular, changing
        // tabs to spaces halfway through a group isn't a new sibling.
        if let Some(level) = levels.last() {
            if !indent.starts_with(level.indent) {
                let at = levels.iter().rposition(|l| l.indent == indent)?;
                levels.truncate(at + 1);
            }
        } else {
            if indent.len() > 3 || indent.contains('\t') {
                return None;
            }
            child_column = indent.len();
        }
        if levels.last().is_none_or(|l| l.indent != indent) {
            levels.push(Level {
                indent,
                column: child_column,
                count: if levels.is_empty() { preceding } else { 0 },
            });
        }
        let level = levels.last_mut()?;
        level.count += 1;
        result.extend(std::iter::repeat_n(' ', level.column));
        let start = result.len();
        match action {
            Action::BulletList | Action::Checklist => result.push_str("- "),
            Action::NumberedList => write!(result, "{}. ", level.count).ok()?,
            _ => return None,
        }
        child_column = level.column + (result.len() - start);
        // GFM checkboxes are item content, not part of the list marker.
        if action == Action::Checklist {
            result.push_str("[ ] ");
        }
        result.push_str(body);
    }
    Some(result)
}

/// Check the replacement in the surrounding document. Every selected row
/// must become an actual item, with the intended parent and marker type.
pub(super) fn valid(doc: &Markdown, range: Range<usize>, action: Action) -> bool {
    if range.is_empty() || doc.source.get(range.clone()).is_none() {
        return false;
    }
    let first = doc.line_at(range.start);
    let last = doc.line_at(range.end - 1);
    if doc.lines[first].range.start != range.start || doc.lines[last].range.end != range.end {
        return false;
    }
    let base = doc.text(first).bytes().take_while(|&b| b == b' ').count();
    (first..=last).all(|i| {
        let line = &doc.lines[i];
        let Some(item) = &line.item else { return false };
        let column = match item.parent {
            None => base,
            Some(parent) if (first..i).contains(&parent) => {
                let row = &doc.lines[parent];
                let Some(parent) = &row.item else {
                    return false;
                };
                parent.marker.end + 1 - row.range.start
            }
            _ => return false,
        };
        line.block == Block::Text
            && line.quote.is_none()
            && item.marker.start == line.range.start + column
            && !doc.source[item.content..line.range.end].trim().is_empty()
            && match action {
                Action::NumberedList => {
                    item.number == Some(item.ordinal as u32 + 1)
                        && item.task.is_none()
                        // Inserting before an existing sequence must not silently renumber it.
                        && doc.lists[item.list].last().is_some_and(|&row| row <= last)
                }
                Action::BulletList => item.number.is_none() && item.task.is_none(),
                Action::Checklist => item.number.is_none() && matches!(item.task, Some((_, false))),
                _ => false,
            }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::{BulletList, Checklist, NumberedList};
    use obim_native_editor::Session;

    fn check(text: &str, action: Action) -> bool {
        let prefix = "# Plan\r\n\r\n";
        let source = format!("{prefix}{text}\r\n\r\nAfter");
        let doc = Markdown::parse(&Session::new("probe".into(), &source).snapshot());
        valid(&doc, prefix.len()..prefix.len() + text.len(), action)
    }

    #[test]
    fn nested_items_keep_their_parent_payload_and_line_endings() {
        let input = "Plan\r\n  Café  \n  **Dates**\r\nReview\n  🗓";
        for (action, expected) in [
            (
                BulletList,
                "- Plan\r\n  - Café  \n  - **Dates**\r\n- Review\n  - 🗓",
            ),
            (
                NumberedList,
                "1. Plan\r\n   1. Café  \n   2. **Dates**\r\n2. Review\n   1. 🗓",
            ),
            (
                Checklist,
                "- [ ] Plan\r\n  - [ ] Café  \n  - [ ] **Dates**\r\n- [ ] Review\n  - [ ] 🗓",
            ),
        ] {
            let result = rewrite(input, action, 0).unwrap();
            assert_eq!(result, expected);
            assert!(check(&result, action));
        }
    }

    #[test]
    fn numbered_children_align_to_their_actual_parent_marker() {
        let source = format!("{}Root\n\tChild\n\t\tGrandchild\nFinal", "Row\n".repeat(9));
        let result = rewrite(&source, NumberedList, 0).unwrap();
        assert!(result.ends_with("10. Root\n    1. Child\n       1. Grandchild\n11. Final"));
        assert!(check(&result, NumberedList));
    }

    #[test]
    fn ambiguous_indents_and_incomplete_lists_are_not_accepted() {
        for input in [
            "",
            "A\n",
            "A\n  \nB",
            "A\n    B\n  C",
            "  A\nB",
            "A\n\tB\n  C",
            "[x] Done",
        ] {
            assert!(rewrite(input, Checklist, 0).is_none());
        }
        assert!(!check("1. A\n3. B", NumberedList));
        assert!(!check("- A\ncontinuation", BulletList));
        assert!(!check("1. A\n  1. B", NumberedList));
        assert!(!check("- [x] Done", Checklist));
        assert!(!check("- [ ] Pending", BulletList));
        assert!(!check("- [ ] Pending\n- Other", Checklist));
    }
}
