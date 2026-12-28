//! Rust has no renderer round trip between preparing and dispatching a
//! create. Allocate an attempt in the open form and atomically claim it on
//! disk before sending anything. A crash or lost reply leaves it unresolved.
use super::{explorer::Store, storage_key};
use chrono::{DateTime, Utc};
use obim_calendar::{CreateJournal, Event, Failure, Input};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Receipt {
    pub id: String,
    pub workspace: PathBuf,
    pub when: DateTime<Utc>,
    pub input: Input,
    event_id: Option<String>,
}

fn read(path: &Path) -> io::Result<Receipt> {
    use rustix::fs::{Mode, OFlags, open};
    let file = File::from(open(
        path,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )?);
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > 128 * 1024 {
        return Err(io::Error::other(
            "The Calendar creation receipt is damaged.",
        ));
    }
    let receipt: Receipt = serde_json::from_reader(file.take(128 * 1024))?;
    if path.file_stem() != Some(receipt.id.as_ref()) {
        return Err(io::Error::other(
            "The Calendar creation receipt has changed.",
        ));
    }
    Ok(receipt)
}

pub(super) fn unresolved(dir: &Path) -> io::Result<Vec<Receipt>> {
    let entries = match fs::read_dir(dir) {
        Ok(files) => files,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut list = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_none_or(|x| x != "json")
            || !path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| Uuid::parse_str(s).is_ok())
        {
            continue;
        }
        let receipt = read(&path)?;
        if receipt.event_id.is_none() {
            list.push(receipt);
        } else if Utc::now() - receipt.when >= chrono::Duration::days(1) {
            let _ = fs::remove_file(path);
        }
    }
    list.sort_by_key(|r| r.when);
    Ok(list)
}

pub(super) fn directory(store: &Store, provider_id: &str) -> Option<PathBuf> {
    store
        .local_file(&storage_key(provider_id))
        .ok()
        .map(|root| root.join("create-attempts"))
}

// Serialize the duplicate check and durable claim across windows/processes.
// Never allow a manual dismissal while a create is still in flight.
fn lock(store: &Store, provider_id: &str) -> io::Result<File> {
    store.try_lock(&format!("{}-create.lock", storage_key(provider_id)))
}

pub(super) fn resolve(store: &Store, provider_id: &str, id: Uuid) -> io::Result<()> {
    let _lock = lock(store, provider_id)?;
    let dir = directory(store, provider_id)
        .ok_or_else(|| io::Error::other("Local storage is unavailable."))?;
    remove_pending(&dir, id)
}

fn remove_pending(dir: &Path, id: Uuid) -> io::Result<()> {
    let path = dir.join(format!("{id}.json"));
    let receipt = read(&path)?;
    if receipt.event_id.is_some() {
        return Err(io::Error::other("This event is already confirmed."));
    }
    fs::remove_file(path)?;
    File::open(dir)?.sync_all()
}

fn persist(dir: &Path, receipt: &Receipt) -> io::Result<()> {
    let target = dir.join(format!("{}.json", receipt.id));
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut file, receipt)?;
    file.flush()?;
    file.as_file().sync_all()?;
    if receipt.event_id.is_none() {
        file.persist_noclobber(&target).map_err(|e| e.error)?;
    } else {
        file.persist(&target).map_err(|e| e.error)?;
    }
    File::open(dir)?.sync_all()
}

pub(super) struct Journal<'a> {
    store: &'a Store,
    workspace: &'a Path,
    attempt: Uuid,
    pending: Option<Claim>,
}

struct Claim {
    _lock: File,
    dir: PathBuf,
    receipt: Receipt,
}

impl<'a> Journal<'a> {
    pub fn new(store: &'a Store, workspace: &'a Path, attempt: Uuid) -> Self {
        Self {
            store,
            workspace,
            attempt,
            pending: None,
        }
    }

    fn pending(&mut self) -> Result<&mut Claim, Failure> {
        self.pending
            .as_mut()
            .ok_or_else(|| Failure::uncertain("The event creation receipt is missing."))
    }
}

impl CreateJournal for Journal<'_> {
    fn claim(&mut self, provider_id: &str, input: &Input) -> Result<String, Failure> {
        let dir = directory(self.store, provider_id)
            .ok_or_else(|| Failure::before("A local store is needed to verify new events."))?;
        let lease = lock(self.store, provider_id).map_err(Failure::before)?;
        fs::create_dir_all(&dir).map_err(Failure::before)?;
        let previous = unresolved(&dir).map_err(Failure::before)?;
        if previous.len() >= 100 || previous.iter().any(|r| &r.input == input) {
            return Err(Failure::before(
                "Review unconfirmed events in Calendar settings before creating this event.",
            ));
        }
        let receipt = Receipt {
            id: self.attempt.to_string(),
            when: Utc::now(),
            workspace: self.workspace.into(),
            input: input.clone(),
            event_id: None,
        };
        persist(&dir, &receipt).map_err(Failure::before)?;
        self.pending = Some(Claim {
            _lock: lease,
            dir,
            receipt,
        });
        Ok(self.attempt.to_string())
    }

    fn confirm(&mut self, event: &Event) -> Result<(), Failure> {
        let claim = self.pending()?;
        claim.receipt.event_id = Some(event.id.clone());
        persist(&claim.dir, &claim.receipt).map_err(Failure::uncertain)
    }

    fn reject(&mut self) -> Result<(), Failure> {
        let id = self.attempt;
        remove_pending(&self.pending()?.dir, id).map_err(Failure::uncertain)
    }
}
