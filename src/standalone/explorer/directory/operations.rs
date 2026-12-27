//! One set of collision and link rules for rename, Move to folder and drops.
//! Coordinates in a Changes value are always relative to the admitted root.
use super::{Folder, Item, Kind, NoteKey, children, invalid, links, replace};
use obim_native_editor::{Edit, Snapshot};
use ropey::Rope;
use rustix::fs::{AtFlags, FileType, RenameFlags, renameat_with, statat};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    fs::File,
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug)]
pub(in crate::standalone::explorer) enum Destination {
    Rename(String),
    Attach(Item),
    Into { parent: PathBuf, inode: Option<u64> },
}

/// A missing destination means the item went to Trash.
#[derive(Debug, Default)]
pub(in crate::standalone::explorer) struct Changes(pub Vec<(PathBuf, Option<PathBuf>)>);

impl Changes {
    pub fn path<'a>(&self, path: &'a Path) -> Option<Cow<'a, Path>> {
        for (from, to) in &self.0 {
            if let Ok(tail) = path.strip_prefix(from) {
                let to = to.as_ref()?;
                return Some(Cow::Owned(if tail.as_os_str().is_empty() {
                    to.clone()
                } else {
                    to.join(tail)
                }));
            }
        }
        Some(Cow::Borrowed(path))
    }

    pub fn map(&self, path: &Arc<Path>) -> Option<Arc<Path>> {
        self.path(path).map(|p| match p {
            Cow::Borrowed(_) => path.clone(),
            Cow::Owned(p) => p.into(),
        })
    }

    pub(super) fn moved(&self, path: &Path) -> PathBuf {
        self.path(path)
            .expect("relocations keep each path")
            .into_owned()
    }
}

/// Keep disk and buffer versions separate. A linked draft must stay a draft.
pub(in crate::standalone::explorer) struct Active {
    pub key: NoteKey,
    pub saved: Rope,
    pub snapshot: Snapshot,
    pub read_only: bool,
}

#[derive(Debug)]
pub(in crate::standalone::explorer) struct ActiveUpdate {
    pub revision: obim_native_editor::Revision,
    pub saved: Rope,
    pub edits: Vec<Edit>,
}

#[derive(Debug)]
pub(in crate::standalone::explorer) struct Mutation {
    pub changes: Changes,
    pub active: HashMap<NoteKey, ActiveUpdate>,
    pub warning: Option<String>,
}

/// Preserve visual order but never move a descendant twice. A PDF owns both
/// the file and its physical companion even if the latter has no visible rows.
pub(in crate::standalone::explorer) fn roots(items: &[Item]) -> Vec<Item> {
    let mut covered = HashSet::new();
    for item in items {
        if item.kind == Kind::Folder {
            covered.insert(item.path.to_path_buf());
        } else if matches!(item.kind, Kind::Pdf | Kind::PdfNotes) {
            covered.insert(companion(&item.physical()));
        }
    }
    let mut seen = HashSet::new();
    items
        .iter()
        .filter(|item| {
            let path = item.physical();
            seen.insert(path.clone()) && !path.ancestors().skip(1).any(|p| covered.contains(p))
        })
        .cloned()
        .collect()
}

pub(in crate::standalone::explorer) fn companion(path: &Path) -> PathBuf {
    let mut notes = path.as_os_str().to_owned();
    notes.push(".notes");
    notes.into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Identity {
    device: i32,
    pub inode: u64,
    pub directory: bool,
}

impl Identity {
    fn lookup(dir: &File, name: &OsStr) -> io::Result<Option<Self>> {
        let stat = match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => stat,
            Err(rustix::io::Errno::NOENT) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let ty = FileType::from_raw_mode(stat.st_mode);
        if !matches!(ty, FileType::RegularFile | FileType::Directory) {
            return Err(invalid());
        }
        Ok(Some(Self {
            device: stat.st_dev,
            inode: stat.st_ino,
            directory: ty == FileType::Directory,
        }))
    }
}

#[derive(Debug)]
pub(super) struct Part {
    pub path: PathBuf,
    pub id: Identity,
}

impl Part {
    pub fn validate(&self, root: &Folder) -> io::Result<File> {
        let dir = root.directory(self.path.parent().ok_or_else(invalid)?)?;
        if Identity::lookup(&dir, self.path.file_name().ok_or_else(invalid)?)? != Some(self.id) {
            return Err(invalid());
        }
        Ok(dir)
    }
}

pub(super) struct Source {
    pub main: Part,
    pub notes: Option<Part>,
    pdf: bool,
}

impl Folder {
    pub(in crate::standalone::explorer) fn can_reveal(&self, item: &Item) -> bool {
        self.source(item).is_ok()
    }

    pub(super) fn source(&self, item: &Item) -> io::Result<Source> {
        let path = item.physical();
        let name = path.file_name().ok_or_else(invalid)?;
        let parent = path.parent().ok_or_else(invalid)?;
        if path.as_os_str() != parent.join(name).as_os_str() || name == ".DS_Store" {
            return Err(invalid());
        }
        let dir = self.directory(parent)?;
        let id = Identity::lookup(&dir, name)?.ok_or_else(invalid)?;
        let pdf = matches!(item.kind, Kind::Pdf | Kind::PdfNotes);
        if id.directory != (item.kind == Kind::Folder)
            || item.inode.is_some_and(|inode| inode != id.inode)
            || (id.directory && name.as_encoded_bytes().starts_with(b"."))
            || (!id.directory && Kind::file(&path) != if pdf { Kind::Pdf } else { item.kind })
        {
            return Err(invalid());
        }
        if id.directory && self.paired(&path) {
            return Err(io::Error::other("Move this folder together with its PDF."));
        }
        let mut notes = None;
        if pdf {
            let path = companion(&path);
            if let Some(id) = Identity::lookup(&dir, path.file_name().unwrap())? {
                if id.directory {
                    notes = Some(Part { path, id });
                } else if item.kind == Kind::PdfNotes {
                    return Err(invalid());
                }
            } else if item.kind == Kind::PdfNotes {
                return Err(invalid());
            }
            if item.inode.is_some() && notes.as_ref().map(|p| p.id.inode) != item.notes_inode {
                return Err(invalid());
            }
        }
        Ok(Source {
            main: Part {
                path: path.to_path_buf(),
                id,
            },
            notes,
            pdf,
        })
    }

    pub fn paired(&self, path: &Path) -> bool {
        path.extension().is_some_and(|ext| ext == "notes")
            && Kind::file(&path.with_extension("")) == Kind::Pdf
            && self.contains_file(&path.with_extension(""))
    }
}

pub(super) fn numbered(name: &OsStr, index: usize) -> OsString {
    if index == 0 {
        return name.to_owned();
    }
    let path = Path::new(name);
    let mut result = path.file_stem().unwrap_or(name).to_owned();
    result.push(format!(" {index}"));
    if let Some(ext) = path.extension() {
        result.push(".");
        result.push(ext);
    }
    result
}

fn folded(name: &OsStr) -> String {
    name.to_string_lossy()
        .nfd()
        .collect::<String>()
        .to_lowercase()
}

/// A step can run in either direction. On a case-insensitive volume a spelling
/// change uses two exclusive renames so it cannot overwrite a hard link.
struct Step {
    from: PathBuf,
    to: PathBuf,
    id: Identity,
    origin_id: (u64, u64),
    target_id: (u64, u64),
}

fn dir_id(dir: &File) -> io::Result<(u64, u64)> {
    let m = dir.metadata()?;
    Ok((m.dev(), m.ino()))
}

impl Step {
    fn run(&self, root: &Folder, undo: bool) -> io::Result<()> {
        let old = root.directory(self.from.parent().unwrap())?;
        let new = root.directory(self.to.parent().unwrap())?;
        if dir_id(&old)? != self.origin_id || dir_id(&new)? != self.target_id {
            return Err(invalid());
        }
        let from = self.from.file_name().unwrap();
        let to = self.to.file_name().unwrap();
        let (src, from, dst, to) = if undo {
            (&new, to, &old, from)
        } else {
            (&old, from, &new, to)
        };
        if Identity::lookup(src, from)? != Some(self.id) {
            return Err(invalid());
        }
        renameat_with(src, from, dst, to, RenameFlags::NOREPLACE)?;
        Ok(())
    }
}

#[derive(Default)]
struct Plan {
    steps: Vec<Step>,
    changes: Changes,
    reserved: HashSet<String>,
    unpaired: Vec<(PathBuf, PathBuf)>,
}

impl Plan {
    fn add(&mut self, root: &Folder, part: Part, to: PathBuf, dir: &File) -> io::Result<()> {
        let origin_id = dir_id(&part.validate(root)?)?;
        let target_id = dir_id(dir)?;
        let mut from = part.path.clone();
        let id = part.id;
        let name = to.file_name().unwrap();
        if Identity::lookup(dir, name)? == Some(id) {
            // The exact destination may be another hard link, even when it
            // points at the same inode. It must remain untouched.
            for entry in children(dir, to.parent().unwrap())? {
                if entry?.0 == to {
                    return Err(taken());
                }
            }
            let temp = from.with_file_name(replace::temporary());
            self.steps.push(Step {
                from,
                to: temp.clone(),
                id,
                origin_id,
                target_id,
            });
            from = temp;
        }
        self.steps.push(Step {
            from,
            to: to.clone(),
            id,
            origin_id,
            target_id,
        });
        self.reserved.insert(folded(name));
        self.changes.0.push((part.path, Some(to)));
        Ok(())
    }

    /// Link planning can be slow. Recheck both ends of a PDF-only move so a
    /// concurrently created notes directory is never silently adopted or left.
    fn check_unpaired(&self, root: &Folder) -> io::Result<()> {
        for (old, new) in &self.unpaired {
            for path in [old, new] {
                let dir = root.directory(path.parent().ok_or_else(invalid)?)?;
                let id = Identity::lookup(&dir, path.file_name().ok_or_else(invalid)?)?;
                if id.is_some_and(|id| id.directory || path == new) {
                    return Err(io::Error::other(
                        "A PDF notes folder changed during the move. Try again.",
                    ));
                }
            }
        }
        Ok(())
    }

    fn available(&self, dir: &File, path: &Path, original: Option<&Part>) -> io::Result<bool> {
        let name = path.file_name().unwrap();
        if self.reserved.contains(&folded(name)) {
            return Ok(false);
        }
        match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(rustix::io::Errno::NOENT) => Ok(true),
            Err(e) => Err(e.into()),
            Ok(stat) => Ok(original.is_some_and(|part| {
                part.id.inode == stat.st_ino
                    && part.id.device == stat.st_dev
                    && part.path.parent() == path.parent()
                    && folded(part.path.file_name().unwrap()) == folded(name)
            })),
        }
    }
}

fn taken() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        "That name is taken. Choose another name.",
    )
}

impl Folder {
    fn plan(&self, items: &[Item], target: Destination) -> io::Result<Plan> {
        let items = roots(items);
        if items.is_empty() {
            return Err(invalid());
        }
        let (parent, inode, rename) = match target {
            Destination::Rename(value) if items.len() == 1 => {
                let item = &items[0];
                (
                    item.path.parent().ok_or_else(invalid)?.to_owned(),
                    None,
                    Some(item.renamed(&value)?),
                )
            }
            Destination::Rename(_) | Destination::Attach(_) => return Err(invalid()),
            Destination::Into { parent, inode } => (parent, inode, None),
        };
        let dir = self.directory(&parent)?;
        let actual = dir.metadata()?.ino();
        if inode.is_some_and(|id| id != actual) {
            return Err(invalid());
        }
        let mut plan = Plan::default();
        for item in items {
            let source = self.source(&item)?;
            let from = &source.main.path;
            if rename.is_none() && from.parent() == Some(&parent) {
                continue;
            }
            if parent.starts_with(from)
                || source
                    .notes
                    .as_ref()
                    .is_some_and(|p| parent.starts_with(&p.path))
            {
                return Err(io::Error::other(
                    "Choose a destination outside the selected folder.",
                ));
            }
            let name = rename
                .as_deref()
                .map(OsStr::new)
                .unwrap_or_else(|| from.file_name().unwrap());
            if from == &parent.join(name) {
                continue;
            }
            let mut index = 0;
            let to = loop {
                let to = parent.join(numbered(name, index));
                if plan.available(&dir, &to, Some(&source.main))?
                    && (!source.pdf
                        || plan.available(&dir, &companion(&to), source.notes.as_ref())?)
                    && !(source.main.id.directory && self.paired(&to))
                {
                    break to;
                }
                if rename.is_some() {
                    return Err(taken());
                }
                index += 1;
            };
            if source.pdf && source.notes.is_none() {
                let notes = companion(&to);
                plan.reserved.insert(folded(notes.file_name().unwrap()));
                plan.unpaired.push((companion(from), notes));
            }
            plan.add(self, source.main, to.clone(), &dir)?;
            if let Some(notes) = source.notes {
                plan.add(self, notes, companion(&to), &dir)?;
            }
        }
        Ok(plan)
    }

    pub(in crate::standalone::explorer) fn relocate(
        &self,
        items: &[Item],
        target: Destination,
        active: impl IntoIterator<Item = Active>,
    ) -> io::Result<Mutation> {
        if let Destination::Attach(pdf) = target {
            return self.attach(items, &pdf, active);
        }
        self.execute(items, target, active, None)
    }

    fn attach(
        &self,
        items: &[Item],
        pdf: &Item,
        active: impl IntoIterator<Item = Active>,
    ) -> io::Result<Mutation> {
        if items.is_empty() || items.iter().any(|item| item.kind != Kind::Note) {
            return Err(io::Error::other(
                "Only Markdown notes can be attached to a PDF.",
            ));
        }
        for item in items {
            self.source(item)?;
        }
        self.with_companion(pdf, |target, guard| {
            self.execute(items, target, active, Some(guard))
        })
    }

    pub(super) fn with_companion<T>(
        &self,
        pdf: &Item,
        action: impl FnOnce(Destination, Part) -> io::Result<T>,
    ) -> io::Result<T> {
        use rustix::fs::{Mode, mkdirat, unlinkat};
        let source = self.source(pdf)?;
        if !source.pdf {
            return Err(invalid());
        }
        let dir = source.main.validate(self)?;
        let notes = companion(&source.main.path);
        let name = notes.file_name().unwrap();
        let created = source.notes.is_none();
        if created {
            mkdirat(&dir, name, Mode::from_raw_mode(0o777))?;
        }
        let id = Identity::lookup(&dir, name)?
            .filter(|id| id.directory)
            .ok_or_else(invalid)?;
        if source.notes.as_ref().is_some_and(|notes| notes.id != id) {
            return Err(invalid());
        }
        let result = action(
            Destination::Into {
                parent: notes.clone(),
                inode: Some(id.inode),
            },
            source.main,
        );
        if result.is_err() && created && Identity::lookup(&dir, name).ok().flatten() == Some(id) {
            // rmdir only succeeds if the newly-created companion is still empty.
            let _ = unlinkat(&dir, name, AtFlags::REMOVEDIR);
        }
        result
    }

    fn execute(
        &self,
        items: &[Item],
        target: Destination,
        active: impl IntoIterator<Item = Active>,
        pdf: Option<Part>,
    ) -> io::Result<Mutation> {
        let plan = self.plan(items, target)?;
        if plan.steps.is_empty() {
            return Ok(Mutation {
                changes: Changes::default(),
                active: HashMap::new(),
                warning: None,
            });
        }
        let batch = links::prepare(self, &plan.changes, active)?;
        let mut moved = 0;
        let mut published = Vec::new();
        let mut repaired = HashMap::new();
        let result = (|| -> io::Result<()> {
            plan.check_unpaired(self)?;
            if let Some(pdf) = &pdf {
                pdf.validate(self)?;
            }
            for step in &plan.steps {
                step.run(self, false)?;
                moved += 1;
            }
            for note in &batch.notes {
                published.push(note.publish(self)?);
            }
            for (note, original) in published.iter().zip(&batch.notes) {
                repaired.insert(original.from.as_path(), note.verify()?);
            }
            if let Some(pdf) = &pdf {
                pdf.validate(self)?;
            }
            plan.check_unpaired(self)?;
            self.rewrite_bookmarks(&plan.changes)?;
            Ok(())
        })();
        if let Err(cause) = result {
            let mut failures = Vec::new();
            for note in published.into_iter().rev() {
                if let Err(e) = note.restore() {
                    failures.push(e.to_string());
                }
            }
            for step in plan.steps[..moved].iter().rev() {
                if let Err(e) = step.run(self, true) {
                    failures.push(e.to_string());
                }
            }
            if failures.is_empty() {
                return Err(cause);
            }
            return Err(io::Error::other(format!(
                "{cause} Couldn’t fully undo this move. Check Files. {}",
                failures.join(" ")
            )));
        }

        let mut warnings = Vec::new();
        for note in published {
            if let Err(e) = note.finish() {
                warnings.push(e.to_string());
            }
        }
        // The move is committed. A layout error must not suggest retrying it.
        if crate::standalone::agent::checked_relocation(
            self,
            |path| plan.changes.map(path),
            &repaired,
        )
        .is_err()
        {
            warnings.push(
                "Files moved. Check list_tasks before retrying an agent task creation.".into(),
            );
        }
        if let Err(e) = self.rewrite_task_layout(&plan.changes) {
            warnings.push(format!(
                "Files moved. Couldn’t update task pins and order. {e}"
            ));
        }
        Ok(Mutation {
            changes: plan.changes,
            active: batch.active,
            warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
        })
    }
}
