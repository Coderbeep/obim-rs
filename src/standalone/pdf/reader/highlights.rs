//! The document list reads the embedded dictionaries on demand. Only the
//! chosen row needs a page transform. A direct dictionary never leaves
//! this edition, even if the user copies its reference from the panel.
mod citations;
use super::super::annotations::{Identity, Summary};
use super::{passage::Target, *};
pub(super) use citations::{Citations, Line};
use obim_native_editor::markdown::{PdfFocus, PdfReference};

#[derive(Default)]
pub(super) struct Panel {
    // Mounted readers project note citations even with the list closed.
    pub open: bool,
    // A compact list takes space above the document instead of covering it.
    pub top_height: f32,
    pub rows: Option<Vec<Summary>>,
    pub notes: Citations,
    pub selected: Option<(usize, Identity)>,
    pub error: Option<String>,
    loading: Option<Task<()>>,
    pub(super) copying: Option<Task<()>>,
}

impl Panel {
    pub fn pending(&self) -> bool {
        self.open && self.rows.is_none() && self.loading.is_none() && self.error.is_none()
    }

    pub fn close(&mut self) {
        self.open = false;
        self.top_height = 0.;
        self.selected = None;
        self.loading = None;
        self.copying = None;
    }

    pub fn invalidate(&mut self) {
        let mut notes = std::mem::take(&mut self.notes);
        notes.invalidate();
        *self = Self {
            open: self.open,
            top_height: self.top_height,
            notes,
            ..Default::default()
        };
    }

    #[cfg(feature = "markdown-check")]
    pub fn busy(&self) -> bool {
        self.pending() || self.loading.is_some() || self.copying.is_some() || self.notes.busy()
    }
}

impl AppView {
    pub(super) fn load_highlights(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        let panel = &mut reader.panel;
        if !panel.open {
            return;
        }
        let source = reader.source.clone();
        let job = self.pdf.worker.run(source.clone(), engine::Book::summaries);
        panel.loading = Some(cx.spawn(async move |app, cx| {
            let result = job.await;
            let _ = app.update(cx, |app, cx| {
                let Some(panel) = app
                    .pdf
                    .readers
                    .get_mut(&id)
                    .filter(|r| r.source == source)
                    .filter(|r| r.panel.open)
                    .map(|r| &mut r.panel)
                else {
                    return;
                };
                panel.loading = None;
                match result {
                    Ok(rows) => {
                        panel.notes.rebuild(&rows);
                        panel.rows = Some(rows);
                    }
                    Err(e) => panel.error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn choose_highlight(
        &mut self,
        id: EntityId,
        index: usize,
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
        if !reader.panel.open || (!copy && reader.comment().is_some()) {
            return;
        }
        if copy {
            reader.cancel_capture();
        }
        let panel = &mut reader.panel;
        let Some(rows) = panel.rows.as_ref() else {
            return;
        };
        let Some(row) = rows.get(index) else {
            return;
        };
        let (page, identity) = (row.page, row.id);
        if copy {
            let Some(root) = self.explorer.root() else {
                return;
            };
            let Some(relative) = reader
                .source
                .path
                .strip_prefix(root)
                .ok()
                .and_then(Path::to_str)
                .map(str::to_owned)
            else {
                return;
            };
            if let Some(reference) = identity.reference()
                && rows
                    .iter()
                    .filter(|r| r.page == page && r.id.object == identity.object)
                    .count()
                    == 1
                && let Some(link) = PdfReference::passage_link(
                    &relative,
                    page as u64 + 1,
                    Some(&PdfFocus::Annotation(reference)),
                )
            {
                cx.write_to_clipboard(ClipboardItem::new_string(link));
                return;
            }
            let source = reader.source.clone();
            let job = self.pdf.worker.run_text(source.clone(), page, move |book| {
                let mark = book.highlight(page, identity)?;
                let text = book.text(page)?;
                Ok(text.covered(&mark.quads).map(|range| text.reference(range)))
            });
            const COPIED_PAGE: &str =
                "Copied a page link. No portable ID or matching text range was available.";
            panel.copying = Some(cx.spawn(async move |app, cx| {
                let focus = job.await.ok().flatten();
                let _ = app.update(cx, |app, cx| {
                    let Some(reader) = app.pdf.readers.get_mut(&id).filter(|r| r.source == source)
                    else {
                        return;
                    };
                    if !reader.panel.open {
                        return;
                    }
                    reader.panel.copying = None;
                    if id != app.editor.entity_id() {
                        return;
                    }
                    if let Some(link) =
                        PdfReference::passage_link(&relative, page as u64 + 1, focus.as_ref())
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(link));
                        if focus.is_none() {
                            reader.passage.notice = Some(COPIED_PAGE.into());
                        }
                        cx.notify();
                    }
                });
            }));
            return;
        }
        reader.selection = Selection::default();
        reader.selecting = None;
        reader.picker = None;
        reader.drag = None;
        panel.selected = Some((page, identity));
        w.focus(&self.editor.focus_handle(cx), cx);
        self.pdf_jump(id, page, cx);
        self.pdf.readers.get_mut(&id).unwrap().passage = Passage {
            request: Some((page, Target::Stored(identity))),
            ..Default::default()
        };
        cx.notify();
    }
}
