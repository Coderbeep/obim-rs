//! The insertion point is paint only. Its timer must never notify document
//! observers, change selections or request that a scrolled row be revealed.
use super::*;
use std::time::Instant;

const PAUSE: Duration = Duration::from_millis(700);
const INTERVAL: Duration = Duration::from_millis(530);

pub(super) struct Blink {
    pub(super) visible: bool,
    next: Instant,
    timer: Option<Task<()>>,
}

impl Blink {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            visible: true,
            next: cx.background_executor().now() + PAUSE,
            timer: None,
        }
    }

    fn set_in_view(&mut self, in_view: bool, cx: &mut Context<Self>) {
        self.visible = true;
        self.next = cx.background_executor().now() + PAUSE;
        self.timer = in_view.then(|| {
            cx.spawn(async move |entity, cx| {
                let mut delay = PAUSE;
                loop {
                    cx.background_executor().timer(delay).await;
                    let Ok(wait) = entity.update(cx, |blink, cx| {
                        let now = cx.background_executor().now();
                        if now >= blink.next {
                            blink.visible = !blink.visible;
                            blink.next = now + INTERVAL;
                            cx.notify();
                        }
                        blink.next - now
                    }) else {
                        break;
                    };
                    delay = wait;
                }
            })
        });
    }
}

impl Viewport {
    pub(super) fn caret_bounds(&self, point: TextPoint, scale: f32) -> Option<Bounds<Pixels>> {
        self.rows.values().find_map(|row| {
            let top = row.position(point)?;
            let (height, size) = match &row.content {
                Content::Plain(_) => (HEIGHT, plain::FONT_SIZE),
                Content::Rich(row) => row.caret_metrics(point),
                Content::Query(row) => row.caret_metrics(),
            };
            Some(bounds(top, height, size, true, scale))
        })
    }
}

impl PlainTextEditor {
    pub(super) fn show_caret(
        &mut self,
        revision: Revision,
        frame: Option<&rich::Frame>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let session = &self.input.session;
        let editing = self.focus.is_focused(window)
            && (window.is_window_active() || cx.is_test())
            && !session.is_read_only()
            && frame.is_none_or(rich::Frame::accepts_caret)
            && self
                .markdown
                .as_ref()
                .is_none_or(|state| !state.viewer_open())
            && !self.own_context_menu_open()
            && !self.hovering_files()
            && session.selections().ranges().iter().any(|s| s.is_empty());
        if !editing || self.input.held() || cx.reduce_motion() {
            self.blink = None;
            return editing;
        }
        // A click at the same offset still restarts the visible period. Keep
        // one timer through a typing burst, and only move its deadline.
        let blink = self.blink.get_or_insert_with(|| cx.new(Blink::new));
        if self.reveal || self.notified != Some((revision, session.selection())) {
            blink.update(cx, |state, cx| {
                state.visible = true;
                state.next = cx.background_executor().now() + PAUSE;
            });
        }
        blink.read(cx).visible
    }

    // Only the completed frame knows the viewport after wrapping and scrolling.
    // Avoid a timer per view when its insertion point is offscreen.
    pub(super) fn update_caret_timer(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(blink) = &self.blink else { return };
        let viewport = self.viewport.borrow();
        let in_view = viewport.bounds.is_some_and(|clip| {
            self.input
                .session
                .selections()
                .ranges()
                .iter()
                .any(|selection| {
                    selection.is_empty()
                        && viewport
                            .caret_bounds(selection.head, window.scale_factor())
                            .is_some_and(|bar| clip.intersects(&bar))
                })
        });
        if in_view != blink.read(cx).timer.is_some() {
            blink.update(cx, |state, cx| state.set_in_view(in_view, cx));
        }
    }
}

// Shape the bar around the text, even on a line made tall by an attachment.
// The insertion position and clip are already in window coordinates.
fn bounds(
    top: Point<Pixels>,
    line_height: f32,
    font_size: f32,
    primary: bool,
    scale: f32,
) -> Bounds<Pixels> {
    let device = |x: Pixels| f32::from(x) * scale;
    let logical = |x: f32| gpui::px(x / scale);
    let line = device(px(line_height));
    let height = device(px(font_size * 1.22)).min(line).round().max(1.);
    let width = device(px(if primary { 1.5 } else { 1. }))
        .clamp(scale, 2. * scale)
        .round()
        .max(1.);
    let x = (device(top.x) - width * 0.5).round();
    let y = (device(top.y) + (line - height) * 0.5).round();
    Bounds::new(
        point(logical(x), logical(y)),
        size(logical(width), logical(height)),
    )
}

pub(super) fn paint(
    window: &mut Window,
    top: Point<Pixels>,
    line_height: f32,
    font_size: f32,
    primary: bool,
    dark: bool,
) {
    let mut bar = bounds(top, line_height, font_size, primary, window.scale_factor());
    // At the start or end of a clipped input, keep the full stroke visible.
    let clip = window.content_mask().bounds;
    if clip.size.width >= bar.size.width && (clip.left()..=clip.right()).contains(&top.x) {
        bar.origin.x = bar
            .origin
            .x
            .clamp(clip.left(), clip.right() - bar.size.width);
    }
    let color = if dark {
        ui::Palette::DARK.accent
    } else {
        plain::CARET
    };
    window.paint_quad(fill(bar, rgb(color)).corner_radii(bar.size.width * 0.5));
}

#[cfg(test)]
mod tests {
    use super::{bounds, point, px, zoom};

    #[test]
    fn insertion_point_stays_crisp_at_fractional_zoom_and_tracks_type_size() {
        for factor in [0.5, 0.9, 1., 1.4, 2.] {
            zoom::set(factor);
            for scale in [1., 2.] {
                let top = point(gpui::px(4.62), gpui::px(12.37));
                let body = bounds(top, 25., 15., true, scale);
                let heading = bounds(top, 45., 27., true, scale);
                let inline = bounds(top, 90., 15., true, scale);
                assert!(heading.size.height > body.size.height);
                assert_eq!(inline.size.height, body.size.height);
                assert!((inline.center().y - top.y - px(45.)).abs() <= gpui::px(0.5 / scale));
                assert!(body.size.width >= gpui::px(1.) && body.size.width <= gpui::px(2.));
                for edge in [body.left(), body.right(), body.top(), body.bottom()] {
                    assert_eq!((f32::from(edge) * scale).fract(), 0.);
                }
                assert!((body.center().x - top.x).abs() <= gpui::px(0.5 / scale));
            }
        }
        zoom::reset();
    }
}
