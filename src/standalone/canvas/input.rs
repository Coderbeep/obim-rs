//! Hit testing and pointer gestures use the same world geometry as painting.
//! One release publishes one edit. Escape, blur and stale revisions cancel
//! the preview, including moves involving groups and their contents.
use super::*;
use host::Import;
const CLIP: &str = "com.obim.canvas.selection.v1";

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Endpoint {
    From,
    To,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Hit {
    Blank,
    Card(usize),
    Wire(usize),
    Endpoint(usize, Endpoint),
    Corner(usize, Pt),
    Port(usize, Side),
}

pub(super) enum Gesture {
    Pan {
        start: Pt,
        center: Pt,
    },
    Box {
        start: Pt,
        end: Pt,
        original: HashSet<usize>,
    },
    Move {
        start: Pt,
        nodes: HashSet<usize>,
        crossing: Vec<usize>,
        delta: Pt,
        duplicate: bool,
    },
    Resize {
        start: Pt,
        node: usize,
        handle: Pt,
        rect: Rect,
    },
    Connect {
        node: usize,
        side: Side,
        // A selected wire can move either end without losing its label,
        // arrowheads, ID, custom color or plugin metadata.
        original: Option<(usize, Endpoint, Pt)>,
        end: Pt,
        target: Option<(usize, Side)>,
    },
}

impl Board {
    pub(super) fn preview_drop(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let next = position.map(|p| self.world(p));
        if self.drop_at != next {
            self.drop_at = next;
            cx.notify();
        }
    }
    pub(super) fn local(&self, point: Point<Pixels>) -> Pt {
        let p = point - self.bounds.origin;
        pt(zoom::base(p.x) as f64, zoom::base(p.y) as f64)
    }

    pub(super) fn world(&self, point: Point<Pixels>) -> Pt {
        self.camera.world(self.local(point))
    }

    pub(super) fn rect(&self, i: usize) -> Rect {
        let r = self.scene.nodes[i].rect;
        match &self.gesture {
            Some(Gesture::Move { nodes, delta, .. }) if nodes.contains(&i) => r.translated(*delta),
            Some(Gesture::Resize { node, rect, .. }) if *node == i => *rect,
            _ => r,
        }
    }

    pub(super) fn curve(&self, i: usize) -> Option<Curve> {
        let (a, b) = self.scene.endpoints(i)?;
        Some(self.scene.edges[i].curve(self.rect(a), self.rect(b)))
    }

    pub(super) fn handles(&self) -> Option<usize> {
        if self.selected.len() != 1 {
            return None;
        }
        let i = *self.selected.iter().next()?;
        let size = self.rect(i).size() * self.camera.zoom;
        (size.x >= 32. && size.y >= 32.).then_some(i)
    }

    fn target(&self, p: Pt, except: usize) -> Option<(usize, Side)> {
        let radius = 12. / self.camera.zoom;
        self.scene
            .cards
            .query(Rect::new(p, p).expand(radius))
            .into_iter()
            .rev()
            .find(|&i| i != except)
            .map(|i| (i, self.scene.nodes[i].rect.side_toward(p)))
    }

    pub(super) fn hit(&self, p: Pt) -> Hit {
        let radius = 8. / self.camera.zoom;
        if let Some(i) = self.edge
            && let Some(curve) = self.curve(i)
        {
            for (end, at) in [(Endpoint::From, curve.0[0]), (Endpoint::To, curve.0[3])] {
                if (at - p).length() <= radius {
                    return Hit::Endpoint(i, end);
                }
            }
        }
        if let Some(i) = self.handles() {
            let r = self.rect(i);
            for handle in CORNERS {
                if (r.corner(handle) - p).length() <= radius {
                    return Hit::Corner(i, handle);
                }
            }
            for side in Side::ALL {
                if (r.anchor(side) - p).length() <= radius {
                    return Hit::Port(i, side);
                }
            }
        }
        let query = Rect::new(p, p);
        for i in self
            .scene
            .cards
            .query(query.expand(radius))
            .into_iter()
            .rev()
        {
            let node = &self.scene.nodes[i];
            let r = node.rect;
            if r.size().x > 6. * radius && r.size().y > 6. * radius {
                for side in Side::ALL {
                    if (r.anchor(side) - p).length() <= radius {
                        return Hit::Port(i, side);
                    }
                }
            }
            if r.contains(p)
                && (!node.group()
                    || p.y <= r.min.y + 40.
                    || (p.x - r.min.x).min(r.max.x - p.x).min(r.max.y - p.y) <= radius)
            {
                return Hit::Card(i);
            }
        }
        let z = self.camera.zoom;
        for i in self
            .scene
            .wires
            .query(query.expand(100. / z))
            .into_iter()
            .rev()
        {
            if let Some(curve) = self.curve(i)
                && (self.labels.get(&i).is_some_and(|bounds| bounds.contains(p))
                    || curve.near(p, radius))
            {
                return Hit::Wire(i);
            }
        }
        Hit::Blank
    }

    pub(super) fn cancel_gesture(&mut self) {
        if let Some((origin, _)) = self.auto_pan.take() {
            self.camera.center = origin;
        }
        match self.gesture.take() {
            Some(Gesture::Pan { center, .. }) => self.camera.center = center,
            Some(Gesture::Box { original, .. }) => self.selected = original,
            _ => {}
        }
        self.hover = Hit::Blank;
    }

    pub(super) fn down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() || self.blocked {
            return;
        }
        self.finish_edit(w, cx);
        self.find = None;
        self.focus(w, cx);
        self.notice = None;
        self.help = false;
        self.cancel_gesture();
        let local = self.local(e.position);
        let at = self.camera.world(local);
        let writable = self.writable(cx);
        if self.space || self.hand || e.button == MouseButton::Middle {
            self.gesture = Some(Gesture::Pan {
                start: local,
                center: self.camera.center,
            });
        } else {
            let shift = e.modifiers.shift;
            match self.hit(at) {
                Hit::Corner(i, handle) if writable => {
                    self.gesture = Some(Gesture::Resize {
                        start: at,
                        node: i,
                        handle,
                        rect: self.scene.nodes[i].rect,
                    });
                }
                Hit::Port(i, side) if writable => {
                    self.edge = None;
                    self.gesture = Some(Gesture::Connect {
                        node: i,
                        side,
                        original: None,
                        end: at,
                        target: None,
                    });
                }
                Hit::Endpoint(i, end) if writable => {
                    if let Some((a, b)) = self.scene.endpoints(i) {
                        let (from, to) = self.scene.edges[i].sides(self.rect(a), self.rect(b));
                        let (node, side) = match end {
                            Endpoint::From => (b, to),
                            Endpoint::To => (a, from),
                        };
                        self.gesture = Some(Gesture::Connect {
                            node,
                            side,
                            original: Some((i, end, at)),
                            end: at,
                            target: None,
                        });
                    }
                }
                Hit::Card(i) | Hit::Corner(i, _) | Hit::Port(i, _) => {
                    self.edge = None;
                    if shift && self.selected.remove(&i) {
                        cx.notify();
                        return;
                    }
                    if !shift && (!self.selected.contains(&i) || e.click_count >= 2) {
                        self.selected.clear();
                    }
                    self.selected.insert(i);
                    if e.click_count >= 2 || e.modifiers.platform {
                        self.activate(w, cx);
                    } else if writable {
                        let nodes = self.scene.with_contents(&self.selected);
                        self.gesture = Some(Gesture::Move {
                            start: at,
                            crossing: self.scene.crossing(&nodes),
                            nodes,
                            delta: Pt::default(),
                            duplicate: e.modifiers.alt,
                        });
                    }
                }
                Hit::Wire(i) | Hit::Endpoint(i, _) => {
                    self.clear_selection();
                    self.edge = Some(i);
                    if e.click_count >= 2 {
                        self.edit_selection(w, cx);
                    }
                }
                Hit::Blank if shift => {
                    self.edge = None;
                    self.gesture = Some(Gesture::Box {
                        start: at,
                        end: at,
                        original: self.selected.clone(),
                    });
                }
                Hit::Blank => {
                    self.clear_selection();
                    if e.click_count >= 2 && writable {
                        self.new_card("text", at, w, cx);
                    } else {
                        self.gesture = Some(Gesture::Pan {
                            start: local,
                            center: self.camera.center,
                        });
                    }
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn drag(&mut self, position: Point<Pixels>, shift: bool) {
        let local = self.local(position);
        let p = self.camera.world(local);
        let Some(mut action) = self.gesture.take() else {
            return;
        };
        match &mut action {
            Gesture::Pan { start, center } => {
                self.camera.center = *center - (local - *start) / self.camera.zoom
            }
            Gesture::Box {
                start,
                end,
                original,
            } => {
                *end = p;
                self.selected.clone_from(original);
                self.selected
                    .extend(self.scene.cards.query(Rect::new(*start, p)));
            }
            Gesture::Move { start, delta, .. } => {
                let mut d = p - *start;
                if d.length() * self.camera.zoom < 2. {
                    d = Pt::default();
                }
                if shift {
                    if d.x.abs() >= d.y.abs() {
                        d.y = 0.;
                    } else {
                        d.x = 0.;
                    }
                }
                *delta = d.round();
            }
            Gesture::Resize {
                node,
                start,
                handle,
                rect,
            } => {
                let old = self.scene.nodes[*node].rect;
                *rect = if (p - *start).length() * self.camera.zoom < 2. {
                    old
                } else {
                    old.resized(*handle, p - *start, shift)
                };
            }
            Gesture::Connect {
                node, end, target, ..
            } => {
                *end = p;
                *target = self.target(p, *node);
            }
        }
        self.gesture = Some(action);
    }

    // Start the timer only after a drag reaches an edge. Holding the pointer
    // there continues the gesture with the card, corner or port under it.
    fn pan_during_drag(&mut self, position: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        if self.auto_pan.is_some()
            || matches!(self.gesture, None | Some(Gesture::Pan { .. }))
            || matches!(&self.gesture,Some(Gesture::Move{delta,..}) if *delta==Pt::default())
            || self.camera.edge_step(self.local(position)) == Pt::default()
        {
            return;
        }
        let task = cx.spawn_in(w, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                let active = view.update_in(cx, |b, w, cx| {
                    if b.auto_pan.is_none() || b.gesture.is_none() {
                        return false;
                    }
                    let position = w.mouse_position();
                    let delta = b.camera.edge_step(b.local(position));
                    if delta != Pt::default() {
                        b.camera.center = b.camera.center + delta;
                        b.drag(position, w.modifiers().shift);
                        cx.notify();
                    }
                    true
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        });
        self.auto_pan = Some((self.camera.center, task));
    }

    pub(super) fn motion(&mut self, e: &MouseMoveEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.gesture.is_some() {
            if e.pressed_button.is_none() {
                self.cancel_gesture();
            } else {
                self.drag(e.position, e.modifiers.shift);
                self.pan_during_drag(e.position, w, cx);
            }
            cx.notify();
        } else if !self.hand && !self.space {
            let hit = self.hit(self.world(e.position));
            if self.hover != hit {
                self.hover = hit;
                cx.notify();
            }
        }
    }

    pub(super) fn release(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.preview_drop(None, cx);
        if self.gesture.is_none() {
            return;
        }
        self.drag(e.position, e.modifiers.shift);
        self.auto_pan = None;
        match self.gesture.take() {
            Some(Gesture::Move {
                nodes,
                delta,
                duplicate,
                ..
            }) if delta != Pt::default() => {
                if duplicate {
                    let center = nodes
                        .iter()
                        .map(|&i| self.scene.nodes[i].rect)
                        .reduce(Rect::union)
                        .map(|r| r.center() + delta);
                    self.duplicate(&nodes, center, cx);
                } else {
                    self.move_nodes(nodes, delta, cx);
                }
            }
            Some(Gesture::Resize { node, rect, .. }) if self.scene.nodes[node].rect != rect => {
                self.change(
                    [(Item::Node(node), edits::geometry(rect))],
                    HistoryGroup::Isolated,
                    cx,
                );
            }
            Some(Gesture::Connect {
                original: Some((edge, endpoint, start)),
                end,
                target: Some((card, side)),
                ..
            }) if (end - start).length() * self.camera.zoom >= 2. => {
                let id = &self.scene.nodes[card].id;
                let fields = match endpoint {
                    Endpoint::From => json!({"fromNode":id,"fromSide":side}),
                    Endpoint::To => json!({"toNode":id,"toSide":side}),
                };
                self.change([(Item::Edge(edge), fields)], HistoryGroup::Isolated, cx);
            }
            Some(Gesture::Connect {
                original: None,
                node,
                side,
                target: Some((other, to)),
                ..
            }) => {
                let edge = json!({"id":edits::id(),"fromNode":self.scene.nodes[node].id,"toNode":self.scene.nodes[other].id,
                    "fromSide":side,"toSide":to});
                self.add(Vec::new(), vec![edge.to_string()], false, cx);
            }
            _ => {}
        }
        self.hover = Hit::Blank;
        cx.notify();
    }

    fn move_nodes(&mut self, nodes: HashSet<usize>, delta: Pt, cx: &mut Context<Self>) {
        let changes = nodes
            .into_iter()
            .map(|i| {
                let p = self.scene.nodes[i].rect.min + delta;
                (
                    Item::Node(i),
                    json!({"x":p.x.round() as i64,"y":p.y.round() as i64}),
                )
            })
            .collect::<Vec<_>>();
        self.change(changes, HistoryGroup::Isolated, cx);
    }

    pub(super) fn scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.gesture.is_some() {
            return;
        }
        let delta = e.delta.pixel_delta(px(32.));
        let mut d = pt(zoom::base(delta.x) as f64, zoom::base(delta.y) as f64);
        if e.modifiers.platform || e.modifiers.control || self.space {
            self.camera
                .zoom_at(self.local(e.position), (d.y / 280.).clamp(-1., 1.).exp());
        } else {
            if e.modifiers.shift && d.x == 0. {
                d = pt(d.y, 0.);
            }
            self.camera.center = self.camera.center - d / self.camera.zoom;
        }
        self.hover = Hit::Blank;
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn pinch(&mut self, e: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.gesture.is_some() {
            return;
        }
        self.camera
            .zoom_at(self.local(e.position), 1. + e.delta as f64);
        self.hover = Hit::Blank;
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn zoom(&mut self, change: ZoomChange) {
        let factor = match change {
            ZoomChange::In => 1.25,
            ZoomChange::Out => 0.8,
            ZoomChange::Reset => 1. / self.camera.zoom,
        };
        self.camera.zoom_at(self.camera.size / 2., factor);
        self.hover = Hit::Blank;
    }

    pub(super) fn color(&mut self, value: Option<&str>, cx: &mut Context<Self>) {
        let fields = json!({"color":value});
        let changes = self
            .selected
            .iter()
            .copied()
            .map(Item::Node)
            .chain(self.edge.map(Item::Edge))
            .map(|item| (item, fields.clone()))
            .collect::<Vec<_>>();
        self.change(changes, HistoryGroup::Isolated, cx);
    }

    pub(super) fn direction(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.edge else {
            return;
        };
        let e = &self.scene.edges[i];
        let from = e.from_end.as_deref() == Some("arrow");
        let to = e.to_end.as_deref() != Some("none");
        let (a, b) = match (from, to) {
            (false, true) => ("arrow", "arrow"),
            (true, true) => ("arrow", "none"),
            (true, false) => ("none", "none"),
            (false, false) => ("none", "arrow"),
        };
        self.change(
            [(Item::Edge(i), json!({"fromEnd":a,"toEnd":b}))],
            HistoryGroup::Isolated,
            cx,
        );
    }

    fn duplicate(&mut self, nodes: &HashSet<usize>, at: Option<Pt>, cx: &mut Context<Self>) {
        if nodes.is_empty() || !self.writable(cx) {
            return;
        }
        let json = self.scene.subset(&self.snapshot(cx), nodes);
        if let Ok((cards, wires)) = edits::paste(&json, at) {
            self.add(cards, wires, false, cx);
        }
    }

    pub(super) fn duplicate_selection(&mut self, cx: &mut Context<Self>) {
        self.duplicate(&self.scene.with_contents(&self.selected), None, cx);
    }

    fn paste(&mut self, data: ClipboardItem, at: Pt, plain: bool, cx: &mut Context<Self>) {
        if !self.writable(cx) {
            return;
        }
        let text = data.text();
        if !plain {
            if data.metadata().is_some_and(|m| m == CLIP) {
                if let Some(text) = text
                    && (text.len() as u64) <= media::TEXT_LIMIT
                    && let Ok((cards, edges)) = edits::paste(&text, Some(at))
                {
                    self.add(cards, edges, false, cx);
                }
                return;
            }
            let mut files = Vec::new();
            for entry in data.into_entries() {
                match entry {
                    ClipboardEntry::ExternalPaths(paths) => {
                        files.extend(paths.0.into_iter().map(Import::Path))
                    }
                    ClipboardEntry::Image(img) => files.push(Import::Image(
                        format!("Clipboard.{}", img.format.extension()),
                        img.bytes,
                    )),
                    _ => {}
                }
            }
            if !files.is_empty() {
                cx.emit(Request::Import(files, at));
                return;
            }
        }
        if let Some(text) = text.filter(|s| !s.is_empty()) {
            if text.len() as u64 > media::TEXT_LIMIT {
                self.notice = Some("The clipboard exceeds the 10 MiB board limit.".into());
                cx.notify();
                return;
            }
            let link = !plain && obim_native_editor::surface::web_link(text.trim()).is_some();
            let rect = Rect::centered(at, pt(320., if link { 120. } else { 200. }));
            let node = if link {
                edits::card(rect, "link", json!({"url":text.trim()}))
            } else {
                edits::card(rect, "text", json!({"text":text}))
            };
            self.add(vec![node.to_string()], Vec::new(), false, cx);
        }
    }

    pub(super) fn menu_key(&mut self, key: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        if self.source {
            if key == "cmd-/" {
                self.show_source(false, w, cx);
            } else {
                self.owner.update(cx, |e, cx| e.menu_key(key, w, cx));
            }
            return;
        }
        if let Some(edit) = &self.editing {
            if key == "cmd-enter" {
                self.finish_edit(w, cx);
            } else if key == "cmd-v"
                && edit.property == "text"
                && let Some(data) = cx.read_from_clipboard()
                && data.entries().iter().any(|entry| {
                    matches!(
                        entry,
                        ClipboardEntry::Image(_) | ClipboardEntry::ExternalPaths(_)
                    )
                })
            {
                let at = match edit.item {
                    Item::Node(i) => {
                        let rect = self.rect(i);
                        pt(rect.max.x + 192., rect.center().y)
                    }
                    Item::Edge(_) => self.camera.center,
                };
                self.finish_edit(w, cx);
                self.paste(data, at, false, cx);
            } else {
                edit.field.update(cx, |e, cx| e.menu_key(key, w, cx));
            }
            return;
        }
        if key == "cmd-/" {
            self.show_source(true, w, cx);
            return;
        }
        if !self.ready() || self.revision != Some(self.snapshot(cx).revision) {
            return;
        }
        if key == "cmd-f" {
            self.find(w, cx);
            return;
        }
        if let Some(find) = &self.find {
            match key {
                "cmd-g" => self.reveal_match(1, cx),
                "cmd-shift-g" => self.reveal_match(-1, cx),
                _ => find.field.update(cx, |e, cx| e.menu_key(key, w, cx)),
            }
            return;
        }
        self.cancel_gesture();
        match key {
            "cmd-z" | "cmd-shift-z" | "ctrl-cmd-r" => {
                self.owner.update(cx, |e, cx| e.menu_key(key, w, cx));
                self.sync(w, cx);
            }
            "cmd-a" => {
                self.edge = None;
                self.selected = (0..self.scene.nodes.len()).collect();
            }
            "cmd-d" => self.duplicate_selection(cx),
            "cmd-]" => self.reorder(true, cx),
            "cmd-[" => self.reorder(false, cx),
            "cmd-c" | "cmd-x" if !self.selected.is_empty() => {
                let nodes = self.scene.with_contents(&self.selected);
                let text = self.scene.subset(&self.snapshot(cx), &nodes);
                cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(text, CLIP.into()));
                if key == "cmd-x" && self.writable(cx) {
                    self.selected = nodes;
                    self.delete(cx);
                }
            }
            "cmd-v" | "cmd-shift-v" => {
                if let Some(data) = cx.read_from_clipboard() {
                    self.paste(data, self.camera.center, key == "cmd-shift-v", cx);
                }
            }
            "cmd-k" => self.new_card("link", self.camera.center, w, cx),
            "cmd-enter" => self.activate(w, cx),
            "shift-f10" => self.show_menu(self.bounds.center(), self.camera.center, cx),
            "cmd-shift-i" => cx.emit(Request::Choose(self.camera.center)),
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        if m.control || m.platform || m.alt || self.blocked || !self.ready() {
            return;
        }
        if self.find.is_some() {
            match key {
                "escape" => {
                    self.find = None;
                    self.focus(w, cx);
                    cx.notify();
                }
                "enter" => self.reveal_match(if m.shift { -1 } else { 1 }, cx),
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        if let Some(edit) = &self.editing {
            if key == "escape" || key == "enter" && edit.property != "text" {
                self.finish_edit(w, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.gesture.is_some() && key != "escape" {
            return;
        }
        match key {
            "escape" if self.gesture.is_some() => self.cancel_gesture(),
            "escape" if self.help => self.help = false,
            "escape" => {
                self.deselect();
                self.hand = false;
                self.notice = None;
            }
            "space" | " " => self.space = true,
            "enter" => self.activate(w, cx),
            "backspace" | "delete" => self.delete(cx),
            "left" | "right" | "up" | "down" => {
                let unit = match key {
                    "left" => pt(-1., 0.),
                    "right" => pt(1., 0.),
                    "up" => pt(0., -1.),
                    _ => pt(0., 1.),
                };
                if self.selected.is_empty() {
                    self.camera.center = self.camera.center + unit * (64. / self.camera.zoom);
                } else {
                    self.move_nodes(
                        self.scene.with_contents(&self.selected),
                        unit * (if m.shift { 10. } else { 1. }),
                        cx,
                    );
                }
            }
            "tab" if !self.scene.nodes.is_empty() => {
                let n = self.scene.nodes.len();
                let next = match self.selected.iter().max() {
                    Some(i) if m.shift => (*i + n - 1) % n,
                    Some(i) => (*i + 1) % n,
                    None if m.shift => n - 1,
                    _ => 0,
                };
                self.clear_selection();
                self.selected.insert(next);
                if !self
                    .camera
                    .visible()
                    .contains(self.scene.nodes[next].rect.center())
                {
                    self.fit(true);
                }
            }
            "1" | "!" if m.shift => self.fit(false),
            "2" | "@" if m.shift && (!self.selected.is_empty() || self.edge.is_some()) => {
                self.fit(true)
            }
            "f" => self.fit(!self.selected.is_empty() || self.edge.is_some()),
            "0" => self.zoom(ZoomChange::Reset),
            "+" | "=" => self.zoom(ZoomChange::In),
            "-" => self.zoom(ZoomChange::Out),
            "t" if !e.is_held => self.new_card("text", self.camera.center, w, cx),
            "g" if !e.is_held => self.new_card("group", self.camera.center, w, cx),
            "l" if !e.is_held => self.new_card("link", self.camera.center, w, cx),
            "e" if !e.is_held => self.edit_selection(w, cx),
            "h" if !e.is_held => self.hand = !self.hand,
            "?" | "/" => self.help = !self.help,
            _ => return,
        }
        cx.notify();
        cx.stop_propagation();
    }
}
