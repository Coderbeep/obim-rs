//! Serialize board writes with document transitions. Source and board layout
//! have separate success states. An order failure must never retry creation.
mod dependencies;
mod projects;
pub(super) use projects::ProjectRecovery;

use super::*;
use crate::standalone::{
    Document,
    disk::Recovery,
    explorer::{Folder, Store},
};
use board::{OrderEdit, ProjectEdit};
use obim_native_editor::ViewChange;

pub(super) enum Write {
    New {
        title: String,
        source: String,
        project: String,
    },
    Note(Arc<TaskNote>, Change),
    Undo(Arc<TaskNote>, Change, Option<board::RemovedPin>),
    Layout,
    Project(ProjectEdit),
    Trash(Arc<TaskNote>),
}

/// The journal may replay only the owning note's unpin and guarded order,
/// never an arbitrary pin target or a project edit.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::standalone) struct PendingLayout {
    path: Key,
    status: Status,
    stage: Stage,
    project: String,
    unpin: bool,
    order: Option<OrderEdit>,
}

impl PendingLayout {
    pub(in crate::standalone) fn matches(&self, source: &str) -> bool {
        note::parse(self.path.clone(), source, SystemTime::now()).is_some_and(|task| {
            task.issues.is_empty()
                && task.status == self.status
                && task.fields.stage == self.stage
                && task.fields.project == self.project
        })
    }

    pub(in crate::standalone) fn valid(&self) -> bool {
        (self.unpin || self.order.is_some())
            && self
                .order
                .as_ref()
                .is_none_or(|order| order.valid_for(&self.path))
    }
}

impl Tasks {
    pub(in crate::standalone) fn forget_pending(&mut self, path: Option<&Path>) {
        self.pending_layout
            .retain(|_, p| Some(p.path.as_ref()) != path);
    }

    /// Follow Files operations without publishing a layout change for a dirty
    /// task. Its completion and order still depend on the next explicit Save.
    pub(in crate::standalone) fn remap_files(&mut self, map: impl Fn(&Key) -> Option<Key>) {
        self.cursor = self.cursor.as_ref().and_then(&map);
        self.pending_reveal = self.pending_reveal.as_ref().and_then(&map);
        if let Some((path, timer)) = self.agenda_highlight.take() {
            self.agenda_highlight = map(&path).map(|p| (p, timer));
        }
        self.remap_draft_paths(&map);
        if let Some(origin) = self.origin.as_mut() {
            origin.remap(&map);
        }
        self.hovered = None;
        self.undo.retain(|notice| notice.unchanged_path(&map));
        self.created_outside = self
            .created_outside
            .take()
            .and_then(|(path, message)| map(&path).map(|p| (p, message)));
        self.prefs.expanded = self.prefs.expanded.iter().filter_map(&map).collect();
        if let Some(recovery) = &mut self.recovery {
            recovery.remap(&map);
        }
        self.pending_layout.retain(|_, pending| {
            let Some(path) = map(&pending.path) else {
                return false;
            };
            let pending = Arc::make_mut(pending);
            pending.path = path;
            if let Some(order) = &mut pending.order {
                order.original = order.original.iter().filter_map(&map).collect();
                order.next = order.next.iter().filter_map(&map).collect();
            }
            true
        });
        self.loaded = false;
    }
}

impl AppView {
    pub(in crate::standalone) fn pending_task_layout(
        &self,
        file: &Document,
    ) -> Option<Arc<PendingLayout>> {
        let pending = self.tasks.pending_layout.get(&file.id)?;
        (matches!(file.recovery, None | Some(Recovery::Draft))
            && Self::note_key(file, self.explorer.root()?)? == pending.path)
            .then(|| pending.clone())
    }

    pub(in crate::standalone) fn restore_task_layout(
        &mut self,
        file: &Document,
        layout: Option<(String, Arc<PendingLayout>)>,
    ) {
        if let Some((workspace, pending)) = layout
            && file.recovery == Some(Recovery::Draft)
            && let Some(folder) = self.explorer.folder.as_deref()
            && workspace == Store::workspace_name(Some(folder))
            && Self::note_key(file, &folder.path).as_ref() == Some(&pending.path)
        {
            self.tasks.pending_layout.insert(file.id, pending);
        }
    }

    // Board edits in an already dirty note are ordinary undoable commands.
    // Only settle their corresponding layout if those fields reached disk.
    pub(in crate::standalone) fn finish_task_save(
        &mut self,
        id: EntityId,
        path: Option<Key>,
        new_path: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doc = self.tab_file(id).id;
        let Some(pending) = self.tasks.pending_layout.remove(&doc) else {
            return;
        };
        if new_path || path.as_ref() != Some(&pending.path) {
            return;
        }
        let Some(folder) = self.explorer.folder.as_ref() else {
            return;
        };
        let source = self.tab_editor(id).read(cx).input.text();
        if Self::note_key(self.tab_file(id), &folder.path).as_ref() != Some(&pending.path)
            || !pending.matches(&source)
        {
            return;
        }
        let pending = Arc::unwrap_or_clone(pending);
        match folder.save_task_layout_with_undo(LayoutChange {
            pin: pending.unpin.then_some((pending.path.clone(), false)),
            order: pending.order,
            project: None,
        }) {
            Ok(Some(pin)) => self.note_removed_pin(&pending.path, &source, pin),
            Ok(None) => {}
            Err(e) => Self::error(
                "Note saved. Couldn’t update the task board layout.",
                &e.to_string(),
                w,
                cx,
            ),
        }
    }

    pub(in crate::standalone) fn confirm_trash_task(
        &mut self,
        task: Arc<TaskNote>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tasks.editing() || self.explorer.opening.is_some() {
            return;
        }
        self.tasks.popup = None;
        if self
            .open_note_id(&task.path)
            .is_some_and(|id| self.protected_task(id, cx))
        {
            self.tasks.error = Some(
                "Save this note and turn off read-only mode before moving it to Trash.".into(),
            );
            cx.notify();
            return;
        }
        self.explorer.cancel_open();
        self.busy = true;
        cx.notify();
        let response = w.prompt(
            PromptLevel::Warning,
            &format!("Move “{}” to Trash?", task.fields.title),
            Some(&format!(
                "This moves the entire note {} and its subtasks to the Mac’s Trash.{}",
                task.path.display(),
                self.reminder_trash_warning()
            )),
            &[
                PromptButton::cancel("Cancel"),
                PromptButton::new("Move to Trash"),
            ],
            cx,
        );
        cx.spawn_in(w, async move |app, cx| {
            let choice = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                if matches!(choice, Ok(1)) {
                    app.write_task(Write::Trash(task), LayoutChange::default(), w, cx);
                } else {
                    app.focus_tasks(w, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn change_task(
        &mut self,
        task: Arc<TaskNote>,
        change: Change,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.write_task(Write::Note(task, change), LayoutChange::default(), w, cx);
    }

    pub(super) fn pin_task(&mut self, task: &TaskNote, w: &mut Window, cx: &mut Context<Self>) {
        if task.status != Status::Open
            || !task.issues.is_empty()
            || self.tasks.index.layout_error.is_some()
        {
            return;
        }
        let pin = !self.tasks.is_pinned(&task.path);
        self.write_task(
            Write::Layout,
            LayoutChange {
                pin: Some((task.path.clone(), pin)),
                ..Default::default()
            },
            w,
            cx,
        );
    }

    pub(super) fn move_to_project(
        &mut self,
        task: Arc<TaskNote>,
        project: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if task.fields.project.to_lowercase() == project.to_lowercase() {
            return;
        }
        let mut fields = task.fields.clone();
        fields.project = project.to_owned();
        let layout = self.task_order(&task, project, task.column(), Insertion::First);
        self.write_task(Write::Note(task, Change::Fields(fields)), layout, w, cx);
    }

    fn task_order(
        &self,
        task: &TaskNote,
        project: &str,
        stage: Stage,
        insertion: Insertion<'_>,
    ) -> LayoutChange {
        let reorder = self.tasks.prefs.manual()
            && stage != Stage::Done
            && self.tasks.index.layout_error.is_none();
        LayoutChange {
            order: reorder.then(|| OrderEdit {
                original: self.tasks.index.layout.order.clone(),
                next: self.tasks.view.order_after(task, project, stage, insertion),
            }),
            ..Default::default()
        }
    }

    pub(super) fn move_task(
        &mut self,
        task: Arc<TaskNote>,
        stage: Stage,
        insertion: Insertion<'_>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .tasks
            .view
            .ordered
            .iter()
            .any(|entry| entry.path == task.path && entry.version == task.version)
        {
            return;
        }
        let layout = self.task_order(&task, &task.fields.project, stage, insertion);
        let write = if task.column() == stage {
            if layout.order.is_none() {
                return;
            }
            // Compare positions in the visible lane. A no-op drop must not
            // shift closed or hidden notes in the canonical sequence.
            let lane = &self.tasks.view.groups[stage as usize].tasks;
            let position = lane.iter().position(|t| t.path == task.path);
            let destination = match insertion {
                Insertion::First => 0,
                Insertion::Last => lane.len().saturating_sub(1),
                Insertion::Before(path) => lane
                    .iter()
                    .filter(|t| t.path != task.path)
                    .take_while(|t| t.path.as_ref() != path)
                    .count(),
            };
            if position.is_none_or(|i| i == destination) {
                return;
            }
            Write::Layout
        } else {
            Write::Note(task, Change::Move(stage))
        };
        self.write_task(write, layout, w, cx);
    }

    fn protected_task(&self, id: EntityId, cx: &App) -> bool {
        self.doc_views(id).any(|view| {
            let editor = self.tab_editor(view).read(cx);
            self.tab_changed(view, cx) || editor.input.session.is_read_only() || editor.input.held()
        })
    }

    pub(in crate::standalone) fn change_open_task(
        &mut self,
        id: EntityId,
        task: &TaskNote,
        change: &Change,
        cx: &mut Context<Self>,
    ) -> io::Result<bool> {
        self.change_open_task_source(id, task, change, cx)
            .map(|(saved, ..)| saved)
    }

    fn change_open_task_source(
        &mut self,
        id: EntityId,
        task: &TaskNote,
        change: &Change,
        cx: &mut Context<Self>,
    ) -> io::Result<(bool, String, String)> {
        let source = self.tab_editor(id).read(cx).input.text();
        let next = change.apply(task, &source, note::today())?;
        if !self.tab_changed(id, cx) {
            let folder = self.explorer.folder.as_ref().unwrap();
            let (_, disk) = folder.read_bounded_note(&task.path, None, note::MAX_BYTES as u64)?;
            task.verify(&disk.snapshot().text().to_string())?;
        }
        let saved = self.change_open_note(id, &source, &next, None, cx)?;
        Ok((saved, source, next))
    }

    /// A board edit may remain in an existing draft. An agent edit must
    /// supply the reviewed disk baseline and commit the exact draft it read.
    pub(in crate::standalone) fn change_open_note(
        &mut self,
        id: EntityId,
        source: &str,
        next: &str,
        reviewed: Option<&crate::standalone::disk::Version>,
        cx: &mut Context<Self>,
    ) -> io::Result<bool> {
        if self.tab_importing(id, cx) {
            return Err(io::Error::other(
                "Wait for the attachment import to finish.",
            ));
        }
        let was_dirty = self.tab_changed(id, cx);
        let editor = self.tab_editor(id).clone();
        let input = &editor.read(cx).input;
        if input.held() {
            return Err(io::Error::other(
                "Finish the current edit before changing tasks.",
            ));
        }
        if input.session.is_read_only() {
            return Err(io::Error::other(
                "Turn off read-only mode before changing this task.",
            ));
        }
        let before = input.session.snapshot();
        if reviewed.is_some() && before.text() != source {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        let revision = before.revision;
        let edit = Self::task_edit(source, next);
        let saved = if was_dirty && reviewed.is_none() {
            None
        } else {
            // Stage the same edit on a copy-on-write snapshot. A refused
            // write must leave live text, selections and Undo untouched.
            let folder = self.explorer.folder.as_ref().unwrap();
            if reviewed.is_some_and(|disk| self.tab_file(id).saved != disk.text.as_str()) {
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            let staged = ViewChange::from_external(before, std::slice::from_ref(&edit))
                .map_err(io::Error::other)?;
            if !input.session.can_receive_view_change(&staged) {
                return Err(io::Error::other(
                    "This note changed. Refresh the board and try again.",
                ));
            }
            let file = if id == self.editor.entity_id() {
                &mut self.file
            } else {
                &mut self.tabs.parked.get_mut(&id).unwrap().file
            };
            if let Some(disk) = reviewed {
                file.save_reviewed(staged.snapshot(), disk, |_| folder.check())?;
            } else {
                file.save_with(staged.snapshot(), None, |_| folder.check())?;
            }
            Some(file)
        };
        // No event can interleave the checked write and this host command.
        // Use the ordinary edit path to preserve this view's Undo history.
        if next != source {
            editor
                .update(cx, |e, cx| e.apply_host_edit(revision, edit, cx))
                .map_err(io::Error::other)?;
        }
        if let Some(file) = saved {
            file.saved = editor.read(cx).input.session.snapshot().text().clone();
            if let Some(path) = &file.path {
                self.explorer.saved_identity(path);
            }
        }
        Ok(!was_dirty)
    }

    pub(super) fn task_write_error(
        &mut self,
        error: io::Error,
        undoing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Undo is also offered over an ordinary editor. If the task surfaces
        // were dismissed, their inline errors would be invisible.
        if undoing && !self.tasks.shown && !self.calendar_visible() && self.tasks.form.is_none() {
            Self::error("Undo failed", &error.to_string(), w, cx);
        } else if self
            .tasks
            .form
            .as_ref()
            .is_some_and(|form| form.blockers.pending().any(|(_, task)| task.id.is_none()))
        {
            self.tasks.error = Some(format!(
                "{error} Any task IDs already added will be reused on retry."
            ));
        } else {
            self.tasks.error = Some(error.to_string());
        }
    }

    pub(super) fn write_task(
        &mut self,
        write: Write,
        layout: LayoutChange,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An event from another card must never finish the active draft.
        if !self.tasks.editing() {
            self.commit_task(write, layout, w, cx);
        }
    }

    fn finish_task_write(
        &mut self,
        appended: Option<Arc<TaskNote>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = appended.filter(|after| {
            self.tasks.form.as_ref().is_some_and(|form| {
                form.inline()
                    && form.subtask()
                    && form
                        .task
                        .as_ref()
                        .is_some_and(|before| before.path == after.path)
            })
        });
        self.finish_task_form(w, cx);
        // Keep Add subtask ready for another entry. The next edit must
        // verify exactly what this append wrote, even before a rescan.
        if let Some(after) = next {
            let stage = after.fields.stage;
            self.task_form(Some(after), stage, true, w, cx);
        }
    }

    pub(super) fn commit_task(
        &mut self,
        write: Write,
        mut layout: LayoutChange,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() {
            return;
        }
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        self.explorer.cancel_open();
        self.tasks.popup = None;
        self.tasks.error = None;
        if matches!(write, Write::Project(_)) && self.tasks.recovery.is_some() {
            self.tasks.error = Some("Finish or dismiss the previous project change first.".into());
            cx.notify();
            return;
        }
        let created_stage = match &write {
            Write::New { .. } => self.tasks.form.as_ref().map(|form| form.stage),
            _ => None,
        };
        let placement = created_stage.and_then(|_| self.tasks.new_task_placement());
        let mut current = false;
        let mut saved_undo = None;
        let mut appended_open = None;
        let trash_tab = match &write {
            Write::Trash(task) => self.open_note_id(&task.path),
            _ => None,
        };
        if trash_tab.is_some_and(|id| self.protected_task(id, cx)) {
            self.tasks.error =
                Some("The open note changed. Review it before moving it to Trash.".into());
            cx.notify();
            return;
        }
        let undoing = matches!(&write, Write::Undo(..));
        if let Write::Note(task, change) | Write::Undo(task, change, _) = &write {
            let closes = task.status == Status::Open
                && matches!(
                    change,
                    Change::Status(Status::Done | Status::Cancelled) | Change::Move(Stage::Done)
                );
            if closes && self.tasks.is_pinned(&task.path) {
                layout.pin = Some((task.path.clone(), false));
            }
            if let Some(id) = self.open_note_id(&task.path) {
                let changed = self.change_open_task_source(id, task, change, cx).map(
                    |(saved, original, source)| {
                        if matches!(change, Change::Append(_)) {
                            appended_open =
                                note::parse(task.path.clone(), &source, SystemTime::now())
                                    .map(Arc::new);
                        } else {
                            saved_undo = undo::Saved::capture(task, change, &original, &source);
                        }
                        saved
                    },
                );
                match changed {
                    Ok(true) => {
                        self.publish_file(id, w, cx);
                        self.flush_workspace(&self.workspace_focus(), cx);
                        current = true;
                    }
                    Ok(false) => {
                        self.publish_views(id, w, cx);
                        // This remains an ordinary unsaved editor command. No
                        // layout changes should leak if the draft is discarded.
                        if layout.pin.is_some() || layout.order.is_some() {
                            let text = self.tab_editor(id).read(cx).input.text();
                            if let Some(after) =
                                note::parse(task.path.clone(), &text, SystemTime::now())
                            {
                                self.tasks.pending_layout.insert(
                                    self.tab_file(id).id,
                                    Arc::new(PendingLayout {
                                        path: task.path.clone(),
                                        status: after.status,
                                        stage: after.fields.stage,
                                        project: after.fields.project,
                                        unpin: layout.pin.is_some(),
                                        order: layout.order,
                                    }),
                                );
                            }
                        }
                        if let Some(saved) = saved_undo {
                            self.offer_task_undo(saved, cx);
                        }
                        let calendar = self
                            .tasks
                            .form
                            .as_ref()
                            .is_some_and(|form| form.calendar.is_some());
                        self.finish_task_write(appended_open, w, cx);
                        if self.tasks.shown
                            && !calendar
                            && let Change::Fields(fields) = change
                            && fields.project != task.fields.project
                        {
                            self.tasks.prefs.project = fields.project.clone();
                            self.update_view(cx);
                        } else {
                            self.project_tasks(cx);
                        }
                        return;
                    }
                    Err(e) => {
                        self.task_write_error(e, undoing, w, cx);
                        self.refresh_tasks(w, cx);
                        cx.notify();
                        return;
                    }
                }
            }
        }
        if let Write::Trash(task) = &write
            && let Err(error) = self.stage_reminder_trash(|path| *path == task.path, cx)
        {
            self.tasks.error = Some(error.to_string());
            cx.notify();
            return;
        }
        self.busy = true;
        if self.tasks.editing() {
            // Freeze the submitted inputs without focusing the note behind
            // the modal, or the board when it is not mounted.
            w.blur(cx);
        }
        cx.notify();
        let tasks_directory = self.explorer.task_directory.clone();
        let source = created_stage.and_then(|_| self.tasks.form.as_ref()?.source_guard(&self.file));
        let job = cx.background_executor().spawn(async move {
            let result = source
                .map_or(Ok(None), |guard| guard.check(&folder, &tasks_directory))
                .and_then(|reserved| {
                    publish(
                        &folder,
                        &tasks_directory,
                        write,
                        layout,
                        current,
                        placement,
                        reserved.as_deref(),
                    )
                });
            (folder, result)
        });
        cx.spawn_in(w, async move |app, cx| {
            let (folder, result) = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                // A new folder owns its own busy state and error surfaces.
                if !app
                    .explorer
                    .folder
                    .as_ref()
                    .is_some_and(|root| Arc::ptr_eq(root, &folder))
                {
                    return;
                }
                app.busy = false;
                app.finish_reminder_trash(|_| result.is_ok(), w, cx);
                if let Some(id) = trash_tab
                    && result.is_ok()
                    && !app.tab_changed(id, cx)
                {
                    let views = app.doc_views(id).collect::<Vec<_>>();
                    for &view in &views {
                        if view != app.editor.entity_id() {
                            app.tabs.forget(view);
                        }
                    }
                    if views.contains(&app.editor.entity_id()) {
                        app.present(crate::standalone::Document::blank(), None, true, w, cx);
                        app.tasks.shown = true;
                    } else {
                        app.bind_resources(cx);
                        app.tabs.reveal(app.editor.entity_id());
                    }
                }
                let state = &mut app.tasks;
                match result {
                    Ok(Published {
                        mut project,
                        warning,
                        created,
                        trashed,
                        undo,
                        removed_pin,
                        appended,
                    }) => {
                        // Board and Calendar use their own Trash worker.
                        // Invalidate before any rescan can see a new file
                        // at the old name, even if its contents are identical.
                        if let Some(removed) = trashed {
                            state.remap_files(|path| (*path != removed).then(|| path.clone()));
                        }
                        if let Some(message) = &warning
                            && state.capturing()
                        {
                            // A global capture closes over a note. There is
                            // no visible board banner for a layout conflict.
                            Self::error("Task layout not saved", message, w, cx);
                        }
                        state.error = warning;
                        if let Some(task) = created
                            && state.shown
                            && state
                                .form
                                .as_ref()
                                .is_none_or(|form| form.calendar.is_none())
                        {
                            state.created_outside = None;
                            let hidden = state
                                .view
                                .project(&task.fields.project)
                                .is_some_and(|p| p.hidden);
                            if hidden || !state.prefs.filters.matches(&task, note::today()) {
                                let reason = if hidden {
                                    "in a hidden project"
                                } else {
                                    "outside the current filters"
                                };
                                state.created_outside = Some((
                                    task.path.clone(),
                                    format!("Saved “{}” {reason}.", task.fields.title),
                                ));
                                project = None;
                            } else if state.form.as_ref().is_some_and(Form::is_inline_create) {
                                // Keep the other columns' scroll positions. Reveal the
                                // actual file after indexing, including numbered names.
                                state.pending_reveal = Some(task.path);
                                project = None;
                            }
                        }
                        if let Some(project) = project
                            && state.shown
                            && !state.preserve_capture_view()
                            && state
                                .form
                                .as_ref()
                                .is_none_or(|form| form.calendar.is_none())
                        {
                            if let Some(stage) = created_stage {
                                state.prefs.collapsed.remove(&stage);
                            }
                            state.prefs.project = project;
                            state.reset_scroll();
                            app.save_task_preferences();
                        }
                        if let Some(mut saved) = saved_undo.or(undo) {
                            saved.removed_pin = removed_pin;
                            app.offer_task_undo(saved, cx);
                        }
                        app.finish_task_write(appended_open.or(appended), w, cx);
                    }
                    Err(error) => {
                        app.task_write_error(error, undoing, w, cx);
                        if let Some(form) = &app.tasks.form {
                            form.items[0].1.update(cx, |field, cx| field.focus(w, cx));
                        }
                    }
                }
                app.refresh_files(w, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

// Keep the full sequence, including filtered and cancelled notes. The
// writer can only place the task after choosing a collision-free filename.
struct NewTaskPlacement {
    view: Projection,
    original: Vec<Key>,
}

impl Tasks {
    fn new_task_placement(&self) -> Option<NewTaskPlacement> {
        // With no other cards, there is nothing to order. Avoid creating
        // a layout file on an otherwise empty workspace.
        if self.index.layout_error.is_some() || self.view.ordered.is_empty() {
            return None;
        }
        Some(NewTaskPlacement {
            view: Projection {
                ordered: self.view.ordered.clone(),
                ..Default::default()
            },
            original: self.index.layout.order.clone(),
        })
    }
}

#[derive(Default)]
struct Published {
    project: Option<String>,
    warning: Option<String>,
    created: Option<TaskNote>,
    trashed: Option<Key>,
    undo: Option<undo::Saved>,
    removed_pin: Option<board::RemovedPin>,
    appended: Option<Arc<TaskNote>>,
}

fn publish(
    folder: &Folder,
    tasks_directory: &Path,
    mut write: Write,
    mut layout: LayoutChange,
    current: bool,
    placement: Option<NewTaskPlacement>,
    reserved: Option<&str>,
) -> io::Result<Published> {
    let mut result = Published::default();
    let restore = match &mut write {
        Write::Undo(_, _, pin) => pin.take(),
        _ => None,
    };
    match write {
        Write::New {
            title,
            source,
            project,
        } => {
            let path = folder.new_task_in(tasks_directory, &title, &source, reserved)?;
            result.created = note::parse(path, &source, SystemTime::now());
            if let (Some(slot), Some(created)) = (placement, &result.created) {
                layout.order = Some(OrderEdit {
                    original: slot.original,
                    next: slot.view.order_after(
                        created,
                        &project,
                        created.column(),
                        Insertion::First,
                    ),
                });
            }
            result.project = Some(project);
        }
        Write::Trash(task) => {
            result.warning = folder.trash_task(&task)?;
            result.trashed = Some(task.path.clone());
            return Ok(result);
        }
        Write::Note(task, change) | Write::Undo(task, change, _) => {
            if !current
                && let Some((original, source)) = folder.change_task_source(&task, &change)?
            {
                if matches!(change, Change::Append(_)) {
                    result.appended =
                        note::parse(task.path.clone(), &source, SystemTime::now()).map(Arc::new);
                } else {
                    result.undo = undo::Saved::capture(&task, &change, &original, &source);
                }
            }
            if let Change::Fields(fields) = change
                && fields.project != task.fields.project
            {
                result.project = Some(fields.project);
            }
        }
        Write::Layout => {
            folder.save_task_layout(layout)?;
            return Ok(result);
        }
        Write::Project(edit) => {
            let project = match &edit {
                ProjectEdit::Create { name, .. }
                | ProjectEdit::Hidden {
                    name,
                    hidden: false,
                } => Some(name.clone()),
                _ => None,
            };
            folder.save_task_layout(LayoutChange {
                project: Some(edit),
                ..Default::default()
            })?;
            result.project = project;
            return Ok(result);
        }
    }
    if let Some(pin) = restore {
        result.warning = folder
            .restore_task_pin(pin)
            .err()
            .map(|e| format!("Task restored. Couldn’t restore its pin. {e}"));
    } else if layout.order.is_some() || layout.pin.is_some() {
        match folder.save_task_layout_with_undo(layout) {
            Ok(removed) => result.removed_pin = removed,
            Err(e) => {
                result.warning = Some(format!("Task saved. Couldn’t update board layout. {e}"))
            }
        }
    }
    Ok(result)
}
