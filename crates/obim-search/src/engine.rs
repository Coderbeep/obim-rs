//! Rank filenames and verify possible content hits on the search worker.
use super::{
    Constraint, Filter, Hit, Item, Kind, MAX_NOTE, Match, Notes, Source, Status, can_move,
    draft::{Draft, Version},
    property::{self, NoteProperties, PropertyQuery, Scalar},
    ranking,
    relevance::{Corpus, Phrase, Relevance},
    tasks,
    trigrams::Probe,
};
use obim_core::frontmatter;
use obim_workspace::links;
use regex::{Regex, RegexBuilder};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

pub const RESULTS: usize = 30;

pub fn page_start(offset: usize, total: usize) -> usize {
    offset.min(total.saturating_sub(1)) / RESULTS * RESULTS
}

const RECENT: usize = 8;
const EXCERPT: usize = 156;

fn collapse_spaces(chars: impl Iterator<Item = char>) -> impl Iterator<Item = char> {
    let mut space = false;
    chars.filter_map(move |c| {
        let was_space = space;
        space = c.is_whitespace();
        if !space {
            Some(c)
        } else {
            (!was_space).then_some(' ')
        }
    })
}

// Measure a single line of context after collapsing whitespace, so a long
// run of line breaks does not displace the surrounding words. Normalize only
// the two visible windows and the phrase, never a second copy of the note.
fn excerpt(source: &str, found: std::ops::Range<usize>) -> String {
    if source.chars().nth(EXCERPT).is_none() {
        return source.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let before = collapse_spaces(source[..found.start].chars().rev())
        .take(EXCERPT + 1)
        .collect::<Vec<_>>();
    let mut sample = before.into_iter().rev().collect::<String>();
    let start = sample.len();
    sample.extend(collapse_spaces(source[found.clone()].chars()));
    let end = sample.len();
    sample.extend(collapse_spaces(source[found.end..].chars()).take(EXCERPT + 1));
    let text = sample.as_str();
    if text.trim().chars().count() <= EXCERPT {
        return text.trim().to_owned();
    }
    let found = start..end;
    let remaining = EXCERPT.saturating_sub(text[found.clone()].chars().count());
    let before = text[..found.start].char_indices().rev().take(remaining / 2);
    let mut start = before.last().map_or(found.start, |(at, _)| at);
    if start > 0
        && let Some((at, ch)) = text[start..found.start]
            .char_indices()
            .take(24)
            .find(|(_, c)| c.is_whitespace())
    {
        start += at + ch.len_utf8();
    }
    let after = remaining.saturating_sub(text[start..found.start].chars().count());
    let mut end = text[found.end..]
        .char_indices()
        .nth(after)
        .map_or(text.len(), |(i, _)| found.end + i);
    if end < text.len()
        && let Some(i) = text[found.end..end].rfind(char::is_whitespace)
    {
        end = found.end + i;
    }
    let excerpt = text[start..end].trim();
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        excerpt,
        if end < text.len() { "…" } else { "" }
    )
}

// Match the editor's managed header boundary. Search the body separately so
// even a short excerpt cannot lead with a duplicate match hidden by preview.
pub fn body_start(text: &str) -> usize {
    if text.starts_with("---") {
        frontmatter::inspect(text)
            .hidden_envelope()
            .map_or(0, |e| e.range.end)
    } else {
        0
    }
}

fn text_match(
    text: &str,
    pattern: &Regex,
    first: regex::Match<'_>,
    direct: bool,
    scoped: bool,
) -> Match {
    let prefix = body_start(text);
    let body = &text[prefix..];
    let caption = if first.start() >= prefix {
        excerpt(body, first.start() - prefix..first.end() - prefix)
    } else if let Some(found) = pattern.find(body) {
        excerpt(body, found.range())
    } else {
        let header = excerpt(&text[..prefix.max(first.end())], first.range());
        // A normal direct hit keeps filename navigation. A scoped hit
        // needs to distinguish header-only text from a real body passage.
        if !direct || scoped {
            return Match::Yaml(header);
        }
        header
    };
    if direct {
        Match::Both(caption)
    } else {
        Match::Content(caption)
    }
}

/// One request. Reuse an index only while the host's workspace generation is
/// current. A draft overlays the corresponding path until explicitly removed.
pub struct Query<S: Source> {
    pub folder: Arc<S>,
    pub text: String,
    pub filter: Filter,
    pub constraint: Option<Constraint>,
    pub hide_done: bool,
    pub moving: Vec<Item>,
    pub recent: Vec<Arc<Path>>,
    pub drafts: BTreeMap<Arc<Path>, Draft>,
    pub cancel: Arc<AtomicBool>,
}

type DraftVersions = Vec<(Arc<Path>, Option<Version>)>;

// A literal extension can only match text that also matched its prefix.
// Retain at most one complete, uncapped set of paths, never the note bodies.
// Folder refresh discards it along with the filename index.
struct Candidates {
    prefix: String,
    corpus: Corpus,
    hide_done: bool,
    drafts: DraftVersions,
    items: Vec<Item>,
}

// Only matched notes need per-query counts. Source length and frequency
// fit in u32 given the 10 MiB read limit and the filename length limit.
struct Occurrence {
    index: usize,
    chars: u32,
    frequency: u32,
    by_name: bool,
    body: bool,
    status: Status,
}

#[derive(Default)]
struct Scan {
    corpus: Corpus,
    matches: usize,
    counts: Vec<Occurrence>,
    excerpts: Vec<Match>,
}

// Scoped to this picker, never published to the workspace library. Keep
// all matching paths for subsequent narrowing, and just one page of labels.
struct ScopeSet {
    query: Constraint,
    drafts: DraftVersions,
    hide_done: bool,
    items: Vec<Item>,
    first: Vec<Hit>,
}

#[derive(Clone)]
pub struct Index<V> {
    root: (u64, u64),
    moving: Arc<[Item]>,
    links: Arc<OnceLock<Arc<links::Index>>>,
    pub(crate) items: Arc<[Item]>,
    candidates: Option<Arc<Candidates>>,
    subset: Option<Arc<ScopeSet>>,
    pub(crate) notes: Option<Arc<Notes<V>>>,
    pub(crate) warning: Option<String>,
}

impl<V> Index<V> {
    /// All catalog entries, in path order, before applying a query.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Notes are filled incrementally after the initial catalog is published.
    pub fn notes(&self) -> Option<&Arc<Notes<V>>> {
        self.notes.as_ref()
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    pub(crate) fn belongs_to(&self, source: &impl Source) -> bool {
        self.root == source.root_identity()
    }

    /// One resolver shared by the editor and backlinks. Do not retain or
    /// publish a partial resolver when a request is cancelled.
    pub fn links(&self, cancelled: impl Fn() -> bool) -> Option<Arc<links::Index>> {
        if self.warning.is_some() || !self.moving.is_empty() || cancelled() {
            return None;
        }
        if let Some(lookup) = self.links.get() {
            return Some(lookup.clone());
        }
        let mut names = links::Index::default();
        for item in self.items.iter() {
            if cancelled() {
                return None;
            }
            if item.path.to_str().is_some() {
                names.insert(item.path.clone());
            }
        }
        Some(self.links.get_or_init(|| Arc::new(names)).clone())
    }

    fn eligible(&self) -> &[Item] {
        self.subset.as_ref().map_or(&self.items, |set| &set.items)
    }

    pub fn scope_count(&self) -> Option<usize> {
        self.subset.as_ref().map(|set| set.items.len())
    }

    pub(crate) fn prepared(
        root: (u64, u64),
        items: Vec<Item>,
        notes: Notes<V>,
        warning: Option<String>,
    ) -> Self {
        Self {
            root,
            moving: Arc::from([]),
            items: items.into(),
            links: Arc::default(),
            candidates: None,
            subset: None,
            notes: Some(Arc::new(notes)),
            warning,
        }
    }
}

/// Reusable catalog, ordered matches, and the optional literal highlight.
pub type Page<V> = (Option<Index<V>>, Vec<Hit>, Option<Regex>);

impl<S: Source> Query<S> {
    pub fn new(folder: Arc<S>, text: impl Into<String>) -> Self {
        Self {
            folder,
            text: text.into(),
            filter: Filter::All,
            constraint: None,
            hide_done: false,
            moving: Vec::new(),
            recent: Vec::new(),
            drafts: BTreeMap::new(),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Rank a complete first page. Set accept_first for a queued open action.
    pub fn run(&self, index: Option<Index<S::Version>>, accept_first: bool) -> Page<S::Version> {
        self.finish_page(self.filename_page(index, accept_first, 0))
    }

    /// Return the fast filename preview, or a requested page of an empty
    /// scoped query. An unscoped direct winner can satisfy a queued open
    /// immediately. Pass the result to [Query::finish_page] unchanged.
    pub fn filename_page(
        &self,
        index: Option<Index<S::Version>>,
        accept_first: bool,
        offset: usize,
    ) -> Page<S::Version> {
        if self.cancelled() || !self.folder.is_current() {
            return (None, Vec::new(), None);
        }
        let index =
            index.filter(|i| i.belongs_to(&*self.folder) && &*i.moving == self.moving.as_slice());
        if self.moving.is_empty() && self.text.is_empty() && self.constraint.is_none() {
            return (index, self.recent(), None);
        }
        let mut index = index.unwrap_or_else(|| self.index());
        self.filter_scope(&mut index);
        if self.cancelled() || !self.folder.is_current() {
            return (None, Vec::new(), None);
        }
        if self.text.is_empty()
            && let Some(set) = &index.subset
        {
            // The whole subset is eligible for narrowing. When browsing,
            // read excerpts only for the requested page, on this worker.
            let start = page_start(offset, set.items.len());
            let hits = if start == 0 {
                set.first.clone()
            } else {
                let notes = index.notes.as_deref();
                set.items
                    .iter()
                    .skip(start)
                    .take(RESULTS)
                    .take_while(|_| !self.cancelled())
                    .map(|item| {
                        let values = match &set.query {
                            Constraint::Days { .. } => None,
                            Constraint::Property(query) => Some((
                                query,
                                self.matching_values(query, item, notes).unwrap_or_default(),
                            )),
                        };
                        self.scope_hit(item, self.task(item, notes), values)
                    })
                    .collect()
            };
            return (Some(index), hits, None);
        }
        let mut hits = self.names(&index);
        // A queued Return may skip contents only for a guaranteed direct
        // winner. The visible filename preview keeps its weighted order.
        if accept_first && self.searches_contents() {
            hits.sort_by_key(|hit| matches!(hit.matched, Match::Fuzzy));
        }
        // A fuzzy hit can still be displaced by a content match.
        // A scoped filename may also match a body passage. Keep the
        // content pass for queued Return so it can resolve that location.
        if accept_first
            && self.constraint.is_none()
            && hits
                .first()
                .is_some_and(|hit| matches!(hit.matched, Match::Direct))
        {
            return (Some(index), hits, None);
        }
        let highlight = if self.cancelled() || self.text.is_empty() {
            None
        } else {
            RegexBuilder::new(&regex::escape(&self.text))
                .case_insensitive(true)
                .build()
                .ok()
        };
        (Some(index), hits, highlight)
    }

    /// Complete the preview from this request. A cancelled request never
    /// publishes a partial candidate set into the next keystroke.
    pub fn finish_page(&self, (index, mut hits, highlight): Page<S::Version>) -> Page<S::Version> {
        if self.cancelled() || !self.folder.is_current() {
            return (None, Vec::new(), None);
        }
        let Some(mut index) = index else {
            return (None, hits, highlight);
        };
        if !index.belongs_to(&*self.folder) || &*index.moving != self.moving.as_slice() {
            return (None, Vec::new(), None);
        }
        if self.searches_contents()
            && let Some(pattern) = &highlight
        {
            // Obim promotes literal filename matches when merging the index,
            // after choosing the weighted filename page.
            hits.sort_by_key(|hit| matches!(hit.matched, Match::Fuzzy));
            let drafts = self.draft_versions();
            let prior = index.candidates.as_deref().filter(|c| {
                self.text.starts_with(&c.prefix)
                    && self.hide_done == c.hide_done
                    && drafts == c.drafts
            });
            let items = prior.map_or(index.eligible(), |c| c.items.as_slice());
            let (ranked, corpus) = self.content(
                items,
                hits,
                pattern,
                index.notes.as_deref(),
                prior.map(|c| c.corpus),
            );
            hits = ranked;
            if prior.is_none()
                && hits.len() < RESULTS
                && index.warning.is_none()
                && !self.cancelled()
            {
                let mut items: Vec<_> = hits
                    .iter()
                    .filter(|hit| {
                        hit.item.kind == Kind::Note && !matches!(hit.matched, Match::Fuzzy)
                    })
                    .map(|hit| hit.item.clone())
                    .collect();
                // Preserve the full scan's traversal order. The new phrase
                // can change both match frequency and the best excerpt.
                items.sort_unstable_by(|a, b| a.path.cmp(&b.path));
                index.candidates = Some(Arc::new(Candidates {
                    prefix: self.text.clone(),
                    corpus,
                    hide_done: self.hide_done,
                    drafts,
                    items,
                }));
            }
        }
        if self.cancelled() || !self.folder.is_current() {
            return (None, Vec::new(), None);
        }
        (Some(index), hits, highlight)
    }

    fn draft_versions(&self) -> DraftVersions {
        self.drafts
            .iter()
            .map(|(path, note)| {
                (
                    path.clone(),
                    note.verified(&*self.folder, path).map(|_| note.version()),
                )
            })
            .collect()
    }

    fn matching_values(
        &self,
        query: &PropertyQuery,
        item: &Item,
        notes: Option<&Notes<S::Version>>,
    ) -> Option<Vec<Scalar>> {
        let header = if let Some(draft) = self.drafts.get(&item.path) {
            let snapshot = draft.verified(&*self.folder, &item.path)?;
            if snapshot.len_bytes() as u64 > MAX_NOTE {
                return None;
            }
            frontmatter::header(snapshot.text())
        } else if let Some(properties) = notes.and_then(|n| n.properties(&item.path)) {
            return properties.match_query(query);
        } else {
            // Search still works as the index warms up or when it ran out of
            // property space. Use the same guarded read and size limit as text.
            self.read(item, None)?
        };
        NoteProperties::from_parsed(&property::extract_saved_frontmatter(&header))
            .match_query(query)
    }

    fn scope_hit(
        &self,
        item: &Item,
        status: Status,
        values: Option<(&PropertyQuery, Vec<Scalar>)>,
    ) -> Hit {
        let matched = if let Some((query, values)) = values {
            Match::Property(property::caption(query, &values))
        } else {
            let description = self.read(item, None).map_or_else(
                || "Preview unavailable".to_owned(),
                |text| {
                    let body = text[body_start(&text)..].trim();
                    if body.is_empty() {
                        "Empty daily note".to_owned()
                    } else {
                        excerpt(body, 0..0)
                    }
                },
            );
            Match::Day(description)
        };
        Hit {
            item: item.clone(),
            status,
            matched,
        }
    }

    fn filter_scope(&self, index: &mut Index<S::Version>) {
        let Some(query) = &self.constraint else {
            if index.subset.take().is_some() {
                index.candidates = None;
            }
            return;
        };
        let drafts = self.draft_versions();
        if index.subset.as_ref().is_some_and(|set| {
            &set.query == query && set.hide_done == self.hide_done && set.drafts == drafts
        }) {
            return;
        }
        index.candidates = None;
        let mut set = ScopeSet {
            query: query.clone(),
            drafts,
            hide_done: self.hide_done,
            items: vec![],
            first: vec![],
        };
        let notes = index.notes.as_deref();
        let days = matches!(query, Constraint::Days { .. });
        // The catalog is in path order. ISO dates within one folder
        // sort chronologically, including across month/year boundaries.
        for i in 0..index.items.len() {
            if self.cancelled() {
                break;
            }
            let item = &index.items[if days { index.items.len() - 1 - i } else { i }];
            if item.kind != Kind::Note {
                continue;
            }
            let values = match query {
                Constraint::Property(query) => {
                    let Some(values) = self.matching_values(query, item, notes) else {
                        continue;
                    };
                    Some((query, values))
                }
                Constraint::Days {
                    folder,
                    before,
                    span,
                } => {
                    if item.path.parent() != Some(folder) {
                        continue;
                    }
                    let Some(date) = crate::daily_date(&item.path) else {
                        continue;
                    };
                    if date >= *before || span.is_some_and(|n| (*before - date).num_days() > n) {
                        continue;
                    }
                    None
                }
            };
            if self.hide_done || set.first.len() < RESULTS {
                let status = self.task(item, notes);
                if self.hide_done && status == Status::Done {
                    continue;
                }
                if set.first.len() < RESULTS {
                    set.first.push(self.scope_hit(item, status, values));
                }
            }
            set.items.push(item.clone());
        }
        index.subset = Some(Arc::new(set));
    }

    fn index(&self) -> Index<S::Version> {
        let moving = !self.moving.is_empty();
        let mut items = Vec::new();
        if moving {
            items.push(Item {
                path: Arc::from(Path::new("")),
                kind: Kind::Folder,
                inode: Some(self.folder.root_identity().1),
                notes_inode: None,
            });
        }
        let result = self.folder.walk_names(|item| {
            if (item.kind == Kind::Folder) == moving {
                items.push(item);
            }
            !self.cancelled()
        });
        if !self.cancelled() {
            if moving {
                items.retain(|item| can_move(&self.moving, &item.path));
            }
            items.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        }
        Index {
            root: self.folder.root_identity(),
            moving: self.moving.as_slice().into(),
            items: items.into(),
            links: Arc::default(),
            candidates: None,
            subset: None,
            notes: None,
            warning: result
                .err()
                .map(|e| format!("Some folders could not be read. {e}")),
        }
    }

    fn task(&self, item: &Item, notes: Option<&Notes<S::Version>>) -> Status {
        if item.kind != Kind::Note || obim_core::file_type::is_template(&item.path) {
            return Status::Plain;
        }
        if let Some(draft) = self.drafts.get(&item.path) {
            draft
                .verified(&*self.folder, &item.path)
                .map_or(Status::Plain, tasks::live)
        } else {
            notes
                .and_then(|index| index.status(&item.path))
                .unwrap_or_else(|| self.folder.saved_status(&item.path))
        }
    }

    fn recent(&self) -> Vec<Hit> {
        self.recent
            .iter()
            .filter(|path| self.filter.admits(Kind::file(path)))
            .take_while(|_| !self.cancelled())
            .filter_map(|path| {
                let item = Item {
                    path: path.clone(),
                    kind: Kind::file(path),
                    inode: Some(self.folder.file_id(path)?),
                    notes_inode: None,
                };
                let status = self.task(&item, None);
                (!(self.hide_done && status == Status::Done)).then_some(Hit {
                    item,
                    status,
                    matched: Match::Recent,
                })
            })
            .take(RECENT)
            .collect()
    }

    pub fn searches_contents(&self) -> bool {
        self.moving.is_empty()
            && self.filter.admits(Kind::Note)
            && self.text.encode_utf16().nth(2).is_some()
    }

    fn names(&self, index: &Index<S::Version>) -> Vec<Hit> {
        struct Ranked<'a> {
            item: &'a Item,
            direct: bool,
            score: usize,
            length: usize,
            path: String,
            status: Option<Status>,
        }

        let moving = !self.moving.is_empty();
        let compare = |a: &Ranked<'_>, b: &Ranked<'_>| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.length.cmp(&b.length))
                .then_with(|| {
                    if moving {
                        a.path
                            .cmp(&b.path)
                            .then_with(|| a.item.path.cmp(&b.item.path))
                    } else {
                        self.folder.compare_paths(&a.item.path, &b.item.path)
                    }
                })
        };
        let key = self.folder.filename_lowercase(&self.text);
        let terms = key.split_whitespace().collect::<Vec<_>>();
        let mut ranked = Vec::new();
        for item in index.eligible() {
            if self.cancelled() {
                return vec![];
            }
            if !self.filter.admits(item.kind) {
                continue;
            }
            if terms.is_empty() {
                ranked.push(Ranked {
                    item,
                    direct: false,
                    score: 0,
                    length: 0,
                    path: String::new(),
                    status: None,
                });
                continue;
            }
            let path = if item.path.as_os_str().is_empty() {
                "workspace root".to_owned()
            } else {
                self.folder.filename_lowercase(&item.path.to_string_lossy())
            };
            // Lowercase the title independently of its extension when case
            // depends on word boundaries (e.g. Greek final sigma). Reuse
            // the folded path for ASCII to avoid an allocation per entry.
            let ascii = path.is_ascii();
            let relative = if ascii {
                Path::new(&path)
            } else {
                item.path.as_ref()
            };
            let name = if item.kind.branch() {
                relative.file_name()
            } else {
                relative.file_stem()
            };
            let name = name.unwrap_or_default().to_string_lossy();
            let folded = (!ascii).then(|| self.folder.filename_lowercase(&name));
            let title = folded.as_deref().unwrap_or(&name).trim();
            let Some(score) = ranking::score(&terms, title, path.trim()) else {
                continue;
            };
            let mut candidate = Ranked {
                item,
                direct: path.contains(&key) || (!ascii && title.contains(&key)),
                score,
                length: if moving {
                    path.chars().count()
                } else {
                    item.path.to_string_lossy().encode_utf16().count()
                },
                path,
                status: None,
            };
            if moving {
                ranked.push(candidate);
                continue;
            }
            // Keep at most one page even for broad fuzzy matches. A hidden
            // completion may never displace a visible filename.
            let at = ranked.partition_point(|other| compare(other, &candidate).is_le());
            if at == RESULTS {
                continue;
            }
            if self.hide_done {
                let status = self.task(item, index.notes.as_deref());
                if status == Status::Done {
                    continue;
                }
                candidate.status = Some(status);
            }
            if ranked.len() == RESULTS {
                ranked.pop();
            }
            ranked.insert(at, candidate);
        }
        if moving {
            ranked.sort_unstable_by(compare);
        }
        ranked
            .into_iter()
            .take_while(|_| !self.cancelled())
            .map(|hit| {
                let status = hit
                    .status
                    .unwrap_or_else(|| self.task(hit.item, index.notes.as_deref()));
                Hit {
                    item: hit.item.clone(),
                    matched: if moving {
                        Match::Folder
                    } else if hit.direct {
                        Match::Direct
                    } else {
                        Match::Fuzzy
                    },
                    status,
                }
            })
            .collect()
    }

    fn read(&self, item: &Item, filter: Option<(&Notes<S::Version>, &Probe)>) -> Option<String> {
        if let Some(draft) = self.drafts.get(&item.path) {
            let note = draft.verified(&*self.folder, &item.path)?;
            return (note.len_bytes() as u64 <= MAX_NOTE).then(|| note.text().to_string());
        }
        if filter.is_some_and(|(notes, probe)| !notes.allows(&item.path, probe)) {
            return None;
        }
        self.folder
            .read_note(&item.path, None)
            .filter(|text| crate::valid_text(text))
    }

    // Score the whole collection before choosing a page. An unfinished
    // index used to open every matching file again to count occurrences.
    fn prepare_scan(
        &self,
        items: &[Item],
        direct: &[Hit],
        pattern: &Regex,
        notes: Option<&Notes<S::Version>>,
        prior: Option<Corpus>,
    ) -> Scan {
        let probe = notes.map(|_| Probe::new(&self.text));
        let filter = notes.zip(probe.as_ref());
        let phrase = Phrase::new(&self.text);
        let mut scan = Scan {
            corpus: prior.unwrap_or_default(),
            ..Default::default()
        };
        for (i, item) in items.iter().enumerate() {
            if self.cancelled() {
                break;
            }
            if item.kind != Kind::Note {
                continue;
            }
            let title = item.path.file_stem().unwrap_or_default().to_string_lossy();
            let title_hit = pattern.find(&title);
            let text = self.read(item, filter);
            let body_hit = text.as_deref().and_then(|s| pattern.find(s));
            // An excluded warm note still contributes its trigram length.
            // A live draft supersedes both the filter and the saved size.
            let chars = if let Some(source) = &text {
                source.chars().count()
            } else if self.drafts.contains_key(&item.path) {
                0
            } else {
                notes.and_then(|n| n.source_chars(&item.path)).unwrap_or(0)
            };
            if prior.is_none() {
                scan.corpus.add(&item.path, chars);
            }
            if title_hit.is_none() && body_hit.is_none() {
                continue;
            }
            scan.matches += 1;
            let name = direct.iter().find(|hit| hit.item.path == item.path);
            let status = name.map(|hit| hit.status).unwrap_or_else(|| {
                text.as_deref().map_or_else(
                    || self.task(item, notes),
                    |source| tasks::source_status(&item.path, source),
                )
            });
            if self.hide_done && status == Status::Done {
                continue;
            }
            let mut frequency =
                title_hit.map_or(0, |first| 8 * phrase.frequency(&title, first, &self.cancel));
            if let (Some(text), Some(first)) = (&text, body_hit) {
                frequency += phrase.frequency(text, first, &self.cancel);
            }
            let by_name = title_hit.is_some() || name.is_some();
            if scan.excerpts.len() < RESULTS {
                let matched = match (text.as_deref(), body_hit) {
                    (Some(source), Some(first)) => {
                        text_match(source, pattern, first, by_name, self.constraint.is_some())
                    }
                    _ => Match::Direct,
                };
                scan.excerpts.push(matched);
            }
            scan.counts.push(Occurrence {
                index: i,
                chars: chars as u32,
                frequency: frequency as u32,
                by_name,
                body: body_hit.is_some(),
                status,
            });
        }
        scan
    }

    fn content(
        &self,
        items: &[Item],
        mut output: Vec<Hit>,
        pattern: &Regex,
        notes: Option<&Notes<S::Version>>,
        prior: Option<Corpus>,
    ) -> (Vec<Hit>, Corpus) {
        let direct = output.partition_point(|hit| matches!(hit.matched, Match::Direct));
        let weak = output.split_off(direct);
        let scan = self.prepare_scan(items, &output, pattern, notes, prior);
        let scorer = scan.corpus.scorer(scan.matches);
        let mut ranked: Vec<(Relevance, Vec<u8>, usize)> = Vec::with_capacity(RESULTS);
        for (i, occurrence) in scan.counts.iter().enumerate() {
            if self.cancelled() {
                return (vec![], scan.corpus);
            }
            let item = &items[occurrence.index];
            let score = scorer.rank(
                &item.path,
                occurrence.chars as usize,
                occurrence.frequency as usize,
            );
            let path = item
                .path
                .as_os_str()
                .as_encoded_bytes()
                .to_ascii_lowercase();
            // The index already visits paths in byte order. For identical
            // NOCASE keys, insert after existing entries to retain that tie.
            let position = ranked.partition_point(|(other, other_path, _)| {
                other
                    .compare(score)
                    .then_with(|| other_path.cmp(&path))
                    .is_le()
            });
            if position == RESULTS {
                continue;
            }
            if ranked.len() == RESULTS {
                ranked.pop();
            }
            ranked.insert(position, (score, path, i));
        }
        let mut seen = HashSet::new();
        for (_, _, i) in ranked {
            if self.cancelled() {
                return (vec![], scan.corpus);
            }
            let occurrence = &scan.counts[i];
            let item = &items[occurrence.index];
            // Only a late body match promoted into the final page can
            // require a second read. Never retain the full source.
            let matched = if let Some(cached) = scan.excerpts.get(i) {
                cached.clone()
            } else if occurrence.body {
                let Some(text) = self.read(item, None) else {
                    continue;
                };
                let Some(first) = pattern.find(&text) else {
                    continue;
                };
                if self.hide_done && tasks::source_status(&item.path, &text) == Status::Done {
                    continue;
                }
                text_match(
                    &text,
                    pattern,
                    first,
                    occurrence.by_name,
                    self.constraint.is_some(),
                )
            } else {
                Match::Direct
            };
            if let Some(existing) = output[..direct]
                .iter_mut()
                .find(|hit| hit.item.path == item.path)
            {
                existing.matched = matched;
            } else {
                seen.insert(item.path.clone());
                output.push(Hit {
                    item: item.clone(),
                    status: occurrence.status,
                    matched,
                });
            }
        }
        output.extend(
            weak.into_iter()
                .filter(|hit| !seen.contains(&hit.item.path)),
        );
        output.truncate(RESULTS);
        (output, scan.corpus)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn excerpts_are_bounded_and_keep_word_boundaries_and_multibyte_matches() {
        let short = "One line\n\n  another line";
        assert_eq!(excerpt(short, 0..3), "One line another line");
        let blank = "\n\t ".repeat(500);
        let source = format!("Before{blank}evening sky{blank}after");
        let start = source.find("evening").unwrap();
        assert_eq!(
            excerpt(&source, start..start + 7),
            "Before evening sky after"
        );
        let text = format!(
            "{}星条旗 {}",
            "🌗 pattern ".repeat(120),
            "words ".repeat(100)
        );
        let start = text.find("星条旗").unwrap();
        let s = excerpt(&text, start..start + "星条旗".len());
        assert!(s.contains("星条旗"));
        assert!(s.starts_with("…pattern") || s.starts_with("…🌗"));
        assert!(s.ends_with("words…"));
        assert!(s.chars().count() <= EXCERPT + 2);
    }
}
