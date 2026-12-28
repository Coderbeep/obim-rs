//! Keep the selected directory open across a Save prompt or folder name edit.
//! Creation uses the retained handle and never replaces an existing item.
use super::{
    Destination, Folder, Item, Kind, NewKind, children, companion, invalid, operations::Identity,
    same_file,
};
use rustix::fs::{Mode, OFlags, RenameFlags, mkdirat, openat, renameat_with};
use std::{
    fs::File,
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub(in crate::standalone::explorer) struct Target {
    pub parent: PathBuf,
    guard: Guard,
}

enum Guard {
    Directory(File),
    Pdf {
        row: Item,
        previous: Option<Identity>,
    },
}

impl Folder {
    pub(in crate::standalone::explorer) fn prepare_rename(
        &self,
        item: &Item,
    ) -> io::Result<(Target, String)> {
        let source = self.source(item)?;
        let dir = source.main.validate(self)?;
        let parent = source.main.path.parent().ok_or_else(invalid)?.to_owned();
        Ok((
            Target {
                parent,
                guard: Guard::Directory(dir),
            },
            item.edit_name()?.to_owned(),
        ))
    }

    pub(in crate::standalone::explorer) fn prepare(
        &self,
        parent: &Path,
        kind: NewKind,
    ) -> io::Result<(Target, String)> {
        let dir = self.directory(parent)?;
        let entries =
            children(&dir, parent)?.map(|entry| entry.map(|(path, kind, _)| (path, kind)));
        let name = kind.suggest(entries)?;
        Ok((
            Target {
                parent: parent.into(),
                guard: Guard::Directory(dir),
            },
            name,
        ))
    }

    /// Capture the PDF and companion identities without writing before the Save prompt.
    pub(in crate::standalone::explorer) fn prepare_pdf_note(
        &self,
        mut row: Item,
    ) -> io::Result<(Target, String)> {
        if !matches!(row.kind, Kind::Pdf | Kind::PdfNotes) {
            return Err(invalid());
        }
        let source = self.source(&row)?;
        row.inode = Some(source.main.id.inode);
        row.notes_inode = source.notes.as_ref().map(|p| p.id.inode);
        let parent = companion(&source.main.path);
        let previous = source.notes.map(|p| p.id);
        let suggestion = if previous.is_some() {
            self.prepare(&parent, NewKind::Note)?.1
        } else {
            NewKind::Note.suggest([])?
        };
        Ok((
            Target {
                parent,
                guard: Guard::Pdf { row, previous },
            },
            suggestion,
        ))
    }

    pub(in crate::standalone::explorer) fn create(
        &self,
        target: &Target,
        kind: NewKind,
        requested: &str,
    ) -> io::Result<PathBuf> {
        let name = kind.filename(requested)?;
        match &target.guard {
            Guard::Directory(original) => {
                let dir = self.directory(&target.parent)?;
                if !same_file(&original.metadata()?, &dir.metadata()?) {
                    return Err(invalid());
                }
                self.create_entry(&target.parent, dir, kind, name)
            }
            Guard::Pdf { row, previous } => {
                if kind != NewKind::Note || self.source(row)?.notes.map(|part| part.id) != *previous
                {
                    return Err(invalid());
                }
                self.with_companion(row, |destination, pdf| {
                    let Destination::Into { parent, inode } = destination else {
                        return Err(invalid());
                    };
                    let dir = self.directory(&parent)?;
                    if Some(dir.metadata()?.ino()) != inode
                        || previous.is_some_and(|id| Some(id.inode) != inode)
                    {
                        return Err(invalid());
                    }
                    pdf.validate(self)?;
                    self.create_entry(&parent, dir, kind, name)
                })
            }
        }
    }

    pub(in crate::standalone) fn directory_identity(
        &self,
        parent: &Path,
    ) -> io::Result<(u64, u64)> {
        let meta = self.directory(parent)?.metadata()?;
        Ok((meta.dev(), meta.ino()))
    }

    /// The date and the parent both belong to the displayed day. A competing
    /// create is never a reason to truncate the note or create a numbered one.
    pub(in crate::standalone) fn create_day(
        &self,
        path: &Path,
        expected: (u64, u64),
        template: Option<&str>,
    ) -> io::Result<Option<File>> {
        let parent = path.parent().ok_or_else(invalid)?;
        let dir = self.directory(parent)?;
        let meta = dir.metadata()?;
        if expected != (meta.dev(), meta.ino()) {
            return Err(io::Error::other(
                "The daily notes folder has changed. Reopen this day.",
            ));
        }
        let date = crate::standalone::daily::date(path).ok_or_else(invalid)?;
        let name = format!("{date}.md");
        let Some(text) = template else {
            // Retaining the exclusive descriptor prevents inode reuse during Undo.
            return Ok(Some(create_note(&dir, &name)?));
        };
        if text.trim().is_empty() || text.contains('\0') {
            return Err(io::Error::other("The template must produce Markdown text."));
        }
        // Never expose a partial note, even if the write fails. A seeded
        // note has content and must never acquire an empty-note Undo receipt.
        super::task_files::staged(&dir, text.as_bytes(), |temp, _| {
            if self.directory_identity(parent)? != expected {
                return Err(invalid());
            }
            renameat_with(&dir, temp, &dir, name.as_str(), RenameFlags::NOREPLACE)?;
            Ok(None)
        })
    }

    fn create_entry(
        &self,
        parent: &Path,
        dir: File,
        kind: NewKind,
        name: String,
    ) -> io::Result<PathBuf> {
        let result = match kind {
            NewKind::Note => create_note(&dir, &name).map(drop),
            NewKind::Canvas => {
                use std::io::Write;
                let mut file = create_note(&dir, &name)?;
                file.write_all(crate::standalone::canvas::EMPTY.as_bytes())?;
                file.sync_all()?;
                Ok(())
            }
            NewKind::Folder => {
                // A paired empty .notes directory is hidden by the PDF projection.
                if self.paired(&parent.join(&name)) {
                    return Err(io::Error::other(
                        "Choose another name. This folder belongs to a PDF.",
                    ));
                }
                mkdirat(&dir, name.as_str(), Mode::from_raw_mode(0o777))
            }
        };
        match result {
            Ok(()) => Ok(parent.join(name)),
            Err(rustix::io::Errno::EXIST) => Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "That name is taken. Choose another name.",
            )),
            Err(e) => Err(e.into()),
        }
    }
}

fn create_note(dir: &File, name: &str) -> rustix::io::Result<File> {
    let flags = OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    openat(dir, name, flags, Mode::from_raw_mode(0o666)).map(File::from)
}
