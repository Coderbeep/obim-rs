//! The dialog and board share draft fields and keyboard-accessible actions.
//! Only a dialog has a project picker and optional native fields.
use super::*;

pub(in crate::standalone::tasks) struct EditorControls {
    pub scroll: ScrollHandle,
    pub reveal: std::cell::Cell<bool>,
    pub reveal_layout: FocusHandle,
    pub reload_layout: FocusHandle,
    pub options: FocusHandle,
    pub stages: FocusHandle,
    pub cancel: FocusHandle,
    pub submit: FocusHandle,
    pub recovery: FocusHandle,
    pub copy: FocusHandle,
    pub copied: bool,
    pub expanded: bool,
}

impl EditorControls {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            reveal: Default::default(),
            reveal_layout: cx.focus_handle(),
            reload_layout: cx.focus_handle(),
            options: cx.focus_handle(),
            stages: cx.focus_handle(),
            cancel: cx.focus_handle(),
            submit: cx.focus_handle(),
            recovery: cx.focus_handle(),
            copy: cx.focus_handle(),
            copied: false,
            expanded: false,
        }
    }
}

impl Form {
    pub(in crate::standalone::tasks) fn modal_editor(&self) -> bool {
        self.kind() == Field::Title && !self.inline()
    }

    pub(super) fn focused_picker(&self, w: &Window, cx: &App) -> Option<Field> {
        self.items.iter().find_map(|(key, field)| {
            (matches!(key, Field::Tags | Field::Project) && field.read(cx).has_focus(w))
                .then_some(*key)
        })
    }

    pub(in crate::standalone::tasks) fn layout_focused(&self, w: &Window) -> bool {
        self.controls.reveal_layout.is_focused(w) || self.controls.reload_layout.is_focused(w)
    }

    fn tab_target(&self, reverse: bool, warning: bool, w: &Window, cx: &App) -> FocusHandle {
        let field = |key| {
            self.items
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, f)| f.focus_handle(cx))
        };
        let controls = &self.controls;
        // The Calendar draft fingerprint depends on the stable field order.
        // Focus follows the visual order instead, skipping hidden controls.
        let mut stops = Vec::new();
        if self.modal_editor() && warning {
            stops.extend([
                controls.reveal_layout.clone(),
                controls.reload_layout.clone(),
            ]);
        }
        if self.subtask() {
            stops.push(field(Field::Subtask).unwrap());
        } else {
            stops.push(field(Field::Title).unwrap());
            if self.quick_notes() {
                if let Some(source) = &self.source
                    && source.label().is_some()
                {
                    stops.push(source.focus.clone());
                }
                stops.extend(field(Field::Details));
            }
            stops.extend([
                field(Field::Tags).unwrap(),
                field(Field::Due).unwrap(),
                self.priorities.clone(),
            ]);
        }
        if self.modal_editor() {
            stops.extend([field(Field::Project).unwrap(), controls.options.clone()]);
            if controls.expanded {
                if !self.quick_notes() {
                    if let Some(source) = &self.source {
                        stops.push(source.focus.clone());
                    }
                    stops.extend(field(Field::Details));
                }
                stops.push(controls.stages.clone());
            }
        }
        if !self.subtask() && (self.inline() || controls.expanded) {
            if self.blockers.expanded {
                stops.extend(field(Field::BlockedBy));
                stops.push(self.blockers.pick.clone());
                stops.extend(self.blockers.links.iter().map(|link| link.remove.clone()));
            }
            stops.push(self.blockers.toggle.clone());
        }
        stops.push(controls.cancel.clone());
        if self.submit_issue(cx).is_none() {
            stops.push(controls.submit.clone());
        }
        let current = stops
            .iter()
            .position(|stop| stop.is_focused(w))
            .unwrap_or_default();
        let step = if reverse { stops.len() - 1 } else { 1 };
        stops[(current + step) % stops.len()].clone()
    }
}

impl AppView {
    pub(super) fn stale_task_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let controls = &self.tasks.form.as_ref().unwrap().controls;
        match event.keystroke.key.as_str() {
            "tab" => {
                let cancel = controls.copy.is_focused(w)
                    || (event.keystroke.modifiers.shift && !controls.cancel.is_focused(w));
                w.focus(
                    if cancel {
                        &controls.cancel
                    } else {
                        &controls.copy
                    },
                    cx,
                );
                cx.notify();
            }
            "enter" | "space" if !event.is_held && controls.copy.is_focused(w) => {
                self.copy_task_draft(cx);
            }
            "enter" | "space" if !event.is_held && controls.cancel.is_focused(w) => {
                self.close_task_form(w, cx);
            }
            _ => return false,
        }
        true
    }

    pub(in crate::standalone::tasks) fn toggle_task_options(
        &mut self,
        owner: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy
            || self.tasks.form.as_ref().is_none_or(|form| {
                !form.modal_editor()
                    || form.items[0].1.entity_id() != owner
                    || form.stale(self)
                    || form.choices.is_some()
                    || form.items.iter().any(|(_, field)| {
                        let editor = field.read(cx);
                        editor.input.held()
                            || editor.input.marked().is_some()
                            || editor.context_menu_open(cx)
                    })
            })
        {
            return;
        }
        let form = self.tasks.form.as_mut().unwrap();
        form.due_picker = None;
        form.controls.expanded = !form.controls.expanded;
        if form.controls.expanded {
            form.controls.scroll.scroll_to_bottom();
        }
        w.focus(&form.controls.options, cx);
        cx.notify();
    }

    pub(super) fn task_editor_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let form = self.tasks.form.as_ref().unwrap();
        let m = event.keystroke.modifiers;
        if m.alt || m.control || m.platform || form.stale(self) || self.tasks.field_menu_open(cx) {
            return false;
        }
        let key = event.keystroke.key.as_str();
        if key == "tab" {
            let target = form.tab_target(m.shift, self.tasks.index.layout_error.is_some(), w, cx);
            w.focus(&target, cx);
            if form.layout_focused(w) {
                form.controls.scroll.scroll_to_item(0);
            } else {
                form.controls.reveal.set(
                    !form.subtask()
                        && !form.controls.cancel.is_focused(w)
                        && !form.controls.submit.is_focused(w),
                );
            }
            cx.notify();
            return true;
        }
        if m.shift || !matches!(key, "enter" | "space" | "down") {
            return false;
        }
        // Inline tags accept typed text. Enter and Space retain their usual
        // behavior there, while the dialog exposes a picker button.
        if form.modal_editor()
            && let Some(kind) = form.focused_picker(w, cx)
        {
            if !event.is_held {
                self.toggle_task_choices(kind, w, cx);
            }
        } else if form.blockers.pick.is_focused(w) {
            if !event.is_held {
                self.toggle_task_choices(Field::BlockedBy, w, cx);
            }
        } else if key == "down" {
            return false;
        } else if form.blockers.toggle.is_focused(w) {
            if !event.is_held {
                self.toggle_blockers(form.items[0].1.entity_id(), w, cx);
            }
        } else if let Some(link) = form
            .blockers
            .links
            .iter()
            .find(|link| link.remove.is_focused(w))
        {
            if !event.is_held {
                self.remove_prerequisite(form.items[0].1.entity_id(), link.id, w, cx);
            }
        } else if form.layout_focused(w) {
            if !event.is_held {
                self.task_layout_help(
                    form.items[0].1.entity_id(),
                    form.controls.reveal_layout.is_focused(w),
                    w,
                    cx,
                );
            }
        } else if form.source.as_ref().is_some_and(|s| s.focus.is_focused(w)) {
            if !event.is_held {
                self.toggle_task_source(form.items[0].1.entity_id(), w, cx);
            }
        } else if form.controls.options.is_focused(w) {
            if !event.is_held {
                self.toggle_task_options(form.items[0].1.entity_id(), w, cx);
            }
        } else if form.controls.cancel.is_focused(w) {
            if !event.is_held {
                self.close_task_form(w, cx);
            }
        } else if form.controls.submit.is_focused(w) {
            if !event.is_held {
                self.submit_task(w, cx);
            }
        } else {
            return false;
        }
        true
    }
}
