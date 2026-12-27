//! User bindings live in the device preferences, separate from documents.
//! Build a complete candidate map before saving or changing a running app.
use super::*;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(in crate::standalone) const MAX: usize = 8;
const FILE: &str = "shortcuts.json";
type Overrides = BTreeMap<String, Vec<String>>;

#[derive(Default, Clone)]
pub(in crate::standalone) struct Bindings(Overrides);

pub(in crate::standalone) struct Shortcut {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub description: &'static str,
    action: fn() -> Box<dyn Action>,
}

macro_rules! shortcuts {
    ($($id:literal => $action:ident, $label:literal, $group:literal, $description:literal);* $(;)?) => {
        pub(in crate::standalone) const SHORTCUTS: &[Shortcut] = &[
            $(Shortcut { id: $id, label: $label, group: $group, description: $description, action: || Box::new($action) },)*
        ];
    };
}
shortcuts! {
    "new-note" => NewNote, "New note", "Application", "Create a new note in your workspace.";
    "search-files" => QuickOpen, "Search files", "Application", "Search file names and note contents.";
    "action-menu" => CommandMenu, "Show commands", "Application", "Find and run an application command.";
    "shortcut-help" => ShortcutHelp, "Show keyboard shortcuts", "Application", "Toggle the floating keyboard reference.";
    "close-current-tab" => CloseNote, "Close current tab", "Workspace", "Close the active tab, preserving unsaved work.";
    "focus-mode" => ToggleFocus, "Toggle focus mode", "Workspace", "Focus the current pane or restore the workspace. Press Escape twice to exit.";
    "reopen-last-closed-tab" => ReopenTab, "Reopen last closed tab", "Workspace", "Restore the most recently closed tab.";
    "zoom-in" => ZoomIn, "Zoom in", "Workspace", "Enlarge the interface, or the PDF when focused.";
    "zoom-out" => ZoomOut, "Zoom out", "Workspace", "Reduce the interface, or the PDF when focused.";
    "zoom-reset" => ZoomReset, "Reset zoom", "Workspace", "Restore the interface or focused PDF to actual size.";
    "find-note" => Find, "Find in note", "Editor", "Search within the current note.";
    "bold" => Bold, "Bold", "Editor", "Toggle bold formatting on the selection.";
    "italic" => Italic, "Italic", "Editor", "Toggle italic formatting on the selection.";
    "inline-code" => InlineCode, "Inline code", "Editor", "Toggle inline code on the selection.";
    "new-from-template" => NewFromTemplate, "New note from template", "Application", "Preview a Knap template and create a Markdown note.";
    "insert-template" => InsertTemplate, "Insert template", "Editor", "Preview a Knap template at the cursor or replace selected text.";
    "insert-link" => Link, "Insert link", "Editor", "Turn the selection into a Markdown link.";
    "show-backlinks" => ShowBacklinks, "Show backlinks", "Workspace", "Find passages that link to this note.";
    "review-daily-notes" => ReviewDailyNotes, "Review daily notes", "Workspace", "Look back through previous daily notes.";
    "extract-selection" => ExtractSelection, "Extract selection to note", "Editor", "Create a note and replace the selection with a link.";
}

pub(in crate::standalone) fn shortcut_index(action: &dyn Action) -> Option<usize> {
    SHORTCUTS
        .iter()
        .position(|item| (item.action)().name() == action.name())
}

fn default_keys() -> &'static HashMap<&'static str, Vec<String>> {
    static DEFAULTS: std::sync::OnceLock<HashMap<&'static str, Vec<String>>> =
        std::sync::OnceLock::new();
    DEFAULTS.get_or_init(|| {
        let mut keys: HashMap<&'static str, Vec<String>> = HashMap::new();
        // GPUI gives the last installed binding priority. Present defaults
        // in that order so the recorder edits the key shown in the menu first.
        for binding in defaults().into_iter().rev() {
            let name = binding.action().name();
            for key in binding.keystrokes() {
                keys.entry(name)
                    .or_default()
                    .push(key.unparse(OperatingSystem::Mac));
            }
        }
        keys
    })
}

pub(in crate::standalone) fn display(value: &str) -> String {
    Keystroke::parse_with_os(value, OperatingSystem::Mac)
        .map(|k| k.display(OperatingSystem::Mac).to_string())
        .unwrap_or_default()
}

pub(in crate::standalone) fn function_key(key: &str) -> bool {
    key.strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n))
}

pub(in crate::standalone) fn ordinary_key(key: &str) -> bool {
    let single = key.len() == 1
        && (key.as_bytes()[0].is_ascii_alphanumeric() || "/=+-,.\\[]\u{60};'".contains(key));
    let named = matches!(
        key,
        "space"
            | "enter"
            | "tab"
            | "backspace"
            | "delete"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
            | "left"
            | "right"
            | "up"
            | "down"
    );
    single || named
}

fn validate(raw: &str) -> Result<(), String> {
    let bad = "Use one key with modifiers or a function key.";
    if raw.len() > 80 || raw.chars().any(char::is_whitespace) {
        return Err(bad.into());
    }
    let k = Keystroke::parse_with_os(raw, OperatingSystem::Mac).map_err(|_| bad)?;
    let m = k.modifiers;
    let key = k.key.as_str();
    let function = function_key(key);
    if k.unparse(OperatingSystem::Mac) != raw || m.function || !(function || ordinary_key(key)) {
        return Err(bad.into());
    }
    if !function && !(m.platform || m.control || m.alt) {
        return Err("Include Command, Control or Option to keep typing available.".into());
    }
    if matches!(
        raw,
        "cmd-q"
            | "cmd-h"
            | "cmd-m"
            | "cmd-y"
            | "cmd-tab"
            | "cmd-shift-tab"
            | "alt-tab"
            | "alt-f4"
            | "ctrl-alt-delete"
            | "cmd-space"
            | "cmd-alt-escape"
            | "f2"
    ) {
        return Err(format!(
            "{} is reserved for macOS or standard editing.",
            display(raw)
        ));
    }
    Ok(())
}

impl Bindings {
    pub(in crate::standalone) fn values(&self, shortcut: &Shortcut) -> &[String] {
        self.0
            .get(shortcut.id)
            .map(Vec::as_slice)
            .or_else(|| {
                default_keys()
                    .get((shortcut.action)().name())
                    .map(Vec::as_slice)
            })
            .unwrap_or(&[])
    }

    /// Settings searches active keys. The recorder still needs the entire
    /// configured list, including defaults shadowed by custom keys.
    pub(in crate::standalone) fn effective_values(
        &self,
        shortcut: &Shortcut,
    ) -> impl Iterator<Item = &String> {
        let custom = self.customized(shortcut);
        self.values(shortcut)
            .iter()
            .filter(move |key| custom || !self.overridden(key))
    }

    // When customizing one slot, do not claim a crossed-out default that
    // already belongs to a different command. Always validate the new key.
    pub(in crate::standalone) fn edited_values(
        &self,
        shortcut: &Shortcut,
        slot: usize,
        replacement: Option<String>,
    ) -> Vec<String> {
        let keys = self.values(shortcut);
        let (before, rest) = keys.split_at(slot.min(keys.len()));
        let custom = self.customized(shortcut);
        let keep = |key: &&String| custom || !self.overridden(key);
        before
            .iter()
            .filter(keep)
            .cloned()
            .chain(replacement)
            .chain(rest.iter().skip(1).filter(keep).cloned())
            .collect()
    }

    pub(in crate::standalone) fn customized(&self, shortcut: &Shortcut) -> bool {
        self.0.contains_key(shortcut.id)
    }

    pub(in crate::standalone) fn label(&self, action: &dyn Action) -> String {
        if let Some(i) = shortcut_index(action) {
            return self
                .effective_values(&SHORTCUTS[i])
                .next()
                .map(|key| display(key))
                .unwrap_or_default();
        }
        default_keys()
            .get(action.name())
            .and_then(|keys| keys.iter().find(|key| !self.overridden(key)))
            .map(|key| display(key))
            .unwrap_or_default()
    }

    pub(in crate::standalone) fn hint(&self, label: &str, action: &dyn Action) -> String {
        let shortcut = self.label(action);
        if shortcut.is_empty() {
            label.into()
        } else {
            format!("{label}  {shortcut}")
        }
    }

    fn install(&self, keys: Vec<KeyBinding>, cx: &mut App) {
        use obim_native_editor::surface::EditorShortcutLabels;
        let mut labels = EditorShortcutLabels::default();
        for action in [&Find as &dyn Action, &Bold, &Italic, &InlineCode, &Link] {
            let label = self.label(action);
            if let Some(keys) = default_keys().get(action.name()) {
                for key in keys {
                    labels.0.insert(key.clone(), label.clone().into());
                }
            }
        }
        cx.set_global(labels);
        set_bindings(keys, cx);
    }

    pub(in crate::standalone) fn overridden(&self, key: &str) -> bool {
        self.0.values().flatten().any(|k| k == key)
    }

    fn compile(&self, changed: Option<&str>, cx: &App) -> Result<Vec<KeyBinding>, String> {
        if self
            .0
            .keys()
            .any(|id| !SHORTCUTS.iter().any(|s| s.id == id))
        {
            return Err("Unknown shortcut action.".into());
        }
        let mut keys = defaults();
        let mut used: HashMap<String, Option<&'static str>> = HashMap::new();
        let mut shadowable = HashSet::new();
        keys.retain(|b| {
            if SHORTCUTS
                .iter()
                .any(|s| (s.action)().name() == b.action().name())
            {
                return false;
            }
            // Older shortcut files could freely assign the new Source and
            // Table gestures. Keep those assignments and leave the commands
            // available from the menu without an inaccurate shortcut hint.
            if (b.action().name() == Source.name() || b.action().name() == Table.name())
                && b.keystrokes()
                    .iter()
                    .any(|key| self.overridden(&key.unparse(OperatingSystem::Mac)))
            {
                return false;
            }
            for key in b.keystrokes() {
                used.insert(key.unparse(OperatingSystem::Mac), None);
            }
            true
        });
        // Existing shortcut files may already use template keys, zoom
        // equivalents or Control aliases. Explicit assignments take priority.
        for item in SHORTCUTS {
            if self.0.contains_key(item.id) {
                continue;
            }
            if let Some(defaults) = default_keys().get((item.action)().name()) {
                for key in defaults {
                    used.insert(key.clone(), Some(item.label));
                    if matches!(
                        item.id,
                        "zoom-in"
                            | "zoom-out"
                            | "zoom-reset"
                            | "new-from-template"
                            | "insert-template"
                    ) || matches!(key.as_str(), "ctrl-p" | "ctrl-shift-p")
                    {
                        shadowable.insert(key.clone());
                    }
                }
            }
        }
        let mut checking: Vec<_> = SHORTCUTS
            .iter()
            .filter(|item| self.0.contains_key(item.id))
            .collect();
        // Validate the changed row last, so a duplicate reports the owner.
        checking.sort_by_key(|item| Some(item.id) == changed);
        for item in checking {
            let values = self.values(item);
            if values.len() > MAX {
                return Err("A command can have up to eight shortcuts.".into());
            }
            for raw in values.iter().rev() {
                validate(raw)?;
                match used.get(raw).copied() {
                    None => {}
                    Some(Some(owner)) if owner == item.label => {
                        return Err(format!("{} is already assigned here.", display(raw)));
                    }
                    Some(None) => {
                        return Err(format!(
                            "{} is reserved for a built-in command.",
                            display(raw)
                        ));
                    }
                    Some(Some(owner)) if !shadowable.contains(raw) => {
                        return Err(format!("{} is already assigned to {owner}.", display(raw)));
                    }
                    Some(Some(_)) => {}
                }
                used.insert(raw.clone(), Some(item.label));
                shadowable.remove(raw);
                keys.push(
                    KeyBinding::load(raw, (item.action)(), None, false, None, cx)
                        .map_err(|_| "Invalid keyboard shortcut.")?,
                );
            }
        }
        for item in SHORTCUTS {
            if self.0.contains_key(item.id) {
                continue;
            }
            if let Some(defaults) = default_keys().get((item.action)().name()) {
                for raw in defaults.iter().rev() {
                    if used.get(raw).and_then(|owner| *owner) != Some(item.label) {
                        continue;
                    }
                    keys.push(
                        KeyBinding::load(raw, (item.action)(), None, false, None, cx)
                            .map_err(|_| "Invalid default shortcut.")?,
                    );
                }
            }
        }
        // The embeddable editor also recognizes its own raw keystrokes.
        // Consume an unassigned default before it reaches that fallback.
        let mut released = HashSet::new();
        for item in SHORTCUTS {
            if let Some(defaults) = default_keys().get((item.action)().name()) {
                for original in defaults {
                    if !used.contains_key(original) && released.insert(original.clone()) {
                        keys.push(
                            KeyBinding::load(
                                original,
                                Box::new(ReleasedShortcut),
                                None,
                                false,
                                None,
                                cx,
                            )
                            .map_err(|_| "Invalid default shortcut.")?,
                        );
                    }
                }
            }
        }
        Ok(keys)
    }

    pub(in crate::standalone) fn load(store: &explorer::Store, cx: &mut App) -> Self {
        let mut saved = Self(store.load(FILE));
        // Ignore the retired preview action without invalidating unrelated
        // assignments or rewriting the preferences on startup.
        saved.0.remove("capture-today");
        if saved.0.is_empty() {
            return saved;
        }
        match saved.compile(None, cx) {
            Ok(keys) => {
                saved.install(keys, cx);
                saved
            }
            Err(_) => Self::default(),
        }
    }

    pub(in crate::standalone) fn replace(
        &mut self,
        shortcut: &Shortcut,
        values: Option<Vec<String>>,
        store: &explorer::Store,
        cx: &mut App,
    ) -> Result<(), String> {
        let mut next = self.clone();
        if let Some(values) = values {
            next.0.insert(shortcut.id.to_owned(), values);
        } else {
            next.0.remove(shortcut.id);
        }
        self.commit(next, Some(shortcut.id), store, cx)
    }

    pub(in crate::standalone) fn has_overrides(&self) -> bool {
        !self.0.is_empty()
    }

    pub(in crate::standalone) fn reset_all(
        &mut self,
        store: &explorer::Store,
        cx: &mut App,
    ) -> Result<(), String> {
        self.commit(Self::default(), None, store, cx)
    }

    fn commit(
        &mut self,
        next: Self,
        changed: Option<&str>,
        store: &explorer::Store,
        cx: &mut App,
    ) -> Result<(), String> {
        let keys = next.compile(changed, cx)?;
        store
            .save(FILE, &next.0)
            .map_err(|e| format!("Couldn’t save keyboard shortcuts. {e}"))?;
        *self = next;
        self.install(keys, cx);
        Ok(())
    }
}
