//! Coalesce UI notifications, move serialization and file I/O to the worker,
//! and order final Save/Discard/quit flushes against any in-flight checkpoint.
use super::*;
use std::io;

#[derive(Default)]
pub(super) struct Writer {
    serial: u64,
    pub(super) last: Option<(String, Workspace)>,
    images: HashMap<Uuid, (String, journal::Image)>,
    owned: HashSet<Uuid>,
}

struct Checkpoint {
    writer: Arc<std::sync::Mutex<Writer>>,
    serial: u64,
    store: explorer::Store,
    name: String,
    layout: Option<Workspace>,
    /// A Keep decision must materialize the latest bytes even if an earlier
    /// checkpoint was removed by the user or a cleanup tool.
    final_decision: bool,
    images: HashMap<Uuid, journal::Image>,
}

impl Workspace {
    fn save(&self, store: &explorer::Store, name: &str) -> io::Result<()> {
        // Preserve the open views and drafts over older visits in unusually
        // large sessions. Retain the full stacks in the running window.
        let mut result = store.save(name, self);
        if matches!(&result, Err(e) if e.kind() == io::ErrorKind::FileTooLarge) {
            let mut compact = self.clone();
            for limit in [32, 8, 2, 0] {
                for note in compact.panes.iter_mut().flat_map(|pane| &mut pane.tabs) {
                    note.history.limit(limit);
                }
                result = store.save(name, &compact);
                if !matches!(&result, Err(e) if e.kind() == io::ErrorKind::FileTooLarge) {
                    break;
                }
            }
        }
        result
    }
}

impl Checkpoint {
    fn commit(self) -> io::Result<()> {
        let mut writer = self.writer.lock().unwrap();
        if self.serial <= writer.serial {
            return Ok(());
        }
        writer.serial = self.serial;
        // Never retire another workspace's drafts just because a tab was
        // missing at launch. Only documents we adopted or wrote are ours.
        let mut expired = writer.owned.clone();
        let mut failure = None;
        let keep = self.final_decision && !self.images.is_empty();
        for (id, image) in self.images {
            expired.remove(&id);
            if !self.final_decision
                && writer
                    .images
                    .get(&id)
                    .is_some_and(|(key, prev)| key == &self.name && image.unchanged(prev))
            {
                continue;
            }
            if let Err(error) = image.save(&self.store, &self.name) {
                failure = Some(error);
                continue;
            }
            writer.owned.insert(id);
            writer.images.insert(id, (self.name.clone(), image));
        }
        if failure.is_none()
            && let Some(layout) = self.layout
            && (keep
                || writer
                    .last
                    .as_ref()
                    .is_none_or(|(key, prev)| *key != self.name || *prev != layout))
        {
            match layout.save(&self.store, &self.name) {
                Ok(()) => writer.last = Some((self.name, layout)),
                Err(error) => failure = Some(error),
            }
        }
        // Preserve provisional discards when a Keep fails. A successful
        // Save or a completed tab close retires its recovery even if another
        // note cannot be checkpointed.
        if failure.is_none() || !keep {
            for id in expired {
                journal::remove(&self.store, id)?;
                writer.owned.remove(&id);
                writer.images.remove(&id);
            }
        }
        if let Some(error) = failure {
            return Err(error);
        }
        Ok(())
    }
}

impl AppView {
    pub(super) fn own_draft(&self, id: Uuid) {
        self.tabs
            .persistence
            .writer
            .lock()
            .unwrap()
            .owned
            .insert(id);
    }

    fn checkpoint(
        &mut self,
        focus: &Focus,
        discard: &HashSet<Uuid>,
        cx: &App,
    ) -> Option<Checkpoint> {
        if !self.explorer.store.enabled() {
            return None;
        }
        let mut images = HashMap::new();
        for id in self.tabs.order() {
            let file = self.tab_file(id);
            if let Some(pdf) = file.pdf.as_deref() {
                if let Some(draft) = self.pdf.draft(id, cx)
                    && !discard.contains(&draft.id)
                    && let Some((target, saved, note)) = self.pdf.comment_image(id, &pdf.source, cx)
                {
                    // A standalone recovery, or one whose PDF has disappeared,
                    // can only become an untitled copy. Never give it a save path.
                    let (mut copy, _) = Document::blank();
                    copy.id = draft.id;
                    copy.saved = saved;
                    copy.recovery = Some(crate::standalone::disk::Recovery::Detached(format!(
                        "comment on {}",
                        file.name()
                    )));
                    images.insert(
                        draft.id,
                        journal::Image {
                            task_layout: None,
                            file: copy,
                            note,
                            attachments: StagedAttachments::default(),
                            pdf_comment: Some(target),
                        },
                    );
                }
                continue;
            }
            if discard.contains(&file.id) || images.contains_key(&file.id) {
                continue;
            }
            let editor = self.tab_editor(id).read(cx);
            let note = editor.input.session.snapshot();
            if file.dirty(&note) {
                images.insert(
                    file.id,
                    journal::Image {
                        task_layout: self.pending_task_layout(file),
                        file: file.clone(),
                        note,
                        attachments: editor.staged_attachments(),
                        pdf_comment: None,
                    },
                );
            }
        }
        let layout = (self.explorer.opening.is_none()
            && self.tabs.persistence.restoring.is_none()
            && (self.explorer.folder.is_some() || self.tabs.persistence.standalone))
            .then(|| self.workspace_snapshot(focus, discard, cx));
        let name = if self.explorer.folder.is_some() || self.tabs.persistence.standalone {
            explorer::Store::workspace_name(self.explorer.folder.as_deref())
        } else {
            // Explicit command-line documents and demos do not change the
            // last window layout. File > Recover Drafts can still open them.
            "explicit".to_owned()
        };
        let persistence = &mut self.tabs.persistence;
        persistence.serial += 1;
        Some(Checkpoint {
            serial: persistence.serial,
            writer: persistence.writer.clone(),
            store: self.explorer.store.clone(),
            name,
            layout,
            final_decision: false,
            images,
        })
    }

    fn report_checkpoint(&mut self, result: io::Result<()>) -> bool {
        self.explorer.workspace_error = result
            .err()
            .map(|error| format!("Couldn’t save open tabs and drafts. {error}"));
        self.explorer.workspace_error.is_none()
    }

    // One writer per window. If notifications arrive while it is busy,
    // take another sample instead of queuing stale copies of the document.
    pub(in crate::standalone) fn schedule_workspace(&mut self, cx: &mut Context<Self>) {
        if !self.explorer.store.enabled() {
            return;
        }
        if self.tabs.persistence.saving.is_some() {
            self.tabs.persistence.reschedule = true;
            return;
        }
        self.tabs.persistence.saving = Some(cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let checkpoint = app
                .update(cx, |app, cx| {
                    app.tabs.persistence.reschedule = false;
                    if app.busy
                        || app.tabs.dragging()
                        || app.explorer.is_mutating()
                        || app.tabs.persistence.restoring.is_some()
                        || app.explorer.opening.is_some()
                    {
                        app.tabs.persistence.saving = None;
                        return None;
                    }
                    app.checkpoint(&app.workspace_focus(), &HashSet::new(), cx)
                })
                .ok()
                .flatten();
            let Some(checkpoint) = checkpoint else { return };
            let serial = checkpoint.serial;
            let result = cx
                .background_executor()
                .spawn(async move { checkpoint.commit() })
                .await;
            let _ = app.update(cx, |app, cx| {
                app.tabs.persistence.saving = None;
                if serial == app.tabs.persistence.serial {
                    let before = app.explorer.workspace_error.clone();
                    app.report_checkpoint(result);
                    if before != app.explorer.workspace_error {
                        cx.notify()
                    }
                }
                if app.tabs.persistence.reschedule {
                    app.schedule_workspace(cx)
                }
            });
        }));
    }

    pub(in crate::standalone) fn flush_workspace(&mut self, focus: &Focus, cx: &App) {
        if let Some(checkpoint) = self.checkpoint(focus, &HashSet::new(), cx) {
            self.report_checkpoint(checkpoint.commit());
        }
    }

    pub(in crate::standalone) fn restoring_workspace(&self) -> bool {
        self.tabs.persistence.restoring.is_some()
    }

    // Capture on the foreground thread. Commit on the worker, serialized
    // with earlier saves, before reading any incoming recovery references.
    pub(in crate::standalone) fn checkpoint_for_switch(
        &mut self,
        cx: &App,
    ) -> impl FnOnce() -> io::Result<()> + use<> {
        let checkpoint = self.checkpoint(&self.workspace_focus(), &HashSet::new(), cx);
        move || {
            if let Some(mut checkpoint) = checkpoint {
                checkpoint.final_decision = true;
                checkpoint.commit()?;
            }
            Ok(())
        }
    }

    pub(in crate::standalone) fn flush_decisions(
        &mut self,
        focus: &Focus,
        discard: &HashSet<Uuid>,
        cx: &App,
    ) -> bool {
        let Some(mut checkpoint) = self.checkpoint(focus, discard, cx) else {
            return true;
        };
        checkpoint.final_decision = true;
        let keep = !checkpoint.images.is_empty();
        if self.report_checkpoint(checkpoint.commit()) {
            return true;
        }
        // A preferences-only failure must not trap someone who chose
        // Discard. If an owned recovery could return on the next launch,
        // report that failure and leave the document open for a retry.
        !keep
            && self
                .tabs
                .persistence
                .writer
                .lock()
                .unwrap()
                .owned
                .is_disjoint(discard)
    }
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests {
    use super::{Column, History, Note, Uuid, VERSION, Workspace, explorer};
    #[test]
    fn oversized_layout_trims_old_navigation_without_dropping_tabs_or_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let store = explorer::Store::at(dir.path());
        let saved = "workspace.json";
        let visits = (0..100)
            .map(|i| {
                serde_json::json!({
                    "path": format!("Chapter {i} - {}.md", "field notes".repeat(12)),
                    "parent": [1,2], "view": {}
                })
            })
            .collect::<Vec<_>>();
        let history: History = serde_json::from_value(serde_json::json!({"back": visits})).unwrap();
        let tabs = (0..100)
            .map(|n| Note {
                path: format!("Note {n}.md").into(),
                history: history.clone(),
                draft: Some(Uuid::new_v4().to_string()),
                ..Default::default()
            })
            .collect();
        let layout = Workspace {
            version: VERSION,
            panes: vec![Column {
                tabs,
                active: 85,
                share: 1.,
            }],
            active: 0,
            board: false,
            showing_board: false,
            task_cursor: None,
        };
        assert!(serde_json::to_vec(&layout).unwrap().len() > 2 * 1024 * 1024);
        layout.save(&store, saved).unwrap();
        let restored = store.load::<Option<Workspace>>(saved).unwrap();
        assert_eq!(restored.panes[0].tabs.len(), 100);
        assert_eq!(restored.panes[0].active, 85);
        for (before, after) in layout.panes[0].tabs.iter().zip(&restored.panes[0].tabs) {
            assert_eq!(before.draft, after.draft);
            assert_eq!(before.path, after.path);
            let mut trimmed = before.history.clone();
            trimmed.limit(32);
            assert!(after.history == trimmed);
            assert!(before.history != trimmed);
        }
    }
}

#[cfg(all(test, feature = "markdown-check"))]
mod checks {
    #[test]
    fn idle_repaints_do_not_checkpoint_the_workspace() {
        use crate::standalone::explorer::{Store, check::Check};
        let temp = tempfile::tempdir().unwrap();
        let mut host = Check::new(None, 1180., 700.);
        host.update(|app, w, cx| {
            app.explorer.store = Store::at(&temp.path().join("prefs"));
            w.activate_window();
            app.editor.update(cx, |editor, cx| editor.focus(w, cx));
            cx.notify();
        });
        host.draw();
        // Allow the initial snapshot and one coalesced follow-up to finish.
        for _ in 0..3 {
            host.advance(750);
        }
        let before = host.update(|app, _, _| app.tabs.persistence.serial);
        assert!(before > 0);
        for _ in 0..4 {
            host.advance(550);
        }
        assert_eq!(host.update(|app, _, _| app.tabs.persistence.serial), before);
        host.key("x");
        host.advance(400);
        assert!(host.update(|app, _, _| app.tabs.persistence.serial) > before);
    }
}
