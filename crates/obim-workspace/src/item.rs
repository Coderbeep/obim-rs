//! Shared explorer and search catalog identities.
use crate::Kind;
use std::{ffi::OsStr, io, path::Path, sync::Arc};

/// A live draft may contain workspace PDF passages before its first Save.
/// It never participates in a filesystem lookup or publication by filename.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum NoteKey {
    File(Arc<Path>),
    Draft(uuid::Uuid),
}

/// A root-relative catalog entry. Optional file identities are opaque host
/// tokens. A catalog entry alone never authorizes reading or moving a file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Item {
    /// Real path relative to the admitted folder. For a grouped PDF this is
    /// the companion directory, so its children keep their physical paths.
    pub path: Arc<Path>,
    pub kind: Kind,
    /// Captured by the host, used to reject a row that was replaced after display.
    pub inode: Option<u64>,
    /// Also capture an empty companion. It is hidden in the tree but follows
    /// its PDF during a move or Trash operation.
    pub notes_inode: Option<u64>,
}

impl Item {
    /// A regular file. Grouped PDF companions and directories are supplied
    /// explicitly by hosts that also support moving entries.
    pub fn file(path: impl Into<Arc<Path>>, inode: Option<u64>) -> Self {
        let path = path.into();
        Self {
            kind: Kind::file(&path),
            path,
            inode,
            notes_inode: None,
        }
    }

    /// Archive, Audio, Image, Note, Other, PDF, Text, Video. Real folders
    /// always lead and PDFs with notes stay first within their file type.
    pub fn sort_group(&self, descending: bool) -> (u8, bool) {
        let group = match self.kind {
            Kind::Archive => 0,
            Kind::Image => 2,
            Kind::Note | Kind::Canvas => 3,
            Kind::Pdf | Kind::PdfNotes => 5,
            Kind::Folder => unreachable!("folders are a separate group"),
            Kind::Other => match self
                .path
                .extension()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_encoded_bytes()
            {
                b"aac" | b"aiff" | b"flac" | b"m4a" | b"mp3" | b"oga" | b"ogg" | b"opus"
                | b"wav" => 1,
                b"heic" | b"heif" | b"psd" | b"tif" | b"tiff" => 2,
                b"mdown" | b"mdx" | b"mkdn" => 3,
                _ if obim_core::file_type::FileType::of(&self.path).plain() => 6,
                b"avi" | b"m4v" | b"mkv" | b"mov" | b"mp4" | b"mpeg" | b"mpg" | b"ogv"
                | b"webm" => 7,
                _ => 4,
            },
        };
        (
            if descending { 7 - group } else { group },
            self.kind == Kind::Pdf,
        )
    }

    pub fn edit_name(&self) -> io::Result<&str> {
        self.kind.edit_name(self.name())
    }

    pub fn renamed(&self, value: &str) -> io::Result<String> {
        self.kind.renamed(self.name(), value)
    }

    pub fn physical(&self) -> Arc<Path> {
        if self.kind == Kind::PdfNotes {
            self.path.with_extension("").into()
        } else {
            self.path.clone()
        }
    }

    /// The displayed basename of a non-root catalog entry.
    pub fn name(&self) -> &OsStr {
        if self.kind == Kind::PdfNotes {
            self.path.file_stem().unwrap_or_default()
        } else {
            self.path.file_name().unwrap_or_default()
        }
    }

    pub fn label(&self) -> String {
        if self.kind == Kind::Note {
            self.path.file_stem().unwrap_or_default()
        } else {
            self.name()
        }
        .to_string_lossy()
        .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_labels_distinguish_notes_and_grouped_pdfs() {
        let note = Item::file(Path::new("Course/Lecture.1.md"), Some(12));
        assert_eq!(note.label(), "Lecture.1");
        assert_eq!(note.inode, Some(12));
        let pdf = Item {
            path: Path::new("Course/Lecture.1.pdf.notes").into(),
            kind: Kind::PdfNotes,
            inode: Some(13),
            notes_inode: Some(14),
        };
        assert_eq!(pdf.label(), "Lecture.1.pdf");
        assert_eq!(pdf.physical().as_ref(), Path::new("Course/Lecture.1.pdf"));
        assert_ne!(
            NoteKey::File(Path::new("Untitled.md").into()),
            NoteKey::Draft(uuid::Uuid::nil())
        );
    }
}
