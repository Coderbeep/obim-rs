//! Shared civil-date controls for Note Details and the task form.
//! Browsing a month moves the highlight without accepting a value.
use super::zoom::px;
use super::{Palette, arrow_button, icon_button, icons, metrics};
use chrono::{Datelike, Days, Local, Months, NaiveDate};
use gpui::{prelude::*, *};

pub fn valid(d: &NaiveDate) -> bool {
    (1..=9999).contains(&d.year())
}

/// Keep the day of month if possible and clamp to the final valid day.
/// Hosts can further restrict the selectable interval.
pub fn adjacent_month(d: NaiveDate, forward: bool) -> Option<NaiveDate> {
    if forward {
        d.checked_add_months(Months::new(1))
    } else {
        d.checked_sub_months(Months::new(1))
    }
    .filter(valid)
}

/// None means the input should handle this key. At a supported date limit,
/// consume navigation and leave the highlighted day in place.
pub fn moved_day(day: NaiveDate, key: &str) -> Option<NaiveDate> {
    let moved = match key {
        "up" => day.checked_sub_days(Days::new(7)),
        "down" => day.checked_add_days(Days::new(7)),
        "left" => day.pred_opt(),
        "right" => day.succ_opt(),
        "pageup" | "pagedown" => adjacent_month(day, key == "pagedown"),
        "home" => Some(Local::now().date_naive()),
        _ => return None,
    };
    Some(moved.filter(valid).unwrap_or(day))
}

#[derive(Clone, Copy)]
pub enum DateAction {
    Choose(NaiveDate),
    Browse(NaiveDate),
}

/// Keep the committed date on the trigger while browsing another month.
pub fn trigger(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: Option<NaiveDate>,
    expanded: bool,
    p: Palette,
) -> Stateful<Div> {
    icon_button(id, label, icons::CALENDAR_FRAME, p)
        .relative()
        .aria_expanded(expanded)
        .when(expanded, |el| el.bg(rgb(p.fill)))
        .when_some(selected, |el, date| {
            el.child(
                div()
                    .absolute()
                    .inset_0()
                    .pt(px(3.5))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(7.5))
                    .line_height(px(9.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.muted))
                    .child(date.day().to_string()),
            )
        })
}

pub fn month_grid<L>(day: NaiveDate, p: Palette, listener: impl Fn(DateAction) -> L) -> Div
where
    L: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    month_grid_with_selection(day, Some(day), p, listener)
}

/// Browsing another month need not replace or create a selected date.
pub fn month_grid_with_selection<L>(
    day: NaiveDate,
    selected: Option<NaiveDate>,
    p: Palette,
    listener: impl Fn(DateAction) -> L,
) -> Div
where
    L: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    let row = || super::row().flex_shrink_0().gap(px(5.)).w_full();
    let today = Local::now().date_naive();
    let first = day.with_day(1).unwrap();
    let offset = first.weekday().num_days_from_monday() as usize;
    let mut nav = row().child(
        div()
            .flex_1()
            .pl(px(6.))
            .font_weight(FontWeight::MEDIUM)
            .child(day.format("%B %Y").to_string()),
    );
    for (next, title) in [(false, "Previous month"), (true, "Next month")] {
        let on_browse = adjacent_month(day, next).map(|d| listener(DateAction::Browse(d)));
        nav = nav.child(arrow_button(
            title,
            title,
            next,
            on_browse.is_some(),
            p,
            move |event, w, cx| {
                if let Some(browse) = &on_browse {
                    browse(event, w, cx);
                }
            },
        ));
    }
    let mut grid = super::column().p(px(3.)).gap(px(2.)).child(nav).child(
        row()
            .gap_0()
            .children(
                ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
                    .into_iter()
                    .map(|name| {
                        div()
                            .w(relative(1. / 7.))
                            .text_center()
                            .text_color(rgb(p.muted))
                            .text_size(px(metrics::CAPTION))
                            .child(name)
                    }),
            ),
    );
    for week in 0..6 {
        let mut days = row().gap_0();
        let mut any = false;
        for i in week * 7..week * 7 + 7 {
            let date = (i >= offset)
                .then(|| first.with_day((i + 1 - offset) as u32))
                .flatten();
            let Some(date) = date else {
                days = days.child(div().w(relative(1. / 7.)));
                continue;
            };
            any = true;
            days = days.child(
                div()
                    .id(("day", i))
                    .role(accesskit::Role::Button)
                    .aria_label(date.to_string())
                    .aria_selected(selected == Some(date))
                    .flex()
                    .justify_center()
                    .items_center()
                    .w(relative(1. / 7.))
                    .h(px(27.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(transparent_black())
                    .when(today == date, |e| e.border_color(rgb(p.ring)))
                    .when(selected == Some(date), |e| {
                        e.aria_active_descendant()
                            .bg(rgb(p.accent))
                            .text_color(rgb(p.page))
                    })
                    .when(selected != Some(date), |e| {
                        e.hover(move |r| r.bg(rgb(p.fill)))
                    })
                    .child(date.day().to_string())
                    .on_click(listener(DateAction::Choose(date))),
            );
        }
        if any {
            grid = grid.child(days)
        }
    }
    grid
}
