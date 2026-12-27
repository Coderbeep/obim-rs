//! PDF resources. A PDF never supplies a text save path. Tabs
//! persist the view, while a worker owns the native objects and page data.
mod annotations;
mod engine;
#[cfg(any(test, feature = "markdown-check"))]
pub(super) mod fixture;
mod geometry;
mod layout;
mod password;
mod reader;
mod search;
#[cfg(feature = "markdown-check")]
pub(super) use reader::check;
#[cfg(test)]
mod tests;
pub(super) use reader::{Action, CommentDraft, CommentTarget, Excerpt, Host, RecoveredComment};
mod text;
mod worker;

use super::{disk::Stamp, explorer::Folder};
use std::{
    fs,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub(super) use layout::Position;
#[cfg(all(test, feature = "markdown-check"))]
pub(super) use layout::SidePanel;

// Command-1 is also the global Heading 1 shortcut. A scoped action keeps
// the Format menu independent from the reader's actual-size command.
gpui::actions!(obim_pdf, [ActualSize]);

pub(super) const MAX_BYTES: u64 = 256 * 1024 * 1024;

/// Render a generated first page without publishing a temporary PDF.
pub(super) fn preview_page(bytes: &[u8], width: u32) -> io::Result<image::RgbaImage> {
    let page = engine::Book::from_bytes(bytes.to_vec(), None)?.render(0, width)?;
    image::RgbaImage::from_raw(page.width, page.height, page.pixels)
        .ok_or_else(|| io::Error::other("Invalid preview size."))
}

pub(super) fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

#[derive(Clone)]
pub(super) struct File {
    pub source: Source,
    pub position: Position,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct Source {
    pub path: PathBuf,
    pub parent: (u64, u64),
    pub stamp: Stamp,
    size: u64,
    // Assigned only to an unlocked reader's worker and bitmap cache keys.
    // Files, previews, other views and saved sessions never inherit it.
    #[serde(skip)]
    access: Option<uuid::Uuid>,
}

fn invalid() -> io::Error {
    io::Error::other("The PDF or its original folder changed. Reopen it from Files.")
}

fn check_header(bytes: &[u8]) -> io::Result<()> {
    if !bytes[..bytes.len().min(1024)]
        .windows(5)
        .any(|s| s == b"%PDF-")
    {
        return Err(io::Error::other("This file is missing its PDF header."));
    }
    Ok(())
}

impl Source {
    // Restore parked tabs with a small, bounded probe. Opening a workspace
    // must not pull every PDF into memory, or hand a path to a native parser.
    pub fn probe(path: PathBuf, mut file: fs::File) -> io::Result<Self> {
        let meta = file.metadata()?;
        if !is_pdf(&path) || !meta.is_file() {
            return Err(invalid());
        }
        if meta.len() > MAX_BYTES {
            return Err(io::Error::other(
                "This PDF exceeds the 256 MiB reader limit.",
            ));
        }
        let parent = fs::symlink_metadata(path.parent().ok_or_else(invalid)?)?;
        let source = Self {
            path,
            parent: (parent.dev(), parent.ino()),
            stamp: Stamp::of(&meta),
            size: meta.len(),
            access: None,
        };
        let mut bytes = [0; 1024];
        let n = bytes.len().min(source.size as usize);
        file.read_exact(&mut bytes[..n])?;
        check_header(&bytes[..n])?;
        source.validate()?;
        Ok(source)
    }

    fn matches_file(&self, file: &Source) -> bool {
        self.path == file.path
            && self.stamp == file.stamp
            && self.parent == file.parent
            && self.size == file.size
    }

    pub(in crate::standalone) fn validate(&self) -> io::Result<()> {
        let parent = fs::symlink_metadata(self.path.parent().ok_or_else(invalid)?)?;
        if !parent.is_dir()
            || (parent.dev(), parent.ino()) != self.parent
            || self.path.canonicalize()? != self.path
            || Stamp::current(&self.path) != Some(self.stamp)
        {
            return Err(invalid());
        }
        Ok(())
    }

    fn reopen(&self) -> io::Result<fs::File> {
        let dir = self.path.parent().ok_or_else(invalid)?;
        let folder = Folder::open(dir)?;
        if folder.path != dir || folder.directory_identity(Path::new(""))? != self.parent {
            return Err(invalid());
        }
        let file = folder.regular(Path::new(self.path.file_name().ok_or_else(invalid)?))?;
        folder.check()?;
        Ok(file)
    }

    fn refresh(&self) -> io::Result<Self> {
        if self.validate().is_ok() {
            return Ok(self.clone());
        }
        let file = self.reopen()?;
        let new = Self::probe(self.path.clone(), file)?;
        if new.parent != self.parent {
            return Err(invalid());
        }
        Ok(new)
    }

    fn replace(&self, previous: &[u8], content: &[u8]) -> io::Result<Self> {
        self.validate()?;
        let dir = self.path.parent().ok_or_else(invalid)?;
        let folder = Folder::open(dir)?;
        if folder.path != dir || folder.directory_identity(Path::new(""))? != self.parent {
            return Err(invalid());
        }
        let name = self.path.file_name().ok_or_else(invalid)?;
        folder.publish_pdf(name, self.stamp, previous, content, || self.validate())?;
        let new = self.refresh()?;
        if new.read()? != content {
            return Err(invalid());
        }
        Ok(new)
    }

    pub(in crate::standalone) fn read(&self) -> io::Result<Vec<u8>> {
        let mut file = self.reopen()?;
        if Stamp::of(&file.metadata()?) != self.stamp {
            return Err(invalid());
        }
        let mut bytes = vec![0; self.size as usize];
        file.read_exact(&mut bytes)?;
        self.validate()?;
        check_header(&bytes)?;
        Ok(bytes)
    }
}

impl File {
    pub fn relocate(&mut self, path: PathBuf) -> io::Result<()> {
        // The inode can survive an in-place rewrite during the move.
        // Reapply the same header and size bounds as a fresh open.
        let dir = path.parent().ok_or_else(invalid)?;
        let folder = Folder::open(dir)?;
        if folder.path != dir {
            return Err(invalid());
        }
        let file = folder.regular(Path::new(path.file_name().ok_or_else(invalid)?))?;
        if !self.source.stamp.same_file(&file.metadata()?) {
            return Err(invalid());
        }
        let new = Source::probe(path, file)?;
        folder.check()?;
        self.source = new;
        Ok(())
    }
}

impl super::AppView {
    pub(super) fn open_reference_beside_draft(
        &mut self,
        next: &super::Next,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        use super::{Document, LocalTarget, Next, OpenAt};
        let reference_file =
            |path: &Path| is_pdf(path) || super::media::preview_kind(path, 0).is_some();
        let (path, inode, reference) = match next {
            Next::Browse {
                path,
                reveal,
                inode,
                ..
            } if reference_file(path) => {
                self.open_another_tab(path.clone(), *reveal, *inode, w, cx);
                return true;
            }
            Next::Open(path) if reference_file(path) => (path.as_path(), None, None),
            Next::Link(request) => {
                let reference = match &request.target {
                    LocalTarget::Pdf { reference } => reference.clone(),
                    LocalTarget::Document { .. } if reference_file(&request.path) => None,
                    _ => return false,
                };
                let Some(path) = request.checked_path() else {
                    Self::error(
                        "Couldn’t open the file",
                        "The linked file is no longer available.",
                        w,
                        cx,
                    );
                    return true;
                };
                (path, Some(request.inode()), reference)
            }
            _ => return false,
        };
        let target = Some(reference.map_or(OpenAt::NewTab(None), OpenAt::NewPdfTab));
        if let Some(relative) = self.explorer.linked_note(path) {
            self.read_note(relative, true, target, inode, w, cx);
        } else {
            match Document::load(path, false) {
                Ok(doc) => self.present(doc, target, true, w, cx),
                Err(error) => Self::error("Couldn’t open file", &error.to_string(), w, cx),
            }
        }
        true
    }
}
