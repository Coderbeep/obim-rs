//! Match the passage at a saved position without copying source strings into
//! preferences. This is a view hint only. The file always supplies the text.
use super::Position;
use ropey::Rope;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// Match Obim's eight ranges plus the independent top of the viewport.
const MAX_RANGES: usize = 8;
const WINDOW: usize = 96;
const SEARCH_LINES: usize = 4096;
const SEARCH_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct Anchors {
    bytes: usize,
    top: usize,
    // Source byte offset, byte column, fingerprint of the surrounding bytes.
    points: Vec<(usize, usize, u64)>,
}

fn fingerprint(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(Sha256::digest(bytes)[..8].try_into().unwrap())
}

fn sample(text: &Rope, start: usize) -> u64 {
    let mut snippet = [0; WINDOW];
    let len = WINDOW.min(text.len_bytes() - start);
    for (out, byte) in snippet.iter_mut().zip(text.bytes_at(start)) {
        *out = byte;
    }
    fingerprint(&snippet[..len])
}

impl Anchors {
    pub(super) fn capture(view: &Position, text: &Rope) -> Option<Self> {
        if text.len_bytes() == 0 || text.len_bytes() > SEARCH_BYTES {
            return None;
        }
        let top = text.line_to_byte(view.top.0.min(text.len_lines() - 1));
        let mut points = Vec::new();
        let mut record = |at: usize| {
            if !points.iter().any(|&(old, _, _)| old == at) {
                let col = at - text.line_to_byte(text.byte_to_line(at));
                points.push((at, col, sample(text, at.saturating_sub(32))));
            }
        };
        record(top);
        for (i, &(a, b)) in view.ranges.iter().enumerate() {
            if view.ranges.len() <= MAX_RANGES || i == view.primary {
                record(a);
                record(b);
            }
        }
        Some(Self {
            bytes: text.len_bytes(),
            top,
            points,
        })
    }

    // Runs on the restore worker. Unchanged notes need only small samples.
    // For updated files, first try the shift in file length, then search
    // nearby lines at the old column in case both ends of the file changed.
    pub(super) fn relocate(self, view: &mut Position, text: &Rope) {
        if self.bytes == 0
            || self.points.len() > MAX_RANGES * 2 + 1
            || text.len_bytes() > SEARCH_BYTES
        {
            return;
        }
        let mut contents = None;
        let mut moves = Vec::new();
        for (old, col, key) in self.points {
            if old > self.bytes || col > old {
                continue;
            }
            let start = old.saturating_sub(32);
            let len = WINDOW.min(self.bytes - start);
            if start <= text.len_bytes() && sample(text, start) == key {
                continue;
            }
            if text.len_bytes() < len {
                continue;
            }
            let source = contents.get_or_insert_with(|| text.to_string());
            let matches = |at: usize| {
                let Some(i) = at.checked_sub(old - start) else {
                    return false;
                };
                source.is_char_boundary(at)
                    && i <= source.len() - len
                    && fingerprint(&source.as_bytes()[i..i + len]) == key
            };
            let mut found = source
                .len()
                .checked_sub(self.bytes - old)
                .filter(|&at| matches(at));
            // Search outward, stopping once no line can improve the match.
            let line = text.byte_to_line((old - col).min(text.len_bytes()));
            for distance in 0..text.len_lines().min(SEARCH_LINES) {
                let mut closer = false;
                for row in [
                    line.checked_sub(distance),
                    (distance > 0).then_some(line + distance),
                ]
                .into_iter()
                .flatten()
                {
                    if row >= text.len_lines() {
                        continue;
                    }
                    let Some(at) = text.line_to_byte(row).checked_add(col) else {
                        continue;
                    };
                    if found.is_none_or(|best| at.abs_diff(old) < best.abs_diff(old)) {
                        closer = true;
                        if matches(at) {
                            found = Some(at)
                        }
                    }
                }
                if !closer && distance > 0 {
                    break;
                }
            }
            if let Some(at) = found {
                moves.push((old, at));
            }
        }
        let resolve = |pos| moves.iter().find(|(old, _)| *old == pos).map(|&(_, at)| at);
        if let Some(top) = resolve(self.top) {
            view.top.0 = text.byte_to_line(top);
        }
        for (a, b) in &mut view.ranges {
            *a = resolve(*a).unwrap_or(*a);
            *b = resolve(*b).unwrap_or(*b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn restore(original: &str, updated: &str, at: usize) -> usize {
        let mut view = Position {
            ranges: vec![(at, at)],
            ..Default::default()
        };
        let anchors = Anchors::capture(&view, &Rope::from_str(original)).unwrap();
        anchors.relocate(&mut view, &Rope::from_str(updated));
        view.ranges[0].0
    }

    #[test]
    fn prefers_nearest_repeated_passage_and_finds_inline_prefixes() {
        let line = "A repeated paragraph about the night sky. ".repeat(5);
        let source = format!("First\n{line}\n");
        let at = source.find(&line).unwrap() + 85;
        let intro = "Short preface.\n\n";
        let duplicated = format!("{intro}{source}{source}");
        // Aligning by file size alone would incorrectly jump to the last copy.
        assert_eq!(restore(&source, &duplicated, at), at + intro.len());
        let inline = "🌙  ";
        assert_eq!(
            restore(
                &source,
                &source.replacen(&line, &format!("{inline}{line}"), 1),
                at
            ),
            at + inline.len()
        );
        assert_eq!(restore(&source, &format!("{source}{source}"), at), at);
    }

    #[test]
    fn invalid_and_unmatched_fingerprints_keep_the_fallback_position() {
        let mut view = Position {
            ranges: vec![(2, 3)],
            ..Default::default()
        };
        let anchors = Anchors {
            bytes: usize::MAX,
            top: 1,
            points: vec![(1, usize::MAX, 1), (usize::MAX, 0, 2), (3, 2, 43)],
        };
        anchors.relocate(&mut view, &Rope::from_str("Short replacement"));
        assert_eq!(view.ranges, [(2, 3)]);
        assert_eq!(restore("Original note", "different note", 7), 7);
    }
}
