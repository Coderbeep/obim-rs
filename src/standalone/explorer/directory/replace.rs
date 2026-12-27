//! Publish via atomic macOS exchange. Keep the actual original until the
//! entire operation succeeds, including bookmark updates during note repair.
use super::{Folder, READ, invalid};
use crate::standalone::disk::Stamp;
use rustix::fs::{
    AtFlags, FileType, Mode, OFlags, RenameFlags, openat, renameat_with, statat, unlinkat,
};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, Metadata},
    io::{self, Read, Write},
    os::unix::fs::MetadataExt,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) fn temporary() -> OsString {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        ".obim-move-{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
    .into()
}

pub(super) type Replacement = Exchange<String>;

pub(super) struct Exchange<T> {
    pub from: PathBuf,
    pub to: PathBuf,
    pub inode: u64,
    pub previous: T,
    pub content: T,
}

pub(super) struct Published<'a, T = String> {
    root: &'a Folder,
    note: &'a Exchange<T>,
    backup: OsString,
    written: u64,
}

fn stale() -> io::Error {
    io::Error::other("The file changed on disk. Reopen it before trying again.")
}

fn matches(
    dir: &File,
    name: &OsStr,
    inode: u64,
    expected: &impl AsRef<[u8]>,
) -> io::Result<Metadata> {
    let stat = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if stat.st_ino != inode || FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(stale());
    }
    let mut file = File::from(openat(dir, name, READ | OFlags::NONBLOCK, Mode::empty())?);
    let content = expected.as_ref();
    let meta = file.metadata()?;
    if !meta.is_file() || meta.ino() != inode || meta.len() != content.len() as u64 {
        return Err(stale());
    }
    let mut buffer = [0; 32 * 1024];
    for chunk in content.chunks(buffer.len()) {
        file.read_exact(&mut buffer[..chunk.len()])?;
        if &buffer[..chunk.len()] != chunk {
            return Err(stale());
        }
    }
    if file.read(&mut buffer[..1])? != 0 {
        return Err(stale());
    }
    Ok(meta)
}

fn cleanup(dir: &File, name: &OsStr, inode: u64) -> io::Result<()> {
    if statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?.st_ino != inode {
        return Err(stale());
    }
    Ok(unlinkat(dir, name, AtFlags::empty())?)
}

impl<T: AsRef<[u8]>> Exchange<T> {
    pub fn check(&self, root: &Folder) -> io::Result<()> {
        let dir = root.directory(self.from.parent().ok_or_else(invalid)?)?;
        let meta = matches(
            &dir,
            self.from.file_name().unwrap(),
            self.inode,
            &self.previous,
        )?;
        if meta.permissions().readonly() {
            return Err(io::Error::other(format!(
                "A linked note is read only. Check {}.",
                self.from.display()
            )));
        }
        Ok(())
    }

    pub fn publish<'a>(&'a self, root: &'a Folder) -> io::Result<Published<'a, T>> {
        self.publish_if(root, || Ok(()))
    }

    fn publish_if<'a>(
        &'a self,
        root: &'a Folder,
        check: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<Published<'a, T>> {
        let dir = root.directory(self.to.parent().ok_or_else(invalid)?)?;
        let name = self.to.file_name().unwrap();
        let mode = matches(&dir, name, self.inode, &self.previous)?.permissions();
        if mode.readonly() {
            return Err(stale());
        }
        let backup = temporary();
        let flags =
            OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::WRONLY;
        let mut file = File::from(openat(&dir, &backup, flags, Mode::from_raw_mode(0o600))?);
        let written = file.metadata()?.ino();
        let write = (|| -> io::Result<()> {
            file.write_all(self.content.as_ref())?;
            file.set_permissions(mode)?;
            file.sync_all()?;
            matches(&dir, name, self.inode, &self.previous)?;
            matches(&dir, &backup, written, &self.content)?;
            check()?;
            renameat_with(&dir, &backup, &dir, name, RenameFlags::EXCHANGE)?;
            Ok(())
        })();
        if let Err(e) = write {
            let _ = cleanup(&dir, &backup, written);
            return Err(e);
        }
        let result = Published {
            root,
            note: self,
            backup,
            written,
        };
        // Recheck the file that was actually exchanged, including writes
        // made in the narrow interval after the last precondition check.
        if let Err(e) = result.verify() {
            result.restore()?;
            return Err(e);
        }
        Ok(result)
    }
}

impl<T: AsRef<[u8]>> Published<'_, T> {
    fn directory(&self) -> io::Result<File> {
        self.root
            .directory(self.note.to.parent().ok_or_else(invalid)?)
    }

    pub fn verify(&self) -> io::Result<(Stamp, Stamp)> {
        let dir = self.directory()?;
        let next = matches(
            &dir,
            self.note.to.file_name().unwrap(),
            self.written,
            &self.note.content,
        )?;
        let previous = matches(&dir, &self.backup, self.note.inode, &self.note.previous)?;
        Ok((Stamp::of(&previous), Stamp::of(&next)))
    }

    pub fn finish(self) -> io::Result<()> {
        let dir = self.directory()?;
        matches(&dir, &self.backup, self.note.inode, &self.note.previous)?;
        cleanup(&dir, &self.backup, self.note.inode)
    }

    pub fn restore(self) -> io::Result<()> {
        let dir = self.directory()?;
        let name = self.note.to.file_name().unwrap();
        matches(&dir, name, self.written, &self.note.content).map_err(|_| {
            io::Error::other(format!(
                "Kept the external edit to {}. Original beside it as {}.",
                self.note.to.display(),
                self.backup.to_string_lossy()
            ))
        })?;
        // A replaced rollback file must never take over the note. Keep both
        // versions available for recovery if another writer touched it.
        matches(&dir, &self.backup, self.note.inode, &self.note.previous).map_err(|_| {
            io::Error::other(format!(
                "The backup for {} changed. Check {} beside it before retrying.",
                self.note.to.display(),
                self.backup.to_string_lossy()
            ))
        })?;
        renameat_with(&dir, &self.backup, &dir, name, RenameFlags::EXCHANGE)?;
        matches(&dir, &self.backup, self.written, &self.note.content)?;
        cleanup(&dir, &self.backup, self.written)
    }
}

// The annotation engine alone supplies the immutable old bytes and a
// verified incremental update. Never admit a Markdown or arbitrary path.
impl Folder {
    pub(in crate::standalone) fn publish_pdf(
        &self,
        name: &OsStr,
        stamp: crate::standalone::disk::Stamp,
        previous: &[u8],
        content: &[u8],
        check: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let path = PathBuf::from(name);
        if path.file_name() != Some(name)
            || !crate::standalone::pdf::is_pdf(&path)
            || content.len() <= previous.len()
            || !content.starts_with(previous)
        {
            return Err(invalid());
        }
        self.exchange_pdf(name, stamp, previous, content, check)
    }

    /// Full replacement is exclusive to an explicitly chosen export
    /// destination. Annotation writes above still require an incremental PDF.
    pub(in crate::standalone) fn replace_export_pdf(
        &self,
        name: &OsStr,
        stamp: crate::standalone::disk::Stamp,
        previous: &[u8],
        content: &[u8],
    ) -> io::Result<()> {
        let path = PathBuf::from(name);
        if path.file_name() != Some(name)
            || !crate::standalone::pdf::is_pdf(&path)
            || !content.starts_with(b"%PDF-")
            || !content.trim_ascii_end().ends_with(b"%%EOF")
        {
            return Err(invalid());
        }
        self.exchange_pdf(name, stamp, previous, content, || Ok(()))
    }

    fn exchange_pdf(
        &self,
        name: &OsStr,
        stamp: crate::standalone::disk::Stamp,
        previous: &[u8],
        content: &[u8],
        check: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let path = PathBuf::from(name);
        let guard = || {
            self.check()?;
            let metadata = self.regular(&path)?.metadata()?;
            if stamp != crate::standalone::disk::Stamp::of(&metadata) {
                return Err(stale());
            }
            if metadata.permissions().readonly() || metadata.nlink() != 1 {
                return Err(io::Error::other(
                    "Save a writable, unlinked copy before editing this PDF.",
                ));
            }
            // Check effective access as well as mode bits. A writable
            // directory alone must not grant editing rights to its files.
            let write = File::from(openat(
                &self.handle,
                name,
                OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
                Mode::empty(),
            )?);
            if stamp != crate::standalone::disk::Stamp::of(&write.metadata()?) {
                return Err(stale());
            }
            Ok(())
        };
        guard()?;
        let change = Exchange {
            from: path.clone(),
            to: path.clone(),
            inode: stamp.inode(),
            previous,
            content,
        };
        let published = change.publish_if(self, || {
            check()?;
            guard()
        })?;
        published.finish()
    }
}
