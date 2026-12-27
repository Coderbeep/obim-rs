//! Rust has no renderer round trip between preparing and dispatching a
//! create. Allocate an attempt in the open form and atomically claim it on
//! disk before sending anything. A crash or lost reply leaves it unresolved.
use super::{
    bridge::Provider,
    protocol::{Failure, Input, Reply, Request},
};
use chrono::{DateTime, Utc};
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

pub(super) fn resolve(dir: &Path, id: Uuid) -> io::Result<()> {
    let path = dir.join(format!("{id}.json"));
    let receipt = read(&path)?;
    if receipt.event_id.is_some() {
        return Err(io::Error::other("This event is already confirmed."));
    }
    fs::remove_file(path)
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

pub(super) fn create(
    dir: &Path,
    workspace: &Path,
    attempt: Uuid,
    input: Input,
    provider: &dyn Provider,
) -> Result<Reply, Failure> {
    fs::create_dir_all(dir).map_err(Failure::before)?;
    let previous = unresolved(dir).map_err(Failure::before)?;
    if previous.len() >= 100 || previous.iter().any(|r| r.input == input) {
        return Err(Failure::before(
            "Review unconfirmed events in Apple Calendar settings before creating this event.",
        ));
    }
    let mut receipt = Receipt {
        id: attempt.to_string(),
        when: Utc::now(),
        workspace: workspace.into(),
        input: input.clone(),
        event_id: None,
    };
    persist(dir, &receipt).map_err(Failure::before)?;
    let result = provider.perform(&Request::Create { input });
    match &result {
        Ok(reply) => {
            receipt.event_id = Some(
                reply
                    .event
                    .as_ref()
                    .ok_or_else(|| {
                        Failure::uncertain("The new event was not confirmed. Check Apple Calendar.")
                    })?
                    .id
                    .clone(),
            );
            persist(dir, &receipt).map_err(Failure::uncertain)?;
        }
        Err(error) if !error.uncertain => {
            resolve(dir, attempt).map_err(Failure::uncertain)?;
        }
        Err(_) => {}
    }
    result
}
