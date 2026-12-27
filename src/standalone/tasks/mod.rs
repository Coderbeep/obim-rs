//! Workspace tasks live in the standalone host. Showing a board suspends
//! presentation of the current document without replacing its editor or draft.
pub(super) mod board;
mod edit;
mod floating;
pub(super) mod note;
mod reveal;
mod undo;
mod view;
mod write;
pub(super) use write::PendingLayout;

use super::{AppView, PlainTextEditor, explorer::TaskIndex, ui::reveal_list_item as reveal};
use board::{Filters, Insertion, LayoutChange, Preferences, Projection};
use edit::{Form, Search};
use gpui::{prelude::*, *};
use note::{Change, Check, Key, Stage, Status, TaskNote};
use obim_native_editor::ui::zoom::{self, px};
use obim_native_editor::{Edit, Revision};
use std::{
    collections::{HashMap, HashSet},
    io,
    path::Path,
    sync::Arc,
    time::SystemTime,
};
use view::{Anchors, Insights, Popup};

pub(super) struct Tasks {
    pub shown: bool,
    pub(super) linked_reminders: bool,
    window: Option<floating::TaskWindow>,
    pub focus: FocusHandle,
    index: Arc<TaskIndex>,
    prefs: Preferences,
    view: Projection,
    loaded: bool,
    scanning: bool,
    rollover: Option<Task<()>>,
    calendar_drafts: Option<Vec<(EntityId, Revision)>>,
    queued: bool,
    error: Option<String>,
    pub(super) cursor: Option<Key>,
    hovered: Option<Key>,
    agenda_highlight: Option<(Key, Task<()>)>,
    origin: Option<Box<reveal::BoardOrigin>>,
    created_outside: Option<(Key, String)>,
    undo: Vec<undo::Notice>,
    insights: Insights,
    lanes: [ListState; 4],
    inline_focus: FocusHandle,
    inline_row: std::cell::Cell<Option<(Stage, usize, usize)>>,
    stacked: ListState,
    scroll: ScrollHandle,
    projects: ScrollHandle,
    project_layout: std::cell::Cell<Option<(usize, Pixels)>>,
    day_scroll: ScrollHandle,
    agenda_page: Option<(note::Date, usize)>,
    search: Option<Search>,
    // Search reveals checklists without changing the saved expansion state.
    // An explicit collapse applies to this query until its text changes.
    search_collapsed: Option<(String, HashSet<Key>)>,
    form: Option<Form>,
    // Only the active card owns focus. Other draft fields live with the
    // board until that card is opened again or the board is closed.
    parked: Vec<Form>,
    pending_reveal: Option<Key>,
    pending_create: bool,
    popup: Option<Popup>,
    anchors: Anchors,
    pending_layout: HashMap<uuid::Uuid, Arc<PendingLayout>>,
    recovery: Option<write::ProjectRecovery>,
}

impl Tasks {
    pub fn new(cx: &App) -> Self {
        Self {
            shown: false,
            linked_reminders: false,
            window: None,
            focus: cx.focus_handle(),
            index: Default::default(),
            prefs: Default::default(),
            view: Default::default(),
            loaded: false,
            scanning: false,
            rollover: None,
            calendar_drafts: None,
            queued: false,
            error: None,
            cursor: None,
            hovered: None,
            agenda_highlight: None,
            origin: None,
            created_outside: None,
            undo: Vec::new(),
            insights: Insights::default(),
            lanes: std::array::from_fn(|_| Self::board_list()),
            inline_focus: cx.focus_handle(),
            inline_row: Default::default(),
            stacked: Self::board_list(),
            scroll: ScrollHandle::new(),
            projects: ScrollHandle::new(),
            project_layout: Default::default(),
            day_scroll: ScrollHandle::new(),
            agenda_page: None,
            search: None,
            search_collapsed: None,
            form: None,
            parked: Vec::new(),
            pending_reveal: None,
            pending_create: false,
            popup: None,
            anchors: Anchors::default(),
            pending_layout: HashMap::new(),
            recovery: None,
        }
    }

    fn tag_options(&self, selected: &[String], suggestions: &[String]) -> Vec<String> {
        let mut tags = note::tags(
            self.view
                .ordered
                .iter()
                .flat_map(|t| &t.fields.tags)
                .chain(selected)
                .chain(suggestions)
                .map(String::as_str),
        );
        tags.sort_by_cached_key(|s| s.to_lowercase());
        tags
    }

    pub fn editing(&self) -> bool {
        self.form.is_some()
    }

    // Parked card and subtask editors still own a versioned snapshot.
    // A pairing write would make their drafts stale even without a user edit.
    pub(super) fn draft_paths(&self) -> impl Iterator<Item = Key> + '_ {
        self.parked
            .iter()
            .chain(&self.form)
            .filter_map(|form| form.draft_path().cloned())
    }

    pub(super) fn project_change_pending(&self) -> bool {
        self.recovery.is_some()
    }

    pub fn is_task(&self, path: &Path) -> bool {
        self.index.is_task(path)
    }

    pub fn is_pinned(&self, path: &Path) -> bool {
        self.index.layout.pins.contains(path)
    }

    pub(in crate::standalone) fn subtasks_expanded(&self, path: &Path) -> bool {
        self.prefs.expanded.contains(path)
            || self
                .search_collapsed
                .as_ref()
                .is_some_and(|(_, collapsed)| !collapsed.contains(path))
    }

    pub(in crate::standalone) fn agenda_highlighted(&self, path: &Path) -> bool {
        self.agenda_highlight
            .as_ref()
            .is_some_and(|(key, _)| key.as_ref() == path)
    }

    fn visible_tasks(&self) -> impl Iterator<Item = (usize, usize, &Arc<TaskNote>)> {
        self.view
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !self.prefs.collapsed.contains(&group.stage))
            .flat_map(|(g, group)| {
                group
                    .tasks
                    .iter()
                    .enumerate()
                    .map(move |(i, task)| (g, i, task))
            })
    }

    fn selected_slot(&self) -> Option<(usize, usize)> {
        let path = self.cursor.as_ref()?;
        self.visible_tasks()
            .find(|(_, _, task)| task.path == *path)
            .map(|(g, i, _)| (g, i))
    }

    fn selected(&self) -> Option<Arc<TaskNote>> {
        let (g, i) = self.selected_slot()?;
        Some(self.view.groups[g].tasks[i].clone())
    }

    fn hovered_task(&self) -> Option<Arc<TaskNote>> {
        let path = self.hovered.as_ref()?;
        self.visible_tasks()
            .find(|(_, _, task)| task.path == *path)
            .map(|(_, _, task)| task.clone())
    }

    fn reveal_slot(&self, g: usize, i: usize) {
        let row = self.lane_rows(&self.view.groups[g]).card_row(i);
        let offset: usize = self.view.groups[..g]
            .iter()
            .map(|group| self.lane_rows(group).stacked_count())
            .sum();
        reveal(&self.stacked, offset + row + 1);
        // A cross-project jump to the first card should show which stage
        // it belongs to, even when the stacked list has never measured it.
        if row == 0 && self.origin.is_some() {
            reveal(&self.stacked, offset);
        }
        self.scroll.scroll_to_item(g);
        reveal(&self.lanes[g], row);
    }

    fn reveal_inline_form(&self) {
        if let Some((stage, row, stacked)) = self.inline_row.get() {
            let child = self
                .form
                .as_ref()
                .is_some_and(|form| form.subtask() && form.vacated.is_none());
            // The first pass mounts the header or parent beside the draft.
            // A second pass after layout accounts for tall subtask lists.
            reveal(&self.stacked, stacked - usize::from(row == 0 || child));
            self.scroll.scroll_to_item(stage as usize);
            reveal(&self.lanes[stage as usize], row - usize::from(child));
        }
    }

    fn fit_inline_form(&self) {
        let Some((stage, row, stacked)) = self.inline_row.get() else {
            return;
        };
        let fit = |list: &ListState, index| {
            let view = list.viewport_bounds();
            if view.size.height > gpui::px(0.) {
                match list.bounds_for_item(index) {
                    Some(rect) if rect.top() >= view.top() && rect.bottom() <= view.bottom() => {}
                    Some(rect) if rect.size.height <= view.size.height => {
                        list.scroll_to_reveal_item(index)
                    }
                    _ => list.scroll_to(ListOffset {
                        item_ix: index,
                        offset_in_item: gpui::px(0.),
                    }),
                }
            }
        };
        fit(&self.stacked, stacked);
        fit(&self.lanes[stage as usize], row);
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn lane_bounds(
        &self,
        stage: Stage,
        row: usize,
    ) -> Option<Bounds<Pixels>> {
        self.lanes[stage as usize].bounds_for_item(row)
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn reveal_lane(&self, stage: Stage) {
        self.scroll.scroll_to_item(stage as usize);
        self.lanes[stage as usize].scroll_to(ListOffset::default());
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn layout_help_focus(&self, w: &Window) -> Option<&'static str> {
        self.index.layout_error.as_ref()?;
        let controls = &self.form.as_ref()?.controls;
        if controls.reveal_layout.is_focused(w) {
            Some("Reveal")
        } else if controls.reload_layout.is_focused(w) {
            Some("Reload")
        } else {
            None
        }
    }

    #[cfg(feature = "markdown-check")]
    pub(super) fn stacked_bounds(&self, row: usize) -> Option<Bounds<Pixels>> {
        self.stacked.bounds_for_item(row)
    }

    #[cfg(feature = "markdown-check")]
    pub(super) fn stacked_viewport(&self) -> Bounds<Pixels> {
        self.stacked.viewport_bounds()
    }

    fn reset_scroll(&self) {
        self.scroll.set_offset(Point::default());
        // Replace a pending horizontal reveal from stacked navigation before
        // a different project is displayed at desktop width.
        self.scroll.scroll_to_item(0);
        for list in self.lanes.iter().chain([&self.stacked]) {
            list.scroll_to(ListOffset::default());
        }
    }

    // Both layouts are retained when the window crosses the stacking
    // breakpoint. A watcher update must not jump back to the top of a list.
    fn sync_lists(&self) {
        let mut stacked = 0;
        let mut location = None;
        for group in &self.view.groups {
            let rows = self.lane_rows(group);
            if let Some(row) = rows.inline_row() {
                location = Some((group.stage, row, stacked + 1 + row));
            }
            sync_list(&self.lanes[group.stage as usize], rows.count());
            stacked += rows.stacked_count();
        }
        sync_list(&self.stacked, stacked);

        // A virtual list normally unmounts offscreen items. Keep the focused
        // form mounted in both layouts, and detach its old row on a move.
        let previous = self.inline_row.replace(location);
        if previous != location {
            let register = |list: &ListState, row: usize, active: bool| {
                if row < list.item_count() {
                    list.splice_focusable(
                        row..row + 1,
                        [active.then(|| self.inline_focus.clone())],
                    );
                }
            };
            for (slot, active) in [(previous, false), (location, true)] {
                if let Some((stage, row, stacked)) = slot {
                    register(&self.stacked, stacked, active);
                    register(&self.lanes[stage as usize], row, active);
                }
            }
            if previous.is_some() && location.is_some() {
                self.reveal_inline_form();
            }
        }
    }

    pub(super) fn forget_board_drafts(&mut self) {
        self.restore_board();
        self.prefs.revealed_project = None;
        self.insights = Insights::default();
        self.parked.clear();
    }

    fn dismiss(&mut self) {
        self.window = None;
        self.shown = false;
        self.created_outside = None;
        self.hovered = None;
        self.agenda_highlight = None;
        if self.origin.is_none() {
            self.search_collapsed = None;
        }
        self.project_layout.set(None);
        self.popup = None;
        self.form = None;
        // A tab switch hides the board while its drafts still belong to it.
        self.pending_reveal = None;
        self.pending_create = false;
        self.error = None;
    }
}

// Recheck the civil day after travel or a wall-clock change without
// rescanning or notifying the view every minute. Wake at midnight itself
// when possible. A missing midnight falls back to the bounded recheck.
fn day_check<Tz: chrono::TimeZone>(now: chrono::DateTime<Tz>) -> (note::Date, std::time::Duration) {
    let day = now.date_naive();
    let limit = std::time::Duration::from_secs(60);
    let delay = day
        .succ_opt()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .and_then(|t| t.and_local_timezone(now.timezone()).earliest())
        .and_then(|t| (t - now).to_std().ok())
        .filter(|delay| !delay.is_zero())
        .unwrap_or(limit)
        .min(limit);
    (day, delay)
}

fn sync_list(list: &ListState, length: usize) {
    let old = list.item_count();
    let common = old.min(length);
    if old != length {
        list.splice(common..old, length - common);
    }
    if common > 0 {
        list.remeasure_items(0..common);
    }
}

impl AppView {
    pub(in crate::standalone) fn calendar_day(&self) -> note::Date {
        self.tasks
            .prefs
            .calendar_day
            .filter(|day| board::calendar_date(*day))
            .or_else(|| self.task_day(self.editor.entity_id()))
            .unwrap_or_else(note::today)
    }

    /// Keep a single discovery subscription for the board and Calendar.
    /// Editor changes only reproject live drafts, never trigger a disk walk.
    pub(super) fn sync_calendar_tasks(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.calendar_visible()
            || self.explorer.folder.is_none()
            || self.explorer.opening.is_some()
            || self.restoring_workspace()
        {
            self.tasks.calendar_drafts = None;
            if !self.tasks.shown {
                self.tasks.rollover = None;
            }
            return;
        }
        let drafts = self
            .workspace_notes()
            .filter_map(|(path, id)| {
                let snapshot = self.tab_editor(id).read(cx).input.session.snapshot();
                // Editing ordinary prose cannot affect the calendar, unless the
                // draft has just removed a task header present on disk.
                if !self.tasks.index.is_task(&path)
                    && !snapshot
                        .text()
                        .chunks()
                        .next()
                        .is_some_and(|chunk| note::possible_header(chunk.as_bytes()))
                {
                    return None;
                }
                self.tab_changed(id, cx).then_some((id, snapshot.revision))
            })
            .collect::<Vec<_>>();
        let first = self.tasks.calendar_drafts.is_none();
        if self.tasks.calendar_drafts.as_ref() == Some(&drafts) {
            return;
        }
        self.tasks.calendar_drafts = Some(drafts);
        if first {
            self.tasks.prefs.calendar_day = Some(self.calendar_day());
            self.refresh_tasks(w, cx);
        } else if self.tasks.loaded {
            self.project_tasks(cx);
        }
    }

    // A calendar marker is only a discovery hint. Opening the day still
    // verifies its directory and file with the normal daily-note reader.
    pub(super) fn has_daily_note(&self, day: note::Date) -> bool {
        let path = self.explorer.daily_directory.join(format!("{day}.md"));
        self.tasks.index.contains_note(&path)
    }

    pub(super) fn tasks_for_folder(
        &mut self,
        same_root: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bind_task_agent();
        let mut next = Tasks::new(cx);
        next.shown = self.tasks.shown;
        next.prefs = self.explorer.task_preferences();
        if same_root {
            next.cursor = self.tasks.saved_cursor();
            // A new folder handle invalidates scans, but the live drafts
            // still own their deferred order and pin changes.
            next.pending_layout = std::mem::take(&mut self.tasks.pending_layout);
            next.recovery = self.tasks.recovery.take();
        }
        // A folder transition may have started before a Calendar draft was
        // edited. Retain the old generation for copying, never for saving.
        if self
            .tasks
            .form
            .as_ref()
            .is_some_and(|form| form.authored(cx))
        {
            next.form = self.tasks.form.take();
        }
        self.tasks = next;
        self.bind_reminders(w, cx);
        if let Some(form) = &self.tasks.form {
            form.items[0].1.update(cx, |field, cx| field.focus(w, cx));
        } else if self.tasks.shown {
            self.focus_tasks(w, cx);
        }
        if self.tasks.shown {
            self.refresh_tasks(w, cx);
        }
    }

    pub(super) fn task_document_opened(&mut self) {
        self.tasks.dismiss();
    }

    pub(super) fn jump_to_check(&mut self, target: Check, cx: &mut Context<Self>) {
        Self::jump_in_view(&self.editor, target, cx);
    }

    pub(super) fn jump_in_view(editor: &Entity<PlainTextEditor>, target: Check, cx: &mut App) {
        let checks = note::checklist(&editor.read(cx).input.text());
        let mut candidates = checks
            .iter()
            .filter(|c| c.text == target.text && c.depth == target.depth);
        let first = candidates.next();
        if let Some(item) = checks.iter().find(|c| **c == target).or_else(|| {
            if candidates.next().is_none() {
                first
            } else {
                None
            }
        }) {
            editor.update(cx, |editor, cx| editor.go_to_offset(item.at, cx));
        }
    }

    pub(super) fn focus_tasks(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        w.focus(&self.tasks.focus, cx);
        cx.notify();
    }

    pub(super) fn toggle_tasks(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tasks.floating() {
            self.finish_task_window(false, w, cx);
            return;
        }
        if self.busy || self.tasks.editing() {
            return;
        }
        self.cancel_creation(w, cx);
        self.explorer.cancel_open();
        if self.tasks.shown {
            self.tasks.dismiss();
            self.return_to_editor(w, cx);
        } else {
            self.tasks.shown = true;
            self.focus_tasks(w, cx);
            if self.tasks.loaded {
                self.project_tasks(cx);
                if let Some((g, i)) = self.tasks.selected_slot() {
                    self.tasks.reveal_slot(g, i);
                }
            }
            self.refresh_tasks(w, cx);
        }
    }

    /// The folder handle is also the generation token. Coalesce watcher
    /// notifications, but always read again after a write during a slow scan.
    pub(super) fn refresh_tasks(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !(self.tasks.board_visible()
            || self.calendar_visible()
            || self.tasks.capturing()
            || self.reminders.enabled())
            || self.explorer.opening.is_some()
        {
            return;
        }
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        // Derive due buckets from the local calendar, including DST. Both
        // surfaces share this timer until hidden or the folder changes.
        if self.tasks.rollover.is_none() && (self.tasks.board_visible() || self.calendar_visible())
        {
            let mut last_day = note::today();
            self.tasks.rollover = Some(cx.spawn_in(w, async move |app, cx| {
                loop {
                    let (day, delay) = day_check(chrono::Local::now());
                    if day != last_day {
                        last_day = day;
                        if app
                            .update(cx, |app, cx| {
                                if app.tasks.loaded {
                                    app.project_tasks(cx);
                                } else {
                                    cx.notify();
                                }
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    cx.background_executor().timer(delay).await;
                }
            }));
        }
        if self.tasks.scanning {
            self.tasks.queued = true;
            return;
        }
        self.tasks.scanning = true;
        let previous = self.tasks.index.clone();
        let job = cx.background_executor().spawn(async move {
            let result = folder.scan_tasks(&previous);
            (folder, result)
        });
        cx.spawn_in(w, async move |app, cx| {
            let (folder, result) = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if !app
                    .explorer
                    .folder
                    .as_ref()
                    .is_some_and(|root| Arc::ptr_eq(root, &folder))
                {
                    return;
                }
                let state = &mut app.tasks;
                state.scanning = false;
                let queued = std::mem::take(&mut state.queued);
                let create = std::mem::take(&mut state.pending_create);
                match result {
                    Ok(index) => {
                        // Files renames invalidate the visible projection but retain the
                        // last saved index. A moved task still needs a pairing update.
                        let sync = app.reminders.inputs_changed(&state.index, &index);
                        state.loaded = true;
                        state.index = Arc::new(index);
                        let transient = state.form.as_ref().is_some_and(|form| {
                            form.temporary_focus(w, cx)
                                || (state.index.layout_error.is_none() && form.layout_focused(w))
                        });
                        if app.tasks.board_visible()
                            || app.calendar_visible()
                            || app.tasks.capturing()
                        {
                            app.project_tasks(cx);
                        }
                        if sync {
                            app.queue_reminder_sync(w, cx);
                        }
                        // A disappearing card closes its picker. Restoring
                        // the card or fixing the layout removes recovery actions.
                        // Keep key events with the draft when focus would be lost.
                        if transient
                            && !app.busy
                            && let Some(form) = &app.tasks.form
                            && !form.temporary_focus(w, cx)
                        {
                            if form.vacated.is_some() {
                                w.focus(&form.controls.recovery, cx);
                            } else {
                                w.focus(&form.items[0].1.focus_handle(cx), cx);
                            }
                        }
                        if create
                            && app.tasks.board_visible()
                            && app.tasks.focus.is_focused(w)
                            && !app.tasks.popup_open()
                            && !app.tasks.editing()
                        {
                            app.new_board_task(w, cx);
                        }
                    }
                    Err(e) => state.error = Some(format!("Couldn’t load tasks. {e}")),
                }
                if queued {
                    app.refresh_tasks(w, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn live_tasks(&self, index: &TaskIndex, cx: &App) -> Vec<Arc<TaskNote>> {
        let mut notes = index.notes.clone();
        // A dirty draft may have gained or lost its type in any tab.
        for (path, id) in self
            .workspace_notes()
            .filter(|(_, id)| self.tab_changed(*id, cx))
        {
            notes.retain(|t| t.path != path);
            let editor = self.tab_editor(id).read(cx);
            if editor.input.session.snapshot().len_bytes() <= note::MAX_BYTES
                && let Some(task) = note::parse(path, &editor.input.text(), SystemTime::now())
            {
                notes.insert(0, Arc::new(task));
            }
        }
        notes
    }

    fn project_tasks(&mut self, cx: &mut Context<Self>) {
        let notes = self.live_tasks(&self.tasks.index, cx);
        let state = &mut self.tasks;
        if !state.board_visible() {
            // A draft can move between projects during an edit. Reconcile
            // board selection only when the board is actually shown again.
            state.view = Projection::workspace(notes, &state.index.layout);
            self.reconcile_editor_choices(cx);
            cx.notify();
            return;
        }
        let previous = state.selected_slot();
        let previous_editor = state.inline_path().and_then(|_| {
            state.view.groups.iter().find_map(|group| {
                state
                    .lane_rows(group)
                    .inline_position()
                    .map(|row| (group.stage, row))
            })
        });
        let today = note::today();
        state.view = Projection::build(notes, &state.index.layout, &mut state.prefs, today);
        state.bind_moved_drafts();
        let query = &state.prefs.filters.search;
        if query.trim().is_empty() {
            state.search_collapsed = None;
        } else if state
            .search_collapsed
            .as_ref()
            .is_none_or(|(previous, _)| previous != query)
        {
            state.search_collapsed = Some((query.clone(), HashSet::new()));
        }
        state.insights.refresh(
            &state.view,
            &state.index.layout,
            state.prefs.task_panel,
            today,
        );
        let recovering = state.inline_recovery();
        state.reconcile_inline_form(previous_editor);
        state.sync_lists();
        if recovering && !state.inline_recovery() {
            state.reveal_inline_form();
        }
        // A refresh begun before creation may complete first. Keep the
        // request until the new path appears in this folder's task index.
        if state
            .pending_reveal
            .as_ref()
            .is_some_and(|path| state.is_task(path))
        {
            state.cursor = state.pending_reveal.take();
        }
        // Restore only the same file, never another card at the old index.
        // Leave the scroll offset alone on ordinary watcher refreshes.
        if let Some((g, i)) = state.selected_slot() {
            if !state.inline_form() && previous != Some((g, i)) {
                state.reveal_slot(g, i);
            }
        } else {
            state.cursor = None;
        }
        self.reconcile_editor_choices(cx);
        cx.notify();
    }

    fn update_view(&mut self, cx: &mut Context<Self>) {
        self.tasks.popup = None;
        self.tasks.cursor = None;
        self.tasks.agenda_highlight = None;
        self.tasks.hovered = None;
        self.tasks.pending_reveal = None;
        self.tasks.reset_scroll();
        // An empty pre-scan index would replace the restored project with Inbox.
        if self.tasks.loaded {
            self.project_tasks(cx);
        }
        self.save_task_preferences();
    }

    fn save_task_preferences(&mut self) {
        if let Err(e) = self
            .explorer
            .save_task_preferences(&self.tasks.saved_view())
        {
            self.tasks.error = Some(format!("Couldn’t save task preferences. {e}"));
        }
    }

    fn open_task(
        &mut self,
        task: &TaskNote,
        target: Option<Check>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tasks.popup = None;
        self.tasks.cursor = Some(task.path.clone());
        if self
            .tasks
            .search
            .as_ref()
            .is_some_and(|s| s.field.read(cx).has_focus(w))
        {
            self.save_task_preferences();
        }
        self.open_task_editor(task.path.clone(), target, w, cx);
    }

    /// Use the minimal UTF-8 replacement so selections in the unchanged body
    /// travel with the source.
    fn task_edit(before: &str, after: &str) -> Edit {
        let start = before
            .chars()
            .zip(after.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        let tail = before[start..]
            .chars()
            .rev()
            .zip(after[start..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        Edit::new(
            start..before.len() - tail,
            &after[start..after.len() - tail],
        )
    }
}
