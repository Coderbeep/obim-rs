//! Incoming Markdown links. No graph or complete sources survive a scan.
use crate::{
    Index, Kind, MAX_NOTE, NoteKey, ReferenceTarget, Source, Sources, references::excerpt,
    trigrams::Probe,
};
use obim_core::{
    file_type::is_template,
    markdown::{PdfReference, web_link},
};
use obim_workspace::links::{self, FolderMatch};
use std::{
    fmt, io,
    ops::Range,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Rebuild a complete name resolver on activation. A file that appeared
/// just before a watcher notification can make a short name ambiguous.
pub fn fresh_links(folder: &impl Source, cancelled: impl Fn() -> bool) -> io::Result<links::Index> {
    let mut names = links::Index::default();
    folder.walk_names(|item| {
        if item.kind != Kind::Folder && item.path.to_str().is_some() {
            names.insert(item.path);
        }
        !cancelled()
    })?;
    if cancelled() || !folder.is_current() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    Ok(names)
}

// Keep the storage type out of published rows. Recheck both the selected
// target and the current set of alternate destinations before navigation.
trait VerifyTarget: Send + Sync {
    fn verify(&self, target: &Target) -> Option<links::Index>;
}

impl<S: Source + Send + Sync> VerifyTarget for S {
    fn verify(&self, target: &Target) -> Option<links::Index> {
        if self.file_id(&target.path) != target.inode {
            return None;
        }
        fresh_links(self, || target.generation.load(Ordering::Relaxed)).ok()
    }
}

struct Target {
    folder: Arc<dyn VerifyTarget>,
    path: Arc<Path>,
    inode: Option<u64>,
    generation: Arc<AtomicBool>,
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.path.fmt(f)
    }
}

impl Target {
    fn matches(&self, lookup: &links::Index, source: &Path, link: &links::Mention<'_>) -> bool {
        let destination = link.destination;
        if destination.contains(':')
            || (!link.wiki && web_link(destination).is_some())
            || PdfReference::is_reference(destination)
        {
            return false;
        }
        // An anchor belongs to the file, even if its heading was renamed.
        // Empty and same-note fragments cannot be incoming references.
        let name = destination.split_once('#').map_or(destination, |(p, _)| p);
        matches!(
            lookup.lookup(source, name, link.wiki, false),
            FolderMatch::Found(path) if Path::new(path) == self.path.as_ref()
        )
    }

    fn probe(&self) -> Probe {
        // A path may be omitted and spaces can cross a line break. Use only a
        // contiguous ASCII word of the stem. An empty probe admits every note,
        // preserving Unicode case and normalization behavior in the resolver.
        let stem = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let word = stem
            .split(|c: char| !c.is_ascii_alphanumeric())
            .max_by_key(|s| s.len())
            .unwrap_or("");
        Probe::new(if stem.is_ascii() { word } else { "" })
    }
}

#[derive(Clone, Debug)]
pub struct Backlink {
    pub note: Arc<Path>,
    pub excerpt: String,
    pub heading: String,
    pub line: usize,
    pub inode: Option<u64>,
    pub offset: usize,
    target: Arc<Target>,
    label: Arc<str>,
    destination: Arc<str>,
}

impl Backlink {
    pub fn current(&self) -> bool {
        !self.target.generation.load(Ordering::Relaxed)
    }

    /// Re-read names only on explicit activation, on the worker. A newly
    /// ambiguous stem can arrive before the watcher retires this generation.
    /// Keep a relocated occurrence only when the context is unique.
    pub fn resolve(&self, source: &str) -> Option<Range<usize>> {
        if !self.current() || source.len() as u64 > MAX_NOTE {
            return None;
        }
        let lookup = self.target.folder.verify(&self.target)?;
        let text = source.strip_prefix('\u{feff}').unwrap_or(source);
        let prefix = source.len() - text.len();
        let mut candidate = None;
        let mut ambiguous = false;
        links::rendered_links(text, |link| {
            if !self.current() {
                return false;
            }
            if link.heading != self.heading
                || link.label != self.label.as_ref()
                || link.destination != self.destination.as_ref()
                || !self.target.matches(&lookup, &self.note, &link)
                || mention_excerpt(text, &link) != self.excerpt
            {
                return true;
            }
            let start = prefix + link.range.start;
            let exact = start == self.offset;
            ambiguous = !exact && candidate.is_some();
            candidate = Some(start..prefix + link.range.end);
            !exact
        });
        if ambiguous || !self.current() {
            None
        } else {
            candidate
        }
    }
}

fn mention_excerpt(text: &str, link: &links::Mention<'_>) -> String {
    let label = if link.label.is_empty() {
        link.destination
    } else {
        link.label
    };
    excerpt(&text[..link.range.start], label, &text[link.range.end..]).replace(['\r', '\n'], " ")
}

#[derive(Default)]
pub struct BacklinkScan {
    pub rows: Vec<Backlink>,
    pub incomplete: bool,
    bytes: usize,
    /// Number of exact saved-note reads attempted during this scan.
    pub reads: usize,
}

impl BacklinkScan {
    fn push(&mut self, row: Backlink) -> bool {
        const BUDGET: usize = 8 * 1024 * 1024;
        let cost = std::mem::size_of::<Backlink>()
            + row.excerpt.len()
            + row.label.len()
            + row.heading.len()
            + row.destination.len()
            + 128;
        if self.bytes.saturating_add(cost) > BUDGET {
            self.incomplete = true;
            return false;
        }
        self.bytes += cost;
        self.rows.push(row);
        true
    }
}

impl Sources<Backlink> {
    /// Resolve incoming links using one complete catalog. A partial walk
    /// cannot establish the uniqueness of a short wiki link.
    pub fn backlinks<S: Source + Send + Sync + 'static>(
        &self,
        folder: Arc<S>,
        catalog: &Index<S::Version>,
    ) -> Option<BacklinkScan> {
        let ReferenceTarget::Note(path) = &self.target else {
            return None;
        };
        if self.cancelled() || !folder.is_current() || !catalog.belongs_to(&*folder) {
            return None;
        }
        let lookup = catalog.links(|| self.cancelled())?;
        let path = path.clone();
        let at = catalog.items.binary_search_by(|i| i.path.cmp(&path)).ok()?;
        let target = Arc::new(Target {
            path,
            folder: folder.clone(),
            inode: catalog.items[at].inode,
            generation: self.generation.clone(),
        });
        let probe = target.probe();
        let mut out = BacklinkScan::default();
        // A bad file must not suppress valid matches farther down the
        // catalog. Only a full projection budget stops the scan early.
        let mut skipped = false;
        let changed = self.reuse(
            |row| NoteKey::File(row.note.clone()),
            |row| out.push(row.clone()),
        );
        for item in catalog.items.iter() {
            if self.cancelled() {
                return None;
            }
            if out.incomplete {
                break;
            }
            if item.kind != Kind::Note || item.path == target.path || is_template(&item.path) {
                continue;
            }
            let key = NoteKey::File(item.path.clone());
            if changed.as_ref().is_some_and(|paths| !paths.contains(&key)) {
                continue;
            }
            // A live draft wins even when the saved copy has no links,
            // or when deleting the last link leaves an empty draft.
            let source = if let Some(draft) = self.drafts.get(&key) {
                let Some(draft) = draft.verified(&*folder, &item.path) else {
                    skipped = true;
                    continue;
                };
                if draft.len_bytes() as u64 > MAX_NOTE {
                    skipped = true;
                    continue;
                }
                draft.text().to_string()
            } else {
                if let Some(notes) = &catalog.notes {
                    match notes.link_candidate(&item.path, &probe) {
                        Some(true) => {}
                        Some(false) => continue,
                        None => {
                            skipped = true;
                            continue;
                        }
                    }
                }
                out.reads += 1;
                let Some(text) = folder
                    .read_note(&item.path, item.inode)
                    .filter(|text| crate::valid_text(text))
                else {
                    skipped = true;
                    continue;
                };
                text
            };
            let text = source.strip_prefix('\u{feff}').unwrap_or(&source);
            let prefix = source.len() - text.len();
            links::rendered_links(text, |link| {
                if self.cancelled() {
                    return false;
                }
                if !target.matches(&lookup, &item.path, &link) {
                    return true;
                }
                out.push(Backlink {
                    note: item.path.clone(),
                    excerpt: mention_excerpt(text, &link),
                    heading: link.heading.to_owned(),
                    line: link.line,
                    inode: item.inode,
                    offset: prefix + link.range.start,
                    target: target.clone(),
                    label: link.label.into(),
                    destination: link.destination.into(),
                })
            });
        }
        if self.cancelled() || !folder.is_current() {
            return None;
        }
        out.incomplete |= skipped;
        out.rows
            .sort_unstable_by(|a, b| a.note.cmp(&b.note).then(a.offset.cmp(&b.offset)));
        Some(out)
    }
}
