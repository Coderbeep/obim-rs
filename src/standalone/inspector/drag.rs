//! Widget drags never change the widget tree during hover. Resolve again
//! at pointer release so fast drags, cancellation and nested lists are safe.
use super::*;
use accesskit::{Orientation, Role};
use dock::{GAP, HEADER};

#[derive(Default)]
pub(super) struct Anchors {
    pub tabs: [HitBox; Tab::ALL.len()],
    pub groups: [HitBox; Tab::ALL.len()],
}

pub(super) enum Gesture {
    Tab {
        tab: Tab,
        from: Point<Pixels>,
        at: Option<Point<Pixels>>,
    },
    Resize {
        upper: usize,
        from: Pixels,
        heights: Vec<f32>,
        delta: f32,
    },
}

impl Inspector {
    pub(in crate::standalone) fn arranging(&self) -> bool {
        self.gesture.is_some()
    }

    pub(super) fn heights(&self, available: f32) -> Vec<f32> {
        let mut heights = if let Some(Gesture::Resize {
            upper,
            heights,
            delta,
            ..
        }) = &self.gesture
        {
            let mut next = self.settings.clone();
            next.resize_pair(*upper, heights, *delta);
            next.heights(available)
        } else {
            self.settings.heights(available)
        };
        // Reserve the same Links pane in either direction. A split needs
        // room for the controls, filter and an excerpt without moving its
        // divider when Backlinks is selected. Saved proportions stay intact.
        if self.settings.shows(Tab::Links) {
            let (links, _) = self.settings.position(Tab::Links);
            let mut extra = (224. - heights[links]).max(0.);
            heights[links] += extra;
            for (i, height) in heights.iter_mut().enumerate() {
                if i != links {
                    let take = extra.min((*height - dock::MIN_PANE).max(0.));
                    *height -= take;
                    extra -= take;
                }
            }
        }
        heights
    }

    fn placement(&self, tab: Tab, pt: Point<Pixels>) -> Option<Placement> {
        let groups = &self.settings.groups;
        let first = self.bounds.groups[0].get();
        let bottom = self.bounds.groups[groups.len() - 1].get().bottom();
        if pt.y < px(0.)
            || pt.x < first.left() - px(8.)
            || pt.x > first.right() + px(8.)
            || pt.y < first.top() - px(8.)
            || pt.y > bottom + px(8.)
        {
            return None;
        }
        let placement = if pt.y < first.top() + px(12.) {
            Placement::Split(0)
        } else if pt.y >= bottom - px(12.) {
            Placement::Split(groups.len())
        } else {
            let i = (0..groups.len())
                .find(|&i| pt.y < self.bounds.groups[i].get().bottom() + px(GAP))?;
            let bounds = self.bounds.groups[i].get();
            let header_end = bounds.top() + px(HEADER + 1.);
            let zone = px(48.).min((bounds.bottom() - header_end) / 3.);
            if pt.y >= bounds.bottom() - zone {
                Placement::Split(i + 1)
            } else if pt.y < header_end {
                let index = groups[i]
                    .tabs
                    .partition_point(|&t| self.bounds.tabs[t as usize].get().center().x <= pt.x);
                Placement::Insert(i, index)
            } else {
                return None;
            }
        };
        self.settings.valid(tab, placement).then_some(placement)
    }

    fn indicator(&self, drop: Placement, p: Palette) -> Div {
        match drop {
            Placement::Insert(i, at) => {
                let tabs = &self.settings.groups[i].tabs;
                let b = self.bounds.tabs[tabs[at.min(tabs.len() - 1)] as usize].get();
                let x = if at == tabs.len() {
                    b.right() + px(1.)
                } else {
                    b.left() - px(3.)
                };
                insertion_line(
                    point(x, b.top() + px(2.)),
                    size(px(2.), b.size.height - px(4.)),
                    p,
                )
            }
            Placement::Split(at) => {
                let b = self.bounds.groups[at.saturating_sub(1)].get();
                let y = if at == 0 {
                    b.top() - px(6.)
                } else {
                    b.bottom() + px(2.)
                };
                insertion_line(
                    point(b.left() + px(2.), y),
                    size(b.size.width - px(4.), px(4.)),
                    p,
                )
            }
        }
    }
}

impl AppView {
    pub(super) fn start_widget_drag(
        &mut self,
        tab: Tab,
        event: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_use_inspector(cx) || self.inspector.resizing() {
            return;
        }
        self.inspector.gesture = Some(Gesture::Tab {
            tab,
            from: event.position,
            at: None,
        });
        w.focus(&self.inspector.focus, cx);
        cx.notify();
        cx.stop_propagation();
    }

    pub(super) fn widget_divider(
        &self,
        upper: usize,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(("widget-divider", upper))
            .role(Role::Splitter)
            .aria_label(format!(
                "Resize inspector groups {} and {}",
                upper + 1,
                upper + 2
            ))
            .aria_orientation(Orientation::Horizontal)
            .flex_shrink_0()
            .flex()
            .justify_center()
            .items_center()
            .w_full()
            .h(px(GAP))
            .cursor(CursorStyle::ResizeUpDown)
            .group("widget-divider")
            .child(
                div()
                    .h(px(2.))
                    .w(px(32.))
                    .rounded(px(2.))
                    .bg(rgb(p.line))
                    .group_hover("widget-divider", move |s| s.bg(rgb(p.ring))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                    if !app.can_use_inspector(cx) {
                        return;
                    }
                    let state = &mut app.inspector;
                    let heights: Vec<_> = state.bounds.groups[..state.settings.groups.len()]
                        .iter()
                        .map(|b| zoom::base(b.get().size.height))
                        .collect();
                    if e.click_count == 2 {
                        let delta = (heights[upper + 1] - heights[upper]) * 0.5;
                        state.settings.resize_pair(upper, &heights, delta);
                        app.save_inspector(cx);
                    } else {
                        state.gesture = Some(Gesture::Resize {
                            upper,
                            from: e.position.y,
                            heights,
                            delta: 0.,
                        });
                        w.focus(&state.focus, cx);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
    }

    fn finish_widget_gesture(&mut self, pt: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(gesture) = self.inspector.gesture.take() else {
            return;
        };
        cx.notify();
        if !self.can_use_inspector(cx) || !self.inspector.visible {
            return;
        }
        let state = &mut self.inspector;
        match gesture {
            Gesture::Tab { tab, from, at } => {
                if at.is_none() && !dragged(from, pt) {
                    self.select_widget(tab, w, cx);
                    return;
                }
                let Some(drop) = state.placement(tab, pt) else {
                    return;
                };
                state.settings.place(tab, drop);
                state.reveal_group(w);
                state.cursor = None;
                state.error = None;
            }
            Gesture::Resize {
                upper,
                from,
                heights,
                ..
            } => {
                let delta = zoom::base(pt.y - from);
                if delta.abs() < 1. {
                    return;
                }
                state.settings.resize_pair(upper, &heights, delta);
            }
        }
        self.save_inspector(cx);
    }

    pub(in crate::standalone) fn widget_drag_layer(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.inspector;
        let layer = div()
            .absolute()
            .inset_0()
            .occlude()
            .on_scroll(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .on_mouse_move(cx.listener(|app, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button != Some(MouseButton::Left) {
                    app.inspector.gesture = None;
                } else if let Some(action) = &mut app.inspector.gesture {
                    match action {
                        Gesture::Tab { from, at, .. }
                            if at.is_some() || dragged(*from, e.position) =>
                        {
                            *at = Some(e.position)
                        }
                        Gesture::Resize { from, delta, .. } => {
                            *delta = zoom::base(e.position.y - *from)
                        }
                        _ => return,
                    }
                }
                cx.notify();
                cx.stop_propagation();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, e: &MouseUpEvent, w, cx| {
                    app.finish_widget_gesture(e.position, w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    app.inspector.gesture = None;
                    cx.notify();
                }),
            );
        match &state.gesture {
            Some(Gesture::Tab {
                tab, at: Some(pt), ..
            }) => {
                let drop = state.placement(*tab, *pt);
                let label = match drop {
                    Some(Placement::Insert(i, j)) => {
                        let (from, index) = state.settings.position(*tab);
                        let pos = j + 1 - usize::from(from == i && index < j);
                        format!("Insert at position {pos}")
                    }
                    Some(Placement::Split(_))
                        if state.settings.groups[state.settings.position(*tab).0]
                            .tabs
                            .len()
                            == 1 =>
                    {
                        "Move group here".into()
                    }
                    Some(Placement::Split(0)) => "Split above".into(),
                    Some(Placement::Split(_)) => "Split below".into(),
                    None => "Drop on a header or lower edge".into(),
                };
                let viewport = w.viewport_size();
                let left = (pt.x + px(14.)).min(viewport.width - px(209.)).max(px(4.));
                let top = if pt.y > viewport.height - px(74.) {
                    pt.y - px(66.)
                } else {
                    pt.y + px(14.)
                };
                layer
                    .cursor(CursorStyle::ClosedHand)
                    .when_some(drop, |e, d| e.child(state.indicator(d, p)))
                    .child(
                        body(p)
                            .absolute()
                            .left(left)
                            .top(top)
                            .px(px(11.))
                            .py(px(7.))
                            .rounded(px(9.))
                            .bg(rgb(p.panel))
                            .border_1()
                            .border_color(rgb(p.line))
                            .shadow_md()
                            .child(
                                row()
                                    .gap(px(7.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(mask(tab.icon(), p.text))
                                    .child(tab.label()),
                            )
                            .child(muted(label, p)),
                    )
            }
            Some(Gesture::Resize { .. }) => layer.cursor(CursorStyle::ResizeUpDown),
            _ => layer.cursor(CursorStyle::OpenHand),
        }
    }
}
fn dragged(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    (a.x - b.x).abs().max((a.y - b.y).abs()) >= px(4.)
}
