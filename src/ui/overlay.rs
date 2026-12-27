//! Shared overlay surfaces. Hosts choose position, dismissal and focus policy.
use super::{HitBox, Palette, column, metrics, row, zoom::px};
use accesskit::Role;
use gpui::{prelude::*, *};

/// Occupy the window without letting pointer input reach the view beneath.
pub fn backdrop() -> Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(rgba(metrics::SCRIM))
        .flex()
        .items_center()
}

/// Stop presses inside the card from dismissing it through the backdrop.
pub fn dialog(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    p: Palette,
) -> Stateful<Div> {
    column()
        .id(id)
        .role(Role::Dialog)
        .aria_label(title)
        .rounded(px(metrics::DIALOG_RADIUS))
        .overflow_hidden()
        .border_1()
        .border_color(rgb(p.line))
        .bg(rgb(p.panel))
        .text_color(rgb(p.text))
        .font_family(metrics::FONT)
        .text_size(px(metrics::DIALOG_TEXT))
        .shadow_lg()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Smaller overlays such as value pickers. Assign a role to the actual
/// interactive child if this surface contains a search field and a list.
pub fn popover(p: Palette) -> Div {
    column()
        .occlude()
        .border_1()
        .border_color(rgb(p.line))
        .rounded(px(10.))
        .bg(rgb(p.page))
        .text_color(rgb(p.text))
        .text_size(px(metrics::BODY))
        .font_family(metrics::FONT)
        .shadow_lg()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

pub fn notice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: Palette,
) -> Stateful<Div> {
    row()
        .id(id)
        .role(Role::Status)
        .aria_label(label)
        .absolute()
        .occlude()
        .bg(rgb(p.panel))
        .text_color(rgb(p.text))
        .border_1()
        .border_color(rgb(p.line))
        .rounded(px(10.))
        .shadow_md()
        .pl(px(14.))
        .pr(px(10.))
        .py(px(12.))
        .gap(px(8.))
        .font_family(metrics::FONT)
        .text_size(px(metrics::BODY))
}

pub fn notice_message(title: impl Into<SharedString>, detail: impl IntoElement) -> Div {
    column()
        .flex_1()
        .gap(px(2.))
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(title.into()),
        )
        .child(detail)
}

/// Align to the trailing edge of a trigger. Prefer below and flip when the
/// list has more room above. Keep the search field and at least one result
/// reachable even if a very small window forces overlap with the trigger.
pub fn dropdown_bounds(
    viewport: Size<Pixels>,
    anchor: Bounds<Pixels>,
    desired: Size<Pixels>,
    min_height: Pixels,
) -> Bounds<Pixels> {
    panel_bounds(viewport, anchor, Panel::Dropdown(desired), min_height)
}

enum Panel {
    Dropdown(Size<Pixels>),
    Suggestions(Pixels),
}

fn panel_bounds(
    viewport: Size<Pixels>,
    anchor: Bounds<Pixels>,
    panel: Panel,
    min_height: Pixels,
) -> Bounds<Pixels> {
    let edge = |length: Pixels| px(metrics::VIEWPORT_INSET).min((length / 2. - px(1.)).max(px(0.)));
    let mx = edge(viewport.width);
    let mut my = edge(viewport.height);
    let mut gap = px(metrics::POPOVER_GAP);
    let desired = match panel {
        Panel::Dropdown(desired) => desired,
        Panel::Suggestions(height) => {
            let window = Bounds::new(Point::default(), viewport);
            let room = anchor.top().max(viewport.height - anchor.bottom());
            let spare = room - height.min(min_height);
            // Give up the margins before obscuring the text being edited.
            // If neither side fits a single row, leave the input accessible.
            if anchor.is_empty() || !anchor.intersects(&window) || spare < px(0.) {
                return Bounds::default();
            }
            gap = gap.min(spare);
            my = my.min(spare - gap);
            size(anchor.size.width.clamp(px(180.), px(360.)), height)
        }
    };
    let width = desired.width.min(viewport.width - mx * 2.).max(px(0.));
    let above = anchor.top() - gap - my;
    let below = viewport.height - anchor.bottom() - gap - my;
    let height = desired
        .height
        .min(above.max(below).max(min_height))
        .min(viewport.height - my * 2.)
        .max(px(0.));
    let x = match panel {
        Panel::Dropdown(_) => anchor.right() - width,
        Panel::Suggestions(_) => anchor.left(),
    };
    let y = if height <= below || below >= above {
        anchor.bottom() + gap
    } else {
        anchor.top() - gap - height
    };
    Bounds::new(
        point(
            x.clamp(mx, (viewport.width - width - mx).max(mx)),
            y.clamp(my, (viewport.height - height - my).max(my)),
        ),
        size(width, height),
    )
}

/// Resolve the trigger after host layout so scrolling and resize apply in
/// this frame. The supplied size and minimum height are in window pixels.
pub fn dropdown(
    trigger: HitBox,
    card: Stateful<Div>,
    desired: Size<Pixels>,
    min_height: Pixels,
) -> impl IntoElement + use<> {
    anchored_panel(trigger, card, Panel::Dropdown(desired), min_height)
}

/// Align suggestions to the input's leading edge and follow its width
/// between 180 and 360 logical pixels. Both heights include the card's
/// padding and border, in window pixels. Use [HitBox::measure_input] on
/// the input and defer this child to escape the host's scroll clip.
pub fn suggestions(
    trigger: HitBox,
    card: Stateful<Div>,
    height: Pixels,
    min_height: Pixels,
) -> impl IntoElement + use<> {
    anchored_panel(trigger, card, Panel::Suggestions(height), min_height)
}

fn anchored_panel(
    trigger: HitBox,
    card: Stateful<Div>,
    panel: Panel,
    min_height: Pixels,
) -> impl IntoElement + use<> {
    canvas(
        move |_, w, cx| {
            let viewport = w.viewport_size();
            let rect = panel_bounds(viewport, trigger.get(), panel, min_height);
            if rect.is_empty() {
                return None;
            }
            let mut element = card
                .w(rect.size.width)
                .h(rect.size.height)
                .into_any_element();
            element.prepaint_as_root(rect.origin, viewport.map(AvailableSpace::Definite), w, cx);
            Some(element)
        },
        |_, element, w, cx| {
            if let Some(mut element) = element {
                element.paint(w, cx);
            }
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::{
        Bounds, Panel, Pixels, Size, dropdown_bounds, metrics, panel_bounds, point, px, size,
    };
    use crate::ui::zoom;

    fn field(x: f32, y: f32, width: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(metrics::FIELD)))
    }

    fn options(viewport: Size<Pixels>, anchor: Bounds<Pixels>) -> Bounds<Pixels> {
        panel_bounds(viewport, anchor, Panel::Suggestions(px(234.)), px(38.))
    }

    #[test]
    fn suggestions_follow_the_input_while_pickers_keep_the_trailing_edge() {
        for factor in [0.5, 1., 1.5, 2.] {
            zoom::set(factor);
            let viewport = size(px(800.), px(600.));
            for (width, expected) in [(96., 180.), (284., 284.), (510., 360.)] {
                let anchor = field(70., 36., width);
                let list = options(viewport, anchor);
                assert_eq!(list.left(), anchor.left());
                assert_eq!(list.top(), anchor.bottom() + px(metrics::POPOVER_GAP));
                assert_eq!(list.size, size(px(expected), px(234.)));
                let picker = dropdown_bounds(viewport, anchor, size(px(100.), px(128.)), px(38.));
                assert_eq!(picker.right(), anchor.right());
            }
            let narrow = size(px(140.), px(300.));
            let list = options(narrow, field(12., 10., 56.));
            assert_eq!(list.left(), px(metrics::VIEWPORT_INSET));
            assert_eq!(list.right(), narrow.width - px(metrics::VIEWPORT_INSET));
            let right = options(viewport, field(740., 16., 52.));
            assert_eq!(right.right(), viewport.width - px(metrics::VIEWPORT_INSET));
        }
        zoom::reset();
    }

    #[test]
    fn suggestions_flip_shrink_and_relax_margins_before_covering_the_field() {
        let viewport = size(px(320.), px(240.));
        let anchor = field(40., 172., 220.);
        let above = options(viewport, anchor);
        assert_eq!(above.top(), px(metrics::VIEWPORT_INSET));
        assert_eq!(above.bottom(), anchor.top() - px(metrics::POPOVER_GAP));

        let anchor = field(40., 2., 220.);
        let tight = size(px(320.), px(70.));
        let below = options(tight, anchor);
        assert_eq!(below.top(), anchor.bottom());
        assert_eq!(below.size.height, px(38.));
        assert_eq!(below.bottom(), tight.height);
        assert!(options(size(px(320.), px(69.)), anchor).is_empty());
    }

    #[test]
    fn hidden_anchors_do_not_leave_a_popup_at_the_window_edge() {
        let viewport = size(px(320.), px(240.));
        for anchor in [
            Bounds::default(),
            field(-180., 12., 180.),
            field(320., 12., 180.),
            field(10., -metrics::FIELD, 180.),
            field(10., 240., 180.),
        ] {
            assert!(options(viewport, anchor).is_empty());
        }
        let partial = field(40., -12., 240.);
        let list = options(viewport, partial);
        assert_eq!(list.left(), partial.left());
        assert_eq!(list.size.width, partial.size.width);
        assert_eq!(list.top(), partial.bottom() + px(metrics::POPOVER_GAP));
    }
}
