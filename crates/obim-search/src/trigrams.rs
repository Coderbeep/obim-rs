//! A bounded Bloom filter per note. A missing trigram rules a note out.
//! Positive answers always go through the ordinary literal search.
use regex_syntax::hir::{ClassUnicode, ClassUnicodeRange};
use std::collections::HashMap;

pub(super) fn case_class(c: char) -> ClassUnicode {
    let mut class = ClassUnicode::new([ClassUnicodeRange::new(c, c)]);
    class.case_fold_simple();
    class
}

#[derive(Default)]
pub(super) struct Fold {
    non_ascii: HashMap<char, char>,
}

impl Fold {
    // Use the same simple case classes as regex. Lowercasing alone would
    // lose matches like Σ/ς, K/K, S/ſ and ß/ẞ. ASCII maps to the first
    // member of its class without constructing a Unicode range.
    fn canonical(&mut self, c: char) -> char {
        if c.is_ascii() {
            return c.to_ascii_uppercase();
        }
        *self
            .non_ascii
            .entry(c)
            .or_insert_with(|| case_class(c).ranges()[0].start())
    }

    fn grams<'a>(&'a mut self, text: &'a str) -> impl Iterator<Item = Gram> + 'a {
        // Three Unicode scalar values occupy 63 bits. Mix the rolling key
        // once to pick three bit positions in a power-of-two table.
        let mut key = 0u64;
        text.chars()
            .map(move |c| {
                key = ((key << 21) | self.canonical(c) as u64) & (u64::MAX >> 1);
                key
            })
            .skip(2)
            .map(|key| {
                let x = key.wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let mixed = (x ^ (x >> 32)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                Gram([mixed as u16, (mixed >> 16) as u16, (mixed >> 32) as u16])
            })
    }
}

struct Gram([u16; 3]);

pub(super) struct Probe(Vec<Gram>);

impl Probe {
    pub fn new(query: &str) -> Self {
        Self(Fold::default().grams(query).collect())
    }
}

pub(super) struct Signature(Box<[u64]>);

impl Signature {
    pub fn bytes_for(text_bytes: usize) -> usize {
        // Up to 65,536 bits. Saturation only increases verification reads.
        text_bytes.div_ceil(4).clamp(64, 8192).next_power_of_two()
    }

    pub fn new(text: &str, fold: &mut Fold, bytes: usize) -> Self {
        debug_assert!(bytes.is_power_of_two() && (64..=8192).contains(&bytes));
        let mask = bytes * 8 - 1;
        let mut words = vec![0u64; bytes / 8];
        for gram in fold.grams(text) {
            for bit in gram.0 {
                let bit = bit as usize & mask;
                words[bit / 64] |= 1 << (bit % 64);
            }
        }
        Self(words.into_boxed_slice())
    }

    pub fn bytes(&self) -> usize {
        std::mem::size_of_val(&*self.0)
    }

    // A smaller table uses the low bits of the same positions. Folding
    // corresponding words together avoids rereading unchanged documents
    // when the library grows past a memory threshold.
    pub fn reduce(&self, bytes: usize) -> Self {
        let mut words = vec![0; bytes / 8];
        for part in self.0.chunks_exact(words.len()) {
            for (dst, src) in words.iter_mut().zip(part) {
                *dst |= src;
            }
        }
        Self(words.into_boxed_slice())
    }

    pub fn allows(&self, query: &Probe) -> bool {
        let mask = self.0.len() * 64 - 1;
        query.0.iter().all(|gram| {
            gram.0.iter().all(|&bit| {
                let bit = bit as usize & mask;
                self.0[bit / 64] & (1 << (bit % 64)) != 0
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_admit_exact_regex_case_classes_and_punctuation() {
        let text = "A quick Straße, ſky Kit. Σίγμα ςςς. Звёздное небо. 月の光。x*y\nz.";
        let signature = Signature::new(text, &mut Fold::default(), 512);
        for term in [
            "straẞe",
            "SKY kit",
            "ΣΣΣ",
            "ЗВЁЗДНОЕ",
            "月の光",
            "X*y\nZ",
            "it.",
            "a q",
            "",
        ] {
            let pattern = regex::RegexBuilder::new(&regex::escape(term))
                .case_insensitive(true)
                .build()
                .unwrap();
            assert!(pattern.is_match(text), "{term}");
            assert!(signature.allows(&Probe::new(term)), "{term}");
            assert!(signature.reduce(64).allows(&Probe::new(term)), "{term}");
        }
        assert!(!signature.allows(&Probe::new("not in this note")));
    }
}
