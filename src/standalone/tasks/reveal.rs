//! A sidebar jump borrows the board until the user returns or keeps the view.
//! Hold the actual search editor and scroll handles across chained jumps.
//! Rebuild cards from live notes on return, never from a captured projection.
use super::*;
use std::borrow::Cow;

pub(super) struct BoardOrigin {
    pub project: String,
    pub revealed_project: Option<String>,
    filters: Filters,
    active_filter: Option<String>,
    sorting: board::Sorting,
    collapsed: HashSet<Stage>,
    cursor: Option<Key>,
    created_outside: Option<(Key, String)>,
    pub search: Option<Search>,
    search_collapsed: Option<(String, HashSet<Key>)>,
    lanes: [ListState; 4],
    stacked: ListState,
    scroll: ScrollHandle,
    projects: ScrollHandle,
    project_layout: Option<(usize, Pixels)>,
}

impl BoardOrigin {
    fn apply(&self, prefs: &mut Preferences) {
        prefs.project.clone_from(&self.project);
        // A kept jump or a resumed draft can already be in a hidden project.
        // This visibility belongs only to the current tab (serde skips it).
        prefs.revealed_project.clone_from(&self.revealed_project);
        prefs.filters.clone_from(&self.filters);
        prefs.sorting.clone_from(&self.sorting);
        prefs.collapsed.clone_from(&self.collapsed);
        // A saved rule may have been deliberately removed during review.
        prefs.active_filter = self.active_filter.clone().filter(|name| {
            prefs
                .saved
                .iter()
                .any(|entry| entry.name == *name && entry.filters == self.filters)
        });
    }

    pub(super) fn remap(&mut self, map: &impl Fn(&Key) -> Option<Key>) {
        self.cursor = self.cursor.as_ref().and_then(map);
        self.created_outside = self
            .created_outside
            .take()
            .and_then(|(path, message)| map(&path).map(|p| (p, message)));
        if let Some((_, keys)) = &mut self.search_collapsed {
            *keys = keys.iter().filter_map(map).collect();
        }
    }
}

impl Tasks {
    pub(super) fn board_list() -> ListState {
        ListState::new(0, ListAlignment::Top, px(180.))
    }

    pub(super) fn begin_reveal(&mut self) {
        if self.origin.is_some() {
            return;
        }
        self.origin = Some(Box::new(BoardOrigin {
            project: self.prefs.project.clone(),
            revealed_project: self.prefs.revealed_project.clone(),
            filters: self.prefs.filters.clone(),
            active_filter: self.prefs.active_filter.clone(),
            sorting: self.prefs.sorting.clone(),
            collapsed: self.prefs.collapsed.clone(),
            cursor: self.cursor.take(),
            created_outside: self.created_outside.take(),
            search: self.search.take(),
            search_collapsed: self.search_collapsed.take(),
            lanes: std::mem::replace(&mut self.lanes, std::array::from_fn(|_| Self::board_list())),
            stacked: std::mem::replace(&mut self.stacked, Self::board_list()),
            scroll: std::mem::take(&mut self.scroll),
            projects: std::mem::take(&mut self.projects),
            project_layout: self.project_layout.take(),
        }));
    }

    pub(super) fn restore_board(&mut self) {
        let Some(origin) = self.origin.take() else {
            return;
        };
        origin.apply(&mut self.prefs);
        self.cursor = origin.cursor;
        if self.created_outside.is_none() {
            self.created_outside = origin.created_outside;
        }
        self.search = origin.search;
        self.search_collapsed = origin.search_collapsed;
        self.lanes = origin.lanes;
        self.stacked = origin.stacked;
        self.scroll = origin.scroll;
        self.projects = origin.projects;
        self.project_layout.set(origin.project_layout);
        self.pending_reveal = None;
        self.hovered = None;
        self.agenda_highlight = None;
    }

    pub(super) fn saved_view(&self) -> Cow<'_, Preferences> {
        let mut prefs = Cow::Borrowed(&self.prefs);
        if let Some(origin) = &self.origin {
            origin.apply(prefs.to_mut());
        }
        prefs
    }

    pub(in crate::standalone) fn saved_cursor(&self) -> Option<Key> {
        self.origin
            .as_ref()
            .map_or(&self.cursor, |origin| &origin.cursor)
            .clone()
    }
}

impl AppView {
    pub(super) fn finish_reveal(&mut self, keep: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.tasks.origin.is_none()
            || !self.tasks.shown
            || !self.tasks.loaded
            || self.tasks.popup_open()
            || !self.park_board_draft(w, cx)
            || !self.can_change_tab(cx)
        {
            return;
        }
        if keep {
            self.tasks.origin = None;
        } else {
            self.tasks.restore_board();
            // Refresh first, then select by path without scrolling the old
            // viewport to the cursor (it may have been scrolled off screen).
            let cursor = self.tasks.cursor.take();
            self.project_tasks(cx);
            self.tasks.cursor = cursor;
            if self.tasks.selected_slot().is_none() {
                self.tasks.cursor = None;
            }
        }
        self.save_task_preferences();
        self.focus_tasks(w, cx);
    }
}
