//! Folder-scoped Quick Open index. Publish names first, then each completed
//! note filter independently. Searches share the filename walk, then check
//! unindexed notes directly. This index retains no note text.
#[cfg(all(test, feature = "markdown-check"))]
use super::property::PropertyQuery;
use super::{
    engine::Index,
    property::{
        self, FieldObservation, FieldOption, FrontmatterParser, IndexedFieldSet, NoteProperties,
        PropertyMatch, PropertyPageRequest,
    },
    trigrams::{Fold, Probe, Signature},
};
use crate::standalone::explorer::{
    Folder, Kind,
    directory::{NoteVersion, may_have_pdf_mentions},
    tasks::{self, Status},
};
use gpui::{App, Priority};
use obim_native_editor::surface::FolderResources;
use std::{
    cmp::Ordering,
    collections::HashMap,
    fs::File,
    io::Read,
    path::Path,
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    },
};

use crate::standalone::media;
pub(super) const MAX_NOTE: u64 = media::TEXT_LIMIT;
const FILTER_BUDGET: usize = 32 * 1024 * 1024;
const BATCH_NOTES: usize = 64;
const BATCH_BYTES: usize = 1024 * 1024;

pub(super) fn read_text(file: &File) -> Option<String> {
    if file.metadata().ok()?.len() > MAX_NOTE {
        return None;
    }
    let mut text = String::new();
    file.take(MAX_NOTE + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= MAX_NOTE && !text.contains('\0')).then_some(text)
}

// Only skip a note when a normal link must contain a literal part of
// the target stem. Escapes and entities can disguise every character.
#[derive(Clone, Copy)]
enum LinkHint {
    None,
    Literal,
    Encoded,
}

impl LinkHint {
    fn new(text: &str) -> Self {
        if !text.contains('[') || !text.contains(']') {
            Self::None
        } else if text.contains(['%', '\\', '&']) {
            Self::Encoded
        } else {
            Self::Literal
        }
    }
}

struct Saved {
    signature: Signature,
    source_chars: usize,
    pdf_candidate: bool,
    links: LinkHint,
    status: Status,
    properties: Arc<NoteProperties>,
    properties_complete: bool,
}

struct Slot {
    version: NoteVersion,
    bytes: usize,
    saved: OnceLock<Arc<Saved>>,
}

#[derive(Default)]
pub(super) struct Notes(HashMap<Arc<Path>, Slot>);

impl Notes {
    fn saved(&self, path: &Path) -> Option<&Saved> {
        self.0.get(path)?.saved.get().map(Arc::as_ref)
    }

    // A missing projection is different from a note without properties.
    // The search worker checks cold and over-budget entries directly.
    pub fn properties(&self, path: &Path) -> Option<&NoteProperties> {
        let saved = self.saved(path)?;
        saved
            .properties_complete
            .then_some(saved.properties.as_ref())
    }

    pub fn status(&self, path: &Path) -> Option<Status> {
        self.saved(path).map(|s| s.status)
    }

    pub fn source_chars(&self, path: &Path) -> Option<usize> {
        self.saved(path).map(|s| s.source_chars)
    }

    pub fn pdf_candidate(&self, path: &Path) -> bool {
        self.saved(path).is_none_or(|s| s.pdf_candidate)
    }

    /// A preview has no complete text to verify. Cold entries (including
    /// those beyond the signature budget) still need a direct read.
    pub fn link_candidate(&self, path: &Path, probe: &Probe) -> Option<bool> {
        let Some(slot) = self.0.get(path) else {
            return Some(true);
        };
        if slot.version.size as u64 > MAX_NOTE {
            return None;
        }
        Some(slot.saved.get().is_none_or(|saved| match saved.links {
            LinkHint::None => false,
            LinkHint::Literal => saved.signature.allows(probe),
            LinkHint::Encoded => true,
        }))
    }

    pub fn allows(&self, path: &Path, probe: &Probe) -> bool {
        // Not ready, unreadable and over-budget files take the exact path.
        self.saved(path).is_none_or(|s| s.signature.allows(probe))
    }

    fn fill(
        &self,
        folder: &Folder,
        path: &Path,
        fold: &mut Fold,
        extractor: FrontmatterParser,
        property_budget: &mut usize,
    ) {
        let slot = &self.0[path];
        let Ok(file) = folder.regular(path) else {
            return;
        };
        // A preview can contribute header keys, but never full-text matches,
        // task state, citations or values from a partial document.
        let preview = slot.version.size as u64 > MAX_NOTE;
        let text = if preview {
            use std::os::unix::fs::FileExt;
            let mut first = [0; 3];
            if file.read_exact_at(&mut first, 0).is_err() {
                return;
            }
            if &first == b"---" {
                let Ok(prefix) = media::large_text_prefix(&file) else {
                    return;
                };
                prefix
            } else {
                String::new()
            }
        } else {
            let Some(text) = read_text(&file) else { return };
            text
        };
        if !slot.version.matches(&file) {
            return;
        }
        // Extract typed observations while the source is transient. Only the
        // compact property model is retained alongside the filter signature.
        let parsed = extractor(&text);
        let properties = if preview {
            NoteProperties::keys_only(&parsed)
        } else {
            NoteProperties::from_parsed(&parsed)
        };
        let text = if preview { "" } else { text.as_str() };
        let property_bytes = properties.heap_bytes();
        let fits = property_bytes <= *property_budget;
        let properties = if fits {
            *property_budget -= property_bytes;
            Arc::new(properties)
        } else {
            Arc::new(NoteProperties::default())
        };
        let saved = Saved {
            signature: Signature::new(text, fold, slot.bytes),
            source_chars: text.chars().count(),
            pdf_candidate: may_have_pdf_mentions(text),
            links: LinkHint::new(text),
            status: tasks::source_status(path, text),
            properties,
            properties_complete: fits && !preview,
        };
        let _ = slot.saved.set(Arc::new(saved));
    }

    /// Exact-key field observations from ready notes, ordered like Obim's
    /// `listFrontmatterFields` query.
    pub(in crate::standalone::explorer) fn field_observations(&self) -> Vec<FieldObservation> {
        let mut counts = HashMap::new();
        for saved in self.0.values().filter_map(|slot| slot.saved.get()) {
            for field in saved.properties.observations() {
                *counts.entry((field.key, field.field_type)).or_insert(0) += field.count;
            }
        }
        let mut outputs: Vec<_> = counts
            .into_iter()
            .map(|((key, field_type), count)| FieldObservation {
                key,
                field_type,
                count,
            })
            .collect();
        outputs.sort_by(|left, right| {
            left.key
                .to_ascii_lowercase()
                .cmp(&right.key.to_ascii_lowercase())
                .then_with(|| left.key.cmp(&right.key))
                .then_with(|| left.field_type.name().cmp(right.field_type.name()))
        });
        outputs
    }

    /// One stable page of exact-key property matches for the indexed notes.
    pub(in crate::standalone::explorer) fn query_property_page(
        &self,
        request: &PropertyPageRequest,
    ) -> Vec<PropertyMatch> {
        let query = request.query();
        let mut matches: Vec<PropertyMatch> = self
            .0
            .iter()
            .filter_map(|(path, slot)| {
                let saved = slot.saved.get()?;
                let values = saved.properties.match_query(&query)?;
                Some(PropertyMatch {
                    file: property::IndexedFile::from_path(path.clone()),
                    values,
                })
            })
            .collect();
        matches.sort_by(|left, right| compare_index_paths(&left.file, &right.file));
        matches
            .into_iter()
            .skip(request.offset)
            .take(request.limit)
            .collect()
    }

    /// Field observations recorded by the index for requested paths. Reads
    /// only in-memory slots; never touches disk.
    pub(in crate::standalone::explorer) fn indexed_fields(
        &self,
        paths: &[&Path],
    ) -> Vec<IndexedFieldSet> {
        paths
            .iter()
            .filter_map(|path| {
                let slot = self.0.get(*path)?;
                let saved = slot.saved.get()?;
                Some(IndexedFieldSet {
                    path: path.to_path_buf(),
                    observations: saved.properties.observations(),
                })
            })
            .collect()
    }
}

fn compare_index_paths(left: &property::IndexedFile, right: &property::IndexedFile) -> Ordering {
    left.relative_path
        .to_ascii_lowercase()
        .cmp(&right.relative_path.to_ascii_lowercase())
        .then_with(|| left.relative_path.cmp(&right.relative_path))
}

// Each generation has a private publication cell. A cancelled worker cannot
// publish into its replacement even if a folder is reopened at the same path.
#[derive(Default)]
pub(in crate::standalone::explorer) struct Library {
    current: Arc<OnceLock<Index>>,
    resources: Arc<OnceLock<Arc<dyn FolderResources>>>,
    publishing: Option<async_channel::Receiver<()>>,
    previous: Weak<Notes>,
    cancel: Arc<AtomicBool>,
    #[cfg(feature = "markdown-check")]
    pub(super) content_gate: Option<async_channel::Receiver<()>>,
    #[cfg(all(test, feature = "markdown-check"))]
    pub(in crate::standalone::explorer) sample: Arc<OnceLock<Sample>>,
}

impl Drop for Library {
    fn drop(&mut self) {
        self.cancel.store(true, AtomicOrdering::Relaxed);
    }
}

impl Library {
    pub(super) fn generation(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub(super) fn current(&self) -> Option<&Index> {
        self.current.get()
    }

    /// Exact-key property matches across all pages from the current index.
    #[cfg(all(test, feature = "markdown-check"))]
    pub(in crate::standalone::explorer) fn property_matches(
        &self,
        query: &PropertyQuery,
    ) -> Vec<PropertyMatch> {
        let notes = self.current().and_then(|index| index.notes.clone());
        property::query_workspace_property_matches(query, |request| {
            notes
                .as_deref()
                .map_or_else(Vec::new, |notes| notes.query_property_page(request))
        })
    }

    /// One page of indexed property matches for callback-style callers.
    #[cfg(all(test, feature = "markdown-check"))]
    pub(in crate::standalone::explorer) fn property_page(
        &self,
        request: &PropertyPageRequest,
    ) -> Vec<PropertyMatch> {
        self.current()
            .and_then(|index| index.notes.as_deref())
            .map_or_else(Vec::new, |notes| notes.query_property_page(request))
    }

    /// Field observations overlaid with live Markdown buffers. Indexed
    /// observations are read from memory; no note source or disk read is used.
    pub(in crate::standalone::explorer) fn workspace_fields(
        &self,
        buffers: &[property::OpenBuffer<'_>],
    ) -> Vec<FieldObservation> {
        let notes = self.current().and_then(|index| index.notes.clone());
        property::current_workspace_frontmatter_fields(
            buffers,
            || {
                notes
                    .as_deref()
                    .map_or_else(Vec::new, Notes::field_observations)
            },
            |paths| {
                notes
                    .as_deref()
                    .map_or_else(Vec::new, |notes| notes.indexed_fields(paths))
            },
        )
    }

    /// Exact authored keys with unambiguous supported type hints.
    pub(in crate::standalone::explorer) fn workspace_field_options(
        &self,
        buffers: &[property::OpenBuffer<'_>],
    ) -> Vec<FieldOption> {
        property::workspace_field_options(&self.workspace_fields(buffers))
    }

    /// Normalized, deduplicated values for a key, with live buffers replacing
    /// stale indexed values and unindexed drafts included.
    #[cfg(all(test, feature = "markdown-check"))]
    pub(in crate::standalone::explorer) fn workspace_suggestions(
        &self,
        query: &PropertyQuery,
        buffers: &[property::OpenBuffer<'_>],
        current_values: &[String],
    ) -> Vec<String> {
        let notes = self.current().and_then(|index| index.notes.clone());
        property::current_workspace_property_suggestions(
            query,
            buffers,
            current_values,
            |request| {
                notes
                    .as_deref()
                    .map_or_else(Vec::new, |notes| notes.query_property_page(request))
            },
        )
    }

    /// Note Details value suggestions: fixed task priorities, merged board
    /// projects with indexed fallback, or plain indexed suggestions.
    pub(in crate::standalone::explorer) fn workspace_value_suggestions(
        &self,
        key: &str,
        buffers: &[property::OpenBuffer<'_>],
        current_values: &[String],
        load_configured_projects: impl FnOnce() -> Option<Vec<String>>,
    ) -> Vec<String> {
        let notes = self.current().and_then(|index| index.notes.clone());
        // A local index can return all matches in one pass. Page the result
        // in memory instead of rescanning and sorting every 100 matches.
        let mut matches = None;
        property::workspace_value_suggestions(
            key,
            buffers,
            current_values,
            |request| {
                let found = matches.get_or_insert_with(|| {
                    notes.as_deref().map_or_else(Vec::new, |notes| {
                        notes.query_property_page(&PropertyPageRequest {
                            offset: 0,
                            limit: usize::MAX,
                            ..request.clone()
                        })
                    })
                });
                found
                    .iter()
                    .skip(request.offset)
                    .take(request.limit)
                    .cloned()
                    .collect()
            },
            load_configured_projects,
        )
    }

    // Share a directory walk already in progress. Closing the channel wakes
    // every waiter once the names are available, before any body reads.
    pub(super) fn catalog(&self) -> impl Future<Output = Option<Index>> + Send + use<> {
        let current = self.current.clone();
        let publishing = self.publishing.clone();
        async move {
            if current.get().is_none()
                && let Some(publishing) = publishing
            {
                let _ = publishing.recv().await;
            }
            current.get().cloned()
        }
    }

    /// One resolver per complete filename catalog. Building its lookup tables
    /// stays off the interaction path, even if the cached names are ready.
    /// A partial directory walk cannot prove a short wiki name is unique.
    pub(in crate::standalone::explorer) fn resource_index(
        &self,
        folder: Arc<Folder>,
    ) -> impl Future<Output = Option<Arc<dyn FolderResources>>> + Send + use<> {
        let catalog = self.catalog();
        let resources = self.resources.clone();
        let cancel = self.generation();
        async move {
            let catalog = catalog.await?;
            let active = || !cancel.load(AtomicOrdering::Relaxed);
            if !active() || catalog.warning.is_some() || folder.check().is_err() {
                return None;
            }
            let lookup = resources.get_or_init(|| {
                folder.resources_from_paths(
                    catalog
                        .items
                        .iter()
                        .take_while(|_| active())
                        .map(|item| item.path.clone()),
                )
            });
            active().then(|| lookup.clone())
        }
    }

    pub(in crate::standalone::explorer) fn rebuild(&mut self, folder: Arc<Folder>, cx: &App) {
        // A second refresh can arrive before the first filename walk ends.
        // Reuse its last validated filters without pinning a retired index.
        let previous = self
            .current()
            .and_then(|i| i.notes.clone())
            .or_else(|| self.previous.upgrade());
        *self = Self::default();
        if let Some(notes) = &previous {
            self.previous = Arc::downgrade(notes);
        }
        let (published, publishing) = async_channel::bounded(1);
        self.publishing = Some(publishing);
        let current = self.current.clone();
        let cancel = self.cancel.clone();
        let executor = cx.background_executor().clone();
        #[cfg(all(test, feature = "markdown-check"))]
        let (sample, start) = (self.sample.clone(), std::time::Instant::now());
        cx.background_executor()
            .spawn_with_priority(Priority::Low, async move {
                let Some(build) =
                    Build::prepare(&folder, previous.as_deref(), &cancel, FILTER_BUDGET)
                else {
                    return;
                };
                drop(previous);
                let mut worker = build.publish(folder, cancel, &current);
                drop(published);
                #[cfg(all(test, feature = "markdown-check"))]
                let mut timing = Sample::begin(start, &worker);
                // Return to the executor between small batches so interactive
                // work can run even on a single background thread.
                while !worker.pending.as_slice().is_empty()
                    && !worker.cancel.load(AtomicOrdering::Relaxed)
                {
                    worker = executor
                        .spawn_with_priority(Priority::Low, async move {
                            worker.batch();
                            worker
                        })
                        .await;
                    #[cfg(all(test, feature = "markdown-check"))]
                    timing.record(worker.pending.len());
                }
                #[cfg(all(test, feature = "markdown-check"))]
                let _ = sample.set(timing.finish(&worker));
            })
            .detach();
    }
}

struct Worker {
    folder: Arc<Folder>,
    notes: Arc<Notes>,
    pending: std::vec::IntoIter<Arc<Path>>,
    fold: Fold,
    cancel: Arc<AtomicBool>,
    extractor: FrontmatterParser,
    property_budget: usize,
}

impl Worker {
    fn batch(&mut self) {
        let mut bytes = 0;
        for path in self.pending.by_ref().take(BATCH_NOTES) {
            if self.cancel.load(AtomicOrdering::Relaxed) {
                break;
            }
            self.notes.fill(
                &self.folder,
                &path,
                &mut self.fold,
                self.extractor,
                &mut self.property_budget,
            );
            bytes += self.notes.0[&path].version.size as usize;
            if bytes >= BATCH_BYTES {
                break;
            }
        }
    }
}

struct Build {
    index: Index,
    pending: Vec<Arc<Path>>,
    extractor: FrontmatterParser,
    property_budget: usize,
}

impl Build {
    fn publish(
        self,
        folder: Arc<Folder>,
        cancel: Arc<AtomicBool>,
        current: &OnceLock<Index>,
    ) -> Worker {
        let worker = Worker {
            notes: self.index.notes.clone().expect("prepared note slots"),
            pending: self.pending.into_iter(),
            folder,
            cancel,
            fold: Fold::default(),
            extractor: self.extractor,
            property_budget: self.property_budget,
        };
        let _ = current.set(self.index);
        worker
    }

    fn prepare(
        folder: &Folder,
        previous: Option<&Notes>,
        cancel: &AtomicBool,
        budget: usize,
    ) -> Option<Self> {
        Self::prepare_with(
            folder,
            previous,
            cancel,
            budget,
            property::PROPERTY_BUDGET,
            property::extract_saved_frontmatter,
        )
    }

    fn prepare_with(
        folder: &Folder,
        previous: Option<&Notes>,
        cancel: &AtomicBool,
        mut budget: usize,
        mut property_budget: usize,
        extractor: FrontmatterParser,
    ) -> Option<Self> {
        let mut entries = Vec::new();
        let result = folder.walk_for_search(|item, version| {
            if item.kind != Kind::Folder {
                entries.push((item, version));
            }
            !cancel.load(AtomicOrdering::Relaxed)
        });
        if cancel.load(AtomicOrdering::Relaxed) || folder.check().is_err() {
            return None;
        }
        entries.sort_unstable_by(|a, b| a.0.path.cmp(&b.0.path));
        let mut items = Vec::with_capacity(entries.len());
        let mut notes = Notes::default();
        let mut pending = Vec::new();
        // Share the budget across all eligible notes. Large collections get
        // smaller filters before we leave any paths to the exact fallback.
        let count = entries
            .iter()
            .filter(|(_, version)| version.is_some())
            .count();
        let limit = 1usize << (budget / count.max(1)).max(64).ilog2();
        for (item, version) in entries {
            if cancel.load(AtomicOrdering::Relaxed) {
                return None;
            }
            if let Some(version) = version
                && budget >= 64
            {
                let bytes = if version.size as u64 > MAX_NOTE {
                    64
                } else {
                    Signature::bytes_for(version.size as usize).min(limit)
                };
                budget -= bytes;
                let saved = previous
                    .and_then(|old| old.0.get(&item.path))
                    .filter(|old| old.version == version)
                    .and_then(|old| old.saved.get())
                    .map(|s| {
                        if s.signature.bytes() <= bytes {
                            s.clone()
                        } else {
                            Arc::new(Saved {
                                signature: s.signature.reduce(bytes),
                                source_chars: s.source_chars,
                                pdf_candidate: s.pdf_candidate,
                                links: s.links,
                                status: s.status,
                                properties: s.properties.clone(),
                                properties_complete: s.properties_complete,
                            })
                        }
                    });
                if let Some(saved) = &saved {
                    property_budget = property_budget.saturating_sub(saved.properties.heap_bytes());
                }
                if saved.is_none() {
                    pending.push(item.path.clone());
                }
                let slot = Slot {
                    version,
                    bytes,
                    saved: saved.map(OnceLock::from).unwrap_or_default(),
                };
                notes.0.insert(item.path.clone(), slot);
            }
            items.push(item);
        }
        let warning = result
            .err()
            .map(|e| format!("Some folders could not be read. {e}"));
        Some(Self {
            index: Index::prepared(items, notes, warning),
            pending,
            extractor,
            property_budget,
        })
    }
}

/// Snapshot Quick Open’s compact filters without retaining editor state.
/// A newer file, a missing filter or an unsaved draft always gets an exact
/// check. The worker walks the current workspace, even while indexing.
pub(in crate::standalone) struct NoteFilter {
    notes: Option<Arc<Notes>>,
    probe: Option<Probe>,
}

impl crate::standalone::explorer::Explorer {
    pub(in crate::standalone) fn note_filter(&self, query: Option<&str>) -> NoteFilter {
        NoteFilter {
            notes: self.library.current().and_then(|index| index.notes.clone()),
            probe: query.map(Probe::new),
        }
    }
}

impl NoteFilter {
    pub(in crate::standalone) fn candidates(
        &self,
        root: &Folder,
        mut include: impl FnMut(&Path) -> bool,
        mut verify: impl FnMut(&Path) -> bool,
        keep_going: impl Fn() -> bool,
    ) -> (Vec<Arc<Path>>, bool) {
        let mut paths = Vec::new();
        let complete = root
            .walk_for_search(|item, version| {
                if item.kind == Kind::Note && include(&item.path) {
                    let excluded = self.probe.as_ref().is_some_and(|probe| {
                        self.notes.as_ref().is_some_and(|notes| {
                            notes.0.get(&item.path).is_some_and(|slot| {
                                Some(slot.version) == version && !notes.allows(&item.path, probe)
                            })
                        })
                    });
                    if !excluded || verify(&item.path) {
                        paths.push(item.path);
                    }
                }
                keep_going()
            })
            .is_ok();
        paths.sort_unstable();
        (paths, complete)
    }
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests;
#[cfg(all(test, feature = "markdown-check"))]
use tests::Sample;
