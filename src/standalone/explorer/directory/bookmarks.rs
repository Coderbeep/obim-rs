//! Share Obim's .obim/bookmarks.json without rewriting it during browsing.
//! Keep unknown records and fields, including file types the editor cannot open.
use super::{Changes, Folder, READ, invalid, same_file};
use rustix::{
    fs::{AtFlags, Mode, OFlags, mkdirat, openat, renameat, unlinkat},
    io::Errno,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Read, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

const NAME: &str = "bookmarks.json";
const MAX_BYTES: u64 = 4 * 1024 * 1024;

fn source(dir: &File) -> io::Result<Option<Vec<u8>>> {
    let file = match openat(dir, NAME, READ | OFlags::NONBLOCK, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(Errno::NOENT) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !file.metadata()?.is_file() {
        return Err(invalid());
    }
    let mut bytes = vec![];
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("The bookmarks file is too large."));
    }
    Ok(Some(bytes))
}

fn decode(data: Option<&[u8]>) -> io::Result<Value> {
    let value = match data {
        None => json!({"items":[]}),
        Some(bytes) => serde_json::from_slice::<Value>(bytes)?,
    };
    if !value["items"].is_array() {
        return Err(io::Error::other(
            "Invalid bookmark list. Check .obim/bookmarks.json.",
        ));
    }
    Ok(value)
}

fn file_path(item: &Value) -> Option<&str> {
    if item["type"] != "file" {
        return None;
    }
    item["path"].as_str()
}

impl Folder {
    fn metadata_dir(&self) -> io::Result<File> {
        self.check()?;
        Ok(openat(
            &self.handle,
            ".obim",
            READ | OFlags::DIRECTORY,
            Mode::empty(),
        )?
        .into())
    }

    fn resolve_bookmarks(&self, value: &Value) -> Vec<Arc<Path>> {
        let mut seen = HashSet::new();
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(file_path)
            .filter(|&path| seen.insert(path) && self.contains_file(Path::new(path)))
            .map(|path| Arc::from(Path::new(path)))
            .collect()
    }

    pub fn bookmarks(&self) -> io::Result<Vec<Arc<Path>>> {
        let dir = match self.metadata_dir() {
            Ok(dir) => dir,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        Ok(self.resolve_bookmarks(&decode(source(&dir)?.as_deref())?))
    }

    pub fn set_bookmarks(&self, paths: &[Arc<Path>], add: bool) -> io::Result<Vec<Arc<Path>>> {
        if paths.is_empty() {
            return self.bookmarks();
        }
        let mut names = Vec::with_capacity(paths.len());
        for path in paths {
            if add && !self.contains_file(path) {
                return Err(invalid());
            }
            names.push(
                path.to_str()
                    .ok_or_else(|| io::Error::other("This name is not UTF-8."))?,
            );
        }
        self.check()?;
        if add {
            match mkdirat(&self.handle, ".obim", Mode::from_raw_mode(0o700)) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(e) => return Err(e.into()),
            }
        }
        let dir = match self.metadata_dir() {
            Err(e) if !add && e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            result => result?,
        };
        let original = source(&dir)?;
        let mut value = decode(original.as_deref())?;
        let items = value["items"].as_array_mut().unwrap();
        let count = items.len();
        if add {
            let mut existing = items.iter().filter_map(file_path).collect::<HashSet<_>>();
            let additions = names
                .into_iter()
                .filter(|name| existing.insert(*name))
                .map(|name| json!({"type":"file", "path":name}))
                .collect::<Vec<_>>();
            items.extend(additions);
        } else {
            let remove: HashSet<_> = names.into_iter().collect();
            items.retain(|entry| file_path(entry).is_none_or(|name| !remove.contains(name)));
        }
        if items.len() == count {
            return Ok(self.resolve_bookmarks(&value));
        }
        self.publish_bookmarks(dir, original, &value)?;
        Ok(self.resolve_bookmarks(&value))
    }

    pub(super) fn rewrite_bookmarks(&self, changes: &Changes) -> io::Result<()> {
        let dir = match self.metadata_dir() {
            Ok(dir) => dir,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let original = source(&dir)?;
        let mut value = decode(original.as_deref())?;
        let items = value["items"].as_array_mut().unwrap();
        let mut changed = false;
        // Only file records below the affected roots are ours to change.
        // Preserve unrecognized records, attributes, and unrelated missing files.
        let mut moved = HashSet::new();
        for entry in items.iter_mut() {
            let Some(name) = file_path(entry) else {
                continue;
            };
            if let Some(std::borrow::Cow::Owned(path)) = changes.path(Path::new(name)) {
                let path = path
                    .into_os_string()
                    .into_string()
                    .map_err(|_| io::Error::other("This bookmark path is not UTF-8."))?;
                moved.insert(path.clone());
                entry["path"] = Value::String(path);
                changed = true;
            }
        }
        let mut seen = HashSet::new();
        items.retain(|entry| {
            let Some(name) = file_path(entry) else {
                return true;
            };
            let keep = changes.path(Path::new(name)).is_some()
                && (!moved.contains(name) || seen.insert(name.to_owned()));
            changed |= !keep;
            keep
        });
        if changed {
            self.publish_bookmarks(dir, original, &value)?;
        }
        Ok(())
    }

    fn publish_bookmarks(
        &self,
        dir: File,
        original: Option<Vec<u8>>,
        value: &Value,
    ) -> io::Result<()> {
        let mut bytes = serde_json::to_vec_pretty(value)?;
        bytes.push(b'\n');
        if bytes.len() as u64 > MAX_BYTES {
            return Err(io::Error::other("The bookmark list is too large."));
        }

        // Open a private sibling exclusively, recheck both the directory and
        // original bytes, then publish the complete file with a single rename.
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let temp = format!(
            ".bookmarks-{}-{}.tmp",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let flags =
            OFlags::WRONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::CREATE | OFlags::EXCL;
        let mut file = File::from(openat(
            &dir,
            temp.as_str(),
            flags,
            Mode::from_raw_mode(0o600),
        )?);
        let result = (|| -> io::Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            if !same_file(&dir.metadata()?, &self.metadata_dir()?.metadata()?)
                || source(&dir)? != original
            {
                return Err(io::Error::other("Bookmarks changed on disk. Try again."));
            }
            renameat(&dir, temp.as_str(), &dir, NAME)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = unlinkat(&dir, temp.as_str(), AtFlags::empty());
        }
        result
    }
}
