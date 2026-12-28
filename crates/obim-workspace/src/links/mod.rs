//! In-memory link lookup, rendered mentions and move planning. Supply actual
//! root-relative paths, including unchanged files that can shadow a link.
mod extract;
mod format;
mod mentions;
mod moves;
pub use extract::{Passage, SiblingLink};
pub(crate) use format::file_link;
pub use format::{
    FileKind, for_markdown, key, note_stem, relative, workspace_link, workspace_link_to_section,
};
pub use mentions::{
    Mention, PdfMention, may_have_pdf_mentions, pdf_mentions, rendered_links, rendered_resources,
};
pub use moves::{ActiveUpdate, MovePlan, OpenNote, Repair, plan_repair};

use crate::Kind;
use obim_core::markdown::PdfReference;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, PartialEq, Eq)]
pub enum FolderMatch<'a> {
    Found(&'a str),
    Ambiguous(usize),
    Missing,
}

pub fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

fn normalized(base: &Path, path: &str) -> Option<PathBuf> {
    let mut result = base.to_owned();
    for piece in path.split(['/', '\\']) {
        match piece {
            "" | "." => (),
            ".." if !result.pop() => return None,
            ".." => (),
            _ => result.push(piece),
        }
    }
    Some(result)
}

fn relative_to_source(source: &Path, target: &Path) -> PathBuf {
    let from = source.parent().unwrap_or(Path::new(""));
    let common = from
        .iter()
        .zip(target.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let mut result = PathBuf::new();
    for _ in from.iter().skip(common) {
        result.push("..");
    }
    result.extend(target.iter().skip(common));
    result
}

fn decode(name: &str) -> Cow<'_, str> {
    percent_decode_str(name)
        .decode_utf8()
        .unwrap_or(Cow::Borrowed(name))
}

const URI: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'~')
    .remove(b'_')
    .remove(b'/');
fn encode(path: &str) -> String {
    utf8_percent_encode(path, URI).to_string()
}

fn metadata_end(text: &str) -> usize {
    let Some((first, rest)) = text.split_once('\n') else {
        return 0;
    };
    if first.trim_start_matches('\u{feff}').trim_end() != "---" {
        return 0;
    }
    let mut end = text.len() - rest.len();
    for line in rest.split_inclusive('\n') {
        end += line.len();
        if matches!(line.trim_end(), "---" | "...") {
            return end;
        }
    }
    0
}

/// The editor and the move planner use the same pre-edit namespace. Retain
/// actual paths rather than synthesizing spellings from the user's query.
#[derive(Default)]
pub struct Index {
    files: HashSet<Arc<Path>>,
    short: HashMap<String, Vec<Arc<Path>>>,
    full: HashMap<PathBuf, Vec<Arc<Path>>>,
}

struct Named<'a> {
    matches: &'a [Arc<Path>],
    qualified: bool,
    extension: Option<String>,
}

impl Index {
    /// Only root-relative workspace entries are eligible. Duplicate paths
    /// do not make an otherwise unique wiki name ambiguous.
    pub fn insert(&mut self, path: Arc<Path>) -> bool {
        if path.as_os_str().is_empty()
            || !path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            || !self.files.insert(path.clone())
        {
            return false;
        }
        if Kind::file(&path) == Kind::Note {
            self.short
                .entry(stem(&path))
                .or_default()
                .push(path.clone());
            self.full
                .entry(path.with_extension(""))
                .or_default()
                .push(path.clone());
        }
        true
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.files.contains(path)
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.iter().filter_map(|path| path.to_str())
    }

    /// Resolve a source spelling against the admitted workspace. A result
    /// identifies a candidate. The host revalidates it when opening it.
    /// An empty source denotes a draft. Only root PDF references can open
    /// before the draft has its own directory.
    pub fn lookup(&self, source: &Path, name: &str, wiki: bool, image: bool) -> FolderMatch<'_> {
        if name.is_empty()
            || name.len() > 4096
            || source.is_absolute()
            || source.as_os_str().is_empty()
                && (wiki || image || PdfReference::workspace_path(name).is_none())
            || name.contains(['\\', ':'])
            || name.starts_with("//")
            || name.contains(char::is_control)
        {
            return FolderMatch::Missing;
        }
        let path = if wiki && !image {
            match self.wiki(name).map(|named| named.matches) {
                Some([one]) => Some(one.as_ref()),
                Some(many) => return FolderMatch::Ambiguous(many.len()),
                None => None,
            }
        } else {
            let pdf = Kind::file(Path::new(decode(name).as_ref())) == Kind::Pdf;
            self.file(source, name, pdf, image, wiki)
                .map(|(path, _)| path)
        };
        path.and_then(Path::to_str)
            .map_or(FolderMatch::Missing, FolderMatch::Found)
    }

    fn wiki(&self, raw: &str) -> Option<Named<'_>> {
        for name in [Cow::Borrowed(raw), decode(raw)] {
            let path = Path::new(&*name);
            let note = Kind::file(path) == Kind::Note;
            let name = if note {
                path.with_extension("")
            } else {
                path.to_owned()
            };
            let qualified = raw.contains('/') || name.components().count() > 1;
            let found = if qualified {
                self.full.get(&normalized(Path::new(""), name.to_str()?)?)
            } else {
                self.short.get(&name.to_str()?.to_lowercase())
            };
            if let Some(matches) = found {
                let extension = if note {
                    Some(path.extension()?.to_str()?.to_owned())
                } else {
                    None
                };
                return Some(Named {
                    matches,
                    qualified,
                    extension,
                });
            }
        }
        None
    }

    fn wiki_reaches(&self, raw: &str, target: &Path) -> bool {
        matches!(self.wiki(raw).map(|named| named.matches), Some([one]) if one.as_ref() == target)
    }

    /// The boolean indicates a note-relative path. Bare PDF links use the
    /// chosen root. Images prefer a sibling of the current note.
    fn file(
        &self,
        source: &Path,
        name: &str,
        pdf: bool,
        image: bool,
        wiki: bool,
    ) -> Option<(&Path, bool)> {
        if name.is_empty() || name.contains(':') || name.starts_with("//") {
            return None;
        }
        let rooted = name.starts_with('/');
        let explicit = name.starts_with("./") || name.starts_with("../");
        let parent = source.parent().unwrap_or(Path::new(""));
        if pdf {
            let path = if wiki {
                // Source wiki spans contain literal filenames, including
                // percent signs. Their projected URI is already encoded.
                PdfReference::wiki_uri(&format!("{name}#page=1"))?;
                Cow::Borrowed(name)
            } else {
                Cow::Owned(PdfReference::workspace_path(name)?)
            };
            let base = if explicit { parent } else { Path::new("") };
            let path = normalized(base, &path)?;
            return self
                .files
                .get(path.as_path())
                .map(|file| (file.as_ref(), explicit));
        }
        let decoded = decode(name);
        let first = name;
        let second = (decoded != name).then_some(decoded.as_ref());
        for option in std::iter::once(first).chain(second) {
            // Decoding an escaped slash or parent component must not change
            // the folder boundary selected by the literal spelling.
            if option != name
                && (option.matches('/').count() != name.matches('/').count()
                    || option.contains('\\')
                    || name
                        .split('/')
                        .zip(option.split('/'))
                        .any(|(before, after)| before != after && matches!(after, "." | "..")))
            {
                continue;
            }
            let root = normalized(Path::new(""), option);
            let local = normalized(parent, option);
            let candidates = if rooted {
                [(root, false), (None, false), (None, false)]
            } else if explicit {
                [(local, true), (None, false), (None, false)]
            } else if image {
                let attachment = (wiki && !option.contains('/'))
                    .then(|| parent.join("attachments").join(option));
                [(local, true), (attachment, true), (root, false)]
            } else {
                [(root, false), (local, true), (None, false)]
            };
            for (candidate, relative_to_note) in candidates {
                if let Some(path) = candidate
                    && let Some(file) = self.files.get(path.as_path())
                {
                    return Some((file, relative_to_note));
                }
            }
        }
        None
    }
}
