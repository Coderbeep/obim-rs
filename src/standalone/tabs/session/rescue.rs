//! Manual recovery is independent of the last folder. It also covers an
//! explicit command-line launch or an unavailable/old workspace layout.
use super::*;
use crate::standalone::{disk::Recovery, explorer::Store, ui::*};
use std::io;

fn gather(store: &Store, existing: &HashSet<Uuid>) -> io::Result<(Vec<Reopened>, usize)> {
    let mut budget = journal::READ_BUDGET;
    let mut disk = LOAD_BUDGET;
    let mut notes = Vec::new();
    let mut skipped = 0;
    for id in journal::list(store)? {
        if existing.contains(&id) {
            continue;
        }
        if notes.len() == TAB_LIMIT {
            skipped += 1;
            continue;
        }
        let Ok(saved) = journal::Saved::read(store, id, None, &mut budget) else {
            skipped += 1;
            continue;
        };
        let request = Note {
            history: History::default(),
            path: saved.file.path.clone().unwrap_or_default(),
            external_parent: saved.file.parent_id,
            day_parent: None,
            draft: None,
            mirror: false,
            view: Position::default(),
            pdf_comment: None,
        };
        let current = request.read_file(None, &mut disk);
        let mut view = Position::default();
        if media::plain_text(&request.path) {
            view.mode = Mode::Plain;
        }
        let note = saved.reconcile(current, view);
        if note.file.recovery.is_some() {
            notes.push(note);
        } else {
            // Already saved, left behind by a crash after a successful write.
            journal::remove(store, id)?;
        }
    }
    Ok((notes, skipped))
}

impl AppView {
    pub(in crate::standalone) fn recover_drafts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx) || self.tabs.persistence.restoring.is_some() {
            return;
        }
        let store = self.explorer.store.clone();
        let existing = self
            .tabs
            .order()
            .flat_map(|id| {
                std::iter::once(self.tab_file(id).id)
                    .chain(self.pdf.draft(id, cx).map(|draft| draft.id))
            })
            .collect();
        let job = cx
            .background_executor()
            .spawn(async move { gather(&store, &existing) });
        self.busy = true;
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                match result {
                    Ok((notes, skipped)) => app.install_drafts(notes, skipped, w, cx),
                    Err(error) => {
                        Self::error("Couldn’t load drafts", &error.to_string(), w, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_drafts(
        &mut self,
        notes: Vec<Reopened>,
        skipped: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if notes.is_empty() && skipped == 0 {
            let _answer = w.prompt(
                PromptLevel::Info,
                "No other drafts to recover",
                None,
                &["OK"],
                cx,
            );
            return;
        }
        for mut note in notes {
            if self.tabs.order().any(|id| {
                self.tab_file(id).id == note.file.id
                    || self
                        .pdf
                        .draft(id, cx)
                        .is_some_and(|draft| draft.id == note.file.id)
            }) {
                continue;
            }
            // Never replace a live editor or produce two unrelated
            // writers targeting the same note.
            if note
                .file
                .path
                .as_deref()
                .is_some_and(|p| self.tab_by_path(p).is_some())
            {
                note.file.recovery = Some(Recovery::Detached(note.file.name()));
                note.file.path = None;
                note.file.parent_id = None;
                note.file.existed = false;
            }
            self.restore_task_layout(&note.file, note.task_layout);
            self.own_draft(note.file.id);
            self.add_tab((note.file, note.session), true, w, cx);
            self.editor.update(cx, |e, cx| {
                e.set_staged_attachments(note.attachments);
                note.view.apply(e, cx);
                cx.notify();
            });
        }
        if skipped > 0 {
            let detail = format!(
                "Skipped {skipped} unreadable or oversized recovery files. They remain in local storage."
            );
            Self::error("Some drafts couldn’t be opened", &detail, w, cx);
        }
    }

    pub(in crate::standalone) fn editor_with_recovery(
        &self,
        id: EntityId,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let host = cx.weak_entity();
        let editor = PlainTextEditor::with_header(self.tab_editor(id).clone(), move |w, cx| {
            host.update(cx, |app, cx| {
                app.tabs.position(id)?;
                let heading = app.note_heading(id, width, p, w, cx);
                let daily = app.daily_heading(id, width, p, cx);
                let details = app.note_details(id, width, p, w, cx);
                if heading.is_none() && daily.is_none() && details.is_none() {
                    return None;
                }
                Some(
                    column()
                        .w_full()
                        .children(heading)
                        .children(daily)
                        .children(details)
                        .into_any_element(),
                )
            })
            .ok()
            .flatten()
        });
        let recovery = self
            .tab_file(id)
            .recovery
            .as_ref()
            .filter(|_| self.tab_changed(id, cx))
            .map(|reason| self.recovery_banner(id, reason, p, cx));
        if recovery.is_none() {
            return editor.into_any_element();
        }
        column()
            .size_full()
            .children(recovery)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(editor),
            )
            .into_any_element()
    }

    fn recovery_banner(
        &self,
        id: EntityId,
        reason: &Recovery,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let (message, choose) = match reason {
            Recovery::Draft => (
                "Recovered draft".to_owned(),
                self.tab_file(id).path.is_none(),
            ),
            Recovery::Conflict => ("Recovered draft. File changed on disk.".to_owned(), true),
            Recovery::Attachments => ("Save to finish importing attachments".to_owned(), false),
            Recovery::Changed => ("File changed on disk".to_owned(), true),
            Recovery::Unavailable => ("File unavailable. Draft kept.".to_owned(), true),
            Recovery::Detached(name) => (format!("Recovered copy of {name}"), true),
        };
        let label = if choose { "Save As…" } else { "Save" };
        row()
            .flex_shrink_0()
            .w_full()
            .h(px(32.))
            .px(px(12.))
            .gap(px(8.))
            .border_b_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.panel))
            .font_family(metrics::FONT)
            .text_size(px(metrics::DETAIL))
            .child(
                div()
                    .id(("recovered", id.as_u64()))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .tooltip(tip(message.clone(), p))
                    .text_color(rgb(
                        if matches!(
                            reason,
                            Recovery::Conflict | Recovery::Changed | Recovery::Unavailable
                        ) {
                            p.archive
                        } else {
                            p.muted
                        },
                    ))
                    .child(message),
            )
            .when(
                matches!(
                    reason,
                    Recovery::Conflict | Recovery::Changed | Recovery::Unavailable
                ),
                |bar| {
                    let missing = matches!(reason, Recovery::Unavailable);
                    let action = if missing { "Retry" } else { "Review" };
                    bar.child(
                        Button::Ghost
                            .control(
                                ("review-disk", id.as_u64()),
                                if missing {
                                    "Retry reading the note"
                                } else {
                                    "Review external changes"
                                },
                                p,
                            )
                            .text_color(rgb(p.text))
                            .h_auto()
                            .px(px(5.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .child(action)
                            .on_click(cx.listener(move |app, _, w, cx| {
                                if app.editor.entity_id() == id {
                                    if missing {
                                        let path = app.file.path.clone();
                                        app.check_documents(
                                            false,
                                            |p| Some(p) == path.as_deref(),
                                            w,
                                            cx,
                                        );
                                    } else {
                                        app.review_changes(w, cx)
                                    }
                                }
                            })),
                    )
                },
            )
            .child(
                Button::Ghost
                    .text(("save-recovered", id.as_u64()), label, p)
                    .text_color(rgb(p.accent))
                    .h_auto()
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.editor.entity_id() == id && app.can_change_tab(cx) {
                            app.save(choose, None, w, cx);
                        }
                    })),
            )
    }
}

impl AppView {
    // A confirmed reload resets edit history for every peer but keeps each
    // view's independent reading position and tab navigation.
    pub(in crate::standalone) fn reload_views(
        &mut self,
        file: Document,
        session: Session,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let views = self.doc_views(self.editor.entity_id()).collect::<Vec<_>>();
        let shared = views.len() > 1;
        self.tasks.forget_pending(self.explorer.current.as_deref());
        for old in views {
            let current = self.tab_editor(old).read(cx);
            let mut position = Position::capture(
                current,
                self.tab_file(old),
                None,
                self.tab_details(old),
                self.canvases.position(old, cx),
            );
            // After a confirmed discard it is safe to use transient hints
            // from the old text. Never store draft samples in preferences.
            if let Some(hints) = position
                .anchors
                .take()
                .or_else(|| Anchors::capture(&position, current.input.session.snapshot().text()))
            {
                hints.relocate(&mut position, session.snapshot().text());
            }
            let mut view = session.fork_view();
            view.share_view(shared);
            let editor = Self::editor(&file, view, w, cx);
            self.canvases.restore(editor.entity_id(), position.canvas);
            let details = position.restore_details(&file, editor.read(cx));
            editor.update(cx, |e, cx| {
                position.apply(e, cx);
                e.set_dark_mode(self.dark, cx);
            });
            let watcher = Self::watch(&editor, w, cx);
            let id = editor.entity_id();
            let (i, index) = self.tabs.position(old).unwrap();
            self.tabs.transfer_history(old, id);
            let pane = &mut self.tabs.panes[i];
            pane.tabs[index] = id;
            if pane.active == old {
                pane.active = id;
            }
            if old == self.editor.entity_id() {
                self.details = details;
                self.editor = editor;
                self.watcher = watcher;
                self.file = file.clone();
                self.dirty = false;
            } else {
                self.tabs.parked.remove(&old);
                self.tabs.parked.insert(
                    id,
                    Draft {
                        editor,
                        file: file.clone(),
                        details,
                        watcher,
                        dirty: false,
                    },
                );
            }
        }
        self.select_tab(self.editor.entity_id(), true, w, cx);
        self.flush_workspace(&self.workspace_focus(), cx);
    }
}
