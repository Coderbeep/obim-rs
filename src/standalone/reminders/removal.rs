//! A project deletion has two independently durable effects. Check the
//! complete membership before confirmation, checkpoint it before contacting
//! Apple and never add another note or reminder on retry.
use super::*;
use model::{Shared, hash, key, required};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

use crate::standalone::tasks::board::Assignment;

const CHANGED: &str =
    "The project, task notes or reminders changed. Review both copies before retrying.";
const UNPAIRED: &str =
    "Sync all tasks in this project before deleting it. Unpaired notes and reminders were kept.";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Move {
    project: String,
    section: Option<String>,
    revision: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Member {
    version: [u8; 32],
    // If the user moved an Apple reminder before deleting the section, the
    // associated note follows its new project and can never enter Trash.
    destination: Option<Move>,
    #[serde(default)]
    trashed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct Plan {
    pub(super) id: String,
    project: String,
    configured: bool,
    remove_native: bool,
    members: BTreeMap<String, Member>,
}

impl Plan {
    pub(super) fn valid_for(&self, state: &Connection) -> bool {
        key(&self.project) != "inbox"
            && state.sections.get(&self.id) == Some(&self.project)
            && !state.renames.contains_key(&self.id)
            && state.pending.is_none()
            && state.trash.is_empty()
            && self.members.iter().all(|(uuid, member)| {
                state.pairs.get(uuid).is_some_and(|pair| {
                    !pair.deleted && pair.common.section.as_ref() == Some(&self.id)
                }) && (member.destination.is_none() || !self.remove_native && !member.trashed)
            })
    }

    fn assignment(&self) -> Assignment {
        Assignment {
            from: self.project.clone(),
            to: None,
            configured: self.configured,
        }
    }

    fn detail(&self, retry: bool) -> String {
        let moved = self
            .members
            .values()
            .filter(|m| m.destination.is_some())
            .count();
        let count = self
            .members
            .values()
            .filter(|m| m.destination.is_none() && !m.trashed)
            .count();
        let action = if self.remove_native {
            format!("Remove the Apple section and its {count} paired reminders.")
        } else {
            "The Apple section is missing.".to_owned()
        };
        let resume = if retry {
            " Resume only the previously confirmed operations."
        } else {
            ""
        };
        format!(
            "{action} Move {count} linked task notes to Trash. Keep {moved} notes with reminders moved elsewhere. The list and other sections stay in place.{resume}"
        )
    }
}

struct Work {
    present: bool,
    configured: bool,
    moves: Vec<(Arc<TaskNote>, String)>,
    trash: Vec<(String, Arc<TaskNote>)>,
    missing: Vec<String>,
}

impl Engine {
    fn section_present(&self, id: &str, name: &str) -> Result<bool> {
        if let Some(section) = self.snapshot.sections.iter().find(|s| s.id == id) {
            if note::normalize(&section.title) != name {
                return Err(CHANGED.into());
            }
            return Ok(true);
        }
        if self
            .snapshot
            .sections
            .iter()
            .any(|s| key(&s.title) == key(name))
        {
            return Err("The section has a different identity. No notes were deleted.".into());
        }
        Ok(false)
    }

    pub(super) fn plan_removal(
        &mut self,
        id: &str,
        open: &BTreeSet<Key>,
        only_missing: bool,
    ) -> Result<Plan> {
        self.storage.check(&self.state)?;
        if let Some(plan) = self.state.removal.clone() {
            if plan.id != id {
                return Err("Finish the previous project removal first.".into());
            }
            self.inspect_removal(&plan, open, true)?;
            return Ok(plan);
        }
        self.state.can_change_scope()?;
        let project = self.state.sections.get(id).ok_or(CHANGED)?.clone();
        if self.state.renames.contains_key(id) || key(&project) == "inbox" {
            return Err("Finish the project rename before deleting it. Inbox is permanent.".into());
        }
        let present = self.section_present(id, &project)?;
        if only_missing && present {
            return Err(CHANGED.into());
        }
        let projects = self.scan()?;
        let configured = projects.iter().any(|p| p.name == project && p.configured);
        let mut members = BTreeMap::new();
        for (uuid, pair) in &self.state.pairs {
            if pair.deleted || pair.common.section.as_deref() != Some(id) {
                continue;
            }
            let local = self.tasks.get(&pair.path).ok_or(UNPAIRED)?;
            // A successful sync must have seen the entire note, even when
            // Apple receives no body. Old links establish this on their next sync.
            if pair.source_hash.as_ref() != Some(&engine::source_hash(&local.task)) {
                return Err(format!(
                    "Sync the latest version of “{}” before deleting this project.",
                    pair.path.display()
                ));
            }
            let mut shared = local.shared(&self.state)?;
            let body_hash = shared.body.take().as_deref().map(hash);
            if pair.common != shared
                || pair.notes_hash != body_hash
                || local.uuid.as_ref() != Some(uuid)
            {
                return Err(UNPAIRED.into());
            }
            let row = self.snapshot.find(&pair.native, pair.external.as_deref())?;
            let destination = match (present, row) {
                (true, None) => return Err(CHANGED.into()),
                (false, Some(row)) => {
                    let section = row["sectionId"].as_str().map(str::to_owned);
                    let project = match &section {
                        None => "Inbox".into(),
                        Some(target) => {
                            let name=self.state.sections.get(target).ok_or("A reminder moved to an unknown section. Sync the destination before retrying.")?;
                            if !self.section_present(target, name)?
                                || self.state.renames.contains_key(target)
                            {
                                return Err(CHANGED.into());
                            }
                            name.clone()
                        }
                    };
                    Some(Move {
                        project,
                        section,
                        revision: required(row, "revision")?.to_owned(),
                    })
                }
                _ => None,
            };
            members.insert(
                uuid.clone(),
                Member {
                    version: local.task.version,
                    destination,
                    trashed: false,
                },
            );
        }
        let plan = Plan {
            id: id.into(),
            project,
            configured,
            remove_native: present,
            members,
        };
        self.inspect_removal(&plan, open, false)?;
        Ok(plan)
    }

    fn inspect_removal(&mut self, plan: &Plan, open: &BTreeSet<Key>, resume: bool) -> Result<Work> {
        self.storage.check(&self.state)?;
        if !plan.valid_for(&self.state) {
            return Err(CHANGED.into());
        }
        self.paired_ids()?;
        let projects = self.scan()?;
        let present = self.section_present(&plan.id, &plan.project)?;
        if plan.remove_native != present && (present || !resume) {
            return Err(CHANGED.into());
        }
        let configured = projects
            .iter()
            .any(|p| p.name == plan.project && p.configured);
        let mut work = Work {
            present,
            configured,
            moves: vec![],
            trash: vec![],
            missing: vec![],
        };
        let mut native = BTreeSet::new();
        for local in self
            .tasks
            .values()
            .filter(|local| key(&local.task.fields.project) == key(&plan.project))
        {
            if !local.uuid.as_ref().is_some_and(|uuid| {
                plan.members.contains_key(uuid) && self.state.pairs[uuid].path == local.task.path
            }) {
                return Err(UNPAIRED.into());
            }
        }
        for (uuid, member) in &plan.members {
            let pair = &self.state.pairs[uuid];
            let row = self.snapshot.find(&pair.native, pair.external.as_deref())?;
            match (present, row, &member.destination) {
                (true, Some(row), None)
                    if row["id"] == pair.native
                        && row["sectionId"] == plan.id
                        && row["revision"] == pair.revision =>
                {
                    let mut remote = Shared::remote(row, self.state.notes)?;
                    let body_hash = remote.body.take().as_deref().map(hash);
                    if pair.common != remote || pair.notes_hash != body_hash {
                        return Err(CHANGED.into());
                    }
                    native.insert(&pair.native);
                }
                (false, None, None) => {}
                (false, Some(row), Some(target))
                    if row["id"] == pair.native
                        && row["revision"] == target.revision
                        && row["sectionId"].as_str() == target.section.as_deref() =>
                {
                    if let Some(id) = &target.section
                        && !self.section_present(id, &target.project)?
                    {
                        return Err(CHANGED.into());
                    }
                }
                _ => return Err(CHANGED.into()),
            }
            if open.contains(&pair.path) {
                return Err(format!(
                    "Close {} before deleting this project. Save or revert notes and finish paused edits in Board → Drafts first.",
                    pair.path.display()
                ));
            }
            let Some(local) = self.tasks.get(&pair.path) else {
                if resume
                    && !present
                    && member.destination.is_none()
                    && !self.tasks.values().any(|t| t.uuid.as_ref() == Some(uuid))
                    && self
                        .folder
                        .path
                        .join(&pair.path)
                        .symlink_metadata()
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                {
                    if !member.trashed {
                        // A prior Trash may have succeeded before its receipt
                        // was saved. Record that before touching another note.
                        work.missing.push(uuid.clone());
                    }
                    continue;
                }
                return Err(CHANGED.into());
            };
            if member.trashed {
                return Err(format!(
                    "“{}” was restored after moving to Trash. Cancel the deletion and review it.",
                    pair.path.display()
                ));
            }
            if local.uuid.as_ref() != Some(uuid) {
                return Err(CHANGED.into());
            }
            if resume
                && !present
                && member
                    .destination
                    .as_ref()
                    .is_some_and(|target| local.task.fields.project == target.project)
            {
                continue;
            }
            if local.task.version != member.version
                || pair.source_hash.as_ref() != Some(&engine::source_hash(&local.task))
                || key(&local.task.fields.project) != key(&plan.project)
            {
                return Err(CHANGED.into());
            }
            if let Some(target) = &member.destination {
                work.moves
                    .push((local.task.clone(), target.project.clone()));
            } else {
                work.trash.push((uuid.clone(), local.task.clone()));
            }
        }
        if self
            .snapshot
            .reminders
            .iter()
            .filter(|row| row["sectionId"] == plan.id)
            .count()
            != native.len()
        {
            return Err(UNPAIRED.into());
        }
        if configured != plan.configured
            && (!resume
                || configured
                || present
                || !work.moves.is_empty()
                || !work.trash.is_empty())
        {
            return Err(CHANGED.into());
        }
        if configured {
            self.folder
                .check_project_layout(&self.index, &plan.assignment())
                .map_err(|e| e.to_string())?;
        }
        Ok(work)
    }

    pub(super) fn remove_project(
        &mut self,
        mut plan: Plan,
        open: &BTreeSet<Key>,
        provider: &dyn Provider,
        mut trash: impl FnMut(&TaskNote) -> Result<()>,
    ) -> Result<()> {
        let resume = self.state.removal.is_some();
        if self
            .state
            .removal
            .as_ref()
            .is_some_and(|current| current != &plan)
        {
            return Err(CHANGED.into());
        }
        let mut work = self.inspect_removal(&plan, open, resume)?;
        if !resume {
            self.state.removal = Some(plan.clone());
            self.storage.save(&mut self.state)?;
        }
        if work.present {
            let mut input = self.snapshot.request("delete-section");
            input["id"] = json!(plan.id);
            input["expectedTitle"] = json!(
                self.snapshot
                    .sections
                    .iter()
                    .find(|s| s.id == plan.id)
                    .ok_or(CHANGED)?
                    .title
            );
            input["expectedReminders"] = json!(
                self.snapshot
                    .reminders
                    .iter()
                    .filter(|r| r["sectionId"] == plan.id)
                    .collect::<Vec<_>>()
            );
            self.storage.check(&self.state)?;
            let reply = provider.request(input)?;
            self.snapshot = model::Snapshot::decode(&reply, &self.state.list)?;
            work = self.inspect_removal(&plan, open, true)?;
            if work.present {
                return Err(
                    "Apple has not confirmed the section removal. Review it before retrying."
                        .into(),
                );
            }
        }
        if !work.missing.is_empty() {
            for uuid in work.missing {
                plan.members.get_mut(&uuid).ok_or(CHANGED)?.trashed = true;
            }
            self.state.removal = Some(plan.clone());
            self.storage.save(&mut self.state)?;
        }
        for (task, project) in work.moves {
            self.storage.check(&self.state)?;
            self.folder
                .change_task(&task, &Change::Project(Some(project)))
                .map_err(|e| e.to_string())?;
        }
        for (uuid, task) in work.trash {
            self.storage.check(&self.state)?;
            trash(&task)?;
            plan.members.get_mut(&uuid).ok_or(CHANGED)?.trashed = true;
            self.state.removal = Some(plan.clone());
            self.storage.save(&mut self.state)?;
        }
        let remaining = self.inspect_removal(&plan, open, true)?;
        if !remaining.moves.is_empty() || !remaining.trash.is_empty() {
            return Err(CHANGED.into());
        }
        if remaining.configured {
            self.folder
                .save_task_layout(plan.assignment().layout())
                .map_err(|e| e.to_string())?;
        }
        for (uuid, member) in plan.members {
            if member.destination.is_none() {
                // A later restore of either copy cannot create its counterpart.
                self.state.pairs.get_mut(&uuid).ok_or(CHANGED)?.deleted = true;
            }
        }
        self.state.sections.remove(&plan.id);
        self.state.removal = None;
        self.storage.save(&mut self.state)
    }
}

impl AppView {
    pub(in crate::standalone) fn confirm_linked_project_removal(
        &mut self,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = self.reminders.connection.as_ref().filter(|s| s.connected) else {
            return false;
        };
        let Some((id, _)) = state
            .sections
            .iter()
            .find(|(id, old)| key(state.renames.get(*id).unwrap_or(old)) == key(name))
        else {
            return false;
        };
        self.review_reminder_section(id.clone(), false, w, cx);
        true
    }

    pub(super) fn review_reminder_section(
        &mut self,
        id: String,
        only_missing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.reminders.connection.clone() else {
            return;
        };
        if !state.enabled || self.reminders.running || self.explorer.is_mutating() {
            Self::error(
                "Review linked project",
                "Enable sync and wait for pending changes to finish before deleting a linked project.",
                w,
                cx,
            );
            return;
        }
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let open = self.open_removal_paths();
        let store = Storage::new(&self.explorer.store, &folder);
        let directory = self.explorer.task_directory.clone();
        let retry = state.removal.is_some();
        let provider = self.reminders.setup_provider();
        let reader = provider.clone();
        self.reminder_setup(
            move || {
                let mut engine = Engine::start(
                    state.clone(),
                    store.clone(),
                    folder.clone(),
                    directory.clone(),
                    reader.as_ref(),
                )?;
                let plan = engine.plan_removal(&id, &open, only_missing)?;
                Ok((plan, state, store, folder, directory))
            },
            move |app, (plan, state, store, folder, directory), w, cx| {
                let title = format!("Delete “{}” from Obim?", plan.project);
                app.choose_reminder(
                    &title,
                    &plan.detail(retry),
                    vec![("Delete linked project".into(), ())],
                    move |app, (), w, cx| {
                        let open = app.open_removal_paths();
                        app.reminder_setup(
                            move || {
                                let api = provider.as_ref();
                                let mut removed = BTreeSet::new();
                                let result =
                                    Engine::start(state, store, folder.clone(), directory, api)
                                        .and_then(|mut engine| {
                                            engine.remove_project(plan, &open, api, |task| {
                                                let warning = folder
                                                    .trash_task(task)
                                                    .map_err(|e| e.to_string())?;
                                                removed.insert(task.path.clone());
                                                match warning {
                                                    None => Ok(()),
                                                    Some(warning) => Err(warning),
                                                }
                                            })
                                        });
                                Ok((result, removed))
                            },
                            |app, (result, removed), w, cx| {
                                // The worker can stop partway through a project.
                                // Only invalidate files it actually removed.
                                if !removed.is_empty() {
                                    app.tasks.remap_files(|path| {
                                        (!removed.contains(path)).then(|| path.clone())
                                    });
                                }
                                app.bind_reminders(w, cx);
                                app.refresh_files(w, cx);
                                if let Err(message) = result {
                                    Self::error("Review linked project", &message, w, cx);
                                    app.reminders.error = Some(message);
                                }
                            },
                            w,
                            cx,
                        );
                    },
                    w,
                    cx,
                );
            },
            w,
            cx,
        );
    }

    fn open_removal_paths(&self) -> BTreeSet<Key> {
        self.workspace_notes()
            .map(|(path, _)| path)
            .chain(self.tasks.draft_paths())
            .collect()
    }
}
