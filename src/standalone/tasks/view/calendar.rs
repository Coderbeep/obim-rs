//! A month and the selected day's open tasks across all projects.
#[cfg(all(test, feature = "markdown-check"))]
mod tests;

use super::*;
use chrono::{Datelike, Days};
use note::Date;
use obim_native_editor::ui::context_menu::MenuTrigger;

use crate::standalone::calendar::AGENDA_PAGE;

#[derive(Clone, Copy)]
pub(super) enum TaskAction {
    Open,
    Edit,
    Reschedule,
    NextDay,
    Complete,
}

fn month_start(day: Date) -> Date {
    let first = day.with_day(1).unwrap();
    first - Days::new(first.weekday().num_days_from_monday().into())
}

impl Tasks {
    pub(super) fn tasks_due_on(&self, day: Date) -> Vec<&Arc<TaskNote>> {
        let mut due: Vec<_> = self
            .view
            .ordered
            .iter()
            .filter(|task| task.status == Status::Open && task.fields.due == Some(day))
            .collect();
        due.sort_by(|a, b| board::agenda(a, b));
        due
    }
}

impl AppView {
    pub(in crate::standalone) fn calendar_month(day: Date, next: bool) -> Option<Date> {
        date_picker::adjacent_month(day, next).filter(|date| board::calendar_date(*date))
    }

    /// The inspector uses the entire workspace index. Board filters, hidden
    /// projects and the board's cursor have no bearing on the daily agenda.
    pub(super) fn calendar_day_panel(
        &self,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let calendar = div()
            .id("task-calendar")
            .role(Role::Group)
            .aria_label("Calendar")
            .size_full()
            .track_scroll(&self.tasks.day_scroll)
            .overflow_y_scroll();
        if self.explorer.opening.is_some() {
            return calendar.child(
                div()
                    .p(px(8.))
                    .text_color(rgb(p.muted))
                    .child("Opening folder…"),
            );
        }
        if self.explorer.folder.is_none() {
            return calendar.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .p(px(12.))
                    .text_center()
                    .text_color(rgb(p.muted))
                    .child(
                        Button::Ghost
                            .control("calendar-folder", "Open folder", p)
                            .bg(rgb(p.fill))
                            .text_color(rgb(p.text))
                            .w_full()
                            .child("Open folder…")
                            .on_click(cx.listener(|app, _, w, cx| app.open_task_calendar(w, cx))),
                    ),
            );
        }
        let day = self.calendar_day();
        let due = self.tasks.tasks_due_on(day);
        let events = self.calendar_agenda(day, width, p, cx);
        let label = if events.is_some() {
            "Events and tasks"
        } else {
            "Tasks due"
        };
        let mut agenda = div()
            .id("calendar-agenda")
            .role(Role::Group)
            .aria_label(format!("{label} on {}", day.format("%A, %B %-d, %Y")))
            .mt(px(12.))
            .pt(px(8.))
            .child(self.calendar_day_header(day, p, cx))
            .children(events);
        if !due.is_empty() {
            agenda = agenda.child(
                div()
                    .mt(px(8.))
                    .px(px(4.))
                    .text_color(rgb(p.muted))
                    .text_size(px(metrics::DETAIL))
                    .h(px(18.))
                    .child("Tasks"),
            );
        }
        if let Some(error) = &self.tasks.error {
            agenda = agenda.child(self.calendar_task_error(error, p, cx));
        }
        if !due.is_empty() {
            let limit = self
                .tasks
                .agenda_page
                .filter(|(date, _)| *date == day)
                .map_or(AGENDA_PAGE, |(_, n)| n);
            let more = due.len() > limit;
            agenda = agenda
                .child(
                    div().mt(px(4.)).children(
                        due.into_iter()
                            .take(limit)
                            .map(|task| self.calendar_task_row(task, width, p, cx)),
                    ),
                )
                .when(more, |el| {
                    el.child(
                        self.agenda_more_button("calendar-more-tasks", "Show more tasks", p)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.tasks.agenda_page = Some((day, limit + AGENDA_PAGE));
                                cx.notify();
                            })),
                    )
                });
        } else if self.tasks.error.is_none() && !self.tasks.loaded {
            agenda = agenda.child(
                div()
                    .py(px(16.))
                    .text_color(rgb(p.muted))
                    .text_size(px(metrics::DETAIL))
                    .text_center()
                    .child("Loading tasks…"),
            );
        }
        calendar
            .child(self.task_month_grid(day, width, p, cx))
            .child(agenda)
    }

    pub(super) fn calendar_task_error(&self, error: &str, p: Palette, cx: &Context<Self>) -> Div {
        div()
            .px(px(4.))
            .py(px(8.))
            .flex_shrink_0()
            .text_size(px(metrics::DETAIL))
            .child(
                error_message("calendar-task-error", error.to_owned(), p)
                    .line_clamp(3)
                    .tooltip(tip(error.to_owned(), p)),
            )
            .child(
                Button::Ghost
                    .action(
                        "calendar-retry",
                        "Refresh tasks",
                        !self.busy && !self.tasks.scanning,
                        p,
                        cx.listener(|app, _, w, cx| {
                            if !app.busy && !app.tasks.scanning {
                                app.tasks.error = None;
                                app.refresh_tasks(w, cx);
                                cx.notify();
                            }
                        }),
                    )
                    .text_color(rgb(p.text))
                    .child("Refresh tasks"),
            )
    }

    pub(in crate::standalone::tasks) fn can_edit_calendar_task(
        &self,
        task: &TaskNote,
        cx: &App,
    ) -> bool {
        self.can_change_tab(cx)
            && !self.tasks.floating()
            && self.explorer.folder.is_some()
            && self.explorer.opening.is_none()
            && !self.explorer.switching()
            && self.calendar_visible()
            && (!self.tasks.shown || self.tasks.prefs.task_panel == board::TaskPanel::Day)
            && task.status == Status::Open
            && task.fields.due == Some(self.calendar_day())
    }

    pub(super) fn calendar_task_action(
        &mut self,
        task: Arc<TaskNote>,
        action: TaskAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_edit_calendar_task(&task, cx) {
            return;
        }
        w.focus(&self.inspector.focus, cx);
        if matches!(action, TaskAction::Open) {
            self.open_task_editor(task.path.clone(), None, w, cx);
            return;
        }
        if !task.issues.is_empty()
            || !self
                .tasks
                .view
                .ordered
                .iter()
                .any(|live| live.path == task.path && live.version == task.version)
        {
            self.tasks.error =
                Some("This task changed or needs repair. Refresh before editing.".into());
            cx.notify();
            return;
        }
        match action {
            TaskAction::Open => unreachable!(),
            TaskAction::Edit | TaskAction::Reschedule => {
                self.edit_calendar_task(task, matches!(action, TaskAction::Reschedule), w, cx);
            }
            TaskAction::NextDay => self.change_task(task, Change::NextDay, w, cx),
            TaskAction::Complete => self.change_task(task, Change::Status(Status::Done), w, cx),
        }
    }

    fn calendar_task_row(
        &self,
        task: &Arc<TaskNote>,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let title = &task.fields.title;
        let editable = !self.busy && task.issues.is_empty();
        let defer = editable && task.next_day().is_some();
        let on_action = |action| {
            let task = task.clone();
            cx.listener(move |app, _: &ClickEvent, w, cx| {
                app.calendar_task_action(task.clone(), action, w, cx);
            })
        };
        let trigger = MenuTrigger::default();
        let active = self.tasks.popup.as_ref().is_some_and(
            |p| matches!(&p.source, Menu::CalendarTask(other) if task.path == other.path),
        );
        let options = task.clone();
        let context = task.clone();
        div()
            .id(task.path.clone())
            .group("calendar-task-row")
            .flex()
            .items_center()
            .min_h(px(34.))
            .min_w_0()
            .px(px(4.))
            .gap(px(4.))
            .on_context_menu(cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                if app.can_edit_calendar_task(&context, cx) {
                    app.task_menu(Menu::CalendarTask(context.clone()), Some(e.position), w, cx);
                }
            }))
            .child(
                checkbox_action(
                    "calendar-complete",
                    format!("Complete task {title}"),
                    false,
                    editable,
                    p,
                    on_action(TaskAction::Complete),
                )
                .size(px(metrics::COMPACT))
                .tooltip(tip(format!("Complete {title}"), p)),
            )
            .child(
                Button::Ghost
                    .control("calendar-open-task", format!("Open task {title}"), p)
                    .tooltip(tip(format!("{title}\n{}", task.fields.project), p))
                    .flex_1()
                    .h_auto()
                    .rounded(px(6.))
                    .p(px(4.))
                    .child(div().min_w_0().flex_1().child(title.clone()))
                    .on_click(on_action(TaskAction::Open)),
            )
            .child(
                Button::Ghost
                    .action(
                        "calendar-defer-task",
                        format!("Move {title} to next day"),
                        defer,
                        p,
                        on_action(TaskAction::NextDay),
                    )
                    .tooltip(tip(format!("Move {title} to next day"), p))
                    .h(px(metrics::COMPACT))
                    .px(px(4.))
                    .text_size(px(metrics::DETAIL))
                    .text_color(rgb(p.muted))
                    .when(!active && defer, |el| {
                        el.opacity(0.)
                            .group_hover("calendar-task-row", |el| el.opacity(1.))
                    })
                    .child(if width >= 265. { "Next day" } else { "+1d" }),
            )
            .child(
                icon_button(
                    "calendar-task-actions",
                    format!("Task actions for {title}"),
                    icons::ELLIPSIS,
                    p,
                )
                .size(px(metrics::COMPACT))
                .menu_trigger(&trigger, active)
                .when(active, |el| el.bg(rgb(p.fill)))
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.can_edit_calendar_task(&options, cx) {
                        app.tasks.anchors.calendar_task = trigger.clone();
                        app.task_menu(Menu::CalendarTask(options.clone()), None, w, cx);
                    }
                })),
            )
    }

    fn calendar_day_header(&self, day: Date, p: Palette, cx: &Context<Self>) -> Div {
        let primary = if self.calendar.event_primary() {
            self.calendar_event_action(day, p, cx)
        } else {
            Some(
                Button::Ghost
                    .control(
                        SharedString::from(format!("calendar-add-{day}")),
                        format!("Add task for {}", day.format("%b %-d, %Y")),
                        p,
                    )
                    .aria_keyshortcuts("N")
                    .a11y_synthetic_children(|b| {
                        b.parent_node().set_has_popup(accesskit::HasPopup::Dialog)
                    })
                    .tooltip(tip(format!("New task due {} (N)", day.format("%b %-d")), p))
                    .px(px(7.))
                    .gap(px(3.))
                    .bg(rgb(p.fill))
                    .text_size(px(metrics::DETAIL))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Add task")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if day == app.calendar_day() {
                            app.new_calendar_task(day, w, cx);
                        }
                    })),
            )
        };
        let actions = format!("Day actions for {}", day.format("%A, %B %-d, %Y"));
        row()
            .px(px(4.))
            .h(px(metrics::CONTROL))
            .gap(px(4.))
            .child(
                Button::Ghost
                    .control("calendar-date", actions.clone(), p)
                    .aria_keyshortcuts("Space")
                    .menu_trigger(
                        &self.tasks.anchors.day,
                        self.tasks
                            .popup
                            .as_ref()
                            .is_some_and(|p| matches!(p.source, Menu::Day(_))),
                    )
                    .tooltip(tip(
                        format!("{actions} (Space)\nPress Return to open this day."),
                        p,
                    ))
                    .justify_start()
                    .px(px(4.))
                    .gap(px(3.))
                    .min_w_0()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(day.format("%a %-d %b").to_string()),
                    )
                    .child(mask(icons::CHEVRON, p.muted).size(px(12.)).flex_shrink_0())
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.task_menu(Menu::Day(day), None, w, cx);
                    })),
            )
            // The provider may gain or lose write access while the pointer
            // is over this row. Keep the date menu's hit target stationary.
            .child(
                div()
                    .w(px(76.))
                    .flex_shrink_0()
                    .children(primary.map(|el| el.w_full())),
            )
    }

    fn task_month_grid(&self, day: Date, width: f32, p: Palette, cx: &Context<Self>) -> Div {
        let today = note::today();
        let month = day.format(if width < 230. { "%b %Y" } else { "%B %Y" });
        let arrow = |next: bool| {
            let (id, label) = if next {
                ("calendar-next", "Next month")
            } else {
                ("calendar-prev", "Previous month")
            };
            let dest = Self::calendar_month(day, next);
            arrow_button(
                id,
                label,
                next,
                dest.is_some(),
                p,
                cx.listener(move |app, _, w, cx| {
                    if let Some(dest) = dest {
                        app.select_calendar_day(dest, w, cx);
                    }
                }),
            )
        };
        let nav = div()
            .id("calendar-month")
            .role(Role::Navigation)
            .aria_label("Browse calendar")
            .flex()
            .items_center()
            .h(px(32.))
            .gap(px(2.))
            .px(px(4.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(month.to_string()),
            )
            .child(arrow(false))
            .child(
                Button::Ghost
                    .control("calendar-today", "Today", p)
                    .text_size(px(metrics::DETAIL))
                    .px(px(6.))
                    .h(px(metrics::COMPACT))
                    .child("Today")
                    .on_click(
                        cx.listener(move |app, _, w, cx| app.select_calendar_day(today, w, cx)),
                    ),
            )
            .child(arrow(true));
        let mut grid = div().child(nav).child(
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .h(px(18.))
                .mt(px(8.))
                .text_color(rgb(p.muted))
                .text_size(px(metrics::CAPTION))
                .children(
                    ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
                        .map(|name| div().flex_1().min_w_0().text_center().child(name)),
                ),
        );
        let start = month_start(day);
        for week in 0..6 {
            let mut days = div().flex().gap(px(2.)).mt(px(4.));
            for col in 0..7 {
                let date = start + Days::new(week * 7 + col);
                if board::calendar_date(date) {
                    days = days.child(self.calendar_day_cell(date, day, today, p, cx));
                } else {
                    days = days.child(div().flex_1());
                }
            }
            grid = grid.child(days);
        }
        grid
    }

    pub(in crate::standalone) fn calendar_count(&self, date: Date) -> usize {
        self.tasks
            .view
            .calendar_counts
            .get(&date)
            .copied()
            .unwrap_or(0)
    }

    pub(super) fn open_calendar_day(&mut self, day: Date, w: &mut Window, cx: &mut Context<Self>) {
        if self.can_change_tab(cx) {
            self.leave_inspector(w, cx);
            self.open_date(day, w, cx);
        }
    }

    fn calendar_day_cell(
        &self,
        date: Date,
        day: Date,
        today: Date,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let has_note = self.has_daily_note(date);
        let n = self.calendar_count(date);
        let mut label = date.format("%A, %B %-d, %Y").to_string();
        if date == today {
            label.push_str(" (today)");
        }
        if has_note {
            label.push_str("\nDaily note available");
        }
        if n > 0 {
            let noun = if n == 1 { "task" } else { "tasks" };
            label.push_str(&format!("\n{n} open {noun} due"));
        }
        if let Some(events) = self.calendar.month_event_summary(date) {
            label.push('\n');
            label.push_str(&events);
        }
        let selected = date == day;
        let ink = if selected { p.page } else { p.text };
        let help = if has_note {
            "Double-click or ⌥Return to open the daily note."
        } else {
            "Double-click or ⌥Return to view this day."
        };
        let host = cx.weak_entity();
        div()
            .id(("calendar-day", date.num_days_from_ce() as u32))
            .role(Role::Button)
            .aria_keyshortcuts("Alt+Enter")
            .aria_label(label.clone())
            .aria_selected(selected)
            .tooltip(move |w, cx| {
                // Resolve titles on demand. Rendering a month should not
                // rescan all live task drafts for every grid cell.
                let mut text = label.clone();
                if n > 0
                    && let Some(host) = host.upgrade()
                {
                    for task in host.read(cx).tasks.tasks_due_on(date) {
                        text.push('\n');
                        text.push_str(&task.fields.title);
                    }
                }
                text.push('\n');
                text.push_str(help);
                tip(text, p)(w, cx)
            })
            .cursor_pointer()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .h(px(32.))
            .rounded(px(6.))
            .when(date.month() != day.month(), |el| {
                el.text_color(rgb(p.muted))
            })
            .when(date == today, |el| {
                el.bg(rgb(p.fill)).font_weight(FontWeight::MEDIUM)
            })
            .when(selected, |el| el.bg(rgb(p.text)).text_color(rgb(ink)))
            .when(!selected, |el| el.hover(move |s| s.bg(rgb(p.fill))))
            .on_click(cx.listener(move |app, e: &ClickEvent, w, cx| {
                // A first click in a neighboring month redraws the grid.
                // Open the selection, not the new date under the pointer.
                if e.click_count() == 2 {
                    app.open_calendar_day(day, w, cx);
                } else {
                    app.select_calendar_day(date, w, cx);
                }
            }))
            .child(div().line_height(px(17.)).child(date.day().to_string()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .h(px(8.))
                    .text_size(px(8.))
                    .line_height(px(8.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(ink))
                    .when(has_note, |el| el.child(dot(ink).size(px(3.))))
                    .children(
                        self.calendar
                            .event_dots(date)
                            .take(if has_note && n > 9 { 1 } else { 2 })
                            .map(|color| dot(color).size(px(3.))),
                    )
                    .when(n > 0, |el| {
                        el.child(if n > 9 { "9+".into() } else { n.to_string() })
                    }),
            )
    }
}

#[cfg(test)]
mod month_tests {
    use super::{AppView, month_start, note};

    #[test]
    fn month_grid_starts_on_monday_and_navigation_clamps_to_the_last_day() {
        let jan = note::date("2024-01-31").unwrap();
        let feb = AppView::calendar_month(jan, true).unwrap();
        assert_eq!(feb.to_string(), "2024-02-29");
        assert_eq!(month_start(jan).to_string(), "2024-01-01");
        assert_eq!(month_start(feb).to_string(), "2024-01-29");
        assert_eq!(
            AppView::calendar_month(jan, false).unwrap().to_string(),
            "2023-12-31"
        );
        assert!(AppView::calendar_month(note::date("0100-01-01").unwrap(), false).is_none());
        assert!(AppView::calendar_month(note::date("9999-12-31").unwrap(), true).is_none());
    }
}
