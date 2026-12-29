//! Publish names first, then fill each note filter independently.
//! Search unindexed notes directly. This index retains no note text.
use crate::{
    Index, Kind, MAX_NOTE, NoteVersion, Source, Status,
    property::{
        self, FieldObservation, FrontmatterParser, IndexedFieldSet, NoteProperties, PropertyMatch,
        PropertyPageRequest,
    },
    tasks,
    trigrams::{Fold, Probe, Signature},
};
use obim_workspace::links::may_have_pdf_mentions;
use std::{
    cmp::Ordering,
    collections::HashMap,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    },
};

pub const FILTER_BUDGET: usize = 32 * 1024 * 1024;
const BATCH_NOTES: usize = 64;
const BATCH_BYTES: usize = 1024 * 1024;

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

/// A compact per-note projection. Only [Notes::properties] exposes values
/// suitable for exact filtering, as a preview may contain keys alone.
pub struct Saved {
    signature: Signature,
    source_chars: usize,
    pub pdf_candidate: bool,
    links: LinkHint,
    pub status: Status,
    // An omitted projection costs zero, including on subsequent refreshes.
    // Its signature and task status remain useful independently.
    properties: Option<Arc<NoteProperties>>,
}

impl Saved {
    /// The stored observations, including keys-only previews when available.
    pub fn properties(&self) -> Option<&NoteProperties> {
        self.properties.as_deref()
    }

    fn property_bytes(&self) -> usize {
        self.properties().map_or(0, NoteProperties::heap_bytes)
    }

    pub fn signature_bytes(&self) -> usize {
        self.signature.bytes()
    }
}

struct Slot<V> {
    version: V,
    bytes: usize,
    saved: OnceLock<Arc<Saved>>,
}

/// One workspace generation. Ready slots can be shared across refreshes
/// only when both the root and the exact host version still match.
pub struct Notes<V> {
    root: (u64, u64),
    slots: HashMap<Arc<Path>, Slot<V>>,
}

impl<V: NoteVersion> Notes<V> {
    pub fn contains(&self, path: &Path) -> bool {
        self.slots.contains_key(path)
    }

    pub fn ready(&self) -> impl Iterator<Item = &Saved> {
        self.slots
            .values()
            .filter_map(|s| s.saved.get().map(Arc::as_ref))
    }

    pub fn saved(&self, path: &Path) -> Option<&Saved> {
        self.slots.get(path)?.saved.get().map(Arc::as_ref)
    }

    // A missing projection is different from a note without properties.
    // The search worker checks cold and over-budget entries directly.
    pub fn properties(&self, path: &Path) -> Option<&NoteProperties> {
        let slot = self.slots.get(path)?;
        if slot.version.size() > MAX_NOTE {
            return None;
        }
        slot.saved.get()?.properties()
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
    pub(crate) fn link_candidate(&self, path: &Path, probe: &Probe) -> Option<bool> {
        let Some(slot) = self.slots.get(path) else {
            return Some(true);
        };
        if slot.version.size() > MAX_NOTE {
            return None;
        }
        Some(slot.saved.get().is_none_or(|saved| match saved.links {
            LinkHint::None => false,
            LinkHint::Literal => saved.signature.allows(probe),
            LinkHint::Encoded => true,
        }))
    }

    /// A negative result excludes this literal. Positive results, including
    /// unknown notes, require an exact comparison with authorized text.
    pub fn may_contain(&self, path: &Path, literal: &str) -> bool {
        self.allows(path, &Probe::new(literal))
    }

    pub(crate) fn allows(&self, path: &Path, probe: &Probe) -> bool {
        // Not ready, unreadable and over-budget files take the exact path.
        self.saved(path).is_none_or(|s| s.signature.allows(probe))
    }

    fn fill(
        &self,
        folder: &impl Source<Version = V>,
        path: &Path,
        fold: &mut Fold,
        extractor: FrontmatterParser,
        property_budget: &mut usize,
    ) {
        let slot = &self.slots[path];
        let preview = slot.version.size() > MAX_NOTE;
        let Some(text) = folder.read_version(path, slot.version) else {
            return;
        };
        if !crate::valid_text(&text) || (!preview && text.len() as u64 != slot.version.size()) {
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
        let properties = (property_bytes <= *property_budget).then(|| {
            *property_budget -= property_bytes;
            Arc::new(properties)
        });
        let saved = Saved {
            signature: Signature::new(text, fold, slot.bytes),
            source_chars: text.chars().count(),
            pdf_candidate: may_have_pdf_mentions(text),
            links: LinkHint::new(text),
            status: tasks::source_status(path, text),
            properties,
        };
        let _ = slot.saved.set(Arc::new(saved));
    }

    /// Exact-key field observations from ready notes, ordered like Obim's
    /// `listFrontmatterFields` query.
    pub fn field_observations(&self) -> Vec<FieldObservation> {
        let mut counts = HashMap::new();
        for properties in self.ready().filter_map(Saved::properties) {
            for field in properties.observations() {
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
    pub fn query_property_page(&self, request: &PropertyPageRequest) -> Vec<PropertyMatch> {
        let query = request.query();
        let mut matches: Vec<PropertyMatch> = self
            .slots
            .iter()
            .filter_map(|(path, slot)| {
                let saved = slot.saved.get()?;
                let values = saved.properties()?.match_query(&query)?;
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
    pub fn indexed_fields(&self, paths: &[&Path]) -> Vec<IndexedFieldSet> {
        paths
            .iter()
            .filter_map(|path| {
                let slot = self.slots.get(*path)?;
                let saved = slot.saved.get()?;
                Some(IndexedFieldSet {
                    path: path.to_path_buf(),
                    observations: saved
                        .properties()
                        .map_or_else(Vec::new, NoteProperties::observations),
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

/// Bounded, cooperative index construction. Publish the returned [Index]
/// immediately, then call [Indexer::batch] between other units of host work.
pub struct Indexer<S: Source> {
    folder: Arc<S>,
    notes: Arc<Notes<S::Version>>,
    pending: std::vec::IntoIter<Arc<Path>>,
    fold: Fold,
    cancel: Arc<AtomicBool>,
    extractor: FrontmatterParser,
    property_budget: usize,
}

impl<S: Source> Indexer<S> {
    pub fn pending(&self) -> &[Arc<Path>] {
        self.pending.as_slice()
    }

    pub fn notes(&self) -> &Notes<S::Version> {
        &self.notes
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(AtomicOrdering::Relaxed)
    }

    pub fn batch(&mut self) {
        let mut bytes = 0_u64;
        for path in self.pending.by_ref().take(BATCH_NOTES) {
            if self.cancel.load(AtomicOrdering::Relaxed) {
                break;
            }
            self.notes.fill(
                self.folder.as_ref(),
                &path,
                &mut self.fold,
                self.extractor,
                &mut self.property_budget,
            );
            bytes = bytes.saturating_add(self.notes.slots[&path].version.size());
            if bytes >= BATCH_BYTES as u64 {
                break;
            }
        }
    }

    /// Catalog one workspace. Pass the last generation's notes to reuse
    /// unchanged projections. The caller owns and can retire the cancel flag.
    pub fn prepare(
        folder: Arc<S>,
        previous: Option<&Notes<S::Version>>,
        cancel: Arc<AtomicBool>,
        budget: usize,
    ) -> Option<(Index<S::Version>, Self)> {
        Self::prepare_with(
            folder,
            previous,
            cancel,
            budget,
            property::PROPERTY_BUDGET,
            property::extract_saved_frontmatter,
        )
    }

    /// Override the default property extractor and memory limits. Pass only
    /// prior notes produced with the same extractor and storage semantics.
    pub fn prepare_with(
        folder: Arc<S>,
        previous: Option<&Notes<S::Version>>,
        cancel: Arc<AtomicBool>,
        mut budget: usize,
        mut property_budget: usize,
        extractor: FrontmatterParser,
    ) -> Option<(Index<S::Version>, Self)> {
        if cancel.load(AtomicOrdering::Relaxed) || !folder.is_current() {
            return None;
        }
        let mut entries = Vec::new();
        let result = folder.walk_for_search(|item, version| {
            if item.kind != Kind::Folder {
                let version = if item.kind == Kind::Note {
                    version
                } else {
                    None
                };
                entries.push((item, version));
            }
            !cancel.load(AtomicOrdering::Relaxed)
        });
        if cancel.load(AtomicOrdering::Relaxed) || !folder.is_current() {
            return None;
        }
        entries.sort_unstable_by(|a, b| a.0.path.cmp(&b.0.path));
        let mut items = Vec::with_capacity(entries.len());
        let root = folder.root_identity();
        let previous = previous.filter(|old| old.root == root);
        let mut notes = Notes {
            root,
            slots: HashMap::new(),
        };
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
                let bytes = if version.size() > MAX_NOTE {
                    64
                } else {
                    Signature::bytes_for(version.size() as usize).min(limit)
                };
                budget -= bytes;
                let saved = previous
                    .and_then(|old| old.slots.get(&item.path))
                    .filter(|old| old.version == version)
                    .and_then(|old| old.saved.get())
                    .filter(|s| s.property_bytes() <= property_budget)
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
                            })
                        }
                    });
                if let Some(saved) = &saved {
                    property_budget -= saved.property_bytes();
                }
                if saved.is_none() {
                    pending.push(item.path.clone());
                }
                let slot = Slot {
                    version,
                    bytes,
                    saved: saved.map(OnceLock::from).unwrap_or_default(),
                };
                notes.slots.insert(item.path.clone(), slot);
            }
            items.push(item);
        }
        let warning = result
            .err()
            .map(|e| format!("Some folders could not be read. {e}"));
        let index = Index::prepared(root, items, notes, warning);
        let worker = Self {
            notes: index.notes().expect("prepared note slots").clone(),
            pending: pending.into_iter(),
            folder,
            cancel,
            fold: Fold::default(),
            extractor,
            property_budget,
        };
        Some((index, worker))
    }
}

/// Snapshot Quick Open’s compact filters without retaining editor state.
/// A newer file, a missing filter or an unsaved draft always gets an exact
/// check. The worker walks the current workspace, even while indexing.
pub struct NoteFilter<V> {
    notes: Option<Arc<Notes<V>>>,
    probe: Option<Probe>,
}

impl<V: NoteVersion> NoteFilter<V> {
    pub fn new(index: Option<&Index<V>>, query: Option<&str>) -> Self {
        Self {
            notes: index.and_then(|index| index.notes.clone()),
            probe: query.map(Probe::new),
        }
    }

    pub fn candidates(
        &self,
        root: &impl Source<Version = V>,
        mut include: impl FnMut(&Path) -> bool,
        mut verify: impl FnMut(&Path) -> bool,
        keep_going: impl Fn() -> bool,
    ) -> (Vec<Arc<Path>>, bool) {
        let mut paths = Vec::new();
        let notes = self
            .notes
            .as_ref()
            .filter(|n| n.root == root.root_identity());
        let complete = root
            .walk_for_search(|item, version| {
                if item.kind == Kind::Note && include(&item.path) {
                    let excluded = self.probe.as_ref().is_some_and(|probe| {
                        notes.is_some_and(|notes| {
                            notes.slots.get(&item.path).is_some_and(|slot| {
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
