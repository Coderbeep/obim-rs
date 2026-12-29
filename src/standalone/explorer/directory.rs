//! Each read and creation starts from the admitted directory descriptor.
//! Never follow links encountered below that directory.
mod bookmarks;
mod copy;
pub(super) use copy::Transfer;
mod task_files;
pub(in crate::standalone) use task_files::TaskIndex;
mod create;
mod extract;
pub(in crate::standalone) use extract::{Extraction, Published};
mod links;
pub(super) use obim_workspace::links::{
    ActiveUpdate, Mention, may_have_pdf_mentions, pdf_mentions, rendered_links,
};
mod operations;
mod replace;
mod trash;
use super::super::Document;
pub(super) use create::Target;
use obim_native_editor::Session;
use obim_workspace::paths::natural;
pub(super) use obim_workspace::{Changes, paths::companion};
pub(in crate::standalone) use obim_workspace::{Kind, NewKind};
pub(super) use operations::{Active, Destination, Mutation, roots};
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat};
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, File, Metadata},
    io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Component, Path, PathBuf},
    sync::Arc,
};
pub(super) use trash::Trash;

pub(super) use obim_workspace::{Item, NoteKey};

fn same_file(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

fn invalid() -> io::Error {
    io::Error::other("The folder or note has changed. Refresh Files or open the folder again.")
}

const READ: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW);

pub(in crate::standalone) struct Folder {
    pub path: PathBuf,
    handle: File,
    identity: Metadata,
    #[cfg(test)]
    pub(super) task_trash: std::sync::OnceLock<PathBuf>,
}

// Metadata for reusing a search filter, never authority to open a path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct NoteVersion {
    device: i32,
    inode: u64,
    pub size: i64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl NoteVersion {
    fn regular(stat: rustix::fs::Stat) -> Option<Self> {
        (FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile).then_some(Self {
            device: stat.st_dev,
            inode: stat.st_ino,
            size: stat.st_size,
            modified: (stat.st_mtime, stat.st_mtime_nsec),
            changed: (stat.st_ctime, stat.st_ctime_nsec),
        })
    }

    pub fn matches(self, file: &File) -> bool {
        rustix::fs::fstat(file).ok().and_then(Self::regular) == Some(self)
    }
}

impl Folder {
    pub fn open(path: &Path) -> io::Result<Self> {
        let path = path.canonicalize()?;
        let handle = File::from(rustix::fs::open(
            &path,
            READ | OFlags::DIRECTORY,
            Mode::empty(),
        )?);
        let identity = handle.metadata()?;
        Ok(Self {
            path,
            handle,
            identity,
            #[cfg(test)]
            task_trash: Default::default(),
        })
    }

    pub fn same_root(&self, other: &Self) -> bool {
        self.path == other.path && same_file(&self.identity, &other.identity)
    }

    pub(in crate::standalone) fn device(&self) -> u64 {
        self.identity.dev()
    }

    pub fn inode(&self) -> u64 {
        self.identity.ino()
    }

    /// Validate stored shortcuts independently of tree expansion.
    pub fn contains_file(&self, path: &Path) -> bool {
        self.file_inode(path).is_some()
    }

    pub(super) fn file_inode(&self, path: &Path) -> Option<u64> {
        let (parent, name) = (path.parent()?, path.file_name()?);
        if name == ".DS_Store" || path.as_os_str() != parent.join(name).as_os_str() {
            return None;
        }
        let dir = self.directory(parent).ok()?;
        let stat = statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW).ok()?;
        (FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile).then_some(stat.st_ino)
    }

    pub(in crate::standalone) fn check(&self) -> io::Result<()> {
        if !same_file(&self.identity, &fs::symlink_metadata(&self.path)?) {
            return Err(invalid());
        }
        Ok(())
    }

    /// A native directory picker can spell an ancestor differently from
    /// the canonical root (for example /var and /private/var on macOS).
    /// Resolve only the prefix. Every descendant still goes through openat.
    pub(in crate::standalone) fn picked_directory<'a>(&self, path: &'a Path) -> Option<&'a Path> {
        if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
            return None;
        }
        let relative = path.strip_prefix(&self.path).ok().or_else(|| {
            let outer = path.ancestors().find(|p| {
                fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && same_file(&m, &self.identity))
            })?;
            path.strip_prefix(outer).ok()
        })?;
        relative.to_str()?;
        let actual = self.directory(relative).ok()?.metadata().ok()?;
        let selected = fs::symlink_metadata(path).ok()?;
        (selected.is_dir() && same_file(&actual, &selected)).then_some(relative)
    }

    fn directory(&self, relative: &Path) -> io::Result<File> {
        self.check()?;
        let mut dir = self.handle.try_clone()?;
        for component in relative.components() {
            let Component::Normal(name) = component else {
                return Err(invalid());
            };
            if name.as_bytes().starts_with(b".") {
                return Err(invalid());
            }
            dir = openat(&dir, name, READ | OFlags::DIRECTORY, Mode::empty())?.into();
        }
        Ok(dir)
    }

    pub fn read_note(&self, relative: &Path) -> io::Result<(Document, Session)> {
        self.read_bounded_note(relative, None, u64::MAX)
    }

    pub fn read_resource(
        &self,
        relative: &Path,
        inode: Option<u64>,
    ) -> io::Result<(Document, Session)> {
        if Kind::file(relative) != Kind::Note {
            let file = self.regular(relative)?;
            if inode.is_some_and(|expected| file.metadata().map_or(true, |m| m.ino() != expected)) {
                return Err(invalid());
            }
            let doc = Document::read(self.path.join(relative), file)?;
            self.check()?;
            return Ok(doc);
        }
        self.read_bounded_note(relative, inode, u64::MAX)
    }

    pub(in crate::standalone) fn read_bounded_note(
        &self,
        relative: &Path,
        inode: Option<u64>,
        limit: u64,
    ) -> io::Result<(Document, Session)> {
        if Kind::file(relative) != Kind::Note {
            return Err(invalid());
        }
        let file = self.regular(relative)?;
        let before = file.metadata()?;
        if before.len() > limit {
            return Err(io::Error::other("Note exceeds the automatic read limit."));
        }
        if inode.is_some_and(|expected| expected != before.ino()) {
            return Err(invalid());
        }
        let path = self.path.join(relative);
        let note = Document::read(path.clone(), file)?;
        self.check()?;
        if path.canonicalize()? != path || !same_file(&before, &fs::symlink_metadata(&path)?) {
            return Err(invalid());
        }
        Ok(note)
    }

    pub fn regular(&self, relative: &Path) -> io::Result<File> {
        let parent = self.directory(relative.parent().ok_or_else(invalid)?)?;
        let name = relative.file_name().ok_or_else(invalid)?;
        let ty = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)?.st_mode;
        if FileType::from_raw_mode(ty) != FileType::RegularFile {
            return Err(invalid());
        }
        let file = File::from(openat(
            &parent,
            name,
            READ | OFlags::NONBLOCK,
            Mode::empty(),
        )?);
        if !file.metadata()?.is_file() {
            return Err(invalid());
        }
        Ok(file)
    }

    /// Full enumeration is reserved for search and resolving or updating links.
    /// Report a partial scan so search can show other branches, but a move
    /// cannot rewrite links against an incomplete set of filenames.
    pub(super) fn walk(&self, mut visit: impl FnMut(Item) -> bool) -> io::Result<()> {
        self.walk_entries(|_, item| visit(item))
    }

    // Stat notes relative to the already-open parent. A refresh can then
    // reuse an unchanged filter without opening or reading the note.
    pub(super) fn walk_for_search(
        &self,
        mut visit: impl FnMut(Item, Option<NoteVersion>) -> bool,
    ) -> io::Result<()> {
        self.walk_entries(|dir, item| {
            let version = if item.kind == Kind::Note {
                statat(dir, item.name(), AtFlags::SYMLINK_NOFOLLOW)
                    .ok()
                    .and_then(NoteVersion::regular)
                    .filter(|v| Some(v.inode) == item.inode)
            } else {
                None
            };
            visit(item, version)
        })
    }

    fn walk_entries(&self, mut visit: impl FnMut(&File, Item) -> bool) -> io::Result<()> {
        let mut dirs = vec![PathBuf::new()];
        let mut failure = None;
        while let Some(relative) = dirs.pop() {
            let dir = match self.directory(&relative) {
                Ok(dir) => dir,
                Err(e) => {
                    self.check()?;
                    failure.get_or_insert(e);
                    continue;
                }
            };
            let entries = match children(&dir, &relative) {
                Ok(entries) => entries,
                Err(e) => {
                    failure.get_or_insert(e);
                    continue;
                }
            };
            for entry in entries {
                let (path, kind, inode) = match entry {
                    Ok(entry) => entry,
                    Err(e) => {
                        failure.get_or_insert(e);
                        continue;
                    }
                };
                if kind == Kind::Folder {
                    dirs.push(path.clone());
                }
                if !visit(
                    &dir,
                    Item {
                        path: path.into(),
                        kind,
                        inode: Some(inode),
                        notes_inode: None,
                    },
                ) {
                    return Ok(());
                }
            }
        }
        self.check()?;
        failure.map_or(Ok(()), Err)
    }

    /// List one level. For a PDF pair peek only as far as the first visible
    /// child, leaving expansion, sorting and errors to the normal child scan.
    pub(super) fn scan(&self, relative: &Path) -> io::Result<Vec<Item>> {
        let dir = self.directory(relative)?;
        let mut entries = HashMap::new();
        for entry in children(&dir, relative)? {
            let (path, kind, inode) = entry?;
            entries.insert(path, (kind, inode));
        }
        let mut items = Vec::with_capacity(entries.len());
        for (path, &(kind, inode)) in &entries {
            let mut item = Item {
                path: path.as_path().into(),
                kind,
                inode: Some(inode),
                notes_inode: None,
            };
            if kind == Kind::Pdf {
                let notes = companion(path);
                if let Some((Kind::Folder, notes_inode)) = entries.get(&notes) {
                    item.notes_inode = Some(*notes_inode);
                    let empty = self
                        .directory(&notes)
                        .and_then(|d| Ok(children(&d, &notes)?.next().is_none()));
                    if !matches!(empty, Ok(true)) {
                        item.path = notes.into();
                        item.kind = Kind::PdfNotes;
                    }
                }
            } else if kind == Kind::Folder
                && path.extension().is_some_and(|s| s == "notes")
                && matches!(entries.get(&path.with_extension("")), Some((Kind::Pdf, _)))
            {
                continue;
            }
            items.push((item.name().to_string_lossy().to_lowercase(), item));
        }
        items.sort_unstable_by(|(a, left), (b, right)| {
            (right.kind == Kind::Folder)
                .cmp(&(left.kind == Kind::Folder))
                .then_with(|| natural(a, b))
                .then_with(|| {
                    left.name()
                        .to_string_lossy()
                        .encode_utf16()
                        .cmp(right.name().to_string_lossy().encode_utf16())
                })
                .then_with(|| left.path.cmp(&right.path))
        });
        self.check()?;
        Ok(items.into_iter().map(|(_, item)| item).collect())
    }
}

fn children<'a>(
    dir: &'a File,
    relative: &'a Path,
) -> io::Result<impl Iterator<Item = io::Result<(PathBuf, Kind, u64)>> + 'a> {
    let entries = Dir::read_from(dir)?;
    Ok(entries.filter_map(move |result| {
        let entry = match result {
            Ok(entry) => entry,
            Err(error) => return Some(Err(error.into())),
        };
        let name = OsStr::from_bytes(entry.file_name().to_bytes());
        if name == ".DS_Store" {
            return None;
        }
        let ty = match entry.file_type() {
            FileType::Unknown => match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(info) => FileType::from_raw_mode(info.st_mode),
                Err(rustix::io::Errno::NOENT) => return None,
                Err(error) => return Some(Err(error.into())),
            },
            ty => ty,
        };
        let kind = match ty {
            FileType::Directory if !name.as_bytes().starts_with(b".") => Kind::Folder,
            FileType::RegularFile => Kind::file(Path::new(name)),
            _ => return None,
        };
        Some(Ok((relative.join(name), kind, entry.ino())))
    }))
}
#[cfg(test)]
mod tests;
