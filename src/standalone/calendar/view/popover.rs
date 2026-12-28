//! Measure the visible part of a trigger in the scrolling agenda or Settings.
//! Prepaint the card afterwards, at the window root, so a scroll, resize or
//! provider refresh moves it in the same frame without clipping the editor.
use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

type Rect = Bounds<Pixels>;

pub(in crate::standalone::calendar) fn event_key(
    day: NaiveDate,
    event: Option<&Event>,
) -> SharedString {
    match event {
        Some(e) => format!(
            "agenda-event-{day}-{:?}",
            (&e.provider_id, &e.calendar_id, &e.id, e.start)
        )
        .into(),
        None => format!("agenda-new-{day}").into(),
    }
}

#[derive(Default)]
pub(in crate::standalone::calendar) struct Popover {
    triggers: Rc<RefCell<HashMap<SharedString, Rect>>>,
    active: Option<SharedString>,
    last: Rc<Cell<Option<Rect>>>,
    pub(super) switch_warning: bool,
    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone::calendar) bounds: Rc<Cell<Rect>>,
}

impl Popover {
    pub(in crate::standalone::calendar) fn begin_frame(&self) {
        self.triggers.borrow_mut().clear();
    }

    pub(in crate::standalone::calendar) fn open(&mut self, origin: SharedString) {
        self.last.set(self.rect(&origin));
        self.active = Some(origin);
        self.switch_warning = false;
    }

    pub(in crate::standalone::calendar) fn close(&mut self) {
        self.active = None;
        self.last.set(None);
        self.switch_warning = false;
    }

    pub(in crate::standalone::calendar) fn rect(&self, key: &SharedString) -> Option<Rect> {
        self.triggers.borrow().get(key).copied()
    }

    pub(super) fn trigger(&self, key: SharedString) -> impl IntoElement + use<> {
        let triggers = self.triggers.clone();
        canvas(
            move |bounds, w, _| {
                let clipped = bounds
                    .intersect(&w.content_mask().bounds)
                    .intersect(&Rect::new(Point::default(), w.viewport_size()));
                if !clipped.is_empty() {
                    triggers.borrow_mut().insert(key, clipped);
                }
            },
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn expanded(&self, key: &SharedString) -> bool {
        self.active.as_ref() == Some(key)
    }

    pub(super) fn render(
        &self,
        card: Stateful<Div>,
        dropdown: bool,
        p: Palette,
    ) -> impl IntoElement + use<> {
        let active = self.active.clone();
        let triggers = self.triggers.clone();
        let last = self.last.clone();
        #[cfg(feature = "markdown-check")]
        let measured = self.bounds.clone();
        canvas(
            move |_, w, cx| {
                let viewport = w.viewport_size();
                let visible = active
                    .as_ref()
                    .and_then(|id| triggers.borrow().get(id).copied());
                if visible.is_some() {
                    last.set(visible);
                }
                // A background reload can temporarily unmount the originating
                // row. The open form stays pinned to its last visible position.
                let origin = visible.or(last.get()).unwrap_or_else(|| {
                    Rect::new(
                        point(viewport.width - px(40.), px(80.)),
                        size(px(16.), px(24.)),
                    )
                });
                let layout = Layout::new(viewport, origin, dropdown);
                let mut card = card.occlude().max_h(layout.height).into_any_element();
                let size = card.layout_as_root(viewport.map(AvailableSpace::Definite), w, cx);
                let rect = layout.place(size);
                #[cfg(feature = "markdown-check")]
                measured.set(rect);
                card.prepaint_at(rect.origin, w, cx);
                let arrow = if visible.is_some() && !dropdown {
                    layout.arrow(rect)
                } else {
                    None
                };
                (card, arrow)
            },
            move |_, (mut card, arrow), w, cx| {
                card.paint(w, cx);
                if let Some([a, b, c]) = arrow {
                    let mut fill = PathBuilder::fill();
                    let mut stroke = PathBuilder::stroke(px(1.));
                    for path in [&mut fill, &mut stroke] {
                        path.move_to(a);
                        path.line_to(b);
                        path.line_to(c);
                    }
                    fill.close();
                    if let Ok(path) = fill.build() {
                        w.paint_path(path, rgb(p.panel));
                    }
                    if let Ok(path) = stroke.build() {
                        w.paint_path(path, rgb(p.line));
                    }
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

impl State {
    pub(in crate::standalone) fn settings_anchor(
        &self,
        picker: Picker,
    ) -> impl IntoElement + use<> {
        self.popover
            .trigger(CalendarSetting::Pick(picker).label().into())
    }

    pub(in crate::standalone) fn picker_open(&self, picker: Picker) -> bool {
        matches!(self.panel, Some(Panel::Settings(active)) if active == picker)
    }

    pub(super) fn dropdown(&self) -> bool {
        matches!(
            self.panel,
            Some(Panel::Settings(Picker::Visible | Picker::Destination))
        )
    }
}

struct Layout {
    viewport: Size<Pixels>,
    origin: Rect,
    gap: Pixels,
    horizontal: bool,
    dropdown: bool,
    height: Pixels,
}

impl Layout {
    fn new(viewport: Size<Pixels>, origin: Rect, dropdown: bool) -> Self {
        let gap = px(if dropdown { metrics::POPOVER_GAP } else { 8. });
        let margin = px(metrics::VIEWPORT_INSET);
        let horizontal = !dropdown
            && viewport.width >= px(620.)
            && origin.left().max(viewport.width - origin.right()) >= px(EVENT_WIDTH) + gap + margin;
        let mut height = viewport.height - margin * 2.;
        if !horizontal {
            let room = origin.top().max(viewport.height - origin.bottom()) - gap - margin;
            // Keep the content scrollable even in a very short window.
            height = height.min(room.max(px(120.)));
        }
        Self {
            viewport,
            origin,
            gap,
            horizontal,
            dropdown,
            height: height.max(px(1.)),
        }
    }

    fn place(&self, size: Size<Pixels>) -> Rect {
        let margin = px(metrics::VIEWPORT_INSET);
        let anchor = self.origin;
        let (x, y) = if self.horizontal {
            let left = anchor.left() - self.gap - size.width;
            (
                if left >= margin {
                    left
                } else {
                    anchor.right() + self.gap
                },
                anchor.top(),
            )
        } else {
            // Settings stacks its picker under the label on narrow pages.
            // If end alignment would clip it, align to the trigger's start
            // before applying the window margins.
            let x = if self.dropdown && anchor.right() - size.width >= margin {
                anchor.right() - size.width
            } else {
                anchor.left()
            };
            let below = anchor.bottom() + self.gap;
            let y = if below + size.height + margin <= self.viewport.height {
                below
            } else {
                anchor.top() - self.gap - size.height
            };
            (x, y)
        };
        Rect::new(
            point(
                x.clamp(
                    margin,
                    (self.viewport.width - size.width - margin).max(margin),
                ),
                y.clamp(
                    margin,
                    (self.viewport.height - size.height - margin).max(margin),
                ),
            ),
            size,
        )
    }

    fn arrow(&self, rect: Rect) -> Option<[Point<Pixels>; 3]> {
        // Keep the arrow off the rounded corners, and omit it when there
        // was too little room to separate the card from its trigger.
        let inset = px(18.);
        let span = px(7.);
        let center = self.origin.center();
        if self.horizontal && rect.size.height >= inset * 2. {
            let y = center.y.clamp(rect.top() + inset, rect.bottom() - inset);
            let (x, tip) = if rect.right() < self.origin.left() {
                (rect.right() - px(1.), rect.right() + px(6.))
            } else {
                (rect.left() + px(1.), rect.left() - px(6.))
            };
            Some([point(x, y - span), point(tip, y), point(x, y + span)])
        } else if !self.horizontal
            && rect.size.width >= inset * 2.
            && !rect.intersects(&self.origin)
        {
            let x = center.x.clamp(rect.left() + inset, rect.right() - inset);
            let (y, tip) = if rect.bottom() < self.origin.top() {
                (rect.bottom() - px(1.), rect.bottom() + px(6.))
            } else {
                (rect.top() + px(1.), rect.top() - px(6.))
            };
            Some([point(x - span, y), point(x, tip), point(x + span, y)])
        } else {
            None
        }
    }
}

impl AppView {
    pub(super) fn calendar_outside_click(
        &mut self,
        event: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.calendar;
        let popover = &state.popover;
        let same = popover
            .active
            .as_ref()
            .and_then(|id| popover.rect(id))
            .is_some_and(|rect| rect.contains(&event.position));
        if state.saving || state.confirming() || state.form().is_some_and(|form| form.held(cx)) {
            // A native input menu can itself extend outside the card.
            if !state.form().is_some_and(|f| {
                f.fields
                    .iter()
                    .any(|field| field.read(cx).context_menu_open(cx))
            }) {
                w.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        if state.dropdown() {
            if same {
                // A click on the same trigger toggles the menu shut. Prevent
                // the button's subsequent click from immediately reopening it.
                w.prevent_default();
                cx.stop_propagation();
            }
            self.restore_calendar_focus(w, cx);
            return;
        }
        let over = popover
            .triggers
            .borrow()
            .values()
            .any(|rect| rect.contains(&event.position));
        if let Some(form) = state.form_mut() {
            if form.choosing() {
                if form.chooser_bounds.get().contains(&event.position) {
                    // A deferred child can legitimately extend outside the
                    // card. Let its own hit targets handle the press.
                    return;
                }
                if let Some(clock) = &form.clock {
                    w.focus(&form.fields[clock.field].focus_handle(cx), cx);
                }
                form.close_choosers();
                w.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if (form.changed() && !form.uncertain) || (over && form.uncertain) {
                w.prevent_default();
                cx.stop_propagation();
                if !over {
                    self.close_calendar_panel(w, cx);
                } else if !same {
                    self.calendar.popover.switch_warning = true;
                    cx.notify();
                }
                return;
            }
        }
        if same && event.button == MouseButton::Left {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        // Capture runs before the destination's mouse handler. Release the
        // old editor synchronously so the same click can focus a note, open
        // a different event, or show the target row's context menu.
        self.close_calendar_panel(w, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{EVENT_WIDTH, Layout, Rect, point, px, size};

    #[test]
    fn event_opens_on_the_right_of_a_left_hand_inspector_and_flips_on_compact_screens() {
        let screen = size(px(1100.), px(670.));
        let anchor = Rect::new(point(px(10.), px(640.)), size(px(210.), px(30.)));
        let layout = Layout::new(screen, anchor, false);
        let card = layout.place(size(px(EVENT_WIDTH), px(320.)));
        assert_eq!(card.left(), anchor.right() + px(8.));
        assert_eq!(card.bottom(), screen.height - px(8.));
        assert!(layout.arrow(card).unwrap()[1].x < card.left());

        let compact = size(px(390.), px(560.));
        for (y, below) in [(80., true), (512., false)] {
            let anchor = Rect::new(point(px(320.), px(y)), size(px(58.), px(28.)));
            let layout = Layout::new(compact, anchor, false);
            let card = layout.place(size(px(374.), layout.height));
            assert_eq!(card.left(), px(8.));
            assert_eq!(card.top() > anchor.bottom(), below);
            assert!(!card.intersects(&anchor));
            assert!(layout.arrow(card).is_some());
        }
    }

    #[test]
    fn stacked_settings_menu_aligns_to_the_trigger_start_within_the_window() {
        let anchor = Rect::new(point(px(24.), px(232.)), size(px(96.), px(30.)));
        for (width, left) in [(390., 24.), (326., 10.)] {
            let menu = Layout::new(size(px(width), px(540.)), anchor, true)
                .place(size(px(308.), px(120.)));
            assert_eq!(menu.left(), px(left));
            assert_eq!(menu.top(), anchor.bottom() + px(4.));
            assert!(menu.right() <= px(width - 8.));
        }
    }

    #[test]
    fn constrained_menu_aligns_to_its_end_and_tiny_cards_hide_an_overlapping_arrow() {
        let anchor = Rect::new(point(px(280.), px(498.)), size(px(84.), px(30.)));
        let menu =
            Layout::new(size(px(390.), px(540.)), anchor, true).place(size(px(308.), px(120.)));
        assert_eq!(menu.right(), anchor.right());
        assert_eq!(menu.bottom() + px(4.), anchor.top());

        let anchor = Rect::new(point(px(80.), px(80.)), size(px(80.), px(48.)));
        let layout = Layout::new(size(px(300.), px(200.)), anchor, false);
        let card = layout.place(size(px(284.), layout.height));
        assert!(card.intersects(&anchor));
        assert!(layout.arrow(card).is_none());
    }
}
