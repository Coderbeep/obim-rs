//! Keep keyboard navigation inside the event card, including its non-editable
//! states. An action can only be activated while it is still available.
use super::*;
use time::TITLE;

pub(in crate::standalone::calendar) struct EventControls {
    pub more: FocusHandle,
    pub destination: FocusHandle,
    pub all_day: FocusHandle,
    pub reload: FocusHandle,
    pub close: FocusHandle,
    pub save: FocusHandle,
    pub retry: FocusHandle,
    pub review: FocusHandle,
    pub open: FocusHandle,
    pub scroll: ScrollHandle,
}

impl EventControls {
    pub fn new(cx: &App) -> Self {
        Self {
            more: cx.focus_handle(),
            destination: cx.focus_handle(),
            all_day: cx.focus_handle(),
            reload: cx.focus_handle(),
            close: cx.focus_handle(),
            save: cx.focus_handle(),
            retry: cx.focus_handle(),
            review: cx.focus_handle(),
            open: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        }
    }
}

impl State {
    pub(super) fn can_change_destination(&self, form: &Form) -> bool {
        self.writable(form.source())
            .any(|c| c.id != form.draft.calendar_id)
    }

    pub(super) fn can_submit_event(&self) -> bool {
        self.editable_form()
            && self.form().is_some_and(|form| {
                !form.choosing()
                    && form.changed()
                    && self
                        .data
                        .plan(
                            &self.prefs,
                            &form.draft,
                            form.detail.as_deref(),
                            obim_calendar::Action::Save,
                        )
                        .is_ok()
            })
    }
}

impl AppView {
    pub(super) fn close_event_button(
        &self,
        label: &'static str,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        focus_button(
            Button::Ghost.text("cancel-event", label, p),
            &self.calendar.controls.close,
            p,
            w,
        )
        .on_click(cx.listener(|app, _, w, cx| app.close_calendar_panel(w, cx)))
    }

    pub(super) fn open_calendar_button(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        focus_button(
            Button::Ghost.text("event-open-calendar", "Open Apple Calendar", p),
            &self.calendar.controls.open,
            p,
            w,
        )
        .bg(rgb(p.fill))
        .on_click(
            cx.listener(|_, _, _, cx| cx.open_url("file:///System/Applications/Calendar.app")),
        )
    }

    pub(super) fn submit_event(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.can_submit_event() {
            self.save_event(false, w, cx);
        }
    }

    fn tab_event_control(&mut self, back: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.calendar.form_mut() {
            form.close_choosers();
        }
        let state = &self.calendar;
        let c = &state.controls;
        let mut order = Vec::new();
        match &state.panel {
            Some(Panel::Editor(form)) if state.editable_form() => {
                order.push(form.fields[TITLE].focus_handle(cx));
                if form.detail.is_some() && state.data.capabilities.delete {
                    order.push(c.more.clone());
                }
                if state.can_change_destination(form) {
                    order.push(c.destination.clone());
                }
                order.push(c.all_day.clone());
                order.extend(
                    form.fields()
                        .skip(1)
                        .map(|i| form.fields[i].focus_handle(cx)),
                );
                if self.can_reload_event(cx) {
                    order.push(c.reload.clone());
                }
                order.push(c.close.clone());
                if state.can_submit_event() {
                    order.push(c.save.clone());
                }
            }
            Some(Panel::Editor(form)) if form.uncertain => {
                if form.detail.is_none() {
                    order.push(c.review.clone());
                }
                order.extend([c.close.clone(), c.open.clone()]);
            }
            Some(Panel::Editor(_)) => {
                if state.can_retry_calendar_read() {
                    order.push(c.retry.clone());
                }
                order.push(c.close.clone());
            }
            Some(Panel::Unavailable(..)) => {
                order.extend([c.retry.clone(), c.close.clone(), c.open.clone()]);
            }
            Some(Panel::ReadOnly(..)) => order.extend([c.close.clone(), c.open.clone()]),
            _ => return,
        }
        let n = order.len();
        let next = match order.iter().position(|f| f.is_focused(w)) {
            Some(i) => (i + if back { n - 1 } else { 1 }) % n,
            None if back => n - 1,
            None => 0,
        };
        w.focus(&order[next], cx);
        if let Some(form) = state.form() {
            if c.more.is_focused(w) || c.destination.is_focused(w) || c.all_day.is_focused(w) {
                form.scroll.set_offset(Point::default());
            } else if c.close.is_focused(w)
                || c.save.is_focused(w)
                || c.reload.is_focused(w)
                || !state.editable_form()
            {
                form.scroll.scroll_to_bottom();
            }
            // Re-entering the same text field after a button must reveal it again.
            form.revealed.set(None);
        } else {
            c.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    pub(super) fn event_control_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = &self.calendar;
        if !matches!(
            state.panel,
            Some(Panel::Editor(_) | Panel::ReadOnly(..) | Panel::Unavailable(..))
        ) || state
            .form()
            .is_some_and(|f| f.held(cx) || f.clock.is_some())
        {
            return false;
        }
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        if key == "tab" && !m.control && !m.alt && !m.platform {
            self.tab_event_control(m.shift, w, cx);
            return true;
        }
        if state.form().is_some_and(Form::choosing) {
            return false;
        }
        if key == "enter" && (m.platform || m.control) {
            if !e.is_held {
                self.submit_event(w, cx);
            }
            return true;
        }
        if !matches!(key, "enter" | "space" | " ") || m.alt || m.control || m.platform {
            return false;
        }
        let c = &state.controls;
        if e.is_held {
            return key == "enter";
        }
        if c.close.is_focused(w) {
            self.close_calendar_panel(w, cx);
        } else if c.retry.is_focused(w) && matches!(state.panel, Some(Panel::Unavailable(..))) {
            self.retry_event_detail(w, cx);
        } else if c.open.is_focused(w)
            && (matches!(
                state.panel,
                Some(Panel::ReadOnly(..) | Panel::Unavailable(..))
            ) || state.form().is_some_and(|f| f.uncertain))
        {
            cx.open_url("file:///System/Applications/Calendar.app");
        } else if c.review.is_focused(w) {
            self.review_uncertain_create(state.edit_generation, w, cx);
        } else if !state.editable_form() {
            return false;
        } else if c.more.is_focused(w) {
            self.toggle_event_actions(w, cx);
        } else if c.destination.is_focused(w) {
            self.toggle_event_calendars(w, cx);
        } else if c.all_day.is_focused(w) {
            self.set_all_day(w, cx);
        } else if c.reload.is_focused(w) {
            self.reload_current_event(w, cx);
        } else if c.save.is_focused(w) {
            self.submit_event(w, cx);
        } else {
            // Return in a single-line text field is never a save command.
            return key == "enter";
        }
        true
    }
}

impl AppView {
    fn event_confirmation_enabled(&self, kind: edit::Decision) -> bool {
        if self.busy || self.calendar.saving {
            return false;
        }
        if kind == edit::Decision::Discard {
            return true;
        }
        if !self.calendar.editor_authorized() || self.explorer.opening.is_some() {
            return false;
        }
        let Some(form) = self.calendar.form() else {
            return false;
        };
        let Some(detail) = &form.detail else {
            return false;
        };
        match kind {
            edit::Decision::Delete => {
                self.calendar.can_delete(&detail.event)
                    && self
                        .calendar
                        .writable(form.source())
                        .any(|c| c.id == detail.event.calendar_id)
            }
            edit::Decision::Reload => {
                self.calendar.edit_error.is_some()
                    && self.calendar.prefs.visible(&detail.event.calendar_id)
            }
            edit::Decision::Discard => true,
        }
    }

    pub(super) fn confirmation_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.calendar.form().and_then(|form| form.confirm.as_ref()) else {
            return;
        };
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        if e.is_held || m.control || m.alt || m.platform {
            return;
        }
        let enabled = self.event_confirmation_enabled(ask.kind);
        let on_accept = ask.accept.is_focused(w) && enabled;
        let owner = ask.keep.clone();
        match key {
            "escape" => self.answer_event_confirmation(&owner, false, w, cx),
            "tab" => {
                w.focus(
                    if enabled && !on_accept {
                        &ask.accept
                    } else {
                        &ask.keep
                    },
                    cx,
                );
                if let Some(form) = self.calendar.form() {
                    form.scroll.scroll_to_bottom();
                }
                cx.notify();
            }
            "enter" | "space" | " " if on_accept || ask.keep.is_focused(w) => {
                self.answer_event_confirmation(&owner, on_accept, w, cx);
            }
            _ => {}
        }
    }

    pub(super) fn event_confirmation(
        &self,
        fields: Div,
        ask: &edit::Confirmation,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let label = match ask.kind {
            edit::Decision::Delete => "Delete event",
            edit::Decision::Reload => "Discard and reload",
            edit::Decision::Discard => "Discard changes",
        };
        let enabled = self.event_confirmation_enabled(ask.kind);
        let keep = ask.keep.clone();
        let accept = ask.keep.clone();
        column()
            .child(
                div()
                    .relative()
                    .child(fields.opacity(0.55))
                    .child(div().absolute().inset_0().occlude()),
            )
            .child(
                column()
                    .id("confirm-event-change")
                    .role(Role::AlertDialog)
                    .aria_label(ask.question.clone())
                    .mt(px(6.))
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(rgb(p.line))
                    .child(ask.question.clone())
                    .child(
                        row()
                            .justify_end()
                            .flex_wrap()
                            .child(
                                focus_button(
                                    Button::Ghost.text("keep-event", "Keep editing", p),
                                    &ask.keep,
                                    p,
                                    w,
                                )
                                .on_click(cx.listener(
                                    move |app, _, w, cx| {
                                        app.answer_event_confirmation(&keep, false, w, cx)
                                    },
                                )),
                            )
                            .child(
                                focus_button(
                                    Button::Danger
                                        .action(
                                            "confirm-event",
                                            label,
                                            enabled,
                                            p,
                                            cx.listener(move |app, _, w, cx| {
                                                app.answer_event_confirmation(&accept, true, w, cx)
                                            }),
                                        )
                                        .child(label),
                                    &ask.accept,
                                    p,
                                    w,
                                )
                                .bg(rgb(p.fill)),
                            ),
                    ),
            )
    }
}
