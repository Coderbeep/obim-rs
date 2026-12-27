use super::*;
use explorer::Extraction;

impl AppView {
    pub(in crate::standalone) fn can_extract_selection(&self, cx: &App) -> bool {
        self.can_insert_template(cx)
            && !self.details.has_pending_input()
            && self.editor.read(cx).can_extract_text()
            && self.file.parent_id.is_some()
            && self.explorer.current.as_ref().is_some_and(|path| {
                !knap::is_template(path)
                    && self
                        .explorer
                        .root()
                        .is_some_and(|root| Self::note_key(&self.file, root).as_ref() == Some(path))
            })
    }

    // A background note can retain selected text while a Find field or
    // inspector input owns the Edit menu. Commands must use the control
    // that owned focus when its sheet opened, including on revalidation.
    pub(in crate::standalone) fn can_offer_extraction(&self, w: &Window, cx: &App) -> bool {
        let editor = self.editor.read(cx);
        let owns_focus = self.chrome.sheet.as_ref().map_or_else(
            || editor.has_focus(w) && !editor.find_has_focus(w, cx),
            |sheet| sheet.previous.as_ref() == Some(&editor.focus_handle(cx)),
        );
        owns_focus && self.can_extract_selection(cx)
    }

    pub(in crate::standalone) fn extract_selection(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.can_offer_extraction(w, cx) {
            self.show_sheet(Kind::Extract, w, cx);
        } else {
            Self::error(
                "Select text to extract",
                "Select one passage up to 256 KiB in the body of a saved, editable workspace note.",
                w,
                cx,
            );
        }
    }

    fn same_selection(&self, owner: EntityId, cx: &App) -> bool {
        self.compose_current(owner)
            && self.can_extract_selection(cx)
            && self.chrome.sheet.as_ref().is_some_and(|s| {
                let input = &self.editor.read(cx).input.session;
                s.kind == Kind::Extract
                    && input.snapshot().revision == s.revision
                    && input.selections() == &s.selection
            })
    }

    pub(super) fn publish_selection(
        &mut self,
        owner: EntityId,
        title: String,
        visit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.same_selection(owner, cx) {
            self.compose_error(
                "The selection changed. Close this dialog and select the passage again.",
                w,
                cx,
            );
            return;
        }
        let folder = self.explorer.folder.clone().unwrap();
        let source = self.explorer.current.as_deref().unwrap().to_path_buf();
        let editor = self.editor.read(cx);
        let input = Extraction {
            reserved: self.reserved_note_names(&folder.path.join(source.parent().unwrap())),
            source,
            parent: self.file.parent_id.unwrap(),
            selection: editor.input.range(),
            snapshot: editor.input.session.snapshot(),
            staged: editor.staged_attachments(),
            saved: self.file.saved.clone(),
            title,
        };
        let revision = input.snapshot.revision;
        self.explorer.cancel_open();
        self.busy = true;
        cx.notify();
        let job = cx
            .background_executor()
            .spawn(async move { input.publish(&folder) });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                cx.notify();
                let mut note = match result {
                    Ok(published) => published,
                    Err(error) => {
                        if app.compose_current(owner) { app.compose_error(error, w, cx); }
                        return;
                    }
                };
                let linked = app.same_selection(owner, cx)
                    && app.open_note_id(&note.path).is_none()
                    && note.edit.take().is_some_and(|edit| app.editor.update(cx, |ed, cx| {
                        ed.apply_host_edit(revision, edit, cx).is_ok()
                    }));
                if app.compose_current(owner) {
                    app.dismiss_commands(w, cx);
                    app.return_to_editor(w, cx);
                }
                app.rescan(false, w, cx);
                if linked {
                    app.composed(note, visit, w, cx);
                } else {
                    Self::error("Note created without replacing the selection",
                        &format!("Check {}. A note or the selection changed. The original text was kept.", note.path.display()), w, cx);
                }
            });
        }).detach();
    }
}
