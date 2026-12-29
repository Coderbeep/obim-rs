//! Present shared citation results and navigate to the correct editor.
use super::AppView;
use crate::standalone::{Document, tabs::Placement};
use gpui::{App, Context, EntityId, Window};
use obim_native_editor::{Session, zoom};
use obim_search::{CitationScan, MAX_NOTE, ReferenceTarget};
use std::{path::Path, sync::Arc};

pub(in crate::standalone) use super::references::ReferenceVersion as CitationVersion;
pub(in crate::standalone) use obim_search::Citation;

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
        let (version, sources) =
            CitationVersion::begin(self, ReferenceTarget::Pdf(target), previous, cx);
        Some((version, async move {
            let catalog = catalog.await?;
            sources.citations(folder.as_ref(), &catalog)
        }))
    }
}
