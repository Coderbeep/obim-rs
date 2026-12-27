//! One transient vertical scrollbar for the document and standalone panels.
//! Draw after the scroll owner has laid out its rows. The track is interactive
//! at rest, but never changes the width of the content.
use super::{Palette, metrics, zoom::px};
use gpui::{prelude::*, *};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const IDLE: Duration = Duration::from_secs(1);
const FADE: Duration = Duration::from_millis(180);
const WIDTH: f32 = metrics::SCROLLBAR_WIDTH;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Up,
    Thumb,
    Track,
    Down,
}

#[derive(Clone, Copy)]
struct Bar {
    edge: Bounds<Pixels>,
    track: Bounds<Pixels>,
    thumb: Bounds<Pixels>,
    travel: f64,
}

impl Bar {
    fn new(bounds: Bounds<Pixels>, total: f64, first: f64, last: f64) -> Option<Self> {
        let page = last - first;
        let travel = total - page;
        let width = px(WIDTH);
        if bounds.size.height <= width || bounds.size.width < width || page <= 0. || travel <= 0. {
            return None;
        }
        let edge = Bounds::new(
            point(bounds.right() - width, bounds.top()),
            size(width, bounds.size.height),
        );
        // Leave four pixels beyond each 12px button so the arrow tips
        // clear rounded workspace corners. The full edge remains clickable.
        let button = if edge.size.height >= px(60.) {
            width + px(4.)
        } else {
            px(0.)
        };
        let height = edge.size.height - 2. * button;
        let track = Bounds::new(point(edge.left(), edge.top() + button), size(width, height));
        let min = px(22.).min(height * 0.5);
        let length = (height * (page / total) as f32).clamp(min, height - px(2.));
        let y = track.top() + (height - length) * (first / travel).clamp(0., 1.) as f32;
        Some(Self {
            edge,
            track,
            thumb: Bounds::new(point(track.left(), y), size(width, length)),
            travel,
        })
    }

    fn progress(&self, top: Pixels) -> f32 {
        // Use the same rounded endpoint as the drag clamp so a full drag
        // always seeks the last row, even with fractional thumb heights.
        let end = self.track.bottom() - self.thumb.size.height;
        ((top - self.track.top()) / (end - self.track.top())).clamp(0., 1.)
    }

    fn part(self, y: Pixels) -> Part {
        if y < self.track.top() {
            Part::Up
        } else if y > self.track.bottom() {
            Part::Down
        } else if y >= self.thumb.top() && y < self.thumb.bottom() {
            Part::Thumb
        } else {
            Part::Track
        }
    }

    fn paint(self, w: &mut Window, dark: bool, opacity: f32, active: Option<Part>) {
        let ink = |active| Palette::for_dark(dark).scroll_ink(active).opacity(opacity);
        let mut thumb = self.thumb;
        thumb.origin.x += px(2.);
        thumb.size.width -= px(4.);
        w.paint_quad(fill(thumb, ink(active == Some(Part::Thumb))).corner_radii(px(4.)));
        if self.edge.top() == self.track.top() {
            return;
        }
        let x = self.edge.center().x;
        for (center, sign, part) in [
            (self.track.top() - px(6.), -1., Part::Up),
            (self.track.bottom() + px(6.), 1., Part::Down),
        ] {
            let mut arrow = PathBuilder::fill();
            arrow.move_to(point(x - px(4.), center - px(2.) * sign));
            arrow.line_to(point(x, center + px(2.) * sign));
            arrow.line_to(point(x + px(4.), center - px(2.) * sign));
            arrow.close();
            if let Ok(path) = arrow.build() {
                w.paint_path(path, ink(active == Some(part)));
            }
        }
    }

    fn step(self, y: Pixels) -> Pixels {
        let page = self.track.size.height;
        match self.part(y) {
            Part::Up => -px(24.),
            Part::Down => px(24.),
            Part::Track if y < self.thumb.top() => -page,
            Part::Track => page,
            Part::Thumb => px(0.),
        }
    }
}

#[derive(Clone)]
enum Target {
    Pixels(ScrollHandle),
    Rows(ListState),
}

type Position = (usize, Pixels);

impl Target {
    fn measure(&self) -> (Position, Option<Bar>) {
        match self {
            Self::Pixels(handle) => {
                let bounds = handle.bounds();
                let height = f64::from(f32::from(bounds.size.height));
                let max = f64::from(f32::from(handle.max_offset().y));
                let scroll = -handle.offset().y;
                let top = f64::from(f32::from(scroll)).clamp(0., max.max(0.));
                (
                    (0, scroll),
                    Bar::new(bounds, height + max, top, top + height),
                )
            }
            Self::Rows(list) => {
                let top = list.logical_scroll_top();
                let position = (top.item_ix, top.offset_in_item);
                (position, Self::row_bar(list, position))
            }
        }
    }

    /// Unmeasured GPUI rows have zero height. Use fractions of source rows so
    /// dragging can reach unseen content, even a single tall wrapped line.
    /// Include the measured first item (title, Details and folded YAML) rather
    /// than just painted text lines. A short folded note must have no thumb.
    fn row_bar(list: &ListState, (index, offset): Position) -> Option<Bar> {
        let bounds = list.viewport_bounds();
        let count = list.item_count();
        let initial = list.bounds_for_item(index)?;
        let first = index as f64 + fraction(offset, initial.size.height);
        // Visible rows have been measured by the list. Locate the first row
        // extending past the viewport without shaping any more of the note.
        let (mut lo, mut hi) = (index, count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if list
                .bounds_for_item(mid)
                .is_some_and(|b| b.bottom() <= bounds.bottom())
            {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let last = lo as f64
            + list
                .bounds_for_item(lo)
                .map_or(0., |b| fraction(bounds.bottom() - b.top(), b.size.height));
        Bar::new(bounds, count as f64, first, last)
    }

    fn step(&self, by: Pixels) {
        match self {
            Self::Rows(list) => list.scroll_by(by),
            Self::Pixels(handle) => {
                let mut offset = handle.offset();
                offset.y = (offset.y - by).clamp(-handle.max_offset().y, px(0.));
                handle.set_offset(offset);
            }
        }
    }

    fn seek(&self, bar: Bar) {
        let progress = bar.progress(bar.thumb.top());
        match self {
            Self::Pixels(handle) => {
                handle.set_offset(point(handle.offset().x, -handle.max_offset().y * progress))
            }
            Self::Rows(list) => {
                let at = progress as f64 * bar.travel;
                let index = if progress == 1. {
                    list.item_count()
                } else {
                    at.floor() as usize
                };
                let offset = list
                    .bounds_for_item(index)
                    .map_or(px(0.), |b| b.size.height * at.fract() as f32);
                list.scroll_to(ListOffset {
                    item_ix: index,
                    offset_in_item: offset,
                });
            }
        }
    }
}

fn fraction(amount: Pixels, height: Pixels) -> f64 {
    if height <= px(0.) {
        0.
    } else {
        (amount / height).clamp(0., 1.) as f64
    }
}

/// Attach to a dedicated gutter to observe drags and cancel them on focus loss.
/// Reuse the same monitor while the scrollbar's element ID stays mounted.
#[derive(Clone, Default)]
pub struct ScrollbarMonitor {
    drag: Rc<Cell<Option<(Bar, Pixels)>>>,
    #[cfg(feature = "ui-catalog")]
    thumb: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl ScrollbarMonitor {
    #[cfg(feature = "ui-catalog")]
    pub fn visible_thumb(&self) -> Option<Bounds<Pixels>> {
        self.thumb.get()
    }

    pub fn dragging(&self) -> bool {
        self.drag.get().is_some()
    }

    pub fn release(&self) {
        self.drag.set(None);
    }
}

#[derive(Default)]
struct Activity {
    monitor: ScrollbarMonitor,
    last: Option<Position>,
    until: Option<Instant>,
    hover: bool,
}

impl Activity {
    fn show(&mut self, cx: &mut Context<Self>) {
        let until = cx.background_executor().now() + IDLE;
        if self.until.replace(until).is_some() {
            return;
        }
        // One timer per scroll burst. Sleep during the idle period and only
        // request repaints for the short fade when the pointer has left.
        cx.spawn(async move |entity, cx| {
            let mut delay = IDLE;
            loop {
                cx.background_executor().timer(delay).await;
                let Ok(Some(wait)) = entity.update(cx, |state, cx| {
                    let until = state.until?;
                    let now = cx.background_executor().now();
                    if now < until {
                        return Some(until - now);
                    }
                    if !state.hover {
                        cx.notify();
                        if !cx.reduce_motion() && now < until + FADE {
                            return Some((until + FADE - now).min(Duration::from_millis(30)));
                        }
                    }
                    state.until = None;
                    None
                }) else {
                    break;
                };
                delay = wait;
            }
        })
        .detach();
    }

    fn opacity(&self, cx: &App) -> f32 {
        if self.hover {
            return 1.;
        }
        let Some(until) = self.until else {
            return 0.;
        };
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(until);
        (1. - elapsed.as_secs_f32() / FADE.as_secs_f32())
            .max(0.)
            .powi(2)
    }
}

/// Place this as the last child of the frame around a scroll owner.
/// The paint and hit bounds come from the owner, not the surrounding panel.
#[derive(IntoElement)]
pub struct VerticalScrollbar {
    key: ElementId,
    target: Target,
    dark: bool,
    monitor: Option<ScrollbarMonitor>,
}

impl VerticalScrollbar {
    /// Allow background hover gestures in a reserved gutter. By default an
    /// overlay blocks pointer input to the rows it covers.
    pub fn in_gutter(mut self, monitor: &ScrollbarMonitor) -> Self {
        self.monitor = Some(monitor.clone());
        self
    }

    pub fn scroll(key: impl Into<ElementId>, handle: &ScrollHandle, dark: bool) -> Self {
        Self {
            key: key.into(),
            target: Target::Pixels(handle.clone()),
            dark,
            monitor: None,
        }
    }

    pub fn uniform(
        key: impl Into<ElementId>,
        handle: &UniformListScrollHandle,
        dark: bool,
    ) -> Self {
        Self::scroll(key, &handle.0.borrow().base_handle, dark)
    }

    pub fn list(key: impl Into<ElementId>, list: &ListState, dark: bool) -> Self {
        Self {
            key: key.into(),
            target: Target::Rows(list.clone()),
            dark,
            monitor: None,
        }
    }
}

impl RenderOnce for VerticalScrollbar {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        // The document has a dedicated gutter. Keep the workspace's edge
        // gestures available there in focus mode. Overlaid panel scrollbars
        // suppress hover and clicks on the rows immediately underneath them.
        let behavior = if self.monitor.is_some() {
            HitboxBehavior::Normal
        } else {
            HitboxBehavior::BlockMouseExceptScroll
        };
        let activity = w.use_keyed_state(self.key, cx, |_, _| Activity {
            monitor: self.monitor.unwrap_or_default(),
            ..Default::default()
        });
        let monitor = activity.read(cx).monitor.clone();
        let target = self.target.clone();
        let dark = self.dark;
        canvas(
            move |_, w, _| {
                let (position, bar) = self.target.measure();
                let track = bar.map(|bar| {
                    let hit = w.insert_hitbox(bar.edge, behavior);
                    (bar, hit)
                });
                (position, track)
            },
            move |_, (position, track), w, cx| {
                #[cfg(feature = "ui-catalog")]
                monitor.thumb.set(None);
                let Some((mut bar, hit)) = track else {
                    monitor.release();
                    activity.update(cx, |state, _| {
                        state.last = Some(position);
                        state.hover = false;
                        state.until = None;
                    });
                    return;
                };
                if let Some((drag, _)) = monitor.drag.get() {
                    if drag.edge == bar.edge && w.is_window_active() {
                        bar = drag;
                    } else {
                        monitor.release();
                    }
                }
                let hover = hit.is_hovered(w);
                let opacity = activity.update(cx, |state, cx| {
                    if state
                        .last
                        .replace(position)
                        .is_some_and(|last| last != position)
                        || (state.hover && !hover)
                    {
                        state.show(cx);
                    }
                    state.hover = hover;
                    if monitor.dragging() {
                        1.
                    } else {
                        state.opacity(cx)
                    }
                });
                let highlighted = hover.then(|| bar.part(w.mouse_position().y));
                if opacity > 0. {
                    let active = if monitor.dragging() {
                        Some(Part::Thumb)
                    } else {
                        highlighted
                    };
                    bar.paint(w, dark, opacity, active);
                    #[cfg(feature = "ui-catalog")]
                    monitor.thumb.set(Some(bar.thumb));
                }
                w.set_cursor_style(CursorStyle::Arrow, &hit);
                let press = monitor.clone();
                let pressed_hit = hit.clone();
                let clicked = target.clone();
                let clicked_state = activity.clone();
                w.on_mouse_event(move |e: &MouseDownEvent, phase, w, cx| {
                    if phase != DispatchPhase::Capture
                        || e.button != MouseButton::Left
                        || !pressed_hit.is_hovered(w)
                    {
                        return;
                    }
                    if bar.part(e.position.y) == Part::Thumb {
                        press.drag.set(Some((bar, e.position.y - bar.thumb.top())));
                    } else {
                        clicked.step(bar.step(e.position.y));
                    }
                    clicked_state.update(cx, |state, cx| {
                        state.show(cx);
                        cx.notify();
                    });
                    w.prevent_default();
                    cx.stop_propagation();
                });
                let moving = monitor.clone();
                let scrolling = target.clone();
                let moving_state = activity.clone();
                w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    if moving.dragging() {
                        moving.move_to(
                            e.position.y,
                            e.pressed_button != Some(MouseButton::Left),
                            &scrolling,
                            &moving_state,
                            cx,
                        );
                        cx.stop_propagation();
                    } else if hit.is_hovered(w).then(|| bar.part(e.position.y)) != highlighted {
                        // Crossing a control boundary changes ink. Moving along
                        // the same part of the track needs no extra redraw.
                        cx.notify(moving_state.entity_id());
                    }
                });
                w.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture
                        && e.button == MouseButton::Left
                        && monitor.dragging()
                    {
                        monitor.move_to(e.position.y, true, &target, &activity, cx);
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

impl ScrollbarMonitor {
    fn move_to(
        &self,
        y: Pixels,
        release: bool,
        target: &Target,
        activity: &Entity<Activity>,
        cx: &mut App,
    ) {
        let Some((mut bar, grab)) = self.drag.get() else {
            return;
        };
        let top = (y - grab).clamp(bar.track.top(), bar.track.bottom() - bar.thumb.size.height);
        if top != bar.thumb.top() {
            bar.thumb.origin.y = top;
            self.drag.set(Some((bar, grab)));
            target.seek(bar);
        }
        if release {
            self.release();
        }
        activity.update(cx, |state, cx| {
            if release {
                state.show(cx);
            }
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Bar, Bounds, point, px, size};

    #[test]
    fn track_clicks_page_and_arrows_step_inside_the_reserved_edge() {
        let bounds = Bounds::new(point(px(150.), px(88.)), size(px(340.), px(232.)));
        let bar = Bar::new(bounds, 100., 40., 60.).unwrap();
        assert_eq!(bar.edge.size.width, px(12.));
        assert_eq!(bar.track.size.height, px(200.));
        assert_eq!(bar.step(bounds.top() + px(6.)), -px(24.));
        assert_eq!(bar.step(bounds.bottom() - px(6.)), px(24.));
        assert_eq!(bar.step(bar.thumb.top() - px(1.)), -px(200.));
        assert_eq!(bar.step(bar.thumb.bottom() + px(1.)), px(200.));
        assert_eq!(bar.progress(bar.thumb.top()), 0.5);
        assert_eq!(bar.progress(bounds.top()), 0.);
        assert_eq!(bar.progress(bounds.bottom()), 1.);
    }

    #[test]
    fn short_panels_keep_the_drag_range_without_overlapping_buttons() {
        let bounds = |w, h| Bounds::new(point(px(5.), px(3.)), size(px(w), px(h)));
        assert!(Bar::new(bounds(11., 100.), 100., 10., 20.).is_none());
        assert!(Bar::new(bounds(50., 12.), 100., 10., 20.).is_none());
        let bar = Bar::new(bounds(80., 32.), 400., 0., 1.).unwrap();
        assert_eq!(bar.edge, bar.track);
        assert_eq!(bar.thumb.size.height, px(16.));
        assert_eq!(bar.progress(bar.thumb.bottom()), 1.);
    }

    #[test]
    fn dragging_a_fractional_thumb_to_the_track_end_reaches_the_last_row() {
        let bounds = Bounds::new(point(px(0.), px(88.)), size(px(340.), px(576.)));
        let bar = Bar::new(bounds, 242., 0., 18.).unwrap();
        let end = bar.track.bottom() - bar.thumb.size.height;
        assert_eq!(bar.progress(end), 1.);
    }

    #[test]
    fn short_documents_have_no_thumb_and_long_notes_reach_both_ends() {
        let bounds = Bounds::new(point(px(150.), px(88.)), size(px(340.), px(552.)));
        assert!(Bar::new(bounds, 12., 0., 12.).is_none());
        for rows in [1, 200_000] {
            let span = if rows == 1 { 0.25 } else { 20. };
            let top = Bar::new(bounds, rows as f64, 0., span).unwrap();
            let bottom = Bar::new(bounds, rows as f64, rows as f64 - span, rows as f64).unwrap();
            assert_eq!(top.progress(top.thumb.top()), 0.);
            assert_eq!(bottom.progress(bottom.thumb.top()), 1.);
            assert_eq!(top.thumb.right(), bounds.right());
            assert!(top.thumb.size.height >= px(22.));
            assert_eq!(top.thumb.size.height, bottom.thumb.size.height);
        }
    }
}
