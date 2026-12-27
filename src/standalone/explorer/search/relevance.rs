//! Obim searches one quoted phrase with SQLite's trigram tokenizer.
//! Rank the complete filename + source page before merging name results.
use super::trigrams::case_class;
use std::{
    cmp::Ordering,
    collections::HashMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering as AtomicOrdering},
};

fn title_length(path: &Path) -> usize {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .count()
        .saturating_sub(2)
}

// Each field contributes one token per three consecutive Unicode scalars.
#[derive(Clone, Copy, Default)]
pub(super) struct Corpus {
    total: u64,
    documents: u64,
}

impl Corpus {
    pub fn add(&mut self, path: &Path, source_chars: usize) {
        self.documents += 1;
        self.total += title_length(path) as u64;
        self.total += source_chars.saturating_sub(2) as u64;
    }

    /// SQLite counts phrase matches before the task visibility filter.
    pub fn scorer(self, matches: usize) -> Scorer {
        let documents = self.documents.max(1) as f64;
        let hits = matches as f64;
        let idf = ((documents - hits + 0.5) / (hits + 0.5)).ln();
        Scorer {
            average: self.total.max(1) as f64 / documents,
            idf: if idf > 0. { idf } else { 1e-6 },
        }
    }
}

pub(super) struct Scorer {
    average: f64,
    idf: f64,
}

impl Scorer {
    pub fn rank(&self, path: &Path, source_chars: usize, frequency: usize) -> Relevance {
        let length = title_length(path) + source_chars.saturating_sub(2);
        // Keep SQLite FTS5's operation order on Apple Silicon. Reducing
        // this to an exact fraction creates ties that SQLite separates.
        let frequency = frequency as f64;
        let size = 0.75_f64.mul_add(length as f64 / self.average, 0.25);
        let weight = (2.2 * frequency) / 1.2_f64.mul_add(size, frequency);
        Relevance(-self.idf * weight)
    }
}

// A regex finds the first occurrence quickly. Count the rest with a
// prefix table so overlapping hits stay linear even on dense inputs. Only
// the query's simple case classes need storage, never the source alphabet.
pub(super) struct Phrase {
    chars: Vec<char>,
    prefix: Vec<usize>,
    non_ascii: HashMap<char, char>,
}

impl Phrase {
    pub fn new(phrase: &str) -> Self {
        let mut non_ascii = HashMap::new();
        let chars = phrase
            .chars()
            .map(|c| {
                let class = case_class(c);
                let canonical = class.ranges()[0].start();
                for range in class.ranges() {
                    for alias in range.start()..=range.end() {
                        if !alias.is_ascii() {
                            non_ascii.insert(alias, canonical);
                        }
                    }
                }
                canonical
            })
            .collect::<Vec<_>>();
        let mut prefix = vec![0; chars.len()];
        for i in 1..chars.len() {
            let mut j = prefix[i - 1];
            while j > 0 && chars[i] != chars[j] {
                j = prefix[j - 1];
            }
            prefix[i] = j + usize::from(chars[i] == chars[j]);
        }
        Self {
            chars,
            prefix,
            non_ascii,
        }
    }

    pub fn frequency(&self, text: &str, first: regex::Match<'_>, cancel: &AtomicBool) -> usize {
        let mut count = 1;
        let mut matched = self.prefix[self.chars.len() - 1];
        for (i, c) in text[first.end()..].chars().enumerate() {
            if i & 0x3fff == 0 && cancel.load(AtomicOrdering::Relaxed) {
                break;
            }
            let c = if c.is_ascii() {
                c.to_ascii_uppercase()
            } else {
                self.non_ascii.get(&c).copied().unwrap_or(c)
            };
            while matched > 0 && c != self.chars[matched] {
                matched = self.prefix[matched - 1];
            }
            if c == self.chars[matched] {
                matched += 1;
                if matched == self.chars.len() {
                    count += 1;
                    matched = self.prefix[matched - 1];
                }
            }
        }
        count
    }
}

#[derive(Clone, Copy)]
pub(super) struct Relevance(f64);

impl Relevance {
    pub fn compare(self, other: Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frequency(text: &str, query: &str) -> usize {
        let first = regex::RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()
            .unwrap()
            .find(text)
            .unwrap();
        Phrase::new(query).frequency(text, first, &AtomicBool::new(false))
    }

    #[test]
    fn counts_all_overlapping_unicode_phrases_including_dense_input() {
        assert_eq!(frequency("雪雪雪雪", "雪雪雪"), 2);
        assert_eq!(frequency(&"雪".repeat(2000), "雪雪雪"), 1998);
        assert_eq!(frequency("ΣςσςΣ", "ςςς"), 3);
        assert_eq!(frequency("SKsKſKs", "ſkſ"), 3);
        assert_eq!(frequency("ababababa", "ababa"), 3);
        assert_eq!(frequency("ababababa", "aba"), 4);
    }

    #[test]
    fn repeated_hits_win_at_similar_lengths_but_not_in_a_long_unrelated_source() {
        let mut corpus = Corpus::default();
        for path in ["A.md", "B.md", "C.md"] {
            corpus.add(Path::new(path), 80);
        }
        let scorer = corpus.scorer(2);
        let rank = |text: &str| {
            scorer.rank(
                Path::new("A.md"),
                text.chars().count(),
                frequency(text, "sky"),
            )
        };
        assert!(rank("Sky sky").compare(rank("sky was")).is_lt());
        assert!(
            rank("sky")
                .compare(rank(&format!("sky sky {}", "x".repeat(1000))))
                .is_lt()
        );
        assert!(rank("skylark").compare(rank("sky was")).is_eq());
    }
}
