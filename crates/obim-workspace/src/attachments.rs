//! One note's in-memory attachments. The host validates image formats before
//! staging and owns all directory checks, file reads and publication.
use obim_core::Snapshot;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    sync::Arc,
};

pub const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;
pub const MAX_FILES: usize = 32;
pub const MAX_BATCH: usize = 64 * 1024 * 1024;
const MAX_STAGED: usize = 128 * 1024 * 1024;
const MAX_STAGED_FILES: usize = 512;

fn suffix(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))[..24].to_owned()
}

fn invalid() -> io::Error {
    io::Error::other("Invalid or oversized attachment.")
}

fn batch_limit() -> io::Error {
    io::Error::other("Import up to 32 files and 64 MiB per batch.")
}

/// An immutable import. Only generated, note-relative names can be staged.
pub struct Attachment {
    path: String,
    bytes: Arc<[u8]>,
    link: String,
}

impl Attachment {
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn link(&self) -> &str {
        &self.link
    }

    /// The caller has decoded this image and chosen its canonical extension.
    /// Image previews and platform-specific conversions stay in the host.
    pub fn image(ext: &str, data: Vec<u8>) -> io::Result<Self> {
        if data.is_empty()
            || data.len() > MAX_IMAGE_BYTES
            || !matches!(ext, "png" | "jpg" | "gif" | "webp" | "avif" | "bmp" | "ico")
        {
            return Err(invalid());
        }
        let path = format!("attachments/pasted-image-{}.{ext}", suffix(&data));
        Ok(Self {
            link: format!("![]({path})"),
            path,
            bytes: data.into(),
        })
    }

    /// An explicitly dropped document uses a readable, content-qualified name.
    pub fn file(path: &Path, bytes: Vec<u8>) -> io::Result<Self> {
        if bytes.len() > MAX_BATCH {
            return Err(batch_limit());
        }
        let label = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|s| !s.contains(char::is_control))
            .ok_or_else(|| io::Error::other("Choose a file with a single-line UTF-8 name."))?;
        // Retain a readable basename and keep the path literal in Markdown and
        // tables. The content suffix separates different files with the same name.
        let stem: String = label
            .chars()
            .take(40)
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, '-' | '_') {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .filter(|s| {
                !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_alphanumeric())
            })
            .map_or_else(String::new, |s| format!(".{s}"));
        let path = format!("attachments/{stem}-{}{ext}", suffix(&bytes));
        // Explicitly note-relative even if another PDF with this name exists
        // under the workspace root.
        let link = crate::links::file_link(label, &format!("./{path}"), false);
        Ok(Self {
            path,
            bytes: bytes.into(),
            link,
        })
    }
}

/// Immutable attachment bytes can be shared by independent views and a
/// background checkpoint without copying the images or the rendering cache.
#[derive(Clone, Default)]
pub struct StagedAttachments(BTreeMap<String, Arc<[u8]>>);

impl StagedAttachments {
    pub fn share(&self, name: &str) -> Option<Arc<[u8]>> {
        self.0.get(name).cloned()
    }
    pub fn paths(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// Insert a batch atomically. Repeated imports share storage while every
    /// requested link retains its place in the returned Markdown.
    pub fn insert<'a>(
        &mut self,
        files: impl IntoIterator<Item = &'a Attachment>,
    ) -> io::Result<String> {
        let mut added = BTreeMap::new();
        let mut links = Vec::new();
        let mut total = 0;
        for Attachment { path, bytes, link } in files {
            total += bytes.len();
            if total > MAX_BATCH || links.len() >= MAX_FILES {
                return Err(batch_limit());
            }
            if let Some(previous) = self.0.get(path).or_else(|| added.get(path)) {
                if previous != bytes {
                    return Err(io::Error::other("Conflicting attachment contents."));
                }
            } else {
                added.insert(path.clone(), bytes.clone());
            }
            links.push(link.as_str());
        }
        if self.0.len() + added.len() > MAX_STAGED_FILES
            || self
                .0
                .values()
                .chain(added.values())
                .map(|b| b.len())
                .sum::<usize>()
                > MAX_STAGED
        {
            return Err(io::Error::other(
                "Attachment limit reached. Save and reopen this note before adding more files.",
            ));
        }
        self.0.append(&mut added);
        Ok(links.join("\n"))
    }

    /// Validate restored entries against the same content-based names that
    /// paste and drop create. A checkpoint cannot supply arbitrary paths.
    pub fn recover(entries: Vec<(String, Arc<[u8]>)>) -> io::Result<Self> {
        if entries.len() > MAX_STAGED_FILES
            || entries.iter().map(|(_, b)| b.len()).sum::<usize>() > MAX_STAGED
        {
            return Err(invalid());
        }
        let mut batch = BTreeMap::new();
        for (path, data) in entries {
            let name = path.strip_prefix("attachments/").ok_or_else(invalid)?;
            let base = match name.rsplit_once('.') {
                None => name,
                Some((base, ext))
                    if !ext.is_empty()
                        && ext.len() <= 20
                        && ext.bytes().all(|c| c.is_ascii_alphanumeric()) =>
                {
                    base
                }
                _ => return Err(invalid()),
            };
            let (stem, hash) = base.rsplit_once('-').ok_or_else(invalid)?;
            if stem.is_empty()
                || stem.chars().count() > 40
                || !stem
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                || data.len() > MAX_BATCH
                || hash != suffix(&data)
                || batch.insert(path, data).is_some()
            {
                return Err(invalid());
            }
        }
        Ok(Self(batch))
    }

    /// Return the entries to persist for this exact revision, in name order.
    /// Keep the rest staged so undo and redo can reintroduce a link.
    pub fn referenced(&self, snapshot: &Snapshot) -> Vec<(String, Arc<[u8]>)> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let source = snapshot.text().to_string();
        // Generated filenames contain only alphanumerics, dots, dashes and
        // underscores. Match whole names in one pass so a surviving .pdfx
        // cannot cause a removed .pdf (or extensionless file) to be saved.
        let mut referenced = BTreeSet::new();
        for (start, prefix) in source.match_indices("attachments/") {
            let tail = &source[start + prefix.len()..];
            let name = tail
                .split(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | '-' | '_'))
                .next()
                .unwrap_or_default();
            let path = &source[start..start + prefix.len() + name.len()];
            if self.0.contains_key(path) {
                referenced.insert(path);
            }
        }
        referenced
            .into_iter()
            .map(|path| (path.to_owned(), self.0[path].clone()))
            .collect()
    }
}
