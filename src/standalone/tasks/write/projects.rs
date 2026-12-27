//! Project edits operate on all matching task notes, independent of filters.
//! The manifest is the final write. Keep just the unfinished work for retry.
use super::*;
use board::Assignment;
use std::collections::BTreeSet;

pub(in crate::standalone::tasks) struct ProjectRecovery {
    assignment: Assignment,
    pub(in crate::standalone::tasks) pending: BTreeSet<Key>,
    original: HashSet<Key>,
    pub(in crate::standalone::tasks) error: String,
}

impl ProjectRecovery {
    pub(super) fn remap(&mut self, map: &impl Fn(&Key) -> Option<Key>) {
        self.pending = self.pending.iter().filter_map(map).collect();
        self.original = self.original.iter().filter_map(map).collect();
    }

    pub(in crate::standalone::tasks) fn remaining(&self) -> usize {
        self.pending.len()
    }

    pub(in crate::standalone::tasks) fn title(&self) -> &'static str {
        if self.assignment.to.is_some() {
            "Project rename incomplete"
        } else {
            "Project deletion incomplete"
        }
    }

    fn tasks(&self, notes: Vec<Arc<TaskNote>>) -> io::Result<Vec<Arc<TaskNote>>> {
        if self.assignment.reset_inbox() {
            return Ok(vec![]);
        }
        let from = self.assignment.from.to_lowercase();
        let to = self.assignment.to.as_ref().map(|name| name.to_lowercase());
        let mut tasks = vec![];
        for task in notes {
            let project = task.fields.project.to_lowercase();
            if project == from {
                if self.pending.contains(&task.path) {
                    tasks.push(task);
                } else if !self.original.contains(&task.path)
                    || self.assignment.to.as_ref() != Some(&task.fields.project)
                {
                    return Err(io::Error::other(
                        "Project membership changed. Review the board before starting again.",
                    ));
                }
            } else if Some(&project) == to.as_ref() && !self.original.contains(&task.path) {
                return Err(io::Error::other("A project with this name already exists."));
            }
        }
        Ok(tasks)
    }

    fn record(&mut self, task: &TaskNote, result: io::Result<()>) {
        if let Err(error) = result {
            self.pending.insert(task.path.clone());
            if self.error.is_empty() {
                self.error = format!("{}, {error}", task.path.display());
            }
        }
    }

    fn publish(mut self, folder: &Folder, closed: Vec<Arc<TaskNote>>) -> Option<Self> {
        let change = Change::Project(self.assignment.to.clone());
        for task in &closed {
            self.record(task, folder.change_task(task, &change));
        }
        if self.pending.is_empty() {
            match folder.save_task_layout(self.assignment.layout()) {
                Ok(()) => return None,
                Err(e) => self.error = format!("Couldn’t update .todo/taskboard.json. {e}"),
            }
        }
        Some(self)
    }
}

impl Tasks {
    fn project_operation(&self, from: String, to: Option<String>) -> io::Result<ProjectRecovery> {
        let project = self
            .view
            .projects
            .iter()
            .find(|project| project.name == from)
            .ok_or_else(|| {
                io::Error::other("The project changed. Refresh the board and try again.")
            })?;
        if !self.loaded || self.index.layout_error.is_some() || self.recovery.is_some() {
            return Err(io::Error::other(
                "Refresh the board and finish any pending project change.",
            ));
        }
        let assignment = Assignment {
            from,
            to,
            configured: project.configured,
        };
        self.index.layout.edited(assignment.layout())?;
        let key = assignment.from.to_lowercase();
        if let Some(to) = assignment.to.as_ref().map(|name| name.to_lowercase())
            && key != to
            && self
                .view
                .projects
                .iter()
                .any(|project| project.name.to_lowercase() == to)
        {
            return Err(io::Error::other("A project with this name already exists."));
        }
        let pending: BTreeSet<_> = self
            .view
            .ordered
            .iter()
            .filter(|t| !assignment.reset_inbox() && t.fields.project.to_lowercase() == key)
            .map(|t| t.path.clone())
            .collect();
        Ok(ProjectRecovery {
            assignment,
            original: pending.iter().cloned().collect(),
            pending,
            error: String::new(),
        })
    }
}

impl AppView {
    pub(in crate::standalone::tasks) fn rename_project(
        &mut self,
        from: String,
        to: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tasks.linked_reminders && from.eq_ignore_ascii_case("Inbox") {
            self.tasks.error = Some("Inbox is reserved for unsectioned reminders.".into());
            cx.notify();
            return;
        }
        if from == to {
            self.close_task_form(w, cx);
            return;
        }
        match self.tasks.project_operation(from, Some(to)) {
            Ok(operation) => self.apply_project(operation, w, cx),
            Err(error) => {
                self.tasks.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    pub(in crate::standalone::tasks) fn confirm_delete_project(
        &mut self,
        name: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tasks.editing() || self.explorer.opening.is_some() {
            return;
        }
        if self.confirm_linked_project_removal(&name, w, cx) {
            return;
        }
        let operation = match self.tasks.project_operation(name, None) {
            Ok(operation) => operation,
            Err(error) => {
                self.tasks.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let (title, detail, action) = if operation.assignment.reset_inbox() {
            (
                "Reset Inbox settings?".to_owned(),
                "Restore the default color and visibility. Task files stay unchanged.".to_owned(),
                "Reset settings",
            )
        } else {
            let detail = match operation.remaining() {
                0 => "This project is empty.".to_owned(),
                1 => "1 task will move to Inbox. Its note will stay in place.".to_owned(),
                count => {
                    format!("{count} tasks will move to Inbox. Their notes will stay in place.")
                }
            };
            (
                format!("Delete “{}”?", operation.assignment.from),
                detail,
                "Delete",
            )
        };
        self.explorer.cancel_open();
        self.busy = true;
        let response = w.prompt(
            PromptLevel::Warning,
            &title,
            Some(&detail),
            &[PromptButton::cancel("Cancel"), PromptButton::new(action)],
            cx,
        );
        cx.spawn_in(w, async move |app, cx| {
            let response = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                if matches!(response, Ok(1)) {
                    app.apply_project(operation, w, cx);
                } else {
                    app.focus_tasks(w, cx);
                }
            });
        })
        .detach();
    }

    pub(in crate::standalone::tasks) fn dismiss_project(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tasks.editing() {
            return;
        }
        self.tasks.recovery = None;
        self.tasks.error = None;
        self.focus_tasks(w, cx);
    }

    pub(in crate::standalone::tasks) fn retry_project(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.busy
            && !self.tasks.editing()
            && self.explorer.opening.is_none()
            && !self.explorer.is_mutating()
            && let Some(operation) = self.tasks.recovery.take()
        {
            self.apply_project(operation, w, cx);
        }
    }

    fn assign_open_project(
        &mut self,
        operation: &mut ProjectRecovery,
        index: &TaskIndex,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<Vec<Arc<TaskNote>>> {
        let tasks = operation.tasks(self.live_tasks(index, cx))?;
        // Never mistake an unreadable note for a task moved to another project.
        if let Some(path) = operation.pending.iter().find(|p| !index.contains_note(p)) {
            return Err(io::Error::other(format!(
                "Couldn’t read {}. Review the board before retrying.",
                path.display()
            )));
        }
        operation.pending.clear();
        operation.error.clear();
        let mut closed = vec![];
        let change = Change::Project(operation.assignment.to.clone());
        let mut edited = false;
        for task in tasks {
            let Some(id) = self.open_note_id(&task.path) else {
                closed.push(task);
                continue;
            };
            let doc = self.tab_file(id).id;
            let result = if !matches!(self.tab_file(id).recovery, None | Some(Recovery::Draft))
                || self.doc_views(id).any(|view| {
                    let input = &self.tab_editor(view).read(cx).input;
                    input.marked().is_some() || input.held() || input.session.is_read_only()
                }) {
                Err(io::Error::other(
                    "Finish editing or review the open note first.",
                ))
            } else {
                self.change_open_task(id, &task, &change, cx)
            };
            match result {
                Ok(saved) => {
                    if saved {
                        self.publish_file(id, w, cx);
                    } else {
                        self.publish_views(id, w, cx);
                        // A pending completion or reorder still belongs to
                        // this draft after its project name changes.
                        if let Some(pending) = self.tasks.pending_layout.get_mut(&doc)
                            && pending.path == task.path
                            && pending.status == task.status
                            && pending.stage == task.fields.stage
                            && pending.project == task.fields.project
                        {
                            Arc::make_mut(pending).project = operation
                                .assignment
                                .to
                                .clone()
                                .unwrap_or_else(|| "Inbox".to_owned());
                        }
                    }
                    edited = true;
                }
                Err(error) => operation.record(&task, Err(error)),
            }
        }
        if edited {
            self.flush_workspace(&self.workspace_focus(), cx);
        }
        Ok(closed)
    }

    fn apply_project(
        &mut self,
        mut operation: ProjectRecovery,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.is_mutating() || self.explorer.opening.is_some() {
            return;
        }
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        self.explorer.cancel_open();
        self.tasks.error = None;
        self.busy = true;
        w.blur(cx);
        cx.notify();
        let previous = self.tasks.index.clone();
        let assignment = operation.assignment.clone();
        let job = cx.background_executor().spawn(async move {
            let result = folder.scan_tasks(&previous).and_then(|index| {
                folder.check_project_layout(&index, &assignment)?;
                Ok(index)
            });
            (folder, result)
        });
        cx.spawn_in(w, async move |app, cx| {
            let (folder, index) = job.await;
            let Ok(Some((operation, closed))) = app.update_in(cx, |app, w, cx| {
                if !app
                    .explorer
                    .folder
                    .as_ref()
                    .is_some_and(|root| Arc::ptr_eq(root, &folder))
                {
                    app.busy = false;
                    return None;
                }
                match index.and_then(|index| app.assign_open_project(&mut operation, &index, w, cx))
                {
                    Ok(closed) => Some((operation, closed)),
                    Err(error) => {
                        app.busy = false;
                        if operation.error.is_empty() {
                            app.tasks.error = Some(error.to_string());
                        } else {
                            operation.error = error.to_string();
                            app.tasks.recovery = Some(operation);
                        }
                        if let Some(form) = &app.tasks.form {
                            form.items[0].1.update(cx, |field, cx| field.focus(w, cx));
                        } else {
                            app.focus_tasks(w, cx);
                        }
                        app.refresh_tasks(w, cx);
                        cx.notify();
                        None
                    }
                }
            }) else {
                return;
            };
            let assignment = operation.assignment.clone();
            let job = cx.background_executor().spawn(async move {
                let recovery = operation.publish(&folder, closed);
                (folder, recovery)
            });
            let (folder, recovery) = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                if !app
                    .explorer
                    .folder
                    .as_ref()
                    .is_some_and(|root| Arc::ptr_eq(root, &folder))
                {
                    return;
                }
                app.finish_task_form(w, cx);
                if recovery.is_none()
                    && let Some(target) = &assignment.to
                {
                    app.reminder_project_renamed(&assignment.from, target, w, cx);
                }
                if recovery.is_none() {
                    let mut changed = false;
                    let target = assignment.to.as_deref().unwrap_or("Inbox");
                    let from = assignment.from.to_lowercase();
                    if let Some(origin) = &mut app.tasks.origin
                        && origin.project.to_lowercase() == from
                    {
                        origin.project = target.to_owned();
                        if origin.revealed_project.is_some() {
                            origin.revealed_project.clone_from(&assignment.to);
                        }
                        changed = true;
                    }
                    if app.tasks.prefs.project.to_lowercase() == from {
                        app.tasks.prefs.project = target.to_owned();
                        if app.tasks.prefs.revealed_project.is_some() {
                            app.tasks.prefs.revealed_project.clone_from(&assignment.to);
                        }
                        changed = true;
                    }
                    if changed {
                        app.save_task_preferences();
                    }
                }
                app.tasks.recovery = recovery;
                app.refresh_files(w, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
