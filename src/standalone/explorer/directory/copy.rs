//! Import only explicit file payloads. Stage each complete entry in a private
//! directory next to its destination and publish with an exclusive rename.
mod backup;

use super::{
    Destination, Folder, Item, Kind, READ, companion, invalid, operations::Part, replace, roots,
    same_file,
};
use crate::standalone::{disk::Stamp, pdf};
use obim_workspace::paths::{numbered, portable};
use rustix::fs::{
    AtFlags, Dir, FileType, Mode, OFlags, RenameFlags, mkdirat, openat, renameat_with, statat,
    unlinkat,
};
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs::{File, Metadata, Permissions},
    io::{self, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, PermissionsExt},
    },
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub(in crate::standalone::explorer) enum Transfer {
    Internal(Vec<Item>),
    External(Vec<PathBuf>),
    Images(Vec<(String, Vec<u8>)>),
}

#[derive(Default, Debug)]
pub(in crate::standalone::explorer) struct Copied {
    pub paths: Vec<PathBuf>,
    pub errors: Vec<String>,
}

enum Source {
    Internal(Item),
    External(PathBuf),
    Bytes(String, Vec<u8>),
}

impl Source {
    fn markdown(title: &str, text: String) -> io::Result<Self> {
        let name = super::NewKind::Note.filename(title)?;
        if text.is_empty() || text.contains('\0') {
            return Err(io::Error::other("The template must produce Markdown text."));
        }
        Ok(Self::Bytes(name, text.into_bytes()))
    }

    fn name(&self) -> OsString {
        match self {
            Self::Internal(item) => item.physical().file_name().unwrap_or_default().to_owned(),
            Self::External(path) => path.file_name().unwrap_or_default().to_owned(),
            Self::Bytes(name, _) => name.into(),
        }
    }

    fn is_note(&self) -> bool {
        match self {
            Self::Internal(item) => item.kind == Kind::Note,
            Self::External(path) => {
                path.is_absolute()
                    && Kind::file(path) == Kind::Note
                    && path.symlink_metadata().is_ok_and(|m| m.is_file())
            }
            Self::Bytes(..) => false,
        }
    }
}

impl Transfer {
    fn sources(self) -> Vec<Source> {
        match self {
            Self::Internal(items) => roots(&items).into_iter().map(Source::Internal).collect(),
            Self::Images(images) => images
                .into_iter()
                .map(|(name, data)| Source::Bytes(name, data))
                .collect(),
            Self::External(mut paths) => {
                paths.sort_by_key(|path| path.components().count());
                let mut selected = HashSet::new();
                paths
                    .into_iter()
                    .filter(|path| {
                        !path.ancestors().skip(1).any(|p| selected.contains(p))
                            && selected.insert(path.clone())
                    })
                    .map(Source::External)
                    .collect()
            }
        }
    }
}

fn validate_name(name: &OsStr) -> io::Result<()> {
    if name.to_str().is_none_or(|s| !portable(s)) || name == ".obim" {
        return Err(io::Error::other(
            "Choose a portable filename outside Obim metadata.",
        ));
    }
    Ok(())
}

fn open_dir(parent: &File, name: &OsStr) -> io::Result<File> {
    Ok(openat(parent, name, READ | OFlags::DIRECTORY, Mode::empty())?.into())
}

fn output(parent: &File, name: &OsStr) -> io::Result<File> {
    let flags = OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::WRONLY;
    Ok(openat(parent, name, flags, Mode::from_raw_mode(0o666))?.into())
}

fn unchanged(before: &Metadata, after: &Metadata) -> bool {
    same_file(before, after)
        && before.len() == after.len()
        && before.mtime() == after.mtime()
        && before.mtime_nsec() == after.mtime_nsec()
        && before.ctime() == after.ctime()
        && before.ctime_nsec() == after.ctime_nsec()
}

fn entry_names(dir: &File) -> io::Result<Vec<OsString>> {
    let mut names = Vec::new();
    for entry in Dir::read_from(dir)? {
        let entry = entry?;
        let name = OsStr::from_bytes(entry.file_name().to_bytes());
        if name != "." && name != ".." {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyMode {
    Import,
    Backup,
}

fn copy_entry(
    from: &File,
    name: &OsStr,
    into: &File,
    expected: Option<u64>,
    stage: &Metadata,
    mode: CopyMode,
) -> io::Result<()> {
    match mode {
        CopyMode::Import if name == ".DS_Store" => return Ok(()),
        CopyMode::Import => validate_name(name)?,
        CopyMode::Backup if name.eq_ignore_ascii_case(".git") => return Ok(()),
        CopyMode::Backup => {}
    }
    let stat = statat(from, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if expected.is_some_and(|id| id != stat.st_ino) {
        return Err(invalid());
    }
    let mut source = match FileType::from_raw_mode(stat.st_mode) {
        FileType::Directory => open_dir(from, name)?,
        FileType::RegularFile => {
            File::from(openat(from, name, READ | OFlags::NONBLOCK, Mode::empty())?)
        }
        _ => {
            return Err(io::Error::other(format!(
                "Symbolic links and special files cannot be copied ({}).",
                name.to_string_lossy()
            )));
        }
    };
    let before = source.metadata()?;
    if same_file(&before, stage)
        || before.ino() != stat.st_ino
        || !(before.is_dir() || before.is_file())
    {
        return Err(invalid());
    }
    if before.is_dir() {
        mkdirat(into, name, Mode::from_raw_mode(0o777))?;
        let directory = open_dir(into, name)?;
        for child in entry_names(&source)? {
            copy_entry(&source, &child, &directory, None, stage, mode)?;
        }
    } else {
        let mut file = output(into, name)?;
        if io::copy(&mut source, &mut file)? != before.len() {
            return Err(invalid());
        }
        file.set_permissions(Permissions::from_mode(before.mode() & 0o777))?;
        file.sync_all()?;
    }
    if !unchanged(&before, &source.metadata()?)
        || statat(from, name, AtFlags::SYMLINK_NOFOLLOW)?.st_ino != before.ino()
    {
        return Err(io::Error::other(
            "The source changed while it was being copied.",
        ));
    }
    Ok(())
}

// Only used for our own unpublished, private staging directory. Never follow
// an entry replaced by a symlink during cleanup.
fn clear_stage(dir: &File) -> io::Result<()> {
    for name in entry_names(dir)? {
        let stat = statat(dir, &name, AtFlags::SYMLINK_NOFOLLOW)?;
        let flags = if FileType::from_raw_mode(stat.st_mode) == FileType::Directory {
            clear_stage(&open_dir(dir, &name)?)?;
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        unlinkat(dir, &name, flags)?;
    }
    Ok(())
}

struct Stage<'a> {
    parent: &'a File,
    dir: File,
    name: OsString,
}

impl<'a> Stage<'a> {
    fn create(parent: &'a File) -> io::Result<Self> {
        let name = replace::temporary();
        mkdirat(parent, &name, Mode::from_raw_mode(0o700))?;
        let dir = open_dir(parent, &name)?;
        Ok(Self { parent, dir, name })
    }
}

impl Drop for Stage<'_> {
    fn drop(&mut self) {
        if let Ok(actual) = open_dir(self.parent, &self.name)
            && let (Ok(a), Ok(b)) = (actual.metadata(), self.dir.metadata())
            && same_file(&a, &b)
            && clear_stage(&self.dir).is_ok()
        {
            let _ = unlinkat(self.parent, &self.name, AtFlags::REMOVEDIR);
        }
    }
}

impl Folder {
    /// Only explicit Finder drops or a user file selection can import a
    /// new resource. Link an existing workspace file without copying it.
    pub(in crate::standalone) fn canvas_file(&self, path: PathBuf) -> io::Result<PathBuf> {
        if !path.is_absolute() || !path.symlink_metadata()?.is_file() {
            return Err(io::Error::other("Choose a regular file."));
        }
        let parent = path.parent().ok_or_else(invalid)?;
        if let Some(relative) = self.picked_directory(parent) {
            let relative = relative.join(path.file_name().ok_or_else(invalid)?);
            self.regular(&relative)?;
            return Ok(relative);
        }
        if path.starts_with(&self.path) {
            return Err(invalid());
        }
        let root = Path::new("");
        self.copy_one(&Source::External(path), root, &self.directory(root)?, None)
    }

    /// Publish raw file bytes through the same staging directory as Files.
    pub(in crate::standalone) fn import_bytes(
        &self,
        name: String,
        data: Vec<u8>,
    ) -> io::Result<PathBuf> {
        let root = Path::new("");
        self.copy_one(
            &Source::Bytes(name, data),
            root,
            &self.directory(root)?,
            None,
        )
    }

    /// Look only at names that this importer could have assigned. Enumeration
    /// uses the retained folder handle, including when a numbered slot is empty.
    pub(in crate::standalone) fn article_copies(
        &self,
        name: &str,
    ) -> io::Result<impl Iterator<Item = io::Result<PathBuf>> + use<>> {
        let entries = Dir::read_from(self.directory(Path::new(""))?)?;
        let name = OsString::from(name);
        Ok(entries.filter_map(move |entry| {
            let item = match entry {
                Ok(item) => item,
                Err(error) => return Some(Err(error.into())),
            };
            let candidate = OsStr::from_bytes(item.file_name().to_bytes());
            if !candidate.eq_ignore_ascii_case(&name) {
                let stem = Path::new(candidate).file_stem()?.to_str()?;
                let (_, suffix) = stem.rsplit_once(' ')?;
                let index = suffix.parse::<usize>().ok()?;
                if !candidate.eq_ignore_ascii_case(numbered(&name, index)) {
                    return None;
                }
            }
            Some(Ok(candidate.into()))
        }))
    }

    pub(in crate::standalone) fn import_article_pdf(
        &self,
        name: String,
        data: Vec<u8>,
        guard: impl Fn() -> io::Result<()>,
    ) -> io::Result<(PathBuf, Stamp)> {
        let root = Path::new("");
        self.publish_copy(
            &Source::Bytes(name, data),
            root,
            &self.directory(root)?,
            None,
            None,
            guard,
        )
    }

    /// Publish generated Markdown through the same private staging directory
    /// and exclusive rename as an import. Open drafts can still reserve names
    /// even if their files have been moved or deleted outside the app.
    pub(in crate::standalone) fn create_markdown(
        &self,
        parent: &Path,
        title: &str,
        text: String,
        reserved: &HashSet<String>,
    ) -> io::Result<(PathBuf, u64)> {
        self.create_markdown_in(parent, None, title, text, reserved)
    }

    pub(super) fn create_markdown_in(
        &self,
        parent: &Path,
        expected: Option<(u64, u64)>,
        title: &str,
        text: String,
        reserved: &HashSet<String>,
    ) -> io::Result<(PathBuf, u64)> {
        let note = Source::markdown(title, text)?;
        let directory = self.directory(parent)?;
        let identity = directory.metadata()?;
        if expected.is_some_and(|parent| parent != (identity.dev(), identity.ino())) {
            return Err(invalid());
        }
        self.publish_copy(&note, parent, &directory, None, Some(reserved), || Ok(()))
            .map(|(path, stamp)| (path, stamp.inode()))
    }

    fn checked_pdf_path<'a>(&self, source: &'a pdf::Source) -> io::Result<&'a Path> {
        source.validate()?;
        source.path.strip_prefix(&self.path).map_err(|_| invalid())
    }

    /// Check the location shown in a reading note preview without creating it.
    /// Remember even the absence of a companion until confirmation.
    pub(in crate::standalone) fn pdf_note_directory(
        &self,
        source: &pdf::Source,
    ) -> io::Result<(PathBuf, Option<(u64, u64)>)> {
        let parent = companion(self.checked_pdf_path(source)?);
        let identity = match self.directory_identity(&parent) {
            Ok(id) => Some(id),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        Ok((parent, identity))
    }

    pub(in crate::standalone) fn create_pdf_markdown(
        &self,
        source: &pdf::Source,
        previous: Option<(u64, u64)>,
        title: &str,
        text: String,
        reserved: &HashSet<String>,
    ) -> io::Result<(PathBuf, u64)> {
        let note = Source::markdown(title, text)?;
        let row = Item {
            path: self.checked_pdf_path(source)?.into(),
            kind: Kind::Pdf,
            inode: Some(source.stamp.inode()),
            notes_inode: previous.map(|(_, inode)| inode),
        };
        self.with_companion(&row, |target, pdf| {
            let Destination::Into { parent, inode } = target else {
                return Err(invalid());
            };
            let dir = self.directory(&parent)?;
            let meta = dir.metadata()?;
            if inode != Some(meta.ino())
                || previous.is_some_and(|id| id != (meta.dev(), meta.ino()))
            {
                return Err(invalid());
            }
            // An in-place PDF rewrite preserves its inode. Check the full stamp
            // after staging, immediately before each exclusive rename attempt.
            self.publish_copy(&note, &parent, &dir, Some(&pdf), Some(reserved), || {
                source.validate()
            })
            .map(|(path, stamp)| (path, stamp.inode()))
        })
    }

    pub(in crate::standalone::explorer) fn copy(
        &self,
        input: Transfer,
        target: Destination,
    ) -> io::Result<Copied> {
        let sources = input.sources();
        if let Destination::Attach(pdf) = target {
            if sources.is_empty() || !sources.iter().all(Source::is_note) {
                return Err(io::Error::other(
                    "Only Markdown notes can be attached to a PDF.",
                ));
            }
            return self.with_companion(&pdf, |target, guard| {
                self.copy_sources(sources, target, Some(guard))
            });
        }
        self.copy_sources(sources, target, None)
    }

    fn copy_sources(
        &self,
        sources: Vec<Source>,
        target: Destination,
        pdf: Option<Part>,
    ) -> io::Result<Copied> {
        let Destination::Into { parent, inode } = target else {
            return Err(invalid());
        };
        let destination = self.directory(&parent)?;
        let identity = destination.metadata()?;
        if inode.is_some_and(|id| id != identity.ino()) {
            return Err(invalid());
        }
        let mut copied = Copied::default();
        for source in sources {
            let name = source.name();
            if name == ".DS_Store" {
                continue;
            }
            let result = self.copy_one(&source, &parent, &destination, pdf.as_ref());
            match result {
                Ok(path) => copied.paths.push(path),
                Err(e) => copied
                    .errors
                    .push(format!("{} — {e}", name.to_string_lossy())),
            }
        }
        if copied.paths.is_empty() && !copied.errors.is_empty() {
            return Err(io::Error::other(copied.errors.join("\n")));
        }
        Ok(copied)
    }

    fn copy_one(
        &self,
        source: &Source,
        parent: &Path,
        destination: &File,
        pdf: Option<&Part>,
    ) -> io::Result<PathBuf> {
        self.publish_copy(source, parent, destination, pdf, None, || Ok(()))
            .map(|(path, _)| path)
    }

    fn publish_copy(
        &self,
        source: &Source,
        parent: &Path,
        destination: &File,
        pdf: Option<&Part>,
        reserved: Option<&HashSet<String>>,
        guard: impl Fn() -> io::Result<()>,
    ) -> io::Result<(PathBuf, Stamp)> {
        let name = source.name();
        validate_name(&name)?;
        let absolute = self.path.join(parent);
        let from = match source {
            Source::Internal(item) => {
                let part = self.source(item)?.main;
                let dir = part.validate(self)?;
                Some((dir, self.path.join(part.path), Some(part.id.inode)))
            }
            Source::External(path) => {
                if !path.is_absolute()
                    || path
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(io::Error::other("Select a file by its full path."));
                }
                let base = path.parent().ok_or_else(invalid)?;
                let dir = if let Ok(relative) = base.strip_prefix(&self.path) {
                    self.directory(relative)?
                } else {
                    File::from(rustix::fs::open(
                        base.canonicalize()?,
                        READ | OFlags::DIRECTORY,
                        Mode::empty(),
                    )?)
                };
                Some((dir, base.canonicalize()?.join(&name), None))
            }
            Source::Bytes(..) => None,
        };
        let mut directory = false;
        if let Some((dir, path, _)) = &from {
            let stat = statat(dir, &name, AtFlags::SYMLINK_NOFOLLOW)?;
            directory = FileType::from_raw_mode(stat.st_mode) == FileType::Directory;
            if directory {
                if name.as_encoded_bytes().starts_with(b".") || pdf.is_some() {
                    return Err(invalid());
                }
                if absolute.canonicalize()?.starts_with(path.canonicalize()?) {
                    return Err(io::Error::other("A folder can’t be copied into itself."));
                }
            }
        }
        let stage = Stage::create(destination)?;
        if let Some((dir, _, expected)) = from {
            copy_entry(
                &dir,
                &name,
                &stage.dir,
                expected,
                &stage.dir.metadata()?,
                CopyMode::Import,
            )?;
        } else if let Source::Bytes(_, data) = source {
            let mut file = output(&stage.dir, &name)?;
            file.write_all(data)?;
            file.sync_all()?;
        }
        // Identify the newly written file before publication. A racing
        // replacement must not receive the new note's open or rename action.
        let staged = Stamp::from_stat(&statat(&stage.dir, &name, AtFlags::SYMLINK_NOFOLLOW)?);
        let mut index = 0;
        loop {
            let file = if index > 0
                && reserved.is_some()
                && let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".knap.md"))
            {
                // A numbered template must still be discoverable as a template.
                OsString::from(format!("{stem} {}.knap.md", index + 1))
            } else {
                numbered(&name, index)
            };
            index += 1;
            if reserved.is_some_and(|open| open.contains(&file.to_string_lossy().to_lowercase())) {
                continue;
            }
            let path = parent.join(&file);
            if directory && self.paired(&path) {
                continue;
            }
            if !directory && Kind::file(&path) == Kind::Pdf {
                let notes = companion(&path);
                match statat(
                    destination,
                    notes.file_name().unwrap(),
                    AtFlags::SYMLINK_NOFOLLOW,
                ) {
                    Ok(_) => continue,
                    Err(rustix::io::Errno::NOENT) => (),
                    Err(e) => return Err(e.into()),
                }
            }
            if !same_file(
                &destination.metadata()?,
                &self.directory(parent)?.metadata()?,
            ) {
                return Err(invalid());
            }
            if let Some(pdf) = pdf {
                pdf.validate(self)?;
            }
            guard()?;
            match renameat_with(
                &stage.dir,
                &name,
                destination,
                &file,
                RenameFlags::NOREPLACE,
            ) {
                Ok(()) => return Ok((path, staged)),
                Err(rustix::io::Errno::EXIST | rustix::io::Errno::NOTEMPTY) => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
}
