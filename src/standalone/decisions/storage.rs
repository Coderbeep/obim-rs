//! Only the small receipt changes on update. Python environments keep the
//! original absolute path they were built and tested at.
use super::{Installation, RELEASE};
use rustix::fs::{Mode, OFlags, open};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tempfile::TempDir;

const LEGACY: &[u8] = b"kev-0.8b@v1.0\n";
const PREFIX: &str = ".obim-kev-";
const OWNER: &str = ".obim-runtime";
const PYTHON: &str = "source/.venv/bin/python";
const STORAGE: &str = "Couldn’t access the private Kev folder in Application Support.";
const CLEANUP: &str = "Couldn’t remove all of the previous Kev files. Check folder permissions.";

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Runtime {
    Managed(PathBuf),
    Legacy(PathBuf),
    Broken,
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    slot: String,
    release: String,
}

enum Marker {
    Missing,
    Legacy,
    Managed(Receipt),
    Invalid,
}

fn directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn small_file(path: &Path) -> io::Result<Vec<u8>> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW;
    let file = File::from(open(path, flags, Mode::empty())?);
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(io::Error::other(STORAGE));
    }
    let mut bytes = vec![];
    file.take(1024).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn marker(root: &Path) -> io::Result<Marker> {
    match small_file(&root.join("installed")) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Marker::Missing),
        Err(err) => Err(err),
        Ok(bytes) if bytes == LEGACY => Ok(Marker::Legacy),
        Ok(bytes) => {
            Ok(serde_json::from_slice::<Receipt>(&bytes).map_or(Marker::Invalid, Marker::Managed))
        }
    }
}

// A receipt alone must never authorize running or deleting a directory.
fn owned(root: &Path, name: &str) -> bool {
    if !name
        .strip_prefix(PREFIX)
        .is_some_and(|id| id.len() == 24 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return false;
    }
    let slot = root.join(name);
    directory(&slot) && small_file(&slot.join(OWNER)).is_ok_and(|bytes| bytes == name.as_bytes())
}

pub(super) fn complete(slot: &Path) -> bool {
    if !directory(slot) {
        return false;
    }
    let Ok(base) = slot.canonicalize() else {
        return false;
    };
    [
        PYTHON,
        "source/kev/checkpoint.py",
        "adapter/head.pt",
        "base/model.safetensors-00001-of-00001.safetensors",
    ]
    .iter()
    .all(|item| {
        slot.join(item)
            .canonicalize()
            .is_ok_and(|file| file.starts_with(&base) && file.is_file())
    })
}

pub(super) fn inspect(root: &Path) -> (Installation, Option<Runtime>) {
    let broken = (Installation::Broken, Some(Runtime::Broken));
    let missing = (Installation::Missing, None);
    if !directory(root) {
        return match root.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => missing,
            _ => broken,
        };
    }
    if !root.is_absolute() || !root.parent().is_some_and(directory) {
        return broken;
    }
    match marker(root) {
        Ok(Marker::Missing) => missing,
        Ok(Marker::Legacy)
            if directory(&root.join("source"))
                && directory(&root.join("source/.venv"))
                && root.join(PYTHON).is_file() =>
        {
            (
                Installation::Legacy,
                Some(Runtime::Legacy(root.join(PYTHON))),
            )
        }
        Ok(Marker::Managed(r)) if owned(root, &r.slot) && complete(&root.join(&r.slot)) => {
            let state = if r.release == RELEASE {
                Installation::Current
            } else {
                Installation::Outdated
            };
            (state, Some(Runtime::Managed(root.join(r.slot))))
        }
        _ => broken,
    }
}

// Hold this guard for the entire operation, including staging and the probe.
pub(super) fn lock(root: &Path) -> Result<File, String> {
    let parent = root
        .parent()
        .filter(|_| root.is_absolute())
        .ok_or(STORAGE)?;
    let mut dirs = fs::DirBuilder::new();
    dirs.mode(0o700).recursive(true);
    dirs.create(parent).map_err(|_| STORAGE)?;
    if !directory(parent) || dirs.create(root).is_err() || !directory(root) {
        return Err(STORAGE.into());
    }
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let dir = File::from(open(root, flags, Mode::empty()).map_err(|_| STORAGE)?);
    dir.set_permissions(fs::Permissions::from_mode(0o700))
        .map_err(|_| STORAGE)?;
    let flags =
        OFlags::RDWR | OFlags::CREATE | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW;
    let file = File::from(
        open(root.join("setup.lock"), flags, Mode::RUSR | Mode::WUSR).map_err(|_| STORAGE)?,
    );
    if !file.metadata().is_ok_and(|m| m.is_file() && m.nlink() == 1) {
        return Err(STORAGE.into());
    }
    file.try_lock()
        .map_err(|_| "Another copy of Obim is already managing Kev.")?;
    Ok(file)
}

// A crash can leave an unpublished slot or an old version after a switch.
// Leave every unrecognized directory and the active environment alone.
fn prune(root: &Path, keep: Option<&str>) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if let Some(name) = entry.file_name().to_str()
            && Some(name) != keep
            && owned(root, name)
        {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

pub(super) fn stage(root: &Path) -> Result<TempDir, String> {
    match marker(root).map_err(|_| STORAGE)? {
        Marker::Managed(r) if owned(root, &r.slot) => prune(root, Some(&r.slot)),
        Marker::Managed(_) | Marker::Invalid => Ok(()), // No reliable way to identify the active slot.
        _ => prune(root, None),
    }
    .map_err(|_| CLEANUP)?;
    let slot = tempfile::Builder::new()
        .prefix(PREFIX)
        .rand_bytes(24)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(root)
        .map_err(|_| STORAGE)?;
    let name = slot.path().file_name().ok_or(STORAGE)?;
    fs::write(slot.path().join(OWNER), name.as_encoded_bytes()).map_err(|_| STORAGE)?;
    Ok(slot)
}

// The script used a separate Git checkout and shared model cache. Only its
// generated environment belongs to the installation.
fn remove_legacy(root: &Path) -> io::Result<()> {
    let env = root.join("source/.venv");
    if directory(&root.join("source"))
        && directory(&env)
        && env
            .join("pyvenv.cfg")
            .symlink_metadata()
            .is_ok_and(|m| m.is_file())
    {
        fs::remove_dir_all(env)?;
    }
    Ok(())
}

pub(super) fn activate(root: &Path, slot: TempDir) -> Result<Option<String>, String> {
    let name = slot
        .path()
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(STORAGE)?;
    if slot.path().parent() != Some(root) || !owned(root, name) || !complete(slot.path()) {
        return Err("The new Kev installation is incomplete.".into());
    }
    let legacy = matches!(marker(root).map_err(|_| STORAGE)?, Marker::Legacy);
    let receipt = Receipt {
        slot: name.to_owned(),
        release: RELEASE.into(),
    };
    let mut tmp = tempfile::NamedTempFile::new_in(root).map_err(|_| STORAGE)?;
    serde_json::to_writer(&mut tmp, &receipt).map_err(|_| STORAGE)?;
    tmp.as_file().sync_all().map_err(|_| STORAGE)?;
    tmp.persist(root.join("installed")).map_err(|_| STORAGE)?;
    let _ = slot.keep();
    // Nothing after publication should turn a successful update into an error.
    let warning =
        (legacy && remove_legacy(root).is_err()) || prune(root, Some(&receipt.slot)).is_err();
    Ok(warning.then(|| CLEANUP.to_owned()))
}

pub(super) fn remove(root: &Path) -> Result<(), String> {
    let receipt = marker(root).map_err(|_| STORAGE)?;
    if matches!(receipt, Marker::Legacy) {
        remove_legacy(root).map_err(|_| CLEANUP)?;
    }
    prune(root, None).map_err(|_| CLEANUP)?;
    if !matches!(receipt, Marker::Missing) {
        fs::remove_file(root.join("installed")).map_err(|_| CLEANUP)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn populate(slot: &Path) {
        for name in [
            "source/kev/checkpoint.py",
            "adapter/head.pt",
            "base/model.safetensors-00001-of-00001.safetensors",
            "python/3.13",
        ] {
            let path = slot.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "placeholder").unwrap();
        }
        let bin = slot.join(PYTHON);
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        symlink(slot.join("python/3.13"), bin).unwrap();
    }

    #[test]
    fn switch_after_verification_preserves_old_runtime_on_failure_and_reaps_orphans() {
        let home = tempfile::tempdir().unwrap();
        let root = &home.path().join("Application Support/Kev");
        assert_eq!(inspect(root), (Installation::Missing, None));
        let _lock = lock(root).unwrap();
        assert!(lock(root).is_err());
        let first = stage(root).unwrap();
        let old = first.path().to_path_buf();
        populate(&old);
        assert_eq!(activate(root, first).unwrap(), None);
        let runtime = Some(Runtime::Managed(old.clone()));
        assert_eq!(inspect(root), (Installation::Current, runtime.clone()));
        let mut receipt = match marker(root).unwrap() {
            Marker::Managed(r) => r,
            _ => panic!("missing receipt"),
        };
        receipt.release = "older-version".into();
        fs::write(
            root.join("installed"),
            serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
        let orphan = stage(root).unwrap().keep();
        let partial = stage(root).unwrap();
        assert!(!orphan.exists());
        assert!(activate(root, partial).is_err());
        assert_eq!(inspect(root), (Installation::Outdated, runtime));
        let new = stage(root).unwrap();
        let path = new.path().to_path_buf();
        populate(&path);
        activate(root, new).unwrap();
        assert!(!old.exists());
        assert_eq!(
            inspect(root),
            (Installation::Current, Some(Runtime::Managed(path.clone())))
        );
        fs::remove_file(path.join("adapter/head.pt")).unwrap();
        assert_eq!(inspect(root), (Installation::Broken, Some(Runtime::Broken)));
        remove(root).unwrap();
        assert!(!path.exists());
        assert_eq!(inspect(root), (Installation::Missing, None));
    }

    #[test]
    fn receipts_and_links_cannot_authorize_another_directory() {
        let home = tempfile::tempdir().unwrap();
        let root = &home.path().join("Kev");
        let other = home.path().join("other");
        fs::create_dir(&other).unwrap();
        symlink(&other, root).unwrap();
        assert!(lock(root).is_err());
        fs::remove_file(root).unwrap();
        let _lock = lock(root).unwrap();
        let unknown = root.join(format!("{PREFIX}{}", "a".repeat(24)));
        fs::create_dir(&unknown).unwrap();
        let linked = format!("{PREFIX}{}", "b".repeat(24));
        fs::write(other.join(OWNER), &linked).unwrap();
        symlink(&other, root.join(&linked)).unwrap();
        for name in [
            "../other",
            &linked,
            unknown.file_name().unwrap().to_str().unwrap(),
        ] {
            let r = Receipt {
                slot: name.into(),
                release: RELEASE.into(),
            };
            fs::write(root.join("installed"), serde_json::to_vec(&r).unwrap()).unwrap();
            assert_eq!(inspect(root), (Installation::Broken, Some(Runtime::Broken)));
            remove(root).unwrap();
            assert!(unknown.is_dir() && other.join(OWNER).is_file());
        }
        symlink(other.join(OWNER), root.join("installed")).unwrap();
        assert!(stage(root).is_err());
        assert!(remove(root).is_err());
        assert_eq!(fs::read_to_string(other.join(OWNER)).unwrap(), linked);
    }

    #[test]
    fn managed_python_cannot_escape_its_private_runtime() {
        let home = tempfile::tempdir().unwrap();
        let root = &home.path().join("Kev");
        let _lock = lock(root).unwrap();
        let slot = stage(root).unwrap();
        populate(slot.path());
        let target = home.path().join("unrelated");
        fs::write(&target, "unrelated").unwrap();
        let bin = slot.path().join(PYTHON);
        fs::remove_file(&bin).unwrap();
        symlink(&target, bin).unwrap();
        let runtime = Runtime::Managed(slot.path().to_owned());
        let err = super::super::worker::Worker::start_at(&runtime)
            .err()
            .unwrap();
        assert_eq!(err.to_string(), "Incomplete Kev installation");
        assert!(activate(root, slot).is_err());
        assert!(target.exists());
    }

    #[test]
    fn legacy_upgrade_and_removal_leave_source_and_shared_files_alone() {
        for upgrade in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let root = &home.path().join("Kev");
            let _lock = lock(root).unwrap();
            let external = home.path().join("shared");
            fs::write(&external, "shared Python").unwrap();
            let python = root.join(PYTHON);
            fs::create_dir_all(python.parent().unwrap()).unwrap();
            symlink(&external, &python).unwrap();
            fs::write(root.join("source/.venv/pyvenv.cfg"), "home = shared").unwrap();
            fs::write(root.join("source/README.md"), "source").unwrap();
            fs::write(root.join("installed"), LEGACY).unwrap();
            assert_eq!(
                inspect(root),
                (Installation::Legacy, Some(Runtime::Legacy(python)))
            );
            if upgrade {
                let slot = stage(root).unwrap();
                populate(slot.path());
                activate(root, slot).unwrap();
                assert!(!root.join("source/.venv").exists());
            }
            remove(root).unwrap();
            assert!(external.is_file() && root.join("source/README.md").is_file());
            assert!(!root.join("source/.venv").exists());
        }
    }
}
