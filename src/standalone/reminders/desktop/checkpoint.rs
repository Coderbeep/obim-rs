//! Translate an explicitly selected version-3 checkpoint into local baselines.
//! Account-wide project lists have different ownership and are never migrated.
use super::super::{
    model::{Shared, key, required},
    note,
    state::{Pair, valid_hash, valid_path},
};
use super::{
    Connection, Deserialize, Folder, INVALID, PAUSE, RECOVER, Result, Snapshot, identifier,
};
use crate::standalone::explorer::TaskIndex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scope {
    source_id: String,
    calendar_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mapping {
    calendar_id: String,
    project: String,
    base_project: Option<String>,
    base_title: Option<String>,
    #[serde(default)]
    detached: bool,
    #[serde(default)]
    deleted: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    path: String,
    reminder_id: String,
    external_id: Option<String>,
    revision: Option<String>,
    source_hash: Option<String>,
    base: Value,
    #[serde(default)]
    detached: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Engine {
    version: u8,
    enabled: bool,
    source_id: Option<String>,
    #[serde(default = "sharing_default")]
    sync_notes: bool,
    notes_sync_revision: Option<u64>,
    mappings: Vec<Mapping>,
    links: BTreeMap<String, Link>,
    pending_create: Option<Value>,
    pending_container_deletion: Option<Value>,
    #[serde(default)]
    task_deletion_intents: Vec<String>,
    #[serde(default)]
    legacy_cleanup: bool,
}

fn sharing_default() -> bool {
    true
}

#[derive(Deserialize)]
pub(super) struct Checkpoint {
    version: u8,
    connection: Option<Scope>,
    engine: Engine,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Legacy {
    version: u8,
    enabled: bool,
    #[serde(rename = "mappings")]
    _mappings: Vec<Value>,
    pending_create: Option<Value>,
    pending_container_deletion: Option<Value>,
    #[serde(default)]
    task_deletion_intents: Vec<String>,
}

impl Legacy {
    pub(super) fn check(&self) -> Result<()> {
        if self.enabled {
            return Err(PAUSE.into());
        }
        if self.pending_create.is_some()
            || self.pending_container_deletion.is_some()
            || !self.task_deletion_intents.is_empty()
        {
            return Err(RECOVER.into());
        }
        if self.version != 2 {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

impl Checkpoint {
    pub(super) fn scope(&self) -> Result<Option<super::ListId>> {
        let engine = &self.engine;
        if self.version != 3
            || engine.version != 2
            || engine.links.len() > 100_000
            || engine.mappings.len() > 1000
            || engine
                .notes_sync_revision
                .is_some_and(|v| v > 9_007_199_254_740_991)
        {
            return Err(INVALID.into());
        }
        if engine.enabled {
            return Err(PAUSE.into());
        }
        if engine.pending_create.is_some()
            || engine.pending_container_deletion.is_some()
            || !engine.task_deletion_intents.is_empty()
            || engine.legacy_cleanup
        {
            return Err(RECOVER.into());
        }
        let Some(scope) = &self.connection else {
            if self.populated() || engine.source_id.is_some() {
                return Err(INVALID.into());
            }
            return Ok(None);
        };
        if !identifier(&scope.source_id, 1024)
            || !identifier(&scope.calendar_id, 1024)
            || engine.source_id.as_ref() != Some(&scope.source_id)
        {
            return Err(INVALID.into());
        }
        Ok(Some((scope.source_id.clone(), scope.calendar_id.clone())))
    }

    pub(super) fn sync_notes(&self) -> bool {
        self.engine.sync_notes
    }

    pub(super) fn populated(&self) -> bool {
        !self.engine.links.is_empty() || !self.engine.mappings.is_empty()
    }

    pub(super) fn transfer_needed(&self, state: &Connection) -> Result<bool> {
        let mut missing = false;
        for (uuid, link) in &self.engine.links {
            let Some(pair) = state.pairs.get(&uuid.to_ascii_lowercase()) else {
                missing = true;
                continue;
            };
            let same_external = link.external_id.is_some() && pair.external == link.external_id;
            if pair.native != link.reminder_id && !same_external
                || pair.external.is_some() && link.external_id.is_some() && !same_external
                || link.detached && !pair.deleted
            {
                return Err("The two apps have different pairings for this task. Review them before syncing.".into());
            }
        }
        Ok(missing)
    }

    pub(super) fn restore(
        self,
        folder: &Folder,
        snapshot: &Snapshot,
        state: &mut Connection,
    ) -> Result<()> {
        let engine = self.engine;
        // Do not turn on sharing when either existing connection kept its notes private.
        if !engine.sync_notes {
            state.set_notes(false)?;
        }
        let mut containers = BTreeSet::new();
        for mapping in engine.mappings {
            if !identifier(&mapping.project, 500)
                || !containers.insert(mapping.calendar_id.clone())
                || mapping
                    .base_project
                    .as_ref()
                    .is_some_and(|s| s != &mapping.project)
                || mapping
                    .base_title
                    .as_ref()
                    .is_some_and(|s| key(s) != key(&mapping.project))
                || mapping.detached != mapping.deleted
            {
                return Err("Review the project connections in Obim before reusing them.".into());
            }
            let section = section_id(&mapping.calendar_id, &state.list.id)?;
            if mapping.deleted {
                if section.is_none()
                    || snapshot
                        .sections
                        .iter()
                        .any(|s| Some(&s.id) == section.as_ref())
                    || engine.links.values().any(|link| {
                        !link.detached && link.base["calendarId"] == mapping.calendar_id
                    })
                {
                    return Err(INVALID.into());
                }
                continue;
            }
            if let Some(id) = section {
                if !snapshot.sections.iter().any(|s| s.id == id) {
                    return Err("Restore or resolve the missing Reminders section in Obim before connecting.".into());
                }
                state
                    .sections
                    .entry(id)
                    .or_insert_with(|| note::normalize(&mapping.project));
            } else if key(&mapping.project) != "inbox" {
                return Err(INVALID.into());
            }
        }
        if engine.links.is_empty() {
            return Ok(());
        }
        let local = task_paths(folder)?;
        let mut targets = BTreeSet::new();
        let mut task_ids = BTreeSet::new();
        for (id, link) in engine.links {
            let uid = uuid::Uuid::parse_str(&id).map_err(|_| INVALID)?;
            if !matches!(uid.get_version_num(), 1..=5)
                || uid.hyphenated().to_string() != id.to_ascii_lowercase()
                || !matches!(uid.get_variant(), uuid::Variant::RFC4122)
                || !identifier(&link.path, 4096)
                || !valid_path(link.path.as_ref())
                || !identifier(&link.reminder_id, 4096)
                || link
                    .external_id
                    .as_deref()
                    .is_some_and(|s| !identifier(s, 4096))
                || link.revision.as_deref().is_some_and(|s| {
                    s.len() > 20
                        || !s.bytes().all(|c| c.is_ascii_digit())
                        || s.parse::<u64>().is_err()
                })
                || !valid_hash(link.source_hash.as_deref())
            {
                return Err(INVALID.into());
            }
            let uuid = uid.to_string();
            if !task_ids.insert(uuid.clone()) {
                return Err(INVALID.into());
            }
            let mut row = link.base;
            let container = required(&row, "calendarId")?;
            let section = section_id(container, &state.list.id)?;
            if !link.detached
                && section
                    .as_ref()
                    .is_some_and(|id| !state.sections.contains_key(id))
            {
                return Err(INVALID.into());
            }
            if state.pairs.contains_key(&uuid) {
                continue;
            }
            let (path, revision) = if link.detached {
                (
                    note::Key::from(Path::new(&link.path)),
                    link.revision.unwrap_or_else(|| "0".into()),
                )
            } else {
                let target = snapshot
                    .find(&link.reminder_id, link.external_id.as_deref())?
                    .ok_or("Resolve missing reminders in Obim before connecting.")?;
                if !targets.insert(required(target, "id")?) {
                    return Err(INVALID.into());
                }
                let path = local
                    .get(&uuid)
                    .cloned()
                    .ok_or("Restore the linked task notes before reusing these pairings.")?;
                let revision = link
                    .revision
                    .unwrap_or(required(target, "revision")?.to_owned());
                (path, revision)
            };
            row["id"] = json!(link.reminder_id);
            row["externalId"] = json!(link.external_id);
            row["revision"] = json!(revision);
            row["sectionId"] = json!(section);
            if row.get("tags").is_none() {
                row["tags"] = json!([]);
            }
            if row
                .get("notes")
                .is_some_and(|n| n.as_str().is_none_or(|s| s.contains('\0')))
            {
                return Err(INVALID.into());
            }
            let shared = Shared::remote(&row, state.notes && row.get("notes").is_some())?;
            let mut pair = Pair::from_row(path, &row, shared)?;
            pair.source_hash = link.source_hash;
            pair.deleted = link.detached;
            if state.pairs.insert(uuid, pair).is_some() {
                return Err(INVALID.into());
            }
        }
        Ok(())
    }
}

// Use the task UUID on disk even after a local rename. Neither a matching
// filename nor a matching reminder title is evidence of identity.
fn task_paths(folder: &Folder) -> Result<BTreeMap<String, note::Key>> {
    let index = folder
        .scan_tasks(&TaskIndex::default())
        .map_err(|e| e.to_string())?;
    if index.skipped > 0 || index.layout_error.is_some() {
        return Err("Check the workspace’s task notes before connecting.".into());
    }
    let mut paths = BTreeMap::new();
    for task in index.notes {
        let (_, note) = folder
            .read_bounded_note(&task.path, None, note::MAX_BYTES as u64)
            .map_err(|e| e.to_string())?;
        let source = note.snapshot().text().to_string();
        task.verify(&source).map_err(|e| e.to_string())?;
        if let (Some(uuid), _) = note::reminder_metadata(&source)?
            && paths.insert(uuid, task.path.clone()).is_some()
        {
            return Err(
                "Two tasks have the same Reminders identity. Check the duplicated note first."
                    .into(),
            );
        }
    }
    Ok(paths)
}

// Electron uses encodeURIComponent, including its exact unescaped character set.
fn component(s: &str) -> Result<String> {
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
    const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'!')
        .remove(b'~')
        .remove(b'*')
        .remove(b'\'')
        .remove(b'(')
        .remove(b')');
    let decoded = percent_decode_str(s).decode_utf8().map_err(|_| INVALID)?;
    if !identifier(&decoded, 1024) || utf8_percent_encode(&decoded, ESCAPED).to_string() != s {
        return Err(INVALID.into());
    }
    Ok(decoded.into_owned())
}

pub(super) fn section_id(container: &str, list: &str) -> Result<Option<String>> {
    let (parent, child) = container
        .strip_prefix("obim-section:")
        .and_then(|v| v.split_once(':'))
        .ok_or(INVALID)?;
    if component(parent)? != list {
        return Err(INVALID.into());
    }
    (!child.is_empty()).then(|| component(child)).transpose()
}
