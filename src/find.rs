//! Derived, literal case-insensitive search. Source offsets always refer to the original rope.
use crate::{EditorError, Revision, Selection, SelectionSet, Session, Snapshot};
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

// Fold final sigma with medial sigma, as Quick Open does. Lowercasing a
// complete query would otherwise produce ς where the source scalar Σ gives σ.
fn lowercase(c: char) -> std::char::ToLowercase {
    (if c == 'ς' { 'σ' } else { c }).to_lowercase()
}

fn folded_scalar_len(scalar: char, sensitive: bool) -> usize {
    if scalar.is_ascii() {
        1
    } else if sensitive {
        scalar.nfkd().map(char::len_utf8).sum()
    } else {
        scalar.nfkd().flat_map(lowercase).map(char::len_utf8).sum()
    }
}

/// CodeMirror's document model normalizes all line endings to one LF.
fn searchable(text: ropey::RopeSlice<'_>) -> impl Iterator<Item = (char, usize)> + '_ {
    let mut chars = text.chars().peekable();
    std::iter::from_fn(move || {
        let c = chars.next()?;
        if c == '\r' {
            let pair = chars.next_if_eq(&'\n').is_some();
            Some(('\n', 1 + usize::from(pair)))
        } else {
            Some((c, c.len_utf8()))
        }
    })
}

#[derive(Default)]
pub struct FindResults {
    key: Option<(Revision, ropey::Rope, String)>,
    pub ranges: Vec<Range<usize>>,
}
impl FindResults {
    pub fn current(&self, snapshot: &Snapshot, query: &str) -> bool {
        self.key.as_ref().is_some_and(|(revision, source, old)| {
            *revision == snapshot.revision && source.is_instance(snapshot.text()) && old == query
        })
    }
    /// Ranges are sorted and non-overlapping. A visible line needs only its
    /// own results, even on a note with hundreds of thousands of matches.
    pub fn intersecting(&self, range: Range<usize>) -> &[Range<usize>] {
        if range.is_empty() {
            return &[];
        }
        let first = self.ranges.partition_point(|r| r.end <= range.start);
        let last = self.ranges.partition_point(|r| r.start < range.end);
        &self.ranges[first..last]
    }
    pub fn update(&mut self, snapshot: &Snapshot, query: &str) {
        if self.current(snapshot, query) {
            return;
        }
        self.key = Some((snapshot.revision, snapshot.text().clone(), query.to_owned()));
        self.ranges.clear();
        if query.is_empty() {
            return;
        }
        visit_matches(snapshot.text().slice(..), query, false, |r| {
            self.ranges.push(r);
            true
        });
    }
    /// Search forward from the end or backward from the beginning of a
    /// selection. Do not select a result that straddles the caret.
    pub fn step(&self, selection: Range<usize>, backwards: bool) -> Option<Range<usize>> {
        if backwards {
            let i = self.ranges.partition_point(|r| r.end <= selection.start);
            self.ranges[..i].last().or(self.ranges.last()).cloned()
        } else {
            let i = self.ranges.partition_point(|r| r.start < selection.end);
            self.ranges.get(i).or(self.ranges.first()).cloned()
        }
    }
    pub fn next(&self, at: usize, backwards: bool) -> Option<Range<usize>> {
        let matches = &self.ranges;
        if backwards {
            let count = matches.partition_point(|r| r.start < at);
            matches[..count].last().or(matches.last())
        } else {
            matches
                .get(matches.partition_point(|r| r.start <= at))
                .or(matches.first())
        }
        .cloned()
    }
}

fn visit_matches(
    source: ropey::RopeSlice<'_>,
    query: &str,
    sensitive: bool,
    mut visit: impl FnMut(Range<usize>) -> bool,
) {
    let query = query.replace("\r\n", "\n").replace('\r', "\n");
    let needle: String = if sensitive {
        query.nfkd().collect()
    } else {
        query.nfkd().flat_map(lowercase).collect()
    };
    let mut folded = String::with_capacity(source.len_bytes());
    for (scalar, _) in searchable(source) {
        if scalar.is_ascii() {
            folded.push(if sensitive {
                scalar
            } else {
                scalar.to_ascii_lowercase()
            });
        } else if sensitive {
            folded.extend(scalar.nfkd());
        } else {
            folded.extend(scalar.nfkd().flat_map(lowercase));
        }
    }
    let mut scalars = searchable(source);
    let (mut original_start, mut original_end, mut folded_end) = (0, 0, 0);
    // Match offsets advance monotonically; retain the scalar for partial expansion matches.
    let mut project = |offset| {
        while folded_end <= offset {
            let (scalar, bytes) = scalars.next().expect("match offset within folded source");
            original_start = original_end;
            original_end += bytes;
            folded_end += folded_scalar_len(scalar, sensitive);
        }
        original_start..original_end
    };
    let mut last_end = 0;
    for (start, value) in folded.match_indices(&needle) {
        let range = project(start).start..project(start + value.len() - 1).end;
        if range.start >= last_end {
            last_end = range.end;
            if !visit(range) {
                break;
            }
        }
    }
}

fn word_at(text: &str, at: usize) -> Selection {
    // CodeMirror categorizes grapheme clusters on either side of the
    // cursor. A combining mark belongs to its base, not to the next word.
    let word = |cluster: &&str| cluster.chars().any(|c| c == '_' || c.is_alphanumeric());
    let a = at
        - text[..at]
            .graphemes(true)
            .rev()
            .take_while(word)
            .map(str::len)
            .sum::<usize>();
    let b = at
        + text[at..]
            .graphemes(true)
            .take_while(word)
            .map(str::len)
            .sum::<usize>();
    Selection::range(a, b)
}

impl Session {
    /// Case-sensitive occurrence commands use the same normalized source
    /// offsets as Find. Adding an occurrence preserves the original primary
    /// range and returns the newly added one for scrolling.
    pub fn select_occurrence(&mut self, all: bool) -> Result<Option<Range<usize>>, EditorError> {
        let snapshot = self.snapshot();
        let text = snapshot.text().to_string();
        let prefix = self.protected_prefix();
        let mut set = self.selections().clone();
        if set.ranges().iter().any(|s| s.is_empty()) {
            set = set.map(|s| Ok(word_at(&text, s.head.offset.0)))?;
            if !all || set.primary().is_empty() {
                let target = set.primary().bytes();
                self.select_many(snapshot.revision, set)?;
                return Ok(Some(target));
            }
        }
        let current = set.primary();
        let query = &text[current.bytes()];
        if query.is_empty() || set.ranges().iter().any(|s| &text[s.bytes()] != query) {
            return Ok(None);
        }
        let mut reveal = None;
        if all {
            let mut values = vec![];
            let mut main = 0;
            visit_matches(snapshot.text().byte_slice(prefix..), query, true, |local| {
                let r = prefix + local.start..prefix + local.end;
                if r.start == current.start() {
                    main = values.len();
                }
                values.push(Selection::range(r.start, r.end));
                values.len() <= 1000
            });
            if values.is_empty() || values.len() > 1000 {
                return Ok(None);
            }
            set = SelectionSet::new(values, main)?;
            reveal = Some(set.primary().bytes());
        } else {
            let full = word_at(&text, current.head.offset.0).bytes() == current.bytes();
            let last = *set.ranges().last().unwrap();
            // The forward scan starts exactly after the final selection.
            // A match starting earlier could otherwise consume its prefix.
            for scope in [last.end()..text.len(), prefix..last.start()] {
                if scope.is_empty() {
                    continue;
                }
                let base = scope.start;
                visit_matches(snapshot.text().byte_slice(scope), query, true, |local| {
                    let r = base + local.start..base + local.end;
                    if base == prefix
                        && (r.end >= last.start()
                            || set
                                .touching(&r)
                                .iter()
                                .any(|s| s.start() < r.end && s.end() > r.start))
                    {
                        return true;
                    }
                    // Reject embedded hits before scanning a whole word.
                    // Otherwise finding "a" in a long run of 'a' is quadratic.
                    if full
                        && (text[..r.start].ends_with(|c: char| c == '_' || c.is_alphanumeric())
                            || word_at(&text, r.start).bytes() != r)
                    {
                        return true;
                    }
                    reveal = Some(r);
                    false
                });
                if reveal.is_some() {
                    break;
                }
            }
            let Some(found) = reveal else { return Ok(None) };
            set = set.add(Selection::range(found.start, found.end), false);
            reveal = Some(found);
        }
        self.select_many(snapshot.revision, set)?;
        Ok(reveal)
    }
}
