//! Each pane shows one editor. The focused note owns the host commands. A move
//! changes presentation order only. All commands address a stable editor ID.
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod grid;
pub(super) use grid::{FileDrop, PaneGrid};
mod header;
mod navigation;
mod panes;
pub(super) use panes::{GAP, MIN_COLUMN, Placement};
mod session;
mod shared;
use panes::Pane;
pub(super) use session::{Direction, Focus, PreparedWorkspace};
mod view;
use super::*;
use obim_native_editor::{
    Revision,
    ui::context_menu::{ContextMenu, MenuTrigger},
};
use std::{collections::HashMap, mem};

pub(super) const HEIGHT: f32 = 40.;
pub(super) const LOCATION_HEIGHT: f32 = 40.;

#[derive(Clone, Copy)]
pub(super) enum Decision {
    Note {
        document: uuid::Uuid,
        revision: Revision,
        recover: bool,
    },
    DiscardComment(pdf::CommentDraft),
}

pub(super) struct Draft {
    pub file: Document,
    pub editor: Entity<PlainTextEditor>,
    pub details: properties::Details,
    pub(super) watcher: [Subscription; 5],
    pub dirty: bool,
}

impl Draft {
    pub fn changed(&self, cx: &App) -> bool {
        let e = self.editor.read(cx);
        e.importing_files() || self.file.dirty(&e.input.session.snapshot())
    }
}

#[derive(Clone)]
pub(super) struct ClosedView {
    origin: EntityId,
    pane: uuid::Uuid,
    parent: Option<(u64, u64)>,
    empty_day: bool,
    position: session::Position,
    history: session::History,
}

// Task Board is a single workspace tab. It shares the file reopen order
// without taking a snapshot of the editor that happens to be behind it.
enum ClosedTab {
    Document(PathBuf, Box<ClosedView>),
    Board,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuTriggerOwner {
    AllTabs(EntityId),
    KeyboardTabs(EntityId),
    File(EntityId),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CloseTarget {
    Document(EntityId),
    Board,
}

pub(super) struct Tabs {
    pub panes: Vec<Pane>,
    pub pane_area: ui::HitBox,
    pub persistence: session::Persistence,
    pub parked: HashMap<EntityId, Draft>,
    pub board: bool,
    history: HashMap<EntityId, session::History>,
    pub(super) navigating: HashMap<EntityId, u64>,
    closed: Vec<ClosedTab>,
    close_placeholder: Option<EntityId>,
    untitled: HashMap<EntityId, usize>,
    focus: FocusHandle,
    combined: std::cell::Cell<bool>,
    resize: Option<grid::Resize>,
    menu: Option<ContextMenu<view::Action>>,
    menu_owner: Option<MenuTriggerOwner>,
    middle_press: Option<CloseTarget>,
    drag: Option<view::Drag>,
}

impl Tabs {
    pub fn new(id: EntityId, file: &Document, cx: &App) -> Self {
        let mut tabs = Self {
            panes: vec![Pane::new(id)],
            pane_area: Default::default(),
            persistence: session::Persistence::default(),
            parked: HashMap::new(),
            history: HashMap::new(),
            navigating: HashMap::new(),
            closed: Vec::new(),
            close_placeholder: None,
            untitled: HashMap::new(),
            board: false,
            focus: cx.focus_handle(),
            combined: Default::default(),
            resize: None,
            menu: None,
            menu_owner: None,
            middle_press: None,
            drag: None,
        };
        tabs.track_title(id, file);
        tabs
    }

    // Give each draft a stable number independent of order and active tab.
    pub fn track_title(&mut self, id: EntityId, file: &Document) {
        if file.location().is_some() || file.sample {
            self.untitled.remove(&id);
        } else {
            self.assign_untitled(id);
        }
    }

    pub fn assign_untitled(&mut self, id: EntityId) {
        if !self.untitled.contains_key(&id) {
            let number = (1..)
                .find(|n| !self.untitled.values().any(|v| v == n))
                .unwrap();
            self.untitled.insert(id, number);
        }
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn menu_bounds(&self, label: &str) -> Bounds<Pixels> {
        self.menu
            .as_ref()
            .and_then(|menu| menu.item_bounds(label))
            .unwrap_or_else(|| panic!("Missing menu row {label}"))
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some() || self.resize.is_some()
    }
    pub fn cancel(&mut self) {
        self.drag = None;
        self.resize = None;
        self.menu = None;
        self.menu_owner = None;
        self.middle_press = None;
    }
    pub fn find(&self, path: &Path) -> Option<EntityId> {
        // The foreground and its pane are checked by tab_by_path first.
        // In the other panes prefer the visible reader, then tab order.
        self.panes.iter().find_map(|pane| {
            std::iter::once(pane.active)
                .chain(pane.tabs.iter().copied().filter(|&id| id != pane.active))
                .find(|id| {
                    self.parked
                        .get(id)
                        .is_some_and(|draft| draft.file.resource() == Some(path))
                })
        })
    }

    fn remember(
        &mut self,
        file: &Document,
        editor: &PlainTextEditor,
        details: &properties::Details,
        id: EntityId,
        canvas: Option<canvas::Viewport>,
    ) {
        if let Some(path) = file
            .location()
            .filter(|_| file.existed || file.empty_day.is_some())
        {
            let view = ClosedView {
                origin: id,
                pane: self.pane(id).id,
                parent: file.parent_id,
                empty_day: file.empty_day.is_some(),
                position: session::Position::capture(editor, file, None, details, canvas),
                history: self.history.remove(&id).unwrap_or_default(),
            };
            self.remember_closed(ClosedTab::Document(path.to_owned(), Box::new(view)));
        }
    }

    fn remember_closed(&mut self, tab: ClosedTab) {
        // Distinct views can share a file, but own different destinations,
        // selections and histories. Only the pinned board is a singleton.
        if matches!(tab, ClosedTab::Board) {
            self.closed
                .retain(|entry| !matches!(entry, ClosedTab::Board));
        }
        self.closed.push(tab);
        if self.closed.len() > 20 {
            self.closed.remove(0);
        }
    }

    pub fn remap_closed(&mut self, root: &Path, map: impl Fn(&Path) -> Option<PathBuf>) {
        for history in self.history.values_mut() {
            history.remap(root, &map);
        }
        self.closed.retain_mut(|entry| {
            let ClosedTab::Document(p, view) = entry else {
                return true;
            };
            view.history.remap(root, &map);
            let Ok(key) = p.strip_prefix(root) else {
                return true;
            };
            let Some(after) = map(key) else { return false };
            if after != key {
                *p = root.join(after);
                use std::os::unix::fs::MetadataExt;
                view.parent = p.parent().and_then(|dir| {
                    let metadata = std::fs::symlink_metadata(dir).ok()?;
                    metadata
                        .is_dir()
                        .then_some((metadata.dev(), metadata.ino()))
                });
            }
            true
        });
    }
}

impl AppView {
    pub(super) fn current_name(&self) -> String {
        self.tab_name(self.editor.entity_id())
    }

    fn tab_name(&self, id: EntityId) -> String {
        match self.tabs.untitled.get(&id) {
            Some(&n) if n > 1 => format!("Untitled {n}.md"),
            _ => self.tab_file(id).name(),
        }
    }

    pub(super) fn forget_pending_edit(&mut self, file: &Document) {
        let key = file
            .path
            .as_deref()
            .and_then(|path| path.strip_prefix(self.explorer.root()?).ok());
        self.tasks.forget_pending(key);
    }

    pub(super) fn any_dirty(&self, cx: &App) -> bool {
        self.changed(cx)
            || self.tabs.parked.values().any(|d| d.changed(cx))
            || self.tabs.order().any(|id| self.pdf.draft(id, cx).is_some())
    }

    pub(super) fn can_change_tab(&self, cx: &App) -> bool {
        !self.busy
            && !self.calendar.modal()
            && !self.chrome.export_open()
            && self.editor.read(cx).input.marked().is_none()
            && !self.tasks.editing()
            && !self.explorer.is_mutating()
            && !self.explorer.menu_open()
            && !self.tasks.popup_open()
            && !self.tabs.menu_open()
            && self.explorer.name_field().is_none()
            && !self.inspector.arranging()
            && !self.editor.read(cx).context_menu_open(cx)
            && !cx.has_active_drag()
    }

    pub(super) fn save_label(&self) -> String {
        if let Some(path) = &self.file.path
            && self.tabs.parked.values().any(|d| {
                d.file.id != self.file.id
                    && d.file.path.as_deref().and_then(Path::file_name) == path.file_name()
            })
        {
            return path.display().to_string();
        }
        self.current_name()
    }

    pub(super) fn tab_by_path(&self, path: &Path) -> Option<EntityId> {
        if self.file.resource() == Some(path) {
            Some(self.editor.entity_id())
        } else {
            self.tabs
                .pane(self.editor.entity_id())
                .tabs
                .iter()
                .copied()
                .find(|&id| self.tab_file(id).resource() == Some(path))
                .or_else(|| self.tabs.find(path))
        }
    }

    pub(super) fn tab_for_note(&self, path: &Path) -> Option<EntityId> {
        if self.tabs.parked.is_empty() {
            return None;
        }
        self.tab_by_path(&self.explorer.root()?.join(path))
            .filter(|&id| id != self.editor.entity_id())
    }

    pub(super) fn open_note_id(&self, path: &Path) -> Option<EntityId> {
        if self.explorer.current.as_deref() == Some(path) {
            Some(self.editor.entity_id())
        } else {
            self.tab_for_note(path)
        }
    }

    /// The floating task owns input. Its original column keeps displaying
    /// the previous document, including its loaded image or PDF pages.
    pub(super) fn pane_content(&self, column: usize) -> EntityId {
        self.tasks
            .task_background(self.tabs.active_in(column, self.editor.entity_id()))
    }

    pub(super) fn tab_changed(&self, id: EntityId, cx: &App) -> bool {
        if id == self.editor.entity_id() {
            self.changed(cx)
        } else {
            self.tabs.parked[&id].changed(cx)
        }
    }

    pub(super) fn tab_editor(&self, id: EntityId) -> &Entity<PlainTextEditor> {
        if id == self.editor.entity_id() {
            &self.editor
        } else {
            &self.tabs.parked[&id].editor
        }
    }

    pub(super) fn tab_file(&self, id: EntityId) -> &Document {
        if id == self.editor.entity_id() {
            &self.file
        } else {
            &self.tabs.parked[&id].file
        }
    }

    pub(super) fn tab_details(&self, id: EntityId) -> &properties::Details {
        if id == self.editor.entity_id() {
            &self.details
        } else {
            &self.tabs.parked[&id].details
        }
    }

    // Keep the form, its text fields and subscriptions with their live view.
    // Replacing or closing the view drops them along with the editor.
    fn swap_tab(&mut self, id: EntityId) {
        let Some(mut slot) = self.tabs.parked.remove(&id) else {
            return;
        };
        mem::swap(&mut self.details, &mut slot.details);
        mem::swap(&mut self.editor, &mut slot.editor);
        mem::swap(&mut self.file, &mut slot.file);
        mem::swap(&mut self.watcher, &mut slot.watcher);
        mem::swap(&mut self.dirty, &mut slot.dirty);
        self.tabs.parked.insert(slot.editor.entity_id(), slot);
    }

    pub(super) fn select_tab(
        &mut self,
        id: EntityId,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tabs.activate(id) {
            return;
        }
        self.explorer.cancel_open();
        self.tabs.cancel();
        self.inspector.stop_drag();
        if self.editor.entity_id() != id {
            self.editor.update(cx, |e, cx| e.leave_drop(cx));
            self.swap_tab(id);
            self.refresh_property_values(cx);
        }
        self.show_document(w, cx);
        self.sync_explorer(reveal, w, cx);
        self.task_document_opened();
        cx.notify();
    }

    pub(super) fn add_tab(
        &mut self,
        (file, session): (Document, Session),
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_tab_with_view((file, session), None, reveal, w, cx);
    }

    pub(super) fn add_tab_with_view(
        &mut self,
        (file, session): (Document, Session),
        view: Option<ClosedView>,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = file.resource().and_then(|path| self.tab_by_path(path)) {
            if let Some(view) = view {
                // A competing navigation reached the destination during our read.
                self.reopen_live_view(id, view, w, cx);
            } else {
                self.select_tab(id, reveal, w, cx);
            }
            return;
        }
        self.install_tab((file, session), view, None, reveal, w, cx);
    }

    fn reopen_live_view(
        &mut self,
        source: EntityId,
        view: ClosedView,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if view.parent.is_none() || self.tab_file(source).parent_id != view.parent {
            Self::error(
                "Couldn’t reopen the tab",
                "The original folder has changed. Check the open file before continuing.",
                w,
                cx,
            );
            return;
        }
        self.publish_views(source, w, cx);
        let document = self.fork_live_view(source, cx);
        self.install_tab(document, Some(view), Some(source), true, w, cx);
    }

    fn install_tab(
        &mut self,
        (mut file, session): (Document, Session),
        mut view: Option<ClosedView>,
        peer: Option<EntityId>,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = self.editor.entity_id();
        let reuse_placeholder = view.is_some() && self.can_reuse_close_placeholder(cx);
        let (mut pane, current) = self.tabs.position(origin).expect("active editor");
        // Opening a resource always appends to the receiving pane. Only a
        // native scratch tab belongs immediately after the current editor.
        let mut index = if file.location().is_some() {
            self.tabs.panes[pane].tabs.len()
        } else {
            current + 1
        };
        if let Some(view) = &mut view {
            // A new close may have overtaken this read. Consume only the
            // requested entry, and ignore stale results after a move or switch.
            let Some(closed) = self.tabs.closed.iter().position(|entry| {
                matches!(entry, ClosedTab::Document(path, old)
                    if old.origin == view.origin && Some(path.as_path()) == file.location())
            }) else {
                return;
            };
            self.tabs.closed.remove(closed);
            // Panes can move, change selection or disappear between close
            // and reopen. Only choose the destination after the read succeeds.
            if let Some(original) = self.tabs.panes.iter().position(|pane| pane.id == view.pane) {
                pane = original;
            }
            index = self.tabs.panes[pane].tabs.len();
            if let Some(pdf) = &mut file.pdf {
                pdf.position = view.position.pdf.unwrap_or_default();
            }
            view.position.relocate(&session);
        }
        let editor = Self::editor(&file, session, w, cx);
        let id = editor.entity_id();
        let mut details = properties::Details::default();
        if let Some(peer) = peer {
            let staged = self.tab_editor(peer).read(cx).staged_attachments();
            editor.update(cx, |e, _| e.set_staged_attachments(staged));
        }
        if let Some(ClosedView {
            position,
            mut history,
            ..
        }) = view
        {
            if file.is_text() {
                self.canvases.restore(id, position.canvas);
                details = position.restore_details(&file, editor.read(cx));
                editor.update(cx, |editor, cx| position.apply(editor, cx));
            }
            history.skip_current(file.location());
            self.tabs.history.insert(id, history);
        }
        let watcher = Self::watch(&editor, w, cx);
        let dirty = file.dirty(&editor.read(cx).input.session.snapshot());
        self.tabs.parked.insert(
            id,
            Draft {
                file,
                editor,
                details,
                watcher,
                dirty,
            },
        );
        if reuse_placeholder {
            self.tabs.replace(origin, id);
        } else {
            self.tabs.panes[pane].tabs.insert(index, id);
        }
        self.select_tab(id, reveal, w, cx);
        if reuse_placeholder {
            self.tabs.forget(origin);
        }
    }

    // Test the fallback at read completion. A user-created blank or a
    // placeholder edited and then undone is still an intentional draft.
    fn can_reuse_close_placeholder(&self, cx: &App) -> bool {
        let id = self.editor.entity_id();
        let editor = self.editor.read(cx);
        self.tabs.close_placeholder == Some(id)
            && self.tabs.neighbor(id).is_none()
            && self.file.location().is_none()
            && !self.changed(cx)
            && self.can_change_tab(cx)
            && !self.details.has_pending_input()
            && !self.tabs.navigating.contains_key(&id)
            && editor.input.session.snapshot().revision == Revision(0)
            && !editor.input.session.is_read_only()
            && editor.mode() == EditorMode::Markdown
    }

    pub(super) fn new_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.can_change_tab(cx) {
            self.add_tab(Document::blank(), true, w, cx);
        }
    }

    pub(super) fn cycle_tab(&mut self, back: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx) {
            return;
        }
        let order: Vec<_> = self.tabs.order().collect();
        let n = order.len() + usize::from(self.tabs.board);
        let i = if self.tasks.shown {
            n - 1
        } else {
            order
                .iter()
                .position(|&id| id == self.editor.entity_id())
                .unwrap()
        };
        let next = if back { (i + n - 1) % n } else { (i + 1) % n };
        if let Some(id) = order.get(next).copied() {
            self.select_tab(id, true, w, cx);
        } else if !self.tasks.shown {
            self.toggle_tasks(w, cx);
        }
    }

    pub(super) fn close_active_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx) {
            return;
        }
        if self.tasks.floating() {
            self.finish_task_window(false, w, cx);
        } else if self.tasks.shown {
            self.close_board(w, cx);
        } else {
            self.close_tab(self.editor.entity_id(), w, cx);
        }
    }

    fn close_board(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.tabs.board && !self.tasks.shown {
            return;
        }
        if self.tasks.shown {
            self.toggle_tasks(w, cx);
        }
        if self.tasks.shown {
            return;
        }
        self.tasks.forget_board_drafts();
        self.tabs.board = false;
        self.tabs.remember_closed(ClosedTab::Board);
        cx.notify();
    }

    fn close_tab(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx) || self.tabs.position(id).is_none() {
            return;
        }
        let shared = self.shared_tab(id);
        if shared && self.tab_editor(id).read(cx).importing_files() {
            Self::error(
                "A file is still being imported",
                "Wait for the attachment to appear before closing this view.",
                w,
                cx,
            );
            return;
        }
        if let Some(draft) = self.tabs.parked.get(&id)
            && self.pdf.draft(id, cx).is_none()
            && (shared || !draft.changed(cx))
        {
            let removed = self.tabs.parked.remove(&id).unwrap();
            self.tabs.remember(
                &removed.file,
                removed.editor.read(cx),
                &removed.details,
                id,
                self.canvases.position(id, cx),
            );
            if !shared {
                self.forget_pending_edit(&removed.file);
            }
            self.tabs.forget(id);
            self.tabs.reveal(self.editor.entity_id());
            self.bind_resources(cx);
            w.set_window_edited(self.any_dirty(cx));
            cx.notify();
            return;
        }
        if self.tasks.shown || self.editor.entity_id() != id {
            self.select_tab(id, true, w, cx);
        }
        self.transition(Next::CloseTab, w, cx);
    }

    pub(super) fn confirm_comment_close(
        &mut self,
        id: EntityId,
        draft: super::pdf::CommentDraft,
        next: Next,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut name = self.tab_file(id).name();
        if self.shared_tab(id) {
            name.push_str(&format!(", pane {}", self.tabs.position(id).unwrap().0 + 1));
        }
        let response = w.prompt(
            PromptLevel::Warning,
            &format!("Discard the unsaved PDF comment in “{name}”?"),
            Some("Cancel to keep editing. Discard removes the local recovery copy."),
            &[
                PromptButton::cancel("Cancel"),
                PromptButton::new("Discard Comment"),
            ],
            cx,
        );
        self.busy = true;
        cx.spawn_in(w, async move |app, cx| {
            let discard = matches!(response.await, Ok(1));
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                cx.notify();
                if !discard
                    || app.tabs.position(id).is_none()
                    || app.pdf.draft(id, cx) != Some(draft)
                {
                    return;
                }
                if let Next::CloseMany {
                    keep,
                    mut accepted,
                    focus,
                } = next
                {
                    // Decisions remain provisional until every prompt succeeds.
                    accepted.push(Decision::DiscardComment(draft));
                    app.resume_close(keep, accepted, focus, w, cx);
                } else if app.editor.entity_id() == id {
                    app.pdf.discard_comment(id);
                    app.remove_current(w, cx);
                    app.flush_workspace(&app.workspace_focus(), cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn remove_current(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let id = self.editor.entity_id();
        let shared = self.shared_tab(id);
        self.tabs.remember(
            &self.file,
            self.editor.read(cx),
            &self.details,
            id,
            self.canvases.position(id, cx),
        );
        if let Some(next) = self.tabs.neighbor(id) {
            self.select_tab(next, true, w, cx);
            let old = self.tabs.parked.remove(&id).unwrap();
            if !shared {
                self.forget_pending_edit(&old.file);
            }
            self.tabs.forget(id);
            self.tabs.reveal(next);
            if !shared && old.changed(cx) {
                self.flush_workspace(&self.workspace_focus(), cx);
            }
            w.set_window_edited(self.any_dirty(cx));
        } else {
            self.present(Document::blank(), None, true, w, cx);
            if self.editor.entity_id() != id {
                self.tabs.close_placeholder = Some(self.editor.entity_id());
            }
        }
        cx.notify();
    }

    pub(super) fn can_reopen_tab(&self) -> bool {
        self.tabs.closed.iter().rev().any(|entry| match entry {
            ClosedTab::Document(_, _) => true,
            ClosedTab::Board => !self.tabs.board && !self.tasks.shown,
        })
    }

    pub(super) fn reopen_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx) {
            return;
        }
        while let Some(entry) = self.tabs.closed.last() {
            let ClosedTab::Document(path, view) = entry else {
                if self.tabs.board || self.tasks.shown {
                    // The user opened the board independently of Reopen.
                    self.tabs.closed.pop();
                    continue;
                }
                if !self.tasks.floating() {
                    self.toggle_tasks(w, cx);
                    if self.tasks.shown {
                        self.tabs.board = true;
                        self.tabs.closed.pop();
                    }
                }
                return;
            };
            let open_day = if view.empty_day {
                self.tabs.order().find(|&id| {
                    let file = self.tab_file(id);
                    file.empty_day.as_ref() == Some(path) && file.parent_id == view.parent
                })
            } else {
                None
            };
            if let Some(id) = open_day {
                let path = path.clone();
                self.tabs.closed.pop();
                self.select_tab(id, true, w, cx);
                self.check_days(&|p| p == path, w, cx);
                return;
            }
            if let Some(id) = self.tab_by_path(path) {
                self.reopen_live_view(id, *view.clone(), w, cx);
                return;
            }
            // Keep the entry available if the read fails or is superseded.
            if !view.empty_day
                && let Some(relative) = self.explorer.linked_note(path)
            {
                // A symlink could have replaced the old file or its parent.
                // Reopen through the same rooted reader as Files.
                let target = Some(OpenAt::NewTab(Some(view.clone())));
                self.cancel_creation(w, cx);
                self.explorer.cancel_open();
                self.read_note(relative, true, target, None, w, cx);
                return;
            }
            self.read_closed_location(path.clone(), *view.clone(), w, cx);
            return;
        }
    }

    // Closing a set asks once per dirty revision. Discard is provisional:
    // cancelling a later prompt leaves even previously declined drafts open.
    pub(super) fn close_many(
        &mut self,
        keep: Option<EntityId>,
        accepted: Vec<Decision>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resume_close(keep, accepted, self.workspace_focus(), w, cx);
    }

    pub(super) fn resume_close(
        &mut self,
        keep: Option<EntityId>,
        accepted: Vec<Decision>,
        focus: Focus,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tasks.editing() {
            return;
        }
        if keep.is_some_and(|id| self.tabs.position(id).is_none()) {
            return;
        }
        if accepted.is_empty() && keep.is_none() {
            self.drain_autosaves(w, cx);
        }
        let current = self.editor.entity_id();
        let mut affected: Vec<_> = if let Some(id) = keep {
            self.tabs.pane(id).tabs.clone()
        } else {
            self.tabs.order().collect()
        };
        if let Some(index) = affected.iter().position(|&id| id == current) {
            affected[..=index].rotate_right(1);
        }
        if keep.is_some()
            && affected.iter().any(|&id| {
                keep != Some(id)
                    && self.shared_tab(id)
                    && self.tab_editor(id).read(cx).importing_files()
            })
        {
            Self::error(
                "A file is still being imported",
                "Wait for the attachment to appear before closing these views.",
                w,
                cx,
            );
            return;
        }
        // Comments belong to a view, even when another pane keeps the PDF.
        if let Some((id, draft)) = affected
            .iter()
            .copied()
            .filter(|id| Some(*id) != keep)
            .filter_map(|id| self.pdf.draft(id, cx).map(|draft| (id, draft)))
            .find(|(_, draft)| {
                !accepted
                    .iter()
                    .any(|d| matches!(d, Decision::DiscardComment(choice) if choice == draft))
            })
        {
            self.confirm_comment_close(
                id,
                draft,
                Next::CloseMany {
                    keep,
                    accepted,
                    focus,
                },
                w,
                cx,
            );
            return;
        }
        let dirty = affected
            .iter()
            .copied()
            .filter(|&id| {
                keep != Some(id)
                    && (keep.is_none()
                        || !self
                            .doc_views(id)
                            .any(|peer| Some(peer) == keep || !affected.contains(&peer)))
            })
            .find(|&id| {
                let e = self.tab_editor(id).read(cx);
                let note = e.input.session.snapshot();
                (e.importing_files() || self.tab_file(id).dirty(&note))
                    && !accepted
                        .iter()
                        .any(|d| matches!(d, Decision::Note{ document,revision,.. } if *document == self.tab_file(id).id && *revision == note.revision))
            });
        if let Some(id) = dirty {
            self.cancel_creation(w, cx);
            if id != current || self.tasks.shown {
                self.select_tab(id, true, w, cx);
            }
            self.transition(
                Next::CloseMany {
                    keep,
                    accepted,
                    focus,
                },
                w,
                cx,
            );
        } else if let Some(id) = keep {
            self.select_tab(id, true, w, cx);
            if self.tabs.panes.len() == 1 && self.tabs.board {
                // The pinned board comes first. Reopen the last document
                // closed by this batch before bringing the board back.
                self.close_board(w, cx);
            }
            // Prompt order can change as different drafts receive focus.
            // Record the successful closes in the pane's display order.
            for other in self.tabs.pane(id).tabs.clone() {
                if other == id {
                    continue;
                }
                let shared = self.shared_tab(other);
                if let Some(draft) = self.tabs.parked.remove(&other) {
                    self.tabs.remember(
                        &draft.file,
                        draft.editor.read(cx),
                        &draft.details,
                        other,
                        self.canvases.position(other, cx),
                    );
                    if !shared {
                        self.forget_pending_edit(&draft.file);
                    }
                    self.tabs.forget(other);
                }
            }
            self.tabs.reveal(id);
            if !accepted.is_empty() {
                self.flush_workspace(&self.workspace_focus(), cx);
            }
            w.set_window_edited(self.any_dirty(cx));
            cx.notify();
        } else {
            let discard = accepted
                .iter()
                .filter_map(|d| match d {
                    Decision::Note {
                        document,
                        recover: false,
                        ..
                    } => Some(*document),
                    Decision::DiscardComment(draft) => Some(draft.id),
                    _ => None,
                })
                .collect();
            if !self.flush_decisions(&focus, &discard, cx) {
                Self::error(
                    if accepted
                        .iter()
                        .any(|d| matches!(d, Decision::Note { recover: true, .. }))
                    {
                        "Couldn’t keep draft changes"
                    } else {
                        "Couldn’t remove the local draft"
                    },
                    self.explorer.workspace_error.as_deref().unwrap_or_default(),
                    w,
                    cx,
                );
                cx.notify();
                return;
            }
            w.remove_window();
        }
    }
}
