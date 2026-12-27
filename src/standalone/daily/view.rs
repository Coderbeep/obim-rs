use super::*;
use accesskit::Role;
use obim_native_editor::ui::*;

fn week(date: NaiveDate) -> String {
    let iso = date.iso_week();
    let mut label = format!("Week {}", iso.week());
    if iso.year() != date.year() {
        label.push_str(&format!(", {}", iso.year()));
    }
    label
}

impl AppView {
    pub(in crate::standalone) fn day_notice(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let day = self.undoable_day(cx)?;
        if self.chrome.sheet_open() || self.explorer.picker_open() || self.external.reviewing() {
            return None;
        }
        let document = day.document;
        let path = day
            .path
            .strip_prefix(self.explorer.root()?)
            .ok()?
            .display()
            .to_string();
        let width = (zoom::base(w.viewport_size().width) - 32.).clamp(200., 382.);
        Some(
            notice("daily-created", format!("Daily note created. {path}"), p)
                .right(px(16.))
                .bottom(px(40.))
                .w(px(width))
                .child(notice_message(
                    "Daily note created",
                    muted(path.clone(), p)
                        .id("created-day-path")
                        .truncate()
                        .tooltip(tip(path, p)),
                ))
                .child(
                    Button::Outline
                        .control("undo-day", "Undo daily note creation", p)
                        .tooltip(tip("Move this empty note to Trash", p))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.undoable_day(cx).is_some_and(|d| d.document == document) {
                                app.undo_day_creation(w, cx);
                            }
                        }))
                        .child("Undo"),
                )
                .child(
                    icon_button(
                        "dismiss-day-undo",
                        "Dismiss daily note notification",
                        icons::CLOSE,
                        p,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| app.dismiss_day_undo(document, cx))),
                ),
        )
    }

    pub(in crate::standalone) fn workspace_item(
        &self,
        id: EntityId,
        width: f32,
        p: Palette,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.tab_file(id).empty_day.is_none() {
            return self.editor_with_recovery(id, width, p, cx);
        }
        let pending = self.tabs.navigating.contains_key(&id);
        let width = if self.chrome.single() {
            width.min(696.)
        } else {
            width
        };
        let gutter = PlainTextEditor::markdown_page_inset(width);
        let scroll = w.use_keyed_state(("empty-day-handle", id.as_u64()), cx, |_, _| {
            ScrollHandle::new()
        });
        let scroll = scroll.read(cx).clone();
        let card = div()
            .id(("empty-daily-scroll", id.as_u64()))
            .track_scroll(&scroll)
            .role(Role::Group)
            .aria_label("Empty daily note day")
            .size_full()
            .font_family(metrics::FONT)
            .text_color(rgb(p.text))
            .bg(rgb(p.document().paper))
            .overflow_y_scroll()
            .children(self.daily_heading(id, width, p, cx))
            .child(self.empty_day_view(id, pending, p, cx).mx(px(gutter)));
        div()
            .relative()
            .size_full()
            .child(card)
            .child(VerticalScrollbar::scroll(
                ("empty-day-scrollbar", id.as_u64()),
                &scroll,
                p.dark(),
            ))
            .into_any_element()
    }

    pub(in crate::standalone) fn daily_heading(
        &self,
        id: EntityId,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let day = self.daily_date(id)?;
        let title = day.format("%A, %B %-d, %Y").to_string();
        let today = Local::now().date_naive() == day;
        let pending = self.tabs.navigating.contains_key(&id);
        let local = self.day_key(id).is_some();
        let arrow = |next: bool| {
            let label = if next { "Next day" } else { "Previous day" };
            let enabled = local && !pending && adjacent(day, next).is_some();
            arrow_button(
                ("day-nav", next as u32),
                label,
                next,
                enabled,
                p,
                cx.listener(move |app, _, w, cx| {
                    if app.tabs.position(id).is_some() && app.daily_date(id) == Some(day) {
                        app.adjacent_day(id, next, w, cx);
                    }
                }),
            )
            .size(px(metrics::CONTROL))
        };
        let width = if self.chrome.single() {
            width.min(696.)
        } else {
            width
        };
        let narrow = width < 456.;
        let gutter = PlainTextEditor::markdown_page_inset(width);
        let heading = row()
            .id("daily-heading")
            .role(Role::Group)
            .aria_label("Daily note")
            .font_family(metrics::FONT)
            .text_color(rgb(p.text))
            .w_full()
            .flex_shrink_0()
            .pl(px(gutter))
            .pr(px(if narrow { 14. } else { 28. }))
            .py(px(14.))
            .gap(px(6.))
            .child(
                column()
                    .flex_1()
                    .gap(px(4.))
                    .child(
                        div()
                            .id("date-heading")
                            .truncate()
                            .role(Role::Heading)
                            .aria_label(title.clone())
                            .tooltip(tip(title.clone(), p))
                            .text_size(px(if narrow { 17. } else { 24. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if width < 304. {
                                day.format("%b %-d, %Y").to_string()
                            } else if narrow {
                                day.format("%a, %b %-d, %Y").to_string()
                            } else {
                                title
                            }),
                    )
                    .child(
                        row()
                            .gap(px(9.))
                            .text_size(px(metrics::BODY))
                            .text_color(rgb(p.muted))
                            .child(week(day))
                            .when(today, |el| {
                                el.child(
                                    div()
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(rgb(p.line))
                                        .px(px(6.))
                                        .text_size(px(metrics::CAPTION))
                                        .child("Today"),
                                )
                            }),
                    ),
            )
            .when(!pending && self.task_day(id).is_some(), |el| {
                el.child(
                    icon_button(
                        "daily-calendar",
                        "Show this day in the Calendar sidebar",
                        icons::CALENDAR,
                        p,
                    )
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.can_change_tab(cx)
                            && app.tabs.position(id).is_some()
                            && !app.tabs.navigating.contains_key(&id)
                            && app.task_day(id) == Some(day)
                            && app.activate_column(id, w, cx)
                        {
                            app.select_calendar_day(day, w, cx);
                        }
                    })),
                )
            })
            .child(arrow(false))
            .child(arrow(true));

        Some(heading)
    }

    fn empty_day_view(
        &self,
        id: EntityId,
        pending: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let local = self.day_key(id).is_some();
        let attempt = self.day_attempt(id);
        let error = attempt
            .and_then(|a| a.error.as_deref())
            .filter(|_| !pending);
        let action = if pending && attempt.is_some_and(|a| a.error.is_none()) {
            "Creating daily note…"
        } else if pending {
            "Opening daily note…"
        } else {
            "Create daily note"
        };
        let document = self.tab_file(id).id;
        let allow_templates = self.task_day(id).is_some();
        let show_templates = move |app: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
            if app.can_change_tab(cx)
                && app.tabs.position(id).is_some()
                && app.tab_file(id).id == document
                && app.tab_file(id).empty_day.is_some()
                && !app.tabs.navigating.contains_key(&id)
                && app.task_day(id).is_some()
                && app.activate_column(id, w, cx)
            {
                app.show_daily_templates(w, cx);
            }
        };
        let label = if local {
            "Capture your thoughts and plans in a daily note."
        } else {
            "Return to the original workspace to create this note."
        };
        column()
            .id("empty-daily-note")
            .track_focus(&self.tab_editor(id).focus_handle(cx))
            .items_center()
            .justify_center()
            .min_h(px(280.))
            .rounded(px(9.))
            .border_1()
            .border_dashed()
            .border_color(rgb(p.line))
            .p(px(16.))
            .gap(px(8.))
            .text_center()
            .child(
                row()
                    .justify_center()
                    .size(px(40.))
                    .mb(px(8.))
                    .rounded(px(10.))
                    .bg(rgb(p.hover))
                    .child(mask(icons::CALENDAR, p.text).size(px(24.))),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("No note for this day"),
            )
            .child(
                div()
                    .text_color(rgb(p.muted))
                    .text_size(px(metrics::DIALOG_TEXT))
                    .line_height(px(22.))
                    .max_w(px(384.))
                    .child(label),
            )
            .when(local, |el| {
                el.on_key_down(cx.listener(move |app, e: &KeyDownEvent, w, cx| {
                    if e.keystroke.key == "enter"
                        && (e.keystroke.modifiers == Modifiers::default()
                            || allow_templates && e.keystroke.modifiers == Modifiers::shift())
                        && !e.is_held
                        && !pending
                        && app.tabs.position(id).is_some()
                        && app.tab_file(id).id == document
                    {
                        if e.keystroke.modifiers.shift {
                            show_templates(app, w, cx);
                        } else {
                            app.create_daily_note(id, w, cx);
                        }
                        cx.stop_propagation();
                    }
                }))
                .child(
                    row()
                        .mt(px(16.))
                        .w_full()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(8.))
                        .text_size(px(metrics::BODY))
                        .child(
                            Button::Primary
                                .action(
                                    "create-daily-note",
                                    action,
                                    !pending,
                                    p,
                                    cx.listener(move |app, _, w, cx| {
                                        if app.tabs.position(id).is_some()
                                            && app.tab_file(id).id == document
                                        {
                                            app.create_daily_note(id, w, cx);
                                        }
                                    }),
                                )
                                .when(pending, |el| el.role(Role::Status))
                                .when(!pending, |el| el.tooltip(tip("Create daily note  ↩", p)))
                                .h(px(32.))
                                .px(px(12.))
                                .gap(px(6.))
                                .child(mask(icons::PLUS, p.page).size(px(14.)))
                                .child(action),
                        )
                        .children(allow_templates.then(|| {
                            Button::Outline
                                .action(
                                    "template-daily-note",
                                    "Create daily note from template",
                                    !pending,
                                    p,
                                    cx.listener(move |app, _, w, cx| show_templates(app, w, cx)),
                                )
                                .tooltip(tip("Create from template  ⇧↩", p))
                                .h(px(32.))
                                .px(px(12.))
                                .child("From template…")
                        })),
                )
                .when_some(error, |el, reason| {
                    let message = "The daily note could not be created. Please try again.";
                    el.child(
                        error_message("daily-create-error", message, p)
                            .aria_label(format!("{message} {reason}"))
                            .max_w(px(384.))
                            .text_size(px(metrics::BODY))
                            .line_height(px(19.))
                            .child(
                                div()
                                    .text_size(px(metrics::DETAIL))
                                    .child(reason.to_owned()),
                            ),
                    )
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Path, adjacent, date, week};
    #[test]
    fn adjacent_days_respect_the_supported_years_and_leap_dates() {
        let day = |name| date(Path::new(name)).unwrap();
        assert!(adjacent(day("0100-01-01.md"), false).is_none());
        assert!(adjacent(day("9999-12-31.md"), true).is_none());
        assert_eq!(
            adjacent(day("2024-03-01.md"), false),
            Some(day("2024-02-29.md"))
        );
        assert_eq!(
            adjacent(day("2025-02-28.md"), true),
            Some(day("2025-03-01.md"))
        );
    }

    #[test]
    fn exact_filenames_and_iso_week_years() {
        for invalid in [
            "2025-02-29.md",
            "2024-2-29.md",
            "2024-02-29.txt",
            "2024-02-29.MD",
            "--2025-09-11.md",
        ] {
            assert!(date(Path::new(invalid)).is_none());
        }
        assert_eq!(
            week(date(Path::new("2024-12-30.md")).unwrap()),
            "Week 1, 2025"
        );
        assert_eq!(week(date(Path::new("2024-02-29.md")).unwrap()), "Week 9");
    }
}
