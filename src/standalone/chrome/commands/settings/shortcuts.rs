use super::*;
use menus::bindings::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    Change(usize),
    Add,
    Reset,
}

pub(in crate::standalone::chrome::commands) struct Editor {
    pub(super) item: usize,
    pub(super) focus: FocusHandle,
    pub(super) selected: usize,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) recording: Option<Subscription>,
    pub(super) error: Option<String>,
}

impl Editor {
    pub(super) fn new(item: usize, focus: FocusHandle) -> Self {
        Self {
            item,
            focus,
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            recording: None,
            error: None,
        }
    }

    pub(super) fn choices(&self, bindings: &Bindings) -> Vec<Choice> {
        let shortcut = &SHORTCUTS[self.item];
        let count = bindings.values(shortcut).len();
        let mut rows: Vec<_> = (0..count).map(Choice::Change).collect();
        if count < MAX {
            rows.push(Choice::Add);
        }
        if bindings.customized(shortcut) {
            rows.push(Choice::Reset);
        }
        rows
    }

    fn select(&mut self, index: usize) {
        self.selected = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
    }
}

impl AppView {
    pub(super) fn editing_binding(&self) -> Option<&Editor> {
        self.chrome.sheet.as_ref()?.binding.as_ref()
    }

    pub(in crate::standalone) fn stop_recording_on_blur(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .editing_binding()
            .is_some_and(|editor| editor.recording.is_some())
        {
            self.back_to_settings(w, cx);
        }
    }

    fn editor_mut(&mut self) -> Option<&mut Editor> {
        self.chrome.sheet.as_mut()?.binding.as_mut()
    }

    pub(super) fn back_to_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor_mut() else {
            return;
        };
        if editor.recording.take().is_some() {
            editor.error = None;
            if self
                .chrome
                .sheet
                .as_ref()
                .unwrap()
                .shortcut_page()
                .is_some()
            {
                self.finish_inline_shortcut(w, cx);
            }
        } else if let Some(mut sheet) = self.chrome.sheet.take() {
            // The recorder can be opened from Commands, Help or Settings.
            // Rebuild the parent from the installed bindings before refocusing it.
            let item = sheet.binding.take().unwrap().item;
            sheet.entries = self.sheet_entries(sheet.kind, sheet.target.as_ref(), w, cx);
            sheet.filter(&sheet.field.read(cx).input.text(), &self.chrome.history);
            if let Some(i) = sheet
                .hits
                .iter()
                .position(|&i| sheet.entries[i].run.shortcut_index() == Some(item))
            {
                sheet.select(i);
            }
            self.restore_commands(sheet, w, cx);
        }
        cx.notify();
    }

    fn save_shortcut(&mut self, values: Option<Vec<String>>, cx: &mut Context<Self>) {
        let Some(editor) = self.editing_binding() else {
            return;
        };
        let item = editor.item;
        let shortcut = &SHORTCUTS[item];
        if let Err(message) =
            self.chrome
                .bindings
                .replace(shortcut, values, &self.explorer.store, cx)
        {
            self.editor_mut().unwrap().error = Some(message);
        } else {
            let editor = self
                .chrome
                .sheet
                .as_mut()
                .unwrap()
                .binding
                .as_mut()
                .unwrap();
            editor.recording = None;
            editor.error = None;
            editor.select(
                editor
                    .selected
                    .min(editor.choices(&self.chrome.bindings).len() - 1),
            );
        }
        cx.notify();
    }

    pub(super) fn remove_shortcut(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(editor) = self.editing_binding() else {
            return;
        };
        let shortcut = &SHORTCUTS[editor.item];
        if index < self.chrome.bindings.values(shortcut).len() && editor.recording.is_none() {
            let values = self.chrome.bindings.edited_values(shortcut, index, None);
            self.save_shortcut(Some(values), cx);
        }
    }

    pub(super) fn choose_shortcut(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editing_binding() else {
            return;
        };
        if editor.recording.is_some() {
            return;
        }
        let Some(choice) = editor.choices(&self.chrome.bindings).get(index).copied() else {
            return;
        };
        if choice == Choice::Reset {
            self.save_shortcut(None, cx);
            return;
        }

        // Intercept only for the lifetime of the recorder, before GPUI
        // maps a key like Command-W to a real application action.
        let owner = cx.weak_entity();
        let window = w.window_handle();
        let subscription = cx.intercept_keystrokes(move |event, w, cx| {
            if w.window_handle() != window {
                return;
            }
            cx.stop_propagation();
            let _ = owner.update(cx, |app, cx| app.record_shortcut(&event.keystroke, w, cx));
        });
        let editor = self.editor_mut().unwrap();
        editor.select(index);
        editor.error = None;
        editor.recording = Some(subscription);
        cx.notify();
    }

    fn record_shortcut(&mut self, key: &Keystroke, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self
            .editing_binding()
            .filter(|editor| editor.recording.is_some())
        else {
            return;
        };
        if matches!(key.key.as_str(), "escape" | "tab") {
            self.back_to_settings(w, cx);
            return;
        }
        if matches!(
            key.key.as_str(),
            "" | "control" | "shift" | "alt" | "platform" | "function"
        ) {
            return;
        }
        let raw = key.unparse(OperatingSystem::Mac);
        let values =
            self.chrome
                .bindings
                .edited_values(&SHORTCUTS[editor.item], editor.selected, Some(raw));
        self.save_shortcut(Some(values), cx);
        if self
            .editing_binding()
            .is_some_and(|editor| editor.recording.is_none())
            && self
                .chrome
                .sheet
                .as_ref()
                .unwrap()
                .shortcut_page()
                .is_some()
        {
            self.finish_inline_shortcut(w, cx);
        }
    }

    pub(super) fn binding_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editing_binding() else {
            return;
        };
        cx.stop_propagation();
        if editor.recording.is_some() || event.is_held {
            return;
        }
        let rows = editor.choices(&self.chrome.bindings);
        let pos = editor.selected;
        let len = rows.len();
        match event.keystroke.key.as_str() {
            "escape" => self.back_to_settings(w, cx),
            "enter" | "space" => self.choose_shortcut(pos, w, cx),
            "delete" | "backspace" => {
                if let Choice::Change(i) = rows[pos] {
                    self.remove_shortcut(i, cx)
                }
            }
            key @ ("up" | "down" | "tab" | "home" | "end") => {
                let next = match key {
                    "home" => 0,
                    "end" => len - 1,
                    "up" => (pos + len - 1) % len,
                    "tab" if event.keystroke.modifiers.shift => (pos + len - 1) % len,
                    _ => (pos + 1) % len,
                };
                self.editor_mut().unwrap().select(next);
                cx.notify();
            }
            _ => {}
        }
    }
}
