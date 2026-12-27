//! Date selection is kept separate from the authored time and UTC offset.
use super::*;
use chrono::{Local, NaiveDate};
use obim_native_editor::ui::date_picker::{self, DateAction, valid};

fn date_part(value: &str) -> Option<NaiveDate> {
    value
        .trim()
        .get(..10)?
        .parse::<NaiveDate>()
        .ok()
        .filter(valid)
}

pub(super) struct Calendar {
    day: NaiveDate,
    time: Option<Clock>,
    #[cfg(feature = "markdown-check")]
    pub(super) bounds: ui::HitBox,
}

struct Clock {
    field: Entity<PlainTextEditor>,
    separator: String,
    suffix: String,
    _subscriptions: [Subscription; 2],
}

impl Draft {
    pub(super) fn time_input(&self) -> Option<&Entity<PlainTextEditor>> {
        Some(&self.calendar.as_ref()?.time.as_ref()?.field)
    }

    pub(super) fn has_focus(&self, w: &Window, cx: &App) -> bool {
        self.field.read(cx).has_focus(w)
            || self
                .calendar_button
                .as_ref()
                .is_some_and(|b| b.is_focused(w))
            || self.time_input().is_some_and(|t| t.read(cx).has_focus(w))
    }

    pub(super) fn active_input(&self, w: &Window, cx: &App) -> &Entity<PlainTextEditor> {
        self.time_input()
            .filter(|t| t.read(cx).has_focus(w))
            .unwrap_or(&self.field)
    }
}

// Keep the authored separator, fractional seconds and zone. The calendar
// edits civil components without converting the timestamp to local time.
fn clock_parts(value: &str) -> Option<(&str, &str, &str)> {
    let source = value.trim();
    if !frontmatter::is_timestamp(source) || source.len() <= 10 {
        return None;
    }
    let rest = &source[10..];
    let time = rest.trim_start_matches(['T', 't', ' ', '\t']);
    Some((&rest[..rest.len() - time.len()], &time[..8], &time[8..]))
}

impl Clock {
    fn new(
        d: &Draft,
        raw: &str,
        dark: Option<bool>,
        w: &mut Window,
        cx: &mut Context<AppView>,
    ) -> Self {
        let (separator, text, suffix) = clock_parts(raw)
            .or_else(|| clock_parts(&d.original))
            .unwrap_or(("T", "00:00:00", ""));
        let field =
            cx.new(|cx| PlainTextEditor::single_line(text, "Edit time", "HH:MM:SS", dark, w, cx));
        let blur = AppView::watch_field_blur(d.field.entity_id(), &field.focus_handle(cx), w, cx);
        let mut rev = field.read(cx).input.session.snapshot().revision;
        let change = cx.observe(&field, move |app, field, cx| {
            let next = field.read(cx).input.session.snapshot().revision;
            if next != rev && app.details.draft.as_ref().and_then(Draft::time_input) == Some(&field)
            {
                rev = next;
                app.details.problem = None;
                cx.notify();
            }
        });
        Self {
            field,
            separator: separator.into(),
            suffix: suffix.into(),
            _subscriptions: [blur, change],
        }
    }

    fn timestamp(&self, day: NaiveDate, cx: &App) -> Option<String> {
        let text = self.field.read(cx).input.text();
        let text = text.trim();
        let value = format!("{day}{}{text}{}", self.separator, self.suffix);
        (text.len() == 8 && frontmatter::is_timestamp(&value)).then_some(value)
    }
}

impl AppView {
    pub(super) fn toggle_calendar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &mut self.details.draft else {
            return;
        };
        let Control::Value {
            ty: ty @ (FieldType::Date | FieldType::DateTime),
            ..
        } = d.control
        else {
            return;
        };
        if d.calendar.take().is_some() {
            w.focus(&d.field.focus_handle(cx), cx);
        } else {
            let raw = d.field.read(cx).input.text();
            let day = date_part(&raw).unwrap_or_else(|| Local::now().date_naive());
            let time = (ty == FieldType::DateTime).then(|| Clock::new(d, &raw, self.dark, w, cx));
            d.calendar = Some(Calendar {
                day,
                time,
                #[cfg(feature = "markdown-check")]
                bounds: ui::HitBox::default(),
            });
        }
        self.details.problem = None;
        cx.notify();
    }

    fn choose_date(&mut self, day: NaiveDate, w: &mut Window, cx: &mut Context<Self>) {
        let Some(calendar) = self
            .details
            .draft
            .as_mut()
            .and_then(|d| d.calendar.as_mut())
        else {
            return;
        };
        calendar.day = day;
        if calendar.time.is_some() {
            // A pointer selection is still tentative until Apply.
            cx.notify();
        } else {
            self.apply_calendar(w, cx);
        }
    }

    pub(super) fn apply_calendar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(value) = self.calendar_value(w, cx) {
            self.accept_field(Accept::Enter, Some(value), w, cx);
        }
    }

    pub(super) fn calendar_value(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let calendar = self.details.draft.as_ref()?.calendar.as_ref()?;
        let Some(clock) = &calendar.time else {
            return Some(calendar.day.to_string());
        };
        if clock.field.read(cx).input.held() {
            return None;
        }
        let value = clock.timestamp(calendar.day, cx);
        if value.is_none() {
            w.focus(&clock.field.focus_handle(cx), cx);
            self.field_error(Site::Header, "Use a time from 00:00:00 to 23:59:59.", cx);
        }
        value
    }

    pub(super) fn calendar_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(d) = &mut self.details.draft else {
            return false;
        };
        let Some(calendar) = &mut d.calendar else {
            return false;
        };
        let day = calendar.day;
        let clock = calendar.time.as_ref().map(|t| &t.field);
        let in_time = clock.is_some_and(|f| f.read(cx).has_focus(w));
        let moved = match key {
            "escape" => {
                self.toggle_calendar(w, cx);
                return true;
            }
            "enter" => {
                self.apply_calendar(w, cx);
                return true;
            }
            "tab"
                if clock.is_none()
                    && matches!(d.control, Control::Value { creating: true, .. }) =>
            {
                self.apply_calendar(w, cx);
                return true;
            }
            "tab" if clock.is_some() => {
                let field = if in_time { &d.field } else { clock.unwrap() };
                w.focus(&field.focus_handle(cx), cx);
                return true;
            }
            _ if in_time => return false,
            "space" => {
                self.choose_date(day, w, cx);
                return true;
            }
            _ => date_picker::moved_day(day, key),
        };
        let Some(moved) = moved else {
            d.calendar = None;
            cx.notify();
            return false;
        };
        calendar.day = moved;
        cx.notify();
        true
    }

    pub(super) fn date_trigger(
        &self,
        key: &str,
        value: &str,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let name = key.to_owned();
        date_picker::trigger(
            "open-date",
            format!("Choose date for {key}"),
            date_part(value),
            false,
            p,
        )
        .on_click(cx.listener(move |app, _, w, cx| {
            // Commit a prior edit first. A failed edit must keep its own
            // draft and cannot accidentally open a different calendar.
            let Some(row) = app.resolve_row(&name, w, cx) else {
                return;
            };
            if !matches!(app.field(&row, cx).map(|f| &f.value), Some(Value::Date(_))) {
                return;
            }
            app.start_value(Site::Header, &row, None, String::new(), w, cx);
            if app
                .details
                .draft(Site::Header)
                .is_some_and(|d| d.control.row() == Some(&row))
            {
                app.toggle_calendar(w, cx);
            }
        }))
    }

    pub(super) fn calendar_button(&self, d: &Draft, p: Palette, cx: &Context<Self>) -> Option<Div> {
        let trigger = d.calendar_button.as_ref()?;
        let open = d.calendar.is_some();
        let selected = date_part(&d.field.read(cx).input.text());
        let button = date_picker::trigger("choose-day", "Choose date (⌥↓)", selected, open, p)
            .track_focus(trigger)
            .focus(move |s| s.bg(rgb(p.fill)).border_1().border_color(rgb(p.accent)))
            .on_click(d.listener(cx, |app, _, w, cx| app.toggle_calendar(w, cx)));
        let anchor = div().relative().flex_shrink_0().child(button);
        let Some(calendar) = d
            .calendar
            .as_ref()
            .filter(|_| !self.explorer.picker_open() && !self.chrome.sheet_open())
        else {
            return Some(anchor);
        };
        let day = calendar.day;
        let today = Local::now().date_naive();
        let mut grid = date_picker::month_grid(day, p, |action| {
            d.listener(cx, move |app, _, w, cx| match action {
                DateAction::Choose(date) => app.choose_date(date, w, cx),
                DateAction::Browse(date) => {
                    if let Some(calendar) =
                        app.details.draft.as_mut().and_then(|d| d.calendar.as_mut())
                    {
                        calendar.day = date;
                        cx.notify();
                    }
                }
            })
        });
        #[cfg(feature = "markdown-check")]
        {
            grid = grid.relative().child(calendar.bounds.measure());
        }
        let mut footer = row().justify_end().child(
            super::button("today", "Today", p)
                .text_color(rgb(p.accent))
                .on_click(d.listener(cx, move |app, _, w, cx| app.choose_date(today, w, cx))),
        );
        if let Some(time) = &calendar.time {
            grid = grid.child(
                row()
                    .pt(px(6.))
                    .mt(px(3.))
                    .border_t_1()
                    .border_color(rgb(p.line))
                    .child(div().text_color(rgb(p.muted)).child("Time"))
                    .child(div().flex_1())
                    .child(
                        ui::labeled_field(
                            "calendar-time",
                            "Time",
                            true,
                            self.details.error(Site::Header).is_some(),
                            p,
                        )
                        .w(px(118.))
                        .px(px(6.))
                        .child(ui::field_content(time.field.clone())),
                    ),
            );
            if let Some(message) = self.details.error(Site::Header) {
                grid = grid.child(ui::error_message("field-error", message, p));
            }
            footer = footer.child(div().flex_1()).child(
                ui::Button::Primary
                    .control("apply-calendar", "Apply date and time", p)
                    .child("Apply")
                    .on_click(d.listener(cx, |app, _, w, cx| app.apply_calendar(w, cx))),
            );
        }
        grid = grid.child(footer.mt(px(3.)));
        Some(anchor.child(popovers::popup(grid, p, 240.)))
    }
}
