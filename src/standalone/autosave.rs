//! One deadline per logical document. Timers never capture a destination or
//! editor contents. Resolve the current view and guarded baseline at commit.
use super::*;
use obim_native_editor::Revision;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use uuid::Uuid;

const DELAY: Duration = Duration::from_secs(2);
const MAX_WAIT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Autosave {
    pub enabled: bool,
    pending: HashMap<Uuid, Pending>,
}

struct Pending {
    first: Instant,
    revision: Revision,
    _timer: Task<()>,
}

impl Autosave {
    pub fn reset(&mut self) {
        self.pending.clear();
    }

    pub fn cancel(&mut self, doc: Uuid) {
        self.pending.remove(&doc);
    }
}

impl AppView {
    fn autosave_target(&self, id: EntityId, cx: &App) -> Option<EntityId> {
        // Read-only belongs to a view. A mirror can report the same revision
        // or gain focus before the timer fires without cancelling the save.
        let id = std::iter::once(id)
            .chain(self.doc_views(id))
            .find(|&view| !self.tab_editor(view).read(cx).input.session.is_read_only())?;
        let file = self.tab_file(id);
        let editor = self.tab_editor(id).read(cx);
        if !self.autosave.enabled
            || !file.is_text()
            || file.sample
            || !matches!(file.recovery, None | Some(disk::Recovery::Draft))
            || !file.dirty(&editor.input.session.snapshot())
        {
            return None;
        }
        let key = Self::resource_key(file, self.explorer.root()?)?;
        media::check_text_destination(&key).ok()?;
        Some(id)
    }

    pub(super) fn queue_autosave(
        &mut self,
        id: EntityId,
        revision: Revision,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.autosave.enabled || self.tabs.position(id).is_none() {
            return;
        }
        let doc = self.tab_file(id).id;
        if self.autosave_target(id, cx).is_none() {
            self.autosave.cancel(doc);
            return;
        }
        let now = cx.background_executor().now();
        let first = match self.autosave.pending.get(&doc) {
            Some(p) if p.revision == revision => return,
            Some(p) => p.first,
            None => now,
        };
        let delay = DELAY.min(MAX_WAIT.saturating_sub(now.saturating_duration_since(first)));
        let timer = cx.spawn_in(w, async move |app, cx| {
            cx.background_executor().timer(delay).await;
            loop {
                let retry = app.update_in(cx, |app, w, cx| {
                    app.autosave
                        .pending
                        .get(&doc)
                        .is_some_and(|p| p.revision == revision)
                        && app.flush_autosave(doc, w, cx)
                });
                if !matches!(retry, Ok(true)) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
            }
        });
        self.autosave.pending.insert(
            doc,
            Pending {
                first,
                revision,
                _timer: timer,
            },
        );
    }

    pub(super) fn drain_autosaves(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        for doc in self.autosave.pending.keys().copied().collect::<Vec<_>>() {
            self.flush_autosave(doc, w, cx);
        }
    }

    // Only a transient input or operation lock requests another attempt.
    // Errors stay visible in the footer until the user edits or saves again.
    pub(super) fn flush_autosave(
        &mut self,
        doc: Uuid,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pending) = self.autosave.pending.get(&doc) else {
            return false;
        };
        let Some(id) = self.document_tabs().find(|&id| self.tab_file(id).id == doc) else {
            self.autosave.cancel(doc);
            return false;
        };
        if self.held_for_changes(id, cx) || self.external.reviewing() || self.restoring_workspace()
        {
            return true;
        }
        let revision = pending.revision;
        self.autosave.cancel(doc);
        let Some(id) = self.autosave_target(id, cx) else {
            return false;
        };
        let editor = self.tab_editor(id).clone();
        let note = editor.read(cx).input.session.snapshot();
        if note.revision != revision {
            return false;
        }
        let key = self
            .explorer
            .root()
            .and_then(|root| Self::note_key(self.tab_file(id), root));
        if self.save_workspace_draft(id, key, w, cx).is_ok() {
            self.rescan(false, w, cx);
        }
        false
    }

    /// The caller selects a writable view of an existing workspace draft.
    /// Both timed saves and explicit backups use this checked write path.
    pub(super) fn save_workspace_draft(
        &mut self,
        id: EntityId,
        key: Option<Arc<Path>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> std::io::Result<()> {
        let editor = self.tab_editor(id).clone();
        let note = editor.read(cx).input.session.snapshot();
        let mut file = self.tab_file(id).clone();
        let doc = file.id;
        self.autosave.cancel(doc);
        let unavailable = || std::io::Error::other("The workspace draft is unavailable.");
        let folder = self.explorer.folder.as_ref().ok_or_else(unavailable)?;
        let path = file
            .path
            .clone()
            .filter(|p| p.starts_with(&folder.path))
            .ok_or_else(unavailable)?;
        let result = folder.check().and_then(|_| {
            file.save_with(&note, None, |target| {
                editor.read(cx).save_attachments(target)
            })
        });
        if let Err(error) = result {
            self.chrome.errors.insert(doc, error.to_string());
            self.check_documents(false, |p| p == path, w, cx);
            cx.notify();
            return Err(error);
        }
        if id == self.editor.entity_id() {
            self.file = file;
        } else {
            self.tabs.parked.get_mut(&id).unwrap().file = file;
        }
        self.chrome.errors.remove(&doc);
        self.publish_file(id, w, cx);
        self.finish_task_save(id, key, false, w, cx);
        self.explorer.saved_identity(&path);
        self.schedule_workspace(cx);
        w.set_window_edited(self.any_dirty(cx));
        cx.notify();
        Ok(())
    }
}
