//! A pane owns an editor, the document ID owns content and save decisions.
//! Navigation (including selection, find, folds, mode and scroll) stays local.
use super::*;
use crate::standalone::disk::Recovery;
use std::collections::HashSet;

impl AppView {
    pub(in crate::standalone) fn doc_views(
        &self,
        id: EntityId,
    ) -> impl Iterator<Item = EntityId> + '_ {
        let doc = self.tab_file(id).id;
        self.tabs
            .order()
            .filter(move |&other| self.tab_file(other).id == doc)
    }

    pub(in crate::standalone) fn shared_tab(&self, id: EntityId) -> bool {
        self.doc_views(id).any(|other| other != id)
    }

    pub(in crate::standalone) fn tab_importing(&self, id: EntityId, cx: &App) -> bool {
        self.doc_views(id)
            .any(|view| self.tab_editor(view).read(cx).importing_files())
    }

    pub(in crate::standalone) fn document_tabs(&self) -> impl Iterator<Item = EntityId> + '_ {
        let mut seen = HashSet::new();
        let current = self.editor.entity_id();
        self.tabs.order().filter(move |&id| {
            let doc = self.tab_file(id).id;
            if doc == self.file.id {
                id == current
            } else {
                seen.insert(doc)
            }
        })
    }

    pub(super) fn restore_sharing(&self, cx: &mut App) {
        let mut seen = HashSet::new();
        let shared: HashSet<_> = self
            .tabs
            .order()
            .filter_map(|id| {
                let doc = self.tab_file(id).id;
                (!seen.insert(doc)).then_some(doc)
            })
            .collect();
        for id in self
            .tabs
            .order()
            .filter(|&id| shared.contains(&self.tab_file(id).id))
        {
            self.tab_editor(id)
                .update(cx, |e, _| e.input.session.share_view(true));
        }
    }

    pub(in crate::standalone) fn publish_views(
        &mut self,
        owner: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if owner != self.editor.entity_id() && !self.tabs.parked.contains_key(&owner) {
            return;
        }
        let source = self.tab_editor(owner);
        if !source.read(cx).input.session.has_view_change() {
            return;
        }
        let peers: Vec<_> = self.doc_views(owner).filter(|id| *id != owner).collect();
        if peers.is_empty() {
            source.update(cx, |e, _| e.input.session.share_view(false));
            return;
        }
        let (change, attachments) = source.update(cx, |e, _| {
            (
                e.input.session.take_view_change().unwrap(),
                e.staged_attachments(),
            )
        });
        for id in peers {
            let editor = self.tab_editor(id).clone();
            let result = editor.update(cx, |e, cx| {
                e.receive_view_change(&change, attachments.clone(), cx)
            });
            if result.is_err() {
                // A late independent operation raced another view. Retain both
                // versions, giving the diverged view its own Save As target.
                let label = self.tab_file(id).name();
                let mut detached = Document::blank().0;
                detached.recovery = Some(Recovery::Detached(label));
                if id == self.editor.entity_id() {
                    self.file = detached;
                    self.details = Default::default();
                    self.dirty = true;
                } else {
                    let draft = self.tabs.parked.get_mut(&id).unwrap();
                    draft.file = detached;
                    draft.details = Default::default();
                    draft.dirty = true;
                }
                self.tabs.assign_untitled(id);
                editor.update(cx, |e, cx| {
                    e.input.session.share_view(false);
                    e.set_note_path(None, cx);
                    cx.notify()
                });
                if id == self.editor.entity_id() {
                    self.show_document(w, cx);
                    self.sync_explorer(false, w, cx);
                }
                Self::error(
                    "Two views changed at once",
                    "Both edits are open. Use Save As to keep the separate copy.",
                    w,
                    cx,
                );
                cx.notify();
            }
        }
    }

    /// Propagate a confirmed Save, Save As, move or link repair. A document
    /// operation is performed once, even if several panes show the note.
    pub(in crate::standalone) fn publish_file(
        &mut self,
        id: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.publish_views(id, w, cx);
        let file = self.tab_file(id).clone();
        let views: Vec<_> = self.doc_views(id).collect();
        self.tabs.track_title(id, &file);
        for &peer in &views {
            if let Some(history) = self.tabs.history.get_mut(&peer) {
                history.skip_current(file.location());
            }
            let editor = self.tab_editor(peer).clone();
            let dirty = file.dirty(&editor.read(cx).input.session.snapshot())
                || editor.read(cx).importing_files();
            let mut view = file.clone();
            if let (Some(pdf), Some(old)) = (&mut view.pdf, &self.tab_file(peer).pdf) {
                pdf.position = old.position;
            }
            if peer == self.editor.entity_id() {
                self.file = view;
                self.dirty = dirty;
            } else {
                let draft = self.tabs.parked.get_mut(&peer).unwrap();
                draft.file = view;
                draft.dirty = dirty;
            }
            if let Some(number) = self.tabs.untitled.get(&id).copied() {
                self.tabs.untitled.insert(peer, number);
            } else {
                self.tabs.untitled.remove(&peer);
            }
            if peer != id {
                editor.update(cx, |e, cx| {
                    e.input.session.close_history_group();
                    e.set_note_path(file.path.as_deref(), cx);
                    cx.notify();
                });
            }
        }
    }

    pub(in crate::standalone) fn copy_to_active_pane(
        &mut self,
        source: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (pane, index) = self.tabs.position(self.editor.entity_id()).unwrap();
        self.copy_view(source, Placement::Insert(pane, index + 1), w, cx);
    }

    /// An explicit new-tab gesture creates another independent view even
    /// when the requested file is already open in the receiving pane.
    pub(in crate::standalone) fn append_live_tab(
        &mut self,
        source: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (pane, _) = self.tabs.position(self.editor.entity_id()).unwrap();
        let at = self.tabs.panes[pane].tabs.len();
        self.fork_tab_view(source, Placement::Insert(pane, at), w, cx);
    }

    pub(in crate::standalone) fn next_pane_index(&self) -> usize {
        self.tabs.position(self.editor.entity_id()).unwrap().0 + 1
    }

    pub(in crate::standalone) fn open_in_new_pane(
        &mut self,
        id: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tasks.shown || !self.can_change_tab(cx) {
            return;
        }
        let Some((pane, _)) = self.tabs.position(id) else {
            return;
        };
        if !self.tabs.can_split() {
            Self::error(
                "There isn’t room for another pane",
                "Widen the window or collapse a sidebar and try again.",
                w,
                cx,
            );
            return;
        }
        self.copy_view(id, Placement::Split(pane + 1), w, cx)
    }

    pub(in crate::standalone) fn copy_view(
        &mut self,
        source: EntityId,
        target: Placement,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.position(source).is_none() || self.busy || self.tasks.editing() {
            return;
        }
        match target {
            Placement::Split(at) if !self.tabs.can_split() || at > self.tabs.panes.len() => return,
            Placement::Insert(i, at) => {
                let Some(pane) = self.tabs.panes.get(i) else {
                    return;
                };
                if at > pane.tabs.len() {
                    return;
                }
                if let Some(&id) = pane
                    .tabs
                    .iter()
                    .find(|&&id| self.tab_file(id).id == self.tab_file(source).id)
                {
                    self.select_tab(id, true, w, cx);
                    return;
                }
            }
            _ => {}
        }
        self.fork_tab_view(source, target, w, cx);
    }

    /// The floating task and the original pane need distinct editor entities
    /// even when Calendar was opened on the task itself.
    pub(in crate::standalone) fn fork_active_task(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self.editor.entity_id();
        if let Some((pane, index)) = self.tabs.position(source)
            && !self.busy
            && !self.tasks.editing()
        {
            self.fork_tab_view(source, Placement::Insert(pane, index + 1), w, cx);
        }
    }

    fn fork_tab_view(
        &mut self,
        source: EntityId,
        target: Placement,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.publish_views(source, w, cx);
        let file = self.tab_file(source).clone();
        let (session, mode, frontmatter_source, top, staged) =
            self.tab_editor(source).update(cx, |e, _| {
                e.input.session.share_view(true);
                (
                    e.input.session.fork_view(),
                    e.mode(),
                    e.frontmatter_source(),
                    e.scroll_position(),
                    e.staged_attachments(),
                )
            });
        let dirty = file.dirty(&session.snapshot());
        let selection = session.selections().clone();
        let editor = Self::editor(&file, session, w, cx);
        editor.update(cx, |e, cx| {
            e.input.session.share_view(true);
            e.set_staged_attachments(staged);
            e.set_dark_mode(self.dark, cx);
            e.set_mode(mode, cx);
            if frontmatter_source {
                e.set_frontmatter_source(true, cx);
            }
            let session = &mut e.input.session;
            let _ = session.select_many(session.snapshot().revision, selection);
            e.restore_scroll_position(top.0, top.1);
        });
        let watcher = Self::watch(&editor, w, cx);
        let id = editor.entity_id();
        if let Some(number) = self.tabs.untitled.get(&source).copied() {
            self.tabs.untitled.insert(id, number);
        }
        self.tabs.parked.insert(
            id,
            Draft {
                file,
                editor,
                details: Default::default(),
                watcher,
                dirty,
            },
        );
        match target {
            Placement::Split(at) => self.tabs.panes.insert(at, Pane::new(id)),
            Placement::Insert(i, at) => self.tabs.panes[i].tabs.insert(at, id),
        }
        self.select_tab(id, true, w, cx);
    }
}
