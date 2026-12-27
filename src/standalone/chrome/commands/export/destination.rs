//! macOS's save panel confers overwrite consent for the exact path only.
//! Recheck the selected destination after rendering and before publishing.
use super::*;
use rustix::fs::{Mode, OFlags};
use std::{
    io::{Seek, Write},
    os::unix::fs::MetadataExt,
};

pub(super) struct Destination {
    folder: explorer::Folder,
    path: PathBuf,
    existing: Option<pdf::Source>,
}

impl Destination {
    pub fn new(mut path: PathBuf, open: &[PathBuf]) -> io::Result<Self> {
        let explicit = pdf::is_pdf(&path);
        if !explicit {
            path.as_mut_os_string().push(".pdf");
        }
        let folder = explorer::Folder::open(
            path.parent()
                .ok_or_else(|| io::Error::other("Missing folder."))?,
        )?;
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::other("Missing PDF name."))?;
        let path = folder.path.join(name);
        if open.contains(&path) {
            return Err(io::Error::other(
                "That file is open in another tab. Choose a different name.",
            ));
        }
        let existing = match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
            Ok(meta) => {
                // Appending .pdf can select a name which the save panel never
                // presented for replacement. Never overwrite it implicitly.
                if !explicit
                    || !meta.is_file()
                    || meta.nlink() != 1
                    || meta.permissions().readonly()
                {
                    return Err(io::Error::other("Choose a different PDF name."));
                }
                let previous = pdf::Source::probe(path.clone(), folder.regular(Path::new(name))?)?;
                // Mode bits alone do not account for access control lists.
                // Require effective write access to this same revision.
                let access = fs::File::from(rustix::fs::open(
                    &path,
                    OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
                    Mode::empty(),
                )?);
                if previous.stamp != disk::Stamp::of(&meta)
                    || previous.stamp != disk::Stamp::of(&access.metadata()?)
                {
                    return Err(io::Error::other(
                        "The destination changed. Export it again.",
                    ));
                }
                Some(previous)
            }
        };
        Ok(Self {
            folder,
            path,
            existing,
        })
    }

    pub fn write(self, data: &[u8]) -> io::Result<pdf::Source> {
        if data.len() as u64 > pdf::MAX_BYTES {
            return Err(io::Error::other(
                "This PDF exceeds the 256 MiB reader limit.",
            ));
        }
        if !data.starts_with(b"%PDF-") || !data.trim_ascii_end().ends_with(b"%%EOF") {
            return Err(io::Error::other("Couldn’t create the PDF."));
        }
        self.folder.check()?;
        let handle = if let Some(previous) = self.existing {
            let name = self.path.file_name().unwrap();
            self.folder
                .replace_export_pdf(name, previous.stamp, &previous.read()?, data)?;
            self.folder.regular(Path::new(name))?
        } else {
            let mut file = tempfile::NamedTempFile::new_in(&self.folder.path)?;
            file.write_all(data)?;
            file.as_file().sync_all()?;
            file.rewind()?;
            self.folder.check()?;
            file.persist_noclobber(&self.path).map_err(|e| e.error)?
        };
        self.folder.check()?;
        let saved = pdf::Source::probe(self.path, handle)?;
        if saved.read()? != data {
            return Err(io::Error::other(
                "The PDF changed after export. Check the destination.",
            ));
        }
        Ok(saved)
    }
}
