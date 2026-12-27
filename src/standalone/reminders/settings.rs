//! Permission, list selection, note sharing and starting sync are separate
//! choices. Every delayed prompt is scoped to the same live folder.
use super::*;
mod recovery;

use model::List;
use recovery::{
    CreationReview, LocalTask, SECTION_CHANGED, SectionReview, approve_separate_export,
    creation_choices, reconnect_section, recover_export, section_choices,
};
use state::{Pair, Pending};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::standalone) enum SettingsAction {
    Connect,
    Reload,
    Toggle,
    Sync,
    Retry,
    Notes,
    Disconnect,
    Recover,
    CancelDeletion,
    ReviewSections,
    CancelRemoval,
}

const RELOAD: &str = "Retry loading Apple Reminders";

pub(in crate::standalone) struct Summary {
    pub identity: String,
    pub status: String,
    pub issue: Option<String>,
    pub synced: bool,
    pub running: bool,
    pub waiting_for_drafts: bool,
    pub detail: String,
}

impl Reminders {
    pub(in crate::standalone) fn notes_locked(&self) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|s| s.connected && s.scope_locked())
    }

    pub(super) fn summary(&self, workspace: Option<&std::path::Path>) -> Option<Summary> {
        let state = self.connection.as_ref().filter(|s| s.connected)?;
        let mut identity = if state.list.source_title == "On My Mac" {
            format!("{} on this Mac", state.list.title)
        } else {
            format!("{} in {}", state.list.title, state.list.source_title)
        };
        if let Some(name) = workspace.and_then(|path| path.file_name()) {
            identity.push_str(" for ");
            identity.push_str(&name.to_string_lossy());
        }
        let issue = self.issue().map(str::to_owned);
        let mut synced = false;
        let status = if self.running {
            "Syncing…".to_string()
        } else if issue.is_some() {
            "Needs attention".into()
        } else if !state.enabled {
            "Paused".into()
        } else if self.waiting {
            "Waiting for saved changes".into()
        } else if self.pending() {
            "Waiting to sync".into()
        } else if let Some(date) = &state.last_sync {
            synced = true;
            format!(
                "Synced at {}",
                date.rsplit_once(' ')
                    .map_or(date.as_str(), |(_, time)| time)
            )
        } else {
            "Waiting for changes".into()
        };
        let detail = self.detail();
        Some(Summary {
            identity,
            status,
            waiting_for_drafts: state.enabled && self.waiting && !self.running && issue.is_none(),
            issue,
            synced,
            running: self.running,
            detail,
        })
    }
}

impl AppView {
    pub(super) fn choose_reminder<T: 'static>(
        &mut self,
        title: &str,
        detail: &str,
        mut options: Vec<(String, T)>,
        selected: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        const PAGE: usize = 5;
        let title = title.to_owned();
        let detail = detail.to_owned();
        let generation = self.reminders.generation.clone();
        cx.spawn_in(w, async move |app, cx| {
            let mut first = 0;
            loop {
                let last = (first + PAGE).min(options.len());
                let mut buttons = vec![PromptButton::cancel("Cancel")];
                buttons.extend(
                    options[first..last]
                        .iter()
                        .map(|(name, _)| PromptButton::new(name.clone())),
                );
                if last < options.len() {
                    buttons.push(PromptButton::new("Show more"));
                }
                if first > 0 {
                    buttons.push(PromptButton::new("Previous"));
                }
                let valid = |app: &Self| {
                    !app.busy
                        && app.explorer.opening.is_none()
                        && Arc::ptr_eq(&generation, &app.reminders.generation)
                        && app
                            .explorer
                            .folder
                            .as_ref()
                            .is_some_and(|root| Arc::ptr_eq(root, &folder))
                };
                let Ok(Some(response)) = app.update_in(cx, |app, w, cx| {
                    valid(app)
                        .then(|| w.prompt(PromptLevel::Info, &title, Some(&detail), &buttons, cx))
                }) else {
                    return;
                };
                let Ok(choice) = response.await else {
                    return;
                };
                if choice == 0 || choice >= buttons.len() {
                    return;
                }
                let index = first + choice - 1;
                if index == last && last < options.len() {
                    first = last;
                    continue;
                }
                if index >= last {
                    first = first.saturating_sub(PAGE);
                    continue;
                }
                let _ = app.update_in(cx, |app, w, cx| {
                    if valid(app) {
                        selected(app, options.swap_remove(index).1, w, cx);
                    }
                });
                return;
            }
        })
        .detach();
    }

    pub(super) fn reminder_setup<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let generation = self.reminders.generation.clone();
        self.busy = true;
        cx.notify();
        let job = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                if !Arc::ptr_eq(&generation, &app.reminders.generation)
                    || !app
                        .explorer
                        .folder
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(current, &folder))
                {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(value) => done(app, value, w, cx),
                    Err(error) => {
                        Self::error("Apple Reminders", &error, w, cx);
                        app.reminders.error = Some(error);
                        app.refresh_provider_settings(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::standalone) fn show_reminder_settings(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() {
            return;
        }
        let Some(folder) = self.explorer.folder.as_ref() else {
            Self::error(
                "Apple Reminders",
                "Open a workspace to connect a Reminders list.",
                w,
                cx,
            );
            return;
        };
        if self.reminders.load_error.is_some() {
            self.show_provider_settings("Integrations", RELOAD, w, cx);
            return;
        }
        if self.tasks.linked_reminders {
            self.show_provider_settings("Integrations", "Apple Reminders", w, cx);
            return;
        }
        let workspace = folder.path.display();
        let mut detail = format!(
            "{workspace}\n\nAllow access to Apple Reminders to choose a list. Sync starts when you turn it on."
        );
        if let Some(error) = &self.reminders.error {
            detail.push_str("\n\n");
            detail.push_str(error);
        }
        self.choose_reminder(
            "Apple Reminders",
            &detail,
            vec![("Connect Reminders".into(), SettingsAction::Connect)],
            Self::reminder_action,
            w,
            cx,
        );
    }

    pub(in crate::standalone) fn reminder_summary(&self) -> Option<Summary> {
        self.reminders.summary(self.explorer.root())
    }

    pub(in crate::standalone) fn reminder_settings(
        &self,
    ) -> Vec<(SettingsAction, &'static str, String)> {
        use SettingsAction::*;
        if let Some(error) = &self.reminders.load_error {
            return vec![(Reload, RELOAD, error.clone())];
        }
        let Some(state) = self.reminders.connection.as_ref().filter(|s| s.connected) else {
            return Vec::new();
        };
        let summary = self.reminder_summary().unwrap();
        let list = format!("{}. {}", summary.identity, summary.status);
        let mut rows = vec![(Toggle, "Apple Reminders", list)];
        if self.reminders.notes_locked() {
            rows.push((Notes, "Sync notes", "Available after review.".into()));
        } else {
            rows.push((
                Notes,
                "Sync notes",
                if !state.notes {
                    "Task notes stay in Obim."
                } else if state.enabled {
                    "Share task notes with Apple Reminders as plain text."
                } else {
                    "Task notes will be shared when sync resumes."
                }
                .into(),
            ));
        }
        if state.enabled
            && state.removal.is_none()
            && !matches!(state.pending, Some(Pending::Export { .. }))
        {
            let (action, label) =
                if self.reminders.error.is_some() || self.reminders.watch_error.is_some() {
                    (Retry, "Retry sync")
                } else {
                    (Sync, "Sync now")
                };
            rows.push((
                action,
                "Manual sync",
                format!("{label} with “{}”", state.list.title),
            ));
        }
        if let Some(plan) = &state.removal {
            let project = state
                .sections
                .get(&plan.id)
                .map_or("this project", String::as_str);
            rows.push((
                ReviewSections,
                "Review linked project deletion…",
                format!("Review the interrupted deletion of “{project}”"),
            ));
            rows.push((
                CancelRemoval,
                "Cancel linked project deletion…",
                "Keep the linked project".into(),
            ));
        } else if state.enabled && !state.scope_locked() && self.reminders.missing_sections {
            rows.push((
                ReviewSections,
                "Review missing sections…",
                "Reconnect a section or review a project deletion".into(),
            ));
        }
        if let Some(pending) = &state.pending {
            let (action, title) = match pending {
                Pending::Export { common, .. } => ("Review reminder…", &common.title),
                Pending::Import { pair, .. } => ("Review task import…", &pair.common.title),
            };
            rows.push((Recover, action, title.clone()));
        }
        if !state.trash.is_empty() {
            rows.push((
                CancelDeletion,
                "Pending reminder deletions",
                "Keep reminders whose tasks are in Trash".into(),
            ));
        }
        if !state.enabled && !state.scope_locked() {
            rows.push((
                Disconnect,
                "Disconnect workspace…",
                "Release this list and keep both copies".into(),
            ));
        }
        rows
    }

    pub(in crate::standalone) fn reminder_notes_enabled(&self) -> bool {
        self.reminders
            .connection
            .as_ref()
            .is_some_and(|state| state.connected && state.notes)
    }

    pub(in crate::standalone) fn reminder_action(
        &mut self,
        action: SettingsAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() {
            return;
        }
        if action == SettingsAction::Notes && self.reminders.notes_locked() {
            return;
        }
        if action != SettingsAction::Connect
            && !self
                .reminder_settings()
                .iter()
                .any(|(item, _, _)| *item == action)
        {
            self.refresh_provider_settings(cx);
            return;
        }
        if action == SettingsAction::Reload {
            self.bind_reminders(w, cx);
            self.refresh_provider_settings(cx);
            if let Some(error) = &self.reminders.load_error {
                Self::error("Couldn’t load Apple Reminders", error, w, cx);
            }
            return;
        }
        if action == SettingsAction::Connect {
            // A setup prompt may outlive a local connection change. Never
            // request permission when the workspace cannot store a selection.
            if !self.explorer.store.enabled() {
                Self::error("Apple Reminders", "Local storage is unavailable.", w, cx);
                return;
            }
            if self.reminders.load_error.is_some() || self.tasks.linked_reminders {
                self.refresh_provider_settings(cx);
                return;
            }
            let store = match self
                .reminder_storage()
                .and_then(|store| Ok((store.read()?, store)))
            {
                Ok((state, store)) if state.as_ref().is_none_or(|s| !s.connected) => store,
                _ => {
                    self.bind_reminders(w, cx);
                    self.refresh_provider_settings(cx);
                    self.show_reminder_settings(w, cx);
                    return;
                }
            };
            let provider = self.reminders.setup_provider();
            self.reminder_setup(
                move || {
                    let preferred = store.desktop.preferred_list()?;
                    let reserved = store.reserved_lists()?;
                    let mut choices = provider.connect()?;
                    if let Some((source, id)) = preferred {
                        choices
                            .lists
                            .retain(|list| list.id == id && list.source_id == source);
                        choices.sources.clear();
                        if !choices.lists.iter().any(|list| list.writable) {
                            return Err(
                                "Make the original list in Obim available before connecting."
                                    .into(),
                            );
                        }
                    }
                    Ok((choices, store.read()?, reserved))
                },
                |app, (choices, saved, reserved), w, cx| {
                    app.choose_reminder_list(choices, saved, reserved, w, cx);
                },
                w,
                cx,
            );
            return;
        }
        let Some(mut state) = self.reminders.connection.clone() else {
            return;
        };
        match action {
            SettingsAction::Connect | SettingsAction::Reload => {}
            SettingsAction::Toggle if state.enabled => {
                state.enabled = false;
                self.apply_reminder_settings(state, w, cx);
            }
            SettingsAction::Toggle => {
                let notes = if state.notes {
                    "Task notes will also sync, including Markdown."
                } else {
                    "Task notes will stay in Obim."
                };
                let detail = format!(
                    "Share saved tasks, projects, stages, tags, due dates and priorities with “{}”. {notes} Tasks moved to Trash here can remove paired reminders. Keep only one instance of Obim connected to this list.",
                    state.list.title
                );
                self.choose_reminder(
                    "Enable two-way sync?",
                    &detail,
                    vec![("Enable sync".into(), ())],
                    move |app, (), w, cx| {
                        state.enabled = true;
                        app.apply_reminder_settings(state, w, cx);
                    },
                    w,
                    cx,
                );
            }
            SettingsAction::Notes if !state.notes => {
                let detail = format!(
                    "Share task notes, including Markdown, with “{}” when syncing. Other notes stay in Obim.",
                    state.list.title
                );
                self.choose_reminder(
                    "Sync task notes?",
                    &detail,
                    vec![("Sync notes".into(), ())],
                    move |app, (), w, cx| {
                        if let Err(error) = state.set_notes(true) {
                            Self::error("Apple Reminders", &error, w, cx);
                            return;
                        }
                        app.apply_reminder_settings(state, w, cx);
                    },
                    w,
                    cx,
                );
            }
            SettingsAction::Notes => {
                if let Err(error) = state.set_notes(false) {
                    Self::error("Apple Reminders", &error, w, cx);
                    return;
                }
                self.apply_reminder_settings(state, w, cx);
            }
            SettingsAction::Sync | SettingsAction::Retry => {
                if self.reminders.watcher.is_none() {
                    self.resume_reminders(w, cx);
                }
                if self.reminders.running {
                    self.reminders.queued = true;
                } else {
                    self.sync_reminders(w, cx);
                }
            }
            SettingsAction::Disconnect => {
                let detail = "Release the list and keep both copies. Saved pairings remain tied to this list.";
                self.choose_reminder(
                    "Disconnect this workspace?",
                    detail,
                    vec![("Disconnect".into(), ())],
                    move |app, (), w, cx| {
                        if let Err(error) = state.disconnect() {
                            Self::error("Apple Reminders", &error, w, cx);
                            return;
                        }
                        app.apply_reminder_settings(state, w, cx);
                    },
                    w,
                    cx,
                );
            }
            SettingsAction::Recover => self.review_reminder_creation(state, w, cx),
            SettingsAction::ReviewSections => {
                if let Some(plan) = state.removal.as_ref() {
                    self.review_reminder_section(plan.id.clone(), false, w, cx);
                    return;
                }
                let provider = self.reminders.setup_provider();
                let list = state.list.clone();
                self.reminder_setup(
                    move || {
                        let snapshot = provider.snapshot(&list)?;
                        Ok((section_choices(&state, &snapshot)?, state))
                    },
                    |app, (options, state), w, cx| {
                        if options.is_empty() {
                            app.sync_reminders(w, cx);
                            return;
                        }
                        let detail = format!(
                            "To reconnect, restore the section with its original name and reminders in “{}”.",
                            state.list.title
                        );
                        app.choose_reminder(
                            "Review missing sections",
                            &detail,
                            options,
                            move |app, choice, w, cx| match choice {
                                SectionReview::Reconnect { old, replacement } => {
                                    app.reconnect_reminder_section(state, old, replacement, w, cx);
                                }
                                SectionReview::Deletion(id) => app.review_reminder_section(id, true, w, cx),
                            },
                            w,
                            cx,
                        );
                    },
                    w,
                    cx,
                );
            }
            SettingsAction::CancelRemoval => {
                let detail = "Completed changes stay in place. Check Apple Reminders and Trash before restarting sync.";
                self.choose_reminder(
                    "Cancel the remaining project deletion?",
                    detail,
                    vec![("Cancel remaining steps".into(), ())],
                    move |app, (), w, cx| {
                        state.removal = None;
                        state.enabled = false;
                        app.apply_reminder_settings(state, w, cx);
                    },
                    w,
                    cx,
                );
            }
            SettingsAction::CancelDeletion => {
                let detail = "Cancel pending removals. Reminders without matching notes can be imported again as new tasks.";
                let title = format!("Keep reminders in “{}”?", state.list.title);
                self.choose_reminder(
                    &title,
                    detail,
                    vec![("Keep reminders".into(), ())],
                    move |app, (), w, cx| {
                        let Some(folder) = app.explorer.folder.clone() else {
                            return;
                        };
                        app.reminder_setup(
                            move || local_ids(&folder, None),
                            move |app, local, w, cx| {
                                for uuid in state.trash.keys() {
                                    if !local.contains_key(uuid) {
                                        state.pairs.remove(uuid);
                                    }
                                }
                                state.trash.clear();
                                app.apply_reminder_settings(state, w, cx);
                            },
                            w,
                            cx,
                        );
                    },
                    w,
                    cx,
                );
            }
        }
    }

    fn reconnect_reminder_section(
        &mut self,
        state: Connection,
        id: String,
        replacement: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let storage = Storage::new(&self.explorer.store, &folder);
        let directory = self.explorer.task_directory.clone();
        let provider = self.reminders.setup_provider();
        self.reminder_setup(
            move || {
                let mut engine =
                    Engine::start(state, storage, folder, directory, provider.as_ref())?;
                let projects = engine.scan()?;
                let project = engine.state.sections.get(&id).ok_or(SECTION_CHANGED)?;
                if !projects.iter().any(|p| p.name == *project) {
                    return Err("Restore the linked project in Obim before reconnecting.".into());
                }
                let locals = engine
                    .tasks
                    .values()
                    .filter_map(|task| {
                        Some((task.uuid.as_deref()?, task.task.fields.project.as_str()))
                    })
                    .collect();
                reconnect_section(
                    &mut engine.state,
                    &engine.snapshot,
                    &id,
                    &replacement,
                    &locals,
                )?;
                Ok(engine.state)
            },
            Self::apply_reminder_settings,
            w,
            cx,
        );
    }

    fn apply_reminder_settings(
        &mut self,
        mut state: Connection,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self
            .reminder_storage()
            .and_then(|storage| storage.save(&mut state))
        {
            Self::error("Couldn’t update Apple Reminders", &error, w, cx);
            return;
        }
        // A notes preference change does not resolve a failed sync. Keep the
        // warning and its repair action until the next sync checks the list.
        let warning = self
            .reminders
            .connection
            .as_ref()
            .filter(|old| old.notes != state.notes && old.list.same(&state.list))
            .map(|_| {
                (
                    self.reminders.error.clone(),
                    self.reminders.missing_sections,
                )
            });
        self.bind_reminders(w, cx);
        if let Some((error, missing)) = warning
            && self.reminders.connection.as_ref().is_some_and(|current| {
                current.revision == state.revision && current.list.same(&state.list)
            })
        {
            self.reminders.error = error;
            self.reminders.missing_sections = missing;
        }
        cx.notify();
        if self.provider_settings_id().is_some() {
            self.refresh_provider_settings(cx);
        } else if state.connected && !state.enabled {
            self.show_reminder_settings(w, cx);
        }
    }

    pub(super) fn check_reminder_list(
        &mut self,
        list: List,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(message) = list.check() {
            Self::error("Apple Reminders", &message, w, cx);
            return;
        }
        let provider = self.reminders.setup_provider();
        self.reminder_setup(
            move || provider.snapshot(&list),
            Self::connect_reminder_list,
            w,
            cx,
        );
    }

    pub(super) fn finish_reminder_connection(
        &mut self,
        _: (),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bind_reminders(w, cx);
        self.refresh_provider_settings(cx);
        self.show_reminder_settings(w, cx);
    }

    fn review_reminder_creation(
        &mut self,
        state: Connection,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = &state.pending else {
            return;
        };
        let Pending::Export { common, .. } = pending else {
            self.confirm_import_retry(state, w, cx);
            return;
        };
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let title = common.title.clone();
        let provider = self.reminders.setup_provider();
        self.reminder_setup(
            move || {
                let snapshot = provider.snapshot(&state.list)?;
                let choices = creation_choices(&state, &snapshot, &local_ids(&folder, Some(&state))?)?;
                Ok((choices, state, title))
            },
            |app, (choices, state, title), w, cx| {
                let detail = format!(
                    "Choose the reminder created for “{title}” in “{}”. If a matching reminder belongs to another task, rename it in Apple Reminders and review again.",
                    state.list.title
                );
                app.choose_reminder(
                    "Review reminder",
                    &detail,
                    choices,
                    move |app, choice, w, cx| app.resolve_reminder_creation(state, choice, w, cx),
                    w,
                    cx,
                );
            },
            w,
            cx,
        );
    }

    fn resolve_reminder_creation(
        &mut self,
        mut state: Connection,
        choice: CreationReview,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let provider = self.reminders.setup_provider();
        match choice {
            CreationReview::Link(candidate) => {
                self.reminder_setup(
                    move || {
                        let snapshot = provider.snapshot(&state.list)?;
                        let locals = local_ids(&folder, Some(&state))?;
                        recover_export(&mut state, &snapshot, &candidate, &locals)?;
                        Ok(state)
                    },
                    Self::apply_reminder_settings,
                    w,
                    cx,
                );
            }
            CreationReview::ProjectUnavailable => Self::error(
                "Check the task’s project",
                recovery::PROJECT_UNAVAILABLE,
                w,
                cx,
            ),
            CreationReview::Ambiguous => Self::error(
                "Identical reminders",
                "Rename the matching reminder in Apple Reminders, then review it again.",
                w,
                cx,
            ),
            CreationReview::CreateSeparate(approval) => self.choose_reminder(
                "Create a separate reminder?",
                "Choose this only if the existing reminders are unrelated. Sync can import them as separate tasks.",
                vec![("Create separately".into(), approval)],
                move |app, approval, w, cx| {
                    app.reminder_setup(
                        move || {
                            let snapshot = provider.snapshot(&state.list)?;
                            let locals = local_ids(&folder, Some(&state))?;
                            approve_separate_export(&mut state, &snapshot, approval, &locals)?;
                            Ok(state)
                        },
                        Self::apply_reminder_settings,
                        w,
                        cx,
                    );
                },
                w,
                cx,
            ),
        }
    }

    fn confirm_import_retry(
        &mut self,
        mut state: Connection,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let Some(Pending::Import { .. }) = &state.pending else {
            return;
        };
        let provider = self.reminders.setup_provider();
        self.choose_reminder(
            "Retry task creation?",
            "Check Files for a moved or renamed task first. If the original reminder is gone, this clears the unfinished import.",
            vec![("Retry creation".into(), ())],
            move |app, (), w, cx| {
                // Check after confirmation. The note can reappear while
                // the user is checking Files or another window is saving.
                app.reminder_setup(
                    move || {
                        prepare_import_retry(&mut state, &folder, provider.as_ref())?;
                        Ok(state)
                    },
                    Self::apply_reminder_settings,
                    w,
                    cx,
                );
            },
            w,
            cx,
        );
    }
}

pub(super) fn prepare_import_retry(
    state: &mut Connection,
    folder: &Folder,
    provider: &dyn Provider,
) -> Result<()> {
    let Some(Pending::Import {
        uuid,
        pair,
        planned,
    }) = &state.pending
    else {
        return Err("Review the interrupted task import again.".into());
    };
    if local_ids(folder, None)?.contains_key(uuid) {
        return Err("The task already exists. Sync again to recover the pairing.".into());
    }
    if *planned {
        if engine::path_present(folder, &pair.path)? {
            return Err(format!(
                "{} is occupied. Restore the original reminders-id or move the unrelated file before retrying.",
                pair.path.display()
            ));
        }
        // Keep the reserved name and UUID for the actual publication. A
        // file arriving after this check must still stop normal recovery.
        let snapshot = provider.snapshot(&state.list)?;
        if snapshot
            .find(&pair.native, pair.external.as_deref())?
            .is_some()
        {
            return Ok(());
        }
    }
    // Legacy receipts have no reserved filename. A vanished reminder has
    // no import to resume. Both require the explicit review above.
    state.pending = None;
    Ok(())
}

fn local_ids(folder: &Folder, review: Option<&Connection>) -> Result<BTreeMap<String, LocalTask>> {
    let index = folder
        .scan_tasks(&Default::default())
        .map_err(|e| e.to_string())?;
    if index.skipped > 0 {
        return Err("Some notes could not be read. Restore them before retrying.".into());
    }
    let mut ids = BTreeMap::new();
    for task in index.notes {
        let target = review.filter(
            |s| matches!(&s.pending, Some(Pending::Export { path, .. }) if *path == task.path),
        );
        let saved = engine::Local::load(folder, task.clone(), target.is_some_and(|s| s.notes))?;
        if let Some(id) = &saved.uuid {
            let local = LocalTask {
                path: task.path.clone(),
                source_hash: engine::source_hash(&task),
                current: target.and_then(|s| saved.shared(s).ok()),
            };
            if ids.insert(id.clone(), local).is_some() {
                return Err("Two tasks have the same Reminders identity. Restore the original task before retrying.".into());
            }
        }
    }
    Ok(ids)
}
