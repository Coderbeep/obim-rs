//! Only the system Trash is permitted. Resolve and capture the physical items
//! before confirmation, then revalidate them after the prompt and before each call.
use super::{
    Changes, Folder, Item, Kind, Mutation, READ, invalid,
    operations::{Part, Source, roots},
};
use crate::standalone::{daily, disk::Stamp};
use objc2_foundation::{NSFileManager, NSString, NSURL};
use rustix::fs::{
    AtFlags, CWD, Mode, OFlags, RenameFlags, mkdirat, openat, renameat_with, unlinkat,
};
use std::{
    fs::File,
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub(in crate::standalone::explorer) struct Trash(Vec<Source>);

impl Trash {
    pub(in crate::standalone::explorer) fn contains(&self, path: &Path) -> bool {
        self.0.iter().any(|source| {
            path.starts_with(&source.main.path)
                || source
                    .notes
                    .as_ref()
                    .is_some_and(|notes| path.starts_with(&notes.path))
        })
    }
}

pub(super) fn send_to_trash(path: &Path, dir: bool) -> io::Result<Option<PathBuf>> {
    let path = NSString::from_str(path.to_str().ok_or_else(invalid)?);
    let url = NSURL::fileURLWithPath_isDirectory(&path, dir);
    let mut out = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut out))
        .map_err(|e| io::Error::other(e.localizedDescription().to_string()))?;
    Ok(out
        .and_then(|url| url.path())
        .map(|p| PathBuf::from(p.to_string())))
}

impl Folder {
    pub(in crate::standalone::explorer) fn trash_created_day(
        &self,
        day: &daily::Creation,
    ) -> io::Result<Mutation> {
        self.trash_day_with(day, send_to_trash)
    }

    pub(in crate::standalone::explorer) fn trash_day_with(
        &self,
        day: &daily::Creation,
        mut send: impl FnMut(&Path, bool) -> io::Result<Option<PathBuf>>,
    ) -> io::Result<Mutation> {
        let relative = day.path.strip_prefix(&self.path).map_err(|_| invalid())?;
        let parent = relative.parent().ok_or_else(invalid)?;
        let name = relative.file_name().ok_or_else(invalid)?;
        let expected = day.original.stamp;
        let stale = || {
            io::Error::other("The daily note or its folder has changed. Check the note in Files.")
        };
        let plan = self.prepare_trash(&[Item {
            path: relative.into(),
            kind: Kind::Note,
            inode: Some(expected.inode()),
            notes_inode: None,
        }])?;
        self.trash_with(plan, |path, _| {
            let dir = self.directory(parent)?;
            let directory = dir.metadata()?;
            let original = day.original.file.metadata()?;
            if (directory.dev(), directory.ino()) != day.parent
                || original.len() != 0
                || original.nlink() != 1
                || Stamp::of(&original) != expected
                || Stamp::current(path) != Some(expected)
            {
                return Err(stale());
            }

            // Atomically claim the file in a private sibling directory. Check
            // what actually moved before sending it to the system Trash. An
            // outside writer may have won the race after the last stat.
            let temp = format!(".obim-undo-{}", uuid::Uuid::new_v4());
            mkdirat(&dir, temp.as_str(), Mode::from_raw_mode(0o700))?;
            let result = (|| {
                let stage = File::from(openat(
                    &dir,
                    temp.as_str(),
                    READ | OFlags::DIRECTORY,
                    Mode::empty(),
                )?);
                let staged = path.with_file_name(&temp).join(name);
                renameat_with(&dir, name, &stage, name, RenameFlags::NOREPLACE)?;
                let claimed = (|| {
                    if self.directory_identity(parent)? != day.parent
                        || staged.canonicalize()? != staged
                        || !Stamp::current(&staged).is_some_and(|s| expected.same_revision(s))
                        || day.original.file.metadata()?.nlink() != 1
                    {
                        return Err(stale());
                    }
                    send(&staged, false)
                })();
                if claimed.is_err() {
                    renameat_with(&stage, name, &dir, name, RenameFlags::NOREPLACE).map_err(
                        |error| {
                            io::Error::other(format!(
                                "Couldn’t restore the daily note. The original is at {}. {error}",
                                staged.display()
                            ))
                        },
                    )?;
                }
                claimed
            })();
            // Never recursively clean up a file retained for recovery.
            let _ = unlinkat(&dir, temp.as_str(), AtFlags::REMOVEDIR);
            result
        })
    }

    pub(in crate::standalone::explorer) fn prepare_trash(
        &self,
        items: &[Item],
    ) -> io::Result<Trash> {
        let sources = roots(items)
            .iter()
            .map(|item| self.source(item))
            .collect::<io::Result<Vec<_>>>()?;
        if sources.is_empty() {
            return Err(invalid());
        }
        Ok(Trash(sources))
    }

    pub(in crate::standalone::explorer) fn trash(&self, plan: Trash) -> io::Result<Mutation> {
        self.trash_with(plan, send_to_trash)
    }

    pub(in crate::standalone::explorer) fn trash_with(
        &self,
        plan: Trash,
        mut send: impl FnMut(&Path, bool) -> io::Result<Option<PathBuf>>,
    ) -> io::Result<Mutation> {
        let remove =
            |part: &Part, send: &mut dyn FnMut(&Path, bool) -> io::Result<Option<PathBuf>>| {
                let _parent = part.validate(self)?;
                let path = self.path.join(&part.path);
                if path.canonicalize()? != path {
                    return Err(invalid());
                }
                send(&path, part.id.directory)
            };
        let mut changes = Changes::default();
        let mut errors = Vec::new();
        for src in &plan.0 {
            src.main.validate(self)?;
            if let Some(notes) = &src.notes {
                notes.validate(self)?;
            }
        }
        for Source { main, notes, .. } in plan.0 {
            let receipt = match remove(&main, &mut send) {
                Ok(receipt) => receipt,
                Err(e) => {
                    errors.push(format!("{} — {e}", main.path.display()));
                    continue;
                }
            };
            if let Some(notes) = notes {
                match remove(&notes, &mut send) {
                    Ok(_) => changes.0.push((notes.path, None)),
                    Err(e) => {
                        // Restore the PDF if its companion could not be trashed.
                        // Never overwrite anything created in the meantime.
                        let restored = receipt.is_some_and(|path| {
                            let Ok(dir) = self.directory(main.path.parent().unwrap()) else {
                                return false;
                            };
                            let Ok(meta) = path.symlink_metadata() else {
                                return false;
                            };
                            use std::os::unix::fs::MetadataExt;
                            meta.is_file()
                                && meta.ino() == main.id.inode
                                && renameat_with(
                                    CWD,
                                    &path,
                                    &dir,
                                    main.path.file_name().unwrap(),
                                    RenameFlags::NOREPLACE,
                                )
                                .is_ok()
                        });
                        errors.push(format!("{} — {e}", notes.path.display()));
                        if restored {
                            continue;
                        }
                        errors.push(format!(
                            "Recover {} from Trash to reunite it with its notes.",
                            main.path.display()
                        ));
                    }
                }
            }
            changes.0.push((main.path, None));
        }
        if changes.0.is_empty() {
            return Err(io::Error::other(errors.join("\n")));
        }
        if let Err(e) = self.rewrite_bookmarks(&changes) {
            errors.push(format!("Couldn’t update bookmarks. {e}"));
        }
        if let Err(e) = self.rewrite_task_layout(&changes) {
            errors.push(format!("Couldn’t update task pins and order. {e}"));
        }
        Ok(Mutation {
            changes,
            active: Default::default(),
            warning: (!errors.is_empty()).then(|| errors.join("\n")),
        })
    }
}
