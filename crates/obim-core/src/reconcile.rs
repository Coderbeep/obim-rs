//! Reconcile whole-line changes before narrowing their byte ranges. This
//! preserves carets in unchanged text without merging conflicting lines.
use crate::Edit;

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

pub(crate) fn replacement(offset: usize, mut left: &str, mut right: &str, precise: bool) -> Edit {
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

/// Produce a bounded diff for mapping selections and history through an
/// external revision. Each edit is in UTF-8 bytes of the original source.
pub fn edits(before: &str, after: &str) -> Vec<Edit> {
    diff(before, after, true)
}

fn diff(before: &str, after: &str, precise: bool) -> Vec<Edit> {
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

/// Combine disjoint changes. If either side can be taken verbatim, return it
/// directly. Otherwise the host must validate the newly combined document
/// (for example, two independent changes might create duplicate canvas IDs).
/// Conflicting edits and invalid combinations return None for manual review.
pub fn merge(
    base: &str,
    local: &str,
    remote: &str,
    validate: impl FnOnce(&str) -> bool,
) -> Option<String> {
    if base == local || remote == local {
        return Some(remote.into());
    }
    if base == remote {
        return Some(local.into());
    }
    let mut changes = diff(base, local, false);
    let ours = changes.len();
    'next: for other in diff(base, remote, false) {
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
    validate(&merged).then_some(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merge(base: &str, local: &str, remote: &str) -> Option<String> {
        super::merge(base, local, remote, |_| true)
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
                    let diff = diff(a, b, precise);
                    assert_eq!(apply(a, &diff), b);
                    let snapshot = crate::Session::new("test".into(), a).snapshot();
                    crate::ViewChange::from_external(snapshot, &diff).unwrap();
                }
            }
        }
        assert_eq!(edits("📎abc😃", "🌊abc😃"), vec![Edit::new(0..4, "🌊")]);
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
        assert_eq!(apply(&base, &edits(&base, &after)), after);
    }
}
