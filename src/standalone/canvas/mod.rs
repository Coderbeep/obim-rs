//! JSON Canvas is a view of the existing document session. Each pane has
//! an independent camera, selection and transient gesture. The file, dirty
//! state, undo history, watcher, recovery and autosave stay with the host.
mod assets;
pub(in crate::standalone) mod drawing;
mod edits;
mod find;
pub(in crate::standalone) use edits::repair;
#[cfg(feature = "markdown-check")]
pub(in crate::standalone) mod check;
mod geometry;
mod host;
mod input;
mod model;
mod paint;
#[cfg(test)]
mod tests;
mod text;
mod view;

use super::*;
use assets::{Cache, Key, Scope};
use geometry::*;
use input::{Endpoint, Gesture, Hit};
use model::{Content, Item, Node, Scene};
use obim_native_editor::{Edit, GroupId, HistoryGroup, Revision, Snapshot};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use ui::Palette;

pub(super) const EMPTY: &str = "{\n  \"nodes\": [],\n  \"edges\": []\n}\n";

pub(super) fn valid(text: &str) -> bool {
    Scene::parse(text).is_ok()
}

#[derive(Default)]
pub(super) struct Views {
    panes: HashMap<EntityId, Entity<Board>>,
    restored: HashMap<EntityId, Viewport>,
}

/// Per-tab camera state belongs in the local workspace journal. Keep it
/// outside the portable board, including when two panes share a draft.
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Clone, Copy, Debug)]
pub(in crate::standalone) struct Viewport {
    x: f64,
    y: f64,
    zoom: f64,
}

impl From<Camera> for Viewport {
    fn from(c: Camera) -> Self {
        Self {
            x: c.center.x,
            y: c.center.y,
            zoom: c.zoom,
        }
    }
}

impl Views {
    pub(in crate::standalone) fn position(&self, id: EntityId, cx: &App) -> Option<Viewport> {
        self.panes
            .get(&id)
            .and_then(|b| b.read(cx).position)
            .or_else(|| self.restored.get(&id).copied())
    }

    pub(in crate::standalone) fn restore(&mut self, id: EntityId, position: Option<Viewport>) {
        if let Some(position) = position
            && (0.001..=5.).contains(&position.zoom)
            && position.x.abs() <= 1e12
            && position.y.abs() <= 1e12
        {
            self.restored.insert(id, position);
        }
    }
}

struct Editing {
    item: Item,
    property: &'static str,
    field: Entity<PlainTextEditor>,
    _subscription: Subscription,
}

struct Board {
    owner: Entity<PlainTextEditor>,
    palette: Palette,
    scope: Scope,
    assets: Cache,
    scene: Scene,
    revision: Option<Revision>,
    parse: Option<Task<()>>,
    load_error: Option<String>,
    source: bool,
    notice: Option<String>,
    camera: Camera,
    position: Option<Viewport>,
    initial_fit: bool,
    bounds: Bounds<Pixels>,
    selected: HashSet<usize>,
    edge: Option<usize>,
    labels: HashMap<usize, Rect>,
    hover: Hit,
    gesture: Option<Gesture>,
    auto_pan: Option<(Pt, Task<()>)>,
    drop_at: Option<Pt>,
    space: bool,
    editing: Option<Editing>,
    find: Option<find::Find>,
    blocked: bool,
    hand: bool,
    help: bool,
    menu: Option<ui::context_menu::ContextMenu<view::Action>>,
}

impl Board {
    fn new(
        owner: Entity<PlainTextEditor>,
        scope: Scope,
        palette: Palette,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release_in(w, |board, w, _| board.assets.clear(w))
            .detach();
        cx.on_blur(&owner.focus_handle(cx), w, |board, _, cx| {
            board.cancel_gesture();
            board.space = false;
            board.help = false;
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(w, |board, w, cx| {
            if !w.is_window_active() {
                board.cancel_gesture();
                board.space = false;
                cx.notify();
            }
        })
        .detach();
        Self {
            owner,
            scope,
            palette,
            assets: Cache::default(),
            scene: Scene::default(),
            revision: None,
            parse: None,
            load_error: None,
            source: false,
            notice: None,
            camera: Camera::default(),
            position: None,
            initial_fit: true,
            bounds: Bounds::default(),
            selected: HashSet::new(),
            edge: None,
            labels: HashMap::new(),
            hover: Hit::Blank,
            gesture: None,
            auto_pan: None,
            drop_at: None,
            space: false,
            editing: None,
            find: None,
            blocked: false,
            hand: false,
            help: false,
            menu: None,
        }
    }

    fn snapshot(&self, cx: &App) -> Snapshot {
        self.owner.read(cx).input.session.snapshot()
    }

    fn ready(&self) -> bool {
        !self.source && self.revision.is_some() && self.parse.is_none() && self.load_error.is_none()
    }

    fn writable(&self, cx: &App) -> bool {
        self.ready()
            && !self.blocked
            && !self.owner.read(cx).input.session.is_read_only()
            && self.revision == Some(self.snapshot(cx).revision)
    }

    fn focus(&self, w: &mut Window, cx: &mut App) {
        w.focus(&self.owner.focus_handle(cx), cx);
    }

    fn clear_selection(&mut self) {
        self.selected.clear();
        self.edge = None;
    }

    fn deselect(&mut self) {
        self.drop_at = None;
        self.find = None;
        self.menu = None;
        self.cancel_gesture();
        self.clear_selection();
    }

    fn fit(&mut self, selected: bool) {
        let bounds = if selected {
            self.selection_bounds()
                .or_else(|| self.edge.and_then(|i| self.curve(i)).map(|c| c.bounds()))
        } else {
            self.scene.cards.bounds()
        };
        self.camera.fit(bounds, false);
        self.hover = Hit::Blank;
    }

    fn selection_bounds(&self) -> Option<Rect> {
        self.selected
            .iter()
            .map(|&i| self.scene.nodes[i].rect)
            .reduce(Rect::union)
    }

    fn sync(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.source {
            return;
        }
        let snapshot = self.snapshot(cx);
        if Some(snapshot.revision) == self.revision {
            return;
        }
        self.finish_edit(w, cx);
        self.deselect();
        self.parse = None;
        self.revision = Some(snapshot.revision);
        if snapshot.len_bytes() as u64 > media::TEXT_LIMIT {
            self.receive(Err(
                "This board is larger than the editor’s 10 MiB limit.".into()
            ));
        } else if snapshot.len_bytes() > 128 * 1024 {
            self.scene = Scene::default();
            self.load_error = None;
            let revision = snapshot.revision;
            let load = cx
                .background_executor()
                .spawn(async move { Scene::parse(&snapshot.text().to_string()) });
            self.parse = Some(cx.spawn(async move |entity, cx| {
                let result = load.await;
                let _ = entity.update(cx, |board, cx| {
                    if board.revision == Some(revision) && board.snapshot(cx).revision == revision {
                        board.parse = None;
                        board.receive(result);
                        cx.notify();
                    }
                });
            }));
        } else {
            self.receive(Scene::parse(&snapshot.text().to_string()));
        }
    }

    fn receive(&mut self, result: Result<Scene, String>) {
        match result {
            Ok(scene) => {
                self.scene = scene;
                self.load_error = None;
                if self.initial_fit && self.camera.size.x > 0. {
                    self.camera.fit(self.scene.cards.bounds(), true);
                    self.initial_fit = false;
                }
            }
            Err(error) => {
                self.scene = Scene::default();
                self.load_error = Some(error);
            }
        }
    }

    fn commit(&mut self, edits: Vec<Edit>, group: HistoryGroup, cx: &mut Context<Self>) -> bool {
        if edits.is_empty() || !self.writable(cx) {
            return false;
        }
        let snapshot = self.snapshot(cx);
        let mut size = snapshot.len_bytes() as i64;
        for edit in &edits {
            size += edit.insert.len() as i64 - (edit.range.end.0 - edit.range.start.0) as i64;
        }
        if size > media::TEXT_LIMIT as i64 {
            self.notice = Some("The change would exceed the 10 MiB board limit.".into());
            cx.notify();
            return false;
        }
        let result = self.owner.update(cx, |e, cx| {
            e.apply_host_batch(snapshot.revision, edits, group, cx)?;
            Ok::<_, obim_native_editor::EditorError>(e.input.session.snapshot().revision)
        });
        cx.notify();
        match result {
            Ok(revision) => {
                self.revision = Some(revision);
                self.notice = None;
                true
            }
            Err(error) => {
                self.notice = Some(format!("Couldn’t apply change. {error}"));
                false
            }
        }
    }

    fn change(
        &mut self,
        updates: impl IntoIterator<Item = (Item, Value)>,
        group: HistoryGroup,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.writable(cx) {
            return false;
        }
        let mut patch = match self.scene.patch(&self.snapshot(cx), updates) {
            Ok(patch) => patch,
            Err(error) => {
                self.notice = Some(error);
                cx.notify();
                return false;
            }
        };
        let edits = std::mem::take(&mut patch.edits);
        if !self.commit(edits, group, cx) {
            return false;
        }
        patch.update(&mut self.scene);
        true
    }

    fn add(
        &mut self,
        nodes: Vec<String>,
        edges: Vec<String>,
        behind: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let start = if behind { 0 } else { self.scene.nodes.len() };
        let extra = match self.scene.additions(&nodes, &edges) {
            Ok(extra) => extra,
            Err(error) => {
                self.notice = Some(error);
                cx.notify();
                return false;
            }
        };
        let edits = self
            .scene
            .insert(self.snapshot(cx).len_bytes(), &nodes, &edges, behind);
        if !self.commit(edits, HistoryGroup::Isolated, cx) {
            return false;
        }
        self.deselect();
        if !self.scene.integrate(extra, behind) {
            self.receive(Scene::parse(&self.snapshot(cx).text().to_string()));
            if !self.ready() {
                return false;
            }
        }
        self.selected.extend(start..start + nodes.len());
        if nodes.is_empty() && !edges.is_empty() {
            self.edge = self.scene.edges.len().checked_sub(1);
        }
        true
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        if !self.writable(cx) || self.selected.is_empty() && self.edge.is_none() {
            return;
        }
        let edits = self.scene.remove(&self.selected, self.edge);
        let cuts = edits
            .iter()
            .map(|e| e.range.start.0..e.range.end.0)
            .collect::<Vec<_>>();
        if self.commit(edits, HistoryGroup::Isolated, cx) {
            self.deselect();
            self.scene.prune(&cuts);
        }
    }

    fn reorder(&mut self, front: bool, cx: &mut Context<Self>) {
        if !self.writable(cx) {
            return;
        }
        let Some((edit, order)) = self
            .scene
            .reorder(&self.snapshot(cx), &self.selected, front)
        else {
            return;
        };
        let selected = self
            .selected
            .iter()
            .map(|&i| self.scene.nodes[i].id.clone())
            .collect::<Vec<_>>();
        if self.commit(vec![edit], HistoryGroup::Isolated, cx) {
            self.deselect();
            self.scene.restack(order);
            self.selected.extend(
                selected
                    .iter()
                    .filter_map(|id| self.scene.ids.get(id).copied()),
            );
        }
    }

    fn new_card(&mut self, kind: &str, at: Pt, w: &mut Window, cx: &mut Context<Self>) {
        self.finish_edit(w, cx);
        let (rect, data) = match kind {
            "group" => (
                self.selection_bounds()
                    .map(|r| Rect::new(r.min - pt(28., 62.), r.max + pt(28., 28.)))
                    .unwrap_or_else(|| Rect::centered(at, pt(480., 320.))),
                json!({"label":"Group","color":"5"}),
            ),
            "link" => (Rect::centered(at, pt(320., 120.)), json!({"url":""})),
            _ => (Rect::centered(at, pt(300., 180.)), json!({"text":""})),
        };
        if self.add(
            vec![edits::card(rect, kind, data).to_string()],
            Vec::new(),
            kind == "group",
            cx,
        ) {
            self.edit_selection(w, cx);
        }
    }

    fn add_files(&mut self, paths: &[PathBuf], at: Pt, cx: &mut Context<Self>) {
        let mut cards = Vec::new();
        let columns = (paths.len() as f64).sqrt().ceil().max(1.) as usize;
        for (i, path) in paths.iter().enumerate() {
            if !assets::allowed(path) {
                continue;
            }
            let center = at + pt((i % columns) as f64 * 360., (i / columns) as f64 * 280.);
            let rect = Rect::centered(center, pt(328., 244.));
            cards.push(edits::card(rect, "file", json!({"file":path})).to_string());
        }
        if !cards.is_empty() {
            self.add(cards, Vec::new(), false, cx);
        }
    }

    fn primary(&self) -> Option<Item> {
        if self.selected.len() == 1 {
            self.selected.iter().next().copied().map(Item::Node)
        } else {
            self.edge.map(Item::Edge)
        }
    }

    fn activate(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(Item::Node(i)) = self.primary() {
            let node = &self.scene.nodes[i];
            match &node.content {
                Content::File { .. } => {
                    let key = Key::of(node).unwrap();
                    if assets::allowed(&key.path) {
                        cx.emit(Request::Open(key));
                    } else {
                        self.notice = Some("Only workspace files can be opened.".into());
                    }
                    return;
                }
                Content::Link(url) => {
                    if let Some(link) = obim_native_editor::surface::web_link(url) {
                        cx.open_url(link.as_str());
                        return;
                    }
                }
                _ => {}
            }
        }
        self.edit_selection(w, cx);
    }

    fn edit_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.writable(cx) || self.editing.is_some() {
            return;
        }
        let Some(item) = self.primary() else {
            return;
        };
        let (property, value) = match item {
            Item::Node(i) => {
                let Some(editable) = self.scene.nodes[i].editable() else {
                    return;
                };
                editable
            }
            Item::Edge(i) => (
                "label",
                self.scene.edges[i].label.as_deref().unwrap_or_default(),
            ),
        };
        let dark = Some(self.palette.dark());
        let field = cx.new(|cx| {
            if property == "text" {
                let mut editor = PlainTextEditor::markdown(
                    Session::new("canvas-text".into(), value),
                    None,
                    w,
                    cx,
                );
                editor.set_dark_mode(dark, cx);
                editor.set_host_handles_escape(true);
                editor.set_host_handles_files(true);
                let _ = editor.input.select(value.len(), false);
                editor
            } else {
                let (name, hint) = if property == "url" {
                    ("Link address", "https://")
                } else {
                    ("Label", "Label")
                };
                PlainTextEditor::single_line(value, name, hint, dark, w, cx)
            }
        });
        let mut last = field.read(cx).input.session.snapshot().revision;
        let subscription = cx.observe_in(&field, w, move |board, field, w, cx| {
            if board
                .editing
                .as_ref()
                .is_none_or(|edit| edit.field != field)
            {
                return;
            }
            let revision = field.read(cx).input.session.snapshot().revision;
            if revision != last {
                last = revision;
                let next = field.read(cx).input.text();
                let group = HistoryGroup::Continue(GroupId(field.entity_id().as_u64()));
                board.change([(item, json!({(property):next}))], group, cx);
            }
            if !field.read(cx).has_focus(w) && !field.read(cx).context_menu_open(cx) {
                board.finish_edit(w, cx);
            }
        });
        self.editing = Some(Editing {
            item,
            property,
            field: field.clone(),
            _subscription: subscription,
        });
        w.focus(&field.focus_handle(cx), cx);
        cx.notify();
    }

    fn finish_edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.editing.take() else {
            return;
        };
        self.owner
            .update(cx, |e, _| e.input.session.close_history_group());
        if edit.field.read(cx).has_focus(w) {
            self.focus(w, cx);
        }
        cx.notify();
    }
}

enum Request {
    ViewChanged,
    Open(Key),
    Import(Vec<host::Import>, Pt),
    Choose(Pt),
}
impl EventEmitter<Request> for Board {}
