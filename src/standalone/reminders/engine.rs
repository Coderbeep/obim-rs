//! Reconcile one guarded effect at a time. Every step consumes a fresh
//! workspace scan, and every native mutation returns a new list revision.
use super::{
    Result,
    model::{Shared, Snapshot, key, required},
    note,
    provider::Provider,
    state::{Connection, Pair, Pending, Storage},
};
use crate::standalone::{
    explorer::{Folder, TaskIndex},
    tasks::board::{Assignment, LayoutChange, Project, ProjectEdit},
};
use note::{Change, Fields, Key, Status, TaskNote};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
    time::SystemTime,
};

pub(super) enum Effect {
    Local(LocalWrite),
    Apple(NativeWrite),
    Done,
}

pub(super) enum LocalWrite {
    Task(Arc<TaskNote>, Change),
    Create { path: Key, source: String },
    Layout(ProjectEdit),
    Rename(Assignment, Vec<Arc<TaskNote>>),
}

pub(super) struct NativeWrite {
    input: Value,
    target: Target,
    pub(super) guard: Option<Arc<TaskNote>>,
}

enum Target {
    Section,
    Pair {
        uuid: String,
        path: Key,
        shared: Shared,
    },
    Delete {
        uuid: String,
    },
}

pub(super) struct Local {
    pub(super) task: Arc<TaskNote>,
    pub(super) uuid: Option<String>,
    tags: Vec<String>,
    body: Option<String>,
}

fn read(folder: &Folder, task: &TaskNote) -> Result<String> {
    let (_, session) = folder
        .read_bounded_note(&task.path, None, note::MAX_BYTES as u64)
        .map_err(|e| e.to_string())?;
    let text = session.snapshot().text().to_string();
    task.verify(&text).map_err(|e| e.to_string())?;
    Ok(text)
}

// TaskNote.version covers the full Markdown source, including private content
// and YAML outside the shared reminder fields. Store only its SHA-256 digest.
pub(super) fn source_hash(task: &TaskNote) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(64);
    for byte in task.version {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

pub(super) fn path_present(folder: &Folder, path: &Key) -> Result<bool> {
    match folder.path.join(path).symlink_metadata() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err("The task path could not be checked. No reminder was deleted.".into()),
    }
}

impl Local {
    fn detached(&self, state: &Connection) -> bool {
        self.uuid
            .as_ref()
            .and_then(|id| state.pairs.get(id))
            .is_some_and(|pair| pair.deleted)
    }

    pub(super) fn load(folder: &Folder, task: Arc<TaskNote>, notes: bool) -> Result<Self> {
        let source = read(folder, &task)?;
        let (uuid, tags) = note::reminder_metadata(&source)?;
        let body = if notes {
            Some(note::body(&source).ok_or("Missing task body.")?.to_owned())
        } else {
            None
        };
        Ok(Self {
            task,
            uuid,
            tags,
            body,
        })
    }

    pub(super) fn shared(&self, state: &Connection) -> Result<Shared> {
        let project = key(&self.task.fields.project);
        let section = if project == "inbox" {
            None
        } else {
            Some(
                state
                    .sections
                    .iter()
                    .find(|(_, name)| key(name) == project)
                    .ok_or("Review this project’s Reminders section.")?
                    .0
                    .clone(),
            )
        };
        Shared::local(&self.task, section, self.body.clone(), self.tags.clone())
    }
}

pub(super) struct Engine {
    pub state: Connection,
    pub storage: Storage,
    pub folder: Arc<Folder>,
    pub directory: PathBuf,
    pub snapshot: Snapshot,
    pub waiting: bool,
    pub warnings: BTreeSet<String>,
    missing: BTreeSet<String>,
    pub(super) index: TaskIndex,
    pub(super) tasks: BTreeMap<Key, Arc<Local>>,
    steps: usize,
}

impl Engine {
    pub fn start(
        state: Connection,
        storage: Storage,
        folder: Arc<Folder>,
        directory: PathBuf,
        provider: &dyn Provider,
    ) -> Result<Self> {
        storage.check(&state)?;
        folder.check().map_err(|e| e.to_string())?;
        let snapshot = provider.snapshot(&state.list)?;
        storage.check(&state)?;
        Ok(Self {
            state,
            storage,
            folder,
            directory,
            snapshot,
            waiting: false,
            warnings: BTreeSet::new(),
            missing: BTreeSet::new(),
            index: TaskIndex::default(),
            tasks: BTreeMap::new(),
            steps: 0,
        })
    }

    fn save(&mut self) -> Result<()> {
        self.storage.save(&mut self.state)
    }

    pub(super) fn scan(&mut self) -> Result<Vec<Project>> {
        let index = self
            .folder
            .scan_tasks(&self.index)
            .map_err(|e| e.to_string())?;
        if let Some(error) = index.layout_error {
            return Err(error);
        }
        if index.skipped > 0 {
            return Err("Some notes could not be checked. Restore access or shorten oversized tasks before syncing.".into());
        }
        let mut ids = BTreeSet::new();
        let mut tasks = BTreeMap::new();
        for task in &index.notes {
            let local = match self.tasks.get(&task.path) {
                Some(local) if Arc::ptr_eq(task, &local.task) => local.clone(),
                _ => Arc::new(
                    Local::load(&self.folder, task.clone(), self.state.notes)
                        .map_err(|e| format!("Check “{}”. {e}", task.path.display()))?,
                ),
            };
            if local
                .uuid
                .as_ref()
                .is_some_and(|id| !ids.insert(id.clone()))
            {
                return Err(
                    "Two tasks have the same reminders-id. Restore unique IDs before syncing."
                        .into(),
                );
            }
            tasks.insert(task.path.clone(), local);
        }
        let projects = index.layout.with_discovered(&index.notes);
        self.index = index;
        self.tasks = tasks;
        Ok(projects)
    }

    fn projects(
        &mut self,
        projects: &[Project],
        protected: &BTreeSet<Key>,
    ) -> Result<Option<Effect>> {
        for (id, old) in self.state.sections.clone() {
            let Some(section) = self.snapshot.sections.iter().find(|s| s.id == id) else {
                if self
                    .snapshot
                    .sections
                    .iter()
                    .any(|s| key(&s.title) == key(&old))
                {
                    return Err(format!(
                        "The “{old}” section has a different identity. Review the connection before retrying."
                    ));
                }
                self.missing.insert(id.clone());
                self.warnings.insert(format!(
                    "The “{old}” section is missing. Your tasks are still in Obim."
                ));
                continue;
            };
            if let Some(target) = self.state.renames.get(&id) {
                if old != *target
                    && self
                        .index
                        .notes
                        .iter()
                        .any(|task| task.fields.project == old && protected.contains(&task.path))
                {
                    return Err(format!(
                        "Save drafts from “{old}” before syncing its project rename."
                    ));
                }
                if section.title == *target {
                    self.state.sections.insert(id.clone(), target.clone());
                    self.state.renames.remove(&id);
                    self.save()?;
                    return self.projects(projects, protected);
                }
                if section.title != old || !projects.iter().any(|p| p.name == *target) {
                    return Err(format!(
                        "“{old}” was renamed differently in both apps. Resolve both names before retrying."
                    ));
                }
                let mut input = self.snapshot.request("rename-section");
                input["id"] = json!(id);
                input["expectedTitle"] = json!(old);
                input["title"] = json!(target);
                return Ok(Some(Effect::Apple(NativeWrite {
                    input,
                    target: Target::Section,
                    guard: None,
                })));
            }
            let name = note::normalize(&section.title);
            if name == old {
                continue;
            }
            let old_project = projects.iter().find(|p| p.name == old);
            let current = projects.iter().find(|p| key(&p.name) == key(&name));
            if old_project.is_none() && current.is_some_and(|p| p.name == name) {
                self.state.sections.insert(id, name);
                continue;
            }
            if current.is_some_and(|p| p.name != old && p.configured) {
                return Err(format!(
                    "The new section name “{name}” is already a project."
                ));
            }
            let members = self
                .index
                .notes
                .iter()
                .filter(|task| key(&task.fields.project) == key(&old))
                .cloned()
                .collect::<Vec<_>>();
            if members.iter().any(|task| protected.contains(&task.path)) {
                return Err(format!(
                    "Save or revert drafts in “{old}” before applying the section rename."
                ));
            }
            let assignment = Assignment {
                from: old,
                to: Some(name),
                configured: old_project.is_some_and(|p| p.configured),
            };
            self.folder
                .check_project_layout(&self.index, &assignment)
                .map_err(|e| e.to_string())?;
            return Ok(Some(Effect::Local(LocalWrite::Rename(assignment, members))));
        }
        for section in &self.snapshot.sections {
            let name = note::normalize(&section.title);
            if !projects.iter().any(|p| key(&p.name) == key(&name)) {
                return Ok(Some(Effect::Local(LocalWrite::Layout(
                    ProjectEdit::Create {
                        name,
                        color: 0x89c0fa,
                    },
                ))));
            }
            self.state.sections.insert(section.id.clone(), name);
        }
        // Restoring a trashed note must not recreate its deleted section.
        // A newly configured project or another active task can still do so.
        let active = self
            .tasks
            .values()
            .filter(|local| !local.detached(&self.state))
            .map(|local| key(&local.task.fields.project))
            .collect::<BTreeSet<_>>();
        for project in projects {
            let project_key = key(&project.name);
            if project_key == "inbox"
                || !project.configured && !active.contains(&project_key)
                || self
                    .state
                    .sections
                    .values()
                    .any(|name| key(name) == project_key)
            {
                continue;
            }
            let mut input = self.snapshot.request("create-section");
            input["title"] = json!(project.name);
            return Ok(Some(Effect::Apple(NativeWrite {
                input,
                target: Target::Section,
                guard: None,
            })));
        }
        Ok(None)
    }

    fn fields(&self, shared: &Shared, local: Fields) -> Result<Fields> {
        let project = match &shared.section {
            Some(id) => self
                .state
                .sections
                .get(id)
                .ok_or("The reminder section is unavailable.")?
                .clone(),
            None => "Inbox".into(),
        };
        Ok(Fields {
            title: shared.title.clone(),
            project,
            stage: shared.stage,
            due: shared.due,
            priority: shared.priority,
            tags: shared.tags.clone(),
            // Obim-only fields, including blockers, survive remote edits.
            ..local
        })
    }

    fn import(&mut self, row: &Value, shared: Shared, uuid: String, path: Key) -> Result<Effect> {
        let pair = Pair::from_row(path.clone(), row, shared.clone())?;
        let fields = self.fields(&shared, Fields::new("Inbox"))?;
        let today = note::today();
        let source = note::create(&fields, "", today).map_err(|e| e.to_string())?;
        let task = note::parse(path.clone(), &source, SystemTime::now())
            .ok_or("Invalid imported task.")?;
        let source = Change::Reminder {
            uuid: uuid.clone(),
            fields,
            status: shared.completed.then_some(Status::Done),
            body: shared.body,
        }
        .apply(&task, &source, today)
        .map_err(|e| e.to_string())?;
        let pending = Pending::Import {
            uuid,
            pair,
            planned: true,
        };
        if self.state.pending.as_ref() != Some(&pending) {
            self.state.pending = Some(pending);
            self.save()?;
        }
        Ok(Effect::Local(LocalWrite::Create { path, source }))
    }

    fn recover(&mut self, protected: &BTreeSet<Key>) -> Result<Option<Effect>> {
        match self.state.pending.as_ref() {
            None => return Ok(None),
            Some(Pending::Export {
                uuid,
                path,
                approval: Some(approved),
                ..
            }) => {
                let local = self.tasks.get(path).filter(|local| {
                    local.uuid.as_ref() == Some(uuid)
                        && source_hash(&local.task) == approved.source_hash
                        && self.snapshot.metadata_revision == approved.list_revision
                });
                let Some(local) = local.cloned() else {
                    return Err("The task or list changed. Review the reminder again.".into());
                };
                if protected.contains(path) {
                    return Err("Save or revert the task draft before creating a reminder.".into());
                }
                // Only this task can act on the decision. The write below
                // replaces the approval with a fresh interruption receipt.
                return self.task(&local);
            }
            Some(Pending::Export { common, .. }) => {
                let title = &common.title;
                return Err(format!(
                    "Creating “{title}” was interrupted. Review the reminders in Settings."
                ));
            }
            Some(Pending::Import {
                uuid,
                pair,
                planned,
            }) => {
                if uuid::Uuid::parse_str(uuid).is_err()
                    || pair.deleted
                    || self.state.pairs.contains_key(uuid)
                {
                    return Err("Review the interrupted task pairing before retrying.".into());
                }
                let local = self
                    .tasks
                    .values()
                    .find(|local| local.uuid.as_ref() == Some(uuid));
                let path = local.map_or(&pair.path, |local| &local.task.path);
                if protected.contains(path) {
                    return Err(
                        "Save or revert the task draft before resuming the interrupted import."
                            .into(),
                    );
                }
                let remote = self.snapshot.find(&pair.native, pair.external.as_deref())?;
                let Some(local) = local else {
                    // A legacy receipt does not know which filename was chosen.
                    // Never guess a path or adopt a different note by title.
                    if !*planned {
                        return Err("Task creation was interrupted. Verify the workspace before confirming a retry.".into());
                    }
                    if self.index.contains_note(path) {
                        return Err(format!(
                            "Another note occupies {}. Review the interrupted import.",
                            path.display()
                        ));
                    }
                    let row = remote
                        .ok_or(
                            "The reminder is missing. Review the interrupted import in Settings.",
                        )?
                        .clone();
                    let shared = Shared::remote(&row, self.state.notes)?;
                    return self
                        .import(&row, shared, uuid.clone(), path.clone())
                        .map(Some);
                };
                if self.state.notes {
                    let body = local
                        .body
                        .as_deref()
                        .ok_or("Missing imported task notes.")?;
                    let original = pair.notes_hash.as_ref() == Some(&super::model::hash(body));
                    if !original && remote.and_then(|row| row["notes"].as_str()) != Some(body) {
                        return Err("The interrupted import has different notes. Make both copies match before resuming. Both copies were kept.".into());
                    }
                }
                // Compare later Apple edits with the exact fields we imported.
                // Re-reading the current reminder as the baseline loses changes.
                let mut pair = pair.clone();
                pair.path = local.task.path.clone();
                pair.source_hash = Some(source_hash(&local.task));
                self.state.pairs.insert(uuid.clone(), pair);
            }
        }
        self.state.pending = None;
        self.save()?;
        Ok(None)
    }

    fn task(&mut self, local: &Local) -> Result<Option<Effect>> {
        if local.detached(&self.state) {
            return Ok(None);
        }
        let task = &local.task;
        let shared = local.shared(&self.state)?;
        if shared
            .section
            .as_ref()
            .is_some_and(|id| self.missing.contains(id))
        {
            return Ok(None);
        }
        let Some(uuid) = &local.uuid else {
            if self
                .state
                .pairs
                .values()
                .any(|pair| !pair.deleted && pair.path == task.path)
            {
                return Err("Restore this task’s reminders-id before syncing.".into());
            }
            return Ok(Some(Effect::Local(LocalWrite::Task(
                task.clone(),
                Change::Reminder {
                    fields: task.fields.clone(),
                    uuid: uuid::Uuid::new_v4().to_string(),
                    status: None,
                    body: None,
                },
            ))));
        };
        if let Some(pair) = self.state.pairs.get(uuid) {
            if pair
                .common
                .section
                .as_ref()
                .is_some_and(|id| self.missing.contains(id))
            {
                return Ok(None);
            }
            let Some(row) = self.snapshot.find(&pair.native, pair.external.as_deref())? else {
                if task.status != Status::Cancelled {
                    return Ok(Some(Effect::Local(LocalWrite::Task(
                        task.clone(),
                        Change::Reminder {
                            uuid: uuid.clone(),
                            fields: task.fields.clone(),
                            status: Some(Status::Cancelled),
                            body: None,
                        },
                    ))));
                }
                self.state.pairs.get_mut(uuid).unwrap().deleted = true;
                return Ok(None);
            };
            let remote = Shared::remote(row, self.state.notes)?;
            let merged = pair
                .common
                .merge(pair.notes_hash.as_deref(), &shared, &remote)?;
            if merged != shared {
                let fields = self.fields(&merged, task.fields.clone())?;
                let status =
                    (merged.completed != shared.completed).then_some(if merged.completed {
                        Status::Done
                    } else {
                        Status::Open
                    });
                let body = if merged.body != shared.body {
                    merged.body
                } else {
                    None
                };
                return Ok(Some(Effect::Local(LocalWrite::Task(
                    task.clone(),
                    Change::Reminder {
                        uuid: uuid.clone(),
                        fields,
                        status,
                        body,
                    },
                ))));
            }
            if merged == remote {
                let mut pair = Pair::from_row(task.path.clone(), row, merged)?;
                pair.source_hash = Some(source_hash(task));
                self.state.pairs.insert(uuid.clone(), pair);
                return Ok(None);
            }
            let mut input = self.snapshot.request("section-upsert");
            input["expected"] = row.clone();
            input["reminder"] = merged.native(&self.snapshot.list);
            input["reminder"]["id"] = row["id"].clone();
            if let Some(external) = row.get("externalId") {
                input["reminder"]["externalId"] = external.clone();
            }
            let target = Target::Pair {
                uuid: uuid.clone(),
                path: task.path.clone(),
                shared: merged,
            };
            return Ok(Some(Effect::Apple(NativeWrite {
                input,
                target,
                guard: Some(task.clone()),
            })));
        }
        if self
            .state
            .pairs
            .values()
            .any(|pair| !pair.deleted && pair.path == task.path)
        {
            return Err("This filename already belongs to a different reminder. Restore its original reminders-id.".into());
        }
        let mut input = self.snapshot.request("section-upsert");
        input["reminder"] = shared.native(&self.snapshot.list);
        // A request rejected before it could reach the helper is not an
        // interrupted Apple creation. Keep sync available for other tasks.
        super::provider::encode_request(&input)?;
        let target = Target::Pair {
            uuid: uuid.clone(),
            path: task.path.clone(),
            shared,
        };
        Ok(Some(Effect::Apple(NativeWrite {
            input,
            target,
            guard: Some(task.clone()),
        })))
    }

    // A restored UUID or any replacement at the old path revokes Trash
    // consent. Persist that before another operation can fail or be retried.
    fn clear_restored_trash(&mut self, local_ids: &BTreeSet<String>) -> Result<()> {
        let mut restored = Vec::new();
        let mut checked = Ok(());
        for uuid in self.state.trash.keys() {
            let pair = self.state.pairs.get(uuid).ok_or("Missing task pairing.")?;
            if local_ids.contains(uuid) {
                restored.push(uuid.clone());
                continue;
            }
            match path_present(&self.folder, &pair.path) {
                Ok(true) => restored.push(uuid.clone()),
                Ok(false) => {}
                Err(error) => checked = Err(error),
            }
        }
        if !restored.is_empty() {
            for uuid in restored {
                self.state.trash.remove(&uuid);
            }
            self.save()?;
        }
        checked
    }

    fn removals(&mut self, local_ids: &BTreeSet<String>) -> Result<Option<Effect>> {
        let mut restored = None;
        for (uuid, pair) in &mut self.state.pairs {
            if local_ids.contains(uuid)
                || pair.deleted
                || pair
                    .common
                    .section
                    .as_ref()
                    .is_some_and(|id| self.missing.contains(id))
            {
                continue;
            }
            let confirmed = self
                .state
                .trash
                .get(uuid)
                .is_some_and(|receipt| receipt.confirmed);
            let row = self.snapshot.find(&pair.native, pair.external.as_deref())?;
            if !confirmed && row.is_some() {
                self.warnings.insert(format!(
                    "Restore {} to resume its pairing. Its reminder was kept.",
                    pair.path.display()
                ));
                continue;
            }
            if path_present(&self.folder, &pair.path)? {
                restored = Some(uuid.clone());
                break;
            }
            let Some(row) = row else {
                // Both copies are gone. Keep their IDs detached so restoring
                // either copy later does not silently re-create the other.
                self.state.trash.remove(uuid);
                pair.deleted = true;
                continue;
            };
            let mut observed = Shared::remote(row, self.state.notes)?;
            let notes_hash = observed.body.take().as_deref().map(super::model::hash);
            if row["id"] != pair.native
                || row["revision"] != pair.revision
                || observed != pair.common
                || notes_hash != pair.notes_hash
            {
                self.warnings.insert(format!(
                    "{} changed in Apple Reminders after the last sync. Its reminder was kept.",
                    pair.path.display()
                ));
                continue;
            }
            let mut input = self.snapshot.request("section-delete");
            input["id"] = row["id"].clone();
            input["externalId"] = row["externalId"].clone();
            input["expected"] = row.clone();
            return Ok(Some(Effect::Apple(NativeWrite {
                input,
                target: Target::Delete { uuid: uuid.clone() },
                guard: None,
            })));
        }
        if let Some(uuid) = restored {
            if self.state.trash.remove(&uuid).is_some() {
                self.save()?;
            }
            return Err("The original task path still exists. No reminder was deleted.".into());
        }
        Ok(None)
    }

    // A rotated Apple ID can resolve by external ID to another task's direct
    // match. Reject ambiguity before sync or a destructive project operation.
    // Reserve even protected and detached pairs against duplicate imports.
    pub(super) fn paired_ids(&self) -> Result<BTreeSet<String>> {
        let pending = match &self.state.pending {
            Some(Pending::Import { pair, .. }) => Some(pair),
            _ => None,
        };
        let mut paired = BTreeSet::new();
        for pair in self.state.pairs.values().chain(pending) {
            if let Some(row) = self.snapshot.find(&pair.native, pair.external.as_deref())?
                && !paired.insert(required(row, "id")?.to_owned())
            {
                return Err("Two tasks refer to the same Apple reminder. Review the pairings before syncing.".into());
            }
        }
        Ok(paired)
    }

    pub fn next(&mut self, protected: &BTreeSet<Key>) -> Result<Effect> {
        self.storage.check(&self.state)?;
        if self.state.removal.is_some() {
            return Err("Review the interrupted project deletion in Reminders settings.".into());
        }
        let projects = self.scan();
        let ids = if projects.is_ok() {
            self.tasks
                .values()
                .filter_map(|local| local.uuid.clone())
                .collect::<BTreeSet<_>>()
        } else {
            BTreeSet::new()
        };
        // Even a malformed replacement must revoke the earlier Trash action.
        if !self.state.trash.is_empty() {
            self.folder.check().map_err(|e| e.to_string())?;
            self.clear_restored_trash(&ids)?;
        }
        let projects = projects?;
        self.steps += 1;
        if self.steps
            > 32 + 6
                * (self.tasks.len()
                    + self.snapshot.reminders.len()
                    + self.snapshot.sections.len()
                    + projects.len()
                    + self.state.pairs.len())
        {
            return Err(
                "Reminders kept changing during sync. Check the list before retrying.".into(),
            );
        }
        self.warnings.clear();
        self.missing.clear();
        self.waiting = false;
        let paired = self.paired_ids()?;
        if let Some(action) = self.recover(protected)? {
            return Ok(action);
        }
        if let Some(action) = self.projects(&projects, protected)? {
            return Ok(action);
        }
        if let Some(action) = self.removals(&ids)? {
            return Ok(action);
        }
        for local in self.tasks.values().cloned().collect::<Vec<_>>() {
            if protected.contains(&local.task.path) {
                self.waiting = true;
                continue;
            }
            match self.task(&local) {
                Ok(Some(action)) => return Ok(action),
                Ok(None) => {}
                Err(error) => {
                    self.warnings
                        .insert(format!("Check “{}”. {error}", local.task.path.display()));
                }
            }
        }
        let incoming = self
            .snapshot
            .reminders
            .iter()
            .filter(|row| row["id"].as_str().is_some_and(|id| !paired.contains(id)));
        for row in incoming {
            match Shared::remote(row, self.state.notes) {
                Ok(shared) => {
                    let path = self
                        .folder
                        .plan_task_in(&self.directory, &shared.title, |path| {
                            // A missing task can still be restored at its paired path.
                            self.state
                                .pairs
                                .values()
                                .any(|pair| !pair.deleted && pair.path.as_ref() == path)
                        })
                        .map_err(|e| e.to_string())?;
                    if protected.contains(&path) {
                        self.waiting = true;
                        continue;
                    }
                    let row = row.clone();
                    return self.import(&row, shared, uuid::Uuid::new_v4().to_string(), path);
                }
                Err(message) => {
                    let title = row["title"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty() && !s.contains(char::is_control));
                    let warning = match title {
                        Some(title) => format!("Check “{title}” in Apple Reminders. {message}"),
                        None => format!("Check the reminder title in Apple Reminders. {message}"),
                    };
                    self.warnings.insert(warning);
                }
            }
        }
        self.state.list = self.snapshot.list.clone();
        let mut saved = self
            .storage
            .read()?
            .ok_or("The Reminders connection changed. Refresh and retry.")?;
        let complete = self.warnings.is_empty() && !self.waiting;
        // Successful polls update the visible time. A clock tick alone must
        // not rotate the durable revision or invalidate an in-flight receipt.
        let record_time = complete && (saved.last_sync.is_none() || self.steps > 1);
        saved.last_sync.clone_from(&self.state.last_sync);
        let changed = saved != self.state;
        if complete {
            self.state.last_sync = Some(chrono::Local::now().format("%Y-%m-%d %H:%M").to_string());
        }
        if changed || record_time {
            self.save()?;
        } else {
            self.storage.check(&self.state)?;
        }
        Ok(Effect::Done)
    }

    pub fn local(
        &mut self,
        write: LocalWrite,
        mut apply: impl FnMut(&TaskNote, &Change) -> Result<()>,
    ) -> Result<()> {
        self.storage.check(&self.state)?;
        self.folder.check().map_err(|e| e.to_string())?;
        match write {
            LocalWrite::Create { path, source } => {
                if !matches!(
                    &self.state.pending,
                    Some(Pending::Import { pair, planned: true, .. }) if pair.path == path
                ) {
                    return Err("The planned import changed. Review it before retrying.".into());
                }
                self.folder
                    .create_planned_task(&path, &source)
                    .map_err(|e| e.to_string())?;
            }
            LocalWrite::Layout(project) => {
                self.folder
                    .save_task_layout(LayoutChange {
                        project: Some(project),
                        ..Default::default()
                    })
                    .map_err(|e| e.to_string())?;
            }
            LocalWrite::Rename(assignment, members) => {
                self.folder
                    .check_project_layout(&self.index, &assignment)
                    .map_err(|e| e.to_string())?;
                let change = Change::Project(assignment.to.clone());
                for task in members {
                    apply(&task, &change)?;
                }
                self.folder
                    .save_task_layout(assignment.layout())
                    .map_err(|e| e.to_string())?;
            }
            LocalWrite::Task(task, change) => {
                apply(&task, &change)?;
                if matches!(
                    change,
                    Change::Reminder {
                        status: Some(Status::Done | Status::Cancelled),
                        ..
                    }
                ) {
                    self.folder
                        .save_task_layout(LayoutChange {
                            pin: Some((task.path.clone(), false)),
                            ..Default::default()
                        })
                        .map_err(|e| format!("Task saved. Couldn’t clear its pin. {e}"))?;
                }
            }
        }
        Ok(())
    }

    pub fn remote(&mut self, write: NativeWrite, provider: &dyn Provider) -> Result<()> {
        self.storage.check(&self.state)?;
        self.folder.check().map_err(|e| e.to_string())?;
        if let Some(task) = &write.guard {
            read(&self.folder, task)?;
        }
        if let Target::Pair { uuid, path, shared } = &write.target
            && write.input.get("expected").is_none()
        {
            self.state.pending = Some(Pending::Export {
                uuid: uuid.clone(),
                path: path.clone(),
                common: shared.clone(),
                notes_hash: shared.body.as_deref().map(super::model::hash),
                approval: None,
            });
            self.save()?;
        }
        if let Target::Delete { uuid } = &write.target {
            let pair = self
                .state
                .pairs
                .get(uuid)
                .ok_or("The deleted task pairing changed.")?;
            if path_present(&self.folder, &pair.path)? {
                self.state.trash.remove(uuid);
                self.save()?;
                return Err("The task was restored. Review the pairing before retrying.".into());
            }
        }
        self.storage.check(&self.state)?;
        let reply = provider.request(write.input)?;
        let next = Snapshot::decode(&reply, &self.state.list)?;
        self.storage.check(&self.state)?;
        match write.target {
            Target::Section => {}
            Target::Delete { uuid } => {
                let pair = self
                    .state
                    .pairs
                    .get_mut(&uuid)
                    .ok_or("The deleted task pairing changed.")?;
                if next.find(&pair.native, pair.external.as_deref())?.is_some() {
                    return Err("Apple has not confirmed the deletion. Review the reminder before retrying.".into());
                }
                pair.deleted = true;
                self.state.trash.remove(&uuid);
            }
            Target::Pair { uuid, path, shared } => {
                let id = required(&reply["reminder"], "id")?;
                let row = next
                    .find(id, None)?
                    .ok_or("The saved reminder could not be verified.")?;
                let wrong_identity = if let Some(pair) = self.state.pairs.get(&uuid) {
                    let previous = self
                        .snapshot
                        .find(&pair.native, pair.external.as_deref())?
                        .ok_or("The original reminder could not be verified.")?;
                    previous["id"] != id
                        || previous
                            .get("externalId")
                            .is_some_and(|external| *external != row["externalId"])
                } else {
                    self.snapshot
                        .find(id, row["externalId"].as_str())?
                        .is_some()
                };
                if wrong_identity {
                    return Err(
                        "Apple confirmed a different reminder. Review the pairing before retrying."
                            .into(),
                    );
                }
                if Shared::remote(row, self.state.notes)? != shared {
                    return Err("The reminder changed during the write. Review both copies.".into());
                }
                let task = write.guard.as_ref().ok_or("Missing the saved task note.")?;
                let mut pair = Pair::from_row(path, row, shared)?;
                pair.source_hash = Some(source_hash(task));
                self.state.pairs.insert(uuid, pair);
                self.state.pending = None;
            }
        }
        self.snapshot = next;
        self.save()
    }

    pub fn detail(&self) -> String {
        if !self.warnings.is_empty() {
            self.warnings
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(" ")
        } else if self.waiting {
            super::WAITING_FOR_DRAFTS.into()
        } else {
            format!(
                "Last synced {}.",
                self.state.last_sync.as_deref().unwrap_or("now")
            )
        }
    }
}
