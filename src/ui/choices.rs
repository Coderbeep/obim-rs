//! Independent values and mutually exclusive choices. Hosts own selection.
use super::{ActionExt, Palette, icons, mask, metrics, muted, row, zoom::px};
use accesskit::{Role, Toggled};
use gpui::{prelude::*, *};

/// A checkbox indicator for a larger labelled row. The row owns the role.
pub fn check_mark(checked: bool, p: Palette) -> Div {
    div()
        .flex_shrink_0()
        .size(px(15.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if checked { p.text } else { p.ring }))
        .when(checked, |el| {
            el.bg(rgb(p.text))
                .flex()
                .items_center()
                .justify_center()
                .child(mask(icons::CHECK, p.page).size(px(12.)))
        })
}

fn checkbox_base(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::CheckBox)
        .aria_label(label)
        .aria_toggled(Toggled::from(checked))
        .cursor_pointer()
        .flex_shrink_0()
}

/// A checkbox with an inline caption or auxiliary content. Attach the
/// handler and any visible label to this single accessible target.
pub fn checkbox_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    p: Palette,
) -> Stateful<Div> {
    checkbox_base(id, label, checked)
        .gap(px(6.))
        .px(px(6.))
        .h(px(metrics::CONTROL))
        .rounded(px(metrics::CONTROL_RADIUS))
        .hover(move |el| el.bg(rgb(p.hover)))
        .child(check_mark(checked, p))
}

fn checkbox_frame(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    enabled: bool,
    p: Palette,
) -> Stateful<Div> {
    checkbox_base(id, label, checked)
        .justify_center()
        .size(px(20.))
        .rounded(px(metrics::SMALL_RADIUS))
        .when(enabled, |el| el.hover(move |el| el.bg(rgb(p.fill))))
        .child(check_mark(checked, p))
}

/// Label a single independent choice. A feature can add a tooltip describing
/// the action separately from the value's accessible name.
pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    p: Palette,
) -> Stateful<Div> {
    checkbox_frame(id, label, checked, true, p)
}

pub fn checkbox_action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    enabled: bool,
    p: Palette,
    listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    checkbox_frame(id, label, checked, enabled, p).on_click_if(enabled, listener)
}

/// Binary preference. Keep the accessible name stable when the state changes.
pub fn switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    show_state: bool,
    p: Palette,
) -> Stateful<Div> {
    switch_frame(id, label, on, show_state, false, p)
}

/// A smaller track for inline preferences. Retains the standard hit height.
pub fn compact_switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    p: Palette,
) -> Stateful<Div> {
    switch_frame(id, label, on, false, true, p)
}

fn switch_frame(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    show_state: bool,
    compact: bool,
    p: Palette,
) -> Stateful<Div> {
    let (width, height, padding) = if compact {
        (26., 16., 2.)
    } else {
        (34., 20., 3.)
    };
    row()
        .id(id)
        .role(Role::Switch)
        .cursor_pointer()
        .aria_label(label)
        .aria_toggled(Toggled::from(on))
        .flex_shrink_0()
        .h(px(metrics::FIELD))
        .gap(px(7.))
        .when(show_state, |el| {
            el.child(muted(if on { "On" } else { "Off" }, p))
        })
        .child(
            row()
                .w(px(width))
                .h(px(height))
                .p(px(padding))
                .rounded_full()
                .bg(rgb(if on { p.text } else { p.line }))
                .when(on, |el| el.justify_end())
                .child(
                    div()
                        .size(px(height - 2. * padding))
                        .rounded_full()
                        .bg(rgb(p.page))
                        .shadow_sm(),
                ),
        )
}

/// Navigate exclusive options in reading order, including across rows.
/// Hosts decide when the group has focus and which modifiers are allowed.
/// Return None for a key that should continue to the enclosing form.
pub fn segment_index(current: usize, count: usize, key: &str) -> Option<usize> {
    if current >= count {
        return None;
    }
    match key {
        "right" | "down" => Some((current + 1) % count),
        "left" | "up" => Some(current.checked_sub(1).unwrap_or(count - 1)),
        "home" => Some(0),
        "end" => Some(count - 1),
        _ => None,
    }
}

/// Mutually exclusive choices. Use a column of rows when the options wrap.
pub fn segments(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: Palette,
) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::RadioGroup)
        .aria_label(label)
        .flex_shrink_0()
        .gap(px(2.))
        .rounded(px(8.))
        .p(px(3.))
        .bg(rgb(p.fill))
}

pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    p: Palette,
) -> Stateful<Div> {
    segment_frame(id, label, selected, true, p)
}

/// Keep selection visible while suppressing hover and activation on disabled options.
pub fn segment_action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    enabled: bool,
    p: Palette,
    listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    segment_frame(id, label, selected, enabled, p).on_click_if(enabled, listener)
}

fn segment_frame(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    enabled: bool,
    p: Palette,
) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::RadioButton)
        .aria_label(label)
        .aria_toggled(Toggled::from(selected))
        .justify_center()
        .gap(px(4.))
        .h(px(metrics::COMPACT))
        .rounded(px(metrics::SMALL_RADIUS))
        .when(enabled, |el| el.cursor_pointer())
        .text_size(px(metrics::DETAIL))
        .text_color(rgb(if selected { p.text } else { p.muted }))
        .when(selected, |el| {
            el.bg(rgb(p.page))
                .shadow_sm()
                .font_weight(FontWeight::MEDIUM)
        })
        .when(enabled && !selected, |el| {
            el.hover(move |el| el.text_color(rgb(p.text)).bg(rgb(p.hover)))
        })
}
