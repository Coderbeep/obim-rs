//! Composable GPUI elements. Parents own spacing, shrink policy and scrolling.
use super::{Palette, metrics, zoom::px};
use gpui::{prelude::*, *};

pub fn row() -> Div {
    div().flex().items_center().min_w_0()
}

pub fn column() -> Div {
    div().flex().flex_col().min_w_0()
}

pub fn body(p: Palette) -> Div {
    div()
        .font_family(metrics::FONT)
        .text_size(px(metrics::BODY))
        .line_height(px(metrics::BODY_LINE))
        .text_color(rgb(p.text))
}

pub fn muted(text: impl Into<SharedString>, p: Palette) -> Div {
    div()
        .text_size(px(metrics::DETAIL))
        .text_color(rgb(p.muted))
        .child(text.into())
}

/// Tint a mask at the workspace scale. For a fixed-size surface use
/// [super::icons::mask] or supply an explicit size in window pixels.
pub fn mask(data: &'static [u8], color: u32) -> Svg {
    super::icons::mask(data, color).size(px(metrics::ICON))
}

pub fn dot(color: u32) -> Div {
    div()
        .size(px(8.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(color))
}

fn keycap_frame() -> Div {
    row().flex_shrink_0().justify_center().h(px(20.))
}

pub(super) fn menu_keycap(
    label: impl Into<SharedString>,
    theme: &super::theme::MenuPalette,
) -> Div {
    keycap_frame()
        .min_w(px(20.))
        .px(px(4.))
        .rounded(px(6.))
        .bg(rgb(theme.hover))
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(metrics::DETAIL))
        .text_color(rgb(theme.muted))
        .child(label.into())
}

pub fn keycap(key: impl Into<SharedString>, p: Palette) -> Div {
    keycap_frame()
        .px(px(5.))
        .rounded(px(metrics::SMALL_RADIUS))
        .border_1()
        .border_color(rgb(p.line))
        .text_size(px(metrics::CAPTION))
        .text_color(rgb(p.muted))
        .child(key.into())
}

#[derive(Clone)]
struct Tip {
    text: SharedString,
    paper: u32,
    line: u32,
    ink: u32,
}

impl Render for Tip {
    fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(
                (w.viewport_size().width - px(2. * metrics::VIEWPORT_INSET))
                    .clamp(px(1.), px(480.)),
            )
            .py(px(4.))
            .px(px(8.))
            .bg(rgb(self.paper))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(self.line))
            .font_family(metrics::FONT)
            .text_size(px(metrics::DETAIL))
            .text_color(rgb(self.ink))
            .child(self.text.clone())
    }
}

pub(super) fn hint(
    text: SharedString,
    paper: u32,
    line: u32,
    ink: u32,
) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let tip = Tip {
        text,
        paper,
        line,
        ink,
    };
    move |_, cx| cx.new(|_| tip.clone()).into()
}

/// GPUI accepts one tooltip per element. Set it where the action is known.
pub fn tip(text: impl Into<SharedString>, p: Palette) -> impl Fn(&mut Window, &mut App) -> AnyView {
    hint(text.into(), p.panel, p.line, p.text)
}

/// The measured rectangle of an element, including its current scroll offset.
/// Keep one handle per target. Clones share a measurement in window pixels.
#[derive(Clone, Default)]
pub struct HitBox(std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>);

impl HitBox {
    pub fn get(&self) -> Bounds<Pixels> {
        self.0.get().unwrap_or_default()
    }

    /// Attach as a child of a relatively positioned target.
    pub fn measure(&self) -> impl IntoElement + use<> {
        let bounds = self.0.clone();
        canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| ())
            .absolute()
            .inset_0()
    }

    /// Reveal a new input once, even at the bottom of a very tall list
    /// item. A deferred menu loses the host scroll pane's clip, so clear its
    /// anchor offscreen without pulling the user back to an old input.
    pub fn measure_input(&self) -> impl IntoElement + use<> {
        let bounds = self.0.clone();
        canvas(
            move |b, w, _| {
                let clip = w.content_mask().bounds;
                let visible = if !clip.is_empty() && b.intersects(&clip) {
                    b
                } else {
                    Bounds::default()
                };
                if bounds.replace(Some(visible)).is_none() {
                    w.request_autoscroll(b);
                }
            },
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
    }
}

/// Home, End and a queued selection can target a row the lazy list has
/// never measured. Anchor there instead of scrolling to an estimated height.
pub fn reveal_list_item(list: &ListState, index: usize) {
    if list.bounds_for_item(index).is_some() {
        list.scroll_to_reveal_item(index);
    } else {
        list.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: px(0.),
        });
    }
}

pub fn insertion_line(start: Point<Pixels>, size: Size<Pixels>, p: Palette) -> Div {
    div()
        .absolute()
        .left(start.x)
        .top(start.y)
        .w(size.width)
        .h(size.height)
        .rounded(px(3.))
        .bg(rgb(p.accent))
}
