//! A new link may need to give another Markdown note an identity. Validate
//! the complete selection before any write, then persist the identities
//! before the referring note. Never roll back somebody else's newer text.
use super::*;
use uuid::Uuid;

struct Prerequisite {
    id: Uuid,
    task: Arc<TaskNote>,
    open: Option<EntityId>,
}

impl Prerequisite {
    fn changed(&self) -> io::Error {
        io::Error::other(format!(
            "“{}” changed or can’t be identified. Remove the link and choose the task again.",
            self.task.fields.title
        ))
    }

    fn check(
        &self,
        graph: &board::Dependencies,
        notes: &[Arc<TaskNote>],
        source: Option<&TaskNote>,
    ) -> io::Result<()> {
        let current = notes
            .iter()
            .find(|t| t.path == self.task.path)
            .ok_or_else(|| self.changed())?;
        // A retry can find the ID already assigned by this very draft.
        let assigned = self.task.id.is_none() && current.id == Some(self.id);
        if current.status != Status::Open
            || !current.issues.is_empty()
            || (self.task.version != current.version && !assigned)
            || graph.ambiguous(self.id)
            || graph
                .get(self.id)
                .is_some_and(|target| target.path != self.task.path)
            || current.id.is_some_and(|id| id != self.id)
        {
            return Err(self.changed());
        }
        if source.is_some_and(|source| graph.would_cycle(source, current)) {
            return Err(io::Error::other(
                "This link would create a dependency loop. Choose a different task.",
            ));
        }
        Ok(())
    }
}

fn prepare_links(
    folder: &Folder,
    previous: &TaskIndex,
    write: &Write,
    dirty: Option<&str>,
    pending: Vec<Prerequisite>,
) -> io::Result<Vec<Prerequisite>> {
    let index = folder.scan_tasks(previous)?;
    let graph = board::Dependencies::new(&index.notes);
    let source = if let Write::Note(source, change) = write {
        // Include the ordinary form's size, YAML and snapshot checks before
        // modifying a target. An unsaved source stays in its own editor.
        let disk;
        let text = if let Some(text) = dirty {
            text
        } else {
            let (_, session) =
                folder.read_bounded_note(&source.path, None, note::MAX_BYTES as u64)?;
            disk = session.snapshot().text().to_string();
            &disk
        };
        change.apply(source, text, note::today())?;
        Some(source.as_ref())
    } else {
        None
    };
    let mut assign = Vec::new();
    for link in pending {
        link.check(&graph, &index.notes, source)?;
        if graph.get(link.id).is_none() {
            let (_, session) =
                folder.read_bounded_note(&link.task.path, None, note::MAX_BYTES as u64)?;
            link.task
                .assign_id(&session.snapshot().text().to_string(), link.id)?;
            assign.push(link);
        }
    }
    for link in &assign {
        if link.open.is_none() {
            folder.change_task(&link.task, &Change::AssignId(link.id))?;
        }
    }
    assign.retain(|link| link.open.is_some());
    Ok(assign)
}

impl AppView {
    fn check_link_edits(&self, pending: &[Prerequisite], cx: &App) -> io::Result<()> {
        let form = self.tasks.form.as_ref().unwrap();
        let view = &self.tasks.view;
        for link in pending {
            link.check(&view.dependencies, &view.ordered, form.task.as_deref())?;
            if link.task.id.is_none()
                && (self.tasks.draft_paths().any(|path| path == link.task.path)
                    || link.open.is_some_and(|id| {
                        self.protected_task(id, cx) || self.tab_importing(id, cx)
                    }))
            {
                return Err(io::Error::other(format!(
                    "Finish editing “{}” and make it writable before linking it.",
                    link.task.fields.title
                )));
            }
        }
        Ok(())
    }

    fn assign_open_links(
        &mut self,
        links: Vec<Prerequisite>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        for link in links {
            let Some(id) = self.open_note_id(&link.task.path) else {
                return Err(link.changed());
            };
            if Some(id) != link.open || self.protected_task(id, cx) {
                return Err(link.changed());
            }
            self.change_open_task_source(id, &link.task, &Change::AssignId(link.id), cx)?;
            self.publish_file(id, w, cx);
            self.flush_workspace(&self.workspace_focus(), cx);
        }
        Ok(())
    }

    pub(in crate::standalone::tasks) fn commit_task_form(
        &mut self,
        write: Write,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &self.tasks.form else { return };
        let pending: Vec<_> = form
            .blockers
            .pending()
            .map(|(id, task)| Prerequisite {
                id,
                task: task.clone(),
                open: self.open_note_id(&task.path),
            })
            .collect();
        if pending.is_empty() {
            self.commit_task(write, LayoutChange::default(), w, cx);
            return;
        }
        if self.busy || self.explorer.opening.is_some() {
            return;
        }
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        if let Err(error) = self.check_link_edits(&pending, cx) {
            self.tasks.error = Some(error.to_string());
            cx.notify();
            return;
        }
        let mut dirty = None;
        if let Some(task) = &form.task
            && let Some(id) = self.open_note_id(&task.path)
        {
            let editor = self.tab_editor(id).read(cx);
            if editor.input.session.is_read_only()
                || editor.input.held()
                || self.tab_importing(id, cx)
            {
                self.tasks.error =
                    Some("Finish editing this task and make it writable before linking.".into());
                cx.notify();
                return;
            }
            if self.tab_changed(id, cx) {
                dirty = Some(editor.input.text());
            }
        }
        let owner = form.items[0].1.entity_id();
        let guard = form.source_guard(&self.file);
        let directory = self.explorer.task_directory.clone();
        let previous = self.tasks.index.clone();
        self.busy = true;
        self.tasks.error = None;
        w.blur(cx);
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let result = guard
                .map_or(Ok(None), |g| g.check(&folder, &directory))
                .and_then(|_| prepare_links(&folder, &previous, &write, dirty.as_deref(), pending));
            (folder, write, result)
        });
        cx.spawn_in(w, async move |app, cx| {
            let (folder, write, result) = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if !app
                    .explorer
                    .folder
                    .as_ref()
                    .is_some_and(|root| Arc::ptr_eq(root, &folder))
                {
                    return;
                }
                app.busy = false;
                let Some(form) = app
                    .tasks
                    .form
                    .as_ref()
                    .filter(|form| form.items[0].1.entity_id() == owner)
                else {
                    app.refresh_tasks(w, cx);
                    return;
                };
                if form.stale(app) {
                    w.focus(&form.controls.recovery, cx);
                    app.refresh_tasks(w, cx);
                    cx.notify();
                    return;
                }
                // Both disclosures can be collapsed before submitting. Focus
                // a mounted field even if the second write fails synchronously.
                form.controls.reveal.set(true);
                w.focus(&form.items[0].1.focus_handle(cx), cx);
                match result.and_then(|open| app.assign_open_links(open, w, cx)) {
                    Ok(()) => app.commit_task(write, LayoutChange::default(), w, cx),
                    Err(error) => {
                        app.task_write_error(error, false, w, cx);
                        app.refresh_files(w, cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}
