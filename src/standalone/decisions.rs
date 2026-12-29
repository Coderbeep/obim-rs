//! Rank only actions the editor can currently perform and tag names already
//! stored in this workspace. Both the model and the built-in rules may abstain.
mod kev;
mod worker;
use super::{AppView, Context};
pub(super) use kev::{Status, status};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::HashMap};

impl AppView {
    // The native launch path opts into discovering the private worker. UI
    // fixtures and unit tests never start a model when loading preferences.
    pub(super) fn configure_decisions(&self, cx: &mut Context<Self>) {
        let enabled = self.decisions.kev && (self.decisions.selection || self.decisions.tags);
        kev::set_enabled(enabled);
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .spawn(async { kev::configure() })
                .await;
            let _ = app.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
}

pub(super) fn installed() -> bool {
    worker::installed()
}

pub(super) fn detect_installation() {
    worker::detect();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Preferences {
    pub selection: bool,
    pub tags: bool,
    pub kev: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            selection: true,
            tags: true,
            kev: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    NewTask,
    Extract,
    Checklist,
    NumberedList,
    Quote,
    Link,
    Equation,
}

// Give structural cues priority. A model should not turn a formula into a
// task, replace a clear checklist with a different action, or slow either down.
pub(super) fn rank_actions(text: &str, candidates: &[Action], kev: bool) -> Vec<Action> {
    use Action::*;
    let text = text.trim();
    let offer = |actions: &[Action]| {
        actions
            .iter()
            .copied()
            .filter(|a| candidates.contains(a))
            .take(2)
            .collect()
    };
    if candidates.is_empty() || text.is_empty() || !text.contains(char::is_alphanumeric) {
        return vec![];
    }
    let lower = text.to_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| lower.starts_with(p));
    if [('"', '"'), ('“', '”'), ('«', '»'), ('‘', '’'), ('「', '」')]
        .iter()
        .any(|&(open, close)| {
            let Some((before, quoted)) = text.split_once(open) else {
                return false;
            };
            quoted.contains(close)
                && (before.is_empty()
                    || before.trim_end().ends_with([',', ':'])
                        && quoted.split_whitespace().count() >= 3)
        })
        || starts(&["according to ", "as quoted by "])
    {
        return offer(&[Quote]);
    }
    let words = text.split_whitespace().count();
    let lines = text.lines().count();
    if lines > 1 {
        let compact = text
            .lines()
            .all(|l| !l.trim().is_empty() && l.split_whitespace().count() <= 14);
        if compact
            && (starts(&["first ", "first,", "step ", "1. ", "1) "])
                || lower
                    .lines()
                    .filter(|l| {
                        [" until ", " before ", " after ", " once ", " then "]
                            .iter()
                            .any(|cue| l.contains(cue))
                    })
                    .take(2)
                    .count()
                    == 2
                || lower.lines().skip(1).any(|l| {
                    let l = l.trim_start();
                    ["then ", "next,", "finally,", "step 2", "second,"]
                        .iter()
                        .any(|p| l.starts_with(p))
                }))
        {
            return offer(&[NumberedList, Checklist]);
        }
        if compact
            && !text.lines().all(|l| {
                l.trim_end().ends_with(['.', '?', '!']) && l.split_whitespace().count() > 5
            })
        {
            return offer(&[Checklist, NumberedList]);
        }
        return if words >= 12 {
            offer(&[Extract])
        } else {
            vec![]
        };
    }
    if text.contains("://")
        || starts(&[
            "www.", "mailto:", "git ", "curl ", "let ", "const ", "var ", "export ",
        ])
        || text.contains("==")
        || text.contains("=>")
    {
        return vec![];
    }
    if equation(text) {
        return offer(&[Equation]);
    }
    if text.contains('=') || text.contains(" --") {
        return vec![];
    }
    let question = text.ends_with('?');
    if starts(&[
        "please do not ",
        "please don't ",
        "please don’t ",
        "no need to ",
        "done:",
        "completed:",
        "cancelled:",
        "canceled:",
    ]) {
        return vec![];
    }
    if starts(&[
        "todo:",
        "to do:",
        "remember to ",
        "don't forget ",
        "don’t forget ",
        "i'll ",
        "i’ll ",
        "i will ",
        "i need to ",
        "we need to ",
        "we should ",
        "please ",
        "follow up ",
        "finish ",
        "send ",
        "review ",
        "check ",
        "buy ",
        "schedule ",
        "call ",
        "email ",
        "prepare ",
        "submit ",
        "fix ",
        "book ",
        "pay ",
        "pick up ",
        "remind me ",
        "write ",
        "renew ",
        "reply to ",
        "can you ",
        "could you ",
        "would you ",
        "will you ",
    ]) && (2..=28).contains(&words)
        && !matches!(
            lower.split_whitespace().nth(1),
            Some("is" | "was" | "are" | "were")
        )
    {
        return offer(&[NewTask, Checklist]);
    }
    if question && words >= 5 && starts(&["how ", "why ", "what ", "when ", "where "]) {
        return offer(&[Extract]);
    }
    // A phrase like “Ada Lovelace” is a better link label than arbitrary
    // short fragments. Keep ordinary single words and timestamps quiet.
    if words <= 10
        && !text.ends_with(['.', '?', '!', ':', ','])
        && text
            .split_whitespace()
            .filter(|s| s.starts_with(char::is_uppercase))
            .count()
            >= 2
        && text.split_whitespace().all(|s| {
            s.starts_with(char::is_uppercase)
                || matches!(
                    s,
                    "the" | "of" | "for" | "and" | "in" | "de" | "to" | "by" | "on" | "a" | "&"
                )
        })
    {
        return offer(&[Link]);
    }
    if kev && (2..=40).contains(&words) && text.chars().count() <= 320
        && (candidates.contains(&NewTask) || candidates.contains(&Checklist))
        && let Some(p) = kev::scores(text, [
            "Is this an instruction to perform an action or a plan to complete a specific task in the future?",
            "Is this an actionable to-do or reminder?",
        ].into_iter())
        && p[0] >= 0.70 && p[1] >= 0.68
    {
        return offer(&[NewTask, Checklist]);
    }
    if words >= 16 {
        return offer(&[Extract]);
    }
    vec![]
}

fn equation(text: &str) -> bool {
    if text.contains(['∫', '∑', '≈', '≤', '≥', '√', '±', '≠'])
        || text.contains("\\frac")
        || text.contains("\\sum")
    {
        return true;
    }
    let Some((lhs, rhs)) = text.split_once('=') else {
        return false;
    };
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    !lhs.is_empty()
        && !rhs.is_empty()
        && !rhs.contains('=')
        && (lhs.chars().count() <= 2
            || lhs.contains(['(', '+', '-', '*', '^', '/'])
            || lhs.starts_with('\\'))
        && !text.contains([';', '"'])
        && (!text.contains(['{', '}'])
            || ((text.contains("_{") || text.contains("^{"))
                && text.matches('{').count() == text.matches('}').count()))
        && text
            .split_whitespace()
            .all(|s| s.chars().filter(|c| c.is_alphabetic()).count() <= 5)
}

// Keep the topic and closing context without making a large paste monopolize
// inference. Literal matches still cover the entire 12,000-character excerpt.
fn topic_excerpt(body: &str) -> Cow<'_, str> {
    if body.len() <= 5_120 {
        return Cow::Borrowed(body);
    }
    let head = &body[..body.floor_char_boundary(4096)];
    let tail = &body[body.ceil_char_boundary(body.len() - 1024)..];
    Cow::Owned(format!("{head}\n…\n{tail}"))
}

fn tokens(value: &str) -> Vec<String> {
    super::explorer::property::normalize_workspace_property_text(value)
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '+' | '#'))
        .map(|s| s.trim_start_matches('#'))
        .filter(|s| !s.is_empty() && s.contains(char::is_alphanumeric))
        .map(str::to_owned)
        .collect()
}

// Bound inference after looking at the whole vocabulary. A compound tag
// needs a contiguous phrase for literal matching, not two unrelated words.
pub(super) fn rank_tags(body: &str, candidates: &[String], kev: bool) -> Vec<String> {
    if candidates.is_empty() || body.trim().is_empty() {
        return vec![];
    }
    let words = tokens(body);
    if words.is_empty() {
        return vec![];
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
    if !kev || result.len() >= 3 || (words.len() < 3 && body.trim().chars().count() < 12) {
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
    let threshold = if words.len() < 8 && body.trim().chars().take(49).count() <= 48 {
        0.90
    } else {
        0.75
    };
    if let Some(scores) = kev::scores(&topic_excerpt(body), questions) {
        let mut related: Vec<_> = remaining
            .iter()
            .zip(scores)
            .filter(|(_, p)| *p >= threshold)
            .collect();
        related.sort_by(|a, b| b.1.total_cmp(&a.1));
        result.extend(
            related
                .into_iter()
                .take(3 - result.len())
                .map(|(entry, _)| entry.0.clone()),
        );
    }
    result
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod bench;
