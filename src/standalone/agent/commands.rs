//! Task tools act on one refreshed snapshot, including any live drafts.
//! Task responses exclude arbitrary YAML, device paths and I/O errors.
use super::{
    AppView, Command, Failure, Folder, Project, Result, TaskIndex, hex, note,
    notes::{CurrentNote, read_version},
    schema,
};
use crate::standalone::{
    disk::Stamp,
    reminders::Reminders,
    tasks::board::{Dependencies, LayoutChange, ProjectEdit},
};
use gpui::{App, Context, Window};
use note::{Change, Fields, Key, Status, TaskNote};
use serde_json::{Value, json};
use std::{io, sync::Arc, time::SystemTime};

const MISSING: Failure =
    Failure::Message("Task not found. Refresh list_tasks after a rename or move.");
const REPLACED: Failure =
    Failure::Message("The previously created task was moved or replaced. Check list_tasks.");
const RECEIPTS: Failure =
    Failure::Message("The creation history is unavailable. Check task access in Obim.");
const SAVE: Failure =
    Failure::Message("Couldn’t save this task. Review its Markdown and file permissions.");

fn write_error(error: io::Error) -> Failure {
    if error.kind() == io::ErrorKind::AlreadyExists {
        Failure::Stale
    } else {
        SAVE
    }
}

fn status(value: Status) -> &'static str {
    match value {
        Status::Open => "open",
        Status::Done => "done",
        Status::Cancelled => "cancelled",
    }
}

fn summary(task: &TaskNote, dirty: bool, dependencies: &Dependencies) -> Value {
    let fields = &task.fields;
    let links: Vec<_> = fields
        .dependencies
        .iter()
        .map(|&id| {
            if let Some(target) = dependencies.get(id) {
                let state = if target.issues.is_empty() {
                    status(target.status)
                } else {
                    "invalid"
                };
                json!({"taskId":id.to_string(),"status":state,"path":target.path})
            } else {
                let state = if dependencies.ambiguous(id) {
                    "ambiguous"
                } else {
                    "missing"
                };
                json!({"taskId":id.to_string(),"status":state})
            }
        })
        .collect();
    json!({
        "path":task.path,"title":fields.title,"project":fields.project,
        "taskId":task.id.map(|id| id.to_string()),"dependencies":links,
        "blocked":dependencies.blocked(task),"ready":dependencies.ready(task),
        "version":hex(&task.version),"hasUnsavedEdits":dirty,
        "stage":fields.stage.label().to_lowercase(),
        "status":status(task.status),
        "dueDate":fields.due,"blockedBy":fields.blocked_by,"needsRepair":!task.issues.is_empty(),
        "priority":fields.priority.map(|p| p.label().to_lowercase()),"tags":fields.tags
    })
}

fn detail(
    task: &TaskNote,
    source: &str,
    dirty: bool,
    reminders: &Reminders,
    dependencies: &Dependencies,
) -> Result<Value> {
    let mut value = summary(task, dirty, dependencies);
    value["body"] = json!(note::body(source).ok_or(MISSING)?);
    value["reminder"] = reminders.agent_pairing(task, source);
    Ok(value)
}

struct TaskSnapshot {
    projects: Vec<Project>,
    dependencies: Dependencies,
}

struct Current {
    note: CurrentNote,
    task: TaskNote,
}

impl Current {
    fn detail(&self, reminders: &Reminders, dependencies: &Dependencies) -> Result<Value> {
        detail(
            &self.task,
            &self.note.source,
            self.note.dirty,
            reminders,
            dependencies,
        )
    }
}

impl AppView {
    fn read_agent_task(
        &self,
        folder: &Folder,
        path: Key,
        binding: Option<Stamp>,
        cx: &App,
    ) -> Result<Current> {
        let note = self.read_agent_note(folder, &path, cx)?;
        if binding.is_some_and(|stamp| !stamp.same_identity(note.disk.stamp)) {
            return Err(REPLACED);
        }
        let task = note::parse(path, &note.source, SystemTime::now()).ok_or(MISSING)?;
        Ok(Current { note, task })
    }

    fn create_agent_task(
        &mut self,
        folder: &Folder,
        snapshot: &TaskSnapshot,
        request: String,
        hash: String,
        changes: schema::Changes,
        cx: &App,
    ) -> Result<(Value, bool)> {
        let book = self.agent.book.as_ref().ok_or(RECEIPTS)?;
        if let Some((path, stamp)) = book.retry(&request, &hash)? {
            let current = self.read_agent_task(folder, path, Some(stamp), cx)?;
            return Ok((
                json!({"task":current.detail(&self.reminders,&snapshot.dependencies)?,"reused":true}),
                false,
            ));
        }
        let fields = changes
            .fields(Fields::new("Inbox"), &snapshot.projects)
            .map_err(Failure::Message)?;
        let today = note::today();
        let base = note::create(&fields, "", today).map_err(write_error)?;
        let name = std::path::Path::new("Task.md").into();
        let task = note::parse(name, &base, SystemTime::now()).ok_or(SAVE)?;
        let source = Change::Agent {
            fields,
            status: changes.status,
            body: changes.body,
        }
        .apply(&task, &base, today)
        .map_err(write_error)?;
        if changes.require_reminders {
            self.reminders
                .check_agent_reminder(&task, &source)
                .map_err(Failure::Message)?;
        }
        book.reserve(request.clone(), hash)?;
        let (path, published) = folder
            .new_task_file_in(&self.explorer.task_directory, &task.fields.title, &source)
            .map_err(|_| {
                Failure::Message(
                    "Creation may have completed. Check list_tasks before creating another task.",
                )
            })?;
        let saved = note::parse(path.clone(), &source, SystemTime::now()).ok_or(SAVE)?;
        let mut response = json!({
            "task":detail(&saved,&source,false,&self.reminders,&snapshot.dependencies)?,
            "reused":false
        });
        if read_version(folder, &path)
            .and_then(|(_, disk)| {
                if source != disk.text {
                    return Err(Failure::Stale);
                }
                book.complete(&request, path, &published, disk.stamp)
            })
            .is_err()
        {
            response["warning"] = json!(
                "Task created, but its receipt could not be completed. Check list_tasks before retrying."
            );
        }
        Ok((response, true))
    }

    fn update_agent_task(
        &mut self,
        folder: &Folder,
        current: Current,
        changes: schema::Changes,
        snapshot: &TaskSnapshot,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(Value, bool)> {
        let fields = changes
            .fields(current.task.fields.clone(), &snapshot.projects)
            .map_err(Failure::Message)?;
        let next = Change::Agent {
            fields,
            status: changes.status,
            body: changes.body,
        }
        .apply(&current.task, &current.note.source, note::today())
        .map_err(write_error)?;
        let saved = note::parse(current.task.path.clone(), &next, SystemTime::now()).ok_or(SAVE)?;
        if !saved.issues.is_empty() {
            return Err(SAVE);
        }
        if changes.require_reminders {
            self.reminders
                .check_agent_reminder(&saved, &next)
                .map_err(Failure::Message)?;
        }
        let changed = next != current.note.disk.text;
        self.save_agent_note(folder, &current.task.path, current.note, &next, w, cx)?;
        let mut response = json!({
            "task":detail(&saved,&next,false,&self.reminders,&snapshot.dependencies)?
        });
        if saved.status != Status::Open
            && folder
                .save_task_layout(LayoutChange {
                    pin: Some((current.task.path, false)),
                    ..Default::default()
                })
                .is_err()
        {
            response["warning"] = json!("Task saved, but its board pin could not be cleared.");
        }
        Ok((response, changed))
    }

    pub(super) fn agent_command(
        &mut self,
        command: Command,
        folder: &Arc<Folder>,
        index: &TaskIndex,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value> {
        if self.busy
            || self.explorer.opening.is_some()
            || self.explorer.is_mutating()
            || !self
                .explorer
                .folder
                .as_ref()
                .is_some_and(|root| Arc::ptr_eq(root, folder))
            || folder.check().is_err()
        {
            return Err(Failure::Message(
                "The connected workspace is unavailable or changing.",
            ));
        }
        let notes = || {
            let mut notes = self.live_tasks(index, cx);
            notes.retain(|task| {
                task.path.to_str().is_some_and(schema::valid_path)
                    && index.contains_note(&task.path)
            });
            notes
        };
        let projects = || index.layout.with_discovered(&notes());
        let snapshot = || {
            let notes = notes();
            TaskSnapshot {
                projects: index.layout.with_discovered(&notes),
                dependencies: Dependencies::new(&notes),
            }
        };
        let current = |path: Key| {
            if !index.contains_note(&path)
                || !(index.is_task(&path)
                    || self
                        .open_note_id(&path)
                        .is_some_and(|id| self.tab_changed(id, cx)))
            {
                return Err(MISSING);
            }
            self.read_agent_task(folder, path, None, cx)
        };
        let (mut result, changed) = match command {
            Command::Workspace => return Ok(self.agent_workspace(folder, cx)),
            Command::Note(command) => return self.agent_note(command, folder, index, w, cx),
            Command::Search(search) => return search.result(),
            Command::RemindersStatus => return Ok(self.reminders.agent_status()),
            Command::Projects => {
                return Ok(json!({"projects":projects().iter().map(|project|
                json!({"name":project.name,"hidden":project.hidden})).collect::<Vec<_>>()}));
            }
            Command::CreateProject(name) => {
                if index.layout_error.is_some() || self.tasks.project_change_pending() {
                    return Err(Failure::Message(
                        "Review the pending project or board settings in Obim before creating a project.",
                    ));
                }
                let key = name.to_lowercase();
                if let Some(existing) = projects()
                    .into_iter()
                    .find(|p| p.name.to_lowercase() == key)
                {
                    return Ok(
                        json!({"project":{"name":existing.name,"hidden":existing.hidden},"reused":true}),
                    );
                }
                if key == "inbox" {
                    return Ok(json!({"project":{"name":"Inbox","hidden":false},"reused":true}));
                }
                folder
                    .save_task_layout(LayoutChange {
                        project: Some(ProjectEdit::Create {
                            name: name.clone(),
                            color: 0x89c0fa,
                        }),
                        ..Default::default()
                    })
                    .map_err(|_| {
                        Failure::Message(
                            "Couldn’t create the project. Refresh list_projects and check the board settings.",
                        )
                    })?;
                (
                    json!({"project":{"name":name,"hidden":false},"reused":false}),
                    true,
                )
            }
            Command::Tasks(filter) => {
                let mut notes = notes();
                let dependencies = Dependencies::new(&notes);
                notes.retain(|task| filter.matches(task, &dependencies));
                // Drafts can move to the front of the live projection. Keep
                // the path order stable across pages when a draft is saved.
                notes.sort_unstable_by(|a, b| a.path.cmp(&b.path));
                let total = notes.len();
                let tasks = notes
                    .iter()
                    .skip(filter.offset)
                    .take(filter.limit)
                    .map(|task| {
                        let dirty = self
                            .open_note_id(&task.path)
                            .is_some_and(|id| self.tab_changed(id, cx));
                        summary(task, dirty, &dependencies)
                    })
                    .collect::<Vec<_>>();
                let end = filter.offset + tasks.len();
                return Ok(
                    json!({"tasks":tasks,"total":total,"nextOffset":(end<total).then_some(end)}),
                );
            }
            Command::Get(path) => {
                let task = current(path)?;
                let dependencies = Dependencies::new(&notes());
                return Ok(json!({"task":task.detail(&self.reminders,&dependencies)?}));
            }
            Command::Create {
                request,
                hash,
                changes,
            } => self.create_agent_task(folder, &snapshot(), request, hash, changes, cx)?,
            Command::Update {
                path,
                version,
                changes,
            } => {
                let current = current(path)?;
                if hex(&current.task.version) != version {
                    return Err(Failure::Stale);
                }
                if !current.task.issues.is_empty() {
                    return Err(Failure::Message(
                        "Repair the task’s metadata before updating it.",
                    ));
                }
                self.update_agent_task(folder, current, changes, &snapshot(), w, cx)?
            }
        };
        // The Files scan is asynchronous. Include the pending sync in the
        // acknowledgement even before the scan sees the new revision.
        // A receipt replay is a read, not another request to contact Apple.
        if changed {
            self.queue_reminder_sync(w, cx);
        }
        result["reminders"] = self.reminders.agent_status();
        self.refresh_files(w, cx);
        cx.notify();
        Ok(result)
    }
}
