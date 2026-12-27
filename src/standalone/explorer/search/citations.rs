//! Share Quick Open's in-memory catalog and live buffers. Reuse unchanged
//! note results while a PDF is visible.
use super::{
    AppView, Kind, directory,
    index::{MAX_NOTE, read_text},
};
use crate::standalone::{Document, tabs::Placement};
use directory::NoteKey;
use gpui::{App, Context, EntityId, Window};
use obim_native_editor::{Session, markdown::PdfFocus, zoom};
use std::{ops::Range, path::Path, sync::Arc};

pub(in crate::standalone) use super::references::ReferenceVersion as CitationVersion;
use super::references::excerpt;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub(in crate::standalone) struct Citation {
    pub page: usize,
    pub focus: PdfFocus,
    /// Display name and base for relative links. When draft is present the
    /// only valid navigation target is that live document, never a disk path.
    pub note: Arc<Path>,
    pub draft: Option<Uuid>,
    pub excerpt: String,
    pub line: usize,
    pub inode: Option<u64>,
    offset: usize,
    target: Arc<Path>,
    label: Arc<str>,
    heading: Arc<str>,
}

impl Citation {
    /// The group already displays the shared quotation. A note heading is
    /// more useful than repeating those same words on every backlink.
    pub(in crate::standalone) fn context(&self) -> &str {
        if self.focus.is_quote() && !self.heading.is_empty() {
            &self.heading
        } else {
            &self.excerpt
        }
    }

    /// Resolve against the live Markdown, including its link definitions.
    /// Never jump to a different surviving mention in another section.
    pub(in crate::standalone::explorer) fn resolve(&self, source: &str) -> Option<Range<usize>> {
        let text = source.strip_prefix('\u{feff}').unwrap_or(source);
        let prefix = source.len() - text.len();
        let mut candidate = None;
        let mut ambiguous = false;
        directory::pdf_mentions(text, &self.note, self.target.clone(), |hit| {
            let range = hit.range;
            if hit.reference.page != self.page as u64 + 1
                || hit.reference.focus.as_ref() != Some(&self.focus)
                || hit.heading != self.heading.as_ref()
                || (!self.label.is_empty() && hit.label != self.label.as_ref())
                || excerpt(&text[..range.start], hit.label, &text[range.end..]) != self.excerpt
            {
                return true;
            }
            let at = prefix + range.start;
            let exact = at == self.offset;
            ambiguous = !exact && candidate.is_some();
            candidate = Some(at..prefix + range.end);
            !exact
        });
        if ambiguous { None } else { candidate }
    }
}

/// Keep projection costs bounded for pathological workspaces. A large
/// number of ordinary short links is not itself a reason to truncate the
/// result. Include the panel's group/index overhead in the estimate.
const MAX_CITATION_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub(in crate::standalone) struct CitationScan {
    pub rows: Vec<Citation>,
    pub incomplete: bool,
    bytes: usize,
}

impl CitationScan {
    fn push(&mut self, row: Citation) -> bool {
        let cost = std::mem::size_of::<Citation>()
            + row.label.len()
            + row.heading.len()
            + row.excerpt.len()
            + 256;
        if self.bytes.saturating_add(cost) > MAX_CITATION_BYTES {
            self.incomplete = true;
            return false;
        }
        self.bytes += cost;
        self.rows.push(row);
        true
    }
}

impl AppView {
    // A parked copy of the note may sit behind the PDF while another
    // view of the same draft is already visible. Keep the reader in sight.
    pub(in crate::standalone) fn citation_tab(&self, citation: &Citation) -> Option<EntityId> {
        let id = match citation.draft {
            Some(draft) => self.tabs.order().find(|&id| {
                self.tab_file(id).id == draft
                    && self.tab_file(id).draft_in(self.explorer.folder.as_deref())
            }),
            None => self.open_note_id(&citation.note),
        }?;
        let document = self.tab_file(id).id;
        (0..self.tabs.panes.len())
            .map(|column| self.pane_content(column))
            .find(|&other| self.tab_file(other).id == document)
            .or(Some(id))
    }

    pub(in crate::standalone) fn open_citation(
        &mut self,
        citation: Citation,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx) {
            return;
        }
        let owner = self.editor.entity_id();
        self.explorer.cancel_open();
        if let Some(id) = self.citation_tab(&citation) {
            self.select_tab(id, true, w, cx);
            self.reveal_citation(owner, citation, w, cx);
        } else if citation.draft.is_some() {
            Self::error(
                "Couldn’t open citation",
                "The untitled draft has closed. Check the refreshed list.",
                w,
                cx,
            );
        } else {
            let inode = citation.inode;
            self.read_note(
                citation.note.clone(),
                true,
                Some(crate::standalone::OpenAt::Citation(citation)),
                inode,
                w,
                cx,
            );
        }
    }

    /// Preserve the source view. Prefer an existing note tab, then a
    /// neighboring pane, and only split a single sufficiently wide column.
    pub(in crate::standalone) fn present_citation(
        &mut self,
        note: (Document, Session),
        citation: Citation,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.editor.entity_id();
        if let Some(id) = self.citation_tab(&citation) {
            self.select_tab(id, true, w, cx);
        } else {
            let Some((origin, _)) = self.tabs.position(owner) else {
                return;
            };
            let placement = self
                .tabs
                .panes
                .iter()
                .enumerate()
                .find(|(i, _)| *i != origin)
                .map(|(i, pane)| Placement::Insert(i, pane.tabs.len()))
                .or_else(|| {
                    let width = zoom::base(self.tabs.panes[origin].bounds.get().size.width);
                    (width >= 680. && self.tabs.can_split()).then_some(Placement::Split(origin + 1))
                });
            self.add_tab(note, true, w, cx);
            if let Some(placement) = placement
                && self.explorer.current.as_deref() == Some(citation.note.as_ref())
            {
                self.place_tab(self.editor.entity_id(), placement, w, cx);
            }
        }
        self.reveal_citation(owner, citation, w, cx);
    }

    fn reveal_citation(
        &mut self,
        owner: EntityId,
        citation: Citation,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !match citation.draft {
            Some(draft) => {
                self.file.id == draft && self.file.draft_in(self.explorer.folder.as_deref())
            }
            None => self.explorer.current.as_deref() == Some(citation.note.as_ref()),
        } {
            return;
        }
        self.dismiss_citation_picker(owner);
        let editor = self.editor.entity_id();
        let request = self.explorer.note_id;
        let input = &self.editor.read(cx).input;
        let snapshot = input.session.snapshot();
        let revision = snapshot.revision;
        let selection = input.range();
        let job = cx.background_executor().spawn(async move {
            if snapshot.len_bytes() as u64 > MAX_NOTE {
                return None;
            }
            citation.resolve(&snapshot.text().to_string())
        });
        cx.spawn_in(w, async move |app, cx| {
            let range = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let input = &app.editor.read(cx).input;
                if app.editor.entity_id() != editor || app.explorer.note_id != request
                    || input.session.snapshot().revision != revision || input.range() != selection
                    || input.held()
                {
                    return;
                }
                let Some(range) = range else {
                    Self::error("Couldn’t open citation", "This citation moved or was removed. Open the highlight to check its links.", w, cx);
                    return;
                };
                app.editor.update(cx, |ed, cx| {
                    ed.go_to_offset(range.start, cx);
                    let _ = ed.input.select(range.end, true);
                    cx.notify();
                });
            });
        }).detach();
    }

    pub(in crate::standalone) fn pdf_citations(
        &self,
        pdf: &Path,
        previous: Option<(&CitationVersion, &Arc<[Citation]>)>,
        cx: &App,
    ) -> Option<(
        CitationVersion,
        impl Future<Output = Option<CitationScan>> + Send + use<>,
    )> {
        let folder = self.explorer.folder.clone()?;
        let target: Arc<Path> = pdf.strip_prefix(&folder.path).ok()?.into();
        let catalog = self.explorer.library.catalog();
        let (version, sources) = CitationVersion::begin(self, None, previous, cx);
        Some((version, async move {
            let catalog = catalog.await?;
            let mut out = CitationScan::default();
            let changed = sources.reuse(
                |row| {
                    row.draft
                        .map_or_else(|| NoteKey::File(row.note.clone()), NoteKey::Draft)
                },
                |row| out.push(row.clone()),
            );
            let files = catalog
                .items
                .iter()
                .filter(|item| item.kind == Kind::Note)
                .map(|item| (NoteKey::File(item.path.clone()), item.inode));
            let unsaved = sources
                .drafts
                .keys()
                .filter(|key| matches!(key, NoteKey::Draft(_)))
                .cloned()
                .map(|key| (key, None));
            for (key, inode) in files.chain(unsaved) {
                if sources.cancelled() {
                    return None;
                }
                if out.incomplete {
                    break;
                }
                if changed.as_ref().is_some_and(|paths| !paths.contains(&key)) {
                    continue;
                }
                let (note, draft_id) = match &key {
                    NoteKey::File(path) => (path.clone(), None),
                    NoteKey::Draft(id) => (Arc::from(Path::new("Untitled.md")), Some(*id)),
                };
                let source = if let Some(draft) = sources.drafts.get(&key) {
                    let draft = match &key {
                        NoteKey::Draft(_) => &draft.snapshot,
                        NoteKey::File(path) => {
                            let Some(snapshot) = draft.verified(&folder, path) else {
                                continue;
                            };
                            snapshot
                        }
                    };
                    if draft.len_bytes() as u64 > MAX_NOTE {
                        continue;
                    }
                    draft.text().to_string()
                } else {
                    if draft_id.is_some() {
                        continue;
                    }
                    if catalog
                        .notes
                        .as_ref()
                        .is_some_and(|notes| !notes.pdf_candidate(&note))
                    {
                        continue;
                    }
                    let Ok(file) = folder.regular(&note) else {
                        continue;
                    };
                    let Some(text) = read_text(&file) else {
                        continue;
                    };
                    text
                };
                // Parse after the BOM, but reveal in the original UTF-8 buffer.
                let text = source.strip_prefix('\u{feff}').unwrap_or(&source);
                let prefix = source.len() - text.len();
                directory::pdf_mentions(text, &note, target.clone(), |hit| {
                    if sources.cancelled() {
                        return false;
                    }
                    let range = hit.range;
                    out.push(Citation {
                        page: hit.reference.page.saturating_sub(1) as usize,
                        focus: hit.reference.focus.unwrap(),
                        note: note.clone(),
                        draft: draft_id,
                        inode,
                        offset: prefix + range.start,
                        target: target.clone(),
                        label: hit.label.into(),
                        heading: hit.heading.into(),
                        line: hit.line,
                        excerpt: excerpt(&text[..range.start], hit.label, &text[range.end..]),
                    })
                });
            }
            if sources.cancelled() || folder.check().is_err() {
                return None;
            }
            out.rows.sort_by(|a, b| {
                a.page
                    .cmp(&b.page)
                    .then(a.note.cmp(&b.note))
                    .then(a.draft.cmp(&b.draft))
                    .then(a.offset.cmp(&b.offset))
            });
            Some(out)
        }))
    }
}
