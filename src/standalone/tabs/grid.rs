//! Workspace drop zones and column separators. Use measured bounds so that
//! Files, overlays and right sidebar space cannot accidentally take a drop.
use super::{panes::adjust, *};
use accesskit::{Orientation, Role};
use obim_native_editor::ui::*;

const EDGE_MARKER: f32 = 32.;
const SEAM_MARKER: f32 = 8.;
const EDGE_SPACE: f32 = EDGE_MARKER + SEAM_MARKER;
const SPLIT_RADIUS: f32 = 128.;
const MIN_BODY_TARGET: f32 = 44.;

/// A split preview reserves space without changing the saved pane shares.
/// The same plan is used for the tabs, editors and PDF viewports.
pub(in crate::standalone) struct PaneGrid {
    pub widths: Vec<f32>,
    pub leading: f32,
    seam: Option<usize>,
}

impl PaneGrid {
    pub fn gap(&self, before: usize) -> f32 {
        if self.seam == Some(before) {
            SEAM_MARKER
        } else {
            GAP
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct DropIntent {
    pub target: Placement,
    pub blocked: Option<&'static str>,
}

/// A single explorer resource can open alongside the current document or
/// in a viewer's pane. Editable Markdown handles its own insertion caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::standalone) enum FileDrop {
    Split(usize),
    Open(EntityId),
}

pub(super) struct Resize {
    left: usize,
    start: Pixels,
    delta: f32,
    widths: Vec<f32>,
}

impl Resize {
    pub(super) fn preview(&self, widths: &mut [f32]) {
        if self.widths.len() == widths.len() {
            adjust(widths, self.left, self.delta);
        }
    }
}

impl Tabs {
    // A one-tab pane can still move across the workspace when another
    // split would not fit. Reserve the full preview only if each existing
    // pane can keep its own usable header throughout the drag.
    fn room_for_edge_preview(&self, width: f32) -> bool {
        let n = self.panes.len() as f32;
        width >= n * MIN_COLUMN + (n - 1.) * GAP + EDGE_SPACE
    }

    pub(in crate::standalone) fn grid(
        &self,
        width: f32,
        board: bool,
        files: Option<FileDrop>,
    ) -> PaneGrid {
        let widths = self.columns(width, board);
        // The targets stay put even as the preview temporarily moves the
        // rendered pane edges. This also keeps release and hover in sync.
        let mut start = 0.;
        for (pane, &span) in self.panes.iter().zip(&widths) {
            pane.start.set(start);
            start += span + GAP;
        }
        let mut grid = PaneGrid {
            widths,
            leading: 0.,
            seam: None,
        };
        if board || self.combined() {
            return grid;
        }
        let split = match files {
            Some(FileDrop::Split(at)) if at <= self.panes.len() && self.can_split() => Some(at),
            _ => self.drag.as_ref().and_then(|drag| {
                match self.drop_intent(drag.id, drag.position?, false, drag.copy)? {
                    DropIntent {
                        target: Placement::Split(at),
                        blocked: None,
                    } => Some(at),
                    _ => None,
                }
            }),
        };
        if let Some(at) = split {
            if at == 0 || at == self.panes.len() {
                if self.room_for_edge_preview(width) {
                    let free = width - GAP * (grid.widths.len() - 1) as f32;
                    grid.widths = self.distribute(free - EDGE_SPACE);
                    if at == 0 {
                        grid.leading = EDGE_SPACE;
                    }
                }
            } else {
                // Open the existing seam in place. Avoid disturbing more
                // distant panes or shrinking a compact header below its floor.
                let (left, right) = grid.widths.split_at_mut(at);
                let pair = [&mut left[at - 1], &mut right[0]];
                if pair
                    .iter()
                    .all(|w| **w >= MIN_COLUMN + (SEAM_MARKER - GAP) / 2.)
                {
                    for w in pair {
                        *w -= (SEAM_MARKER - GAP) / 2.;
                    }
                    grid.seam = Some(at);
                }
            }
        }
        grid
    }

    pub(super) fn header_at(&self, pt: Point<Pixels>) -> Option<usize> {
        (0..self.header_count()).find(|&i| self.panes[i].scroll.bounds().contains(&pt))
    }

    fn column_at(&self, pt: Point<Pixels>) -> Option<usize> {
        if !self.pane_area.get().contains(&pt) {
            return None;
        }
        if self.combined() {
            return Some(0);
        }
        (0..self.panes.len()).find(|&i| self.boundary_x(i + 1) >= pt.x)
    }

    pub(in crate::standalone) fn body_at(&self, pt: Point<Pixels>) -> Option<usize> {
        let column = self.column_at(pt)?;
        let body = self.panes[column].body.get();
        (pt.y >= body.top() && pt.y <= body.bottom()).then_some(column)
    }

    pub fn boundary(&self, pt: Point<Pixels>) -> Option<usize> {
        if self.combined() {
            return None;
        }
        // Obim centres a 256px hit zone on each separator, with the outer
        // targets shifted half a panel gap outward. Keep one usable body
        // target when the opposing zones would meet in a narrow pane.
        let column = self.column_at(pt)?;
        let width = self.boundary_x(column + 1) - self.boundary_x(column);
        // Below 88 px, leave half the pane for body drops and a quarter
        // on either side for moving the pane, even when it cannot split.
        let body = px(MIN_BODY_TARGET).min(width / 2.);
        let limit = (width - body) / 2.;
        [column, column + 1].into_iter().find(|&i| {
            let radius = if i == 0 || i == self.panes.len() {
                SPLIT_RADIUS - SEAM_MARKER / 2.
            } else {
                SPLIT_RADIUS
            };
            (pt.x - self.boundary_x(i)).abs() <= px(radius).min(limit)
        })
    }

    pub(in crate::standalone) fn boundary_x(&self, i: usize) -> Pixels {
        let area = self.pane_area.get();
        if i == 0 {
            area.left()
        } else if i == self.panes.len() {
            area.right()
        } else {
            area.left() + px(self.panes[i].start.get() - GAP / 2.)
        }
    }

    pub(super) fn drop_intent(
        &self,
        id: EntityId,
        pt: Point<Pixels>,
        board: bool,
        copy: bool,
    ) -> Option<DropIntent> {
        let (from, _) = self.position(id)?;
        let target = if let Some(i) = self.header_at(pt) {
            let j = self.panes[i].insert_at(pt, self.header_len(i))?;
            self.header_target(i, j)
        } else if let Some(i) =
            (0..self.header_count()).find(|&i| self.panes[i].toolbar.get().contains(&pt))
        {
            // The whole tab group accepts an append. Only the scrolling
            // document row has indexed insertion points.
            self.header_target(i, self.header_len(i))
        } else if board {
            return None;
        } else if let Some(at) = self.boundary(pt) {
            Placement::Split(at)
        } else {
            let column = self.body_at(pt)?;
            // A combined strip shows only the foreground tab's pane.
            let i = if self.combined() { from } else { column };
            Placement::Insert(i, self.panes[i].tabs.len())
        };
        let blocked = match target {
            Placement::Split(_) if !copy && !self.valid(id, target) => {
                Some("Pane is already at this position")
            }
            Placement::Split(_)
                if (copy || self.panes[from].tabs.len() > 1) && !self.can_split() =>
            {
                Some("Widen the editor to split")
            }
            Placement::Insert(i, _) if copy && (board || i == from) => Some("Choose another pane"),
            _ => None,
        };
        Some(DropIntent { target, blocked })
    }

    pub(in crate::standalone) fn file_drop_marker(
        &self,
        target: FileDrop,
        p: Palette,
    ) -> Option<Div> {
        match target {
            FileDrop::Split(at) if at <= self.panes.len() && self.can_split() => {
                Some(self.split_marker(at, p.accent))
            }
            FileDrop::Open(id) => Some(self.body_marker(self.position(id)?.0, p)),
            _ => None,
        }
    }

    fn body_marker(&self, column: usize, p: Palette) -> Div {
        let rect = self.panes[if self.combined() { 0 } else { column }]
            .body
            .get();
        div()
            .absolute()
            .left(rect.left() + px(2.))
            .top(rect.top() + px(2.))
            .w((rect.size.width - px(4.)).max(px(0.)))
            .h((rect.size.height - px(4.)).max(px(0.)))
            .border_2()
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_color(rgb(p.accent))
            .bg(rgb(p.accent).opacity(0.08))
    }

    fn split_marker(&self, at: usize, color: u32) -> Div {
        let edge = at == 0 || at == self.panes.len();
        let narrow =
            edge && !self.room_for_edge_preview(zoom::base(self.pane_area.get().size.width));
        let width = px(if edge && !narrow {
            EDGE_MARKER
        } else {
            SEAM_MARKER
        });
        let top = if narrow {
            self.panes[0].body.get().top()
        } else {
            self.panes[0].toolbar.get().top() + px(if edge { 4. } else { 0. })
        };
        let x = self.boundary_x(at);
        let left = if at == 0 {
            x
        } else if at == self.panes.len() {
            x - width
        } else {
            x - width / 2.
        };
        div()
            .absolute()
            .left(left)
            .top(top)
            .w(width)
            .h((self.pane_area.get().bottom() - top - px(if edge { 4. } else { 0. })).max(px(0.)))
            .border_1()
            .border_color(rgb(color))
            .bg(rgb(color).opacity(0.10))
            .rounded(px(if edge { 6. } else { 3. }))
    }

    pub(super) fn placement_marker(
        &self,
        id: EntityId,
        pt: Point<Pixels>,
        intent: DropIntent,
        copy: bool,
        p: Palette,
    ) -> (Div, &'static str) {
        match intent.target {
            Placement::Split(at) => {
                let (from, _) = self.position(id).unwrap();
                let hint = if copy {
                    "Open in new pane"
                } else if self.panes[from].tabs.len() == 1 {
                    "Move pane here"
                } else {
                    "Split into a new pane"
                };
                let color = if intent.blocked.is_some() {
                    p.error
                } else {
                    p.accent
                };
                // A singleton crosses an adjacent separator. The marker
                // belongs on that separator, not on the pane's far edge.
                (self.split_marker(at, color), hint)
            }
            Placement::Insert(i, at) => {
                if let Some(bar) = (0..self.header_count())
                    .find(|&bar| self.panes[bar].toolbar.get().contains(&pt))
                {
                    let pane = &self.panes[bar];
                    let len = self.header_len(bar);
                    let x = pane
                        .insertion_x(pane.insert_at(pt, len).unwrap_or(len), len)
                        .unwrap_or(pt.x);
                    let line = insertion_line(
                        point(x, pane.scroll.bounds().top() + px(2.)),
                        size(px(2.), px(28.)),
                        p,
                    );
                    return (
                        line,
                        if copy {
                            "Open in this pane"
                        } else if self.panes[i].tabs.contains(&id) {
                            "Reorder tab"
                        } else {
                            "Move tab here"
                        },
                    );
                }
                debug_assert!(at <= self.panes[i].tabs.len());
                let hint = if copy {
                    "Open in this pane"
                } else if self.panes[i].tabs.contains(&id) {
                    "Move to end of this pane"
                } else {
                    "Move to this pane"
                };
                (self.body_marker(i, p), hint)
            }
        }
    }
}

impl AppView {
    // Capture before the inner editor receives the same pointer event. It can
    // then place a caret, start a selection, open a menu or follow a link.
    pub(in crate::standalone) fn activate_column(
        &mut self,
        id: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.editor.entity_id() == id && !self.tasks.shown {
            return true;
        }
        if !self.can_change_tab(cx) || self.tabs.dragging() {
            return false;
        }
        self.select_tab(id, true, w, cx);
        self.editor.entity_id() == id
    }

    pub(in crate::standalone) fn place_tab(
        &mut self,
        id: EntityId,
        target: Placement,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A move changes presentation only. Two views of one file can
        // coexist in a pane, each with its own history and PDF comments.
        if self.tabs.place(id, target) {
            self.select_tab(id, true, w, cx);
        }
    }

    pub(in crate::standalone) fn pane_divider(
        &self,
        left: usize,
        center: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let divider = div()
            .id(("editor-divider", left))
            .tooltip(tip(
                "Drag to resize. Double-click to reset. Press F8 for keyboard controls.",
                p,
            ))
            .aria_value(format!(
                "{:.0} pixels",
                zoom::base(self.tabs.panes[left].bounds.get().size.width)
            ))
            .role(Role::Splitter)
            .aria_label(format!(
                "Resize workspace panes {} and {}",
                left + 1,
                left + 2
            ))
            .aria_orientation(Orientation::Vertical)
            .flex_shrink_0()
            .flex()
            .justify_center()
            .items_center()
            .absolute()
            .top_0()
            .left(px(center - SEAM_MARKER / 2.))
            .occlude()
            .w(px(SEAM_MARKER))
            .h_full()
            .cursor(CursorStyle::ResizeLeftRight)
            .group("editor-divider")
            .child(
                div()
                    .w(px(GAP))
                    .h_full()
                    .bg(rgb(p.line))
                    .group_hover("editor-divider", move |s| s.w(px(2.)).bg(rgb(p.ring))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                    if !app.can_change_tab(cx)
                        || app.tabs.combined()
                        || left + 1 >= app.tabs.panes.len()
                    {
                        return;
                    }
                    let mut widths: Vec<_> = app
                        .tabs
                        .panes
                        .iter()
                        .map(|pane| zoom::base(pane.bounds.get().size.width))
                        .collect();
                    if e.click_count == 2 {
                        let delta = (widths[left + 1] - widths[left]) / 2.;
                        adjust(&mut widths, left, delta);
                        app.tabs.resize_columns(&widths);
                    } else {
                        app.tabs.resize = Some(Resize {
                            left,
                            start: e.position.x,
                            delta: 0.,
                            widths,
                        });
                        w.focus(&app.tabs.focus, cx);
                    }
                    cx.notify();
                    cx.stop_propagation();
                }),
            );
        self.keyboard_target(chrome::KeyTarget::Pair(left), divider, p, cx)
    }

    pub(super) fn resizing_columns(&self, cx: &Context<Self>) -> Div {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_move(cx.listener(|app, e: &MouseMoveEvent, w, cx| {
                if e.pressed_button != Some(MouseButton::Left) {
                    app.tabs.resize = None;
                    app.return_to_editor(w, cx);
                } else if let Some(resize) = &mut app.tabs.resize {
                    resize.delta = zoom::base(e.position.x - resize.start);
                }
                cx.notify();
                cx.stop_propagation();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, e: &MouseUpEvent, w, cx| {
                    if let Some(mut action) = app.tabs.resize.take()
                        && !app.tabs.combined()
                    {
                        let delta = zoom::base(e.position.x - action.start);
                        adjust(&mut action.widths, action.left, delta);
                        app.tabs.resize_columns(&action.widths);
                    }
                    app.return_to_editor(w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, w, cx| {
                    app.tabs.resize = None;
                    app.return_to_editor(w, cx);
                }),
            )
    }
}
