//! Canvas presentation is attached to the same tab entity as the source.
//! A view emits explicit requests to the workspace for navigation and
//! imports. Pan, zoom, hover and drag redraw only the board entity.
use super::*;
use std::io;

#[derive(Clone)]
pub(super) enum Import {
    Path(PathBuf),
    Image(String, Vec<u8>),
}

impl AppView {
    pub(in crate::standalone) fn prepare_canvases(
        &mut self,
        columns: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let visible: Vec<_> = (0..columns)
            .filter(|_| !self.tasks.board_visible())
            .map(|column| self.pane_content(column))
            .filter(|&id| self.tab_file(id).is_canvas())
            .collect();
        self.canvases
            .restored
            .retain(|id, _| self.tabs.position(*id).is_some());
        if self.canvases.panes.is_empty() && visible.is_empty() {
            return;
        }
        let mut panes = std::mem::take(&mut self.canvases.panes);
        panes.retain(|&id, board| {
            if self.tabs.position(id).is_none() || !self.tab_file(id).is_canvas() {
                return false;
            }
            if !visible.contains(&id) {
                board.update(cx, |board, cx| {
                    board.finish_edit(w, cx);
                    board.cancel_gesture();
                    board.menu = None;
                    board.find = None;
                    board.help = false;
                    board.assets.clear(w);
                });
            }
            true
        });
        let palette = Palette::resolve(self.dark, w.appearance());
        for id in visible {
            let scope = Scope::new(self.tab_file(id), self.explorer.folder.as_ref());
            let owner = self.tab_editor(id).clone();
            let board = panes.entry(id).or_insert_with(|| {
                let board = cx.new(|cx| {
                    let mut b = Board::new(owner, scope.clone(), palette, w, cx);
                    if let Some(position) = self.canvases.restored.remove(&id) {
                        b.camera.center = pt(position.x, position.y);
                        b.camera.zoom = position.zoom;
                        b.initial_fit = false;
                        b.position = Some(position);
                    }
                    b
                });
                cx.subscribe_in(&board, w, move |app, board, request: &Request, w, cx| {
                    if app.tasks.shown || app.busy || app.tabs.position(id).is_none() {
                        return;
                    }
                    if app.editor.entity_id() != id && !matches!(request, Request::ViewChanged) {
                        if !matches!(request, Request::Import(..)) || !app.can_change_tab(cx) {
                            return;
                        }
                        app.select_tab(id, true, w, cx);
                    }
                    match request {
                        Request::ViewChanged => app.schedule_workspace(cx),
                        Request::Open(key) => {
                            app.open_canvas_card(key.clone(), board.read(cx).scope.clone(), w, cx)
                        }
                        Request::Import(files, at) => {
                            app.import_canvas_files(files.clone(), *at, w, cx)
                        }
                        Request::Choose(at) => app.choose_canvas_files(*at, w, cx),
                    }
                })
                .detach();
                board
            });
            let drafts = self
                .document_tabs()
                .filter_map(|other| {
                    let file = self.tab_file(other);
                    let path = file.path.as_ref()?.strip_prefix(scope.path()).ok()?;
                    if file.is_canvas()
                        || !(media::plain_text(path)
                            || explorer::Kind::file(path) == explorer::Kind::Note)
                    {
                        return None;
                    }
                    let snapshot = self.tab_editor(other).read(cx).input.session.snapshot();
                    Some((path.to_owned(), snapshot))
                })
                .collect();
            board.update(cx, |board, cx| {
                if !board.scope.same(&scope) {
                    board.assets.clear(w);
                    board.scope = scope;
                }
                board.assets.drafts(drafts, w);
                if board.palette != palette {
                    board.palette = palette;
                    if let Some(find) = &board.find {
                        find.field
                            .update(cx, |f, cx| f.set_dark_mode(Some(palette.dark()), cx));
                    }
                    if let Some(edit) = &board.editing {
                        edit.field
                            .update(cx, |e, cx| e.set_dark_mode(Some(palette.dark()), cx));
                    }
                }
                board.blocked = self.busy || self.explorer.is_mutating() || self.tasks.shown;
                if self.editor.entity_id() != id || board.blocked {
                    board.cancel_gesture();
                }
                board.sync(w, cx);
            });
        }
        self.canvases.panes = panes;
    }

    pub(in crate::standalone) fn canvas_view(&self, id: EntityId) -> Option<AnyElement> {
        self.canvases
            .panes
            .get(&id)
            .map(|view| view.clone().into_any_element())
    }

    pub(in crate::standalone) fn canvas_counts(&self, cx: &App) -> Option<(usize, usize)> {
        let board = self.canvases.panes.get(&self.editor.entity_id())?.read(cx);
        board
            .ready()
            .then_some((board.scene.nodes().len(), board.scene.edges().len()))
    }

    pub(in crate::standalone) fn refresh_canvas_assets(
        &self,
        matches: &impl Fn(&Path) -> bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for board in self.canvases.panes.values() {
            board.update(cx, |board, cx| {
                if board.assets.refresh(board.scope.path(), matches, w) {
                    cx.notify();
                }
            });
        }
    }

    pub(in crate::standalone) fn canvas_field_menu_open(&self, cx: &App) -> bool {
        self.canvases
            .panes
            .get(&self.editor.entity_id())
            .is_some_and(|b| {
                let b = b.read(cx);
                b.menu.is_some()
                    || b.find
                        .as_ref()
                        .is_some_and(|f| f.field.read(cx).context_menu_open(cx))
                    || b.editing
                        .as_ref()
                        .is_some_and(|e| e.field.read(cx).context_menu_open(cx))
            })
    }

    pub(in crate::standalone) fn canvas_menu_key(
        &self,
        key: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(board) = self.canvases.panes.get(&self.editor.entity_id()) {
            board.update(cx, |board, cx| board.menu_key(key, w, cx));
        }
    }

    pub(in crate::standalone) fn canvas_zoom(
        &self,
        change: ZoomChange,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(board) = self.canvases.panes.get(&self.editor.entity_id()) else {
            return false;
        };
        board.update(cx, |board, cx| {
            if !board.ready() {
                return false;
            }
            board.zoom(change);
            cx.notify();
            true
        })
    }

    pub(in crate::standalone) fn accepts_canvas_drop(
        &self,
        id: EntityId,
        position: Point<Pixels>,
        cx: &App,
    ) -> bool {
        self.canvases.panes.get(&id).is_some_and(|board| {
            let board = board.read(cx);
            board.writable(cx) && board.bounds.contains(&position)
        })
    }

    pub(in crate::standalone) fn canvas_drop_preview(
        &self,
        id: EntityId,
        position: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(board) = self.canvases.panes.get(&id) {
            board.update(cx, |b, cx| b.preview_drop(position, cx));
        }
    }

    pub(in crate::standalone) fn drop_canvas_links(
        &self,
        paths: Vec<Arc<Path>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(board) = self.canvases.panes.get(&self.editor.entity_id()) {
            board.update(cx, |board, cx| {
                if !board.writable(cx) || self.explorer.root() != Some(board.scope.path()) {
                    return;
                }
                board.finish_edit(w, cx);
                board.focus(w, cx);
                let at = board.world(w.mouse_position());
                let paths: Vec<_> = paths.iter().map(|p| p.to_path_buf()).collect();
                board.add_files(&paths, at, cx);
            });
        }
    }

    fn open_canvas_card(&mut self, key: Key, scope: Scope, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx) || !assets::allowed(&key.path) {
            return;
        }
        let path = scope.path().join(&key.path);
        let already = self.tab_by_path(&path);
        let owner = self.editor.entity_id();
        self.busy = true;
        let load = cx.background_executor().spawn(async move {
            let root = scope.open()?;
            if already.is_some() {
                root.regular(&key.path)?;
                Ok::<_, io::Error>(None)
            } else {
                root.read_resource(&key.path, None).map(Some)
            }
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = load.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                cx.notify();
                if app.editor.entity_id() != owner {
                    return;
                }
                match result {
                    Ok(Some(doc)) => app.present(doc, Some(OpenAt::NewTab(None)), true, w, cx),
                    Ok(None) => {
                        if let Some(id) = app.tab_by_path(&path) {
                            app.select_tab(id, true, w, cx);
                        }
                    }
                    Err(e) => {
                        Self::error("Couldn’t open the card", &e.to_string(), w, cx);
                        return;
                    }
                }
                if app.file.path.as_ref() == Some(&path)
                    && explorer::Kind::file(&path) == explorer::Kind::Note
                    && let Some(section) = key.fragment.as_deref().and_then(|s| s.strip_prefix('#'))
                {
                    app.goto(section, w, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_canvas_files(&mut self, at: Pt, w: &mut Window, cx: &mut Context<Self>) {
        let owner = self.editor.entity_id();
        self.busy = true;
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add to Canvas".into()),
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = dialog.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                cx.notify();
                if app.editor.entity_id() != owner {
                    return;
                }
                match result {
                    Ok(Ok(Some(paths))) => app.import_canvas_files(
                        paths.into_iter().map(Import::Path).collect(),
                        at,
                        w,
                        cx,
                    ),
                    Ok(Err(e)) => Self::error("Couldn’t choose files", &e.to_string(), w, cx),
                    _ => {}
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn import_canvas_files(
        &mut self,
        files: Vec<Import>,
        at: Pt,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.editor.entity_id();
        let Some(board) = self.canvases.panes.get(&id) else {
            return;
        };
        if files.is_empty() || self.busy || self.editor.read(cx).input.session.is_read_only() {
            return;
        }
        if files.len() > PlainTextEditor::MAX_FILE_DROP {
            Self::error(
                "Too many files",
                &format!(
                    "Add up to {} files at once.",
                    PlainTextEditor::MAX_FILE_DROP
                ),
                w,
                cx,
            );
            return;
        }
        self.busy = true;
        let scope = board.read(cx).scope.clone();
        let work = cx.background_executor().spawn(async move {
            let root = scope.open()?;
            let mut paths = Vec::new();
            let mut errors = Vec::new();
            for file in files {
                let result = match file {
                    Import::Path(path) => root.canvas_file(path),
                    Import::Image(name, data) => root.import_bytes(name, data),
                };
                match result {
                    Ok(path) if assets::allowed(&path) => paths.push(path),
                    Ok(_) => errors.push("Hidden files can’t be added to a canvas.".into()),
                    Err(e) => errors.push(e.to_string()),
                }
            }
            Ok::<_, io::Error>((paths, errors))
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = work.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                cx.notify();
                match result {
                    Ok((paths, errors)) => {
                        if let Some(board) = app.canvases.panes.get(&id) {
                            board.update(cx, |board, cx| {
                                board.blocked = false;
                                board.finish_edit(w, cx);
                                board.focus(w, cx);
                                board.add_files(&paths, at, cx);
                            });
                        }
                        if !errors.is_empty() {
                            Self::error("Some files couldn’t be added", &errors.join("\n"), w, cx);
                        }
                        if app.explorer.root().is_some() {
                            app.rescan(false, w, cx);
                        }
                    }
                    Err(error) => Self::error("Couldn’t add files", &error.to_string(), w, cx),
                }
            });
        })
        .detach();
        cx.notify();
    }
}
