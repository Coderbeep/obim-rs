//! A Reminders connection owns one list in one workspace on this device.
//! Discovery and native calls run off the UI thread. Only the host can
//! publish a local edit, after rechecking drafts and the current folder.
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod deletion;
mod desktop;
mod engine;
mod model;
mod picker;
mod provider;
pub(super) use picker::ListPicker;
mod removal;
mod schedule;
mod settings;
pub(super) use settings::SettingsAction as ReminderAction;
mod state;

use super::{AppView, explorer::Folder, tasks::note};
use engine::{Effect, Engine};
use gpui::{prelude::*, *};
use note::{Change, Key, TaskNote};
use obim_native_editor::ui::icons;
use provider::{Native, Provider, Watch};
use state::{Connection, Storage};
use std::{collections::BTreeSet, sync::Arc};

type Result<T> = std::result::Result<T, String>;

const WAITING_FOR_DRAFTS: &str =
    "Save or revert task note drafts. In Board → Drafts, save or cancel paused edits.";

#[derive(Default)]
pub(super) struct Reminders {
    #[cfg(test)]
    setup_provider: Option<Arc<dyn Provider>>,
    connection: Option<Connection>,
    generation: Arc<()>,
    watcher: Option<(Watch, Task<()>)>,
    wake: Option<Subscription>,
    debounce: Option<Task<()>>,
    status: String,
    waiting: bool,
    blocked_drafts: BTreeSet<Key>,
    missing_sections: bool,
    load_error: Option<String>,
    error: Option<String>,
    watch_error: Option<String>,
    running: bool,
    queued: bool,
    staging_trash: Vec<String>,
}

struct SyncOutcome {
    detail: String,
    warning: bool,
    waiting: bool,
    revision: u64,
    last_sync: Option<String>,
}

impl Reminders {
    fn setup_provider(&self) -> Arc<dyn Provider> {
        #[cfg(test)]
        if let Some(provider) = &self.setup_provider {
            return provider.clone();
        }
        Arc::new(Native)
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn preview_paused_list(&mut self, show: bool) {
        // A wholly in-memory fixture for the virtual window. Never ask
        // EventKit for an account or start a watcher in screenshot checks.
        assert!(!self.enabled() && self.watcher.is_none());
        self.connection = show.then(|| {
            Connection::new(model::List {
                id: "sample-list".into(),
                title: "Observing".into(),
                source_id: "sample-account".into(),
                source_title: "On My Mac".into(),
                writable: true,
            })
        });
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn preview_interrupted_export(&mut self) {
        assert!(!self.enabled() && self.watcher.is_none());
        let state = self.connection.as_mut().expect("paused sample list");
        assert_eq!(state.list.id, "sample-list");
        state.pending = Some(state::Pending::Export {
            uuid: "da89dcad-556b-4ce2-a8f2-527c93d2ccef".into(),
            path: std::path::Path::new("Check optics.md").into(),
            common: model::Shared {
                title: "Check optics".into(),
                stage: note::Stage::Backlog,
                section: None,
                completed: false,
                priority: None,
                due: None,
                tags: Vec::new(),
                body: None,
            },
            notes_hash: None,
            approval: None,
        });
    }

    pub(in crate::standalone) fn enabled(&self) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|state| state.connected && state.enabled)
    }

    // Include the interval between a saved edit and the worker's first read.
    fn pending(&self) -> bool {
        self.waiting || self.queued || self.debounce.is_some()
    }

    // Only expose the local connection state. Provider errors can contain
    // account details, paths and reminder text, and belong in Settings.
    pub(in crate::standalone) fn agent_status(&self) -> serde_json::Value {
        let connection = self.connection.as_ref().filter(|s| s.connected);
        serde_json::json!({
            "connected": connection.is_some(),
            "syncEnabled": self.enabled(),
            "syncNotes": connection.is_some_and(|s| s.notes),
            "syncing": self.running,
            "waiting": self.pending(),
            "needsAttention": self.issue().is_some(),
            "lastSync": connection.and_then(|s| s.last_sync.as_deref()),
        })
    }

    // Compare the entire Markdown revision, including private fields.
    // This is a local checkpoint, never a claim about a live iCloud read.
    pub(in crate::standalone) fn agent_pairing(
        &self,
        task: &TaskNote,
        source: &str,
    ) -> serde_json::Value {
        use serde_json::{Value, json};
        let Some(state) = self.connection.as_ref().filter(|s| s.connected) else {
            return Value::Null;
        };
        let Ok((id, _)) = note::reminder_metadata(source) else {
            return json!({"state":"unknown"});
        };
        let Some(pair) = id.and_then(|id| state.pairs.get(&id)) else {
            return json!({"state":"unpaired"});
        };
        if pair.deleted {
            return json!({"state":"detached"});
        }
        let matches = pair
            .source_hash
            .as_ref()
            .map(|hash| pair.path == task.path && *hash == engine::source_hash(task));
        json!({"state":"paired","matchesLastSync":matches})
    }

    pub(in crate::standalone) fn check_agent_reminder(
        &self,
        task: &TaskNote,
        source: &str,
    ) -> std::result::Result<(), &'static str> {
        if !self.enabled() || self.issue().is_some() {
            return Err(
                "Check Apple Reminders in Settings. Sync must be enabled and any errors resolved before saving this reminder.",
            );
        }
        let (uuid, tags) = note::reminder_metadata(source)?;
        if let (Some(uuid), Some(state)) = (uuid, &self.connection)
            && state.pairs.get(&uuid).is_some_and(|pair| pair.deleted)
        {
            return Err("This task is detached from Apple Reminders. Review it in Obim.");
        }
        model::Shared::local(task, None, None, tags).map_err(
            |_| "Use single-word tags without # and avoid [Doing] or [Review] title prefixes.",
        )?;
        Ok(())
    }

    fn issue(&self) -> Option<&str> {
        if let Some(error) = self
            .load_error
            .as_deref()
            .or(self.error.as_deref())
            .or(self.watch_error.as_deref())
        {
            return Some(error);
        }
        let state = self.connection.as_ref().filter(|s| s.connected)?;
        if state.removal.is_some() {
            return Some("A linked project deletion needs review.");
        }
        if !self.running
            && !state.trash.is_empty()
            && (!state.enabled || state.trash.values().any(|receipt| !receipt.confirmed))
        {
            return Some("A pending reminder deletion needs review.");
        }
        match state.pending.as_ref()? {
            state::Pending::Export {
                approval: Some(_), ..
            } => (!state.enabled).then_some("Resume sync to create the separate reminder."),
            state::Pending::Export { .. } => Some("The reminder may already exist."),
            state::Pending::Import { .. } => Some("The task import was interrupted."),
        }
    }

    fn detail(&self) -> String {
        if let Some(error) = self.issue() {
            return error.to_owned();
        }
        if self.running {
            return "Syncing Apple Reminders…".into();
        }
        let last = self
            .connection
            .as_ref()
            .and_then(|state| state.last_sync.as_deref());
        if !self.enabled() {
            return match last {
                Some(date) => format!("Reminders sync is paused. Last synced {date}."),
                None => "Reminders sync is paused.".into(),
            };
        }
        if self.waiting {
            return WAITING_FOR_DRAFTS.into();
        }
        if self.pending() {
            return "Waiting to sync Apple Reminders.".into();
        }
        if !self.status.is_empty() {
            return self.status.clone();
        }
        last.map(|date| format!("Last synced {date}"))
            .unwrap_or_else(|| "Waiting to sync.".into())
    }
}

impl AppView {
    fn reminder_storage(&self) -> Result<Storage> {
        let folder = self
            .explorer
            .folder
            .as_ref()
            .ok_or("Open a workspace to connect Reminders.")?;
        folder.check().map_err(|e| e.to_string())?;
        Ok(Storage::new(&self.explorer.store, folder))
    }

    pub(in crate::standalone) fn reminder_status(
        &self,
        cx: &App,
    ) -> Option<(String, bool, &'static [u8])> {
        let attention = self.reminders.issue().is_some();
        if self.explorer.folder.is_some()
            && self.explorer.opening.is_none()
            && (attention
                || self
                    .reminders
                    .connection
                    .as_ref()
                    .is_some_and(|state| state.connected))
            && (self.tasks.shown
                || self
                    .explorer
                    .current
                    .as_ref()
                    .is_some_and(|path| self.is_task(path, cx)))
        {
            let icon = if attention {
                icons::BAN
            } else if !self.reminders.enabled() {
                icons::PAUSE
            } else if self.reminders.running {
                icons::REFRESH
            } else if self.reminders.pending()
                || self
                    .reminders
                    .connection
                    .as_ref()
                    .is_none_or(|s| s.last_sync.is_none())
            {
                icons::CLOCK
            } else {
                icons::CHECK
            };
            Some((self.reminders.detail(), attention, icon))
        } else {
            None
        }
    }

    pub(in crate::standalone) fn bind_reminders(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(test)]
        let setup_provider = self.reminders.setup_provider.clone();
        self.reminders = Reminders::default();
        #[cfg(test)]
        {
            self.reminders.setup_provider = setup_provider;
        }
        self.tasks.linked_reminders = false;
        if !self.explorer.store.enabled() || self.explorer.folder.is_none() {
            return;
        }
        match self.reminder_storage().and_then(|storage| storage.read()) {
            Ok(state) => self.reminders.connection = state,
            Err(error) => self.reminders.load_error = Some(error),
        }
        self.tasks.linked_reminders = self
            .reminders
            .connection
            .as_ref()
            .is_some_and(|s| s.connected);
        if self.reminders.enabled() {
            self.refresh_tasks(w, cx);
            self.resume_reminders(w, cx);
        }
    }

    pub(in crate::standalone) fn reminder_project_renamed(
        &mut self,
        from: &str,
        to: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut state) = self
            .reminders
            .connection
            .clone()
            .filter(|state| state.connected)
        else {
            return;
        };
        let Some((id, _)) = state.sections.iter().find(|(id, old)| {
            model::key(state.renames.get(*id).unwrap_or(old)) == model::key(from)
        }) else {
            return;
        };
        state.renames.insert(id.clone(), to.into());
        match self
            .reminder_storage()
            .and_then(|store| store.save(&mut state))
        {
            Ok(()) => self.reminders.connection = Some(state),
            Err(error) => self.reminders.error = Some(error),
        }
        self.queue_reminder_sync(w, cx);
    }

    fn protected_reminders(&self, cx: &App) -> BTreeSet<Key> {
        self.workspace_notes()
            .filter(|(_, id)| {
                self.tab_importing(*id, cx)
                    || self.doc_views(*id).any(|view| {
                        let editor = self.tab_editor(view).read(cx);
                        let input = &editor.input;
                        self.tab_changed(view, cx)
                            || input.marked().is_some()
                            || input.held()
                            || input.session.is_read_only()
                    })
            })
            .map(|(path, _)| path)
            .chain(self.tasks.draft_paths())
            .collect()
    }

    fn write_reminder_task(
        &mut self,
        folder: &Folder,
        task: &TaskNote,
        change: &Change,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if let Some(id) = self.open_note_id(&task.path) {
            if self.protected_reminders(cx).contains(&task.path) {
                return Err("The task draft changed. Save it before retrying sync.".into());
            }
            self.change_open_task(id, task, change, cx)
                .map_err(|e| e.to_string())?;
            self.publish_file(id, w, cx);
            self.flush_workspace(&self.workspace_focus(), cx);
        } else {
            folder
                .change_task(task, change)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn current_reminder_scope(&self, generation: &Arc<()>, folder: &Arc<Folder>) -> bool {
        Arc::ptr_eq(generation, &self.reminders.generation)
            && self
                .explorer
                .folder
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, folder))
            && self.reminders.enabled()
    }

    fn sync_reminders(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.sync_reminders_with(self.reminders.setup_provider(), w, cx);
    }

    fn sync_reminders_with(
        &mut self,
        provider: Arc<dyn Provider>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.reminders.enabled() {
            return;
        }
        if self.busy
            || self.explorer.opening.is_some()
            || self.explorer.is_mutating()
            || self.tasks.editing()
            || self.tasks.project_change_pending()
        {
            self.queue_reminder_sync(w, cx);
            return;
        }
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        if self.reminders.running {
            self.reminders.queued = true;
            return;
        }
        let generation = self.reminders.generation.clone();
        let state = self.reminders.connection.clone().unwrap();
        let storage = Storage::new(&self.explorer.store, &folder);
        let directory = self.explorer.task_directory.clone();
        let root = folder.clone();
        let worker = cx.background_executor().clone();
        self.reminders.running = true;
        self.reminders.queued = false;
        self.reminders.debounce = None;
        cx.notify();
        let source = provider.clone();
        let job = worker
            .spawn(async move { Engine::start(state, storage, root, directory, source.as_ref()) });
        cx.spawn_in(w, async move |app, cx| {
            let loaded = job.await;
            // A snapshot can outlive a folder switch or pause. The commit
            // phase shares the same transition gate as other board writes.
            let Ok(true) = app.update_in(cx, |app, w, cx| {
                if !app.current_reminder_scope(&generation, &folder) {
                    return false;
                }
                if app.busy
                    || app.explorer.is_mutating()
                    || app.explorer.opening.is_some()
                    || app.tasks.editing()
                    || app.tasks.project_change_pending()
                {
                    app.reminders.running = false;
                    app.queue_reminder_sync(w, cx);
                    return false;
                }
                app.busy = true;
                true
            }) else {
                return;
            };
            let mut changed = false;
            let mut missing_sections = None;
            let mut blocked = BTreeSet::new();
            let result: Result<SyncOutcome> = async {
                let mut engine = loaded?;
                missing_sections = Some(
                    engine
                        .state
                        .sections
                        .keys()
                        .any(|id| !engine.snapshot.sections.iter().any(|s| &s.id == id)),
                );
                loop {
                    let protected = app
                        .update_in(cx, |app, _, cx| app.protected_reminders(cx))
                        .map_err(|_| "Workspace closed.")?;
                    let (next, effect, protected) = worker
                        .spawn(async move {
                            let result = engine.next(&protected);
                            (engine, result, protected)
                        })
                        .await;
                    engine = next;
                    blocked = protected;
                    match effect? {
                        Effect::Done => {
                            return Ok(SyncOutcome {
                                detail: engine.detail(),
                                warning: !engine.warnings.is_empty(),
                                waiting: engine.waiting,
                                revision: engine.state.revision,
                                last_sync: engine.state.last_sync,
                            });
                        }
                        Effect::Apple(input) => {
                            let ready = app
                                .update_in(cx, |app, _, cx| {
                                    app.current_reminder_scope(&generation, &folder)
                                        && input.guard.as_ref().is_none_or(|task| {
                                            blocked = app.protected_reminders(cx);
                                            !blocked.contains(&task.path)
                                        })
                                })
                                .unwrap_or(false);
                            if !ready {
                                return Err(
                                    "The task draft changed. Save it before retrying.".into()
                                );
                            }
                            let writer = provider.clone();
                            let (next, commit) = worker
                                .spawn(async move {
                                    let result = engine.remote(input, writer.as_ref());
                                    (engine, result)
                                })
                                .await;
                            engine = next;
                            commit?;
                        }
                        Effect::Local(write) => {
                            changed = true;
                            app.update_in(cx, |app, w, cx| {
                                if !app.current_reminder_scope(&generation, &folder) {
                                    return Err("Workspace changed.".into());
                                }
                                blocked = app.protected_reminders(cx);
                                if let engine::LocalWrite::Create { path, .. } = &write
                                    && blocked.contains(path)
                                {
                                    return Err(
                                        "Save the draft before importing this reminder.".into()
                                    );
                                }
                                if let engine::LocalWrite::Rename(_, members) = &write
                                    && members.iter().any(|task| blocked.contains(&task.path))
                                {
                                    return Err("Save the changed project drafts first.".into());
                                }
                                engine.local(write, |task, change| {
                                    app.write_reminder_task(&folder, task, change, w, cx)
                                })
                            })
                            .map_err(|_| "Workspace closed.")??;
                        }
                    }
                }
            }
            .await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                if !app.current_reminder_scope(&generation, &folder) {
                    return;
                }
                app.reminders.running = false;
                let result = match app.reminder_storage().and_then(|storage| storage.read()) {
                    Ok(state) => {
                        app.tasks.linked_reminders = state.as_ref().is_some_and(|s| s.connected);
                        app.reminders.connection = state;
                        if !app.reminders.enabled() {
                            app.reminders.watcher = None;
                            app.reminders.wake = None;
                        }
                        result
                    }
                    Err(error) => {
                        app.tasks.linked_reminders = false;
                        app.reminders.connection = None;
                        app.reminders.load_error = Some(error.clone());
                        app.reminders.watcher = None;
                        app.reminders.wake = None;
                        Err(error)
                    }
                };
                if let Some(missing) = missing_sections {
                    app.reminders.missing_sections = missing;
                }
                match result {
                    Ok(outcome) => {
                        if let Some(state) = app.reminders.connection.as_mut()
                            && state.revision == outcome.revision
                        {
                            state.last_sync = outcome.last_sync;
                        }
                        app.reminders.waiting = outcome.waiting;
                        if !outcome.waiting {
                            blocked.clear();
                        }
                        app.reminders.error = outcome.warning.then(|| outcome.detail.clone());
                        app.reminders.status = outcome.detail;
                    }
                    Err(error) => app.reminders.error = Some(error),
                }
                app.reminders.blocked_drafts = blocked;
                app.resume_saved_reminders(w, cx);
                app.refresh_provider_settings(cx);
                if changed {
                    app.refresh_files(w, cx);
                }
                if app.reminders.queued {
                    app.queue_reminder_sync(w, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests;
