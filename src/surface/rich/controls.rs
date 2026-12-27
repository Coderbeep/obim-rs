//! Hit testing and keyboard traversal share the exact painted geometry. A
//! control only has meaning for one document revision and one projection.
use super::*;
use popup::Menu;
use viewer::Viewer;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(super) enum Control {
    Fold(usize),
    Copy(usize),
    Task(usize),
    Callout(usize),
    Block(usize),
    Link(usize),
    RawLink(usize),
    Image(usize),
    Math(usize),
    Row(usize),
    Column(usize, usize),
}
impl Control {
    pub(super) fn is_grip(self) -> bool {
        matches!(self, Self::Column(..) | Self::Row(_))
    }

    pub(super) fn grip_name(self, doc: &Markdown) -> Option<String> {
        match self {
            Self::Column(_, col) => Some(format!("Column {} options", col + 1)),
            Self::Row(line) => {
                let Block::Table(id) = doc.lines.get(line)?.block else {
                    return None;
                };
                let table = &doc.tables[id];
                let number = line - table.lines.start + 1 - usize::from(line > table.delimiter());
                Some(format!("Row {number} options"))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Target {
    pub action: Control,
    pub bounds: Bounds<Pixels>,
}
impl Target {
    pub fn new(action: Control, bounds: Bounds<Pixels>) -> Self {
        Self { action, bounds }
    }
    pub fn paint(&self, at: Point<Pixels>, frame: &Frame, window: &mut Window) {
        let b = Bounds::new(self.bounds.origin + at, self.bounds.size);
        let focused = frame.control == Some(self.action);
        if self.action.is_grip() {
            let hot = b.contains(&window.mouse_position());
            let expanded = frame.expanded == Some(self.action);
            if !hot && !focused && !expanded {
                return;
            }
            let mut corners = Corners::all(px(0.));
            corners.top_left = px(8.);
            if matches!(self.action, Control::Row(_)) {
                corners.bottom_left = px(8.);
            } else {
                corners.top_right = px(8.);
            }
            let fill_color = if expanded {
                frame.palette.selected
            } else {
                frame.palette.header
            };
            let border = if expanded || focused {
                frame.palette.strong
            } else {
                frame.palette.rule
            };
            window.paint_quad(fill(b, rgb(fill_color)).corner_radii(corners));
            window.paint_quad(
                outline(b, rgb(border), BorderStyle::Solid)
                    .border_widths(px(1.))
                    .corner_radii(corners),
            );
            let color = rgb(frame.palette.link);
            let middle = b.center();
            for d in [-6., 0., 6.] {
                let (x, y) = if matches!(self.action, Control::Row(_)) {
                    (0., d)
                } else {
                    (d, 0.)
                };
                window.paint_quad(
                    fill(rect(middle, x - 1.5, y - 1.5, 3., 3.), color).corner_radii(px(1.5)),
                );
            }
        }
        if focused && !self.action.is_grip() {
            window.paint_quad(
                outline(
                    b.dilate(px(1.)),
                    rgb(frame.palette.strong),
                    BorderStyle::Solid,
                )
                .border_widths(px(2.))
                .corner_radii(px(4.)),
            );
        }
    }
}

#[derive(Default)]
pub(in crate::surface) struct Interaction {
    pub(super) grip: Option<grip::Drag>,
    pub(super) thumb: Option<pan::ThumbDrag>,
    pub(super) focus: Option<Control>,
    pressed: Option<(Control, Point<Pixels>)>,
    pub(super) hovered: Option<(usize, Point<Pixels>)>,
    hovered_control: Option<(Control, bool)>,
    pub(super) menu: Option<Menu>,
    pub(super) query: Option<(Revision, Selection, bool)>,
    pub(super) viewer: Option<Viewer>,
    pub(super) pending_viewer: Option<(Revision, usize)>,
    pub(super) copy_image: Option<Task<()>>,
}
impl Interaction {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    fn motion(&mut self, p: Point<Pixels>, down_now: bool) -> Option<Point<Pixels>> {
        if let Some((_, down)) = self.pressed
            && (!down_now || (p.x - down.x).abs() > px(4.) || (p.y - down.y).abs() > px(4.))
        {
            let (control, origin) = self.pressed.take()?;
            if down_now
                && matches!(
                    control,
                    Control::Link(_) | Control::RawLink(_) | Control::Math(_) | Control::Image(_)
                )
            {
                return Some(origin);
            }
        }
        None
    }
}

impl Viewport {
    pub(super) fn targets(&self) -> impl Iterator<Item = Target> + '_ {
        self.rows
            .values()
            .flat_map(|row| {
                let controls = match &row.content {
                    Content::Rich(content) => content.controls.as_slice(),
                    Content::Plain(_) | Content::Query(_) => &[],
                };
                controls.iter().map(move |t| {
                    Target::new(
                        t.action,
                        Bounds::new(row.bounds.origin + t.bounds.origin, t.bounds.size),
                    )
                })
            })
            .filter(|t| self.bounds.is_some_and(|b| b.intersects(&t.bounds)))
    }
    pub(super) fn control_at(&self, p: Point<Pixels>) -> Option<Control> {
        self.targets()
            .find(|t| t.bounds.contains(&p))
            .map(|t| t.action)
    }
}

impl PlainTextEditor {
    pub(in crate::surface) fn preview_motion(
        &mut self,
        e: &MouseMoveEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let interaction = &mut state.interaction;
        if let Some(origin) =
            interaction.motion(e.position, e.pressed_button == Some(MouseButton::Left))
        {
            // Once the pointer has crossed the activation threshold, resume
            // the same source selection and autoscroll as in ordinary text.
            self.pointer(origin, false, cx);
            self.input.dragging = true;
            self.start_autoscroll(e.position, w, cx);
            return;
        }
        let mut hovered = None;
        let mut hovered_control = None;
        if e.pressed_button.is_none()
            && !self.input.dragging
            && interaction.menu.is_none()
            && interaction.viewer.is_none()
        {
            // Redraw only on entering/leaving a control or its heading,
            // without notifying on every pixel of a mouse move.
            let view = self.viewport.borrow();
            for target in view.targets() {
                let hot = target.bounds.contains(&e.position);
                match target.action {
                    Control::Link(id) | Control::RawLink(id) if hot && hovered.is_none() => {
                        hovered = Some((id, target.bounds.bottom_left()));
                    }
                    Control::Fold(i)
                        if hot
                            || view
                                .rows
                                .get(&i)
                                .is_some_and(|row| row.bounds.contains(&e.position)) =>
                    {
                        hovered_control = Some((target.action, hot));
                    }
                    Control::Copy(_) | Control::Row(_) | Control::Column(..) if hot => {
                        hovered_control = Some((target.action, true));
                    }
                    _ => {}
                }
            }
        }
        if hovered != interaction.hovered || hovered_control != interaction.hovered_control {
            interaction.hovered_control = hovered_control;
            interaction.hovered = hovered;
            cx.notify();
        }
    }

    pub(super) fn press_control(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(state) = self.markdown.as_mut() else {
            return false;
        };
        state.interaction.clear();
        cx.notify();
        if (state.mode != EditorMode::Markdown && state.json.is_none())
            || !state
                .doc
                .as_ref()
                .is_some_and(|d| d.matches(&self.input.session.snapshot()))
        {
            return false;
        }
        if let Some(thumb) = pan::ThumbDrag::begin(&self.viewport.borrow(), e.position) {
            state.interaction.thumb = Some(thumb);
            return true;
        }
        let Some(control) = self.viewport.borrow().control_at(e.position) else {
            return false;
        };
        if control.is_grip() && !self.input.session.is_read_only() {
            state.interaction.grip = grip::Drag::begin(
                state.doc.as_ref().unwrap(),
                &self.viewport.borrow(),
                control,
                e.position,
            );
            return state.interaction.grip.is_some();
        }
        if matches!(control, Control::Block(_))
            || matches!(control, Control::RawLink(_)) && !e.modifiers.platform
        {
            return false;
        }
        state.interaction.pressed = Some((control, e.position));
        true
    }
    pub(in crate::surface) fn release_control(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.dragging_thumb() {
            self.move_thumb(e.position.x, cx);
            self.stop_drag();
            cx.notify();
            return;
        }
        if self.gripping() {
            self.drop_grip(e, cx);
            return;
        }
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let _ = state.interaction.motion(e.position, true);
        let Some((pressed, _)) = state.interaction.pressed.take() else {
            return;
        };
        if !e.modifiers.shift && self.viewport.borrow().control_at(e.position) == Some(pressed) {
            self.activate_control(pressed, e.position, cx);
        }
    }
    pub(super) fn select_source(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.preferred_x = None;
        let r = self.input.session.select(
            self.input.session.snapshot().revision,
            Selection::range(range.start, range.end),
        );
        self.finish(r, cx);
    }
    pub(super) fn activate_control(
        &mut self,
        control: Control,
        p: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let Some(doc) = state.doc.clone() else { return };
        if state.json.is_some()
            && let Control::Fold(i) = control
        {
            self.json_folds(Some(i), false, cx);
            return;
        }
        if self.input.held()
            || state.mode != EditorMode::Markdown
            || !doc.matches(&self.input.session.snapshot())
        {
            return;
        }
        if !matches!(control, Control::Row(_) | Control::Column(..)) {
            state.interaction.clear();
        }
        match control {
            Control::Task(line) => {
                if !self.input.session.is_read_only() {
                    self.markdown_command(Command::ToggleTask(line), cx);
                    self.reveal = false;
                }
            }
            Control::Copy(line) => self.copy_code(line, cx),
            Control::Callout(line) => {
                if let Some(r) = &doc.lines[line].callout {
                    self.select_source(r.clone(), cx);
                }
            }
            Control::Block(i) => self.reveal_block(&doc, i, cx),
            Control::Math(id) => self.select_source(doc.spans[id].content.clone(), cx),
            Control::Link(id) | Control::RawLink(id) => {
                if !self.follow_link(&doc, id, cx) {
                    self.select_source(doc.spans[id].range.clone(), cx);
                }
            }
            Control::Image(id) => self.view_image(&doc, id, cx),
            Control::Row(_) | Control::Column(..) => self.show_options(control, p, cx),
            Control::Fold(i) => {
                let folds = Rc::make_mut(&mut state.folds);
                if !folds.remove(&i) {
                    folds.insert(i);
                    if let Block::Heading(id) = doc.lines[i].block {
                        let start = doc.lines[i].range.end;
                        let end = doc.lines[doc.headings[id].section_end - 1].range.end;
                        let selections = self.input.session.selections().map(|s| {
                            Ok(if s.start() < end && start < s.end() {
                                Selection::caret(start)
                            } else {
                                s
                            })
                        });
                        if let Ok(set) = selections {
                            let _ = self.input.session.select_many(doc.revision, set);
                        }
                    }
                }
                state.invalidate(&self.list);
            }
        }
        cx.notify();
    }

    /// Keep Tab for indentation and cell navigation until the user explicitly
    /// moves keyboard focus to a preview control.
    pub(in crate::surface) fn control_key(
        &mut self,
        e: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_source_mode() || self.input.held() {
            return false;
        }
        if self.gripping() || self.dragging_thumb() {
            self.stop_drag();
            cx.notify();
            if e.keystroke.key.as_str() == "escape" {
                return true;
            }
        }
        let k = &e.keystroke;
        if matches!(k.key.as_str(), "space" | " ")
            && k.modifiers.control
            && !k.modifiers.platform
            && !k.modifiers.alt
        {
            return self.suggest_resources(true, cx);
        }
        let state = self.markdown.as_mut().unwrap();
        let mods = k.modifiers;
        let focus = state.interaction.focus;
        if focus.is_none() && !matches!(k.key.as_str(), "f6" | "f10") {
            return false;
        }
        let mut controls = self
            .viewport
            .borrow()
            .targets()
            .filter(|t| !matches!(t.action, Control::RawLink(_)))
            .collect::<Vec<_>>();
        controls.dedup_by_key(|t| t.action);
        let selected = controls.iter().position(|t| Some(t.action) == focus);
        if k.key == "f10" && mods.shift {
            if let Some(i) = selected {
                let t = controls[i];
                self.show_options(t.action, t.bounds.bottom_left(), cx);
            } else {
                let head = self.input.session.selection().head;
                let origin = self.viewport.borrow().position(head);
                if let Some(p) = origin {
                    self.options_at(head.offset.0, p + point(px(0.), px(25.)), cx);
                }
            }
            return true;
        }
        if !mods.alt && !mods.platform && !mods.control && (k.key == "f6" || focus.is_some()) {
            match k.key.as_str() {
                "f6" | "tab" => {
                    let n = controls.len();
                    if n > 0 {
                        let i = if mods.shift {
                            selected.unwrap_or(0).checked_sub(1).unwrap_or(n - 1)
                        } else {
                            selected.map_or(0, |i| (i + 1) % n)
                        };
                        state.interaction.focus = Some(controls[i].action);
                    } else {
                        state.interaction.focus = None;
                    }
                    cx.notify();
                    return true;
                }
                "down" if focus.is_some_and(Control::is_grip) => {
                    if let Some(i) = selected {
                        let t = controls[i];
                        self.show_options(t.action, t.bounds.bottom_left(), cx);
                    }
                    return true;
                }
                "enter" | "space" | " " => {
                    if !e.is_held
                        && let Some(i) = selected
                    {
                        let t = controls[i];
                        self.activate_control(t.action, t.bounds.bottom_left(), cx);
                    }
                    return true;
                }
                "escape" => {
                    state.interaction.clear();
                    cx.notify();
                    return true;
                }
                _ => {}
            }
        }
        if focus.is_some() {
            state.interaction.clear();
            cx.notify();
        }
        false
    }
}
