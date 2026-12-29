//! The editor provides the available actions. A local System One server
//! can rank those choices without generating text.
mod kev;
pub(super) use kev::last_response;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Preferences {
    pub selection: bool,
    pub kev: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            selection: true,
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

impl Action {
    fn question(self) -> &'static str {
        match self {
            Self::NewTask => {
                "Does this selection describe a specific, unfinished task or commitment?"
            }
            Self::Extract => {
                "Does this passage develop a self-contained topic worth extracting to a separate note?"
            }
            Self::Checklist => {
                "Is this a to-do item or a list of items to check off, one per line?"
            }
            Self::NumberedList => "Are these lines consecutive steps of an ordered procedure?",
            Self::Quote => "Is this a quotation from a source or another speaker?",
            Self::Link => "Is this a named reference or resource suitable as a link label?",
            Self::Equation => "Is this a mathematical expression suitable for equation formatting?",
        }
    }
}

pub(super) fn rank_actions(text: &str, candidates: &[Action], kev: bool) -> Vec<Action> {
    let text = text.trim();
    if candidates.is_empty() || text.is_empty() {
        return Vec::new();
    }
    if kev && let Some(picks) = kev::rank(text, candidates.iter().map(|a| a.question()), 2) {
        return picks.into_iter().map(|i| candidates[i]).collect();
    }
    let mut result = Vec::new();
    let mut offer = |action| {
        if result.len() < 2 && candidates.contains(&action) && !result.contains(&action) {
            result.push(action);
        }
    };

    let lower = text.to_lowercase();
    let lines = lower.lines().filter(|s| !s.trim().is_empty()).count();
    let words = lower.split_whitespace().count();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| lower.starts_with(p));
    let quoted = starts(&["\"", "“", "«", "‘", "according to "]);
    if quoted {
        offer(Action::Quote);
    }
    let equation = lines == 1
        && (text.contains(['=', '∫', '∑', '≈', '≤', '≥', '√', '±'])
            || text.contains("\\frac")
            || text.contains("\\sum"))
        && !text.contains("://");
    if equation {
        offer(Action::Equation);
    }
    if lines > 1 {
        if starts(&["first", "step ", "1. ", "1) "])
            || lower.lines().any(|s| s.trim_start().starts_with("then "))
        {
            offer(Action::NumberedList);
        }
        if !lower.contains("\n\n") && words <= lines * 14 {
            offer(Action::Checklist);
            offer(Action::NumberedList);
        }
    } else if starts(&[
        "todo:",
        "to do:",
        "remember to ",
        "don't forget ",
        "i'll ",
        "i’ll ",
        "i will ",
        "i need to ",
        "we need to ",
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
    ]) || lower.contains(" by tomorrow")
        || lower.contains(" due ")
    {
        offer(Action::NewTask);
        offer(Action::Checklist);
    }
    if words >= 12 || text.ends_with('?') || (lines > 1 && words > 5) {
        offer(Action::Extract);
    }
    if !quoted && !equation && lines == 1 && words <= 7 && !text.ends_with(['.', '?', '!']) {
        offer(Action::Link);
    }
    if words >= 8 {
        offer(Action::Quote);
    }
    result
}

#[cfg(test)]
mod tests;
