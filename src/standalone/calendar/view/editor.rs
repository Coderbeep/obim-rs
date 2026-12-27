mod chooser;
use super::*;
use chooser::attached;
use chrono::Utc;
use time::{END, END_TIME, START, START_TIME, TITLE};
use ui::date_picker::{self, DateAction};

// Movement by Tab or opening a chooser may target a control below the
// compact card's fold. Reveal it once, without fighting manual scrolling.
fn reveal(form: &Form, index: usize) -> impl IntoElement + use<> {
    let active = Some((index, form.choosing()));
    let changed = form.revealed.replace(active) != active;
    let scroll = form.scroll.clone();
    canvas(
        move |bounds, w, _| {
            if !changed {
                return;
            }
            let view = scroll.bounds();
            let top = view.top() + px(metrics::VIEWPORT_INSET);
            let bottom = view.bottom() - px(metrics::VIEWPORT_INSET);
            let delta = if bounds.top() < top || bounds.size.height > bottom - top {
                top - bounds.top()
            } else if bounds.bottom() > bottom {
                bottom - bounds.bottom()
            } else {
                return;
            };
            scroll.set_offset(scroll.offset() + point(px(0.), delta));
            w.on_next_frame(|w, _| w.refresh());
        },
        |_, _, _, _| (),
    )
    .absolute()
    .inset_0()
}

fn input(
    form: &Form,
    index: usize,
    p: Palette,
    w: &Window,
    cx: &Context<AppView>,
) -> Stateful<Div> {
    let editor = &form.fields[index];
    let focused = editor.read(cx).has_focus(w);
    menus::text_field_keys(
        ui::field_frame(p, focused, false)
            .id(("event-field", index))
            .when(focused && !form.choosing(), |el| {
                el.relative().child(reveal(form, index))
            })
            .flex_1()
            .min_w_0()
            .h(px(32.))
            .px(px(6.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    if let Some(form) = app.calendar.form_mut()
                        && form.choosing()
                    {
                        form.close_choosers();
                        cx.notify();
                    }
                }),
            )
            .child(editor.clone()),
        editor,
    )
}

impl AppView {
    fn event_date(
        &mut self,
        field: usize,
        action: Option<DateAction>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.calendar.editable_form() {
            return;
        }
        let form = self.calendar.form_mut().unwrap();
        if form.held(cx) {
            return;
        }
        match action {
            Some(DateAction::Choose(day)) => {
                form.draft.change(field, day.to_string());
                form.sync(cx);
                form.picker = None;
                self.calendar.edit_error = None;
            }
            Some(DateAction::Browse(day)) => form.picker = Some((field, day)),
            None => {
                let open = form.picker.is_some_and(|(i, _)| i == field);
                form.close_choosers();
                form.picker = if open {
                    None
                } else {
                    Some((
                        field,
                        form.draft.fields[field]
                            .parse()
                            .ok()
                            .filter(date_picker::valid)
                            .unwrap_or_else(|| Local::now().date_naive()),
                    ))
                };
                w.focus(&form.fields[field].focus_handle(cx), cx);
            }
        }
        cx.notify();
    }

    pub(super) fn set_all_day(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.calendar.editable_form() {
            return;
        }
        let form = self.calendar.form_mut().unwrap();
        if form.held(cx) {
            return;
        }
        form.close_choosers();
        form.draft.toggle_all_day();
        form.sync(cx);
        if form.draft.all_day
            && [START_TIME, END_TIME]
                .iter()
                .any(|&i| form.fields[i].read(cx).has_focus(w))
        {
            w.focus(&form.fields[START].focus_handle(cx), cx);
        }
        self.calendar.edit_error = None;
        cx.notify();
    }

    fn choose_occurrence(
        &mut self,
        edge: usize,
        time: chrono::DateTime<Utc>,
        cx: &mut Context<Self>,
    ) {
        if self.calendar.editable_form()
            && let Some(form) = self.calendar.form_mut()
            && !form.held(cx)
            && form.draft.choices(edge).contains(&time)
        {
            form.close_choosers();
            form.draft.choose(edge, time);
            form.sync(cx);
            self.calendar.edit_error = None;
            cx.notify();
        }
    }

    fn step_event(&mut self, edge: usize, later: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.calendar.editable_form() {
            return;
        }
        let form = self.calendar.form_mut().unwrap();
        if form.held(cx) {
            return;
        }
        form.close_choosers();
        let result = form.draft.step(edge, later);
        if result.is_ok() {
            form.sync(cx);
        }
        let field = START + edge * 2 + usize::from(!form.draft.all_day);
        w.focus(&form.fields[field].focus_handle(cx), cx);
        self.calendar.edit_error = result.err().map(str::to_owned);
        cx.notify();
    }

    pub(super) fn toggle_event_actions(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.calendar.editable_form() {
            return;
        }
        let form = self.calendar.form_mut().unwrap();
        if form.detail.is_none() || form.held(cx) {
            return;
        }
        let open = form.actions_open;
        form.close_choosers();
        form.actions_open = !open;
        w.focus(&self.calendar.controls.more, cx);
        cx.notify();
    }

    fn delete_from_actions(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.calendar.form_mut()
            && form.actions_open
        {
            form.close_choosers();
            self.confirm_event_delete(w, cx);
            cx.notify();
        }
    }

    pub(super) fn toggle_event_calendars(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.calendar.form() else {
            return;
        };
        if !self.calendar.editable_form() || form.held(cx) {
            return;
        }
        if form.destination_focus.is_none() && !self.calendar.can_change_destination(form) {
            return;
        }
        let from_button = self.calendar.controls.destination.is_focused(w);
        let selected = if form.destination_focus.is_none() {
            self.calendar
                .writable(form.source())
                .enumerate()
                .find(|(_, c)| c.id == form.draft.calendar_id)
                .or_else(|| self.calendar.writable(form.source()).enumerate().next())
                .map(|(index, calendar)| (index, calendar.id.clone()))
        } else {
            None
        };
        let form = self.calendar.form_mut().unwrap();
        form.close_choosers();
        if let Some((index, id)) = selected {
            form.destination_focus = Some(id);
            form.destination_scroll.scroll_to_item(index);
        }
        if !from_button {
            w.focus(&form.fields[TITLE].focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn choose_event_calendar(&mut self, calendar_id: String, cx: &mut Context<Self>) {
        let Some(form) = self.calendar.form() else {
            return;
        };
        if !self.calendar.editable_form()
            || form.held(cx)
            || !self
                .calendar
                .writable(form.source())
                .any(|c| c.id == calendar_id)
        {
            return;
        }
        let form = self.calendar.form_mut().unwrap();
        form.close_choosers();
        form.draft.calendar_id = calendar_id;
        self.calendar.edit_error = None;
        cx.notify();
    }

    pub(super) fn event_alt_down(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.calendar.form() else {
            return;
        };
        if !self.calendar.editable_form() || form.held(cx) || form.clock.is_some() {
            return;
        }
        let field = form
            .fields()
            .find(|&i| form.fields[i].read(cx).has_focus(w))
            .unwrap_or(TITLE);
        match field {
            START | END => self.event_date(field, None, w, cx),
            START_TIME | END_TIME => {
                let edge = usize::from(field == END_TIME);
                let choices = form.draft.choices(edge);
                if let [a, b] = choices.as_slice() {
                    let next = if form.draft.selected(edge, *a) {
                        *b
                    } else {
                        *a
                    };
                    self.choose_occurrence(edge, next, cx);
                } else {
                    self.toggle_event_clock(field, w, cx);
                }
            }
            TITLE => self.toggle_event_calendars(w, cx),
            _ => {}
        }
    }

    pub(super) fn calendar_input_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.calendar.popover.switch_warning {
            self.calendar.popover.switch_warning = false;
            cx.notify();
        }
        if self.calendar.saving {
            cx.stop_propagation();
            return;
        }
        if self.calendar.confirming() {
            self.confirmation_key(e, w, cx);
            cx.stop_propagation();
            return;
        }
        if self.event_control_key(e, w, cx) {
            cx.stop_propagation();
            return;
        }
        let Some(form) = self.calendar.form() else {
            return;
        };
        let m = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        if !self.calendar.editable_form() {
            if key == "escape" {
                self.close_calendar_panel(w, cx);
            } else if key == "r" && !e.is_held && !m.alt && !m.platform && !m.control && !m.shift {
                self.review_uncertain_create(self.calendar.edit_generation, w, cx);
            } else if matches!(key, "enter" | "space" | " ")
                && !e.is_held
                && !form.uncertain
                && self.calendar.controls.retry.is_focused(w)
            {
                self.retry_calendar_read(cx);
            }
            cx.stop_propagation();
            return;
        }
        if form.held(cx) {
            return;
        }
        if form.clock.is_some() {
            self.event_clock_key(e, w, cx);
            return;
        }
        let field = form
            .fields()
            .find(|&i| form.fields[i].read(cx).has_focus(w))
            .unwrap_or(TITLE);
        match key {
            "escape" if form.choosing() => {
                self.calendar.form_mut().unwrap().close_choosers();
                cx.notify();
            }
            _ if form.actions_open => {
                if matches!(key, "enter" | "space" | " ")
                    && !e.is_held
                    && !m.alt
                    && !m.control
                    && !m.platform
                {
                    self.delete_from_actions(w, cx);
                }
            }
            _ if let Some(focused) = &form.destination_focus
                && key != "tab" =>
            {
                if matches!(key, "enter" | "space" | " ") && !e.is_held {
                    // This validates the captured ID against the live catalog.
                    // A missing destination leaves the chooser open.
                    self.choose_event_calendar(focused.clone(), cx);
                    cx.stop_propagation();
                    return;
                }
                let calendars: Vec<_> = self
                    .calendar
                    .writable(form.source())
                    .map(|c| c.id.clone())
                    .collect();
                let count = calendars.len();
                if count > 0 {
                    let current = calendars.iter().position(|id| id == focused);
                    let selected = match key {
                        "up" => Some(current.map_or(count - 1, |i| (i + count - 1) % count)),
                        "down" => Some(current.map_or(0, |i| (i + 1) % count)),
                        "home" => Some(0),
                        "end" => Some(count - 1),
                        _ => None,
                    };
                    if let Some(selected) = selected {
                        let form = self.calendar.form_mut().unwrap();
                        form.destination_focus = Some(calendars[selected].clone());
                        form.destination_scroll.scroll_to_item(selected);
                        cx.notify();
                    }
                }
            }
            _ if form.picker.is_some() && !m.alt && !m.platform && !m.control && key != "tab" => {
                let (i, day) = form.picker.unwrap();
                if matches!(key, "enter" | "space") {
                    self.event_date(i, Some(DateAction::Choose(day)), w, cx);
                } else if let Some(next) = date_picker::moved_day(day, key) {
                    self.event_date(i, Some(DateAction::Browse(next)), w, cx);
                } else {
                    self.calendar.form_mut().unwrap().picker = None;
                    cx.notify();
                    return;
                }
            }
            "down" if m.alt => self.event_alt_down(w, cx),
            "up" | "down" if field != TITLE && !m.alt && !m.control && !m.platform && !m.shift => {
                self.step_event(usize::from(field >= END), key == "up", w, cx);
            }
            "a" if m.control && m.shift => self.set_all_day(w, cx),
            "delete" if m.control && !e.is_held => self.confirm_event_delete(w, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn event_fields(
        &self,
        form: &Form,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        if self.calendar.saving {
            return column().child(detail("Updating Apple Calendar…", p));
        }
        if form.uncertain {
            let generation = self.calendar.edit_generation;
            return column()
                .child(div().line_clamp(3).child(form.draft.fields[TITLE].clone()))
                .child(detail(
                    if form.detail.is_none() {
                        "The change may already be saved. Check Apple Calendar before trying again. Creating again could duplicate the event."
                    } else {
                        "The change may already be saved. Check Apple Calendar before trying again."
                    },
                    p,
                ))
                .when(form.detail.is_none(), |el| {
                    el.child(
                        focus_button(
                            Button::Primary.text("review-event-save", "Review unfinished save", p),
                            &self.calendar.controls.review,
                            p,
                            w,
                        )
                            .aria_keyshortcuts("R")
                            .tooltip(tip("Review unfinished save (R)", p))
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.review_uncertain_create(generation, w, cx)
                            })),
                    )
                })
                .child(
                    row().justify_end().flex_wrap()
                        .child(self.close_event_button("Hide", p, w, cx))
                        .child(self.open_calendar_button(p, w, cx)),
                );
        }
        if !self.calendar.editor_authorized() {
            if let Some(ask) = &form.confirm {
                let title =
                    column().child(div().truncate().child(form.draft.fields[TITLE].clone()));
                return self.event_confirmation(title, ask, p, w, cx);
            }
            return column()
                .child(div().truncate().child(form.draft.fields[TITLE].clone()))
                .child(detail(
                    "Your draft is here. Restore Calendar access before editing or saving.",
                    p,
                ))
                .when_some(self.calendar.status.restriction(), |el, reason| {
                    el.child(detail(reason, p))
                })
                .when_some(self.calendar.error.as_ref(), |el, error| {
                    el.child(error_message("event-access-error", error.to_owned(), p))
                })
                .child(
                    focus_button(
                        self.recheck_access_button("event-recheck", p, cx),
                        &self.calendar.controls.retry,
                        p,
                        w,
                    )
                    .bg(rgb(p.fill)),
                )
                .child(self.close_event_button("Cancel", p, w, cx));
        }
        let calendar = self
            .calendar
            .writable(form.source())
            .find(|c| c.id == form.draft.calendar_id);
        let mut content = column()
            .gap(px(10.))
            .child(
                row()
                    .child(input(form, TITLE, p, w, cx))
                    .when(form.detail.is_some(), |el| {
                        el.child(self.more_event_actions(form, p, w, cx))
                    }),
            )
            .child(self.event_metadata(form, calendar, p, w, cx))
            .child(div().h(px(1.)).bg(rgb(p.line)));
        for (edge, (field, title)) in [(START, "Starts"), (END, "Ends")].into_iter().enumerate() {
            let time = field + 1;
            let edge_name = if edge == 0 { "Start" } else { "End" };
            let day = row().gap(px(3.)).child(input(form, field, p, w, cx)).child(
                date_picker::trigger(
                    if edge == 0 { "pick-start" } else { "pick-end" },
                    format!("Choose {} date (⌥↓)", edge_name.to_lowercase()),
                    ui::date_input::input_date(&form.draft.fields[field]),
                    form.picker.is_some_and(|(i, _)| i == field),
                    p,
                )
                .on_click(cx.listener(move |app, _, w, cx| app.event_date(field, None, w, cx)))
                .when_some(
                    form.picker.filter(|(i, _)| *i == field),
                    |el, (_, date)| {
                        let picker = date_picker::month_grid(date, p, |action| {
                            cx.listener(move |app, _, w, cx| {
                                if app
                                    .calendar
                                    .form()
                                    .is_some_and(|form| form.picker == Some((field, date)))
                                {
                                    app.event_date(field, Some(action), w, cx);
                                }
                            })
                        })
                        .id("event-date-grid");
                        attached(el, picker, field, form, p, w, cx)
                    },
                ),
            );
            let narrow = width < 304.;
            let controls = if form.draft.all_day {
                day
            } else {
                let clock = row().gap(px(3.)).child(input(form, time, p, w, cx)).child(
                    icon_button(
                        if edge == 0 {
                            "pick-start-time"
                        } else {
                            "pick-end-time"
                        },
                        format!("Choose {} time", edge_name.to_lowercase()),
                        ui::icons::CLOCK,
                        p,
                    )
                    .aria_expanded(form.clock.as_ref().is_some_and(|c| c.field == time))
                    .on_click(cx.listener(move |app, _, w, cx| app.toggle_event_clock(time, w, cx)))
                    .when_some(
                        form.clock.as_ref().filter(|clock| clock.field == time),
                        |el, clock| {
                            let picker = self.event_clock(clock, p, cx).id("event-clock-picker");
                            attached(el, picker, time, form, p, w, cx)
                        },
                    ),
                );
                if narrow {
                    column().child(day).child(clock)
                } else {
                    row()
                        .child(day.flex_1())
                        .child(clock.w(px(100.)).flex_shrink_0())
                }
            };
            let valid = form.draft.valid_endpoint(edge);
            let steps = row()
                .id(("event-stepper", edge))
                .role(Role::Group)
                .aria_label(format!(
                    "{edge_name} {} steps",
                    if form.draft.all_day { "day" } else { "time" }
                ))
                .rounded(px(metrics::CONTROL_RADIUS))
                .bg(rgb(p.fill))
                .gap_0()
                .flex_shrink_0()
                .children([false, true].map(|later| {
                    let (sign, direction, key) = if later {
                        ("+", "later", "↑")
                    } else {
                        ("−", "earlier", "↓")
                    };
                    let (unit, long) = if form.draft.all_day {
                        ("1d", "1 day")
                    } else {
                        ("15m", "15 minutes")
                    };
                    let label = format!("{edge_name} {direction} by {long}");
                    Button::Ghost
                        .action(
                            ("step-event", 2 * edge + usize::from(later)),
                            label.clone(),
                            valid,
                            p,
                            cx.listener(move |app, _, w, cx| app.step_event(edge, later, w, cx)),
                        )
                        .tooltip(tip(format!("{label} ({key})"), p))
                        .w(px(46.))
                        .px(px(2.))
                        .text_color(rgb(p.muted))
                        .child(format!("{sign}{unit}"))
                }));
            content = content.child(if width < 418. {
                column()
                    .gap(px(2.))
                    .flex_shrink_0()
                    .child(row().child(detail(title, p).flex_1()).child(steps))
                    .child(controls)
            } else {
                row()
                    .flex_shrink_0()
                    .child(detail(title, p).w(px(43.)))
                    .child(controls.flex_1())
                    .child(steps)
            });
            if !form.draft.all_day {
                let choices = form.draft.choices(edge);
                if choices.len() == 2 {
                    content = content.child(
                        row()
                            .flex_wrap()
                            .child(detail(format!("{edge_name} offset"), p))
                            .children(choices.into_iter().enumerate().map(|(i, t)| {
                                let selected = form.draft.selected(edge, t);
                                Button::Ghost
                                    .text(
                                        ("event-occurrence", 2 * edge + i),
                                        form.draft.offset_label(t),
                                        p,
                                    )
                                    .aria_selected(selected)
                                    .tooltip(tip(format!("{} UTC (⌥↓)", t.format("%H:%M")), p))
                                    .when(selected, |el| el.bg(rgb(p.line)))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.choose_occurrence(edge, t, cx)
                                    }))
                            })),
                    );
                }
            }
        }
        if form.draft.all_day {
            content = content.child(detail("The end date is included.", p));
        } else if form.draft.zone != time::system_zone() {
            content = content.child(detail(format!("Times in {}", form.draft.zone), p));
        }
        if let Some(detail_event) = &form.detail
            && !detail_event.event.location.is_empty()
        {
            content = content.child(detail(detail_event.event.location.clone(), p));
        }
        if let Some(ask) = &form.confirm {
            return self.event_confirmation(content, ask, p, w, cx);
        }
        let input = form.draft.input();
        let can_save = self.calendar.can_submit_event();
        if self.can_reload_event(cx) {
            content = content.child(
                focus_button(
                    Button::Ghost.text("reload-event", "Reload current event", p),
                    &self.calendar.controls.reload,
                    p,
                    w,
                )
                .bg(rgb(p.fill))
                .tooltip(tip("Reload current event (⌘R)", p))
                .on_click(cx.listener(|app, _, w, cx| app.reload_current_event(w, cx))),
            );
        } else if self.calendar.edit_error.is_none() {
            if calendar.is_none() {
                content = content.child(detail(
                    "Choose a visible, writable calendar before saving.",
                    p,
                ));
            } else if let Err(error) = input
                && !form.draft.fields[TITLE].trim().is_empty()
            {
                content = content.child(error_message("event-validation", error, p));
            }
        }
        let (save_label, save_action) = if form.detail.is_some() {
            ("Save", "Save event")
        } else {
            ("Create", "Create event")
        };
        content.child(
            row()
                .flex_wrap()
                .mt(px(6.))
                .pt(px(8.))
                .border_t_1()
                .border_color(rgb(p.line))
                .child(div().flex_1())
                .child(self.close_event_button("Cancel", p, w, cx))
                .child(
                    focus_button(
                        Button::Primary
                            .action(
                                "save-event",
                                save_action,
                                can_save,
                                p,
                                cx.listener(|app, _, w, cx| app.submit_event(w, cx)),
                            )
                            .child(save_label),
                        &self.calendar.controls.save,
                        p,
                        w,
                    )
                    .tooltip(tip("Save event (⌘↩)", p)),
                ),
        )
    }
}
