use super::*;

// Grips are painted by the grid rather than individual GPUI buttons.
// Retain the IDs from the committed prepaint for AccessKit click dispatch.
pub(in crate::surface) struct RowPaint {
    row: Rc<RichRow>,
    hitboxes: Vec<(Hitbox, CursorStyle)>,
    origin: Point<Pixels>,
    scale: f32,
    grips: Vec<(accesskit::NodeId, Control)>,
}

impl Frame {
    fn grip_node(&self, target: Target, scale: f32) -> Option<Node> {
        let label = target.action.grip_name(&self.doc)?;
        let mut node = Node::new(Role::Button);
        node.set_label(label);
        node.set_has_popup(accesskit::HasPopup::Menu);
        node.set_expanded(self.expanded == Some(target.action));
        node.add_action(AccessibleAction::Click);
        let device = |v: Pixels| f64::from(f32::from(v) * scale);
        let b = target.bounds;
        node.set_bounds(accesskit::Rect::new(
            device(b.left()),
            device(b.top()),
            device(b.right()),
            device(b.bottom()),
        ));
        Some(node)
    }
}

impl PlainTextEditor {
    #[cfg(feature = "markdown-check")]
    pub(in crate::surface) fn inspect_grip(
        &mut self,
        point: Point<Pixels>,
        activate: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Node> {
        let target = self
            .viewport
            .borrow()
            .targets()
            .find(|t| t.bounds.contains(&point))?;
        let frame = self.markdown.as_mut()?.frame(&self.input, &self.list, w)?;
        let node = frame.grip_node(target, w.scale_factor())?;
        if activate {
            self.accessible_grip(&frame.doc, target.action, w, cx);
        }
        Some(node)
    }

    fn accessible_grip(
        &mut self,
        doc: &Markdown,
        control: Control,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_source_mode()
            || self.input.held()
            || self.input.session.is_read_only()
            || !doc.matches(&self.input.session.snapshot())
        {
            return;
        }
        let pos = self
            .viewport
            .borrow()
            .targets()
            .find(|t| t.action == control)
            .map(|t| t.bounds.bottom_left());
        if let Some(pos) = pos {
            self.stop_drag();
            self.focus(window, cx);
            self.markdown.as_mut().unwrap().interaction.focus = Some(control);
            self.show_options(control, pos, cx);
        }
    }
}

/// A GPUI list item is a logical source line, even when its visible form
/// contains a grid, a display equation, or several soft-wrapped rows.
pub(in crate::surface) struct RichElement {
    pub owner: WeakEntity<PlainTextEditor>,
    pub frame: Frame,
    pub index: usize,
    pub viewport: Rc<RefCell<Viewport>>,
    pub matches: Vec<Range<usize>>,
    pub show_caret: bool,
}
impl IntoElement for RichElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for RichElement {
    type RequestLayoutState = ();
    type PrepaintState = RowPaint;
    fn id(&self) -> Option<ElementId> {
        (self.frame.mode == EditorMode::Markdown
            && self.frame.editable
            && matches!(self.frame.doc.lines[self.index].block, Block::Table(_)))
        .then(|| ("table-line", self.index).into())
    }
    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Group)
    }
    fn a11y_synthetic_children(&mut self, paint: &mut RowPaint, builder: &mut A11ySubtreeBuilder) {
        for target in &paint.row.controls {
            let absolute = Target::new(
                target.action,
                Bounds::new(paint.origin + target.bounds.origin, target.bounds.size),
            );
            if let Some(node) = self.frame.grip_node(absolute, paint.scale) {
                let id = builder.synthetic_node_id(target.action);
                if builder.push_child(id, node) {
                    paint.grips.push((id, target.action));
                }
            }
        }
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let frame = self.frame.clone();
        let index = self.index;
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known, available, _, _| {
            let width = known.width.unwrap_or_else(|| match available.width {
                AvailableSpace::Definite(w) => w,
                _ => px(800.),
            });
            size(width, px(frame.row(index, zoom::base_px(width)).height))
        });
        (id, ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.frame.queue_diagram(self.index, &self.owner, cx);
        self.frame.queue_images(self.index, &self.owner, cx);
        let row = self.frame.row(self.index, zoom::base_px(bounds.size.width));
        let mut viewport = self.viewport.borrow_mut();
        let selection = self.frame.selection.primary();
        if !selection.is_empty()
            && !row.hidden
            && let Some(margin) = row.selection_margin(selection.bytes(), bounds)
        {
            viewport
                .selection_margins
                .push((self.index, bounds.bottom(), margin));
        }
        if let Some(head) = viewport.reveal
            && let Some(p) = row.position(head)
        {
            window.request_autoscroll(Bounds::new(
                bounds.origin + p,
                size(px(2.), px(row.caret_height(head))),
            ));
            viewport.reveal = None;
        }
        let mut hitboxes: Vec<_> = row
            .controls
            .iter()
            .filter(|target| !matches!(target.action, Control::RawLink(_)))
            .map(|target| {
                let hitbox = window.insert_hitbox(
                    Bounds::new(bounds.origin + target.bounds.origin, target.bounds.size),
                    HitboxBehavior::Normal,
                );
                (
                    hitbox,
                    if target.action.is_grip() {
                        CursorStyle::OpenHand
                    } else {
                        CursorStyle::PointingHand
                    },
                )
            })
            .collect();
        if let Some(thumb) = row.scroll_thumb(bounds.origin) {
            hitboxes.push((
                window.insert_hitbox(thumb, HitboxBehavior::Normal),
                CursorStyle::OpenHand,
            ));
        }
        RowPaint {
            row,
            hitboxes,
            origin: bounds.origin,
            scale: window.scale_factor(),
            grips: Vec::new(),
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        paint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let row = &paint.row;
        if row.hidden {
            return;
        }
        for &(id, control) in &paint.grips {
            let owner = self.owner.clone();
            let doc = self.frame.doc.clone();
            window.on_a11y_action(id, AccessibleAction::Click, move |_, w, cx| {
                let _ = owner.update(cx, |editor, cx| {
                    editor.accessible_grip(&doc, control, w, cx)
                });
            });
        }
        for (hitbox, style) in &paint.hitboxes {
            window.set_cursor_style(*style, hitbox);
        }
        self.viewport.borrow_mut().rows.insert(
            self.index,
            VisibleRow {
                bounds,
                content: Content::Rich(row.clone()),
            },
        );
        row.paint(
            bounds,
            &self.frame,
            self.show_caret,
            &self.matches,
            window,
            cx,
        );
    }
}
