//! Interpret notifications as hints, then reconcile verified versions. The
//! worker never owns an editor. Every reply checks the document and revision
//! again, including when a different pane became active during the read.
mod merge;
mod review;
#[cfg(test)]
pub(super) use review::Choice;

use super::*;
use disk::{Recovery, Stamp, Version};
use obim_native_editor::{Snapshot, ViewChange};
use ropey::Rope;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Observer {
    pending: BTreeMap<Uuid, u64>,
    in_flight: HashSet<Uuid>,
    stamps: HashMap<Uuid, Stamp>,
    serial: u64,
    retry: Option<Task<()>>,
    poll: Option<Task<()>>,
    review: Option<review::Review>,
}

struct Probe {
    file: Document,
    before: Snapshot,
    staged: obim_native_editor::surface::StagedAttachments,
    /// Only periodic checks of files outside the watched root may skip
    /// reading when the full metadata stamp matches.
    unchanged: Option<Stamp>,
}

enum Update {
    Ignore,
    Unavailable,
    Conflict,
    Accept {
        base: Rope,
        change: Option<ViewChange>,
        recovery: Option<Recovery>,
    },
}

impl Probe {
    fn read(&self) -> (Option<Stamp>, Update) {
        if let Some(stamp) = self.unchanged
            && self.file.path.as_deref().and_then(Stamp::current) == Some(stamp)
        {
            return (Some(stamp), Update::Ignore);
        }
        let Ok(disk) = self
            .file
            .disk_version()
            .or_else(|_| self.file.disk_version())
        else {
            return (None, Update::Unavailable);
        };
        (Some(disk.stamp), self.plan(&disk))
    }

    fn accept(&self, changed_base: Option<Rope>, change: Option<ViewChange>) -> Update {
        let current = change.as_ref().map_or(&self.before, ViewChange::snapshot);
        let recovery = if changed_base.is_some() {
            matches!(
                self.file.recovery,
                Some(Recovery::Draft | Recovery::Conflict)
            )
            .then_some(Recovery::Draft)
        } else {
            self.file
                .pending_attachments(&self.staged, current)
                .then_some(Recovery::Attachments)
        };
        // Clean editors and their saved baseline should share the same rope.
        let base = changed_base.unwrap_or_else(|| current.text().clone());
        Update::Accept {
            base,
            change,
            recovery,
        }
    }

    fn plan(&self, disk: &Version) -> Update {
        let local = self.before.text();
        let base = &self.file.saved;
        let remote = disk.text.as_str();
        let issue = matches!(
            self.file.recovery,
            Some(Recovery::Conflict | Recovery::Changed | Recovery::Unavailable)
        );
        if remote == base {
            return if issue {
                self.accept((local != base).then(|| base.clone()), None)
            } else {
                Update::Ignore
            };
        }
        if remote == local {
            return self.accept(None, None);
        }
        // Never reinterpret a previously unresolved draft as a clean reload.
        if self.file.recovery == Some(Recovery::Conflict) {
            return Update::Conflict;
        }
        let text = local.to_string();
        let merged;
        let next = if local == base && !issue {
            remote
        } else {
            if local == base && self.file.recovery == Some(Recovery::Changed) {
                return Update::Conflict;
            }
            let Some(result) = merge::reconcile(
                self.file.path.as_deref().unwrap(),
                &base.to_string(),
                &text,
                remote,
            ) else {
                return Update::Conflict;
            };
            merged = result;
            &merged
        };
        let change = if next == text {
            None
        } else {
            let edits = obim_core::reconcile::edits(&text, next);
            let Ok(change) = ViewChange::from_external(self.before.clone(), &edits) else {
                return Update::Conflict;
            };
            Some(change)
        };
        self.accept((next != remote).then(|| Rope::from_str(remote)), change)
    }
}

impl AppView {
    // The chosen root already has a recursive OS subscription. Notes from
    // File > Open or retained across a folder switch need independent coverage.
    pub(super) fn monitor_other_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.external.poll = Some(cx.spawn_in(w, async move |app, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if app
                    .update_in(cx, |app, w, cx| {
                        let root = app.explorer.root().map(Path::to_owned);
                        app.check_documents(
                            true,
                            |path| !root.as_ref().is_some_and(|r| path.starts_with(r)),
                            w,
                            cx,
                        );
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    pub(super) fn check_documents(
        &mut self,
        poll: bool,
        matches: impl Fn(&Path) -> bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_previews(&matches, w, cx);
        self.refresh_canvas_assets(&matches, w, cx);
        self.check_days(&|path| poll || matches(path), w, cx);
        self.check_pdfs(|path| poll || matches(path), w, cx);
        let mut live = HashSet::new();
        let mut ids = Vec::new();
        for id in self.document_tabs() {
            let file = self.tab_file(id);
            if file.existed
                && let Some(path) = file.path.as_deref()
            {
                live.insert(file.id);
                if matches(path) {
                    ids.push(file.id);
                }
            }
        }
        let observer = &mut self.external;
        observer.stamps.retain(|id, _| live.contains(id));
        observer.pending.retain(|id, _| live.contains(id));
        for id in ids {
            if poll && observer.pending.contains_key(&id) {
                continue;
            }
            observer.serial += 1;
            observer.pending.insert(id, observer.serial);
            if !poll {
                observer.stamps.remove(&id);
            }
        }
        self.pump_changes(w, cx);
    }

    pub(super) fn held_for_changes(&self, id: EntityId, cx: &App) -> bool {
        self.busy
            || self.explorer.is_mutating()
            || self.explorer.opening.is_some()
            || self.tasks.editing()
            || self.tabs.dragging()
            || self.doc_views(id).any(|view| {
                let e = self.tab_editor(view).read(cx);
                e.input.held()
                    || e.input.marked().is_some()
                    || e.importing_files()
                    || e.input.session.has_view_change()
            })
    }

    fn pump_changes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        const CONCURRENCY: usize = 4;
        if self.external.pending.is_empty() || self.external.in_flight.len() >= CONCURRENCY {
            return;
        }
        let mut held = false;
        let queued = self
            .external
            .pending
            .iter()
            .filter(|(id, _)| !self.external.in_flight.contains(*id))
            .map(|(&id, &token)| (id, token))
            .collect::<Vec<_>>();
        for (doc, token) in queued {
            if self.external.in_flight.len() >= CONCURRENCY {
                break;
            }
            let Some(id) = self
                .tabs
                .order()
                .find(|&id| self.tab_file(id).id == doc && self.tab_file(id).existed)
            else {
                self.external.pending.remove(&doc);
                continue;
            };
            if self.held_for_changes(id, cx) {
                held = true;
                continue;
            }
            let probe = Probe {
                file: self.tab_file(id).clone(),
                before: self.tab_editor(id).read(cx).input.session.snapshot(),
                staged: self.tab_editor(id).read(cx).staged_attachments(),
                unchanged: self.external.stamps.get(&doc).copied(),
            };
            self.external.in_flight.insert(doc);
            let job = cx.background_executor().spawn(async move {
                let (stamp, update) = probe.read();
                (probe, stamp, update)
            });
            cx.spawn_in(w, async move |app, cx| {
                let (probe, stamp, update) = job.await;
                let _ = app.update_in(cx, |app, w, cx| {
                    app.external.in_flight.remove(&doc);
                    if app.external.pending.get(&doc) == Some(&token)
                        && app.apply_change(&probe, update, w, cx)
                    {
                        app.external.pending.remove(&doc);
                        if let Some(stamp) = stamp {
                            app.external.stamps.insert(doc, stamp);
                        } else {
                            app.external.stamps.remove(&doc);
                        }
                    }
                    app.pump_changes(w, cx);
                });
            })
            .detach();
        }
        if held && self.external.retry.is_none() {
            self.external.retry = Some(cx.spawn_in(w, async move |app, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let _ = app.update_in(cx, |app, w, cx| {
                    app.external.retry = None;
                    app.pump_changes(w, cx);
                });
            }));
        }
    }

    // False means the current document needs a fresh read. A closed document
    // is done. A new buffer with the same path has a different UUID.
    fn apply_change(
        &mut self,
        probe: &Probe,
        update: Update,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self
            .document_tabs()
            .find(|&id| self.tab_file(id).id == probe.file.id)
        else {
            return true;
        };
        let mut file = self.tab_file(id).clone();
        if file.path != probe.file.path || file.parent_id != probe.file.parent_id || !file.existed {
            return true;
        }
        if self.held_for_changes(id, cx)
            || !file.saved.is_instance(&probe.file.saved)
            || file.recovery != probe.file.recovery
            || self.doc_views(id).any(|view| {
                let now = self.tab_editor(view).read(cx).input.session.snapshot();
                now.revision != probe.before.revision
                    || !now.text().is_instance(probe.before.text())
            })
        {
            return false;
        }
        match update {
            Update::Ignore => return true,
            Update::Unavailable => {
                if file.recovery == Some(Recovery::Unavailable) {
                    return true;
                }
                file.recovery = Some(Recovery::Unavailable);
            }
            Update::Conflict => {
                if matches!(file.recovery, Some(Recovery::Changed | Recovery::Conflict)) {
                    return true;
                }
                file.recovery = Some(Recovery::Changed);
            }
            Update::Accept {
                base,
                change,
                recovery,
            } => {
                if let Some(change) = change {
                    if self.doc_views(id).any(|view| {
                        !self
                            .tab_editor(view)
                            .read(cx)
                            .input
                            .session
                            .can_receive_view_change(&change)
                    }) {
                        return self.apply_change(probe, Update::Conflict, w, cx);
                    }
                    // Synchronous delivery. No input can interleave these updates.
                    for view in self.doc_views(id) {
                        self.tab_editor(view).update(cx, |editor, cx| {
                            editor
                                .receive_view_change(&change, editor.staged_attachments(), cx)
                                .expect("validated external revision");
                        });
                    }
                }
                file.saved = base;
                file.recovery = recovery;
            }
        }
        if id == self.editor.entity_id() {
            self.file = file;
        } else {
            self.tabs.parked.get_mut(&id).unwrap().file = file;
        }
        self.publish_file(id, w, cx);
        w.set_window_edited(self.any_dirty(cx));
        self.refresh_tasks(w, cx);
        self.schedule_workspace(cx);
        cx.notify();
        true
    }
}

impl AppView {
    pub(super) fn reconcile_on_save(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let probe = Probe {
            file: self.file.clone(),
            before: self.editor.read(cx).input.session.snapshot(),
            staged: self.editor.read(cx).staged_attachments(),
            unchanged: None,
        };
        let (_, update) = probe.read();
        let accepted = matches!(update, Update::Accept { .. });
        self.apply_change(&probe, update, w, cx) && accepted
    }
}
