//! Share Obim's .obim/bookmarks.json without rewriting it during browsing.
//! Keep unknown records and fields, including file types the editor cannot open.
use super::{Changes, Folder, READ, invalid, same_file};
use obim_workspace::bookmarks::{Bookmarks, MAX_BYTES};
use rustix::{
    fs::{AtFlags, Mode, OFlags, mkdirat, openat, renameat, unlinkat},
    io::Errno,
};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

const NAME: &str = "bookmarks.json";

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

    fn resolve_bookmarks(&self, bookmarks: &Bookmarks) -> Vec<Arc<Path>> {
        bookmarks
            .paths()
            .filter(|path| self.contains_file(path))
            .map(Arc::from)
            .collect()
    }

    pub fn bookmarks(&self) -> io::Result<Vec<Arc<Path>>> {
        let dir = match self.metadata_dir() {
            Ok(dir) => dir,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        Ok(self.resolve_bookmarks(&Bookmarks::decode(source(&dir)?.as_deref())?))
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
        let mut value = Bookmarks::decode(original.as_deref())?;
        if value.set(&names, add) {
            self.publish_bookmarks(dir, original, &value)?;
        }
        Ok(self.resolve_bookmarks(&value))
    }

    pub(super) fn rewrite_bookmarks(&self, changes: &Changes) -> io::Result<()> {
        let dir = match self.metadata_dir() {
            Ok(dir) => dir,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let original = source(&dir)?;
        let mut value = Bookmarks::decode(original.as_deref())?;
        if value.remap(changes)? {
            self.publish_bookmarks(dir, original, &value)?;
        }
        Ok(())
    }

    fn publish_bookmarks(
        &self,
        dir: File,
        original: Option<Vec<u8>>,
        value: &Bookmarks,
    ) -> io::Result<()> {
        let bytes = value.encode()?;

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
