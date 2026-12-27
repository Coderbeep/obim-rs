//! A time picker has its own pending value. Only Apply changes the event.
use super::*;

pub(in crate::standalone::calendar) struct Clock {
    pub(super) field: usize,
    parts: [String; 2],
    active: usize,
    replace: bool,
}

impl Clock {
    fn new(field: usize, value: &str) -> Self {
        let parts = value
            .split_once(':')
            .filter(|(hour, minute)| {
                let valid = |v: &str, max| {
                    v.len() == 2
                        && v.bytes().all(|b| b.is_ascii_digit())
                        && v.parse::<u8>().is_ok_and(|n| n <= max)
                };
                valid(hour, 23) && valid(minute, 59)
            })
            .map(|(hour, minute)| [hour.to_owned(), minute.to_owned()])
            .unwrap_or_default();
        Self {
            field,
            parts,
            active: 0,
            replace: true,
        }
    }

    fn part(&self, index: usize) -> Option<u8> {
        let value = &self.parts[index];
        (value.len() <= 2 && value.bytes().all(|c| c.is_ascii_digit()))
            .then(|| value.parse::<u8>().ok())
            .flatten()
            .filter(|n| *n <= [23, 59][index])
    }

    fn value(&self) -> Option<String> {
        Some(format!("{:02}:{:02}", self.part(0)?, self.part(1)?))
    }

    fn select(&mut self, index: usize) {
        if let Some(value) = self.part(self.active) {
            self.parts[self.active] = format!("{value:02}");
        }
        self.active = index;
        self.replace = true;
    }

    fn step(&mut self, index: usize, increase: bool) {
        self.select(index);
        let value = self.part(index).unwrap_or_default();
        let value = match (index, increase) {
            (0, true) => (value + 1).min(23),
            (0, false) => value.saturating_sub(1),
            (_, true) => (value + 5) % 60,
            (_, false) => (value + 55) % 60,
        };
        self.parts[index] = format!("{value:02}");
    }

    fn key(&mut self, key: &str) {
        let index = self.active;
        match key {
            "tab" | "left" | "right" => self.select(1 - index),
            "up" | "down" => self.step(index, key == "up"),
            "home" | "end" => {
                let max = [23, 59][index];
                self.parts[index] = format!("{:02}", if key == "home" { 0 } else { max });
                self.replace = true;
            }
            "backspace" | "delete" => {
                if self.replace {
                    self.parts[index].clear();
                } else {
                    self.parts[index].pop();
                }
                self.replace = false;
            }
            _ if key.len() == 1 && key.as_bytes()[0].is_ascii_digit() => {
                if self.replace || self.parts[index].len() == 2 {
                    self.parts[index].clear();
                }
                self.parts[index].push_str(key);
                self.replace = false;
            }
            _ => {}
        }
    }
}

impl AppView {
    pub(super) fn toggle_event_clock(
        &mut self,
        field: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.calendar.editable_form() {
            return;
        }
        let form = self.calendar.form_mut().unwrap();
        if form.held(cx) || form.draft.all_day {
            return;
        }
        if form
            .clock
            .as_ref()
            .is_some_and(|clock| clock.field == field)
        {
            self.finish_event_clock(false, w, cx);
            return;
        }
        form.close_choosers();
        form.clock = Some(Clock::new(field, &form.draft.fields[field]));
        w.focus(&self.calendar.focus, cx);
        cx.notify();
    }

    fn finish_event_clock(&mut self, apply: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.calendar.editable_form() {
            return;
        }
        let form = self.calendar.form_mut().unwrap();
        let Some(clock) = &form.clock else {
            return;
        };
        let field = clock.field;
        if apply {
            let Some(value) = clock.value() else {
                return;
            };
            form.draft.change(field, value);
            form.sync(cx);
        }
        form.clock = None;
        w.focus(&form.fields[field].focus_handle(cx), cx);
        if apply {
            self.calendar.edit_error = None;
        }
        cx.notify();
    }

    pub(super) fn event_clock_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if key == "escape" {
            self.finish_event_clock(false, w, cx);
        } else if !m.control && !m.platform && !m.alt {
            if key == "enter" && !event.is_held {
                self.finish_event_clock(true, w, cx);
            } else if let Some(clock) = self.calendar.form_mut().and_then(|f| f.clock.as_mut()) {
                clock.key(key);
                cx.notify();
            }
        }
        // Never allow a secondary Enter binding to submit the parent form.
        cx.stop_propagation();
    }

    fn adjust_event_clock(&mut self, index: usize, increase: Option<bool>, cx: &mut Context<Self>) {
        if let Some(clock) = self.calendar.form_mut().and_then(|f| f.clock.as_mut()) {
            if let Some(increase) = increase {
                clock.step(index, increase);
            } else {
                clock.select(index);
            }
            cx.notify();
        }
    }

    pub(super) fn event_clock(&self, clock: &Clock, p: Palette, cx: &Context<Self>) -> Div {
        let part = |index: usize, name: &'static str| {
            let value = &clock.parts[index];
            let adjust = |increase: bool| {
                let action = if increase { "Increase" } else { "Decrease" };
                Button::Ghost
                    .text(
                        ("event-time-step", index * 2 + usize::from(increase)),
                        if increase { "+" } else { "−" },
                        p,
                    )
                    .aria_label(format!("{action} {}", name.to_lowercase()))
                    .w(px(23.))
                    .px_0()
                    .text_size(px(15.))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.adjust_event_clock(index, Some(increase), cx)
                    }))
            };
            column()
                .gap(px(2.))
                .child(detail(name, p).text_center())
                .child(
                    ui::field_frame(p, index == clock.active, clock.part(index).is_none())
                        .child(adjust(false))
                        .child(
                            div()
                                .id(("event-clock-segment", index))
                                .role(Role::SpinButton)
                                .aria_label(format!("{name} {value}"))
                                .when_some(clock.part(index), |el, n| {
                                    el.aria_numeric_value(f64::from(n))
                                        .aria_numeric_value_step(if index == 0 { 1. } else { 5. })
                                })
                                .cursor_pointer()
                                .w(px(29.))
                                .text_center()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(if value.is_empty() {
                                    "--".to_owned()
                                } else {
                                    value.clone()
                                })
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.adjust_event_clock(index, None, cx)
                                })),
                        )
                        .child(adjust(true)),
                )
        };
        row()
            .flex_shrink_0()
            .flex_wrap()
            .justify_center()
            .gap(px(6.))
            .p(px(7.))
            .rounded(px(9.))
            .bg(rgb(p.fill))
            .child(part(0, "Hours"))
            .child(part(1, "Minutes"))
            .child(
                row()
                    .gap(px(2.))
                    .child(
                        Button::Ghost
                            .text("event-time-cancel", "Cancel", p)
                            .on_click(
                                cx.listener(|app, _, w, cx| app.finish_event_clock(false, w, cx)),
                            ),
                    )
                    .child(
                        Button::Primary
                            .action(
                                "event-time-apply",
                                "Apply time",
                                clock.value().is_some(),
                                p,
                                cx.listener(|app, _, w, cx| app.finish_event_clock(true, w, cx)),
                            )
                            .child("Apply"),
                    ),
            )
    }
}
