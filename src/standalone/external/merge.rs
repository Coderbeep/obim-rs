//! Same conservative line ownership as Obim's text-reconciliation.ts.
//! Merge whole hunks. Only then narrow the edit boundaries to remap the
//! receiving views without losing carets inside otherwise unchanged lines.
use super::super::tasks::note;
use obim_native_editor::Edit;
use std::path::Path;

const MAX_CELLS: usize = 1_000_000;
const MAX_LINES: usize = 200_000;

fn lines(mut text: &str) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    while !text.is_empty() {
        if parts.len() == MAX_LINES {
            return None;
        }
        let length = text.find(['\r', '\n']).map_or(text.len(), |at| {
            at + if text[at..].starts_with("\r\n") { 2 } else { 1 }
        });
        let (line, tail) = text.split_at(length);
        parts.push(line);
        text = tail;
    }
    Some(parts)
}

fn replacement(offset: usize, mut left: &str, mut right: &str, precise: bool) -> Edit {
    let mut start = offset;
    if precise {
        let common = |(a, b): &(char, char)| a == b;
        let prefix: usize = left
            .chars()
            .zip(right.chars())
            .take_while(common)
            .map(|(c, _)| c.len_utf8())
            .sum();
        start += prefix;
        left = &left[prefix..];
        right = &right[prefix..];
        let suffix: usize = left
            .chars()
            .rev()
            .zip(right.chars().rev())
            .take_while(common)
            .map(|(c, _)| c.len_utf8())
            .sum();
        left = &left[..left.len() - suffix];
        right = &right[..right.len() - suffix];
    }
    Edit::new(start..start + left.len(), right)
}

pub(super) fn edits(before: &str, after: &str, precise: bool) -> Vec<Edit> {
    if before == after {
        return Vec::new();
    }
    let (Some(a), Some(b)) = (lines(before), lines(after)) else {
        return vec![replacement(0, before, after, precise)];
    };
    let skip = a.iter().zip(&b).take_while(|(l, r)| l == r).count();
    let prefix = a[..skip].iter().map(|s| s.len()).sum::<usize>();
    let (a, b) = (&a[skip..], &b[skip..]);
    let tail = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(l, r)| l == r)
        .count();
    let suffix = a[a.len() - tail..].iter().map(|s| s.len()).sum::<usize>();
    let (a, b) = (&a[..a.len() - tail], &b[..b.len() - tail]);
    let width = b.len() + 1;
    if a.is_empty() || b.is_empty() || (a.len() + 1) * width > MAX_CELLS {
        return vec![replacement(
            prefix,
            &before[prefix..before.len() - suffix],
            &after[prefix..after.len() - suffix],
            precise,
        )];
    }
    let mut lengths = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let at = i * width + j;
            lengths[at] = if a[i] == b[j] {
                1 + lengths[at + width + 1]
            } else {
                lengths[at + width].max(lengths[at + 1])
            }
        }
    }
    let (mut i, mut j) = (0, 0);
    let (mut l, mut r) = (prefix, prefix);
    let mut result = Vec::new();
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            l += a[i].len();
            r += b[j].len();
            i += 1;
            j += 1;
            continue;
        }
        let (left, right) = (l, r);
        while (i < a.len() || j < b.len()) && !(i < a.len() && j < b.len() && a[i] == b[j]) {
            let at = i * width + j;
            if j < b.len() && (i == a.len() || lengths[at + 1] > lengths[at + width]) {
                r += b[j].len();
                j += 1;
            } else {
                l += a[i].len();
                i += 1;
            }
        }
        result.push(replacement(
            left,
            &before[left..l],
            &after[right..r],
            precise,
        ));
    }
    result
}

fn apply(base: &str, edits: &[Edit]) -> String {
    let mut result = String::with_capacity(base.len());
    let mut at = 0;
    for edit in edits {
        result.push_str(&base[at..edit.range.start.0]);
        result.push_str(&edit.insert);
        at = edit.range.end.0;
    }
    result.push_str(&base[at..]);
    result
}

pub(super) fn reconcile(path: &Path, base: &str, local: &str, remote: &str) -> Option<String> {
    if base == local || remote == local {
        return Some(remote.into());
    }
    if base == remote {
        return Some(local.into());
    }
    let mut changes = edits(base, local, false);
    let ours = changes.len();
    'next: for other in edits(base, remote, false) {
        for here in &changes[..ours] {
            if here == &other {
                continue 'next;
            }
            let (a, b) = (&here.range, &other.range);
            let overlap = if a.is_empty() || b.is_empty() {
                a.start <= b.end && b.start <= a.end
            } else {
                a.start < b.end && b.start < a.end
            };
            if overlap {
                return None;
            }
        }
        changes.push(other);
    }
    changes.sort_by_key(|e| e.range.start);
    let merged = apply(base, &changes);
    if crate::standalone::explorer::Kind::file(path) == crate::standalone::explorer::Kind::Canvas {
        return crate::standalone::canvas::valid(&merged).then_some(merged);
    }
    note::valid_merge(path, base, &merged).then_some(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn merge(base: &str, local: &str, remote: &str) -> Option<String> {
        reconcile(Path::new("log.md"), base, local, remote)
    }
    #[test]
    fn canvas_merges_disjoint_rows_but_rejects_duplicate_ids() {
        let path = Path::new("Plan.canvas");
        let base = include_str!("../../../tests/data/canvas-merge.json");
        let local = base.replace("Next clear night", "Thursday");
        let remote = base.replace("Reframe", "Crop");
        assert_eq!(
            reconcile(path, base, &local, &remote),
            Some(local.replace("Reframe", "Crop"))
        );
        let local = base.replace("\"id\":\"sky\"", "\"id\":\"collision\"");
        let remote = base.replace("\"id\":\"notes\"", "\"id\":\"collision\"");
        assert_eq!(reconcile(path, base, &local, &remote), None);
    }
    #[test]
    fn exact_line_and_utf8_edits_round_trip() {
        let inputs = [
            "",
            "one",
            "one\n",
            "a\r\nb\r\n",
            "a\rb\r",
            "😀\n你好",
            "a\na\nb\na\n",
            "📎abc😃",
            "🌊abc😃",
            "---\nkey: old # note\n---\nbody",
        ];
        for a in inputs {
            for b in inputs {
                for precise in [false, true] {
                    let diff = edits(a, b, precise);
                    assert_eq!(apply(a, &diff), b);
                    let snapshot = obim_native_editor::Session::new("test".into(), a).snapshot();
                    obim_native_editor::ViewChange::from_external(snapshot, &diff).unwrap();
                }
            }
        }
        assert_eq!(
            edits("📎abc😃", "🌊abc😃", true),
            vec![Edit::new(0..4, "🌊")]
        );
    }

    #[test]
    fn keep_terminators_independent_fields_and_adjacent_lines() {
        let base =
            "\u{feff}---\r\ntitle: Before # keep\r\ndue: 2026-11-10\r\n---\r\n\r\nOriginal body";
        let a = base.replace("Original body", "Local 😀");
        let b = base.replace("11-10", "11-12");
        assert_eq!(
            merge(base, &a, &b),
            Some(b.replace("Original body", "Local 😀"))
        );
        assert_eq!(merge(base, &a, &b), merge(base, &b, &a));
        assert_eq!(
            merge("a\nb\nc\n", "A\nb\nc\n", "a\nB\nc\n").unwrap(),
            "A\nB\nc\n"
        );
        assert_eq!(
            merge("a\nb\nc\nd\n", "A\nb\nc\nD\n", "A\nb\nC\nd\n").unwrap(),
            "A\nb\nC\nD\n"
        );
    }

    #[test]
    fn same_line_crossing_insertions_deletions_and_large_ambiguous_hunks_require_review() {
        for (base, ours, theirs) in [
            (
                "due: 2026-11-10\n",
                "due: 2026-11-11\n",
                "due: 2026-12-10\n",
            ),
            ("a\nb\n", "a\nours\nb\n", "a\ntheirs\nb\n"),
            ("a\nb\nc\n", "a\nc\n", "a\nB\nc\n"),
            ("a\nb\n", "a\nb\nours\n", "a\nB\n"),
        ] {
            assert_eq!(merge(base, ours, theirs), None);
            assert_eq!(merge(base, ours, ours).as_deref(), Some(ours));
            assert_eq!(merge(base, ours, base).as_deref(), Some(ours));
            assert_eq!(merge(base, base, theirs).as_deref(), Some(theirs));
        }
        let base = (0..1100)
            .map(|i| format!("before-{i}\n"))
            .collect::<String>();
        let after = base.replace("before", "after");
        assert_eq!(
            merge(&base, &after, &base.replace("before-500", "authored")),
            None
        );
        assert_eq!(apply(&base, &edits(&base, &after, true)), after);
    }

    #[test]
    fn disjoint_edits_cannot_break_the_task_or_frontmatter() {
        let base = "---\ntype: task\ntask-status: done\ntask-title: Observe\ntask-closed: 2026-11-09\n---\nbody\n";
        let a = base.replace("done", "open");
        let b = base.replace("11-09", "11-10");
        assert_eq!(merge(base, &a, &b), None);
        let b = base.replace("body", "notes");
        assert_eq!(
            merge(
                base,
                &base.replace("task-title: Observe", "task-title: ["),
                &b
            ),
            None
        );
        assert_eq!(
            merge(base, &base.replace("type: task", "type: note"), &b),
            None
        );
        assert!(merge(base, &base.replace("Observe", "Review"), &b).is_some());
    }
}
