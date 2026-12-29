//! Both picker fields rank only the workspace values left after filtering out assigned tags.
use super::kev;
use crate::standalone::explorer::property::normalize_workspace_property_text;
use std::{borrow::Cow, collections::HashMap};

// Keep the topic and closing context without making a large paste monopolize
// inference. Literal matches still cover the entire 12,000-character excerpt.
pub(super) fn topic_excerpt(body: &str) -> Cow<'_, str> {
    if body.len() <= 5_120 {
        return Cow::Borrowed(body);
    }
    let head = &body[..body.floor_char_boundary(4096)];
    let tail = &body[body.ceil_char_boundary(body.len() - 1024)..];
    Cow::Owned(format!("{head}\n…\n{tail}"))
}

fn tokens(value: &str) -> Vec<String> {
    normalize_workspace_property_text(value)
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '+' | '#'))
        .map(|s| s.trim_start_matches('#'))
        .filter(|s| !s.is_empty() && s.contains(char::is_alphanumeric))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
pub(in crate::standalone) fn rank_tags(
    body: &str,
    candidates: &[String],
    kev: bool,
) -> Vec<String> {
    rank_note_tags("", body, candidates, kev)
}

// A compound tag must be a contiguous phrase in the title or in the body.
// The blank token prevents phrases spanning the boundary between the two.
pub(in crate::standalone) fn rank_note_tags(
    title: &str,
    body: &str,
    candidates: &[String],
    kev: bool,
) -> Vec<String> {
    if candidates.is_empty() || body.trim().is_empty() {
        return vec![];
    }
    let mut words = tokens(body);
    if words.is_empty() {
        return vec![];
    }
    let body_words = words.len();
    let title = title.trim();
    let title_words = tokens(title);
    let include_title = !title_words.is_empty()
        && !title.contains(char::is_control)
        && tokens(body.trim_start().lines().next().unwrap_or_default()) != title_words;
    if include_title {
        words.push(String::new());
        words.extend(title_words);
    }
    let mut positions = HashMap::new();
    for (i, word) in words.iter().enumerate() {
        positions
            .entry(word.as_str())
            .or_insert_with(Vec::new)
            .push(i);
    }
    let mut ranked = Vec::new();
    for tag in candidates {
        if tag.len() > 160 || tag.contains(char::is_control) {
            continue;
        }
        let parts = tokens(tag);
        let Some(first) = parts.first() else { continue };
        let matches = parts
            .iter()
            .filter(|s| positions.contains_key(s.as_str()))
            .count();
        let hits = positions.get(first.as_str()).map_or(0, |indices| {
            indices
                .iter()
                .filter(|&&i| words[i..].starts_with(&parts))
                .count()
        });
        ranked.push((tag, (hits > 0, matches, hits)));
    }
    ranked.sort_by_key(|(_, score)| std::cmp::Reverse(*score));
    let mut result: Vec<_> = ranked
        .iter()
        .take_while(|(_, score)| score.0)
        .take(3)
        .map(|(tag, _)| (*tag).clone())
        .collect();
    if !kev || result.len() >= 3 || (body_words < 3 && body.trim().chars().count() < 12) {
        return result;
    }
    // Protect strong literal matches, then look for topics whose exact
    // names aren't in the note. Don't translate or create new tags.
    let mut budget = 1536usize;
    let remaining: Vec<_> = ranked
        .iter()
        .skip(result.len())
        .take(32)
        .take_while(|(tag, _)| {
            if let Some(left) = budget.checked_sub(tag.len()) {
                budget = left;
                true
            } else {
                false
            }
        })
        .collect();
    if remaining.is_empty() {
        return result;
    }
    let questions = remaining
        .iter()
        .map(|(tag, _)| format!("Is this note about {tag}?"));
    // A few words rarely distinguish a broad topic from an incidental one.
    // Keep literal hits, but require much stronger evidence to infer a topic.
    let threshold = if body_words < 8 && body.trim().chars().take(49).count() <= 48 {
        0.90
    } else {
        0.75
    };
    let context = if include_title {
        Cow::Owned(format!("{title}\n\n{body}"))
    } else {
        Cow::Borrowed(body)
    };
    if let Some(scores) = kev::scores(&topic_excerpt(&context), questions)
        && let Some(i) = strongest(&scores, threshold)
    {
        result.push(remaining[i].0.clone());
    }
    result
}

// Add at most one semantic match, even if Kev rates several related topics
// highly. On a tie keep the earliest candidate in the stable picker order.
fn strongest(scores: &[f64], threshold: f64) -> Option<usize> {
    scores
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, score)| **score >= threshold)
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_the_title_once_and_keep_compound_matches_within_a_field() {
        let options = ["Astronomy", "Orbit", "Data Science"].map(String::from);
        assert_eq!(
            rank_note_tags("Orbit", "Astronomy is fun.", &options, false),
            ["Astronomy", "Orbit"]
        );
        assert_eq!(
            rank_note_tags("ORBIT", "\n# Orbit\nAstronomy is fun.", &options, false),
            ["Astronomy", "Orbit"]
        );
        assert!(rank_note_tags("Data", "Science is fun.", &options, false).is_empty());
        assert!(rank_note_tags("Orbit", "  ", &options, false).is_empty());
        assert!(rank_note_tags("Orbit", "# !!!", &options, false).is_empty());
    }

    #[test]
    fn semantic_match_is_optional_and_ties_preserve_order() {
        assert_eq!(strongest(&[0.76, 0.94, 0.94, 0.82], 0.75), Some(1));
        assert_eq!(strongest(&[0.8, 0.89], 0.90), None);
        assert_eq!(strongest(&[0.7, 0.9], 0.90), Some(1));
    }
}
