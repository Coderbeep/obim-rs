//! Incoming Markdown links for the visible note. The library stores no link
//! graph or note text. Only a mounted inspector owns the matching excerpts.
use super::{
    AppView, Kind, directory,
    directory::NoteKey,
    index::{MAX_NOTE, read_text},
    references::excerpt,
    trigrams::Probe,
};
use crate::standalone::{explorer::Folder, knap};
use gpui::App;
use obim_native_editor::{
    markdown::PdfReference,
    surface::{FolderMatch, FolderResources},
};
use std::{
    fmt,
    ops::Range,
    os::unix::fs::MetadataExt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(in crate::standalone) use super::references::ReferenceVersion as BacklinkVersion;

struct Target {
    folder: Arc<Folder>,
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
    fn matches(
        &self,
        lookup: &dyn FolderResources,
        source: &Path,
        link: &directory::Mention<'_>,
    ) -> bool {
        let destination = link.destination;
        if destination.contains(':')
            || (!link.wiki && obim_native_editor::surface::web_link(destination).is_some())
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
pub(in crate::standalone) struct Backlink {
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
        let folder = &self.target.folder;
        if folder.file_inode(&self.target.path) != self.target.inode {
            return None;
        }
        let lookup = folder.resource_index(|| !self.current()).ok()?;
        let text = source.strip_prefix('\u{feff}').unwrap_or(source);
        let prefix = source.len() - text.len();
        let mut candidate = None;
        let mut ambiguous = false;
        directory::rendered_links(text, |link| {
            if !self.current() {
                return false;
            }
            if link.heading != self.heading
                || link.label != self.label.as_ref()
                || link.destination != self.destination.as_ref()
                || !self.target.matches(&*lookup, &self.note, &link)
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

fn mention_excerpt(text: &str, link: &directory::Mention<'_>) -> String {
    let label = if link.label.is_empty() {
        link.destination
    } else {
        link.label
    };
    excerpt(&text[..link.range.start], label, &text[link.range.end..]).replace(['\r', '\n'], " ")
}

#[derive(Default)]
pub(in crate::standalone) struct BacklinkScan {
    pub rows: Vec<Backlink>,
    pub incomplete: bool,
    bytes: usize,
    #[cfg(all(test, feature = "markdown-check"))]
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

impl AppView {
    pub(in crate::standalone) fn backlinks(
        &self,
        target: &Path,
        previous: Option<(&BacklinkVersion, &Arc<[Backlink]>)>,
        cx: &App,
    ) -> Option<(
        BacklinkVersion,
        impl Future<Output = Option<BacklinkScan>> + Send + use<>,
    )> {
        let folder = self.explorer.folder.clone()?;
        let path: Arc<Path> = target.strip_prefix(&folder.path).ok()?.into();
        if Kind::file(&path) != Kind::Note {
            return None;
        }
        let parent = self.file.parent_id?;
        let catalog = self.explorer.library.catalog();
        let lookup = self.explorer.library.resource_index(folder.clone());
        let (version, sources) = BacklinkVersion::begin(self, Some(path.clone()), previous, cx);
        Some((version, async move {
            let catalog = catalog.await?;
            if sources.cancelled() {
                return None;
            }
            if folder.directory_identity(path.parent()?).ok()? != parent {
                return None;
            }
            let lookup = lookup.await?;
            let at = catalog.items.binary_search_by(|i| i.path.cmp(&path)).ok()?;
            let target = Arc::new(Target {
                path,
                folder: folder.clone(),
                inode: catalog.items[at].inode,
                generation: sources.generation.clone(),
            });
            let probe = target.probe();
            let mut out = BacklinkScan::default();
            // A bad file must not suppress valid matches farther down the
            // catalog. Only a full projection budget stops the scan early.
            let mut skipped = false;
            let changed = sources.reuse(
                |row| NoteKey::File(row.note.clone()),
                |row| out.push(row.clone()),
            );
            for item in catalog.items.iter() {
                if sources.cancelled() {
                    return None;
                }
                if out.incomplete {
                    break;
                }
                if item.kind != Kind::Note
                    || item.path == target.path
                    || knap::is_template(&item.path)
                {
                    continue;
                }
                let key = NoteKey::File(item.path.clone());
                if changed.as_ref().is_some_and(|paths| !paths.contains(&key)) {
                    continue;
                }
                // A live draft wins even when the saved copy has no links,
                // or when deleting the last link leaves an empty draft.
                let source = if let Some(draft) = sources.drafts.get(&key) {
                    let Some(draft) = draft.verified(&folder, &item.path) else {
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
                    #[cfg(all(test, feature = "markdown-check"))]
                    {
                        out.reads += 1;
                    }
                    let Ok(file) = folder.regular(&item.path) else {
                        skipped = true;
                        continue;
                    };
                    if item
                        .inode
                        .is_some_and(|inode| file.metadata().map_or(true, |m| m.ino() != inode))
                    {
                        skipped = true;
                        continue;
                    }
                    let Some(text) = read_text(&file) else {
                        skipped = true;
                        continue;
                    };
                    text
                };
                let text = source.strip_prefix('\u{feff}').unwrap_or(&source);
                let prefix = source.len() - text.len();
                directory::rendered_links(text, |link| {
                    if sources.cancelled() {
                        return false;
                    }
                    if !target.matches(&*lookup, &item.path, &link) {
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
            if sources.cancelled() || folder.check().is_err() {
                return None;
            }
            out.incomplete |= skipped;
            out.rows
                .sort_unstable_by(|a, b| a.note.cmp(&b.note).then(a.offset.cmp(&b.offset)));
            Some(out)
        }))
    }
}
