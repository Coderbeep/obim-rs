//! The Shortcuts page keeps its local query while the Settings rail searches all controls.
use super::*;
use menus::bindings::MAX;
mod view;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Button {
    ResetAll,
    Edit(usize, usize),
    Add(usize),
    Remove(usize, usize),
    Reset(usize),
    Card,
}

impl Button {
    fn item(self) -> Option<usize> {
        match self {
            Self::Edit(i, _) | Self::Remove(i, _) | Self::Add(i) | Self::Reset(i) => Some(i),
            _ => None,
        }
    }
}

pub(in crate::standalone::chrome::commands) struct Page {
    pub(super) field: Entity<PlainTextEditor>,
    query: String,
    focus: FocusHandle,
    selected: Option<Button>,
    error: Option<String>,
    _subscription: Subscription,
}

fn label(i: usize) -> &'static str {
    match SHORTCUTS[i].id {
        "action-menu" => "Action menu",
        "shortcut-help" => "Show shortcut card",
        _ => SHORTCUTS[i].label,
    }
}

// Obim lets the search field match stored chords such as Mod+Slash as
// well as the visible keycaps. Parse before mapping a literal + or -.
fn key_matches(raw: &str, term: &str) -> bool {
    use gpui::{Keystroke, OperatingSystem};
    let Ok(key) = Keystroke::parse_with_os(raw, OperatingSystem::Mac) else {
        return false;
    };
    if key
        .display(OperatingSystem::Mac)
        .to_string()
        .to_lowercase()
        .contains(term)
    {
        return true;
    }
    let m = key.modifiers;
    let base = rank::NAMED_KEYS
        .iter()
        .find_map(|&(key_name, name)| (key.key == key_name).then_some(name))
        .unwrap_or(&key.key);
    [
        m.platform.then_some("mod"),
        m.control.then_some("ctrl"),
        m.alt.then_some("alt"),
        m.shift.then_some("shift"),
        Some(base),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("+")
    .contains(term)
}

impl Page {
    pub(super) fn new(dark: Option<bool>, w: &mut Window, cx: &mut Context<AppView>) -> Self {
        let field = cx.new(|cx| PlainTextEditor::search_field("Search shortcuts", dark, w, cx));
        let mut revision = field.read(cx).input.session.snapshot().revision;
        let subscription = cx.observe(&field, move |app, owner, cx| {
            let input = &owner.read(cx).input;
            let next = input.session.snapshot().revision;
            if revision == next {
                return;
            }
            revision = next;
            let Some(sheet) = app.chrome.sheet.as_mut() else {
                return;
            };
            let searching = sheet.searching_settings();
            let Some(page) = sheet.shortcuts.as_mut().filter(|page| page.field == owner) else {
                return;
            };
            page.query = input.text();
            page.selected = None;
            page.error = None;
            if !searching {
                sheet.hits = page.matches(&sheet.entries);
                sheet.cursor = 0;
                sheet.setting_lost = false;
                sheet.settings_scroll.set_offset(point(px(0.), px(0.)));
            }
            cx.notify();
        });
        Self {
            field,
            query: String::new(),
            focus: cx.focus_handle(),
            selected: None,
            error: None,
            _subscription: subscription,
        }
    }

    pub(super) fn focus_search(&self, w: &mut Window, cx: &mut Context<AppView>) {
        self.field.update(cx, |field, cx| field.focus(w, cx));
    }

    pub(super) fn matches(&self, entries: &[Entry]) -> Vec<usize> {
        let term = self.query.trim().to_lowercase();
        let chord = rank::shortcut(&term);
        entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let Run::Setting(Setting::Shortcut(i)) = entry.run else {
                    return None;
                };
                let command = &SHORTCUTS[i];
                (term.is_empty()
                    || [label(i), command.label, command.description, command.group]
                        .iter()
                        .any(|name| name.to_lowercase().contains(&term))
                    || entry.shortcuts.is_empty() && "unassigned".contains(&term)
                    || entry.shortcuts.iter().any(|key| {
                        Some(key) == chord.as_ref()
                            || key.contains(&term)
                            || key_matches(key, &term)
                    }))
                .then_some(index)
            })
            .collect()
    }
}

impl Sheet {
    pub(in crate::standalone::chrome::commands) fn shortcut_page(&self) -> Option<&Page> {
        self.shortcuts
            .as_ref()
            .filter(|_| !self.searching_settings())
    }

    pub(in crate::standalone::chrome::commands) fn shortcut_field_busy(&self, cx: &App) -> bool {
        self.shortcut_page().is_some_and(|page| {
            let field = page.field.read(cx);
            field.input.held() || field.input.marked().is_some() || field.context_menu_open(cx)
        })
    }

    pub(in crate::standalone::chrome::commands) fn shortcut_field_focused(
        &self,
        w: &Window,
        cx: &App,
    ) -> bool {
        self.shortcut_page()
            .is_some_and(|page| page.field.read(cx).has_focus(w))
    }

    fn shortcut_buttons(&self, bindings: &Bindings) -> Vec<Button> {
        let mut controls = Vec::new();
        if bindings.has_overrides() {
            controls.push(Button::ResetAll);
        }
        for &hit in &self.hits {
            let Some(i) = self.entries[hit].run.shortcut_index() else {
                continue;
            };
            let command = &SHORTCUTS[i];
            let keys = bindings.values(command);
            for slot in 0..keys.len() {
                controls.extend([Button::Edit(i, slot), Button::Remove(i, slot)]);
            }
            if keys.is_empty() {
                controls.push(Button::Edit(i, 0));
            }
            if keys.len() < MAX {
                controls.push(Button::Add(i));
            }
            if bindings.customized(command) {
                controls.push(Button::Reset(i));
            }
        }
        controls.push(Button::Card);
        controls
    }

    fn focus_shortcut(
        &mut self,
        button: Option<Button>,
        w: &mut Window,
        cx: &mut Context<AppView>,
    ) {
        if let Some(i) = button.and_then(Button::item) {
            if let Some(pos) = self
                .hits
                .iter()
                .position(|&hit| self.entries[hit].run.shortcut_index() == Some(i))
            {
                self.select(pos);
            } else {
                // Editing a key can remove the row from the filtered list.
                self.shortcuts.as_ref().unwrap().focus_search(w, cx);
                return;
            }
        } else if button == Some(Button::Card) {
            self.settings_scroll.scroll_to_item(self.hits.len().max(1));
        }
        let page = self.shortcuts.as_mut().unwrap();
        page.selected = button;
        if button.is_some() {
            w.focus(&page.focus, cx);
        } else {
            page.focus_search(w, cx);
        }
        cx.notify();
    }
}

impl AppView {
    pub(in crate::standalone::chrome::commands) fn shortcut_page_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let sheet = self.chrome.sheet.as_mut().unwrap();
        if sheet.binding.is_some() {
            return true;
        }
        let page = sheet.shortcut_page().unwrap();
        let button = page.selected.filter(|_| page.focus.is_focused(w));
        let key = event.keystroke.key.as_str();
        if key == "tab" {
            let buttons = sheet.shortcut_buttons(&self.chrome.bindings);
            let current = button
                .and_then(|b| buttons.iter().position(|&x| x == b))
                .map_or(0, |i| i + 1);
            let next = (if event.keystroke.modifiers.shift {
                current + buttons.len()
            } else {
                current + 1
            }) % (buttons.len() + 1);
            sheet.focus_shortcut(next.checked_sub(1).map(|i| buttons[i]), w, cx);
            return true;
        }
        let Some(button) = button else {
            return false;
        };
        match key {
            "enter" | "space" => {
                if !event.is_held {
                    self.shortcut_action(button, w, cx);
                }
                true
            }
            "up" | "down" | "home" | "end" | "pageup" | "pagedown" => {
                sheet.focus_shortcut(None, w, cx);
                false
            }
            _ => false,
        }
    }

    pub(super) fn begin_inline_shortcut(
        &mut self,
        i: usize,
        slot: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shortcut_action(Button::Edit(i, slot), w, cx)
    }

    fn shortcut_action(&mut self, button: Button, w: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = &self.chrome.sheet else {
            return;
        };
        if sheet.shortcut_page().is_none()
            || sheet.binding.is_some()
            || !sheet.current(self)
            || sheet.shortcut_field_busy(cx)
            || sheet.field.read(cx).input.held()
            || sheet.field.read(cx).input.marked().is_some()
            || sheet.field.read(cx).context_menu_open(cx)
            || !self.can_change_tab(cx)
            || !sheet
                .shortcut_buttons(&self.chrome.bindings)
                .contains(&button)
        {
            return;
        }
        let sheet = self.chrome.sheet.as_mut().unwrap();
        sheet.shortcuts.as_mut().unwrap().error = None;
        let store = &self.explorer.store;
        let bindings = &mut self.chrome.bindings;
        let result = match button {
            Button::Card => {
                self.dismiss_commands(w, cx);
                self.set_shortcut_card(true, cx);
                return;
            }
            Button::Edit(i, _) | Button::Add(i) => {
                let slot = if let Button::Edit(_, slot) = button {
                    slot
                } else {
                    bindings.values(&SHORTCUTS[i]).len()
                };
                sheet.focus_shortcut(Some(button), w, cx);
                let focus = sheet.shortcuts.as_ref().unwrap().focus.clone();
                sheet.binding = Some(Editor::new(i, focus));
                self.choose_shortcut(slot, w, cx);
                return;
            }
            Button::Remove(i, slot) => {
                let command = &SHORTCUTS[i];
                let keys = bindings.edited_values(command, slot, None);
                bindings.replace(command, Some(keys), store, cx)
            }
            Button::Reset(i) => bindings.replace(&SHORTCUTS[i], None, store, cx),
            Button::ResetAll => bindings.reset_all(store, cx),
        };
        sheet.shortcuts.as_mut().unwrap().error = result.err();
        self.return_to_shortcut(button, w, cx);
    }

    pub(super) fn finish_inline_shortcut(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let sheet = self.chrome.sheet.as_mut().unwrap();
        sheet.binding = None;
        let button = sheet.shortcuts.as_ref().unwrap().selected.unwrap();
        self.return_to_shortcut(button, w, cx);
    }

    fn return_to_shortcut(&mut self, button: Button, w: &mut Window, cx: &mut Context<Self>) {
        self.refresh_provider_settings(cx);
        let sheet = self.chrome.sheet.as_mut().unwrap();
        let buttons = sheet.shortcut_buttons(&self.chrome.bindings);
        // Never arm the next Remove button when a binding goes away.
        let target = if !matches!(button, Button::Remove(..)) && buttons.contains(&button) {
            Some(button)
        } else {
            button
                .item()
                .map(|i| Button::Edit(i, 0))
                .filter(|b| buttons.contains(b))
        };
        sheet.focus_shortcut(target, w, cx);
        cx.notify();
    }
}
