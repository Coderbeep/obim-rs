//! Quick Open scores each word independently against the title and relative
//! path. A word may match the folder while another matches the filename.
use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences};
use std::{cmp::Ordering, path::Path, sync::LazyLock};

fn filename_collator(identifier: &str) -> Option<CollatorBorrowed<'static>> {
    // Foundation can report a legacy ICU ID such as sv_SE@calendar=gregorian.
    let tag = identifier.split('@').next()?.replace('_', "-");
    let locale = tag.parse::<icu_locale_core::Locale>().ok()?;
    Collator::try_new(CollatorPreferences::from(locale), Default::default()).ok()
}

// Filename ties use the renderer's localeCompare. The independent full-text
// page uses SQLite's ASCII-only NOCASE ordering instead.
pub(super) fn compare_paths(a: &Path, b: &Path) -> Ordering {
    static COLLATION: LazyLock<Option<CollatorBorrowed<'static>>> = LazyLock::new(|| {
        #[cfg(target_os = "macos")]
        {
            let locale = objc2_foundation::NSLocale::currentLocale().localeIdentifier();
            if let Some(collator) = filename_collator(&locale.to_string()) {
                return Some(collator);
            }
        }
        filename_collator("en")
    });
    COLLATION.as_ref().map_or_else(
        || a.cmp(b),
        |collator| {
            collator
                .compare(&a.to_string_lossy(), &b.to_string_lossy())
                .then_with(|| a.cmp(b))
        },
    )
}

fn boundary(c: char) -> bool {
    matches!(c, '/' | '\\' | '-' | '_' | ' ' | '.')
}

fn field_score(term: &str, text: &str) -> Option<usize> {
    // The renderer scores UTF-16 code units. GPUI highlighting below still
    // uses complete Unicode scalars and original UTF-8 byte ranges.
    let mut wanted = term.encode_utf16();
    let mut next = wanted.next()?;
    let mut first = None;
    let mut previous = None;
    let mut sequence = 0;
    let mut score = 0;
    let mut after_boundary = false;
    for (index, c) in text.encode_utf16().enumerate() {
        if c == next {
            let start = *first.get_or_insert(index);
            sequence = if index > 0 && previous == Some(index - 1) {
                sequence + 1
            } else {
                0
            };
            score += 10 + sequence * 6;
            if index == 0 {
                score += 18;
            } else if after_boundary {
                score += 12;
            }
            previous = Some(index);
            let Some(ch) = wanted.next() else {
                let length = text.encode_utf16().count();
                let matched = term.encode_utf16().count();
                let gaps = index + 1 - start - matched;
                score += 24usize.saturating_sub(gaps * 2)
                    + 12usize.saturating_sub(start)
                    + 20usize.saturating_sub(length);

                // A later contiguous word can beat the greedy subsequence.
                if let Some(offset) = text.find(term) {
                    let before = &text[..offset];
                    let bonus = if offset == 0 {
                        30
                    } else if before.ends_with(boundary) {
                        25
                    } else {
                        0
                    };
                    let contiguous = 140
                        + bonus
                        + 30usize.saturating_sub(before.encode_utf16().count() * 2)
                        + 20usize.saturating_sub(length - matched);
                    score = score.max(contiguous);
                }
                return Some(score);
            };
            next = ch;
        }
        after_boundary = char::from_u32(u32::from(c)).is_some_and(boundary);
    }
    None
}

pub(super) fn score(terms: &[&str], title: &str, path: &str) -> Option<usize> {
    let mut total = 0;
    for term in terms {
        let title = field_score(term, title).map(|score| score * 6);
        let path = field_score(term, path).map(|score| score * 3);
        total += title.max(path)?;
    }
    Some(total + 50usize.saturating_sub(path.encode_utf16().count()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranking_rewards_filename_words_and_allows_out_of_order_path_terms() {
        assert_eq!(field_score("proj", "project plan"), Some(212));
        assert_eq!(field_score("prj", "project plan"), Some(96));
        assert!(field_score("plan", "a-plan") > field_score("plan", "axplan"));
        let terms = ["proj"];
        assert!(
            score(&terms, "project plan", "archive/project plan.md")
                > score(&terms, "notes", "projects/notes.md")
        );
        let terms = ["pln", "arch"];
        assert!(score(&terms, "plan", "archive/plan.md").is_some());
        assert_eq!(score(&terms, "plan", "projects/plan.md"), None);
    }

    #[test]
    fn filename_scoring_and_ties_use_renderer_units_and_collation() {
        assert_eq!(field_score("sky", "🌌 sky"), Some(206));
        assert_eq!(field_score("sky", "🌌 sky"), field_score("sky", "ab sky"));
        assert!(compare_paths(Path::new("A sky.md"), Path::new("Z sky.md")).is_lt());
        assert_eq!(
            obim_native_editor::ui::search::ranges("🌌 sky", "sky").as_slice(),
            std::slice::from_ref(&(5..8))
        );
    }

    #[test]
    fn tied_filename_order_follows_the_macos_locale() {
        let compare = |language| {
            filename_collator(language)
                .unwrap()
                .compare("Å sky.md", "Z sky.md")
        };
        assert!(compare("en_US").is_lt());
        assert!(compare("sv_SE@calendar=gregorian").is_gt());
        assert!(compare("sv-SE").is_gt());
        assert!(filename_collator("!invalid!").is_none());
    }
}
