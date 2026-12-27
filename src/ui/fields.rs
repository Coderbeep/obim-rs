//! Input frames, picker controls and inline validation. The editor stays in the host.
use super::{Button, Palette, icons, mask, metrics, row, tip, zoom::px};
use accesskit::Role;
use gpui::{prelude::*, *};

/// A frame for the host's native editor or other input. The host retains
/// ownership of IME, validation, focus, shortcuts and the text value.
pub fn field_frame(p: Palette, focused: bool, invalid: bool) -> Div {
    let border = if invalid {
        p.error
    } else if focused {
        p.ring
    } else {
        p.line
    };
    row()
        .flex_shrink_0()
        .h(px(metrics::FIELD))
        .bg(rgb(p.page))
        .rounded(px(metrics::CONTROL_RADIUS))
        .border_1()
        .border_color(rgb(border))
}

/// A single in-place edit. Keep the focus outline on the whole control,
/// including its trailing actions. Only the supplied editor takes text focus.
pub fn inline_field(
    focus: FocusHandle,
    invalid: bool,
    p: Palette,
    content: impl IntoElement,
    actions: impl IntoElement,
) -> impl IntoElement {
    InlineField {
        focus,
        invalid,
        p,
        content: content.into_any_element(),
        actions: actions.into_any_element(),
    }
}

#[derive(IntoElement)]
struct InlineField {
    focus: FocusHandle,
    invalid: bool,
    p: Palette,
    content: AnyElement,
    actions: AnyElement,
}

impl RenderOnce for InlineField {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        field_frame(self.p, focused, self.invalid)
            .w_full()
            .pl(px(6.))
            .pr(px(2.))
            .gap(px(2.))
            .when(focused && !self.invalid, |row| {
                row.border_color(rgb(self.p.accent).opacity(0.75))
            })
            .overflow_hidden()
            .child(self.content)
            .child(self.actions)
    }
}

/// A button showing a current value. The accessible name is stable and
/// the description retains the full caption even when the value is clipped.
/// Attach a measured anchor and the host's open or close action as needed.
pub fn picker_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    expanded: bool,
    p: Palette,
) -> Stateful<Div> {
    let value = value.into();
    Button::Outline
        .control(id, label, p)
        .relative()
        .flex_shrink(1.)
        .aria_description(value.clone())
        .aria_expanded(expanded)
        .tooltip(tip(value.clone(), p))
        .gap(px(6.))
        .bg(rgb(p.panel))
        .text_size(px(metrics::DETAIL))
        .px(px(9.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_ellipsis_middle()
                .child(value),
        )
        .child(mask(icons::CHEVRON, p.muted).size(px(13.)))
}

/// Group an editor and its optional trailing controls under one name.
/// The editable child supplies its own text value and input services.
pub fn labeled_field(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    focused: bool,
    invalid: bool,
    p: Palette,
) -> Stateful<Div> {
    field_frame(p, focused, invalid)
        .id(id)
        .role(Role::Group)
        .aria_label(label)
}

/// Shared shell for a list filter or short name. The editable child supplies
/// its own semantics and input services.
pub fn query_field(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    search: bool,
    p: Palette,
) -> Stateful<Div> {
    labeled_field(id, label, false, false, p)
        .gap(px(7.))
        .h(px(metrics::QUERY_FIELD))
        .bg(rgb(p.panel))
        .px(px(9.))
        .when(search, |el| {
            el.child(mask(icons::SEARCH, p.muted).size(px(14.)))
        })
}

pub fn field_content(editor: impl IntoElement) -> Div {
    div()
        .h(px(metrics::COMPACT))
        .min_w_0()
        .flex_1()
        .overflow_hidden()
        .child(editor)
}

/// A visible error announced with the same full message even when truncated.
pub fn error_message(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
    p: Palette,
) -> Stateful<Div> {
    let message = message.into();
    div()
        .id(id)
        .role(Role::Alert)
        .aria_label(message.clone())
        .text_size(px(metrics::DETAIL))
        .text_color(rgb(p.error))
        .flex_shrink_0()
        .child(message)
}
