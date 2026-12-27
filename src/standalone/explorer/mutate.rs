//! Serialize explorer writes with document transitions and bookmark edits. The
//! filesystem worker has no GPUI state. Commit its result and the new tree together.
use super::{
    AppView, Explorer, Folder, Item,
    directory::{self, Active, Destination, Mutation, NoteKey},
    tree::{Listing, listing},
};
use crate::standalone::{Document, daily};
use gpui::{prelude::*, *};
use obim_native_editor::surface::PlainTextEditor;
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

struct Refresh {
    result: Mutation,
    created: Vec<PathBuf>,
    reverted_day: Option<daily::Creation>,
    dirs: HashMap<PathBuf, Listing>,
    bookmarks: io::Result<Vec<Arc<Path>>>,
}

impl Refresh {
    fn read(root: &Folder, expanded: HashSet<PathBuf>, result: Mutation) -> Self {
        let changes = &result.changes;
        let mut open = expanded
            .iter()
            .filter_map(|dir| changes.path(dir).map(|p| p.into_owned()))
            .collect::<HashSet<_>>();
        open.insert(PathBuf::new());
        for (_, path) in &changes.0 {
            if let Some(path) = path {
                open.extend(path.ancestors().skip(1).map(Path::to_owned));
            }
        }
        let dirs = open
            .iter()
            .filter(|dir| dir.ancestors().skip(1).all(|p| open.contains(p)))
            .map(|dir| (dir.clone(), listing(root.scan(dir))))
            .collect();
        Self {
            result,
            created: Vec::new(),
            reverted_day: None,
            dirs,
            bookmarks: root.bookmarks(),
        }
    }
}

impl Explorer {
    fn reconcile(&mut self, update: Refresh) {
        let changes = &update.result.changes;
        self.tree.remap(changes);
        for path in [&mut self.daily_directory, &mut self.task_directory] {
            if let Some(next) = changes.path(path) {
                *path = next.into_owned();
            }
        }
        self.tree.dirs = update.dirs;
        self.current = self.current.as_ref().and_then(|path| changes.map(path));
        self.reveal = None;
        let mut seen = HashSet::new();
        self.recent = self
            .recent
            .iter()
            .filter_map(|p| changes.map(p))
            .filter(|p| seen.insert(p.clone()))
            .collect();
        self.bookmarks = self
            .bookmarks
            .iter()
            .filter_map(|p| changes.map(p))
            .collect();
        self.bookmark_revision += 1;
        self.apply_bookmarks(update.bookmarks);
        self.refresh_error = self
            .tree
            .dirs
            .get(Path::new(""))
            .and_then(|r| r.as_ref().err())
            .cloned();
    }
}

impl AppView {
    pub(super) fn copy_files(
        &mut self,
        input: directory::Transfer,
        destination: Destination,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.begin_operation("Copying files…", w, cx) else {
            return;
        };
        let mut expanded = self.explorer.tree.expanded.clone();
        let job = cx.background_executor().spawn(async move {
            let copied = folder.copy(input, destination)?;
            for path in &copied.paths {
                expanded.extend(
                    path.ancestors()
                        .skip(1)
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(Path::to_owned),
                );
            }
            let result = Mutation {
                changes: Default::default(),
                active: Default::default(),
                warning: (!copied.errors.is_empty()).then(|| copied.errors.join("\n")),
            };
            let mut refresh = Refresh::read(&folder, expanded, result);
            refresh.created = copied.paths;
            Ok(refresh)
        });
        self.observe_operation(job, "Couldn’t copy the selection", w, cx);
    }

    pub(super) fn begin_operation(
        &mut self,
        message: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Folder>> {
        let panel = &mut self.explorer;
        if self.busy || panel.opening.is_some() {
            return None;
        }
        if panel.bookmark_busy {
            Self::error(
                "Bookmarks are being saved",
                "Try again when the bookmark change has finished.",
                w,
                cx,
            );
            return None;
        }
        let folder = panel.folder.clone()?;
        let editor = self.editor.read(cx);
        if editor.input.marked().is_some()
            || editor.importing_files()
            || self.tabs.parked.values().any(|d| {
                let e = d.editor.read(cx);
                e.input.marked().is_some() || e.importing_files()
            })
        {
            Self::error(
                "Finish editing first",
                "Wait for file imports and finish composing text before continuing.",
                w,
                cx,
            );
            return None;
        }
        self.busy = true;
        panel.cancel_open();
        self.tabs.navigating.clear();
        panel.invalidate_reads();
        panel.mutating = Some(message);
        w.focus(&panel.focus, cx);
        cx.notify();
        Some(folder)
    }

    pub(super) fn relocate(
        &mut self,
        items: Vec<Item>,
        target: Destination,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.begin_operation("Updating files and links…", w, cx) else {
            return;
        };
        if let [item] = &items[..]
            && !self.explorer.tree.selected.contains(&item.path)
        {
            self.explorer.tree.select(item.path.clone(), false, false);
        }
        let active = self
            .document_tabs()
            .filter_map(|id| {
                let file = self.tab_file(id);
                let editor = self.tab_editor(id);
                let key = if file.draft_in(Some(&folder)) {
                    NoteKey::Draft(file.id)
                } else if file.existed {
                    NoteKey::File(file.path.as_ref()?.strip_prefix(&folder.path).ok()?.into())
                } else {
                    return None;
                };
                let session = &editor.read(cx).input.session;
                Some(Active {
                    key,
                    saved: file.saved(),
                    snapshot: session.snapshot(),
                    read_only: session.is_read_only(),
                })
            })
            .collect::<Vec<_>>();
        let expanded = self.explorer.tree.expanded.clone();
        let job = cx.background_executor().spawn(async move {
            let result = folder.relocate(&items, target, active)?;
            Ok(Refresh::read(&folder, expanded, result))
        });
        self.observe_operation(job, "Couldn’t move the selection", w, cx);
    }

    pub(super) fn confirm_trash(
        &mut self,
        items: Vec<Item>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trash_selection(items, Folder::trash, w, cx);
    }

    pub(in crate::standalone) fn undo_day_creation(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.undo_day_with(Folder::trash_created_day, w, cx);
    }

    pub(super) fn undo_day_with(
        &mut self,
        dispose: impl FnOnce(&Folder, &daily::Creation) -> io::Result<Mutation> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.undoable_day(cx).is_none()
            || !self.can_change_tab(cx)
            || self.chrome.sheet_open()
            || self.explorer.picker_open()
            || self.external.reviewing()
        {
            return;
        }
        let Some(folder) = self.begin_operation("Undoing daily note creation…", w, cx) else {
            return;
        };
        let day = self
            .explorer
            .created_day
            .take()
            .expect("checked daily creation");
        self.explorer.checking_days = None;
        let expanded = self.explorer.tree.expanded.clone();
        let job = cx.background_executor().spawn(async move {
            let result = dispose(&folder, &day)?;
            let mut update = Refresh::read(&folder, expanded, result);
            update.reverted_day = Some(day);
            Ok(update)
        });
        self.observe_operation(job, "Couldn’t undo daily note creation", w, cx);
    }

    pub(super) fn trash_selection(
        &mut self,
        items: Vec<Item>,
        dispose: impl FnOnce(&Folder, directory::Trash) -> io::Result<Mutation> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = directory::roots(&items);
        if items.is_empty() {
            return;
        }
        let Some(folder) = self.begin_operation("Checking selection…", w, cx) else {
            return;
        };
        let label = if items.len() == 1 {
            format!(
                "“{}”",
                items[0]
                    .physical()
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            )
        } else {
            format!("{} items", items.len())
        };
        let title = format!("Move {label} to Trash?");
        let detail = format!(
            "This includes folder contents and companion PDF notes. Unsaved text will stay open as an untitled draft.{}",
            self.reminder_trash_warning()
        );
        let worker = folder.clone();
        let check = cx
            .background_executor()
            .spawn(async move { worker.prepare_trash(&items) });
        cx.spawn_in(w, async move |app, cx| {
            let plan = match check.await {
                Ok(plan) => plan,
                Err(e) => {
                    let _ = app.update_in(cx, |app, w, cx| {
                        app.operation_error("Couldn’t move the selection to Trash", e, w, cx)
                    });
                    return;
                }
            };
            let Ok(response) = app.update_in(cx, |_, w, cx| {
                w.prompt(
                    PromptLevel::Warning,
                    &title,
                    Some(&detail),
                    &[
                        PromptButton::cancel("Cancel"),
                        PromptButton::new("Move to Trash"),
                    ],
                    cx,
                )
            }) else {
                return;
            };
            let choice = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if !matches!(choice, Ok(1)) {
                    app.busy = false;
                    app.explorer.mutating = None;
                    app.rescan(false, w, cx);
                    cx.notify();
                    return;
                }
                if app.tabs.order().any(|id| {
                    app.pdf.draft(id, cx).is_some()
                        && app
                            .tab_file(id)
                            .resource()
                            .and_then(|path| path.strip_prefix(&folder.path).ok())
                            .is_some_and(|path| plan.contains(path))
                }) {
                    app.operation_error(
                        "Finish the PDF comment first",
                        io::Error::other(
                            "Save or cancel the comment before moving this selection to Trash.",
                        ),
                        w,
                        cx,
                    );
                    return;
                }
                if let Err(error) = app.stage_reminder_trash(|path| plan.contains(path), cx) {
                    app.operation_error("Couldn’t record Reminders changes", error, w, cx);
                    return;
                }
                app.explorer.mutating = Some("Moving to Trash…");
                let expanded = app.explorer.tree.expanded.clone();
                let job = cx.background_executor().spawn(async move {
                    let result = dispose(&folder, plan)?;
                    Ok(Refresh::read(&folder, expanded, result))
                });
                app.observe_operation(job, "Couldn’t move the selection to Trash", w, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn observe_operation(
        &mut self,
        job: Task<io::Result<Refresh>>,
        title: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| match result {
                Ok(update) => app.finish_operation(update, w, cx),
                Err(e) => app.operation_error(title, e, w, cx),
            });
        })
        .detach();
    }

    fn operation_error(
        &mut self,
        title: &str,
        error: io::Error,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        self.explorer.mutating = None;
        self.finish_reminder_trash(|_| false, w, cx);
        if let Some(edit) = &mut self.explorer.creation {
            edit.error = Some(error.to_string());
            edit.field.update(cx, |editor, cx| editor.focus(w, cx));
        } else {
            Self::error(title, &error.to_string(), w, cx);
        }
        self.rescan(false, w, cx);
        cx.notify();
    }

    fn finish_operation(&mut self, mut update: Refresh, w: &mut Window, cx: &mut Context<Self>) {
        self.busy = false;
        self.explorer.mutating = None;
        self.finish_reminder_trash(|path| update.result.changes.map(path).is_none(), w, cx);
        let title = self
            .explorer
            .creation
            .take()
            .is_some_and(|edit| edit.header.is_some());
        let mut warning = update.result.warning.take();
        let reverted_day = update.reverted_day.take();
        if let Some(root) = self.explorer.root().map(Path::to_owned) {
            let leaders = if let Some(day) = &reverted_day {
                if !self.restore_empty_day(day, w, cx) {
                    warning = Some("The daily note was moved to Trash. A new edit is still open. Use Save As to keep it.".into());
                }
                Vec::new()
            } else {
                self.tabs.remap_closed(&root, |path| {
                    update.result.changes.path(path).map(|p| p.into_owned())
                });
                self.document_tabs().collect::<Vec<_>>()
            };
            let mut closed = Vec::new();
            for id in leaders {
                let editor = self.tab_editor(id).clone();
                let file = if id == self.editor.entity_id() {
                    &mut self.file
                } else {
                    &mut self.tabs.parked.get_mut(&id).unwrap().file
                };
                if update_open_note(&root, file, &editor, &mut update.result, &mut warning, cx) {
                    self.publish_file(id, w, cx);
                } else {
                    for view in self.doc_views(id) {
                        if self.pdf.draft(view, cx).is_some() {
                            warning = Some("The original PDF is unavailable. Copy your unsaved comment before closing its tab.".into());
                        } else {
                            closed.push(view);
                        }
                    }
                }
            }
            let close_current = closed.contains(&self.editor.entity_id());
            for id in closed {
                if id != self.editor.entity_id() {
                    self.tabs.forget(id)
                }
            }
            if close_current {
                self.present(Document::blank(), None, false, w, cx);
            }
            if !update.result.changes.0.is_empty() {
                self.flush_workspace(&self.workspace_focus(), cx);
            }
            w.set_window_title(&self.current_name());
            w.set_document_path(self.file.resource());
            w.set_window_edited(self.any_dirty(cx));
        }
        let created = std::mem::take(&mut update.created);
        if !update.result.changes.0.is_empty() {
            self.remap_reminder_files(|path| update.result.changes.map(path));
            self.tasks
                .remap_files(|path| update.result.changes.map(path));
        }
        self.explorer.reconcile(update);
        self.refresh_picker(w, cx);
        for path in &created {
            self.explorer.tree.expand_parents(path);
        }
        self.explorer.remember_session();
        if title || reverted_day.is_some() || !self.explorer.shown {
            self.return_to_editor(w, cx);
        } else {
            self.explorer.keyboard = true;
            w.focus(&self.explorer.focus, cx);
        }
        self.project(cx);
        for (index, path) in created.into_iter().enumerate() {
            self.explorer.tree.select(path.into(), false, index > 0);
        }
        self.explorer.show_cursor();
        if self.explorer.refresh_again {
            self.rescan(false, w, cx);
        } else {
            self.refresh_tasks(w, cx);
        }
        if let Some(warning) = warning {
            Self::error("Check the updated files", &warning, w, cx);
        }
        cx.notify();
    }
}

// An operation can rewrite links in several open buffers in one transaction.
// Disk baselines and live edits are paired with the original relative path.
// False means a clean document was removed and its tab can be released.
fn update_open_note(
    root: &Path,
    file: &mut Document,
    editor: &Entity<PlainTextEditor>,
    result: &mut Mutation,
    warning: &mut Option<String>,
    cx: &mut App,
) -> bool {
    if let Some(preview) = &mut file.preview {
        if let Ok(path) = preview.path.strip_prefix(root) {
            let Some(next) = result.changes.path(path) else {
                return false;
            };
            if next != path {
                if let Err(error) = preview.relocate(root.join(next)) {
                    *warning = Some(error.to_string());
                    return false;
                }
                file.parent_id = Some(preview.parent);
            }
        }
        return true;
    }
    if let Some(pdf) = &mut file.pdf {
        if let Ok(path) = pdf.source.path.strip_prefix(root) {
            let Some(next) = result.changes.path(path) else {
                return false;
            };
            if next != path {
                let next = root.join(next);
                if let Err(error) = pdf.relocate(next) {
                    *warning = Some(error.to_string());
                    return false;
                }
                file.parent_id = Some(pdf.source.parent);
            }
        }
        return true;
    }
    if let Some(path) = file
        .empty_day
        .as_ref()
        .and_then(|p| p.strip_prefix(root).ok())
    {
        let Some(next) = result.changes.path(path) else {
            return false;
        };
        if next != path {
            file.empty_day = Some(root.join(next));
        }
        return true;
    }
    let apply = |a: directory::ActiveUpdate, cx: &mut App, warning: &mut Option<String>| {
        if editor
            .update(cx, |e, cx| e.repair_links(a.revision, a.edits, cx))
            .is_err()
        {
            *warning = Some(
                "An open draft changed during the move. Check its links before saving.".into(),
            );
        }
        a.saved
    };
    if file.is_untitled_note() {
        if let Some(update) = result.active.remove(&NoteKey::Draft(file.id)) {
            apply(update, cx, warning);
        }
        return true;
    }
    let Some(path) = file.path.as_deref().and_then(|p| p.strip_prefix(root).ok()) else {
        return true;
    };
    if let Some(next) = result.changes.path(path) {
        let update = result.active.remove(&NoteKey::File(path.into()));
        if next != path || update.is_some() {
            let new_path = root.join(next);
            let saved = update.map(|a| apply(a, cx, warning));
            file.relocated(new_path, saved);
            editor.update(cx, |e, cx| e.set_note_path(file.path.as_deref(), cx));
        }
    } else {
        let e = editor.read(cx);
        if !e.importing_files() && !file.dirty(&e.input.session.snapshot()) {
            return false;
        }
        // Preserve the draft, without silently recreating a trashed file.
        file.recovery = Some(crate::standalone::disk::Recovery::Detached(file.name()));
        file.existed = false;
        file.path = None;
        file.parent_id = None;
        file.sample = false;
        editor.update(cx, |e, cx| e.set_note_path(None, cx));
    }
    true
}
