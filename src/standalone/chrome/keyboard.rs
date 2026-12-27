//! The editor owns Tab for Markdown indentation. Provide explicit entry
//! points to tab lists and separators without taking that key from a note.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::standalone) enum Target {
    Tabs,
    Files,
    Pair(usize),
    Inspector,
}

pub(super) struct Keyboard {
    focus: FocusHandle,
    target: Target,
}

impl Chrome {
    pub(in crate::standalone) fn keyboard(&self, w: &Window) -> Option<Target> {
        self.keyboard
            .as_ref()
            .filter(|keys| keys.focus.is_focused(w))
            .map(|keys| keys.target)
    }
}

impl AppView {
    fn focus_control(&mut self, target: Target, w: &mut Window, cx: &mut Context<Self>) {
        let keys = self.chrome.keyboard.get_or_insert_with(|| Keyboard {
            focus: cx.focus_handle(),
            target,
        });
        keys.target = target;
        w.focus(&keys.focus, cx);
        self.chrome.reveal(None);
        cx.notify();
    }

    pub(in crate::standalone) fn focus_tabs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.chrome.single() || !self.can_change_tab(cx) || self.tabs.dragging() {
            return;
        }
        if self.chrome.keyboard(w) == Some(Target::Tabs) {
            self.return_to_editor(w, cx);
        } else {
            self.tabs.reveal(self.editor.entity_id());
            self.focus_control(Target::Tabs, w, cx);
        }
    }

    pub(in crate::standalone) fn focus_divider(
        &mut self,
        back: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx) || self.tabs.dragging() || self.inspector.resizing() {
            return;
        }
        let targets = self.separators(w);
        if targets.is_empty() {
            return;
        }
        let current = self.chrome.keyboard(w);
        let n = targets.len();
        let pos = targets
            .iter()
            .position(|t| Some(*t) == current)
            .unwrap_or(if back { 0 } else { n - 1 });
        self.focus_control(
            targets[if back {
                (pos + n - 1) % n
            } else {
                (pos + 1) % n
            }],
            w,
            cx,
        );
    }

    pub(in crate::standalone) fn prepare_keyboard(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chrome.keyboard.is_none()
            || self.chrome.sheet_open()
            || self.tasks.editing()
            || self.explorer.name_field().is_some()
        {
            return;
        }
        let Some(target) = self.chrome.keyboard(w) else {
            self.chrome.keyboard = None;
            return;
        };
        let hidden = match target {
            Target::Tabs => self.chrome.single(),
            _ => !self.separators(w).contains(&target),
        };
        if hidden {
            self.chrome.keyboard = None;
            self.return_to_editor(w, cx);
        }
    }

    pub(in crate::standalone) fn keyboard_target(
        &self,
        target: Target,
        control: Stateful<Div>,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(keys) = self
            .chrome
            .keyboard
            .as_ref()
            .filter(|keys| keys.target == target)
        else {
            return control;
        };
        control
            .track_focus(&keys.focus)
            .when(target == Target::Tabs, |el| {
                el.focus(move |s| s.border_1().border_color(rgb(p.accent)))
            })
            .when(target != Target::Tabs, |el| {
                el.focus(move |s| s.bg(rgb(p.accent)))
            })
            .on_key_down(cx.listener(Self::workspace_key))
    }

    fn workspace_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.chrome.keyboard(w) else {
            return;
        };
        let m = e.keystroke.modifiers;
        if m.control || m.platform || m.alt || !self.can_change_tab(cx) {
            return;
        }
        let key = e.keystroke.key.as_str();
        if target == Target::Tabs && self.pdf_parent_key(key, w, cx) {
            cx.stop_propagation();
            return;
        }
        match key {
            "escape" => self.return_to_editor(w, cx),
            "enter" | "space" | " " if target == Target::Tabs => self.return_to_editor(w, cx),
            "left" | "right" | "home" | "end" | "tab" if target == Target::Tabs => {
                self.step_tab(key, m.shift, w, cx)
            }
            "tab" => self.focus_divider(m.shift, w, cx),
            "left" | "right" | "home" | "end" | "enter" => self.resize_control(target, key, w, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn step_tab(&mut self, key: &str, back: bool, w: &mut Window, cx: &mut Context<Self>) {
        let id = self.editor.entity_id();
        let (pane, _) = self.tabs.position(id).unwrap();
        if key == "tab" && !self.tabs.combined() && self.tabs.panes.len() > 1 {
            let n = self.tabs.panes.len();
            let next = if back {
                (pane + n - 1) % n
            } else {
                (pane + 1) % n
            };
            self.select_tab(self.tabs.panes[next].active, true, w, cx);
        } else {
            let combined = self.tabs.combined();
            let mut ids = Vec::new();
            if self.tabs.board && (combined || pane == 0) {
                ids.push(None);
            }
            if combined {
                ids.extend(self.tabs.order().map(Some));
            } else {
                ids.extend(self.tabs.panes[pane].tabs.iter().copied().map(Some));
            }
            let current = (!self.tasks.shown).then_some(id);
            let at = ids.iter().position(|t| *t == current).unwrap_or_default();
            let n = ids.len();
            let next = match key {
                "home" => 0,
                "end" => n - 1,
                "left" => (at + n - 1) % n,
                "tab" if back => (at + n - 1) % n,
                _ => (at + 1) % n,
            };
            if ids[next] != current {
                if let Some(id) = ids[next] {
                    self.select_tab(id, true, w, cx);
                } else {
                    self.toggle_tasks(w, cx);
                }
            }
        }
        self.focus_control(Target::Tabs, w, cx);
    }
}

/// A physical horizontal arrow moves the divider in that direction. Home
/// and End specify the smallest and largest width of the owning panel.
pub(in crate::standalone) fn resized(
    width: f32,
    min: f32,
    max: f32,
    reset: f32,
    reverse: bool,
    key: &str,
) -> f32 {
    let step = if reverse { -10. } else { 10. };
    match key {
        "left" => width - step,
        "right" => width + step,
        "home" => min,
        "end" => max,
        "enter" => reset,
        _ => width,
    }
    .clamp(min, max)
}
