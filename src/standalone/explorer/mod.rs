//! Single-folder browser for the standalone host. Folder and document lifetimes
//! are independent. Changing a folder never changes a document or its link base.
mod backup;
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod clipboard;
mod create;
pub(super) mod file_menu;
mod header;
pub(super) use header::{NoteAction, NoteTarget};
mod directory;
mod locations;
pub(super) use locations::{CreationChoice, CreationFolder, folder_caption};
mod mutate;
mod passage;
pub(super) use passage::Passage;
mod resources;
mod search;
pub(super) use create::Plan;
pub(super) use directory::{Extraction, NewKind, Published};
pub(super) use search::property;
pub(super) use search::{
    Backlink, BacklinkScan, BacklinkVersion, Citation, CitationVersion, NoteFilter,
};
mod sections;
mod state;
mod tasks;
#[cfg(all(test, feature = "markdown-check"))]
mod tests;
#[cfg(all(test, feature = "markdown-check"))]
pub(super) use tests::Host;
mod tree;
mod watch;
mod workspaces;
pub(super) use state::Store;
use workspaces::LoadedFolder;
pub(super) use workspaces::RecentRoot;
mod view;

use super::{AfterFolder, AppView, Next, OpenAt, chrome::Edge, tasks::note::Check};
use directory::Item;
pub(super) use directory::Kind;
pub(super) use directory::{Folder, TaskIndex};
use gpui::{prelude::*, *};
use obim_native_editor::ui::zoom::{self, px};
use sections::{Divider, Sections};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};
use tree::{Row, Tree, listing};

pub(super) struct Explorer {
    pub shown: bool,
    pub right: bool,
    roots: Vec<RecentRoot>,
    pub(super) daily_directory: PathBuf,
    pub(super) task_directory: PathBuf,
    pub(super) checking_days: Option<Task<()>>,
    pub(super) created_day: Option<super::daily::Creation>,
    switching: Option<FocusHandle>,
    roots_error: Option<String>,
    width: f32,
    resize_origin: Option<f32>,
    drag: Option<view::DragState>,
    pane_drop: Option<super::tabs::FileDrop>,
    copied: Option<clipboard::Copied>,
    new_actions: bool,
    control: Option<view::ControlFocus>,
    creation: Option<create::Creation>,
    menu: Option<view::FileMenu>,
    picker: Option<search::Picker>,
    library: search::Library,
    project_names: Vec<String>,
    hide_done: bool,
    pub focus: FocusHandle,
    keyboard: bool,
    scroll: UniformListScrollHandle,
    shortcut_scroll: [UniformListScrollHandle; 2],
    tree: Tree,
    tasks: std::collections::HashMap<Arc<Path>, (u64, tasks::Status)>,
    active_task: Option<(obim_native_editor::Revision, tasks::Status)>,
    pub(super) folder: Option<Arc<Folder>>,
    resources: resources::Resources,
    pub(super) opening: Option<PathBuf>,
    failed: Option<(PathBuf, String)>,
    pub(super) scan_id: u64,
    refreshing: bool,
    manual_refresh: bool,
    refresh_again: bool,
    refresh_error: Option<String>,
    storage_error: Option<String>,
    layout_error: Option<String>,
    bookmark_error: Option<String>,
    bookmark_busy: bool,
    mutating: Option<&'static str>,
    bookmark_revision: u64,
    pub(super) store: Store,
    pub(super) workspace_error: Option<String>,
    pub(super) workspace_warning: Option<String>,
    live: bool,
    watch_task: Option<Task<()>>,
    scanning: HashSet<PathBuf>,
    pub(super) note_id: u64,
    pending: Option<Arc<Path>>,
    pub(super) current: Option<Arc<Path>>,
    reveal: Option<Arc<Path>>,
    bookmarks: Vec<Arc<Path>>,
    recent: Vec<Arc<Path>>,
    sections: Sections,
    section_drag: Option<(Pixels, Divider)>,
}

impl Explorer {
    pub fn new(cx: &App) -> Self {
        Self {
            shown: false,
            right: false,
            daily_directory: CreationFolder::Daily.default_path(),
            task_directory: CreationFolder::Task.default_path(),
            checking_days: None,
            created_day: None,
            width: 300.,
            resize_origin: None,
            drag: None,
            pane_drop: None,
            copied: None,
            new_actions: false,
            control: None,
            creation: None,
            menu: None,
            picker: None,
            library: Default::default(),
            project_names: Vec::new(),
            hide_done: false,
            focus: cx.focus_handle(),
            keyboard: false,
            scroll: UniformListScrollHandle::new(),
            shortcut_scroll: Default::default(),
            tree: Tree::default(),
            tasks: Default::default(),
            active_task: None,
            folder: None,
            resources: Default::default(),
            opening: None,
            failed: None,
            scan_id: 0,
            refreshing: false,
            manual_refresh: false,
            refresh_again: false,
            refresh_error: None,
            storage_error: None,
            layout_error: None,
            bookmark_error: None,
            bookmark_busy: false,
            mutating: None,
            bookmark_revision: 0,
            store: Store::default(),
            workspace_error: None,
            workspace_warning: None,
            live: false,
            roots: Vec::new(),
            switching: None,
            roots_error: None,
            watch_task: None,
            scanning: HashSet::new(),
            note_id: 0,
            pending: None,
            current: None,
            reveal: None,
            bookmarks: vec![],
            recent: vec![],
            sections: Sections::default(),
            section_drag: None,
        }
    }

    pub fn root(&self) -> Option<&Path> {
        self.folder.as_ref().map(|folder| folder.path.as_path())
    }

    pub fn cancel_open(&mut self) {
        self.menu = None;
        self.note_id += 1;
        self.pending = None;
    }

    fn invalidate_reads(&mut self) -> u64 {
        self.scan_id += 1;
        // Keep last-known glyphs until the visible rows have been rechecked.
        // Entries not requested during the previous scan can be discarded.
        self.tasks.retain(|_, (scan, _)| *scan + 1 == self.scan_id);
        self.scanning.clear();
        self.refreshing = false;
        self.manual_refresh = false;
        self.refresh_again = false;
        self.scan_id
    }

    fn top(&self) -> Option<(Arc<Path>, Pixels)> {
        let offset = self.scroll.0.borrow().base_handle.offset().y;
        if offset >= px(0.) {
            return None;
        }
        let index = (-zoom::base(offset) / view::ROW).floor() as usize;
        let row = self.tree.rows.get(index)?.item()?;
        Some((row.path.clone(), offset + px(index as f32 * view::ROW)))
    }

    fn restore(&self, anchor: Option<(Arc<Path>, Pixels)>) {
        if let Some((path, offset)) = anchor
            && let Some(index) = self.tree.position(&path)
        {
            self.scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), offset - px(index as f32 * view::ROW)));
        }
    }

    fn show_cursor(&self) {
        if let Some(i) = self
            .tree
            .focus
            .as_deref()
            .and_then(|path| self.tree.position(path))
        {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    fn apply_bookmarks(&mut self, result: std::io::Result<Vec<Arc<Path>>>) {
        match result {
            Ok(bookmarks) => {
                self.bookmarks = bookmarks;
                self.bookmark_error = None;
            }
            Err(error) => self.bookmark_error = Some(format!("Couldn’t load bookmarks. {error}")),
        }
    }
}

impl AppView {
    fn toggle_bookmark(&mut self, path: Arc<Path>, w: &mut Window, cx: &mut Context<Self>) {
        let add = !self.explorer.bookmarks.contains(&path);
        self.change_bookmarks(vec![path], add, w, cx);
    }

    fn change_bookmarks(
        &mut self,
        paths: Vec<Arc<Path>>,
        add: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = &mut self.explorer;
        if self.busy || panel.bookmark_busy || panel.opening.is_some() {
            return;
        }
        let Some(folder) = panel.folder.clone() else {
            return;
        };
        panel.bookmark_busy = true;
        let job = cx.background_executor().spawn(async move {
            let result = folder.set_bookmarks(&paths, add);
            (folder, result)
        });
        cx.spawn_in(w, async move |app, cx| {
            let (folder, result) = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let panel = &mut app.explorer;
                if !panel
                    .folder
                    .as_ref()
                    .is_some_and(|root| Arc::ptr_eq(&folder, root))
                {
                    return;
                }
                panel.bookmark_busy = false;
                panel.bookmark_revision += 1;
                match result {
                    Ok(bookmarks) => {
                        panel.apply_bookmarks(Ok(bookmarks));
                        if add && !panel.bookmarks.is_empty() {
                            panel.shortcut_scroll[0]
                                .scroll_to_item(panel.bookmarks.len() - 1, ScrollStrategy::Nearest);
                        }
                        if add && !panel.sections.bookmarks {
                            panel.sections.bookmarks = true;
                            panel.remember_session();
                        }
                    }
                    Err(error) => Self::error("Couldn’t save bookmarks", &error.to_string(), w, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn choose_folder(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        self.choose_folder_then(path, None, w, cx);
    }

    pub(super) fn choose_folder_then(
        &mut self,
        path: PathBuf,
        after: Option<AfterFolder>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tasks.editing() {
            return;
        }
        self.dismiss_commands(w, cx);
        self.chrome.clear_focus();
        self.close_picker(w, cx);
        self.cancel_creation(w, cx);
        self.flush_workspace(&self.workspace_focus(), cx);
        self.explorer.cancel_open();
        self.tabs.navigating.clear();
        let launch = if after.is_none() {
            self.launch_token(cx)
        } else {
            None
        };
        let panel = &mut self.explorer;
        panel.section_drag = None;
        let id = panel.invalidate_reads();
        panel.opening = Some(path.clone());
        panel.failed = None;
        panel.shown = true;
        panel.keyboard = false;
        w.focus(&panel.focus, cx);
        cx.notify();
        let live = panel.live;
        let store = panel.store.clone();
        let job = cx.background_executor().spawn(async move {
            let folder = Folder::open(&path)?;
            let has_tabs = crate::standalone::tabs::PreparedWorkspace::has_tabs(&folder, &store);
            LoadedFolder::read(folder, &store, live).map(|loaded| (loaded, has_tabs))
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let panel = &mut app.explorer;
                if panel.scan_id != id {
                    return;
                }
                let requested = panel.opening.take().unwrap();
                match result {
                    Ok((loaded, has_tabs)) => {
                        let same = panel
                            .folder
                            .as_ref()
                            .is_some_and(|root| root.same_root(&loaded.folder));
                        if has_tabs && !same && (launch.is_none() || app.launch_token(cx) != launch)
                        {
                            app.choose_layout(loaded, after, w, cx);
                            return;
                        }
                        app.install_folder(loaded, w, cx);
                        if !same && let Some(launch) = launch {
                            app.restore_workspace(launch, w, cx);
                        }
                        app.after_browse(after, w, cx);
                    }
                    Err(error) if panel.folder.is_none() => {
                        panel.failed = Some((requested, error.to_string()));
                        cx.notify();
                    }
                    Err(error) => {
                        Self::error("Couldn’t open the folder", &error.to_string(), w, cx);
                        app.rescan(false, w, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Keep a complete listing on screen during manual refresh. A later refresh
    /// or folder switch invalidates every earlier directory callback.
    pub(super) fn refresh_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.check_documents(false, |_| true, w, cx);
        if let Some((path, _)) = &self.explorer.failed {
            self.choose_folder(path.clone(), w, cx);
            return;
        }
        self.rescan(true, w, cx);
    }

    pub(super) fn refresh_on_activation(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !w.is_window_active() {
            self.stop_recording_on_blur(w, cx);
            if self.chrome.focused() && self.explorer.name_field().is_none() {
                self.chrome.reveal(None);
                if self.explorer.focus.is_focused(w) || self.inspector.focus.is_focused(w) {
                    self.return_to_editor(w, cx);
                }
            }
            self.inspector.stop_drag();
            self.cancel_tab_gesture(w, cx);
            self.menu_lost_focus(cx);
            cx.notify();
        }
        if self.explorer.live && w.is_window_active() {
            // Refresh once on activation, never during a scroll or keystroke.
            cx.set_reduce_motion(crate::standalone::chrome::system_reduce_motion());
            self.refresh_calendar(cx);
            self.resume_reminders(w, cx);
            self.check_documents(false, |_| true, w, cx);
            if self.explorer.folder.is_some() {
                self.rescan(false, w, cx);
            }
        }
    }

    fn menu_lost_focus(&mut self, cx: &mut Context<Self>) {
        if self.explorer.menu.take().is_some() || self.tasks.popup_open() {
            self.tasks.close_popup();
            cx.notify();
        }
    }

    pub(super) fn rescan(&mut self, manual: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.explorer.mutating.is_some() {
            self.explorer.refresh_again = true;
            return;
        }
        self.refresh_tasks(w, cx);
        let panel = &mut self.explorer;
        if panel.opening.is_some() {
            return;
        }
        if panel.refreshing && !manual {
            panel.refresh_again = true;
            return;
        }
        let Some(folder) = panel.folder.clone() else {
            return;
        };
        let id = panel.invalidate_reads();
        panel.refreshing = true;
        panel.manual_refresh = manual;
        let revision = panel.bookmark_revision;
        let recent = panel.recent.clone();
        let expanded = panel.tree.expanded.clone();
        let job = cx.background_executor().spawn(async move {
            let snapshot = Tree::load(&folder, Some(&expanded));
            let bookmarks = folder.bookmarks();
            let missing = recent
                .into_iter()
                .filter(|path| !folder.contains_file(path))
                .collect::<HashSet<_>>();
            (snapshot, bookmarks, missing, folder.project_names())
        });
        cx.spawn_in(w, async move |app, cx| {
            let (snapshot, bookmarks, missing, project_names) = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let panel = &mut app.explorer;
                if panel.scan_id != id {
                    return;
                }
                panel.refreshing = false;
                panel.manual_refresh = false;
                let again = std::mem::take(&mut panel.refresh_again);
                if let Some(Err(message)) = snapshot.get(Path::new("")) {
                    // A temporarily missing volume must not erase the previous
                    // tree, open draft, or shortcuts.
                    panel.refresh_error = Some(format!("Folder unavailable. {message}"));
                } else {
                    panel.refresh_error = None;
                    panel.tree.dirs = snapshot;
                    let projects_changed = panel.project_names != project_names;
                    panel.project_names = project_names;
                    if panel.bookmark_revision == revision {
                        panel.apply_bookmarks(bookmarks);
                    }
                    if !missing.is_empty() {
                        panel.recent.retain(|p| !missing.contains(p));
                        panel.remember_session();
                    }
                    if projects_changed {
                        app.refresh_property_values(cx);
                    }
                }
                app.project(cx);
                app.refresh_picker(w, cx);
                if app
                    .explorer
                    .creation
                    .as_ref()
                    .is_some_and(|e| e.header.is_none())
                    && app.explorer.tree.name_row.is_none()
                    && !app.busy
                {
                    app.cancel_creation(w, cx);
                }
                if again {
                    app.rescan(false, w, cx);
                }
            });
        })
        .detach();
        if manual {
            cx.notify();
        }
    }

    fn project(&mut self, cx: &mut Context<Self>) {
        let panel = &mut self.explorer;
        let Some(folder) = panel.folder.clone() else {
            return;
        };
        let anchor = panel.top();
        let adding = panel
            .creation
            .as_ref()
            .filter(|edit| edit.rename.is_none())
            .map(|edit| edit.target.parent.as_path());
        let missing = panel.tree.project(adding);
        if let Some(item) = panel
            .creation
            .as_ref()
            .filter(|edit| edit.header.is_none())
            .and_then(|edit| edit.rename.as_ref())
        {
            panel.tree.name_row = panel.tree.position(&item.path);
            if panel.tree.name_row.is_some() {
                panel.tree.select(item.path.clone(), false, false);
            }
        }
        panel.restore(anchor);
        if let Some(row) = panel.tree.name_row {
            panel.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        if let Some(path) = panel.reveal.clone()
            && let Some(path) = panel.tree.resource_row(&path)
        {
            panel.tree.select(path, false, false);
            panel.show_cursor();
            panel.reveal = None;
        }
        if panel.tree.focus.is_none() {
            panel.tree.focus = panel.tree.destination("home");
        }
        let id = panel.scan_id;
        for dir in missing {
            if panel.refreshing || panel.opening.is_some() || !panel.scanning.insert(dir.clone()) {
                continue;
            }
            let folder = folder.clone();
            let job = cx.background_executor().spawn(async move {
                let result = listing(folder.scan(&dir));
                (dir, result)
            });
            cx.spawn(async move |app, cx| {
                let (dir, result) = job.await;
                let _ = app.update(cx, |app, cx| {
                    let panel = &mut app.explorer;
                    if id != panel.scan_id {
                        return;
                    }
                    panel.scanning.remove(&dir);
                    panel.tree.dirs.insert(dir, result);
                    app.project(cx);
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Reconcile the active document only after a successful open, save or
    /// folder change. Shortcut activation keeps the tree's selection and scroll.
    pub(super) fn sync_explorer(&mut self, reveal: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.sync_path(reveal, w, cx);
        self.bind_resources(cx);
    }

    pub(super) fn note_key(file: &super::Document, root: &Path) -> Option<Arc<Path>> {
        Self::resource_key(file, root)
            .filter(|path| file.is_text() && Kind::file(path) == Kind::Note)
    }

    pub(super) fn resource_key(file: &super::Document, root: &Path) -> Option<Arc<Path>> {
        file.resource()
            .and_then(|path| path.strip_prefix(root).ok())
            .filter(|path| {
                file.existed
                    && Kind::file(path).opens()
                    && !path
                        .ancestors()
                        .skip(1)
                        .filter_map(Path::file_name)
                        .any(|name| name.as_encoded_bytes().starts_with(b"."))
            })
            .map(Arc::<Path>::from)
    }

    /// The same set of workspace notes feeds Quick Open, Files and the board.
    /// A tab from a different folder must never shadow a local note.
    pub(super) fn workspace_notes(&self) -> impl Iterator<Item = (Arc<Path>, EntityId)> + '_ {
        let root = self.explorer.root();
        self.document_tabs()
            .filter_map(move |id| Self::note_key(self.tab_file(id), root?).map(|path| (path, id)))
    }

    fn sync_path(&mut self, reveal: bool, w: &mut Window, cx: &mut Context<Self>) {
        let panel = &mut self.explorer;
        let Some(root) = panel.root() else { return };
        let current = Self::resource_key(&self.file, root);
        panel.current = current.clone();
        panel.active_task = panel
            .current
            .as_ref()
            .filter(|_| self.file.is_text())
            .map(|_| {
                let note = self.editor.read(cx).input.session.snapshot();
                (note.revision, tasks::live(&note))
            });
        panel.reveal = None;
        panel.keyboard = false;
        cx.notify();
        if reveal {
            panel.tree.selected.clear();
        }
        let Some(path) = current else { return };
        panel.recent.retain(|p| *p != path);
        panel.recent.insert(0, path.clone());
        panel.recent.truncate(state::RECENT_LIMIT);
        panel.shortcut_scroll[1].scroll_to_item(0, ScrollStrategy::Top);
        if reveal {
            panel.tree.expand_parents(&path);
        }
        panel.remember_session();
        if !reveal {
            return;
        }
        if let Some(row) = panel.tree.resource_row(&path) {
            panel.tree.select(row, false, false);
            panel.show_cursor();
            return;
        }
        // A newly saved note or an external Open may be absent from an old
        // directory listing. Refresh the missing ancestor, then reveal it.
        panel.reveal = Some(path.clone());
        if panel.tree.known_missing(&path) {
            self.refresh_files(w, cx);
        } else {
            self.project(cx);
        }
    }

    #[cfg(any(test, feature = "markdown-check"))]
    pub(super) fn request_note(
        &mut self,
        path: Arc<Path>,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_note_at(path, reveal, None, w, cx);
    }

    pub(super) fn request_note_at(
        &mut self,
        path: Arc<Path>,
        reveal: bool,
        check: Option<Check>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tree = &self.explorer.tree;
        let inode = tree
            .position(&path)
            .and_then(|i| tree.rows[i].item()?.inode);
        self.request_chosen_note(path, reveal, inode, check.map(OpenAt::Check), w, cx);
    }

    pub(super) fn open_another_tab(
        &mut self,
        path: Arc<Path>,
        reveal: bool,
        inode: Option<u64>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_chosen_note(path, reveal, inode, Some(OpenAt::NewTab(None)), w, cx);
    }

    fn open_note_in_pane(
        &mut self,
        item: &Item,
        at: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() || self.tasks.editing() {
            return;
        }
        if self.tasks.shown || !self.tabs.can_split() {
            Self::error(
                "There isn’t room for another pane",
                "Open a file and widen the editor to split the view.",
                w,
                cx,
            );
            return;
        }
        self.explorer.cancel_open();
        if let Some(id) = self.open_note_id(&item.physical()) {
            self.copy_view(id, super::tabs::Placement::Split(at), w, cx);
        } else {
            self.read_note(
                item.physical(),
                true,
                Some(OpenAt::NewPane(at)),
                item.inode,
                w,
                cx,
            );
        }
    }

    pub(super) fn request_chosen_note(
        &mut self,
        path: Arc<Path>,
        reveal: bool,
        inode: Option<u64>,
        target: Option<OpenAt>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new_tab = target.as_ref().is_some_and(OpenAt::opens_new_view);
        if self.busy || self.explorer.opening.is_some() || (new_tab && self.tasks.editing()) {
            return;
        }
        if new_tab {
            self.cancel_creation(w, cx);
            self.explorer.cancel_open();
        } else {
            self.tabs.navigating.remove(&self.editor.entity_id());
        }
        // An import receipt must check the revision on disk even when
        // this path already has a live tab.
        if !matches!(target, Some(OpenAt::ImportedPdf(_)))
            && let Some(id) = self.open_note_id(&path)
        {
            // Files and Quick Open explicitly asked for another tab. An
            // ordinary visit still selects the live view. Opens that only
            // protect a draft pass their fallback directly to present().
            if matches!(
                &target,
                Some(OpenAt::NewTab(None) | OpenAt::Yaml { new_tab: true, .. })
            ) {
                self.append_live_tab(id, w, cx);
            } else if new_tab {
                self.copy_to_active_pane(id, w, cx);
            } else if id != self.editor.entity_id() {
                self.select_tab(id, reveal, w, cx);
            } else {
                self.explorer.cancel_open();
                self.sync_explorer(reveal, w, cx);
                self.task_document_opened();
                self.return_to_editor(w, cx);
            }
            match target {
                Some(OpenAt::Check(check)) => self.jump_to_check(check, cx),
                Some(OpenAt::Yaml { query, .. }) => self.reveal_yaml(&query, w, cx),
                _ => {}
            }
            return;
        }
        if new_tab {
            self.read_note(path, reveal, target, inode, w, cx);
            return;
        }
        if inode.is_some() || !self.changed(cx) {
            self.transition(
                Next::Browse {
                    path,
                    reveal,
                    inode,
                    target,
                },
                w,
                cx,
            );
            return;
        }
        // A shortcut to a collapsed branch may have no listing yet. Pin
        // its target before prompting so Discard cannot open a replacement.
        use std::os::unix::fs::MetadataExt;
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        self.explorer.cancel_open();
        let id = self.explorer.note_id;
        let revision = self.editor.read(cx).input.session.snapshot().revision;
        self.explorer.pending = Some(path.clone());
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let result = folder.regular(&path).and_then(|f| f.metadata());
            (path, result)
        });
        cx.spawn_in(w, async move |app, cx| {
            let (path, result) = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if id != app.explorer.note_id {
                    return;
                }
                app.explorer.pending = None;
                cx.notify();
                if revision != app.editor.read(cx).input.session.snapshot().revision {
                    return;
                }
                match result {
                    Ok(meta) => app.transition(
                        Next::Browse {
                            path,
                            reveal,
                            inode: Some(meta.ino()),
                            target,
                        },
                        w,
                        cx,
                    ),
                    Err(error) => {
                        Self::error("Couldn’t open the file", &error.to_string(), w, cx);
                        app.refresh_files(w, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Run only after the Save / Cancel / Discard decision. Do not replace an
    /// editor that has changed while a slow read was in flight.
    pub(super) fn read_note(
        &mut self,
        path: Arc<Path>,
        reveal: bool,
        target: Option<OpenAt>,
        inode: Option<u64>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let id = self.explorer.note_id;
        let origin = self.editor.entity_id();
        let revision = self.editor.read(cx).input.session.snapshot().revision;
        let read = if target.as_ref().is_some_and(OpenAt::opens_new_view) {
            None
        } else {
            Some(self.begin_tab_read(cx))
        };
        self.explorer.pending = Some(path.clone());
        cx.notify();
        let job = cx
            .background_executor()
            .spawn(async move { folder.read_resource(&path, inode) });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let current = app.explorer.note_id == id;
                if current {
                    app.explorer.pending = None;
                    cx.notify();
                }
                let replacing = read.is_some();
                if let Some(read) = read {
                    if !app.finish_tab_read(read, cx) {
                        return;
                    }
                } else {
                    let editor = app.editor.read(cx);
                    if !current
                        || origin != app.editor.entity_id()
                        || revision != editor.input.session.snapshot().revision
                        || editor.importing_files()
                    {
                        return;
                    }
                }
                match result {
                    Ok(note) if replacing => {
                        let live = note.0.resource().and_then(|path| {
                            app.live_destination(origin, path, note.0.parent_id, cx)
                        });
                        app.replace_tab(origin, live.unwrap_or(note), target, reveal, w, cx);
                    }
                    Ok(note) => app.present(note, target, reveal, w, cx),
                    Err(error) if origin == app.editor.entity_id() => {
                        Self::error("Couldn’t open the file", &error.to_string(), w, cx);
                        app.refresh_files(w, cx);
                    }
                    Err(_) => {}
                }
            });
        })
        .detach();
    }

    pub(super) fn return_to_editor(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.chrome.reveal(None);
        self.explorer.keyboard = false;
        if self.tasks.shown {
            self.focus_tasks(w, cx);
            return;
        }
        self.editor.update(cx, |editor, cx| editor.focus(w, cx));
        cx.notify();
    }

    pub(super) fn swap_sidebars(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx)
            || self.tabs.dragging()
            || self.inspector.resizing()
            || self.explorer.resize_origin.is_some()
        {
            return;
        }
        self.explorer.right = !self.explorer.right;
        self.explorer.remember_layout();
        if let Some(error) = &self.explorer.layout_error {
            self.explorer.right = !self.explorer.right;
            Self::error("Couldn’t move the sidebars", error, w, cx);
        }
        if self.chrome.focused() && !self.chrome.sheet_open() {
            self.return_to_editor(w, cx);
        }
        cx.notify();
    }

    pub(super) fn toggle_explorer(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.tasks.editing() {
            return;
        }
        if self.chrome.focused() {
            if self.chrome.edge() == Some(Edge::Files) {
                self.cancel_creation(w, cx);
                self.return_to_editor(w, cx);
            } else {
                self.focus_files(w, cx);
            }
            return;
        }
        let visible = self.explorer.visible(w);
        self.cancel_creation(w, cx);
        self.explorer.cancel_open();
        self.explorer.clear_control();
        self.explorer.resize_origin = None;
        self.explorer.section_drag = None;
        self.explorer.shown = !visible;
        if self.explorer.shown {
            w.focus(&self.explorer.focus, cx);
            cx.notify();
        } else {
            self.return_to_editor(w, cx);
        }
        self.explorer.remember_layout();
    }

    pub(super) fn focus_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.tasks.editing() {
            return;
        }
        self.cancel_creation(w, cx);
        self.explorer.menu = None;
        self.explorer.clear_control();
        if self.chrome.focused() {
            self.chrome.reveal(Some(Edge::Files));
        } else {
            self.explorer.shown = true;
        }
        self.explorer.expand_files();
        self.explorer.keyboard = true;
        w.focus(&self.explorer.focus, cx);
        self.explorer.show_cursor();
        if !self.chrome.focused() {
            self.explorer.remember_layout();
        }
        cx.notify();
    }

    fn explorer_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.context_key(event, w, cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if self.explorer.drag.is_some() || cx.has_active_drag() {
            if key == "escape" {
                cx.stop_active_drag(w);
                self.explorer.drag = None;
                self.leave_editor_drops(cx);
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        if self.explorer.creation.is_none()
            && self.explorer.menu.is_none()
            && self.file_control_key(event, w, cx)
        {
            return;
        }
        if self.explorer.creation.is_none()
            && matches!(key, "contextmenu" | "menu")
            && !m.modified()
        {
            self.file_options(w, cx);
            cx.stop_propagation();
            return;
        }
        if self.explorer.creation.is_none()
            && self.explorer.menu.is_none()
            && self.explorer.tree_has_focus(w)
            && let Some(item) = self.explorer.tree.selected_item().cloned()
        {
            if key == "f2" && !m.modified() {
                self.start_rename(item, w, cx);
                cx.stop_propagation();
                return;
            }
            if ((key == "backspace" && m.platform) || (key == "delete" && !m.platform))
                && !m.alt
                && !m.control
                && !m.shift
            {
                if !event.is_held {
                    self.confirm_trash(self.explorer.tree.group(&item), w, cx);
                }
                cx.stop_propagation();
                return;
            }
        }
        if m.platform || m.control || (m.alt && key != "enter") {
            return;
        }
        if self.explorer.creation.is_some() {
            if matches!(key, "enter" | "escape" | "tab") {
                self.name_key(key, w, cx);
                cx.stop_propagation();
            }
            return;
        }
        if key == "escape" && self.explorer.new_actions {
            self.explorer.clear_control();
            cx.notify();
        } else if key == "escape" || key == "tab" {
            self.explorer.cancel_open();
            self.return_to_editor(w, cx);
        } else if key == "enter" && self.explorer.failed.is_some() {
            self.refresh_files(w, cx);
        } else if key == "enter" && self.explorer.folder.is_none() {
            self.open(true, w, cx);
        } else if matches!(
            key,
            "left"
                | "right"
                | "up"
                | "down"
                | "home"
                | "end"
                | "pageup"
                | "pagedown"
                | "enter"
                | "space"
        ) {
            let panel = &mut self.explorer;
            panel.keyboard = true;
            panel.expand_files();
            panel.reveal = None;
            let tree = &mut panel.tree;
            let focused = tree.focused().cloned();
            if let Some(item) = &focused
                && item.kind.branch()
                && ((key == "enter" && item.kind == Kind::Folder)
                    || key == "space"
                    || (key == "left" && tree.expanded.contains(item.path.as_ref()))
                    || (key == "right" && !tree.expanded.contains(item.path.as_ref())))
            {
                tree.toggle(&item.path);
                panel.remember_session();
                self.project(cx);
            } else if let Some(item) = focused
                && item.kind.opens()
                && key == "enter"
            {
                if m.alt {
                    self.open_another_tab(item.physical(), true, item.inode, w, cx);
                } else {
                    self.request_chosen_note(item.physical(), true, item.inode, None, w, cx);
                }
            } else if matches!(key, "pageup" | "pagedown") {
                let height = panel.scroll.0.borrow().base_handle.bounds().size.height;
                let rows = (zoom::base(height) / view::ROW).floor().max(1.) as usize;
                if let Some(path) = tree.page_destination(key == "pageup", rows) {
                    tree.select(path, m.shift, false);
                }
            } else if let Some(path) = tree.destination(key) {
                tree.select(path, m.shift, false);
            }
            self.explorer.show_cursor();
            cx.notify();
        } else {
            return;
        }
        cx.stop_propagation();
    }
}

impl AppView {
    /// Expand all is an explicit recursive read. Collect listings in one worker
    /// so a deep tree doesn't post a separate GPUI task for each directory.
    fn expand_all(&mut self, expand: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.explorer.opening.is_some() {
            return;
        }
        let panel = &mut self.explorer;
        panel.expand_files();
        if !expand {
            panel.tree.expanded.clear();
            panel.remember_session();
            self.project(cx);
            return;
        }
        let Some(folder) = panel.folder.clone() else {
            return;
        };
        let id = panel.invalidate_reads();
        panel.refreshing = true;
        panel.manual_refresh = true;
        let job = cx
            .background_executor()
            .spawn(async move { Tree::load(&folder, None) });
        cx.spawn_in(w, async move |app, cx| {
            let dirs = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let panel = &mut app.explorer;
                if panel.scan_id != id {
                    return;
                }
                panel.refreshing = false;
                panel.manual_refresh = false;
                if let Some(Err(message)) = dirs.get(Path::new("")) {
                    panel.refresh_error = Some(format!("Folder unavailable. {message}"));
                } else {
                    panel.refresh_error = None;
                    panel.tree.expanded = dirs
                        .keys()
                        .filter(|p| !p.as_os_str().is_empty())
                        .cloned()
                        .collect();
                    panel.tree.dirs = dirs;
                    panel.remember_session();
                }
                app.project(cx);
                if app.explorer.refresh_again {
                    app.rescan(false, w, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }
}

impl Explorer {
    pub(super) fn property_keys(
        &self,
        buffers: &[property::OpenBuffer<'_>],
    ) -> Vec<property::FieldOption> {
        self.library.properties().field_options(buffers)
    }
    pub(super) fn property_values(
        &self,
        key: &str,
        buffers: &[property::OpenBuffer<'_>],
    ) -> Vec<String> {
        self.library
            .properties()
            .value_suggestions(key, buffers, &[], || Some(self.project_names.clone()))
    }
}
