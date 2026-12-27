//! Read-only compatibility with the Electron app's one-list connection.
//! Never claim an Electron owner, edit its checkpoint or replay its operations.
mod checkpoint;

use super::{
    AppView, Connection, Folder, Result, Storage,
    model::{List, Snapshot, hash},
    state::CHECKPOINT_LIMIT as LIMIT,
};
use checkpoint::{Checkpoint, Legacy};
use gpui::{Context, Window};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, BufReader, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::OnceLock,
};

const INVALID: &str = "Check the saved Reminders connection in Obim before continuing.";
const CHANGED: &str = "Reminders settings changed in Obim. Pause sync there and try again.";
const RESERVED: &str = "This list belongs to another workspace. Disconnect it there first.";
const PAUSE: &str = "Pause Reminders sync in Obim before connecting this workspace here.";
const RECOVER: &str = "Finish pending Reminders changes in Obim before connecting here.";

type ListId = (String, String);
type Stamps = Vec<Option<Stamp>>;

#[derive(Deserialize)]
struct Owners {
    version: u8,
    lists: Vec<Owner>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Owner {
    source_id: String,
    calendar_id: String,
    workspace_path: PathBuf,
}

#[derive(Clone)]
struct Profile {
    owners: PathBuf,
    sections: PathBuf,
    legacy: PathBuf,
}

impl Profile {
    fn owners(&self) -> Result<Vec<Owner>> {
        let Some(owners) = read::<Owners>(&self.owners)? else {
            return Ok(vec![]);
        };
        let mut keys = BTreeSet::new();
        if owners.version != 1
            || owners.lists.len() > 1_000
            || owners.lists.iter().any(|o| {
                !o.workspace_path.is_absolute()
                    || !identifier(&o.source_id, 4096)
                    || !identifier(&o.calendar_id, 4096)
                    || !keys.insert((&o.source_id, &o.calendar_id))
            })
        {
            return Err(INVALID.into());
        }
        Ok(owners.lists)
    }
}

fn identifier(value: &str, max: usize) -> bool {
    !value.is_empty() && value.encode_utf16().count() <= max && !value.contains(char::is_control)
}

#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    length: u64,
    change: (i64, i64),
}

fn stamp(path: &Path) -> Result<Option<Stamp>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= LIMIT => Ok(Some(Stamp {
            device: meta.dev(),
            inode: meta.ino(),
            length: meta.len(),
            change: (meta.ctime(), meta.ctime_nsec()),
        })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if matches!(fs::symlink_metadata(path.with_extension("json.bak")), Err(e) if e.kind() == io::ErrorKind::NotFound)
            {
                return Ok(None);
            }
            Err(INVALID.into())
        }
        _ => Err(INVALID.into()),
    }
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    use rustix::fs::{Mode, OFlags, open};
    let Some(before) = stamp(path)? else {
        return Ok(None);
    };
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = File::from(open(path, flags, Mode::empty()).map_err(|_| INVALID)?);
    let meta = file.metadata().map_err(|_| INVALID)?;
    if !meta.is_file() || meta.dev() != before.device || meta.ino() != before.inode {
        return Err(CHANGED.into());
    }
    let parsed =
        serde_json::from_reader(BufReader::new(file.take(LIMIT + 1))).map_err(|_| INVALID)?;
    if stamp(path)? != Some(before) {
        return Err(CHANGED.into());
    }
    Ok(Some(parsed))
}

#[derive(Clone)]
pub(super) struct Desktop {
    root: PathBuf,
    profiles: Vec<Profile>,
    checked: OnceLock<(ListId, Stamps)>,
}

impl Desktop {
    pub(super) fn new(store: Option<&Path>, root: &Path) -> Self {
        // Derive both profiles from the host store. Isolated/virtual hosts
        // never fall back to the signed-in user's home directory.
        let support = store
            .filter(|path| path.ends_with("Obim Editor/Explorer"))
            .and_then(Path::parent)
            .and_then(Path::parent);
        let mut profiles = vec![];
        if let (Some(support), Some(workspace)) = (support, root.to_str()) {
            let key = hash(workspace);
            for name in ["obim", "obim-dev"] {
                let base = support.join(name).join("apple-reminders");
                profiles.push(Profile {
                    owners: base.join("list-owners.json"),
                    sections: base.join(format!("{key}.sections.json")),
                    legacy: base.join(format!("{key}.json")),
                });
            }
        }
        Self {
            root: root.into(),
            profiles,
            checked: OnceLock::new(),
        }
    }

    pub(super) fn reserved_lists(&self) -> Result<BTreeSet<ListId>> {
        let mut reserved = BTreeSet::new();
        for profile in &self.profiles {
            for owner in profile.owners()? {
                if owner.workspace_path != self.root {
                    reserved.insert((owner.source_id, owner.calendar_id));
                }
            }
        }
        Ok(reserved)
    }

    fn stamps(&self) -> Result<Stamps> {
        self.profiles
            .iter()
            .flat_map(|p| [&p.owners, &p.sections, &p.legacy])
            .map(|path| stamp(path))
            .collect()
    }

    // Preflight before offering to create anything in Apple. A paused
    // account-wide history may legitimately coexist with a one-list setup.
    pub(super) fn preferred_list(&self) -> Result<Option<ListId>> {
        self.inspect(None)?
            .0
            .map(|record| record.scope())
            .transpose()
            .map(Option::flatten)
    }

    fn inspect(&self, list: Option<&List>) -> Result<(Option<Checkpoint>, Stamps)> {
        let before = self.stamps()?;
        let mut found = None;
        for profile in &self.profiles {
            let owners = profile.owners()?;
            if let Some(legacy) = read::<Legacy>(&profile.legacy)? {
                legacy.check()?;
            }
            let checkpoint = read::<Checkpoint>(&profile.sections)?;
            let scope = checkpoint
                .as_ref()
                .map(Checkpoint::scope)
                .transpose()?
                .flatten();
            let mut owned = false;
            for owner in owners {
                if owner.workspace_path == self.root {
                    if scope.as_ref().is_none_or(|(source, id)| {
                        owner.source_id != *source || owner.calendar_id != *id
                    }) {
                        return Err(INVALID.into());
                    }
                    owned = true;
                } else if list.is_some_and(|list| {
                    owner.source_id == list.source_id && owner.calendar_id == list.id
                }) {
                    return Err(RESERVED.into());
                }
            }
            let (Some(checkpoint), Some((source, id))) = (checkpoint, scope) else {
                continue;
            };
            if checkpoint.populated() && !owned {
                return Err("Reconnect the original workspace and pause sync in Obim before reusing its pairings.".into());
            }
            if list.is_some_and(|list| source != list.source_id || id != list.id) {
                return Err(
                    "Choose the original Reminders list to keep this workspace’s saved pairings."
                        .into(),
                );
            }
            if found.replace(checkpoint).is_some() {
                return Err("Two Obim profiles have this workspace connected. Disconnect one before continuing.".into());
            }
        }
        if before != self.stamps()? {
            return Err(CHANGED.into());
        }
        Ok((found, before))
    }

    fn remember(&self, list: &List, stamps: Stamps) {
        let _ = self
            .checked
            .set(((list.source_id.clone(), list.id.clone()), stamps));
    }

    /// Check once per run and recheck file identities at mutation boundaries.
    /// No repeated JSON parsing of potentially large note baselines.
    pub(super) fn check(&self, state: &Connection) -> Result<()> {
        let list = &state.list;
        if let Some(((source, id), known)) = self.checked.get() {
            if source != &list.source_id || id != &list.id || *known != self.stamps()? {
                return Err(CHANGED.into());
            }
        } else {
            let (checkpoint, stamps) = self.inspect(Some(list))?;
            if let Some(checkpoint) = checkpoint
                && checkpoint.transfer_needed(state)?
            {
                return Err(
                    "Pause sync and reconnect this list to reuse the pairings saved in Obim."
                        .into(),
                );
            }
            self.remember(list, stamps);
        }
        Ok(())
    }
}

struct Setup {
    storage: Storage,
    state: Connection,
    reuse: bool,
}

impl Setup {
    fn prepare(storage: Storage, folder: &Folder, snapshot: Snapshot) -> Result<Self> {
        folder.check().map_err(|e| e.to_string())?;
        let mut state = storage.connection_for(snapshot.list.clone())?;
        let (checkpoint, stamps) = storage.desktop.inspect(Some(&snapshot.list))?;
        if state.revision == 0 && checkpoint.as_ref().is_some_and(|c| !c.sync_notes()) {
            state.set_notes(false)?;
        }
        let reuse = if let Some(checkpoint) = checkpoint
            && (checkpoint.transfer_needed(&state)?
                || (state.revision == 0 && checkpoint.populated()))
        {
            checkpoint.restore(folder, &snapshot, &mut state)?;
            true
        } else {
            false
        };
        state.validate()?;
        storage.desktop.remember(&state.list, stamps);
        Ok(Self {
            storage,
            state,
            reuse,
        })
    }

    fn commit(mut self, folder: &Folder) -> Result<()> {
        folder.check().map_err(|e| e.to_string())?;
        if self.storage.desktop.root != folder.path {
            return Err(CHANGED.into());
        }
        self.storage.desktop.check(&self.state)?;
        self.storage.save(&mut self.state)
    }
}

impl AppView {
    pub(super) fn connect_reminder_list(
        &mut self,
        snapshot: Snapshot,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let storage = Storage::new(&self.explorer.store, &folder);
        self.reminder_setup(
            move || Setup::prepare(storage, &folder, snapshot),
            |app, setup, w, cx| {
                if setup.reuse {
                    let detail = format!("Use the saved task and section pairings for “{}” from Obim? Sync will stay paused.", setup.state.list.title);
                    app.choose_reminder(
                        "Connect with existing pairings?",
                        &detail,
                        vec![("Use pairings".into(), setup)],
                        Self::commit_reminder_connection, w,cx);
                } else {
                    app.commit_reminder_connection(setup, w, cx);
                }
            }, w, cx);
    }

    fn commit_reminder_connection(&mut self, setup: Setup, w: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.explorer.folder.as_ref() else {
            return;
        };
        match setup.commit(folder) {
            Ok(()) => self.finish_reminder_connection((), w, cx),
            Err(error) => Self::error("Couldn’t connect Apple Reminders", &error, w, cx),
        }
    }
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests;
