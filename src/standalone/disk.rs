//! Single-document file adapter. The editor owns no file handles or autosave.
//! Save exactly the rope contents, preserving mixed newlines and a UTF-8 BOM.
use super::{media, pdf};
use obim_native_editor::{Revision, Selection, Session, Snapshot};
use ropey::Rope;
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Recovery {
    Draft,
    Conflict,
    Changed,
    Unavailable,
    Attachments,
    Detached(String),
}

#[derive(Clone)]
pub(super) struct Document {
    /// Stable across rename, Save As and multiple live views.
    pub id: uuid::Uuid,
    pub recovery: Option<Recovery>,
    // Only editable files have a writable path. Previews and empty days use
    // separate locations even while sharing the tab/focus infrastructure.
    pub path: Option<PathBuf>,
    pub pdf: Option<Box<pdf::File>>,
    pub preview: Option<Box<media::Source>>,
    // A date tab has a logical location but is never a save target or a
    // source of note contents for Files, search, attachments or the board.
    pub empty_day: Option<PathBuf>,
    pub(super) saved: Rope,
    pub(super) parent_id: Option<(u64, u64)>,
    // Scope for local PDF passages before first Save. This cannot authorize
    // opening a path or selecting a save destination.
    pub(super) draft_root: Option<(u64, u64)>,
    pub existed: bool,
    pub sample: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct Stamp(u64, u64, u64, i64, i64, i64, i64);

impl Stamp {
    pub fn inode(self) -> u64 {
        self.1
    }
    // A rename can change ctime even when the file contents are unchanged.
    pub fn same_revision(self, other: Self) -> bool {
        (self.0, self.1, self.2, self.3, self.4) == (other.0, other.1, other.2, other.3, other.4)
    }
    pub fn same_identity(self, other: Self) -> bool {
        (self.0, self.1) == (other.0, other.1)
    }
    pub fn same_file(self, m: &fs::Metadata) -> bool {
        self.0 == m.dev() && self.1 == m.ino()
    }
    pub fn of(m: &fs::Metadata) -> Self {
        Self(
            m.dev(),
            m.ino(),
            m.len(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec(),
        )
    }
    /// Descriptor-relative publication can take its snapshot before an
    /// exclusive rename without opening the resulting path a second time.
    pub fn from_stat(m: &rustix::fs::Stat) -> Self {
        Self(
            m.st_dev as u64,
            m.st_ino,
            m.st_size as u64,
            m.st_mtime,
            m.st_mtime_nsec,
            m.st_ctime,
            m.st_ctime_nsec,
        )
    }

    pub fn current(path: &Path) -> Option<Self> {
        fs::symlink_metadata(path)
            .ok()
            .filter(|m| m.is_file())
            .as_ref()
            .map(Self::of)
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Version {
    pub stamp: Stamp,
    pub text: String,
}

fn directory_id(path: &Path) -> io::Result<(u64, u64)> {
    let metadata = fs::metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

pub(super) fn path_for_write(path: &Path) -> io::Result<PathBuf> {
    // Follow an existing symlink to its target without replacing the link itself.
    if path.try_exists()? {
        return path.canonicalize();
    }
    let absolute = std::path::absolute(path)?;
    let parent = absolute
        .parent()
        .ok_or_else(|| io::Error::other("Missing directory"))?
        .canonicalize()?;
    Ok(parent.join(
        absolute
            .file_name()
            .ok_or_else(|| io::Error::other("Missing file name"))?,
    ))
}

impl Document {
    fn new(path: Option<PathBuf>, text: &str, existed: bool, sample: bool) -> (Self, Session) {
        let mut session = Session::new("standalone".into(), text);
        if sample {
            let at = text.find("\n\n").map_or(0, |i| i + 1);
            let _ = session.select(Revision(0), Selection::caret(at));
        }
        let saved = session.snapshot().text().clone();
        (
            Self {
                id: uuid::Uuid::new_v4(),
                recovery: None,
                draft_root: None,
                parent_id: path
                    .as_deref()
                    .and_then(Path::parent)
                    .and_then(|dir| directory_id(dir).ok()),
                path,
                pdf: None,
                preview: None,
                empty_day: None,
                saved,
                existed,
                sample,
            },
            session,
        )
    }
    pub fn blank() -> (Self, Session) {
        Self::new(None, "", false, false)
    }
    pub fn day(path: PathBuf, parent: (u64, u64)) -> (Self, Session) {
        let (mut file, mut session) = Self::blank();
        file.empty_day = Some(path);
        file.parent_id = Some(parent);
        session.set_read_only(true).expect("new date view");
        (file, session)
    }
    pub fn is_text(&self) -> bool {
        self.empty_day.is_none() && self.pdf.is_none() && self.preview.is_none()
    }
    pub fn is_untitled_note(&self) -> bool {
        self.is_text()
            && self.path.is_none()
            && !self.sample
            && matches!(self.recovery, None | Some(Recovery::Draft))
    }

    pub fn draft_in(&self, folder: Option<&super::explorer::Folder>) -> bool {
        self.is_untitled_note()
            && folder
                .is_some_and(|folder| self.draft_root == Some((folder.device(), folder.inode())))
    }

    /// Dropping files into a pathless editor can establish its local
    /// link base. A draft carried from elsewhere must keep its old scope.
    pub fn accepts_workspace_links(&self, folder: &super::explorer::Folder) -> bool {
        self.path
            .as_ref()
            .is_none_or(|p| p.starts_with(&folder.path))
            && (self.draft_root.is_none() || self.draft_in(Some(folder)))
    }

    pub fn is_canvas(&self) -> bool {
        self.path
            .as_deref()
            .is_some_and(|path| super::explorer::Kind::file(path) == super::explorer::Kind::Canvas)
    }
    pub fn resource(&self) -> Option<&Path> {
        self.path
            .as_deref()
            .or_else(|| self.preview.as_ref().map(|preview| preview.path.as_path()))
            .or_else(|| self.pdf.as_ref().map(|pdf| pdf.source.path.as_path()))
    }
    pub fn location(&self) -> Option<&Path> {
        self.resource().or(self.empty_day.as_deref())
    }
    pub fn sample() -> (Self, Session) {
        Self::new(None, include_str!("welcome.md"), false, true)
    }
    pub fn load(path: &Path, create: bool) -> io::Result<(Self, Session)> {
        let pdf = pdf::is_pdf(path);
        let path = path_for_write(path)?;
        if pdf && !pdf::is_pdf(&path) {
            return Err(io::Error::other("The selected PDF was redirected."));
        }
        if pdf::is_pdf(&path) && !path.is_file() {
            return Err(io::Error::other("Choose an existing PDF."));
        }
        if create && !path.try_exists()? {
            media::check_text_destination(&path)?;
            let empty = if super::explorer::Kind::file(&path) == super::explorer::Kind::Canvas {
                super::canvas::EMPTY
            } else {
                ""
            };
            return Ok(Self::new(Some(path), empty, false, false));
        }
        if !path.is_file() {
            return Err(io::Error::other("Choose an existing file."));
        }
        Self::read(path.clone(), fs::File::open(path)?)
    }

    // Explorer reads supply an already validated, directory-relative descriptor.
    // Reopening its path here would follow a replacement symlink.
    pub fn read(path: PathBuf, file: fs::File) -> io::Result<(Self, Session)> {
        if pdf::is_pdf(&path) {
            let source = pdf::Source::probe(path, file)?;
            let (mut doc, mut view) = Self::blank();
            view.set_read_only(true).expect("new PDF view");
            doc.existed = true;
            doc.parent_id = Some(source.parent);
            doc.pdf = Some(Box::new(pdf::File {
                source,
                position: Default::default(),
            }));
            return Ok((doc, view));
        }
        let metadata = file.metadata()?;
        if let Some(kind) = media::preview_kind(&path, metadata.len()) {
            let source = media::Source::probe(path, &metadata, kind)?;
            let text = source.read_prefix(file)?;
            let (mut doc, mut session) = Self::new(None, &text, true, false);
            session.set_read_only(true).expect("new file preview");
            doc.parent_id = Some(source.parent);
            doc.preview = Some(Box::new(source));
            return Ok((doc, session));
        }
        // The size classification above is a snapshot. A concurrent append
        // must not turn it into an unbounded load or an editable prefix.
        let text = io::read_to_string(io::Read::take(&file, media::TEXT_LIMIT + 1))?;
        if text.len() as u64 != metadata.len()
            || Stamp::of(&file.metadata()?) != Stamp::of(&metadata)
        {
            return Err(io::Error::other(
                "The file changed while opening. Try again.",
            ));
        }
        if text.contains('\0') {
            return Err(io::Error::other("This file contains binary data."));
        }
        Ok(Self::new(Some(path), &text, true, false))
    }
    /// Reopen the original file without following a new directory or link.
    /// An atomic replacement at the same path is a legitimate new version.
    pub fn disk_version(&self) -> io::Result<Version> {
        use io::Read;
        const MAX: u64 = 128 * 1024 * 1024;
        let unavailable = || io::Error::other("The note or its original folder is unavailable.");
        let path = self.path.as_deref().ok_or_else(unavailable)?;
        let parent = path.parent().ok_or_else(unavailable)?;
        if Some(directory_id(parent)?) != self.parent_id || parent.canonicalize()? != parent {
            return Err(unavailable());
        }
        let folder = super::explorer::Folder::open(parent)?;
        let file = folder.regular(Path::new(path.file_name().ok_or_else(unavailable)?))?;
        let meta = file.metadata()?;
        let stamp = Stamp::of(&meta);
        let limit = MAX.max(self.saved.len_bytes() as u64);
        if meta.len() > limit {
            return Err(io::Error::other("The updated file is too large to reload."));
        }
        let mut text = String::new();
        file.take(limit + 1).read_to_string(&mut text)?;
        folder.check()?;
        if text.len() as u64 != meta.len()
            || text.contains('\0')
            || Stamp::current(path) != Some(stamp)
            || Some(directory_id(parent)?) != self.parent_id
            || path.canonicalize()? != path
        {
            return Err(unavailable());
        }
        Ok(Version { stamp, text })
    }
    /// Identical Markdown does not establish that a staged attachment
    /// was published. Check referenced bytes on the worker, without ever
    /// following links or retaining another full copy of the assets.
    pub fn pending_attachments(
        &self,
        staged: &obim_native_editor::surface::StagedAttachments,
        note: &Snapshot,
    ) -> bool {
        use io::Read;
        let entries = staged.referenced(note);
        if entries.is_empty() {
            return false;
        }
        let Some(parent) = self.base() else {
            return true;
        };
        let Ok(folder) = super::explorer::Folder::open(&parent) else {
            return true;
        };
        if folder.path != parent || directory_id(&parent).ok() != self.parent_id {
            return true;
        }
        let mut chunk = [0; 16384];
        for (path, data) in entries {
            let Ok(mut file) = folder.regular(Path::new(&path)) else {
                return true;
            };
            if !file.metadata().is_ok_and(|m| m.len() == data.len() as u64) {
                return true;
            }
            for bytes in data.chunks(chunk.len()) {
                let buffer = &mut chunk[..bytes.len()];
                if file.read_exact(buffer).is_err() || buffer != bytes {
                    return true;
                }
            }
        }
        folder.check().is_err()
    }

    /// Keep the checked parent even when constructing the replacement
    /// session off the UI thread. Never adopt a redirected parent by name.
    pub fn reloaded(&self, version: &Version) -> (Self, Session) {
        let session = Session::new("standalone".into(), &version.text);
        let mut file = self.clone();
        file.id = uuid::Uuid::new_v4();
        file.recovery = None;
        file.saved = session.snapshot().text().clone();
        (file, session)
    }

    /// The new path must stay in the checked folder. write_version treats a
    /// concurrent creation as a collision, including a symlink.
    pub fn sibling_copy(&self, name: &str) -> Self {
        let mut copy = self.clone();
        copy.id = uuid::Uuid::new_v4();
        copy.existed = false;
        copy.path = self.path.as_ref().map(|p| p.with_file_name(name));
        copy
    }

    pub fn base(&self) -> Option<PathBuf> {
        self.path.as_deref()?.parent().map(Path::to_owned)
    }
    pub fn name(&self) -> String {
        self.location()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                if self.sample {
                    "Observatory.md".into()
                } else {
                    "Untitled.md".into()
                }
            })
    }
    pub fn dirty(&self, note: &Snapshot) -> bool {
        matches!(
            self.recovery,
            Some(
                Recovery::Conflict
                    | Recovery::Changed
                    | Recovery::Unavailable
                    | Recovery::Attachments
                    | Recovery::Detached(_)
            )
        ) || (!note.text().is_instance(&self.saved) && note.text() != &self.saved)
    }

    pub fn saved(&self) -> Rope {
        self.saved.clone()
    }

    /// A filesystem operation can change the name and the link destinations
    /// independently. Retain the saved baseline, never adopt unsaved edits.
    pub fn relocated(&mut self, path: PathBuf, saved: Option<Rope>) {
        self.parent_id = path.parent().and_then(|p| directory_id(p).ok());
        self.path = Some(path);
        if let Some(saved) = saved {
            self.saved = saved;
        }
    }
    #[cfg(test)]
    fn save(&mut self, note: &Snapshot, destination: Option<PathBuf>) -> io::Result<()> {
        self.save_with(note, destination, |_| Ok(()))
    }
    pub fn save_with(
        &mut self,
        note: &Snapshot,
        destination: Option<PathBuf>,
        before_write: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        self.write_version(note, destination, None, before_write)
    }

    pub fn save_reviewed(
        &mut self,
        note: &Snapshot,
        disk: &Version,
        before_write: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        self.write_version(note, None, Some(disk), before_write)
    }

    fn write_version(
        &mut self,
        note: &Snapshot,
        destination: Option<PathBuf>,
        reviewed: Option<&Version>,
        before_write: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        if !self.is_text() {
            return Err(io::Error::other(
                "Read-only previews and date placeholders cannot be saved as text.",
            ));
        }
        if let Some(target) = &destination {
            media::check_text_destination(target)?;
        }
        let path = match destination {
            // Save As to the original name is still a guarded save. A
            // replacement symlink must not turn it into an unrelated target.
            Some(target) if Some(&target) == self.path.as_ref() => target,
            Some(target) => path_for_write(&target)?,
            None => self
                .path
                .clone()
                .ok_or_else(|| io::Error::other("Choose a file name."))?,
        };
        media::check_text_destination(&path)?;
        let same = self.path.as_ref() == Some(&path);
        if !same
            && super::explorer::Kind::file(&path) == super::explorer::Kind::Canvas
            && (note.len_bytes() as u64 > media::TEXT_LIMIT
                || !super::canvas::valid(&note.text().to_string()))
        {
            return Err(io::Error::other(
                "Choose a text filename or save a valid JSON Canvas document up to 10 MiB.",
            ));
        }
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Missing directory"))?;
        let exists = path.try_exists()?;
        let conflict = || {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "The file changed on disk. Your text is still open. Review changes or use Save As to keep a separate copy.",
            )
        };
        let parent_id = directory_id(parent)?;
        if same
            && (exists != self.existed
                || parent.canonicalize()? != parent
                || self.parent_id != Some(parent_id))
        {
            return Err(conflict());
        }
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        for chunk in note.text().chunks() {
            file.write_all(chunk.as_bytes())?
        }
        file.flush()?;
        if exists {
            let metadata = fs::symlink_metadata(&path)?;
            if !metadata.is_file() {
                return Err(conflict());
            }
            if metadata.permissions().readonly() {
                return Err(io::Error::other(
                    "This file is read only. Use Save As to keep a separate copy.",
                ));
            }
            file.as_file().set_permissions(metadata.permissions())?;
        }
        file.as_file().sync_all()?;
        let unchanged = || -> io::Result<Option<Stamp>> {
            if parent.canonicalize()? != parent || directory_id(parent)? != parent_id {
                return Err(conflict());
            }
            if same && exists {
                let current = self.disk_version().map_err(|_| conflict())?;
                let matches = if let Some(expected) = reviewed {
                    expected.stamp == current.stamp && expected.text == current.text
                } else {
                    current.text.as_str() == self.saved
                };
                if !matches {
                    return Err(conflict());
                }
                return Ok(Some(current.stamp));
            }
            Ok(None)
        };
        unchanged()?;
        before_write(&path)?;
        // Syncing a batch of attachments can outlast an external edit.
        // Recheck the note immediately before replacing its saved version.
        let previous = unchanged()?;
        if exists {
            let committed = file.persist(&path).map_err(|e| e.error)?;
            if let Some(previous) = previous
                && let Ok(meta) = committed.metadata()
            {
                super::agent::checked_save(&path, previous, Stamp::of(&meta));
            }
        } else {
            file.persist_noclobber(&path).map_err(|e| e.error)?;
        }
        self.saved = note.text().clone();
        self.parent_id = Some(parent_id);
        self.draft_root = None;
        self.path = Some(path);
        self.existed = true;
        self.sample = false;
        self.recovery = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use obim_native_editor::input::TextInput;
    #[test]
    fn canvas_cli_creation_and_save_as_guard_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Plan.CANVAS");
        let (mut file, s) = Document::load(&path, true).unwrap();
        assert!(file.is_canvas() && file.is_text());
        assert_eq!(s.snapshot().text(), crate::standalone::canvas::EMPTY);
        file.save(&s.snapshot(), None).unwrap();
        let (mut text, _) = Document::blank();
        let markdown = Session::new("note".into(), "# Plain note");
        assert!(text.save(&markdown.snapshot(), Some(path.clone())).is_err());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            crate::standalone::canvas::EMPTY
        );
        fs::write(&path, "{}").unwrap();
        assert!(file.save(&s.snapshot(), None).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
    }

    #[test]
    fn exact_bytes_undo_and_external_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        let source = "\u{feff}# Hello\r\n\r\n**Łódź**\n\n";
        fs::write(&path, source).unwrap();
        let (mut file, s) = Document::load(&path, false).unwrap();
        let mut input = TextInput::new(s);
        input.select(source.len(), false).unwrap();
        input.replace(None, "👋").unwrap();
        assert!(file.dirty(&input.session.snapshot()));
        file.save(&input.session.snapshot(), None).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("{source}👋"));
        assert!(!file.dirty(&input.session.snapshot()));
        input.session.undo().unwrap();
        assert!(file.dirty(&input.session.snapshot()));
        fs::write(&path, "external").unwrap();
        assert!(file.save(&input.session.snapshot(), None).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "external");
        let copy = dir.path().join("copy.md");
        file.save(&input.session.snapshot(), Some(copy.clone()))
            .unwrap();
        assert_eq!(fs::read_to_string(copy).unwrap(), source);
    }
    #[test]
    fn attachments_wait_for_conflict_check_and_fail_before_publishing_the_note() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.md");
        fs::write(&path, "old").unwrap();
        let (mut file, s) = Document::load(&path, false).unwrap();
        let mut input = TextInput::new(s);
        input.replace(None, "![](attachments/pic.png)").unwrap();
        let note = input.session.snapshot();
        fs::write(&path, "someone else's edit").unwrap();
        assert!(
            file.save_with(&note, None, |_| panic!(
                "conflict must precede attachment write"
            ))
            .is_err()
        );
        fs::write(&path, "old").unwrap();
        assert!(
            file.save_with(&note, None, |resolved| {
                assert_eq!(resolved, path.canonicalize().unwrap());
                Err(io::Error::other("image conflict"))
            })
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        assert!(
            file.save_with(&note, None, |target| fs::write(
                target,
                "changed during import"
            ))
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "changed during import");
        assert!(file.dirty(&note));
    }
    #[test]
    fn explicit_save_does_not_replace_a_file_created_after_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.md");
        let (mut file, s) = Document::load(&path, true).unwrap();
        assert!(!path.exists());
        fs::write(&path, "other").unwrap();
        assert!(file.save(&s.snapshot(), None).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "other");
    }
    #[test]
    fn save_preserves_the_link_and_mode() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.md");
        let link = dir.path().join("link.md");
        fs::write(&real, "real").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
        symlink(&real, &link).unwrap();
        let (mut file, s) = Document::load(&link, false).unwrap();
        file.save(&s.snapshot(), None).unwrap();
        assert!(link.is_symlink());
        assert_eq!(real.metadata().unwrap().permissions().mode() & 0o777, 0o640);
    }
}
