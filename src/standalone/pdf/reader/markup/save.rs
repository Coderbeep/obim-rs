use super::super::super::annotations::{Edit, Identity};
use super::*;

impl AppView {
    pub(in crate::standalone::pdf::reader) fn save_pdf_edit(
        &mut self,
        id: EntityId,
        color: Option<usize>,
        comment: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || id != self.editor.entity_id() || self.pdf.writing.is_some() {
            return;
        }
        let Some(reader) = self.pdf.readers.get(&id).filter(|r| r.editable()) else {
            return;
        };
        let (Some(p), Some(layout)) = (&reader.picker, &reader.layout) else {
            return;
        };
        let page = p.page;
        let width = reader.key(layout, page).width;
        let target = p.hit().map(|h| h.id);
        let source = reader.source.clone();
        let fallback = p.boxes.clone();
        let quads = p.mapping.as_ref().and_then(|(text, span)| {
            (target.is_none() || p.preview.is_some())
                .then(|| text.quads(p.preview.unwrap_or(*span), false))
        });
        // Block conflicting file moves and window teardown only while
        // committing. The disk and PDF work never run on GPUI's thread.
        self.busy = true;
        self.pdf.writing = Some(source.clone());
        for reader in self.pdf.readers.values_mut().filter(|r| r.source == source) {
            reader.loading = None;
        }
        let expected = source.clone();
        let job = self.pdf.worker.run(source.clone(), move |book| {
            let quads = if target.is_none() && quads.is_none() {
                Some(book.document.unproject(page, &fallback)?)
            } else {
                quads
            };
            book.commit(
                &expected,
                Edit {
                    page,
                    target,
                    quads,
                    color,
                    comment,
                },
                width,
            )
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                app.pdf.writing = None;
                match result {
                    Ok((new, saved, raster)) => {
                        let key = Key {
                            stamp: new.stamp,
                            access: None,
                            index: page,
                            width,
                        };
                        app.adopt_pdf_edit(id, &source, (new, key, saved, raster), w, cx);
                        w.set_window_edited(app.any_dirty(cx));
                    }
                    Err(e) => {
                        if let Some(reader) =
                            app.pdf.readers.get_mut(&id).filter(|r| r.source == source)
                        {
                            if let Some(p) = &mut reader.picker {
                                p.error = Some(e.to_string());
                                p.preview = None;
                            } else {
                                reader.passage.notice = Some(e.to_string());
                            }
                        }
                        app.check_pdfs(|path| path == source.path, w, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn adopt_pdf_edit(
        &mut self,
        owner: EntityId,
        old: &Source,
        result: (Source, Key, Identity, Raster),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (new, key, saved, raster) = result;
        let saved_comment = self
            .pdf
            .readers
            .get(&owner)
            .is_some_and(|r| r.comment().is_some());
        let edited = raster.highlights.iter().find(|h| h.id == saved).cloned();
        // Keep every pane's independent viewport and search. A revision
        // changes annotations only, so unaffected page images can be reused.
        for file in std::iter::once(&mut self.file)
            .chain(self.tabs.parked.values_mut().map(|d| &mut d.file))
        {
            if let Some(pdf) = &mut file.pdf
                && pdf.source == *old
            {
                pdf.source = new.clone();
            }
        }
        let mut resume = Vec::new();
        for (&id, reader) in self
            .pdf
            .readers
            .iter_mut()
            .filter(|(_, r)| r.source == *old)
        {
            reader.source = new.clone();
            reader.panel.invalidate();
            reader.error = None;
            reader.passage = Passage::default();
            reader.loading = None;
            reader.drag = None;
            reader.selecting = None;
            reader.selection_action = None;
            if id == owner {
                reader.selection = Selection::default();
                if let Some(p) = &mut reader.picker
                    && let Some(h) = &edited
                {
                    let mapping = p
                        .mapping
                        .take()
                        .map(|(text, span)| (text, p.preview.unwrap_or(span)));
                    let hits = if p.hits.is_empty() || p.preview.is_some() {
                        vec![h.clone()]
                    } else {
                        p.hits[p.active] = h.clone();
                        std::mem::take(&mut p.hits)
                    };
                    let index = hits
                        .iter()
                        .position(|mark| mark.id == saved)
                        .unwrap_or_default();
                    *p = Picker::new(key.index, h.quads.clone(), hits, index);
                    p.mapping = mapping;
                }
            } else {
                reader.invalidate_picker();
            }
            if let Some(find) = &mut reader.search
                && find.scanning.take().is_some()
            {
                if reader.mounted {
                    resume.push(id);
                } else {
                    find.paused = true;
                }
            }
        }
        if self
            .pdf
            .rendering
            .as_ref()
            .is_some_and(|(k, _)| k.stamp == old.stamp)
        {
            self.pdf.rendering = None;
        }
        let unchanged = self
            .pdf
            .pages
            .keys()
            .filter(|k| k.stamp == old.stamp && k.index != key.index)
            .copied()
            .collect::<Vec<_>>();
        for old_key in unchanged {
            if let Some(page) = self.pdf.pages.remove(&old_key) {
                self.pdf.pages.insert(
                    Key {
                        stamp: new.stamp,
                        ..old_key
                    },
                    page,
                );
            }
        }
        self.pdf.adopt(key, raster, w);
        for id in resume {
            self.pdf_search(id, false, w, cx);
        }
        // The highlight may have been resized or promoted from a selection.
        // Prepare its actual saved span, including the verified quotation.
        if let Some(reader) = self.pdf.readers.get_mut(&owner)
            && let Some(picker) = reader.picker.take()
        {
            self.open_pdf_picker(owner, picker, w, cx);
        }
        if owner == self.editor.entity_id() {
            w.focus(&self.editor.focus_handle(cx), cx);
        }
        if saved_comment {
            self.flush_workspace(&self.workspace_focus(), cx);
        } else {
            self.schedule_workspace(cx);
        }
    }
}
