//! Passage requests belong to one tab and one file edition. Their tasks
//! are dropped on manual navigation, a newer target or an unmount.
use super::super::geometry::{self, Quad};
use super::*;
use obim_native_editor::markdown::{PdfFocus, PdfReference};

pub(super) struct Hover {
    pub owner: EntityId,
    pub note: Option<std::path::PathBuf>,
    path: std::path::PathBuf,
    page: usize,
    focus: PdfFocus,
}

impl Host {
    pub(super) fn hovered<'a>(
        &'a self,
        reader: &'a Reader,
        index: usize,
        page: &'a Page,
    ) -> Option<&'a [Quad]> {
        let target = self.hover.as_ref()?;
        if target.path != reader.source.path || target.page != index {
            return None;
        }
        match &target.focus {
            PdfFocus::Annotation(reference) => {
                let mut hits = page
                    .highlights
                    .iter()
                    .filter(|h| h.id.reference().as_ref() == Some(reference));
                let first = hits.next()?;
                hits.next().is_none().then_some(first.quads.as_slice())
            }
            PdfFocus::Selection { .. } | PdfFocus::Quote { .. } => reader
                .panel
                .notes
                .quotes
                .get(&index)?
                .iter()
                .find(|quote| quote.focus == target.focus)
                .map(|quote| quote.quads.as_slice()),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(super) enum Target {
    Link(PdfFocus),
    Stored(super::super::annotations::Identity),
}

#[derive(Default)]
pub(super) struct Passage {
    pub request: Option<(usize, Target)>,
    pub probe: bool,
    pub retry: Option<(usize, Target)>,
    pub locating: Option<Task<()>>,
    pub progress: Option<Task<()>>,
    pub slow: bool,
    pub unverified: bool,
    pub linked: Option<(usize, Vec<Quad>)>,
    pub focus: Option<PdfFocus>,
    pub notice: Option<String>,
    pub confirmation: Option<Task<()>>,
}

impl Passage {
    pub fn checking_quote(&self) -> bool {
        matches!(&self.request, Some((_, Target::Link(link))) if link.is_quote())
    }

    /// A file event can race a checked jump, even in a visible split.
    /// Recheck unfinished work against the new edition. For a finished
    /// request discard the old geometry without moving a reader again.
    pub fn replaced(&mut self) {
        let request = self.checking_quote().then(|| self.request.take()).flatten();
        let unverified = request.is_none()
            && (self.unverified || self.focus.as_ref().is_some_and(PdfFocus::is_quote));
        *self = Self {
            request,
            unverified,
            notice: unverified
                .then(|| "The PDF changed. Reopen the quotation to verify it again.".into()),
            ..Self::default()
        };
    }

    pub fn cancel(&mut self) {
        self.request = None;
        self.probe = false;
        self.locating = None;
        self.progress = None;
        self.confirmation = None;
        self.slow = false;
    }

    pub fn message(&self) -> Option<&str> {
        self.notice
            .as_deref()
            .or_else(|| self.slow.then_some("Opening the linked page…"))
            .or_else(|| {
                self.confirmation
                    .is_some()
                    .then_some("Quote and reference copied.")
            })
    }

    pub fn active(&self) -> bool {
        self.request.is_some()
            || self.locating.is_some()
            || self.linked.is_some()
            || self.notice.is_some()
            || self.confirmation.is_some()
    }
}

impl Host {
    pub(in crate::standalone) fn queue_reference(
        &mut self,
        id: EntityId,
        source: &Source,
        reference: PdfReference,
    ) {
        let reader = self
            .readers
            .entry(id)
            .or_insert_with(|| Reader::new(source.clone()));
        // A link can select a parked reader before the next render has
        // applied a group rename. Keep its draft just as prepare_pdfs does.
        if !reader.source.matches_file(source) {
            reader.relocate(source.clone());
        }
        reader.dismiss_picker();
        reader.panel.selected = None;
        reader.selection = Selection::default();
        reader.drag = None;
        reader.selecting = None;
        reader.selection_action = None;
        if let Some(find) = &mut reader.search {
            find.automatic = false;
        }
        reader.passage = Passage {
            // An already visible split can still display the previous file
            // until the workspace watcher delivers its next event.
            probe: reader.mounted
                && reader.info.is_some()
                && reader.loading.is_none()
                && reference.focus.as_ref().is_some_and(PdfFocus::is_quote),
            request: reference.focus.map(|focus| {
                (
                    reference.page.saturating_sub(1) as usize,
                    Target::Link(focus),
                )
            }),
            ..Default::default()
        };
    }
}

impl AppView {
    pub(in crate::standalone) fn pdf_hover(
        &mut self,
        owner: EntityId,
        reference: Option<&PdfReference>,
        cx: &mut Context<Self>,
    ) {
        // Hover can decorate an already visible page. It never schedules a
        // read, travels through navigation history, scrolls or takes focus.
        if reference.is_none() && self.pdf.hover.as_ref().is_none_or(|h| h.owner != owner) {
            return;
        }
        self.pdf.hover = reference.and_then(|reference| {
            let root = self.explorer.root()?;
            self.tabs.position(owner)?;
            let file = self.tab_file(owner);
            let note = if file.draft_in(self.explorer.folder.as_deref()) {
                None
            } else {
                Some(root.join(Self::note_key(file, root)?))
            };
            Some(Hover {
                owner,
                note,
                path: root.join(&reference.path),
                page: reference.page.checked_sub(1)? as usize,
                focus: reference.focus.clone()?,
            })
        });
        cx.notify();
    }

    pub(in crate::standalone) fn pdf_reference(
        &mut self,
        id: EntityId,
        reference: PdfReference,
        cx: &mut Context<Self>,
    ) {
        // An edition-bound link must not move the reader until the worker
        // has verified the source, page, range and text layer.
        if !reference.focus.as_ref().is_some_and(PdfFocus::is_quote) {
            self.pdf_jump(id, reference.page.saturating_sub(1) as usize, cx);
        }
        let Some(file) = self.pdf_file_mut(id) else {
            return;
        };
        let source = file.source.clone();
        self.pdf.queue_reference(id, &source, reference);
        cx.notify();
    }

    pub(super) fn locate_pdf_passage(
        &mut self,
        id: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        // Keep the request until completion or user cancellation so a
        // replacement can resubmit it after discarding the old worker.
        let Some((index, focus)) = reader.passage.request.clone() else {
            return;
        };
        let checked = matches!(&focus, Target::Link(link) if link.is_quote());
        if reader.info.as_ref().is_none_or(|i| index >= i.pages.len()) {
            reader.passage.cancel();
            reader.passage.unverified = checked;
            reader.passage.notice = Some("The linked page is outside this PDF.".into());
            return;
        }
        let retry = match &focus {
            Target::Link(link @ (PdfFocus::Selection { .. } | PdfFocus::Annotation(_))) => {
                Some((index, Target::Link(link.clone())))
            }
            _ => None,
        };
        let source = reader.source.clone();
        let text_page =
            matches!(&focus, Target::Link(f) if f.selection_bounds().is_some()).then_some(index);
        let expected = source.clone();
        let job = self
            .pdf
            .worker
            .run_job(source.clone(), text_page, move |book| {
                let size = book.page_size(index)?;
                match focus {
                    Target::Link(origin) => {
                        let quads = book.locate(index, origin.clone())?;
                        if checked {
                            expected.validate()?;
                        }
                        Ok((size, quads, Some(origin), None))
                    }
                    Target::Stored(id) => {
                        let hit = book.highlight(index, id)?;
                        Ok((size, hit.quads.clone(), None, Some(hit)))
                    }
                }
            });
        // Avoid flashing progress on cached passages. Replacing the request
        // drops its timer along with the native job's receiving task.
        let delay = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(200));
        reader.passage.progress = Some(cx.spawn(async move |app, cx| {
            delay.await;
            let _ = app.update(cx, |app, cx| {
                if let Some(reader) = app.pdf.readers.get_mut(&id)
                    && reader.mounted
                    && reader.passage.locating.is_some()
                {
                    reader.passage.slow = true;
                    cx.notify();
                }
            });
        }));
        reader.passage.locating = Some(cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let Some(file) = app.pdf_file_mut(id) else {
                    return;
                };
                if !source.matches_file(&file.source) {
                    return;
                }
                let position = file.position;
                let Some(reader) = app.pdf.readers.get_mut(&id) else {
                    return;
                };
                if !reader.mounted || reader.source != source {
                    return;
                }
                reader.passage.cancel();
                cx.notify();
                let (size, quads, origin, hit) = match result {
                    Ok(found) => found,
                    Err(e) => {
                        reader.passage.unverified = checked;
                        reader.passage.retry = retry;
                        reader.passage.notice = Some(e.to_string());
                        return;
                    }
                };
                let Some(info) = &mut reader.info else {
                    return;
                };
                // Distant pages initially use an estimated size. Reveal in
                // the true crop box even when rasterization is still queued.
                if info.pages[index] != size {
                    info.pages[index] = size;
                    if let Some(layout) = reader.layout.take() {
                        reader.arrange(layout.viewport, position);
                    }
                }
                let Some(layout) = reader.layout.as_ref() else {
                    return;
                };
                let Some(mut region) = geometry::bounds(&quads) else {
                    reader.passage.retry = retry;
                    reader.passage.notice = Some("The passage is outside the visible page.".into());
                    return;
                };
                let page = layout.rect(index);
                if (region.h * page.h > layout.viewport.height * 0.8
                    || region.w * page.w > layout.viewport.width)
                    && let Some(first) = quads.iter().find_map(|q| q.visible())
                {
                    region = first;
                }
                let next = layout.reveal(index, region);
                reader.passage.linked = Some((index, quads));
                reader.passage.focus = origin;
                app.set_pdf_position(id, next, cx);
                if let Some(hit) = hit
                    && id == app.editor.entity_id()
                {
                    let picker = Picker::new(index, hit.quads.clone(), vec![hit], 0);
                    app.open_pdf_picker(id, picker, w, cx);
                }
            });
        }));
    }
}
