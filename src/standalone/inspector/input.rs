use super::*;
use accesskit::{Orientation, Role};

#[derive(Clone, Copy)]
pub(super) struct Resize {
    x: f32,
    actual: f32,
    left: bool,
    saved: f32,
}

impl Resize {
    fn width_at(self, x: f32) -> f32 {
        self.actual + if self.left { x - self.x } else { self.x - x }
    }
}
impl Inspector {
    pub(super) fn cancel_resize(&mut self) {
        if let Some(start) = self.resize.take() {
            self.settings.width = start.saved;
        }
    }
}

impl AppView {
    pub(in crate::standalone) fn resize_inspector_key(
        &mut self,
        width: f32,
        key: &str,
        cx: &mut Context<Self>,
    ) {
        self.inspector.settings.width =
            crate::standalone::chrome::resized(width, MIN, MAX, DEFAULT, !self.explorer.right, key);
        self.save_inspector(cx);
    }

    pub(super) fn inspector_divider(&self, width: f32, cx: &Context<Self>) -> Stateful<Div> {
        div()
            .id("inspector-divider")
            .role(Role::Splitter)
            .aria_label("Resize note inspector")
            .aria_orientation(Orientation::Vertical)
            .aria_value(format!("{:.0} pixels", width))
            .absolute()
            .when(self.explorer.right, |el| el.right_0())
            .when(!self.explorer.right, |el| el.left_0())
            .top_0()
            .w(px(8.))
            .h_full()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                    if !app.can_use_inspector(cx) {
                        return;
                    }
                    if e.click_count == 2 {
                        app.inspector.settings.width = DEFAULT;
                        app.save_inspector(cx);
                    } else {
                        app.inspector.resize = Some(Resize {
                            x: zoom::base(e.position.x),
                            actual: width,
                            left: app.explorer.right,
                            saved: app.inspector.settings.width,
                        });
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
    }

    fn finish_inspector_resize(&mut self, x: Option<f32>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(start) = self.inspector.resize.take() else {
            return;
        };
        let Some(x) = x.filter(|x| (x - start.x).abs() >= 1.) else {
            self.inspector.settings.width = start.saved;
            cx.notify();
            return;
        };
        let width = start.width_at(x);
        if width <= MIN {
            self.inspector.settings.width = start.saved;
            self.inspector.settings.shown = false;
            self.inspector.narrow_open = false;
            if self.inspector.focus.is_focused(w) {
                self.return_to_editor(w, cx);
            }
        } else {
            self.inspector.settings.width = width.min(MAX);
        }
        self.save_inspector(cx);
    }

    pub(in crate::standalone) fn inspector_drag(&self, cx: &Context<Self>) -> Div {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_move(cx.listener(|app, e: &MouseMoveEvent, w, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    if let Some(start) = app.inspector.resize {
                        app.inspector.settings.width =
                            start.width_at(zoom::base(e.position.x)).clamp(MIN, MAX);
                        cx.notify();
                    }
                } else {
                    app.finish_inspector_resize(None, w, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, e: &MouseUpEvent, w, cx| {
                    app.finish_inspector_resize(Some(zoom::base(e.position.x)), w, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, w, cx| {
                    app.finish_inspector_resize(None, w, cx);
                }),
            )
    }

    pub(super) fn inspector_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_use_inspector(cx)
            || !self.inspector.visible
            || !self.inspector.focus.is_focused(w)
        {
            return;
        }
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if self.inspector.gesture.is_some() {
            if key == "escape" {
                self.inspector.gesture = None;
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        let move_widget =
            m.control && m.shift && !m.alt && matches!(key, "left" | "right" | "up" | "down");
        if m.platform || (m.control && !move_widget) {
            return;
        }
        if self.inspector.json.is_some() && !(m.alt && matches!(key, "left" | "right" | "0")) {
            if !move_widget && !m.alt {
                self.json_tree_key(key, w, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.inspector.calendar_only && (move_widget || key == "tab") {
            if key == "tab" {
                self.leave_inspector(w, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.calendar_key_target()
            && !move_widget
            && (!m.alt || key == "enter")
            && self.calendar_keypress(key, w, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.link_key(event, w, cx) {
            cx.stop_propagation();
            return;
        }
        let panel = &mut self.inspector;
        let count = if panel.doc.is_some() {
            panel.panel().rows.visible.len()
        } else {
            0
        };
        let additions: &[&'static str] = if panel.read_only || panel.doc.is_none() {
            &[]
        } else {
            &panel.panel().rows.additions
        };
        match key {
            "escape" => self.leave_inspector(w, cx),
            _ if move_widget => {
                let tab = panel.settings.tab;
                let (i, j) = panel.settings.position(tab);
                let groups = &panel.settings.groups;
                let placement = match key {
                    "left" if j > 0 => Placement::Insert(i, j - 1),
                    "right" if j + 1 < groups[i].tabs.len() => Placement::Insert(i, j + 2),
                    "left" if i > 0 => Placement::Insert(i - 1, groups[i - 1].tabs.len()),
                    "right" if i + 1 < groups.len() => Placement::Insert(i + 1, 0),
                    "up" => {
                        Placement::Split(i.saturating_sub(usize::from(groups[i].tabs.len() == 1)))
                    }
                    "down" => Placement::Split(i + 1 + usize::from(groups[i].tabs.len() == 1)),
                    _ => return,
                };
                if panel.settings.place(tab, placement) {
                    panel.cursor = None;
                    panel.reveal_group(w);
                    self.save_inspector(cx);
                }
            }
            "left" | "right" | "0" if m.alt => {
                let width = panel.settings.width;
                panel.settings.width = match key {
                    "left" => (width + 20.).min(MAX),
                    "right" => (width - 20.).max(MIN),
                    _ => DEFAULT,
                };
                self.save_inspector(cx);
            }
            "tab" | "left" | "right" if key == "tab" || panel.cursor.is_none() => {
                let tab = panel
                    .settings
                    .adjacent(m.shift || key == "left", key == "tab");
                self.select_widget(tab, w, cx);
            }
            "left" | "right" if matches!(panel.cursor, Some(Cursor::Add(_))) => {
                let key = if key == "left" {
                    additions.first()
                } else {
                    additions.last()
                };
                panel.cursor = key.copied().map(Cursor::Add);
                if let Some(i) = panel.cursor.and_then(|c| panel.panel().property_index(c)) {
                    panel.panel().reveal(i);
                }
            }
            "enter" | "space" if let Some(Cursor::Add(key)) = panel.cursor => {
                if additions.contains(&key) {
                    self.edit_inspector_property(key, w, cx);
                }
            }
            "down" | "up" | "home" | "end" if count != 0 || !additions.is_empty() => {
                if panel.settings.tab == Tab::Properties {
                    let props = panel.panel();
                    let order = &props.property_order;
                    let current = panel.cursor.and_then(|c| props.property_index(c));
                    // Down and Home still reach a saved field first. Once
                    // inside the list, move through rows in visual order.
                    let saved = order.iter().position(|c| matches!(c, Cursor::Row(_)));
                    let next = match (key, current) {
                        ("up", Some(i)) => i.checked_sub(1),
                        ("up", None) => order.iter().position(|c| matches!(c, Cursor::Add(_))),
                        ("end", _) => order.len().checked_sub(1),
                        ("down", Some(i)) => Some((i + 1).min(order.len() - 1)),
                        _ => Some(saved.unwrap_or(0)),
                    };
                    if let Some(i) = next {
                        props.reveal(i);
                    }
                    panel.cursor = next.and_then(|i| order.get(i).copied());
                } else {
                    panel.cursor = match (key, panel.cursor) {
                        ("up", Some(Cursor::Row(i))) if i > 0 => Some(Cursor::Row(i - 1)),
                        ("up", _) => None,
                        ("home", _) => Some(Cursor::Row(0)),
                        ("end", _) => Some(Cursor::Row(count - 1)),
                        ("down", Some(Cursor::Row(i))) => Some(Cursor::Row((i + 1).min(count - 1))),
                        _ if panel.settings.tab == Tab::Outline => {
                            Some(Cursor::Row(panel.current.unwrap_or(0).min(count - 1)))
                        }
                        _ => Some(Cursor::Row(0)),
                    };
                    if let Some(Cursor::Row(i)) = panel.cursor {
                        panel.panel().reveal(i);
                    }
                }
                panel.reveal_group(w);
            }
            "enter" | "space" | "left" | "right" | "p"
                if let Some(Cursor::Row(pos)) = panel.cursor =>
            {
                let rows = &panel.panel().rows;
                let Some(&i) = rows.visible.get(pos) else {
                    return;
                };
                let Some(target) = panel.target(i) else {
                    return;
                };
                let row = &rows.items[i];
                let action = match key {
                    "p" if !event.is_held
                        && !m.alt
                        && !m.shift
                        && matches!(
                            row.detail,
                            Detail::Link {
                                image: false,
                                wiki: false,
                                ..
                            }
                        ) =>
                    {
                        Action::Preview
                    }
                    "p" => return,
                    "left" | "right"
                        if row.branch() && (key == "right") == rows.folded.contains(&i) =>
                    {
                        Action::Fold
                    }
                    "left" | "right" => return,
                    "space"
                        if matches!(row.detail, Detail::Property(_))
                            && matches!(row.label.as_str(), "status" | "tags") =>
                    {
                        Action::EditProperty
                    }
                    "space" if row.branch() => Action::Fold,
                    "space" if matches!(row.detail, Detail::Check { .. }) => Action::Toggle,
                    "enter" if m.alt && matches!(row.detail, Detail::Link { .. }) => Action::Open,
                    "enter" if m.alt && matches!(row.detail, Detail::Property(_)) => {
                        Action::FindProperty
                    }
                    _ => Action::Jump,
                };
                self.inspector_action(target, action, w, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}
