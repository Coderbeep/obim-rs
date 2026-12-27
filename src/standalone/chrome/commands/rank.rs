//! Text search follows the renderer's actionCommands.ts. Complete shortcut
//! queries use exact bindings so ⌘B cannot match ⌃⌘B or a file named cmd-b.
//! Build the lowercase search fields once per sheet, never on a frame.
use super::{Entry, menus::bindings};
use gpui::{Keystroke, Modifiers, OperatingSystem};
use std::cmp::Reverse;

/// Obim's stored names and the keys used by GPUI. Keep exact searches
/// in sync with the partial chord names on the Shortcuts page.
pub(super) const NAMED_KEYS: &[(&str, &str)] = &[
    ("/", "slash"),
    ("=", "equal"),
    ("+", "plus"),
    ("-", "minus"),
    (",", "comma"),
    (".", "period"),
    ("\\", "backslash"),
    ("[", "bracketleft"),
    ("]", "bracketright"),
    ("\x60", "backquote"),
    (";", "semicolon"),
    ("'", "quote"),
    ("left", "arrowleft"),
    ("right", "arrowright"),
    ("up", "arrowup"),
    ("down", "arrowdown"),
];

/// Normalize a single shortcut. Incomplete modifiers and ordinary phrases
/// like “command menu” stay in text search.
pub(super) fn shortcut(query: &str) -> Option<String> {
    let lowercase = query.trim().to_lowercase();
    let mut rest = lowercase.as_str();
    let mut modifiers = Modifiers::default();
    loop {
        let n = match rest.chars().next()? {
            glyph @ ('⌘' | '⌃' | '^' | '⌥' | '⇧') => glyph.len_utf8(),
            _ => rest
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(rest.len()),
        };
        let (word, tail) = rest.split_at(n);
        let modifier = match word {
            "cmd" | "command" | "mod" | "⌘" => &mut modifiers.platform,
            "ctrl" | "control" | "⌃" | "^" => &mut modifiers.control,
            "alt" | "opt" | "option" | "⌥" => &mut modifiers.alt,
            "shift" | "⇧" => &mut modifiers.shift,
            _ => break,
        };
        if *modifier {
            return None;
        }
        *modifier = true;
        rest = tail.trim_start();
        // Keep a final literal + or - for the zoom commands.
        if rest.len() > 1
            && let Some(key) = rest.strip_prefix(['+', '-'])
        {
            rest = key.trim_start();
        }
    }

    let key = match rest {
        "↩" | "↵" | "return" => "enter",
        "⇥" => "tab",
        "⌫" => "backspace",
        "↑" => "up",
        "↓" => "down",
        "←" => "left",
        "→" => "right",
        "−" => "-",
        key => NAMED_KEYS
            .iter()
            .find_map(|&(raw, name)| (name == key).then_some(raw))
            .unwrap_or(key),
    };
    // Keep unmodified words such as “tab” available for command names.
    if !bindings::function_key(key)
        && !(bindings::ordinary_key(key)
            && (modifiers.modified() || matches!(rest, "↑" | "↓" | "←" | "→")))
    {
        return None;
    }
    Some(
        Keystroke {
            modifiers,
            key: key.to_owned(),
            key_char: None,
        }
        .unparse(OperatingSystem::Mac),
    )
}

fn fuzzy(query: &str, text: &str) -> Option<i64> {
    if let Some(start) = text.find(query) {
        return Some(
            200 - 3 * text[..start].chars().count() as i64
                - (text.chars().count() - query.chars().count()) as i64,
        );
    }
    let mut tokens = query.chars().peekable();
    let mut previous = false;
    let mut score = 0;
    for ch in text.chars() {
        if tokens.next_if_eq(&ch).is_some() {
            score += if previous { 18 } else { 8 };
            if tokens.peek().is_none() {
                return Some(score);
            }
            previous = true;
        } else {
            previous = false;
        }
    }
    None
}

pub(super) fn rank(entries: &[Entry], query: &str) -> Vec<usize> {
    if let Some(key) = shortcut(query) {
        let mut hits: Vec<_> = entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| entry.shortcuts.contains(&key).then_some(i))
            .collect();
        // The focused reader can own a shortcut also listed on a disabled
        // Markdown command (e.g. ⌘1 is Actual size in PDFs).
        hits.sort_by_key(|&i| !entries[i].enabled);
        return hits;
    }
    let query = query.to_lowercase();
    let tokens: Vec<_> = query.split_whitespace().collect();
    if tokens.is_empty() {
        return (0..entries.len()).collect();
    }
    let phrase = tokens.join(" ");
    let mut hits = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let label = &entry.fields[0];
        let priority = if label == &phrase {
            2
        } else if label.contains(&phrase) {
            1
        } else {
            0
        };
        let score: Option<i64> = tokens
            .iter()
            .map(|token| {
                entry
                    .fields
                    .iter()
                    .chain(&entry.shortcuts)
                    .filter_map(|field| fuzzy(token, field))
                    .max()
            })
            .sum();
        if let Some(score) = score {
            hits.push((Reverse((priority, score)), i));
        }
    }
    hits.sort_unstable();
    hits.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::{fuzzy, shortcut};
    #[test]
    fn shortcut_queries_preserve_named_keys_symbols_and_normalize_modifier_order() {
        for (raw, expected) in [
            ("⇧⌘P", "cmd-shift-p"),
            (" Cmd + Shift + P ", "cmd-shift-p"),
            ("⌥⌘←", "alt-cmd-left"),
            ("Command+Option+Left", "alt-cmd-left"),
            ("^⌘U", "ctrl-cmd-u"),
            ("⌃⌘U", "ctrl-cmd-u"),
            ("⌘↵", "cmd-enter"),
            ("Mod+I", "cmd-i"),
            ("Mod+Slash", "cmd-/"),
            ("Mod+Shift+Plus", "cmd-shift-+"),
            ("Mod+Minus", "cmd--"),
            ("Mod+ArrowLeft", "cmd-left"),
            ("⌘+", "cmd-+"),
            ("cmd--", "cmd--"),
            ("⌘−", "cmd--"),
            ("command shift +", "cmd-shift-+"),
            ("cmd-shift-/", "cmd-shift-/"),
            ("F2", "f2"),
            ("Shift-F10", "shift-f10"),
        ] {
            assert_eq!(shortcut(raw).as_deref(), Some(expected), "{raw}");
        }
        for phrase in [
            "",
            "tab",
            "command",
            "command menu",
            "cmd shift",
            "new tab",
            "shift focus",
            "zoom in",
            "F",
            "h2",
        ] {
            assert_eq!(shortcut(phrase), None, "{phrase}");
        }
    }

    #[test]
    fn contiguous_then_adjacent_then_partial() {
        assert_eq!(fuzzy("file", "new file"), Some(184));
        assert_eq!(fuzzy("h2", "heading 2"), Some(16));
        assert_eq!(fuzzy("nft", "new file types"), Some(24));
        assert_eq!(fuzzy("inb", "insert table"), Some(34));
        assert_eq!(fuzzy("xx", "export"), None);
    }
}
