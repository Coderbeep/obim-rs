//! Shared keyboard-driven picker for Quick Open and Move to folder.
mod backlinks;
pub(in crate::standalone) use backlinks::{Backlink, BacklinkScan, BacklinkVersion};
mod citations;
mod references;
pub(in crate::standalone) use citations::{Citation, CitationVersion};
mod draft;
use draft::Draft;
mod engine;
mod index;
mod preview;
pub(in crate::standalone) mod property;
mod ranking;
mod relevance;
mod scope;
mod trigrams;
use super::{
    AppView, Item, Kind,
    directory::{self, Destination},
    tasks::Status,
};
use crate::standalone::{OpenAt, PlainTextEditor, filename_lowercase, ui};
pub(super) use engine::body_start;
use engine::{Index, Query};
use gpui::{prelude::*, *};
pub(super) use index::Library;
pub(in crate::standalone) use index::NoteFilter;
use obim_native_editor::ui::zoom::px;
use preview::Progress;
pub(super) use scope::NoteScope;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Notes,
    Images,
    Pdfs,
}
impl Filter {
    pub const VALUES: [Self; 4] = [Self::All, Self::Notes, Self::Images, Self::Pdfs];
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Notes => "Notes",
            Self::Images => "Images",
            Self::Pdfs => "PDFs",
        }
    }
    fn admits(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Notes => kind == Kind::Note,
            Self::Images => kind == Kind::Image,
            Self::Pdfs => kind == Kind::Pdf,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Match {
    Recent,
    Direct,
    Fuzzy,
    Content(String),
    Both(String),
    Yaml(String),
    Property(String),
    Day(String),
    Folder,
}

impl Match {
    pub fn excerpt(&self) -> Option<&str> {
        match self {
            Self::Content(s) | Self::Both(s) | Self::Yaml(s) | Self::Property(s) | Self::Day(s) => {
                Some(s)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Hit {
    pub item: Item,
    pub status: Status,
    pub matched: Match,
}

impl Hit {
    pub fn label(&self) -> String {
        if self.item.path.as_os_str().is_empty() {
            "Workspace root".into()
        } else {
            self.item.label()
        }
    }
}

pub(super) fn can_move(items: &[Item], target: &Path) -> bool {
    items.iter().any(|item| item.path.parent() != Some(target))
        && !items.iter().any(|item| {
            item.kind.branch() && target.starts_with(&item.path)
                || item.kind == Kind::Pdf
                    && target.ancestors().any(|p| {
                        p.extension().is_some_and(|s| s == "notes")
                            && p.with_extension("") == item.path.as_ref()
                    })
        })
}

// Keep work and input for one request together. Replacing it, closing the
// picker or changing folders cancels both its delay and its background scan.
#[derive(Default)]
struct Pending {
    cancel: Arc<AtomicBool>,
    delay: Option<Task<()>>,
    content_delay: Option<Task<()>>,
    progress: Progress,
    navigation: Vec<String>,
    accept: Option<OpenMode>,
    keep_selection: bool,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy)]
pub(super) enum OpenMode {
    Current,
    NewTab,
    // Option-Return keeps the native shortcut for finding a live view,
    // opening alongside the current tab only for an unopened result.
    PreferExisting,
}

enum Listing {
    Loading,
    Recent,
    Results(String),
}

// Keep text input and IME ownership with the query. A keyboard cursor on the
// toolbar can be activated with Space or Return, or dismissed just by typing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ToolbarTarget {
    Category(Filter),
    HideCompleted,
}

impl ToolbarTarget {
    fn adjacent(self, backwards: bool) -> Option<Self> {
        let index = match self {
            Self::Category(filter) => filter as usize,
            Self::HideCompleted => Filter::VALUES.len(),
        };
        let next = if backwards {
            index.checked_sub(1)?
        } else {
            index + 1
        };
        if next == Filter::VALUES.len() {
            Some(Self::HideCompleted)
        } else {
            Filter::VALUES.get(next).copied().map(Self::Category)
        }
    }
}

enum Request {
    Edit,
    Refresh,
    OpenOrFilter,
}

pub(super) struct Picker {
    pub opening: ui::QuickFade,
    #[cfg(feature = "markdown-check")]
    pub bounds: ui::HitBox,
    pub field: Entity<PlainTextEditor>,
    pub moving: Vec<Item>,
    pub filter: Filter,
    pub scope: Option<NoteScope>,
    pub toolbar: Option<ToolbarTarget>,
    pub hide_done: bool,
    query: String,
    pending: Option<Pending>,
    // The title, results, selection and highlights belong to one page, first
    // the weighted filenames, then the merged index for the same query.
    shown: Listing,
    pub results: Vec<Hit>,
    pub cursor: usize,
    pub scroll: ListState,
    pub warning: Option<String>,
    pub highlight: Option<regex::Regex>,
    previous: Option<FocusHandle>,
    parent: Option<crate::standalone::chrome::Sheet>,
    index: Option<Index>,
    _subscription: Subscription,
}

impl super::Explorer {
    /// Share Quick Open's filename walk without waiting for content indexing.
    /// Callers must still validate the selected entry when they open it.
    pub(in crate::standalone) fn indexed_note_paths(
        &self,
        matches: fn(&Path) -> bool,
    ) -> impl Future<Output = BTreeMap<Arc<Path>, Option<u64>>> + Send + use<> {
        let catalog = self.library.catalog();
        async move {
            let Some(index) = catalog.await else {
                return BTreeMap::new();
            };
            index
                .items
                .iter()
                .filter(|item| item.kind == Kind::Note && matches(&item.path))
                .map(|item| (item.path.clone(), item.inode))
                .collect()
        }
    }

    pub(in crate::standalone) fn return_to_commands(
        &mut self,
        sheet: crate::standalone::chrome::Sheet,
    ) {
        if let Some(picker) = &mut self.picker
            && !picker.moving.is_empty()
        {
            picker.parent = Some(sheet);
        }
    }
    pub(in crate::standalone) fn picker_open(&self) -> bool {
        self.picker.is_some()
    }

    pub(in crate::standalone) fn picker_can_switch(&self, cx: &App) -> bool {
        self.picker.as_ref().is_some_and(|p| {
            p.field.read(cx).input.marked().is_none() && !p.field.read(cx).context_menu_open(cx)
        })
    }
}

impl Picker {
    pub fn has_parent_actions(&self) -> bool {
        self.parent.is_some()
    }

    pub fn searching(&self) -> bool {
        self.pending.is_some()
    }

    fn showing_progress(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.progress != Progress::Waiting)
    }

    pub fn has_query(&self) -> bool {
        !self.query.is_empty()
    }

    pub fn match_ranges(&self, text: &str) -> Vec<std::ops::Range<usize>> {
        match &self.shown {
            Listing::Results(query) if !query.is_empty() => {
                ui::search::ranges_with(text, query, filename_lowercase)
            }
            _ => Vec::new(),
        }
    }

    pub fn scope_result_count(&self) -> Option<usize> {
        (self.scope.is_some() && self.query.trim().is_empty() && self.rows_ready())
            .then(|| self.index.as_ref()?.scope_count())
            .flatten()
            .filter(|&count| count == 0 || !self.results.is_empty())
    }

    pub fn status(&self) -> (Option<usize>, &'static str) {
        if self.showing_progress() {
            return (None, "Searching contents");
        }
        match &self.shown {
            Listing::Loading => (None, ""),
            Listing::Recent => (None, "Recently opened"),
            Listing::Results(_) => {
                let count = self.scope_result_count().unwrap_or(self.results.len());
                (Some(count), if count == 1 { "result" } else { "results" })
            }
        }
    }

    pub fn empty_label(&self) -> &'static str {
        match &self.shown {
            Listing::Loading => "Searching…",
            Listing::Recent => "No recent files",
            Listing::Results(_) if !self.moving.is_empty() => "No matching folders",
            Listing::Results(_) => "No matches",
        }
    }

    pub fn section_label(&self, narrow: bool) -> &'static str {
        if narrow && self.showing_progress() {
            return "Searching contents";
        }
        match self.shown {
            Listing::Recent => "Recent",
            Listing::Results(_) => "Best matches",
            Listing::Loading => "Searching…",
        }
    }

    pub fn empty_copy(&self) -> (String, &'static str) {
        if self.showing_progress() {
            return (
                "Searching your notes…".into(),
                "Filename results appear first while note contents are still being checked.",
            );
        }
        let hidden = "Completed tasks are hidden. Turn off the filter to include them.";
        match &self.shown {
            Listing::Loading => (self.empty_label().into(), ""),
            Listing::Recent if self.hide_done => (self.empty_label().into(), hidden),
            Listing::Recent if self.filter != Filter::All => (
                format!("No recent {}", self.filter.name().to_lowercase()),
                "Try another file type or start typing to search this folder.",
            ),
            Listing::Recent => (
                "Find anything in your workspace".into(),
                "Search by filename, folder path, or words inside a note.",
            ),
            Listing::Results(_) if self.scope.as_ref().is_some_and(NoteScope::days) => (
                "No past daily notes found".into(),
                if self.hide_done {
                    hidden
                } else {
                    "Try a longer period or a shorter search. Only existing days in your daily notes folder are included."
                },
            ),
            Listing::Results(_) if self.scope.is_some() => (
                "No matching notes".into(),
                if self.hide_done {
                    hidden
                } else {
                    "Change the property filter or try a shorter search."
                },
            ),
            Listing::Results(_) if !self.moving.is_empty() => (
                self.empty_label().into(),
                "Try a different folder name or path.",
            ),
            Listing::Results(query) => (
                if query.is_empty() {
                    self.empty_label().into()
                } else {
                    format!("No matches for “{query}”")
                },
                if self.hide_done {
                    hidden
                } else {
                    "Try fewer words, a partial filename, or another file type."
                },
            ),
        }
    }

    pub fn current_row(&self, index: usize, target: &Item) -> bool {
        self.rows_ready()
            && self
                .results
                .get(index)
                .is_some_and(|h| h.item.path == target.path && h.item.inode == target.inode)
    }

    fn navigate(&mut self, key: &str) {
        let len = self.results.len();
        if len == 0 {
            return;
        }
        self.retain_selection();
        let page = 5;
        self.cursor = match key {
            "down" => (self.cursor + 1).min(len - 1),
            "up" => self.cursor.saturating_sub(1),
            "home" => 0,
            "end" => len - 1,
            "pageup" => self.cursor.saturating_sub(page),
            "pagedown" => (self.cursor + page).min(len - 1),
            _ => return,
        };
        ui::reveal_list_item(&self.scroll, self.cursor);
    }

    fn reset_cursor(&mut self) {
        self.cursor = 0;
        self.scroll.reset(self.results.len());
    }
}

impl AppView {
    pub(in crate::standalone) fn quick_open(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.tasks.editing() || self.explorer.opening.is_some() {
            return;
        }
        if self.explorer.picker.is_some() {
            self.close_picker(w, cx);
            return;
        }
        if self.explorer.folder.is_none() {
            self.open(true, w, cx);
            return;
        }
        self.pick_item(vec![], w, cx);
    }

    pub(super) fn pick_item(&mut self, items: Vec<Item>, w: &mut Window, cx: &mut Context<Self>) {
        self.pick_scoped_item(items, None, w, cx);
    }

    fn pick_scoped_item(
        &mut self,
        items: Vec<Item>,
        scope: Option<NoteScope>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() || self.explorer.folder.is_none() {
            return;
        }
        self.cancel_creation(w, cx);
        self.explorer.cancel_open();
        // The picker is inside the Files focus tree. Moving into its field
        // does not always blur the parent, so retire the toolbar cursor here.
        self.explorer.clear_control();
        let moving = directory::roots(&items);
        let previous = w.focused(cx);
        let hide_done = moving.is_empty() && self.explorer.hide_done;
        let hint = if moving.is_empty() {
            "Search titles, paths, and note contents…"
        } else {
            "Search folders…"
        };
        let field = cx.new(|cx| PlainTextEditor::search_field(hint, self.dark, w, cx));
        let mut revision = field.read(cx).input.session.snapshot().revision;
        let subscription = cx.observe_in(&field, w, move |app, owner, w, cx| {
            let Some(picker) = app.explorer.picker.as_mut().filter(|p| p.field == owner) else {
                return;
            };
            let input = &owner.read(cx).input;
            let next = input.session.snapshot().revision;
            if next != revision {
                revision = next;
                picker.toolbar = None;
                if let Some(scope) = &mut picker.scope {
                    scope.selected = None;
                    scope.offset = 0;
                }
                picker.query = input.text();
                app.search(Request::Edit, w, cx);
            }
        });
        field.update(cx, |field, cx| field.focus(w, cx));
        self.explorer.picker = Some(Picker {
            opening: ui::QuickFade::new(cx, || true),
            #[cfg(feature = "markdown-check")]
            bounds: Default::default(),
            field,
            moving,
            filter: if scope.is_some() {
                Filter::Notes
            } else {
                Filter::default()
            },
            scope,
            toolbar: None,
            hide_done,
            results: Vec::new(),
            shown: Listing::Loading,
            cursor: 0,
            pending: None,
            scroll: ListState::new(0, ListAlignment::Top, px(100.)),
            query: String::new(),
            warning: None,
            highlight: None,
            previous,
            parent: None,
            index: None,
            _subscription: subscription,
        });
        self.search(Request::OpenOrFilter, w, cx);
    }

    pub(in crate::standalone) fn close_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut picker) = self.explorer.picker.take() {
            if let Some(previous) = picker.previous.take() {
                w.focus(&previous, cx);
            } else {
                self.return_to_editor(w, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn leave_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let parent = self
            .explorer
            .picker
            .as_mut()
            .and_then(|picker| picker.parent.take());
        self.close_picker(w, cx);
        if let Some(sheet) = parent {
            self.restore_commands(sheet, w, cx);
        }
    }

    pub(super) fn clear_file_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = &self.explorer.picker
            && picker.field.read(cx).input.marked().is_none()
            && !picker.field.read(cx).context_menu_open(cx)
        {
            picker.field.update(cx, |field, cx| {
                let len = field.input.session.snapshot().text().len_utf16_cu();
                let _ = field.input.replace(Some(0..len), "");
                field.focus(w, cx);
                cx.notify();
            });
        }
    }

    pub(super) fn refresh_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(folder) = self.explorer.folder.clone() {
            self.explorer.library.rebuild(folder, cx);
            self.index_resources(true, cx);
        }
        if let Some(picker) = &mut self.explorer.picker {
            picker.index = None;
            // A scheduled search will already use the refreshed directory.
            if !picker.pending.as_ref().is_some_and(|p| p.delay.is_some()) {
                self.search(Request::Refresh, w, cx);
            }
        }
    }

    pub(super) fn filter_search(
        &mut self,
        filter: Option<Filter>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.explorer.picker else {
            return;
        };
        if !picker.moving.is_empty() {
            return;
        }
        picker.toolbar = None;
        if let Some(scope) = &mut picker.scope {
            scope.offset = 0;
        }
        let field = picker.field.clone();
        if let Some(filter) = filter {
            picker.filter = filter;
        } else {
            picker.hide_done = !picker.hide_done;
            self.explorer.hide_done = picker.hide_done;
            self.explorer.remember_session();
        }
        field.update(cx, |f, cx| f.focus(w, cx));
        self.search(Request::OpenOrFilter, w, cx);
    }

    fn search(&mut self, request: Request, w: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.explorer.picker else {
            return;
        };
        cx.notify();
        if picker.query.chars().count() > 512 {
            picker.pending = None;
            picker.warning = Some("Use a shorter query.".into());
            picker.shown = Listing::Results(String::new());
            picker.highlight = None;
            picker.results.clear();
            picker.reset_cursor();
            return;
        }
        let mut next = Pending::default();
        if matches!(request, Request::Refresh) {
            // A file watcher replaces the index, not the user's query. Keep
            // input that was waiting for this page, including across rescans.
            next.keep_selection = picker.rows_ready() && !picker.results.is_empty();
            if let Some(previous) = &mut picker.pending {
                next.keep_selection |= previous.keep_selection;
                next.navigation = std::mem::take(&mut previous.navigation);
                next.accept = previous.accept;
            }
        }
        let pending = picker.pending.insert(next);
        if matches!(request, Request::Edit) && picker.moving.is_empty() {
            // Rank a warm filename catalog on the next executor turn. Replacing
            // Pending coalesces edits within a turn and cancels superseded scans.
            // Only a missing catalog needs to wait before starting a disk walk.
            let delay = (picker.index.is_none() && self.explorer.library.current().is_none())
                .then(|| cx.background_executor().timer(Duration::from_millis(65)));
            // Content search settles from the edit, never from publication of names.
            let settle = cx.background_executor().timer(Duration::from_millis(90));
            pending.delay = Some(cx.spawn_in(w, async move |app, cx| {
                if let Some(delay) = delay {
                    delay.await;
                }
                let _ = app.update_in(cx, |app, w, cx| app.start_search(Some(settle), w, cx));
            }));
        } else {
            self.start_search(None, w, cx);
        }
    }

    fn start_search(&mut self, settle: Option<Task<()>>, w: &mut Window, cx: &mut Context<Self>) {
        let drafts = self
            .workspace_notes()
            .map(|(path, id)| (path, Draft::from_tab(self, id, cx)))
            .collect();
        let panel = &mut self.explorer;
        let (Some(picker), Some(folder)) = (&mut panel.picker, panel.folder.clone()) else {
            return;
        };
        let Some(pending) = &mut picker.pending else {
            return;
        };
        pending.delay = None;
        let query = Query {
            folder,
            text: picker.query.trim().to_owned(),
            filter: picker.filter,
            constraint: picker.scope.as_ref().map(NoteScope::query),
            hide_done: picker.hide_done,
            moving: picker.moving.clone(),
            recent: panel.recent.clone(),
            cancel: pending.cancel.clone(),
            drafts,
        };
        let index = picker.index.clone();
        let offset = picker.scope.as_ref().map_or(0, |s| s.offset);
        // Recent and Move do not need the workspace's file catalog.
        let catalog = (query.moving.is_empty()
            && (!query.text.is_empty() || query.constraint.is_some())
            && index.as_ref().is_none_or(|i| i.notes.is_none()))
        .then(|| panel.library.catalog());
        let accept_first =
            pending.accept.is_some() && pending.navigation.is_empty() && !pending.keep_selection;
        let recent = query.text.is_empty() && query.moving.is_empty() && query.constraint.is_none();
        let cancel = query.cancel.clone();
        #[cfg(feature = "markdown-check")]
        let content_gate = query
            .searches_contents()
            .then(|| panel.library.content_gate.take())
            .flatten();
        let (names, progress) = if query.searches_contents() {
            let status = if matches!(picker.shown, Listing::Results(_)) {
                Some(Self::slow_search_status(cancel.clone(), w, cx))
            } else {
                pending.progress = Progress::Scanning;
                None
            };
            let (send, receive) = async_channel::bounded(1);
            let task = Self::search_progress(cancel.clone(), receive, w, cx);
            (Some(send), Some((task, status)))
        } else {
            (None, None)
        };
        let wait = if query.searches_contents()
            && let Some(settle) = settle
        {
            // Dropping the task also closes the gate, so queued keyboard input
            // can request the final ranking immediately.
            let (gate, ready) = async_channel::bounded::<()>(1);
            pending.content_delay = Some(cx.background_executor().spawn(async move {
                settle.await;
                drop(gate);
            }));
            Some(ready)
        } else {
            None
        };
        let job = cx.background_executor().spawn(async move {
            let index = match catalog {
                Some(catalog) => catalog.await.or(index),
                None => index,
            };
            let page = query.filename_page(index, accept_first, offset);
            if let Some(names) = names
                && let Some(pattern) = &page.2
            {
                let _ = names.try_send((page.1.clone(), pattern.clone()));
                if let Some(wait) = wait {
                    let _ = wait.recv().await;
                }
            }
            query.finish_page(page)
        });
        cx.spawn_in(w, async move |app, cx| {
            let (index, hits, highlight) = job.await;
            #[cfg(feature = "markdown-check")]
            if let Some(gate) = content_gate {
                let _ = gate.recv().await;
            }
            drop(progress);
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = app.update_in(cx, |app, w, cx| {
                let Some(picker) = &mut app.explorer.picker else {
                    return;
                };
                let Some(pending) = picker
                    .pending
                    .take_if(|pending| Arc::ptr_eq(&pending.cancel, &cancel))
                else {
                    return;
                };
                picker.warning = index.as_ref().and_then(|i| i.warning.clone());
                if let Some(scope) = &mut picker.scope {
                    scope.offset = engine::page_start(
                        offset,
                        index.as_ref().and_then(Index::scope_count).unwrap_or(0),
                    );
                }
                picker.index = index;
                picker.shown = if recent {
                    Listing::Recent
                } else {
                    Listing::Results(picker.query.trim().to_owned())
                };
                let keep = picker
                    .results
                    .get(picker.cursor)
                    .filter(|_| pending.keep_selection)
                    .and_then(|current| {
                        hits.iter().position(|h| {
                            h.item.path == current.item.path && h.item.inode == current.item.inode
                        })
                    });
                picker.results = hits;
                picker.highlight = highlight;
                if let Some(at) = keep {
                    let old = picker.scroll.logical_scroll_top();
                    picker.scroll.reset(picker.results.len());
                    if picker.cursor == at {
                        picker.scroll.scroll_to(old);
                    } else {
                        picker.cursor = at;
                        ui::reveal_list_item(&picker.scroll, at);
                    }
                } else {
                    picker.reset_cursor();
                }
                // A refresh can remove the selected item or even the last
                // page while Return is in flight. Show the closest available
                // page, but never activate its unrelated first result.
                let page_gone = picker.scope.as_ref().is_some_and(|s| s.offset != offset);
                if page_gone
                    || (pending.accept.is_some() && pending.keep_selection && keep.is_none())
                {
                    picker.warning = Some("That result changed. Select a file again.".into());
                    cx.notify();
                    return;
                }
                for (i, key) in pending.navigation.iter().enumerate() {
                    // When a period or page was still loading, preserve the
                    // same meaning of Page Down and Return as on a warm list.
                    if matches!(key.as_str(), "pageup" | "pagedown")
                        && picker.scope_pages().is_some()
                    {
                        if picker.turn_page(key == "pagedown") {
                            app.search(Request::OpenOrFilter, w, cx);
                            if let Some(next) = app
                                .explorer
                                .picker
                                .as_mut()
                                .and_then(|p| p.pending.as_mut())
                            {
                                next.navigation = pending.navigation[i + 1..].to_vec();
                                next.accept = pending.accept;
                            }
                            return;
                        }
                        continue;
                    }
                    picker.navigate(key);
                }
                if let Some(mode) = pending.accept
                    && !picker.results.is_empty()
                {
                    let at = picker.cursor;
                    app.activate_hit(at, mode, w, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn capture_picker_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scope_key(event, w, cx) {
            cx.stop_propagation();
            return;
        }
        if matches!(event.keystroke.key.as_str(), "space" | "enter")
            && event.keystroke.modifiers == Modifiers::default()
            && let Some(picker) = &self.explorer.picker
            && let Some(target) = picker.toolbar
            && picker.field.read(cx).input.marked().is_none()
            && !picker.field.read(cx).context_menu_open(cx)
        {
            let category = match target {
                ToolbarTarget::Category(filter) => Some(filter),
                ToolbarTarget::HideCompleted => None,
            };
            self.filter_search(category, w, cx);
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key == "backspace"
            && event.keystroke.modifiers == Modifiers::default()
            && let Some(picker) = &mut self.explorer.picker
            && picker.query.is_empty()
            && picker.field.read(cx).input.marked().is_none()
            && !picker.field.read(cx).context_menu_open(cx)
            && picker.has_parent_actions()
        {
            self.leave_picker(w, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn open_picker_selection(
        &mut self,
        mode: OpenMode,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.explorer.picker else {
            return;
        };
        let field = picker.field.read(cx);
        if field.input.marked().is_some()
            || field.context_menu_open(cx)
            || picker.scope.as_ref().is_some_and(|s| s.selected.is_some())
        {
            return;
        }
        // Never queue a Move or apply a new-tab shortcut to a folder destination.
        if !picker.moving.is_empty() && (!matches!(mode, OpenMode::Current) || picker.searching()) {
            return;
        }
        if !picker.rows_ready()
            && let Some(pending) = &mut picker.pending
        {
            pending.accept = Some(mode);
            pending.content_delay = None;
            if pending.delay.is_some() {
                self.start_search(None, w, cx);
            }
        } else {
            let at = picker.cursor;
            self.activate_hit(at, mode, w, cx);
        }
    }

    pub(super) fn picker_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.explorer.picker else {
            return;
        };
        if picker.field.read(cx).input.marked().is_some() {
            return;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => self.leave_picker(w, cx),
            "tab" if picker.moving.is_empty() && picker.scope.is_none() => {
                let backwards = event.keystroke.modifiers.shift;
                if let Some(target) = picker.toolbar {
                    picker.toolbar = target.adjacent(backwards);
                    cx.notify();
                } else {
                    let len = Filter::VALUES.len();
                    let offset = if backwards { len - 1 } else { 1 };
                    let next = Filter::VALUES[(picker.filter as usize + offset) % len];
                    // Keep the existing type-as-you-filter shortcuts. When
                    // browsing Recent, Tab can continue through the toolbar.
                    let browse = !(picker.has_query() || backwards && next == Filter::Pdfs);
                    self.filter_search(Some(next), w, cx);
                    if browse && let Some(picker) = &mut self.explorer.picker {
                        picker.toolbar = Some(ToolbarTarget::Category(next));
                    }
                }
            }
            "h" if picker.moving.is_empty()
                && event.keystroke.modifiers
                    == (Modifiers {
                        control: true,
                        shift: true,
                        ..Default::default()
                    }) =>
            {
                self.filter_search(None, w, cx);
            }
            "enter" => {
                let m = event.keystroke.modifiers;
                let mode = if m.platform || m.control {
                    OpenMode::NewTab
                } else if m.alt {
                    OpenMode::PreferExisting
                } else {
                    OpenMode::Current
                };
                self.open_picker_selection(mode, w, cx);
            }
            "down" | "up" | "pageup" | "pagedown" | "home" | "end" => {
                picker.toolbar = None;
                if !picker.rows_ready()
                    && let Some(pending) = &mut picker.pending
                {
                    // Input applies to the new results, never to the retained rows.
                    if pending.accept.is_none() {
                        pending.navigation.push(key.to_owned());
                    }
                    pending.content_delay = None;
                    if pending.delay.is_some() {
                        self.start_search(None, w, cx);
                    }
                } else if !picker.results.is_empty() {
                    picker.navigate(key);
                    cx.notify();
                } else {
                    return;
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(in crate::standalone) fn reveal_yaml(
        &mut self,
        query: &regex::Regex,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if Self::reveal_yaml_in_view(&self.editor, query, cx) {
            self.return_to_editor(w, cx);
        }
    }

    pub(in crate::standalone) fn reveal_yaml_in_view(
        editor: &Entity<PlainTextEditor>,
        query: &regex::Regex,
        cx: &mut App,
    ) -> bool {
        // A prompt, a disk edit or a concurrent open can change the destination
        // after search. Locate the match again in the view that actually won.
        let view = editor.read(cx);
        let note = view.input.session.snapshot();
        if view.input.held() || note.len_bytes() as u64 > index::MAX_NOTE {
            return false;
        }
        let text = note.text().to_string();
        let status = view.properties().map_or_else(
            || obim_native_editor::frontmatter::inspect(&text),
            |properties| properties.status.clone(),
        );
        let Some(header) = status.hidden_envelope() else {
            return false;
        };
        let Some(found) = query.find(&text) else {
            return false;
        };
        if found.start() >= header.range.end || query.is_match(&text[header.range.end..]) {
            return false;
        }
        Self::reveal_note_offset(editor, found.start(), cx);
        true
    }

    pub(super) fn activate_hit(
        &mut self,
        at: usize,
        mode: OpenMode,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.explorer.picker.as_mut() else {
            return;
        };
        if !picker.rows_ready() {
            return;
        }
        let Some(hit) = picker.results.get(at) else {
            return;
        };
        // The name preview is only provisional for a filtered search.
        // Keep the chosen path while resolving a possible body passage.
        if picker.scope.is_some()
            && let Some(pending) = &mut picker.pending
        {
            picker.cursor = at;
            pending.keep_selection = true;
            pending.accept = Some(mode);
            pending.progress = Progress::Scanning;
            pending.content_delay = None;
            cx.notify();
            return;
        }
        let item = hit.item.clone();
        let moving = picker.moving.clone();
        let scope = match picker.scope.as_ref().map(NoteScope::query) {
            Some(scope::Constraint::Property(q)) => Some(q),
            _ => None,
        };
        use super::passage::TextHit;
        let text = match &hit.matched {
            Match::Content(_) => picker.highlight.clone().map(TextHit::Body),
            Match::Both(_) if picker.scope.is_some() => picker.highlight.clone().map(TextHit::Body),
            Match::Yaml(_) if picker.scope.is_some() => {
                picker.highlight.clone().map(TextHit::Header)
            }
            _ if scope.is_none() && picker.scope.is_some() => Some(TextHit::Beginning),
            _ => None,
        };
        let yaml = match &hit.matched {
            Match::Yaml(_) if picker.scope.is_none() => picker.highlight.clone(),
            _ => None,
        };
        self.close_picker(w, cx);
        if text.is_some() || scope.is_some() {
            self.open_search_passage(item, text, scope, mode, w, cx);
            return;
        }
        let new_tab = match mode {
            OpenMode::Current => false,
            OpenMode::NewTab => true,
            OpenMode::PreferExisting => self.open_note_id(&item.physical()).is_none(),
        };
        let target = match yaml {
            Some(query) => Some(OpenAt::Yaml { query, new_tab }),
            None if new_tab => Some(OpenAt::NewTab(None)),
            None => None,
        };
        if !moving.is_empty() {
            self.relocate(
                moving,
                Destination::Into {
                    parent: item.path.to_path_buf(),
                    inode: item.inode,
                },
                w,
                cx,
            );
        } else if item.kind.opens() {
            self.request_chosen_note(item.physical(), true, item.inode, target, w, cx);
        } else {
            // Folder results reveal the selected location in Files.
            self.reveal_in_tree(item.path, w, cx);
        }
    }
}
