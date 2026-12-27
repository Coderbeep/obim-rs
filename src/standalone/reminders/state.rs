//! Local ownership and recovery are committed together in one checked
//! device file. A paused connection retains ownership until disconnection.
use super::{
    Result,
    desktop::Desktop,
    model::{List, Shared, hash, required},
    note,
    removal::Plan,
};
use crate::standalone::explorer::{Folder, Store};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io,
    path::Path,
};

// A device catalog can hold thousands of paired tasks across workspaces.
// Use the desktop checkpoint budget without relaxing ordinary preferences.
pub(super) const CHECKPOINT_LIMIT: u64 = 64 * 1024 * 1024;
const FILE: &str = "reminders-connections.json";
const LOCK: &str = "reminders-connections.lock";
const CHANGED: &str = "Reminders settings changed. Refresh and retry.";
const INVALID: &str = "The saved Reminders connection needs review. No reminders were changed.";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Pair {
    pub path: note::Key,
    pub native: String,
    pub external: Option<String>,
    pub revision: String,
    pub common: Shared,
    pub notes_hash: Option<String>,
    #[serde(default)]
    pub source_hash: Option<String>,
    pub deleted: bool,
}

impl Pair {
    pub fn from_row(path: note::Key, row: &Value, mut common: Shared) -> Result<Self> {
        Ok(Self {
            path,
            native: required(row, "id")?.to_owned(),
            external: row["externalId"].as_str().map(str::to_owned),
            revision: required(row, "revision")?.to_owned(),
            notes_hash: common.body.take().as_deref().map(hash),
            source_hash: None,
            common,
            deleted: false,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct ExportApproval {
    pub list_revision: String,
    pub source_hash: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Pending {
    Export {
        uuid: String,
        path: note::Key,
        common: Shared,
        notes_hash: Option<String>,
        // The user explicitly requested a separate reminder for this exact
        // saved task and list. Consume this before sending a single write.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approval: Option<ExportApproval>,
    },
    Import {
        uuid: String,
        pair: Pair,
        // Earlier receipts used "Task.md" as a placeholder before publication.
        #[serde(default)]
        planned: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Deletion {
    pub revision: String,
    pub confirmed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Connection {
    pub revision: u64,
    pub list: List,
    pub connected: bool,
    pub enabled: bool,
    pub notes: bool,
    pub sections: BTreeMap<String, String>,
    pub renames: BTreeMap<String, String>,
    pub pairs: BTreeMap<String, Pair>,
    pub pending: Option<Pending>,
    pub removal: Option<Plan>,
    pub trash: BTreeMap<String, Deletion>,
    pub last_sync: Option<String>,
}

impl Connection {
    pub fn new(list: List) -> Self {
        Self {
            revision: 0,
            list,
            connected: true,
            enabled: false,
            notes: true,
            sections: BTreeMap::new(),
            renames: BTreeMap::new(),
            pairs: BTreeMap::new(),
            pending: None,
            removal: None,
            trash: BTreeMap::new(),
            last_sync: None,
        }
    }

    pub fn set_notes(&mut self, notes: bool) -> Result<()> {
        self.can_change_scope()?;
        if self.notes != notes {
            self.notes = notes;
            for pair in self.pairs.values_mut() {
                pair.notes_hash = None;
            }
        }
        Ok(())
    }

    pub(super) fn scope_locked(&self) -> bool {
        self.pending.is_some() || self.removal.is_some() || !self.trash.is_empty()
    }

    pub fn can_change_scope(&self) -> Result<()> {
        if self.scope_locked() {
            Err("Resolve interrupted Reminders operations first.".into())
        } else {
            Ok(())
        }
    }

    pub fn disconnect(&mut self) -> Result<()> {
        if self.enabled {
            return Err("Pause sync before disconnecting.".into());
        }
        self.can_change_scope()?;
        self.connected = false;
        Ok(())
    }

    pub(super) fn validate(&self) -> Result<()> {
        self.list.check()?;
        let mut ids = BTreeSet::new();
        let mut external = BTreeSet::new();
        let mut names = BTreeSet::new();
        let import = match &self.pending {
            Some(Pending::Import { uuid, pair, .. }) => Some((uuid, pair)),
            _ => None,
        };
        for (uuid, pair) in self.pairs.iter().chain(import) {
            if !valid_uuid(uuid)
                || !valid_path(&pair.path)
                || !valid_text(&pair.native)
                || !ids.insert(&pair.native)
                || pair
                    .external
                    .as_ref()
                    .is_some_and(|id| !valid_text(id) || !external.insert(id))
                || !valid_text(&pair.revision)
                || !valid_hash(pair.notes_hash.as_deref())
                || !valid_hash(pair.source_hash.as_deref())
                || !valid_text(&pair.common.title)
                || pair
                    .common
                    .section
                    .as_deref()
                    .is_some_and(|s| !valid_text(s))
            {
                return Err(INVALID.into());
            }
        }
        if (!self.connected && (self.enabled || self.scope_locked()))
            || self
                .removal
                .as_ref()
                .is_some_and(|plan| !plan.valid_for(self))
            || self.sections.iter().any(|(id, name)| {
                !valid_text(id)
                    || !valid_text(name)
                    || super::model::key(name) == "inbox"
                    || !names.insert(super::model::key(name))
            })
            || self.renames.iter().any(|(id, name)| {
                !self.sections.contains_key(id)
                    || !valid_text(name)
                    || super::model::key(name) == "inbox"
            })
            || self.pending.as_ref().is_some_and(|pending| match pending {
                Pending::Export {
                    uuid,
                    path,
                    common,
                    notes_hash,
                    approval,
                } => {
                    self.pairs.contains_key(uuid)
                        || !valid_uuid(uuid)
                        || !valid_path(path)
                        || !valid_text(&common.title)
                        || !valid_hash(notes_hash.as_deref())
                        || approval.as_ref().is_some_and(|approved| {
                            !valid_text(&approved.list_revision)
                                || !valid_hash(Some(&approved.source_hash))
                        })
                }
                Pending::Import { uuid, pair, .. } => self.pairs.contains_key(uuid) || pair.deleted,
            })
            || self.trash.iter().any(|(id, receipt)| {
                self.pairs
                    .get(id)
                    .is_none_or(|p| p.deleted || p.revision != receipt.revision)
            })
        {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

fn valid_text(value: &str) -> bool {
    !value.trim().is_empty() && !value.contains(char::is_control)
}

pub(super) fn valid_hash(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn valid_uuid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|value| value.to_string() == id)
}

pub(super) fn valid_path(path: &Path) -> bool {
    path.to_str().is_some_and(|v| {
        valid_text(v)
            && !v.contains('\\')
            && !v.starts_with('/')
            && v.as_bytes().get(1) != Some(&b':')
            && v.split('/').all(|c| !matches!(c, "" | "." | ".."))
    }) && path
        .extension()
        .and_then(|v| v.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u8,
    folders: BTreeMap<String, Connection>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            version: 1,
            folders: BTreeMap::new(),
        }
    }
}

#[derive(Clone)]
pub(super) struct Storage {
    store: Store,
    workspace: String,
    pub(super) desktop: Desktop,
}

impl Storage {
    pub fn new(store: &Store, folder: &Folder) -> Self {
        Self {
            store: store.clone(),
            desktop: Desktop::new(store.reminders_dir(), &folder.path),
            workspace: format!(
                "{}-{}",
                folder.device(),
                Store::workspace_name(Some(folder))
            ),
        }
    }

    // Every workspace shares one catalog. Hold a separate lock across the
    // checked read and atomic replacement, including first-time setup.
    fn lock(&self) -> io::Result<File> {
        self.store.try_lock(LOCK)
    }

    fn catalog(&self) -> Result<Catalog> {
        if let Some(base) = self.store.reminders_dir()
            && !base.join(FILE).try_exists().map_err(|_| INVALID)?
        {
            // A recovery copy or a prior successful commit is proof that
            // this is not a new installation. Never replay a stale deletion.
            let committed = match fs::symlink_metadata(base.join(LOCK)) {
                Ok(meta) => !meta.is_file() || meta.len() != 0,
                Err(e) if e.kind() == io::ErrorKind::NotFound => false,
                Err(_) => return Err(INVALID.into()),
            };
            if committed
                || base
                    .join(format!("{FILE}.bak"))
                    .try_exists()
                    .map_err(|_| INVALID)?
            {
                return Err(INVALID.into());
            }
        }
        let catalog: Catalog = self
            .store
            .load_checked_with_limit(FILE, CHECKPOINT_LIMIT)
            .map_err(|_| INVALID)?;
        if catalog.version != 1 {
            return Err(INVALID.into());
        }
        let mut owners = BTreeSet::new();
        for entry in catalog.folders.values() {
            entry.validate()?;
            if entry.connected && !owners.insert((&entry.list.source_id, &entry.list.id)) {
                return Err(INVALID.into());
            }
        }
        Ok(catalog)
    }

    pub fn read(&self) -> Result<Option<Connection>> {
        Ok(self.catalog()?.folders.remove(&self.workspace))
    }

    pub(super) fn reserved_lists(&self) -> Result<BTreeSet<(String, String)>> {
        let mut reserved = self.desktop.reserved_lists()?;
        for (root, state) in self.catalog()?.folders {
            if root != self.workspace && state.connected {
                reserved.insert((state.list.source_id, state.list.id));
            }
        }
        Ok(reserved)
    }

    pub fn check(&self, state: &Connection) -> Result<()> {
        if !self.read()?.is_some_and(|current| {
            current.revision == state.revision
                && current.enabled
                && current.connected
                && current.list.same(&state.list)
                && current.notes == state.notes
        }) {
            return Err(CHANGED.into());
        }
        self.desktop.check(state)
    }

    #[cfg(all(test, feature = "markdown-check"))]
    pub fn connect(&self, list: List) -> Result<Connection> {
        let mut next = self.connection_for(list)?;
        self.save(&mut next)?;
        Ok(next)
    }

    pub(super) fn connection_for(&self, list: List) -> Result<Connection> {
        list.check()?;
        let mut next = Connection::new(list.clone());
        if let Some(old) = self.read()? {
            if old.connected {
                return Err("Disconnect the existing Reminders list first.".into());
            }
            if old.list.same(&list) {
                next = old;
                next.connected = true;
                next.list = list;
            } else if !old.pairs.is_empty() || !old.sections.is_empty() {
                return Err(
                    "This workspace has saved pairings. Reconnect its original list.".into(),
                );
            } else {
                next.revision = old.revision;
            }
        }
        Ok(next)
    }

    pub fn save(&self, state: &mut Connection) -> Result<()> {
        if !self.store.enabled() {
            return Err("Local storage is unavailable.".into());
        }
        state.validate()?;
        let lock = self
            .lock()
            .map_err(|e| format!("Couldn’t update saved Reminders settings. {e}"))?;
        let mut catalog = self.catalog()?;
        if catalog
            .folders
            .get(&self.workspace)
            .map_or(0, |c| c.revision)
            != state.revision
        {
            return Err(CHANGED.into());
        }
        if state.connected
            && (state.enabled
                || !catalog
                    .folders
                    .get(&self.workspace)
                    .is_some_and(|c| c.connected))
        {
            self.desktop.check(state)?;
        }
        if state.connected
            && catalog.folders.iter().any(|(id, other)| {
                id != &self.workspace && other.connected && other.list.same(&state.list)
            })
        {
            return Err(
                "This Reminders list belongs to another workspace. Disconnect it there first."
                    .into(),
            );
        }
        let mut next = state.clone();
        next.revision = state.revision.checked_add(1).ok_or(INVALID)?;
        let revision = next.revision;
        catalog.folders.insert(self.workspace.clone(), next);
        self.store
            .save_with_limit(FILE, &catalog, CHECKPOINT_LIMIT)
            .map_err(|e| format!("Couldn’t save Reminders recovery data. {e}"))?;
        state.revision = revision;
        if lock.metadata().map_err(|_| INVALID)?.len() == 0 {
            lock.set_len(1).map_err(|_| INVALID)?;
        }
        Ok(())
    }
}
