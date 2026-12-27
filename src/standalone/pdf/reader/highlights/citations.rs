//! Group citations by their portable page target. Keep the derived ranges
//! separate from embedded marks. Measure cited pages even when offscreen so
//! groups stay stable across scrolling; read-only geometry work stays on the
//! serial PDF worker.
use super::super::super::geometry::Quad;
use super::*;
use crate::standalone::explorer::{Citation, CitationVersion};
use std::collections::BTreeSet;

// Bounding the painted overlay must not remove note links from the panel.
// Keep ordinary work proportional to the page being measured.
const PAGE_QUADS: usize = 4_000;
const READER_QUADS: usize = 32 * 1024 * 1024 / std::mem::size_of::<Quad>();
const PAGE_GLYPH_VISITS: usize = 5_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::standalone::pdf::reader) enum Line {
    Stored(usize),
    Selection(usize),
    Note(usize),
}

pub(in crate::standalone::pdf::reader) struct Quote {
    pub focus: PdfFocus,
    pub quads: Vec<Quad>,
    pub stored: Option<Identity>,
    pub ambiguous: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
enum Key {
    Link(usize, PdfFocus),
    // A direct PDF dictionary has no portable ID. Use its local identity
    // only to group references in the current edition.
    Direct(usize, Identity),
}

impl Key {
    fn stored(page: usize, id: Identity) -> Self {
        match id.reference() {
            Some(target) => Self::Link(page, PdfFocus::Annotation(target)),
            None => Self::Direct(page, id),
        }
    }

    fn page(&self) -> usize {
        match self {
            Self::Link(page, _) | Self::Direct(page, _) => *page,
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Label {
    qualified: bool,
    location: bool,
    ordinal: Option<usize>,
}

#[derive(Default)]
pub(in crate::standalone::pdf::reader) struct Citations {
    version: Option<CitationVersion>,
    reading: Option<Task<()>>,
    measuring: Option<Task<()>>,
    // Monotonic across resets so an abandoned task can never match a newer
    // job after the document or citation targets change.
    scan: u64,
    measurement: u64,
    pub references: Arc<[Citation]>,
    pub lines: Vec<Line>,
    groups: HashMap<Key, Arc<[usize]>>,
    labels: Vec<Label>,
    pub quotes: HashMap<usize, Vec<Quote>>,
    pending: BTreeSet<usize>,
    retained_quads: usize,
    pub geometry_limited: bool,
    pub incomplete: bool,
}

impl Citations {
    #[cfg(feature = "markdown-check")]
    pub(super) fn busy(&self) -> bool {
        self.reading.is_some() || self.measuring.is_some() || !self.pending.is_empty()
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone::pdf::reader) fn measuring(&self) -> bool {
        self.measuring.is_some()
    }

    pub(in crate::standalone::pdf::reader) fn matching_quote(
        &self,
        cite: &Citation,
    ) -> Option<&Quote> {
        self.quotes
            .get(&cite.page)?
            .iter()
            .find(|q| q.focus == cite.focus)
    }

    pub(in crate::standalone::pdf::reader) fn quote_status(
        &self,
        cite: &Citation,
    ) -> Option<&'static str> {
        if !cite.focus.is_quote() {
            return None;
        }
        if self.pending.contains(&cite.page) {
            return Some("Checking quote…");
        }
        if self.matching_quote(cite).is_some() {
            None
        } else {
            Some("Unverified quote")
        }
    }

    pub(super) fn invalidate(&mut self) {
        let scan = self.scan.wrapping_add(1);
        let measurement = self.measurement.wrapping_add(1);
        *self = Self {
            scan,
            measurement,
            ..Default::default()
        };
    }

    pub(super) fn rebuild(&mut self, rows: &[Summary]) {
        let mut displayed = Vec::new();
        let mut stored = HashSet::new();
        let mut ambiguous = HashSet::new();
        for (i, mark) in rows.iter().enumerate() {
            let key = Key::stored(mark.page, mark.id);
            if !stored.insert(key.clone()) {
                ambiguous.insert(key.clone());
            }
            displayed.push((key, Line::Stored(i)));
        }
        // A selection citation can predate saving the exact same mark.
        // Its note belongs with that highlight, without rewriting either.
        let mut aliases = HashMap::new();
        for (&page, quotes) in &self.quotes {
            for quote in quotes {
                if let Some(id) = quote.stored {
                    aliases.insert(Key::Link(page, quote.focus.clone()), Key::stored(page, id));
                }
            }
        }
        let mut groups = HashMap::<Key, Vec<usize>>::new();
        for (i, cite) in self.references.iter().enumerate() {
            let key = Key::Link(cite.page, cite.focus.clone());
            let key = aliases.get(&key).cloned().unwrap_or(key);
            if ambiguous.contains(&key) {
                continue;
            }
            let group = groups.entry(key.clone()).or_default();
            if group.is_empty()
                && matches!(&key, Key::Link(_, focus) if focus.selection_bounds().is_some())
            {
                displayed.push((key, Line::Selection(i)));
            }
            group.push(i);
        }
        self.labels.clear();
        self.labels.resize(self.references.len(), Label::default());
        self.groups.clear();
        for (key, notes) in groups {
            if notes.len() > 1 {
                self.label_group(&notes);
            }
            self.groups.insert(key, notes.into());
        }
        displayed.sort_by_key(|(key, _)| key.page());
        self.lines.clear();
        for (key, target) in displayed {
            self.lines.push(target);
            if let Some(notes) = self.groups.get(&key) {
                self.lines.extend(notes.iter().copied().map(Line::Note));
            }
        }
    }

    // The scan sorts each target by path, then byte offset. Qualify equal
    // filenames only within this target, and number same-line occurrences.
    fn label_group(&mut self, notes: &[usize]) {
        let citations = &self.references;
        let by_note = || {
            notes.chunk_by(|&a, &b| {
                citations[a].note == citations[b].note && citations[a].draft == citations[b].draft
            })
        };
        let mut counts = HashMap::new();
        for group in by_note() {
            *counts
                .entry(citations[group[0]].note.file_name())
                .or_insert(0) += 1;
        }
        for group in by_note() {
            let qualified = counts[&citations[group[0]].note.file_name()] > 1;
            for line in group.chunk_by(|&a, &b| citations[a].line == citations[b].line) {
                for (i, &index) in line.iter().enumerate() {
                    self.labels[index] = Label {
                        qualified,
                        location: group.len() > 1,
                        ordinal: (line.len() > 1).then_some(i + 1),
                    };
                }
            }
        }
    }

    pub(in crate::standalone::pdf::reader) fn label(
        &self,
        app: &AppView,
        index: usize,
    ) -> (String, Option<String>) {
        let cite = &self.references[index];
        let label = self.labels[index];
        let title = if cite.draft.is_some() {
            app.citation_tab(cite).map_or_else(
                || "Closed draft".into(),
                |id| format!("{} (draft)", app.tab_title(id)),
            )
        } else if label.qualified {
            cite.note.with_extension("").to_string_lossy().into_owned()
        } else {
            cite.note
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let location = label.location.then(|| match label.ordinal {
            Some(ordinal) => format!("Line {} ({ordinal})", cite.line),
            None => format!("Line {}", cite.line),
        });
        (title, location)
    }

    pub(in crate::standalone::pdf::reader) fn for_picker(
        &self,
        picker: &Picker,
    ) -> Option<&Arc<[usize]>> {
        let page = picker.page;
        let key = if let Some(hit) = picker.hit() {
            let key = Key::stored(page, hit.id);
            if picker
                .hits
                .iter()
                .filter(|h| Key::stored(page, h.id) == key)
                .count()
                != 1
            {
                return None;
            }
            key
        } else {
            let focus = picker
                .origin
                .as_ref()
                .or_else(|| picker.prepared.as_ref().map(|p| &p.focus))?;
            self.quotes
                .get(&page)
                .and_then(|quotes| quotes.iter().find(|q| &q.focus == focus)?.stored)
                .map_or_else(
                    || Key::Link(page, focus.clone()),
                    |id| Key::stored(page, id),
                )
        };
        self.groups.get(&key)
    }
}

impl AppView {
    pub(in crate::standalone::pdf::reader) fn refresh_citations(
        &mut self,
        id: EntityId,
        cx: &mut Context<Self>,
    ) {
        let reader = &self.pdf.readers[&id];
        let panel = &reader.panel;
        let source = reader.source.clone();
        let current = panel
            .notes
            .version
            .as_ref()
            .is_some_and(|v| v.current(self, cx));
        if !current {
            let prior = panel
                .notes
                .version
                .as_ref()
                .map(|v| (v, &panel.notes.references));
            let request = self.pdf_citations(&source.path, prior, cx);
            let panel = &mut self.pdf.readers.get_mut(&id).unwrap().panel;
            let notes = &mut panel.notes;
            let Some((version, scan)) = request else {
                if notes.version.is_some() {
                    notes.invalidate();
                    notes.rebuild(panel.rows.as_deref().unwrap_or_default());
                }
                return;
            };
            // Publish refreshed citations in one step. Preserve the list
            // while typing, coalesce bursts and abandon obsolete scans.
            let delay = notes
                .version
                .as_ref()
                .is_some_and(CitationVersion::same_catalog)
                .then(|| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(120))
                });
            notes.version = Some(version);
            notes.scan = notes.scan.wrapping_add(1);
            let scan_token = notes.scan;
            notes.measurement = notes.measurement.wrapping_add(1);
            notes.measuring = None;
            let job = cx
                .background_executor()
                .spawn_with_priority(Priority::Low, async move {
                    if let Some(delay) = delay {
                        delay.await;
                    }
                    scan.await
                });
            notes.reading = Some(cx.spawn(async move |app, cx| {
                let result = job.await;
                let _ = app.update(cx, |app, cx| {
                    let Some(r) = app.pdf.readers.get(&id).filter(|r| r.source == source) else {
                        return;
                    };
                    let panel = &r.panel;
                    let current = panel
                        .notes
                        .version
                        .as_ref()
                        .is_some_and(|v| v.current(app, cx));
                    let pages = r.info.as_ref().map_or(0, |i| i.pages.len());
                    let panel = &mut app.pdf.readers.get_mut(&id).unwrap().panel;
                    let notes = &mut panel.notes;
                    if notes.scan != scan_token {
                        return;
                    }
                    notes.reading = None;
                    if current {
                        notes.incomplete = result.as_ref().is_none_or(|v| v.incomplete);
                        let mut refs = result.unwrap_or_default().rows;
                        refs.retain(|r| r.page < pages || r.focus.is_quote());
                        // Geometry depends only on the target, not on the
                        // surrounding note text or its offset.
                        let targets = |rows: &[Citation]| {
                            rows.iter()
                                .filter(|r| r.focus.selection_bounds().is_some())
                                .map(|r| (r.page, r.focus.clone()))
                                .collect::<HashSet<_>>()
                        };
                        let next_targets = targets(&refs);
                        if targets(&notes.references) != next_targets {
                            notes.quotes.clear();
                            notes.retained_quads = 0;
                            notes.geometry_limited = false;
                            notes.pending = next_targets
                                .into_iter()
                                .map(|(page, _)| page)
                                .filter(|&p| p < pages)
                                .collect();
                        }
                        notes.version.as_mut().unwrap().published(!notes.incomplete);
                        notes.references = refs.into();
                        notes.rebuild(panel.rows.as_deref().unwrap_or_default());
                    }
                    cx.notify();
                });
            }));
            return;
        }
        if panel.notes.reading.is_some()
            || panel.notes.measuring.is_some()
            || panel.notes.pending.is_empty()
            || panel.loading.is_some()
        {
            return;
        }
        let Some(layout) = &reader.layout else {
            return;
        };
        let current_page = layout.position.page;
        let notes = &panel.notes;
        let pending = &notes.pending;
        // Prefer visible pages, then the pending neighbor on either side.
        // Completed pages are removed so idle frames never rescan the index.
        let nearest = |&&page: &&usize| page.abs_diff(current_page);
        let Some(&page) = pending
            .range(layout.visible())
            .min_by_key(nearest)
            .or_else(|| {
                pending
                    .range(..current_page)
                    .next_back()
                    .into_iter()
                    .chain(pending.range(current_page..).next())
                    .min_by_key(nearest)
            })
        else {
            return;
        };
        let page_budget = PAGE_QUADS.min(READER_QUADS.saturating_sub(notes.retained_quads));
        if page_budget == 0 {
            let notes = &mut self.pdf.readers.get_mut(&id).unwrap().panel.notes;
            notes.pending.clear();
            notes.geometry_limited = true;
            return;
        }
        let marks = self.pdf.page_for(reader.key(layout, page)).map(|rendered| {
            rendered
                .highlights
                .iter()
                .map(|h| (h.id, h.quads.clone()))
                .collect::<Vec<_>>()
        });
        let mut unique = HashSet::new();
        let start = notes.references.partition_point(|c| c.page < page);
        let end = notes.references.partition_point(|c| c.page <= page);
        let targets = notes.references[start..end]
            .iter()
            .filter(|c| c.focus.selection_bounds().is_some())
            .filter_map(|c| unique.insert(c.focus.clone()).then_some(c.focus.clone()))
            .collect::<Vec<_>>();
        let job = self.pdf.worker.run_text(source.clone(), page, move |book| {
            let text = book.text(page)?;
            // Prefer marks already extracted for a visible raster; otherwise
            // read the embedded annotations on the worker with a tiny bitmap.
            let marks = match marks {
                Some(marks) => marks,
                None => book
                    .render(page, 1)
                    .map(|raster| {
                        raster
                            .highlights
                            .into_iter()
                            .map(|h| (h.id, h.quads))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            };
            let mut out = Vec::new();
            let mut left = page_budget;
            let mut visits = PAGE_GLYPH_VISITS;
            let mut limited = false;
            for focus in targets {
                let Ok(span) = book.resolve_passage(page, &text, &focus) else {
                    continue;
                };
                let count = span.last - span.first + 1;
                if count > visits || left == 0 {
                    limited = true;
                    continue;
                }
                visits -= count;
                let mut quads = text.quads(span, true);
                if quads.len() > left {
                    limited = true;
                    continue;
                }
                quads.shrink_to_fit();
                left -= quads.len();
                // Two highlights can occupy exactly the same range. Never
                // attribute a quotation to whichever appeared first.
                let mut matches = marks
                    .iter()
                    .filter(|(_, boxes)| same_geometry(boxes, &quads));
                let first = matches.next();
                let ambiguous = matches.next().is_some();
                out.push(Quote {
                    focus,
                    quads,
                    stored: first.filter(|_| !ambiguous).map(|(id, _)| *id),
                    ambiguous,
                });
            }
            Ok((out, limited))
        });
        let panel = &mut self.pdf.readers.get_mut(&id).unwrap().panel;
        panel.notes.measurement = panel.notes.measurement.wrapping_add(1);
        let measurement_token = panel.notes.measurement;
        panel.notes.measuring = Some(cx.spawn(async move |app, cx| {
            let (hits, limited) = job.await.unwrap_or_default();
            let _ = app.update(cx, |app, cx| {
                let Some(panel) = app
                    .pdf
                    .readers
                    .get_mut(&id)
                    .filter(|r| r.source == source)
                    .map(|r| &mut r.panel)
                else {
                    return;
                };
                let notes = &mut panel.notes;
                if notes.measurement != measurement_token {
                    return;
                }
                notes.measuring = None;
                notes.pending.remove(&page);
                notes.geometry_limited |= limited;
                notes.retained_quads += hits.iter().map(|hit| hit.quads.len()).sum::<usize>();
                let merged = hits.iter().any(|quote| quote.stored.is_some());
                notes.quotes.insert(page, hits);
                if merged {
                    notes.rebuild(panel.rows.as_deref().unwrap_or_default());
                }
                cx.notify();
            });
        }));
    }

    pub(in crate::standalone) fn dismiss_citation_picker(&mut self, id: EntityId) {
        if let Some(reader) = self.pdf.readers.get_mut(&id) {
            reader.dismiss_picker();
        }
    }

    pub(in crate::standalone::pdf::reader) fn choose_panel_line(
        &mut self,
        id: EntityId,
        line: Line,
        copy: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || id != self.editor.entity_id() {
            return;
        }
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        let panel = &reader.panel;
        if !panel.open || (reader.comment().is_some() && !copy) {
            return;
        }
        match line {
            Line::Stored(index) => self.choose_highlight(id, index, copy, w, cx),
            Line::Note(i) => {
                if let Some(note) = panel.notes.references.get(i).cloned() {
                    self.open_citation(note, w, cx);
                }
            }
            Line::Selection(i) => {
                let Some(note) = panel.notes.references.get(i) else {
                    return;
                };
                let Some(root) = self.explorer.root() else {
                    return;
                };
                let Some(relative) = reader
                    .source
                    .path
                    .strip_prefix(root)
                    .ok()
                    .and_then(Path::to_str)
                else {
                    return;
                };
                let reference = PdfReference {
                    page: note.page as u64 + 1,
                    focus: Some(note.focus.clone()),
                    path: relative.to_owned(),
                };
                if copy {
                    if panel.notes.quote_status(note).is_some() {
                        return;
                    }
                    if let Some(link) = PdfReference::passage_link(
                        relative,
                        reference.page,
                        reference.focus.as_ref(),
                    ) {
                        reader.cancel_capture();
                        cx.write_to_clipboard(ClipboardItem::new_string(link));
                    }
                } else {
                    self.pdf_reference(id, reference, cx);
                }
            }
        }
    }
}

fn same_geometry(left: &[Quad], right: &[Quad]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(a, b)| {
            let a = a.bounds();
            let b = b.bounds();
            [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h]
                .iter()
                .all(|d| d.abs() < 0.0001)
        })
}
