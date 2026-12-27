//! Snapshot the workspace into a private directory on the destination
//! volume. No part of a failed copy is published under the backup name.
use super::*;
use chrono::NaiveDateTime;

impl Folder {
    pub(in crate::standalone) fn backup_destination(&self, path: &Path) -> io::Result<Folder> {
        self.check()?;
        let destination = Folder::open(path)?;
        self.check_backup_destination(&destination)?;
        Ok(destination)
    }

    fn check_backup_destination(&self, destination: &Folder) -> io::Result<()> {
        self.check()?;
        destination.check()?;
        // A case-insensitive filesystem and Finder aliases can spell an
        // ancestor differently. Compare the resolved directory identities.
        for ancestor in destination.path.ancestors() {
            if same_file(&self.identity, &std::fs::symlink_metadata(ancestor)?) {
                return Err(io::Error::other(
                    "Choose a backup destination outside the current workspace.",
                ));
            }
        }
        Ok(())
    }

    pub(in crate::standalone) fn backup(
        &self,
        destination: &Folder,
        now: NaiveDateTime,
    ) -> io::Result<PathBuf> {
        self.check_backup_destination(destination)?;
        let stage = Stage::create(&destination.handle)?;
        let staging = stage.dir.metadata()?;
        let name = OsStr::new("workspace");
        mkdirat(&stage.dir, name, Mode::from_raw_mode(0o700))?;
        let out = open_dir(&stage.dir, name)?;
        let before = self.handle.metadata()?;
        for entry in entry_names(&self.handle)? {
            copy_entry(&self.handle, &entry, &out, None, &staging, CopyMode::Backup)?;
        }
        if !unchanged(&before, &self.handle.metadata()?) {
            return Err(io::Error::other(
                "The workspace changed during backup. Try again.",
            ));
        }
        let base = OsString::from(now.format("Obim Backup %Y-%m-%d %H%M%S").to_string());
        let mut index = 0;
        loop {
            self.check_backup_destination(destination)?;
            if !same_file(&open_dir(&stage.dir, name)?.metadata()?, &out.metadata()?)
                || !same_file(&open_dir(stage.parent, &stage.name)?.metadata()?, &staging)
            {
                return Err(invalid());
            }
            let candidate = numbered(&base, index);
            match renameat_with(
                &stage.dir,
                name,
                &destination.handle,
                &candidate,
                RenameFlags::NOREPLACE,
            ) {
                Ok(()) => return Ok(destination.path.join(candidate)),
                Err(rustix::io::Errno::EXIST | rustix::io::Errno::NOTEMPTY) => {
                    index = (index + 1).max(2);
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    fn instant() -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 8, 24)
            .unwrap()
            .and_hms_opt(7, 9, 3)
            .unwrap()
    }

    #[test]
    fn backup_includes_metadata_attachments_and_dotfiles_but_excludes_git_at_any_depth() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let source = base.join("Notes");
        for relative in [
            ".git/refs/main",
            ".obim/config.json",
            ".todo/state",
            ".DS_Store",
            "Project/Document.md",
            "Project/.git",
            "Project/.gitignore",
            "Review.pdf",
            "Review.pdf.notes/key.md",
            "a:b.png",
        ] {
            let path = source.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, format!("{relative}\0")).unwrap();
        }
        let folder = Folder::open(&source).unwrap();
        let target = folder.backup_destination(&base).unwrap();
        let copy = folder.backup(&target, instant()).unwrap();
        assert_eq!(copy, base.join("Obim Backup 2026-08-24 070903"));
        for relative in [
            ".obim/config.json",
            ".todo/state",
            ".DS_Store",
            "Project/Document.md",
            "Project/.gitignore",
            "Review.pdf",
            "Review.pdf.notes/key.md",
            "a:b.png",
        ] {
            assert_eq!(
                fs::read(copy.join(relative)).unwrap(),
                format!("{relative}\0").as_bytes()
            );
        }
        assert!(!copy.join(".git").exists() && !copy.join("Project/.git").exists());
        fs::write(source.join("Review.pdf"), b"new").unwrap();
        assert_eq!(fs::read(copy.join("Review.pdf")).unwrap(), b"Review.pdf\0");
        let another = folder.backup(&target, instant()).unwrap();
        assert_eq!(another, base.join("Obim Backup 2026-08-24 070903 2"));
        assert_eq!(fs::read(another.join("Review.pdf")).unwrap(), b"new");
        assert_eq!(fs::read_dir(base).unwrap().count(), 3);
    }

    #[test]
    fn links_recursion_and_replaced_roots_cannot_publish_or_leave_partial_backups() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let source = base.join("Notes");
        let target = base.join("Backups");
        fs::create_dir_all(source.join("Nested")).unwrap();
        fs::create_dir(&target).unwrap();
        let folder = Folder::open(&source).unwrap();
        let destination = folder.backup_destination(&target).unwrap();
        assert!(folder.backup_destination(&source).is_err());
        assert!(folder.backup_destination(&source.join("Nested")).is_err());
        symlink(source.join("Nested"), base.join("Alias")).unwrap();
        assert!(folder.backup_destination(&base.join("Alias")).is_err());
        fs::write(source.join("Note.md"), "data").unwrap();
        symlink(&target, source.join("Nested/linked")).unwrap();
        assert!(folder.backup(&destination, instant()).is_err());
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        fs::remove_file(source.join("Nested/linked")).unwrap();
        fs::rename(&target, base.join("Old")).unwrap();
        fs::create_dir(&target).unwrap();
        assert!(folder.backup(&destination, instant()).is_err());
        let next = folder.backup_destination(&target).unwrap();
        fs::rename(&source, base.join("Moved")).unwrap();
        fs::create_dir(&source).unwrap();
        assert!(folder.backup(&next, instant()).is_err());
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        assert_eq!(fs::read_dir(base.join("Old")).unwrap().count(), 0);
    }
}
