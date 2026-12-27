//! Controlled elements. The host supplies stable IDs, current values and actions.
use super::{Palette, icons, mask, metrics, row, tip, zoom::px};
use accesskit::Role;
use gpui::{prelude::*, *};

/// Register an action only while it is available. Registering a no-op handler
/// would still advertise a Click action to assistive technology. Use this
/// in place of `on_click` on an element without other handlers or press styles.
pub trait ActionExt: StatefulInteractiveElement + Styled {
    fn on_click_if(
        self,
        enabled: bool,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        if enabled {
            self.cursor_pointer().on_click(listener)
        } else {
            self.cursor_default()
                .opacity(0.45)
                .a11y_synthetic_children(|b| b.parent_node().set_disabled())
                // A disabled control inside a clickable row must not activate it.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        }
    }
}

impl ActionExt for Stateful<Div> {}

/// Emphasis is independent of the content. Use [Button::control] for composed
/// children, [Button::text] for a visible label, and [Button::action] when
/// eligibility can change. Each variant reserves the same height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Ghost,
    Outline,
    Primary,
    Danger,
}

impl Button {
    fn frame(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        enabled: bool,
        p: Palette,
    ) -> Stateful<Div> {
        let el = row()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .justify_center()
            .gap(px(5.))
            .h(px(metrics::CONTROL))
            .flex_shrink_0()
            .rounded(px(metrics::CONTROL_RADIUS))
            .px(px(if self == Self::Primary { 10. } else { 8. }));
        let (el, hover) = match self {
            Self::Ghost => (el, p.hover),
            Self::Outline => (
                el.border_1().border_color(rgb(p.line)).bg(rgb(p.page)),
                p.fill,
            ),
            Self::Primary => (
                el.bg(rgb(p.text))
                    .text_color(rgb(p.page))
                    .font_weight(FontWeight::MEDIUM),
                p.primary_hover,
            ),
            Self::Danger => (el.text_color(rgb(p.error)), p.fill),
        };
        el.when(enabled, |el| {
            el.cursor_pointer()
                .hover(move |el| el.bg(rgb(hover)))
                .active(|el| el.opacity(0.75))
        })
    }

    pub fn control(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        p: Palette,
    ) -> Stateful<Div> {
        self.frame(id, label, true, p)
    }

    pub fn text(
        self,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        p: Palette,
    ) -> Stateful<Div> {
        let title = title.into();
        self.control(id, title.clone(), p).child(title)
    }

    pub fn action(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        enabled: bool,
        p: Palette,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        self.frame(id, label, enabled, p)
            .on_click_if(enabled, listener)
    }
}

fn icon_frame(
    id: impl Into<ElementId>,
    label: SharedString,
    data: &'static [u8],
    enabled: bool,
    ink: u32,
    p: Palette,
) -> Stateful<Div> {
    Button::Ghost
        .frame(id, label.clone(), enabled, p)
        .tooltip(tip(label, p))
        .px_0()
        .w(px(metrics::CONTROL))
        .child(mask(data, ink))
}

/// A square button with a tinted mask and the accessible name as its tooltip.
pub fn icon_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    data: &'static [u8],
    p: Palette,
) -> Stateful<Div> {
    icon_frame(id, label.into(), data, true, p.muted, p)
}

/// As [icon_button], with press feedback and a listener only while enabled.
pub fn icon_action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    data: &'static [u8],
    enabled: bool,
    p: Palette,
    listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    icon_frame(id, label.into(), data, enabled, p.muted, p).on_click_if(enabled, listener)
}

/// A workspace header toggle exposes its state even when its pane is closed.
pub fn sidebar_toggle(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    right: bool,
    visible: bool,
    p: Palette,
) -> Stateful<Div> {
    icon_frame(
        id,
        label.into(),
        icons::sidebar_icon(right, visible),
        true,
        p.text,
        p,
    )
    .size(px(32.))
    .rounded(px(8.))
    .aria_expanded(visible)
}

/// Paint the focus outline over a relatively positioned control. Keyboard
/// navigation with an active descendant can keep focus on the parent.
pub fn focus_ring(p: Palette) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(px(metrics::CONTROL_RADIUS))
        .border_1()
        .border_color(rgb(p.ring))
}

/// Attach the host's focus handle and draw its focus ring. The host retains
/// ownership of key bindings, focus order and restoration on dismissal.
pub fn focus_button(
    el: Stateful<Div>,
    handle: &FocusHandle,
    p: Palette,
    w: &Window,
) -> Stateful<Div> {
    el.track_focus(handle)
        .relative()
        .when(handle.is_focused(w), |el| el.child(focus_ring(p)))
}

/// Previous and next controls for dates or ordered results. The owner
/// decides whether there is an available step in the requested direction.
pub fn arrow_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    forward: bool,
    enabled: bool,
    p: Palette,
    listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let label = label.into();
    let direction = if forward {
        icons::Direction::Right
    } else {
        icons::Direction::Left
    };
    Button::Ghost
        .action(id, label.clone(), enabled, p, listener)
        .tooltip(tip(label, p))
        .size(px(metrics::COMPACT))
        .px_0()
        .child(direction.chevron(p.muted, px(13.)))
}

/// A compact, content-free button for custom glyphs and toolbars. Width and
/// height are already in window pixels, including in the fixed-size PDF UI.
pub fn tool_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    target: Size<Pixels>,
    hover: u32,
    enabled: bool,
    listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .flex_shrink_0()
        .justify_center()
        .min_w(target.width)
        .h(target.height)
        .rounded(target.height / 5.)
        .when(enabled, |el| {
            el.hover(move |e| e.bg(rgb(hover)))
                .active(|e| e.opacity(0.75))
        })
        .on_click_if(enabled, listener)
}
