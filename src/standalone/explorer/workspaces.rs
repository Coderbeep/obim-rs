//! A workspace switch leaves a complete session behind. Ordinary Open Folder
//! remains a browser operation, with independently mounted documents.
use super::*;
use crate::standalone::tabs::PreparedWorkspace;
use serde::{Deserialize, Serialize};
use std::io;

pub(super) struct LoadedFolder {
    pub(super) folder: Folder,
    changes: Option<watch::Changes>,
    session: state::Restored,
    dirs: std::collections::HashMap<PathBuf, tree::Listing>,
    bookmarks: io::Result<Vec<Arc<Path>>>,
    project_names: Vec<String>,
}

impl LoadedFolder {
    pub(super) fn read(folder: Folder, store: &Store, live: bool) -> io::Result<Self> {
        // Subscribe first so a change during the initial listing is queued.
        let changes = if live {
            watch::Changes::start(&folder.path).ok()
        } else {
            None
        };
        let session = store.session(&folder);
        let dirs = Tree::load(&folder, Some(&session.expanded));
        if let Some(Err(message)) = dirs.get(Path::new("")) {
            return Err(std::io::Error::other(message.clone()));
        }
        let bookmarks = folder.bookmarks();
        let project_names = folder.project_names();

        Ok(Self {
            folder,
            changes,
            session,
            dirs,
            bookmarks,
            project_names,
        })
    }
}

impl AppView {
    pub(super) fn install_folder(
        &mut self,
        loaded: LoadedFolder,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let LoadedFolder {
            folder,
            changes,
            session,
            dirs,
            bookmarks,
            project_names,
        } = loaded;
        let panel = &mut self.explorer;
        let live = panel.live;
        let same = panel
            .folder
            .as_ref()
            .is_some_and(|old| old.same_root(&folder));
        let replaced = !same && panel.root() == Some(&folder.path);
        let folder = Arc::new(folder);
        if !same {
            self.chrome.clear_article_notices();
            self.autosave.reset();
        }
        panel.folder = Some(folder.clone());
        panel.created_day = None;
        panel.watch_task = live.then(|| watch::listen(folder.clone(), changes, w, cx));
        panel.bookmark_busy = false;
        panel.refresh_error = None;
        panel.storage_error = None;
        panel.refresh_again = false;
        // Reopening the same root also replaces the filename generation.
        panel.resources = Default::default();
        if !same {
            panel.workspace_warning = None;
            panel.library = Default::default();
            panel.copied = None;
            panel.tasks.clear();
            let sort = (panel.tree.by_type, panel.tree.descending);
            panel.tree = Tree::default();
            (panel.tree.by_type, panel.tree.descending) = sort;
            panel.scroll = UniformListScrollHandle::new();
            panel.shortcut_scroll = Default::default();
            panel.recent = session.paths;
            panel.hide_done = session.hide_done;
            panel.sections = session.sections;
            panel.daily_directory = session.daily_directory;
            panel.task_directory = session.task_directory;
            panel.checking_days = None;
            panel.tree.expanded = session.expanded;
            panel.bookmarks.clear();
        }
        panel.apply_bookmarks(bookmarks);
        panel.project_names = project_names;
        panel.remember_layout();
        panel.remember_root();
        panel.tree.dirs = dirs;
        panel.current = None;
        panel.reveal = None;
        panel.library.rebuild(folder, cx);
        self.project(cx);
        if !replaced {
            self.sync_explorer(true, w, cx);
        } else {
            self.bind_resources(cx);
        }
        self.tasks_for_folder(same, w, cx);
        self.refresh_property_values(cx);

        same
    }
}

// Match the renderer's six slots. Persist canonical paths and their original
// identities, with no tab contents in the recents file.
const LIMIT: usize = 6;
const FILE: &str = "workspaces.json";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(in crate::standalone) struct RecentRoot {
    pub path: PathBuf,
    device: u64,
    inode: u64,
}

impl RecentRoot {
    fn new(root: &Folder) -> Self {
        Self {
            path: root.path.clone(),
            device: root.device(),
            inode: root.inode(),
        }
    }
    pub(in crate::standalone) fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

impl Explorer {
    pub(super) fn remember_root(&mut self) {
        let Some(folder) = &self.folder else {
            return;
        };
        let current = RecentRoot::new(folder);
        let mut roots = if self.store.enabled() {
            self.store.load::<Vec<RecentRoot>>(FILE)
        } else {
            self.roots.clone()
        };
        let mut seen = HashSet::from([current.path.clone()]);
        roots.retain(|entry| entry.path.is_absolute() && seen.insert(entry.path.clone()));
        roots.insert(0, current);
        roots.truncate(LIMIT);
        self.roots_error = self
            .store
            .save(FILE, &roots)
            .err()
            .map(|err| format!("Couldn’t save recent workspaces. {err}"));
        self.roots = roots;
    }
    pub(in crate::standalone) fn previous_roots(&self) -> impl Iterator<Item = &RecentRoot> {
        self.roots
            .iter()
            .filter(|item| Some(item.path.as_path()) != self.root())
    }

    pub(in crate::standalone) fn remove_recent(
        &mut self,
        choice: &RecentRoot,
    ) -> Result<(), String> {
        if !self.previous_roots().any(|entry| entry == choice) {
            return Err("This workspace is no longer in recent workspaces.".into());
        }
        self.forget_root(choice);
        match &self.roots_error {
            Some(message) => Err(message.clone()),
            None => Ok(()),
        }
    }

    pub(super) fn forget_root(&mut self, choice: &RecentRoot) {
        if self.root() == Some(&choice.path) || !self.roots.contains(choice) {
            return;
        }
        let mut roots = self.roots.clone();
        roots.retain(|entry| entry != choice);
        match self.store.save(FILE, &roots) {
            Ok(()) => {
                self.roots = roots;
                self.roots_error = None;
            }
            Err(error) => {
                self.roots_error = Some(format!("Couldn’t update recent workspaces. {error}"))
            }
        }
    }
    pub(in crate::standalone) fn switching(&self) -> bool {
        self.switching.is_some()
    }
}

impl AppView {
    // Open Folder keeps current editors. Ask before an automatic checkpoint
    // can replace a separate saved layout for the requested folder.
    pub(super) fn choose_layout(
        &mut self,
        loaded: LoadedFolder,
        after: Option<AfterFolder>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = RecentRoot::new(&loaded.folder);
        let mut buttons = Vec::new();
        let explanation = if after.is_none() {
            buttons.push(PromptButton::ok("Switch Workspace"));
            "Switch Workspace restores this folder’s tabs. Using the current tabs replaces its saved layout."
        } else {
            "Continuing will replace this folder’s saved layout with the current tabs."
        };
        let use_current = buttons.len();
        buttons.push(PromptButton::ok("Use Current Tabs"));
        buttons.push(PromptButton::cancel("Cancel"));
        let response = w.prompt(
            PromptLevel::Info,
            &format!("“{}” has saved tabs", target.name()),
            Some(&format!(
                "{explanation} Unsaved note drafts remain available under File → Recover Drafts."
            )),
            &buttons,
            cx,
        );
        self.busy = true;
        let scan = self.explorer.scan_id;
        cx.spawn_in(w, async move |app, cx| {
            let answer = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                cx.notify();
                if app.explorer.scan_id != scan {
                    return;
                }
                if after.is_none() && matches!(answer, Ok(0)) {
                    app.request_switch(target.path.clone(), Some(target), w, cx);
                } else if matches!(answer, Ok(index) if index == use_current) {
                    if let Err(error) = loaded.folder.check() {
                        Self::error("Couldn’t open the folder", &error.to_string(), w, cx);
                        return;
                    }
                    app.install_folder(loaded, w, cx);
                    app.after_browse(after, w, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn after_browse(
        &mut self,
        after: Option<AfterFolder>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match after {
            Some(AfterFolder::Create(kind)) => self.start_create(kind, Path::new(""), w, cx),
            Some(AfterFolder::NewTask) => {
                // The folder chooser temporarily focused Files. Keep capture
                // attached to the original note or board instead.
                self.return_to_editor(w, cx);
                self.new_task(w, cx);
            }
            Some(AfterFolder::NewBoardTask) => self.new_board_task(w, cx),
            Some(AfterFolder::Calendar) => self.open_task_calendar(w, cx),
            Some(AfterFolder::Today) => self.today(w, cx),
            None => {}
        }
    }

    pub(super) fn workspace_action_allowed(&self, cx: &App) -> bool {
        self.can_change_tab(cx)
            && !self.explorer.bookmark_busy
            && !self.chrome.sheet_open()
            && !self.tabs.dragging()
            && !self.inspector.resizing()
            && !self.external.reviewing()
            && self.explorer.opening.is_none()
            && !self.restoring_workspace()
    }

    pub(in crate::standalone) fn choose_workspace(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_action_allowed(cx) {
            return;
        }
        self.busy = true;
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Switch Workspace".into()),
        });
        cx.spawn_in(w, async move |app, cx| {
            let selection = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                match selection {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            app.request_switch(path, None, w, cx);
                        }
                    }
                    Ok(Err(err)) => {
                        Self::error("Couldn’t open the folder dialog", &err.to_string(), w, cx)
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::standalone) fn open_recent_root(
        &mut self,
        choice: RecentRoot,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.explorer.previous_roots().any(|entry| entry == &choice) {
            self.request_switch(choice.path.clone(), Some(choice), w, cx);
        }
    }

    pub(super) fn request_switch(
        &mut self,
        path: PathBuf,
        expected: Option<RecentRoot>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_action_allowed(cx) || self.explorer.root() == Some(&path) {
            return;
        }
        self.drain_autosaves(w, cx);
        if !self.any_dirty(cx) {
            self.read_workspace(path, expected, false, w, cx);
            return;
        }
        let comments = self.comment_drafts(cx);
        let notes = self.changed(cx) || self.tabs.parked.values().any(|d| d.changed(cx));
        if notes && !self.explorer.store.enabled() {
            Self::error(
                "Couldn’t switch workspaces",
                "Save your notes first. Local draft storage is unavailable.",
                w,
                cx,
            );
            return;
        }
        let name = path
            .file_name()
            .unwrap_or_else(|| path.as_os_str())
            .to_string_lossy();
        let (title, detail, action) = if comments.is_empty() {
            (
                format!("Keep unsaved drafts and switch to “{name}”?"),
                "Drafts stay in local recovery storage. Files on disk will be unchanged. You can reopen drafts from File → Recover Drafts.",
                "Keep Drafts and Switch",
            )
        } else {
            (
                format!("Discard unsaved PDF comments and switch to “{name}”?"),
                if notes {
                    "Note drafts will stay in local recovery storage. Unsaved PDF comments will be lost."
                } else {
                    "Discard removes the local recovery copies. Cancel to keep editing."
                },
                "Discard Comments and Switch",
            )
        };
        let response = w.prompt(
            if comments.is_empty() {
                PromptLevel::Info
            } else {
                PromptLevel::Warning
            },
            &title,
            Some(detail),
            &[PromptButton::new(action), PromptButton::cancel("Cancel")],
            cx,
        );
        self.busy = true;
        cx.spawn_in(w, async move |app, cx| {
            let answer = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                if matches!(answer, Ok(0))
                    && app.workspace_action_allowed(cx)
                    && app.comment_drafts(cx) == comments
                {
                    app.read_workspace(path, expected, true, w, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn comment_drafts(&self, cx: &App) -> Vec<crate::standalone::pdf::CommentDraft> {
        self.tabs
            .order()
            .filter_map(|id| self.pdf.draft(id, cx))
            .collect()
    }

    fn switch_revisions(&self, cx: &App) -> Option<Vec<(EntityId, obim_native_editor::Revision)>> {
        self.tabs
            .order()
            .map(|id| {
                let editor = self.tab_editor(id).read(cx);
                let input = &editor.input;
                (!input.held() && input.marked().is_none() && !editor.importing_files())
                    .then(|| (id, input.session.snapshot().revision))
            })
            .collect()
    }

    // Prepare everything while the old root and its watch remain live. Do
    // not release even a clean pane until the outgoing checkpoint succeeds.
    fn read_workspace(
        &mut self,
        path: PathBuf,
        expected: Option<RecentRoot>,
        keep: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(revisions) = self
            .switch_revisions(cx)
            .filter(|_| keep || !self.any_dirty(cx))
        else {
            Self::error(
                "Couldn’t switch workspaces",
                "Finish editing or importing files first.",
                w,
                cx,
            );
            return;
        };
        let comments = self.comment_drafts(cx);
        let checkpoint = self.checkpoint_for_switch(cx);
        let previous = w.focused(cx);
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        self.explorer.switching = Some(focus);
        self.busy = true;
        self.tabs.navigating.clear();
        self.explorer.cancel_open();
        cx.notify();
        let store = self.explorer.store.clone();
        let live = self.explorer.live;
        let job = cx.background_executor().spawn(async move {
            let folder = Folder::open(&path)?;
            if expected.is_some_and(|identity| RecentRoot::new(&folder) != identity) {
                return Err(io::Error::other(
                    "This folder has been replaced. Choose its new location explicitly.",
                ));
            }
            let loaded = LoadedFolder::read(folder, &store, live)?;
            // A tab carried between roots may still have its last recovery
            // image under the incoming root. Move ownership before reading it.
            checkpoint().map_err(|error| {
                io::Error::other(format!(
                    "Couldn’t save the current tabs and drafts. {error}"
                ))
            })?;
            let workspace = PreparedWorkspace::read(Some(&loaded.folder), &store);
            loaded.folder.check()?;
            Ok((loaded, workspace))
        });
        cx.spawn_in(w, async move |app, cx| {
            let prepared = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                app.explorer.switching = None;
                if let Some(previous) = previous {
                    w.focus(&previous, cx);
                }
                cx.notify();
                let (loaded, workspace) = match prepared {
                    Ok(result) => result,
                    Err(error) => {
                        Self::error("Couldn’t switch workspaces", &error.to_string(), w, cx);
                        return;
                    }
                };
                if app
                    .explorer
                    .folder
                    .as_ref()
                    .is_some_and(|old| old.same_root(&loaded.folder))
                {
                    return;
                }
                if !app.workspace_action_allowed(cx)
                    || (!keep && app.any_dirty(cx))
                    || app.comment_drafts(cx) != comments
                    || app.switch_revisions(cx).as_ref() != Some(&revisions)
                {
                    Self::error(
                        "Couldn’t switch workspaces",
                        "An edit or import is still in progress. Try again when it finishes.",
                        w,
                        cx,
                    );
                    return;
                }
                if let Err(error) = loaded.folder.check() {
                    Self::error("Couldn’t switch workspaces", &error.to_string(), w, cx);
                    return;
                }
                // Discard becomes final only after every outgoing draft and
                // the incoming folder have passed their last checks.
                if !comments.is_empty()
                    && !app.flush_decisions(
                        &app.workspace_focus(),
                        &comments.iter().map(|comment| comment.id).collect(),
                        cx,
                    )
                {
                    Self::error(
                        "Couldn’t remove the local PDF comments",
                        app.explorer.workspace_error.as_deref().unwrap_or_default(),
                        w,
                        cx,
                    );
                    return;
                }
                app.reset_window(w, cx);
                app.install_folder(loaded, w, cx);
                app.apply_workspace(workspace, w, cx);
                app.check_documents(false, |_| true, w, cx);
            });
        })
        .detach();
    }

    fn reset_window(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.chrome.clear_focus();
        self.chrome.errors.clear();
        self.inspector.stop_drag();
        self.explorer.invalidate_reads();
        self.explorer.failed = None;
        self.explorer.drag = None;
        self.explorer.pane_drop = None;
        self.explorer.clear_control();
        self.explorer.keyboard = false;
        self.explorer.section_drag = None;
        self.explorer.resize_origin = None;
        self.tasks.shown = false;
        let (file, session) = crate::standalone::Document::blank();
        self.details = Default::default();
        self.editor = Self::editor(&file, session, w, cx);
        self.watcher = Self::watch(&self.editor, w, cx);
        self.tabs = crate::standalone::tabs::Tabs::new(self.editor.entity_id(), &file, cx);
        self.file = file;
        self.show_document(w, cx);
    }
}
