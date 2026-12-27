//! Only a drop on Files can start an explorer mutation. A pane can open
//! the resource or insert references without moving or copying files.
use super::tabs::FileDrop;
use super::*;
use crate::standalone::explorer::{
    directory::{self, Destination},
    search::can_move,
};
use obim_native_editor::surface::{EditorMode, PlainTextEditor};
use std::{
    cell::OnceCell,
    time::{Duration, Instant},
};

pub(super) struct FilesDrag {
    root: Arc<Folder>,
    editor: WeakEntity<PlainTextEditor>,
    source: Item,
    selection: OnceCell<DragSelection>,
}

impl FilesDrag {
    pub(super) fn single_resource(&self) -> bool {
        self.source.kind.opens()
            && self.selection.get().is_some_and(|s| {
                s.links.len() == 1
                    && s.moving.as_deref().is_none_or(
                        |items| matches!(items, [item] if item.path == self.source.path),
                    )
            })
    }
}

struct DragSelection {
    // Moves include each selected subtree once. The editor links every
    // explicitly selected file, even when its parent is also selected.
    moving: Option<Arc<[Item]>>,
    links: Vec<Item>,
}

struct Preview {
    offset: Point<Pixels>,
    label: String,
    palette: Palette,
    owner: WeakEntity<AppView>,
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let (linking, target) = self
            .owner
            .upgrade()
            .map(|app| {
                let app = app.read(cx);
                let link = app
                    .tabs
                    .panes
                    .iter()
                    .any(|p| app.tab_editor(p.active).read(cx).hovering_files());
                (link, app.explorer.pane_drop)
            })
            .unwrap_or_default();
        div()
            .relative()
            .left(self.offset.x + px(12.))
            .top(self.offset.y + px(10.))
            .flex()
            .items_center()
            .h(px(30.))
            .max_w(px(280.))
            .px(px(11.))
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .font_family(metrics::FONT)
            .text_size(px(metrics::BODY))
            .shadow_md()
            .when(linking, |el| {
                el.gap(px(7.)).child(mask(icons::LINK, p.accent))
            })
            .child(div().min_w_0().truncate().child(match target {
                Some(FileDrop::Split(_)) => format!("Split into a new pane, {}", self.label),
                Some(FileDrop::Open(_)) => format!("Open in this pane, {}", self.label),
                None => self.label.clone(),
            }))
    }
}

struct DropSite {
    highlight: PathBuf,
    target: Destination,
}

enum DragInput {
    Move(Arc<[Item]>),
    Copy { notes_only: bool },
}

impl DragInput {
    fn accepts(&self, parent: &Path) -> bool {
        match self {
            Self::Move(items) => can_move(items, parent),
            Self::Copy { .. } => true,
        }
    }

    fn notes_only(&self) -> bool {
        match self {
            Self::Move(items) => items.iter().all(|i| i.kind == Kind::Note),
            Self::Copy { notes_only } => *notes_only,
        }
    }

    fn external(files: &ExternalPaths) -> Self {
        Self::Copy {
            notes_only: files.0.iter().all(|path| Kind::file(path) == Kind::Note),
        }
    }
}

pub(in crate::standalone::explorer) struct DragState {
    input: Arc<DragInput>,
    pub(super) highlight: Option<PathBuf>,
    since: Instant,
}

impl Explorer {
    pub(super) fn moving_rows(&self) -> bool {
        self.drag
            .as_ref()
            .is_some_and(|d| matches!(&*d.input, DragInput::Move(_)))
    }

    fn site(&self, input: &DragInput, position: Point<Pixels>, header: bool) -> Option<DropSite> {
        let scroll = self.scroll.0.borrow();
        let bounds = scroll.base_handle.bounds();
        let folder = self.folder.as_ref()?;
        let root = || {
            input.accepts(Path::new("")).then(|| DropSite {
                highlight: PathBuf::new(),
                target: Destination::Into {
                    parent: PathBuf::new(),
                    inode: Some(folder.inode()),
                },
            })
        };
        if header {
            return root();
        }
        if !bounds.contains(&position) {
            return None;
        }
        let y = position.y - bounds.top() - scroll.base_handle.offset().y;
        let index = (zoom::base(y) / ROW).floor() as usize;
        let Some(row) = self.tree.rows.get(index) else {
            return root();
        };
        let path = match row {
            Row::Entry(item, _) if matches!(item.kind, Kind::Pdf | Kind::PdfNotes) => {
                if !input.notes_only() {
                    return None;
                }
                if item.kind == Kind::PdfNotes && !input.accepts(&item.path) {
                    return None;
                }
                return Some(DropSite {
                    highlight: item.path.to_path_buf(),
                    target: Destination::Attach(item.clone()),
                });
            }
            Row::Entry(item, _) if item.kind == Kind::Folder => item.path.as_ref(),
            Row::Entry(item, _) => item.path.parent()?,
            Row::Hint { dir, .. } => dir.as_path(),
            Row::Name(_) => return None,
        };
        if path.as_os_str().is_empty() {
            return root();
        }
        if !input.accepts(path) {
            return None;
        }
        let parent = self.tree.rows.get(self.tree.position(path)?)?.item()?;
        let target = if parent.kind == Kind::PdfNotes {
            if !input.notes_only() {
                return None;
            }
            Destination::Attach(parent.clone())
        } else {
            Destination::Into {
                parent: path.to_owned(),
                inode: parent.inode,
            }
        };
        Some(DropSite {
            highlight: path.into(),
            target,
        })
    }

    pub(super) fn drop_highlight(&self, path: &Path) -> bool {
        self.drag.as_ref().and_then(|d| d.highlight.as_deref()) == Some(path)
    }
}

impl AppView {
    pub(super) fn draggable(
        &self,
        row: Stateful<Div>,
        item: &Item,
        from_tree: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let panel = &self.explorer;
        let Some(root) = panel.folder.clone() else {
            return row;
        };
        let app = cx.entity();
        let payload = FilesDrag {
            root,
            editor: self.editor.downgrade(),
            source: item.clone(),
            selection: OnceCell::new(),
        };
        row.on_drag(payload, move |drag, offset, w, cx| {
            let count = app.update(cx, |app, cx| app.start_drag(drag, from_tree, w, cx));
            let label = if count > 1 {
                format!("{count} items")
            } else {
                drag.source.label()
            };
            cx.new(|_| Preview {
                offset,
                label,
                palette: p,
                owner: app.downgrade(),
            })
        })
    }

    fn start_drag(
        &mut self,
        drag: &FilesDrag,
        from_tree: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        if self.busy || self.explorer.opening.is_some() {
            return 0;
        }
        self.cancel_creation(w, cx);
        let panel = &mut self.explorer;
        panel.cancel_open();
        panel.keyboard = false;
        panel.reveal = None;
        w.focus(&panel.focus, cx);
        // A bookmark or Recent entry is a shortcut. It can insert a link,
        // but must never pick up the tree selection or move the original.
        let group = if from_tree {
            if !panel.tree.selected.contains(&drag.source.path) {
                panel.tree.select(drag.source.path.clone(), false, false);
            } else {
                panel.tree.focus = Some(drag.source.path.clone());
            }
            panel.tree.group(&drag.source)
        } else {
            vec![drag.source.clone()]
        };
        self.explorer.pane_drop = None;
        let count = group.len();
        let moving = from_tree.then(|| Arc::<[Item]>::from(directory::roots(&group)));
        let links = group
            .into_iter()
            .filter(|item| item.kind != Kind::Folder)
            .take(PlainTextEditor::MAX_FILE_DROP + 1)
            .collect();
        if let Some(items) = &moving {
            self.track_drag(DragInput::Move(items.clone()), w, cx);
        }
        let _ = drag.selection.set(DragSelection { moving, links });
        count
    }

    fn track_drag(&mut self, input: DragInput, w: &mut Window, cx: &mut Context<Self>) {
        let input = Arc::new(input);
        self.explorer.drag = Some(DragState {
            input: input.clone(),
            highlight: None,
            since: cx.background_executor().now(),
        });
        self.drag_hover(w.mouse_position(), false, cx);
        // Keep scrolling and delayed expansion active even when the pointer
        // is held still. Release outside the tree cancels via GPUI's drag state.
        cx.spawn_in(w, async move |app, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                let active = app.update_in(cx, |app, w, cx| {
                    let Some(state) = &app.explorer.drag else {
                        return false;
                    };
                    if !Arc::ptr_eq(&state.input, &input) {
                        return false;
                    }
                    if !cx.has_active_drag() {
                        app.explorer.drag = None;
                        cx.notify();
                        return false;
                    }
                    app.drag_hover(w.mouse_position(), true, cx);
                    true
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn drag_hover(&mut self, pos: Point<Pixels>, tick: bool, cx: &mut Context<Self>) {
        let panel = &mut self.explorer;
        let Some(drag) = panel.drag.as_ref() else {
            return;
        };
        let (bounds, scrolled) = {
            let scroll = panel.scroll.0.borrow();
            let handle = &scroll.base_handle;
            let bounds = handle.bounds();
            let mut scrolled = false;
            if tick && bounds.contains(&pos) {
                let delta = if pos.y < bounds.top() + px(20.) {
                    px(10.)
                } else if pos.y > bounds.bottom() - px(20.) {
                    px(-10.)
                } else {
                    px(0.)
                };
                let old = handle.offset();
                let next = (old.y + delta).clamp(-handle.max_offset().y, px(0.));
                if next != old.y {
                    handle.set_offset(point(old.x, next));
                    scrolled = true;
                }
            }
            (bounds, scrolled)
        };
        let header = pos.x >= bounds.left()
            && pos.x <= bounds.right()
            && pos.y < bounds.top()
            && pos.y >= bounds.top() - px(HEADING);
        let site = panel
            .site(&drag.input, pos, header)
            .map(|site| site.highlight);
        let drag = panel.drag.as_mut().unwrap();
        if drag.highlight != site || scrolled {
            drag.highlight = site;
            drag.since = cx.background_executor().now();
            cx.notify();
        } else if let Some(path) = &site
            && !path.as_os_str().is_empty()
            && cx
                .background_executor()
                .now()
                .saturating_duration_since(drag.since)
                >= Duration::from_millis(500)
            && !panel.tree.expanded.contains(path)
            && panel
                .tree
                .position(path)
                .and_then(|i| panel.tree.rows[i].item())
                .is_some_and(|item| item.kind.branch())
        {
            panel.tree.expanded.insert(path.clone());
            panel.remember_session();
            self.project(cx);
        }
    }

    pub(super) fn move_drag(
        &mut self,
        event: &DragMoveEvent<FilesDrag>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag_hover(event.event.position, false, cx);
    }

    fn editor_files<'a>(&self, drag: &'a FilesDrag) -> Option<&'a [Item]> {
        let items = &drag.selection.get()?.links;
        if self.busy
            || self.explorer.opening.is_some()
            || self.explorer.is_mutating()
            || self.editor.entity_id() != drag.editor.entity_id()
            || !Arc::ptr_eq(self.explorer.folder.as_ref()?, &drag.root)
            || items.is_empty()
        {
            return None;
        }
        Some(items)
    }

    pub(in crate::standalone::explorer) fn leave_editor_drops(&mut self, cx: &mut Context<Self>) {
        self.explorer.pane_drop = None;
        for pane in &self.tabs.panes {
            self.canvas_drop_preview(pane.active, None, cx);
            self.tab_editor(pane.active)
                .update(cx, |editor, cx| editor.leave_drop(cx));
        }
    }

    fn opens_file_on_drop(&self, owner: EntityId, cx: &App) -> bool {
        let editor = self.tab_editor(owner).read(cx);
        !self.tab_file(owner).is_text()
            || editor.mode() == EditorMode::PlainText
            || editor.input.session.is_read_only()
    }

    // Both gestures use the same resting boundaries. The centre of an
    // editable note belongs to its link handler. Viewers, JSON and plain
    // text have no Markdown drop extension, so they open a new tab instead.
    fn file_target(
        &self,
        drag: &FilesDrag,
        pos: Point<Pixels>,
        w: &Window,
        cx: &App,
    ) -> Option<FileDrop> {
        if self.tasks.shown || !drag.single_resource() || self.editor_files(drag).is_none() {
            return None;
        }
        // GPUI sends motion to every pane, even those under a floating
        // sidebar. Keep the uncovered part of the editor available.
        let layout = self.panes(w);
        let from_files = self.distance_to_files_edge(pos.x, w);
        if (layout.compact && self.explorer.visible(w))
            || (self.chrome.edge() == Some(Edge::Files) && from_files < self.focus_files_width(w))
            || (layout.overlay
                && (!self.chrome.focused() || self.chrome.edge() == Some(Edge::Inspector))
                && zoom::base(w.viewport_size().width) - from_files < layout.inspector)
        {
            return None;
        }
        if let Some(column) = self.tabs.body_at(pos)
            && self.tab_file(self.pane_content(column)).is_canvas()
        {
            // The whole whiteboard, including its edges, is a placement
            // target. A toolbar drop can still open the resource as a tab.
            return None;
        }
        if !self.chrome.single()
            && self.tabs.can_split()
            && let Some(at) = self.tabs.boundary(pos)
        {
            return Some(FileDrop::Split(at));
        }
        let owner = self.pane_content(self.tabs.body_at(pos)?);
        self.opens_file_on_drop(owner, cx)
            .then_some(FileDrop::Open(owner))
    }

    pub(super) fn pane_file_drop(
        &mut self,
        drag: &FilesDrag,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = self.file_target(drag, w.mouse_position(), w, cx) else {
            return false;
        };
        self.open_dropped_resource(target, drag, w, cx);
        true
    }

    pub(super) fn preview_editor_drop(
        &mut self,
        owner: EntityId,
        event: &DragMoveEvent<FilesDrag>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = event.event.position;
        let over = event.bounds.contains(&position);
        let drag = event.drag(cx);
        let from_tree = drag.selection.get().is_some_and(|s| s.moving.is_some());
        let target = self.file_target(drag, position, w, cx);
        let linkable = target.is_none()
            && over
            && self
                .editor_files(drag)
                .is_some_and(|files| files.len() <= PlainTextEditor::MAX_FILE_DROP)
            && self.tab_file(owner).accepts_workspace_links(&drag.root);
        let valid = linkable && !self.opens_file_on_drop(owner, cx);
        if self.explorer.pane_drop != target {
            self.explorer.pane_drop = target;
            cx.notify();
        }
        let canvas = linkable && self.accepts_canvas_drop(owner, position, cx);
        self.canvas_drop_preview(owner, canvas.then_some(position), cx);
        let accepted = canvas
            || self.tab_editor(owner).clone().update(cx, |e, cx| {
                e.preview_file_drop(valid.then_some(position), w, cx)
            });
        if !over && target.is_none() && self.tabs.panes.len() > 1 {
            return;
        }
        let cursor = if target.is_some() {
            CursorStyle::DragCopy
        } else if accepted {
            CursorStyle::DragLink
        } else if over || !from_tree {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::ClosedHand
        };
        cx.set_active_drag_cursor_style(cursor, w);
    }

    // The toolbar always accepts a single file as a fresh tab, including
    // directly above a split zone.
    pub(super) fn toolbar_drop(
        &mut self,
        owner: EntityId,
        drag: &FilesDrag,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dropped_resource(FileDrop::Open(owner), drag, w, cx);
    }

    fn open_dropped_resource(
        &mut self,
        target: FileDrop,
        drag: &FilesDrag,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.explorer.drag = None;
        self.leave_editor_drops(cx);
        cx.notify();
        if !self.can_change_tab(cx) || !drag.single_resource() || self.editor_files(drag).is_none()
        {
            return;
        }
        // A live sibling bypasses the asynchronous file read. Check the
        // source before changing focus or forking even that existing draft.
        if !drag.root.can_reveal(&drag.source) {
            Self::error(
                "Couldn’t open the file",
                "The dragged file has changed. Refresh Files and try again.",
                w,
                cx,
            );
            self.refresh_files(w, cx);
            return;
        }
        match target {
            FileDrop::Split(at) => self.open_note_in_pane(&drag.source, at, w, cx),
            FileDrop::Open(owner) => {
                if self.tabs.position(owner).is_none() {
                    return;
                }
                if owner != self.editor.entity_id() {
                    self.select_tab(owner, true, w, cx)
                }
                let note = &drag.source;
                self.open_another_tab(note.physical(), true, note.inode, w, cx);
            }
        }
    }

    pub(super) fn editor_drop(
        &mut self,
        owner: EntityId,
        drag: &FilesDrag,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pane_file_drop(drag, w, cx) {
            return;
        }
        self.explorer.drag = None;
        self.leave_editor_drops(cx);
        cx.notify();
        let Some(items) = self.editor_files(drag) else {
            return;
        };
        let canvas = self.accepts_canvas_drop(owner, w.mouse_position(), cx);
        if (!canvas && self.opens_file_on_drop(owner, cx))
            || self.tabs.body_at(w.mouse_position()).is_none()
        {
            return;
        }
        if owner != self.editor.entity_id() {
            self.select_tab(owner, true, w, cx)
        }
        if !self.file.accepts_workspace_links(&drag.root) {
            Self::error(
                "Couldn’t insert link",
                "Save this note in the open folder to link its files.",
                w,
                cx,
            );
            return;
        }
        if items.len() > PlainTextEditor::MAX_FILE_DROP {
            Self::error(
                "Couldn’t insert links",
                &format!(
                    "Drop up to {} files at a time.",
                    PlainTextEditor::MAX_FILE_DROP
                ),
                w,
                cx,
            );
            return;
        }
        let mut paths = Vec::with_capacity(items.len());
        for item in items {
            if !drag.root.can_reveal(item) {
                Self::error(
                    "Couldn’t insert link",
                    "A dragged file has changed. Refresh Files and try again.",
                    w,
                    cx,
                );
                self.refresh_files(w, cx);
                return;
            }
            paths.push(item.physical());
        }
        if canvas {
            self.drop_canvas_links(paths, w, cx);
            return;
        }
        self.editor.update(cx, |editor, cx| {
            editor.drop_file_links(&drag.root.path, &paths, w, cx);
        });
    }

    pub(super) fn drop_files(
        &mut self,
        drag: &FilesDrag,
        header: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.explorer.drag = None;
        cx.notify();
        let Some(items) = drag.selection.get().and_then(|s| s.moving.as_ref()) else {
            return;
        };
        if !self
            .explorer
            .folder
            .as_ref()
            .is_some_and(|root| Arc::ptr_eq(root, &drag.root))
        {
            return;
        }
        if let Some(site) =
            self.explorer
                .site(&DragInput::Move(items.clone()), w.mouse_position(), header)
        {
            self.relocate(items.to_vec(), site.target, w, cx);
        }
    }

    pub(super) fn external_drag(
        &mut self,
        event: &DragMoveEvent<ExternalPaths>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() || self.explorer.creation.is_some() {
            return;
        }
        let pos = event.event.position;
        if self.explorer.drag.is_none() && event.bounds.contains(&pos) {
            self.track_drag(DragInput::external(event.drag(cx)), w, cx);
        } else {
            self.drag_hover(pos, false, cx);
        }
    }

    pub(super) fn drop_external(
        &mut self,
        files: &ExternalPaths,
        header: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.explorer.drag = None;
        cx.notify();
        if files.0.is_empty() || self.busy || self.explorer.creation.is_some() {
            return;
        }
        let input = DragInput::external(files);
        if let Some(site) = self.explorer.site(&input, w.mouse_position(), header) {
            self.explorer.expand_files();
            self.copy_files(
                directory::Transfer::External(files.0.iter().cloned().collect()),
                site.target,
                w,
                cx,
            );
        }
    }
}
