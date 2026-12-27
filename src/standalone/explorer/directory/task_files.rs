//! Background task discovery uses the same admitted root and no-follow
//! directory walk as Files. No task directory or manifest is created by a read.
use super::{Folder, Kind, READ, children, invalid, same_file};
use crate::standalone::tasks::{
    board::{Assignment, Layout, LayoutChange, ProjectEdit, RemovedPin},
    note::{self, Change, Key, TaskNote},
};
use obim_native_editor::Session;
use rustix::{
    fs::{AtFlags, Mode, OFlags, RenameFlags, mkdirat, openat, renameat_with, statat, unlinkat},
    io::Errno,
};
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{File, Metadata},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};

const LIMIT: u64 = note::MAX_BYTES as u64;
const MANIFEST: &str = "taskboard.json";

#[derive(Clone, PartialEq, Eq)]
struct Stamp(u64, u64, u64, i64, i64, i64, i64);

fn stamp(m: &Metadata) -> Stamp {
    Stamp(
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}

#[derive(Clone)]
struct Entry {
    stamp: Stamp,
    task: Option<Arc<TaskNote>>,
}

#[derive(Default)]
pub(in crate::standalone) struct TaskIndex {
    cache: HashMap<Key, Entry>,
    pub notes: Vec<Arc<TaskNote>>,
    pub layout: Layout,
    pub layout_error: Option<String>,
    pub skipped: usize,
}

fn regular(dir: &File, name: &OsStr) -> io::Result<File> {
    let file = File::from(openat(dir, name, READ | OFlags::NONBLOCK, Mode::empty())?);
    if !file.metadata()?.is_file() {
        return Err(invalid());
    }
    Ok(file)
}

fn contents(file: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = vec![];
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other("File exceeds 2 MiB."));
    }
    Ok(bytes)
}

fn manifest(dir: &File) -> io::Result<Option<Vec<u8>>> {
    match regular(dir, OsStr::new(MANIFEST)) {
        Ok(file) => contents(&file).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn task_names(title: &str) -> impl Iterator<Item = String> {
    let mut stem = note::filename(title);
    if stem.to_ascii_lowercase().ends_with(".knap") {
        stem.push_str(" task");
    }
    (0..100_000).map(move |n| {
        if n == 0 {
            format!("{stem}.md")
        } else {
            format!("{stem} {n}.md")
        }
    })
}

fn check_directory(directory: &Path) -> io::Result<()> {
    let normalized = directory
        .to_str()
        .and_then(super::super::locations::normalize_directory)
        .ok_or_else(invalid)?;
    if directory.as_os_str() != normalized.as_os_str() {
        return Err(invalid());
    }
    Ok(())
}

impl TaskIndex {
    pub fn contains_note(&self, path: &Path) -> bool {
        self.cache.contains_key(path)
    }

    pub fn is_task(&self, path: &Path) -> bool {
        self.cache
            .get(path)
            .is_some_and(|entry| entry.task.is_some())
    }

    fn cached(&self, parent: &File, path: &Key) -> io::Result<Entry> {
        let file = regular(parent, path.file_name().ok_or_else(invalid)?)?;
        let meta = file.metadata()?;
        let before = stamp(&meta);
        if let Some(entry) = self.cache.get(path)
            && entry.stamp == before
        {
            return Ok(entry.clone());
        }
        // Most Markdown files are ordinary notes. Only consume the rest of
        // the file when its first line might open a frontmatter envelope.
        let mut reader = BufReader::new(&file);
        let start = reader.fill_buf()?;
        if !note::possible_header(start) {
            return Ok(Entry {
                stamp: before,
                task: None,
            });
        }
        if meta.len() > LIMIT {
            return Err(io::Error::other("Task exceeds 2 MiB."));
        }
        let bytes = contents(reader)?;
        let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
        if text.contains('\0') || stamp(&file.metadata()?) != before {
            return Err(invalid());
        }
        let task = note::parse(
            path.clone(),
            text,
            meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        )
        .map(Arc::new);
        Ok(Entry {
            stamp: before,
            task,
        })
    }
}

/// Write one complete private sibling, then let the caller revalidate identity
/// and choose replace or exclusive publication. Never truncate a destination.
pub(super) fn staged<T>(
    dir: &File,
    data: &[u8],
    publish: impl FnOnce(&str, File) -> io::Result<T>,
) -> io::Result<T> {
    if data.len() as u64 > LIMIT {
        return Err(io::Error::other("File exceeds 2 MiB."));
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = format!(
        ".obim-task-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let flags = OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::CREATE | OFlags::EXCL;
    let mut file = File::from(openat(
        dir,
        name.as_str(),
        flags,
        Mode::from_raw_mode(0o600),
    )?);
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        publish(&name, file)
    })();
    if result.is_err() {
        let _ = unlinkat(dir, name.as_str(), AtFlags::empty());
    }
    result
}

impl Folder {
    fn task_dir(&self, name: &str, create: bool) -> io::Result<File> {
        self.check()?;
        if create {
            match mkdirat(&self.handle, name, Mode::from_raw_mode(0o755)) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(openat(&self.handle, name, READ | OFlags::DIRECTORY, Mode::empty())?.into())
    }

    /// Finder needs an absolute path. Check the existing metadata directory
    /// through the retained root and reject links at both levels. A corrupt
    /// or unreadable regular manifest must still be revealable.
    pub(in crate::standalone) fn task_layout_path(&self) -> io::Result<PathBuf> {
        let dir = self.task_dir(".todo", false)?;
        let parent = self.path.join(".todo");
        if !same_file(&dir.metadata()?, &parent.symlink_metadata()?) {
            return Err(invalid());
        }
        let path = parent.join(MANIFEST);
        if !path.symlink_metadata()?.is_file() {
            return Err(invalid());
        }
        self.check()?;
        Ok(path)
    }

    fn task_layout(&self) -> io::Result<Layout> {
        let dir = match self.task_dir(".todo", false) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Layout::default()),
            result => result?,
        };
        Layout::decode(manifest(&dir)?.as_deref())
    }

    // Note Details needs the configured names even before the board runs
    // its first task scan. A missing or unreadable manifest leaves the
    // suggestions from indexed notes and open drafts available.
    pub(in crate::standalone::explorer) fn project_names(&self) -> Vec<String> {
        self.task_layout()
            .map(|layout| layout.projects.into_iter().map(|p| p.name).collect())
            .unwrap_or_default()
    }

    /// Single-file agent reads and updates must use the exact spelling from
    /// Files. In particular a case alias must not bypass a live draft.
    pub(in crate::standalone) fn scan_one_note(&self, path: &Path) -> TaskIndex {
        let mut index = TaskIndex::default();
        let Some(parent) = path.parent() else {
            return index;
        };
        let Ok(dir) = self.directory(parent) else {
            return index;
        };
        let key: Key = path.into();
        let absolute = self.path.join(path);
        if Kind::file(path) == Kind::Note
            && let Ok(entry) = index.cached(&dir, &key)
            && absolute
                .canonicalize()
                .is_ok_and(|actual| actual == absolute)
        {
            if let Some(task) = &entry.task {
                index.notes.push(task.clone());
            }
            index.cache.insert(key, entry);
        }
        index
    }

    pub fn scan_tasks(&self, previous: &TaskIndex) -> io::Result<TaskIndex> {
        let mut result = TaskIndex::default();
        let mut pending = vec![PathBuf::new()];
        while let Some(parent) = pending.pop() {
            let dir = match self.directory(&parent) {
                Ok(dir) => dir,
                Err(e) if parent.as_os_str().is_empty() => return Err(e),
                Err(_) => {
                    result.skipped += 1;
                    continue;
                }
            };
            let entries = match children(&dir, &parent) {
                Ok(entries) => entries,
                Err(e) if parent.as_os_str().is_empty() => return Err(e),
                Err(_) => {
                    result.skipped += 1;
                    continue;
                }
            };
            for entry in entries {
                match entry {
                    Ok((path, Kind::Folder, _)) => pending.push(path),
                    Ok((path, Kind::Note, _)) => {
                        let key: Key = path.into();
                        if let Ok(entry) = previous.cached(&dir, &key) {
                            if let Some(task) = &entry.task {
                                result.notes.push(task.clone());
                            }
                            result.cache.insert(key, entry);
                        } else {
                            result.skipped += 1;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => result.skipped += 1,
                }
            }
        }
        match self.task_layout() {
            Ok(layout) => result.layout = layout,
            Err(e) => result.layout_error = Some(format!("Check .todo/taskboard.json. {e}")),
        }
        result.notes.sort_by(|a, b| a.path.cmp(&b.path));
        self.check()?;
        Ok(result)
    }

    #[cfg(test)]
    pub fn new_task(&self, title: &str, source: &str) -> io::Result<Key> {
        self.new_task_in(Path::new("Tasks"), title, source, None)
    }

    /// Only a confirmed creation can materialize the configured directory.
    /// Walk each segment relative to an open, checked workspace directory.
    fn creation_parent(&self, directory: &Path) -> io::Result<File> {
        check_directory(directory)?;
        let mut path = PathBuf::new();
        let mut parent = self.directory(&path)?;
        for name in directory {
            match mkdirat(&parent, name, Mode::from_raw_mode(0o755)) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(error) => return Err(error.into()),
            }
            path.push(name);
            parent = self.directory(&path)?;
        }
        Ok(parent)
    }

    pub fn new_task_in(
        &self,
        directory: &Path,
        title: &str,
        source: &str,
        reserved: Option<&str>,
    ) -> io::Result<Key> {
        let names = task_names(title)
            .filter(|name| reserved.is_none_or(|avoid| name.to_lowercase() != avoid));
        self.publish_task(directory, names, source)
            .map(|(path, _)| path)
    }

    /// Keep the exclusive descriptor alive while a creation receipt verifies
    /// the published path, even if an external writer replaces the note.
    pub(in crate::standalone) fn new_task_file_in(
        &self,
        directory: &Path,
        title: &str,
        source: &str,
    ) -> io::Result<(Key, File)> {
        self.publish_task(directory, task_names(title), source)
    }

    /// Choose a name for a durable import receipt without creating anything.
    /// Publication still checks for a collision, including a dangling symlink.
    pub fn plan_task_in(
        &self,
        directory: &Path,
        title: &str,
        reserved: impl Fn(&Path) -> bool,
    ) -> io::Result<Key> {
        check_directory(directory)?;
        let parent = match self.directory(directory) {
            Ok(parent) => Some(parent),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.check()?;
                None
            }
            Err(error) => return Err(error),
        };
        for name in task_names(title) {
            if let Some(parent) = &parent {
                match statat(parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
                    Ok(_) => continue,
                    Err(Errno::NOENT) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            let path = directory.join(name);
            if !reserved(&path) {
                return Ok(path.into());
            }
        }
        Err(io::Error::other("Choose a different title for the task."))
    }

    pub fn create_planned_task(&self, path: &Path, source: &str) -> io::Result<()> {
        if path.extension().is_none_or(|ext| ext != "md") {
            return Err(invalid());
        }
        self.create_markdown_at(path, source)
    }

    pub(in crate::standalone) fn create_markdown_at(
        &self,
        path: &Path,
        source: &str,
    ) -> io::Result<()> {
        let directory = path.parent().ok_or_else(invalid)?;
        let name = path
            .file_name()
            .and_then(OsStr::to_str)
            .filter(|name| !name.starts_with('.') && Kind::file(path) == Kind::Note)
            .ok_or_else(invalid)?;
        if directory.join(name).as_os_str() != path.as_os_str() {
            return Err(invalid());
        }
        // The returned path must identify the newly created editor document
        // even on case-insensitive volumes. Reject an alias of a parent.
        let mut existing = self.path.clone();
        for part in directory {
            existing.push(part);
            match existing.symlink_metadata() {
                Ok(meta) if meta.is_dir() && existing.canonicalize()? == existing => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                _ => return Err(invalid()),
            }
        }
        self.publish_task(directory, std::iter::once(name.to_owned()), source)
            .map(|_| ())
    }

    fn publish_task(
        &self,
        directory: &Path,
        names: impl Iterator<Item = String>,
        source: &str,
    ) -> io::Result<(Key, File)> {
        let parent = self.creation_parent(directory)?;
        staged(&parent, source.as_bytes(), |temp, file| {
            if !same_file(&parent.metadata()?, &self.directory(directory)?.metadata()?) {
                return Err(invalid());
            }
            for name in names {
                match renameat_with(
                    &parent,
                    temp,
                    &parent,
                    name.as_str(),
                    RenameFlags::NOREPLACE,
                ) {
                    Ok(()) => return Ok((directory.join(name).into(), file)),
                    Err(Errno::EXIST) => continue,
                    Err(error) => return Err(error.into()),
                }
            }
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "A file already exists at the planned task path.",
            ))
        })
    }

    pub fn change_task(&self, task: &TaskNote, change: &Change) -> io::Result<()> {
        self.change_task_source(task, change).map(|_| ())
    }

    /// Return the exact before and after sources for a guarded task undo.
    pub fn change_task_source(
        &self,
        task: &TaskNote,
        change: &Change,
    ) -> io::Result<Option<(String, String)>> {
        let (mut file, session) = self.read_bounded_note(&task.path, None, LIMIT)?;
        let original = session.snapshot().text().to_string();
        let next = change.apply(task, &original, note::today())?;
        if original == next {
            return Ok(None);
        }
        let snapshot = Session::new("task".into(), &next).snapshot();
        file.save_with(&snapshot, None, |_| self.check())?;
        Ok(Some((original, next)))
    }

    pub fn trash_task(&self, task: &TaskNote) -> io::Result<Option<String>> {
        self.trash_task_with(task, |path| {
            #[cfg(not(test))]
            {
                super::trash::send_to_trash(path, false).map(|_| ())
            }
            // Host tests must explicitly provide a disposable destination.
            #[cfg(test)]
            {
                let trash = self.task_trash.get().ok_or_else(invalid)?;
                let target = trash.join(path.file_name().ok_or_else(invalid)?);
                renameat_with(
                    rustix::fs::CWD,
                    path,
                    rustix::fs::CWD,
                    &target,
                    RenameFlags::NOREPLACE,
                )?;
                Ok(())
            }
        })
    }

    // Verify the exact task source, then use Files' identity checks and
    // metadata cleanup. A failed Trash operation must never unlink a note.
    fn trash_task_with(
        &self,
        task: &TaskNote,
        mut move_file: impl FnMut(&Path) -> io::Result<()>,
    ) -> io::Result<Option<String>> {
        let item = super::Item {
            path: task.path.clone(),
            kind: Kind::Note,
            inode: None,
            notes_inode: None,
        };
        let plan = self.prepare_trash(&[item])?;
        let (file, session) = self.read_note(&task.path)?;
        task.verify(&session.snapshot().text().to_string())?;
        let path = file.path.as_deref().ok_or_else(invalid)?;
        let meta = std::fs::symlink_metadata(path)?;
        if !meta.is_file() || meta.permissions().readonly() || path.canonicalize()? != path {
            return Err(io::Error::other("This note changed or is read only."));
        }
        let result = self.trash_with(plan, |path, _| move_file(path).map(|_| None))?;
        Ok(result.warning)
    }

    /// Refuse a stale, unreadable or already protected manifest before a
    /// project operation starts changing assignments. Publication checks again.
    pub fn check_project_layout(&self, index: &TaskIndex, change: &Assignment) -> io::Result<()> {
        if let Some(error) = &index.layout_error {
            return Err(io::Error::other(error.clone()));
        }
        if let Some(next) = index.layout.edited(change.layout())? {
            if next.len() as u64 > LIMIT {
                return Err(io::Error::other("The board layout would exceed 2 MiB."));
            }
            if let Some(file) = self
                .task_dir(".todo", false)
                .and_then(|dir| regular(&dir, OsStr::new(MANIFEST)))
                .map(Some)
                .or_else(|e| {
                    if e.kind() == io::ErrorKind::NotFound {
                        Ok(None)
                    } else {
                        Err(e)
                    }
                })?
                && file.metadata()?.permissions().readonly()
            {
                return Err(io::Error::other("Task board settings are read only."));
            }
        }
        Ok(())
    }

    pub fn save_task_layout(&self, change: LayoutChange) -> io::Result<()> {
        self.save_task_layout_with_undo(change).map(drop)
    }

    pub fn save_task_layout_with_undo(
        &self,
        change: LayoutChange,
    ) -> io::Result<Option<RemovedPin>> {
        // Read at mutation time so adding a pin retains independently updated
        // project colors, hidden flags and unknown fields.
        let creating = change.project.as_ref().is_some_and(
            |edit| !matches!(edit, ProjectEdit::Assignments(a) if !a.configured && a.to.is_none()),
        ) || change.order.is_some()
            || change.pin.as_ref().is_some_and(|(_, set)| *set);
        let mut removed = None;
        self.update_task_layout(creating, |layout| {
            removed = layout.removed_pin(&change)?;
            layout.edited(change)
        })?;
        Ok(removed)
    }

    pub fn restore_task_pin(&self, pin: RemovedPin) -> io::Result<()> {
        let mut found = false;
        self.update_task_layout(false, |layout| {
            found = true;
            layout.restore_pin(pin)
        })?;
        if !found {
            return Err(io::Error::other(
                "The board settings were removed. Pin the task again if needed.",
            ));
        }
        Ok(())
    }

    pub(super) fn rewrite_task_layout(&self, changes: &super::Changes) -> io::Result<()> {
        self.update_task_layout(false, |layout| layout.remap_paths(|path| changes.map(path)))
    }

    fn update_task_layout(
        &self,
        creating: bool,
        edit: impl FnOnce(&Layout) -> io::Result<Option<Vec<u8>>>,
    ) -> io::Result<()> {
        let dir = match self.task_dir(".todo", creating) {
            Err(e) if !creating && e.kind() == io::ErrorKind::NotFound => return Ok(()),
            result => result?,
        };
        let original = manifest(&dir)?;
        let layout = Layout::decode(original.as_deref())?;
        let Some(data) = edit(&layout)? else {
            return Ok(());
        };
        if original.is_some()
            && regular(&dir, OsStr::new(MANIFEST))?
                .metadata()?
                .permissions()
                .readonly()
        {
            return Err(io::Error::other("Task board settings are read only."));
        }
        staged(&dir, &data, |temp, _| {
            if !same_file(
                &dir.metadata()?,
                &self.task_dir(".todo", false)?.metadata()?,
            ) || original != manifest(&dir)?
            {
                return Err(io::Error::other(
                    "Task board layout changed. Refresh and retry.",
                ));
            }
            let flags = if original.is_some() {
                RenameFlags::empty()
            } else {
                RenameFlags::NOREPLACE
            };
            renameat_with(&dir, temp, &dir, MANIFEST, flags)?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::standalone::tasks::{board::OrderEdit, note::Status};
    use std::{fs, os::unix::fs::symlink};

    const SOURCE: &str = "---\ntype: task\ntask-title: A task\n---\nBody\n";

    #[test]
    fn discovery_reuses_only_unchanged_files_without_creating_metadata() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for path in ["Nested", ".hidden", "doc.pdf.notes"] {
            fs::create_dir(root.join(path)).unwrap();
            fs::write(root.join(path).join("A.markdown"), SOURCE).unwrap();
        }
        fs::write(root.join("Prose.md"), "- [ ] normal").unwrap();
        fs::write(root.join("ignore.txt"), SOURCE).unwrap();
        symlink(root.join("Nested"), root.join("alias")).unwrap();
        symlink(root.join("Nested/A.markdown"), root.join("other.md")).unwrap();
        let folder = Folder::open(root).unwrap();
        let first = folder.scan_tasks(&TaskIndex::default()).unwrap();
        assert_eq!(first.notes.len(), 2);
        assert_eq!(first.skipped, 0);
        let next = folder.scan_tasks(&first).unwrap();
        assert!(Arc::ptr_eq(&first.notes[0], &next.notes[0]));
        fs::write(
            root.join("Nested/A.markdown"),
            SOURCE.replace("A task", "B task"),
        )
        .unwrap();
        let after = folder.scan_tasks(&next).unwrap();
        assert_eq!(after.notes[0].fields.title, "B task");
        assert!(Arc::ptr_eq(&after.notes[1], &next.notes[1]));
        assert!(!root.join(".todo").exists());
        assert!(!root.join("Tasks").exists());
    }

    #[test]
    fn task_layout_reveal_requires_the_original_root_and_a_regular_config() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("vault");
        fs::create_dir(&root).unwrap();
        let folder = Folder::open(&root).unwrap();
        let dir = root.join(".todo");
        let file = dir.join(MANIFEST);
        assert!(folder.task_layout_path().is_err());
        assert!(!dir.exists());
        fs::create_dir(&dir).unwrap();
        fs::write(&file, "{").unwrap();
        assert_eq!(
            folder.task_layout_path().unwrap(),
            file.canonicalize().unwrap()
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "{");
        let outside = temp.path().join("outside");
        fs::rename(&dir, &outside).unwrap();
        symlink(&outside, &dir).unwrap();
        assert!(folder.task_layout_path().is_err());
        fs::remove_file(&dir).unwrap();
        fs::create_dir(&dir).unwrap();
        symlink(outside.join(MANIFEST), &file).unwrap();
        assert!(folder.task_layout_path().is_err());
        fs::rename(&root, temp.path().join("old")).unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(&file, "{}").unwrap();
        assert!(folder.task_layout_path().is_err());
    }

    #[test]
    fn numbering_conflict_guard_and_lossless_layout_changes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let folder = Folder::open(root).unwrap();
        let a = folder.new_task("/.../Test", SOURCE).unwrap();
        let b = folder.new_task("Test", SOURCE).unwrap();
        assert_eq!(a.as_ref(), Path::new("Tasks/Test.md"));
        assert_eq!(b.as_ref(), Path::new("Tasks/Test 1.md"));
        fs::create_dir(root.join(".todo")).unwrap();
        let config = root.join(".todo/taskboard.json");
        fs::write(&config, r#"{"projects":[{"name":"Book","colorId":"rose","hidden":true}],"taskOrder":["unseen.md"],"extra":42}"#).unwrap();
        let first = folder.scan_tasks(&TaskIndex::default()).unwrap();
        assert_eq!(first.layout.projects[0].color, 0xeb5445);
        assert!(first.layout.projects[0].hidden);
        folder
            .save_task_layout(LayoutChange {
                pin: Some((a.clone(), true)),
                order: Some(OrderEdit {
                    original: first.layout.order.clone(),
                    next: vec![b.clone(), a.clone()],
                }),
                ..Default::default()
            })
            .unwrap();
        let raw: serde_json::Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
        assert_eq!(raw["extra"], 42);
        assert_eq!(raw["projects"][0]["hidden"], true);
        assert_eq!(raw["taskOrder"][2], "unseen.md");
        let index = folder.scan_tasks(&first).unwrap();
        assert!(index.layout.pins.contains(&a));
        let task = index.notes.iter().find(|t| t.path == a).unwrap();
        folder
            .change_task(task, &Change::Status(Status::Done))
            .unwrap();
        let done = fs::read_to_string(root.join(&a)).unwrap();
        assert!(done.contains("task-status: done\n"));
        assert!(done.ends_with("---\nBody\n"));
        assert!(
            folder
                .change_task(task, &Change::Status(Status::Cancelled))
                .is_err()
        );
        assert_eq!(fs::read_to_string(root.join(&a)).unwrap(), done);
        fs::write(&config, "broken").unwrap();
        assert!(
            folder
                .save_task_layout(LayoutChange {
                    pin: Some((b, true)),
                    ..Default::default()
                })
                .is_err()
        );
        assert_eq!(fs::read_to_string(&config).unwrap(), "broken");
        assert!(folder.scan_tasks(&index).unwrap().layout_error.is_some());
    }

    #[test]
    fn trash_rechecks_the_note_and_failure_never_unlinks_data() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let folder = Folder::open(&root).unwrap();
        let key = folder.new_task("Review", SOURCE).unwrap();
        let task = folder
            .scan_tasks(&TaskIndex::default())
            .unwrap()
            .notes
            .remove(0);
        let path = root.join(&key);
        let trash = root.join("Fixture trash");
        assert!(
            folder
                .trash_task_with(&task, |_| Err(io::Error::other("Unavailable")))
                .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), SOURCE);
        let original_mode = path.metadata().unwrap().permissions();
        let mut read_only = original_mode.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).unwrap();
        assert!(
            folder
                .trash_task_with(&task, |_| panic!("read only"))
                .is_err()
        );
        fs::set_permissions(&path, original_mode).unwrap();
        fs::write(&path, "Changed").unwrap();
        assert!(folder.trash_task_with(&task, |_| panic!("stale")).is_err());
        fs::write(&path, SOURCE).unwrap();
        folder
            .trash_task_with(&task, |path| fs::rename(path, &trash))
            .unwrap();
        assert_eq!(fs::read_to_string(trash).unwrap(), SOURCE);
        assert!(!path.exists());
        symlink(root.join("Fixture trash"), path).unwrap();
        assert!(
            folder
                .trash_task_with(&task, |_| panic!("symlink"))
                .is_err()
        );
    }

    #[test]
    fn task_writes_refuse_replaced_or_linked_directories() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("vault");
        fs::create_dir(&root).unwrap();
        let other = temp.path().join("outside");
        fs::create_dir(&other).unwrap();
        let folder = Folder::open(&root).unwrap();
        symlink(&other, root.join("Tasks")).unwrap();
        symlink(&other, root.join(".todo")).unwrap();
        assert!(folder.new_task("Demo", SOURCE).is_err());
        assert!(
            folder
                .save_task_layout(LayoutChange {
                    order: Some(OrderEdit {
                        original: vec![],
                        next: vec![]
                    }),
                    ..Default::default()
                })
                .is_err()
        );
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        fs::rename(&root, temp.path().join("old")).unwrap();
        fs::create_dir(&root).unwrap();
        assert!(folder.scan_tasks(&TaskIndex::default()).is_err());
        assert!(folder.new_task("Demo", SOURCE).is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }
}
