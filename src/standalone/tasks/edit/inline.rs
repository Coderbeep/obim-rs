//! The board gives a column, task or subtask its own draft. Only the active
//! one mounts its text fields. Entity identity keeps focus and Undo local
//! when the same draft is resumed or moves to the stacked layout.
use super::*;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Slot {
    Column(String, Stage),
    Card(Key),
    Subtask(Key),
    // A checked removal ends this association. A new task may use the
    // same name and contents, or have a draft of its own at that path.
    Removed(Key, EntityId),
}

impl Slot {
    pub(super) fn for_board(
        state: &Tasks,
        task: Option<&TaskNote>,
        stage: Stage,
        subtask: bool,
    ) -> Option<Self> {
        let slot = if let Some(task) = task {
            if subtask {
                Self::Subtask(task.path.clone())
            } else {
                Self::Card(task.path.clone())
            }
        } else {
            Self::Column(state.prefs.project.clone(), stage)
        };
        slot.available(state, None).then_some(slot)
    }

    fn available(&self, state: &Tasks, snapshot: Option<&TaskNote>) -> bool {
        state.shown
            && state.loaded
            && match self {
                Self::Removed(..) => false,
                Self::Column(project, stage) => {
                    !project.is_empty()
                        && *project == state.prefs.project
                        && !state.prefs.collapsed.contains(stage)
                        && state.view.groups.iter().any(|g| g.stage == *stage)
                }
                Self::Card(path) | Self::Subtask(path) => state.visible_tasks().any(|(_, _, t)| {
                    t.path == *path
                        && snapshot.is_none_or(|original| {
                            original.path == t.path && original.version == t.version
                        })
                }),
            }
    }
}

impl Form {
    // A pointer press can move focus to the board before the click
    // parks this draft. Remember the last control while drawing the
    // editor and check it again for keyboard actions between frames.
    pub(in crate::standalone::tasks) fn remember_focus(&self, w: &Window, cx: &App) {
        if let Some(focus) = self.focused_control(w, cx) {
            self.resume_focus.set(Some(focus));
        }
    }

    // Keep only focus handles that belong to this editor. A transient
    // choice list returns to its own field when the draft is resumed.
    fn focused_control(&self, w: &Window, cx: &App) -> Option<FocusHandle> {
        if self
            .choices
            .as_ref()
            .is_some_and(|picker| picker.kind == Field::BlockedBy)
        {
            return Some(self.blockers.pick.clone());
        }
        if let Some(focus) = self.blockers.focused(w) {
            return Some(focus.clone());
        }
        self.items
            .iter()
            .find(|(kind, field)| {
                field.read(cx).has_focus(w)
                    || self
                        .choices
                        .as_ref()
                        .is_some_and(|picker| picker.kind == *kind)
            })
            .map(|(_, field)| field.focus_handle(cx))
            .or_else(|| {
                [
                    &self.priorities,
                    &self.controls.cancel,
                    &self.controls.submit,
                ]
                .into_iter()
                .find(|control| control.is_focused(w))
                .cloned()
            })
    }

    pub(in crate::standalone::tasks) fn draft_path(&self) -> Option<&Key> {
        match &self.slot {
            Some(Slot::Removed(..)) => None,
            Some(Slot::Card(path) | Slot::Subtask(path)) => Some(path),
            _ => self.task.as_ref().map(|task| &task.path),
        }
    }

    pub(in crate::standalone::tasks) fn inline(&self) -> bool {
        self.slot.is_some()
    }

    pub(in crate::standalone::tasks) fn is_inline_create(&self) -> bool {
        matches!(self.slot, Some(Slot::Column(..)))
    }

    pub(in crate::standalone::tasks) fn draft_title(&self, cx: &App) -> String {
        let title = self.items[0].1.read(cx).input.text();
        let title = title.trim();
        if title.is_empty() {
            self.heading().to_owned()
        } else {
            title.split_whitespace().collect::<Vec<_>>().join(" ")
        }
    }

    pub(in crate::standalone::tasks) fn draft_summary(&self, cx: &App) -> String {
        let mut parts = vec![
            if self.subtask() {
                "Subtask draft"
            } else if self.task.is_some() {
                "Unsaved edit"
            } else {
                "Draft"
            }
            .to_owned(),
        ];
        if !self.subtask() {
            let reason = self.text(Field::BlockedBy, cx);
            if reason
                != self
                    .task
                    .as_ref()
                    .and_then(|task| task.fields.blocked_by.as_deref())
                    .unwrap_or_default()
            {
                parts.push(if reason.is_empty() {
                    "Blocker cleared".to_owned()
                } else {
                    format!("Blocked by {reason}")
                });
            }
            if self.blockers.changed(self.task.as_deref()) {
                parts.push(match self.blockers.links.len() {
                    0 => "Task links cleared".to_owned(),
                    1 => "1 prerequisite".to_owned(),
                    n => format!("{n} prerequisites"),
                });
            }
        }
        for key in [Field::Tags, Field::Due] {
            let value = self.text(key, cx);
            if !value.is_empty() {
                parts.push(value);
            }
        }
        if let Some(priority) = self.priority.filter(|_| !self.subtask()) {
            parts.push(priority.label().to_owned());
        }
        parts.join(", ")
    }

    pub(in crate::standalone::tasks) fn recovery_target(&self) -> Option<String> {
        self.vacated?;
        self.draft_target()
    }

    pub(in crate::standalone::tasks) fn draft_target(&self) -> Option<String> {
        Some(match self.slot.as_ref()? {
            Slot::Column(project, stage) => format!("{project}, {}", stage.label()),
            Slot::Card(path) | Slot::Subtask(path) | Slot::Removed(path, _) => {
                path.display().to_string()
            }
        })
    }
}

impl Tasks {
    // Files can move an inactive editor's note while the user is in a
    // different tab. Follow that exact path, never a search by title.
    pub(in crate::standalone::tasks) fn remap_draft_paths(
        &mut self,
        map: &impl Fn(&Key) -> Option<Key>,
    ) {
        for form in self.parked.iter_mut().chain(&mut self.form) {
            if let Some(Slot::Card(path) | Slot::Subtask(path)) = &mut form.slot {
                match map(path) {
                    Some(next) => *path = next,
                    None => {
                        form.slot = Some(Slot::Removed(path.clone(), form.items[0].1.entity_id()))
                    }
                }
            }
        }
    }

    pub(in crate::standalone::tasks) fn bind_moved_drafts(&mut self) {
        for form in self.parked.iter_mut().chain(&mut self.form) {
            if let Some(path) = form.draft_path()
                && let Some(original) = &form.task
                && *path != original.path
                && let Some(current) = self.view.ordered.iter().find(|t| t.path == *path)
                && current.version == original.version
                // A filename-derived title may have changed on rename.
                // In that case keep the copy-only recovery for card edits.
                && (form.subtask() || current.fields.title == original.fields.title)
            {
                form.task = Some(current.clone());
            }
        }
    }

    // At most one unsaved creation per project and stage. The preview keeps
    // its place in the list while another editor owns keyboard input.
    pub(in crate::standalone::tasks) fn column_draft(&self, stage: Stage) -> Option<&Form> {
        self.parked.iter().find(|f| {
            matches!(&f.slot, Some(Slot::Column(project, s)) if *s == stage && project == &self.prefs.project)
        })
    }

    pub(in crate::standalone) fn inline_form(&self) -> bool {
        self.form.as_ref().is_some_and(Form::inline)
    }

    pub(in crate::standalone) fn inline_recovery(&self) -> bool {
        matches!(
            self.form.as_ref().and_then(|form| form.vacated),
            Some(Vacated::Board)
        )
    }

    pub(in crate::standalone::tasks) fn inline_stage(&self) -> Option<Stage> {
        match self.form.as_ref()?.slot.as_ref()? {
            Slot::Column(_, stage) => Some(*stage),
            _ => None,
        }
    }

    pub(in crate::standalone::tasks) fn inline_path(&self) -> Option<&Path> {
        match self.form.as_ref()?.slot.as_ref()? {
            Slot::Card(path) | Slot::Subtask(path) => Some(path.as_ref()),
            _ => None,
        }
    }

    // A watcher can move an edited task out of its group. The same fields
    // must stay reachable and keep the original snapshot's write guard.
    pub(in crate::standalone::tasks) fn reconcile_inline_form(
        &mut self,
        previous: Option<(Stage, usize)>,
    ) {
        let Some(form) = &self.form else { return };
        let Some(slot) = &form.slot else { return };
        // A different note may reuse the same path while a draft is parked
        // or its group is gone. Only remount against the original snapshot.
        if slot.available(self, form.task.as_deref()) {
            let form = self.form.as_mut().unwrap();
            if form.vacated.take().is_some() {
                form.controls.copied = false;
            }
            return;
        }
        let form = self.form.as_mut().unwrap();
        form.choices = None;
        form.due_picker = None;
        // A missing task has no button to resume it from. Leave a separate
        // recovery row at the former index, never replacing a new neighbor.
        // If the original project is gone, keep its draft outside the
        // replacement project's columns.
        let row = previous.filter(|(stage, _)| {
            self.loaded
                && self.shown
                && form.task.as_ref().is_some_and(|task| {
                    task.fields.project.to_lowercase() == self.prefs.project.to_lowercase()
                })
                && !self.prefs.collapsed.contains(stage)
                && self.view.groups.iter().any(|group| group.stage == *stage)
        });
        form.vacated = Some(row.map_or(Vacated::Board, |(stage, i)| Vacated::Row(stage, i)));
    }
}

impl AppView {
    pub(in crate::standalone::tasks) fn fold_task_draft(
        &mut self,
        stage: Stage,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A reveal or N can expand the lane directly. Only the current
        // editor should come back after the next explicit fold.
        for draft in &mut self.tasks.parked {
            if draft.folded.as_ref().is_some_and(|(project, column)| {
                *column == stage && project == &self.tasks.prefs.project
            }) {
                draft.folded = None;
            }
        }
        if self
            .tasks
            .inline_row
            .get()
            .is_none_or(|(active, _, _)| active != stage)
        {
            return true;
        }
        if self.tasks.form.is_none() {
            return true;
        }
        if !self.park_board_draft(w, cx) {
            return false;
        }
        let state = &mut self.tasks;
        state.parked.last_mut().unwrap().folded = Some((state.prefs.project.clone(), stage));
        true
    }

    pub(in crate::standalone::tasks) fn unfold_task_draft(
        &mut self,
        stage: Stage,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.tasks;
        let Some(index) = state.parked.iter().position(|form| {
            form.folded.as_ref().is_some_and(|(project, column)| {
                *column == stage && project == &state.prefs.project
            })
        }) else {
            return;
        };
        state.parked[index].folded = None;
        // Expanding a second column must not steal another editor's focus.
        if state.editing() {
            return;
        }
        let form = state.parked.swap_remove(index);
        state.cursor = form.draft_path().cloned();
        state.form = Some(form);
        state.error = None;
        state.hovered = None;
        state.reconcile_inline_form(None);
        self.focus_inline_draft(w, cx);
    }

    pub(in crate::standalone) fn new_board_task(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.explorer.opening.is_some() {
            return;
        }
        if self.explorer.folder.is_none() {
            self.pick_path(
                true,
                Some(crate::standalone::AfterFolder::NewBoardTask),
                w,
                cx,
            );
            return;
        }
        // Wait for the selected project instead of falling back to the
        // global dialog when N arrives during the first directory scan.
        if !self.tasks.loaded {
            if !self.tasks.editing() {
                self.tasks.pending_create = true;
                self.focus_tasks(w, cx);
                if !self.tasks.scanning {
                    self.refresh_tasks(w, cx);
                }
            }
            return;
        }
        let stage = Stage::Backlog;
        if self.tasks.prefs.collapsed.contains(&stage) {
            if !self.park_board_draft(w, cx) {
                return;
            }
            self.tasks.prefs.collapsed.remove(&stage);
            self.tasks.sync_lists();
            self.save_task_preferences();
        }
        self.task_form(None, stage, false, w, cx);
    }

    pub(in crate::standalone::tasks) fn park_board_draft(
        &mut self,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.busy || self.explorer.opening.is_some() {
            return false;
        }
        self.tasks.pending_create = false;
        let Some(form) = &self.tasks.form else {
            return true;
        };
        if !form.inline()
            || form.vacated.is_some()
            || form.items.iter().any(|(_, field)| {
                let editor = field.read(cx);
                editor.input.marked().is_some()
                    || editor.input.held()
                    || editor.context_menu_open(cx)
            })
            || form
                .choices
                .as_ref()
                .is_some_and(|choices| choices.search.field.read(cx).input.marked().is_some())
        {
            return false;
        }
        let mut previous = self.tasks.form.take().unwrap();
        previous.remember_focus(w, cx);
        previous.choices = None;
        previous.due_picker = None;
        self.tasks.parked.push(previous);
        self.tasks.error = None;
        self.tasks.sync_lists();
        cx.notify();
        true
    }

    /// A preview or menu row can outlive a rescan. Only resume the entity
    /// that drew it. Never start a new draft for a stale selection.
    pub(in crate::standalone::tasks) fn resume_parked_task(
        &mut self,
        owner: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tasks.shown || !self.tasks.loaded || self.tasks.popup.is_some() {
            return;
        }
        let Some(form) = self
            .tasks
            .parked
            .iter()
            .find(|f| f.items[0].1.entity_id() == owner)
        else {
            return;
        };
        let Some(slot) = form.slot.clone() else {
            return;
        };
        // A collapsed lane or another project can hide a perfectly good draft.
        // Return to its project without clearing the user's filters. A missing
        // project or a replaced note still goes through the usual copy guard.
        let destination = if slot.available(&self.tasks, form.task.as_deref()) {
            None
        } else {
            match &slot {
                Slot::Column(project, stage) => Some((project.clone(), *stage)),
                _ => form.task.as_ref().and_then(|task| {
                    self.tasks
                        .view
                        .ordered
                        .iter()
                        .find(|t| {
                            form.draft_path() == Some(&task.path)
                                && t.path == task.path
                                && t.version == task.version
                                && t.status == Status::Open
                        })
                        .map(|task| (task.fields.project.clone(), task.column()))
                }),
            }
        };
        if !self.park_board_draft(w, cx) {
            return;
        }
        if let Some((name, stage)) = destination
            && let Some(project) = self.tasks.view.project(&name)
        {
            self.tasks.prefs.revealed_project = project.hidden.then(|| project.name.clone());
            self.tasks.prefs.project.clone_from(&project.name);
            self.tasks.prefs.collapsed.remove(&stage);
            self.update_view(cx);
        }
        self.resume_task_draft(&slot, w, cx);
    }

    /// Return true if a matching draft was resumed or a switch was blocked.
    pub(super) fn resume_task_draft(
        &mut self,
        slot: &Slot,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .tasks
            .form
            .as_ref()
            .is_some_and(|f| f.slot.as_ref() == Some(slot))
        {
            self.focus_inline_draft(w, cx);
            return true;
        }
        if !self.park_board_draft(w, cx) {
            return true;
        }
        self.tasks.hovered = None;
        self.tasks.pending_reveal = None;
        self.tasks.cursor = match slot {
            Slot::Column(..) | Slot::Removed(..) => None,
            Slot::Card(path) | Slot::Subtask(path) => Some(path.clone()),
        };
        if let Slot::Subtask(path) = slot
            && self.tasks.prefs.expanded.insert(path.clone())
        {
            self.save_task_preferences();
        }
        if let Some(index) = self
            .tasks
            .parked
            .iter()
            .position(|form| form.slot.as_ref() == Some(slot))
        {
            let mut form = self.tasks.parked.swap_remove(index);
            form.folded = None;
            self.tasks.form = Some(form);
            self.tasks.reconcile_inline_form(None);
            self.tasks.error = None;
            self.tasks.popup = None;
            self.focus_inline_draft(w, cx);
            return true;
        }
        false
    }

    pub(super) fn focus_inline_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.tasks;
        state.sync_lists();
        state.reveal_inline_form();
        if let Some(form) = &mut state.form {
            if form.vacated.is_some() {
                w.focus(&form.controls.recovery, cx);
            } else if let Some(focus) = form.resume_focus.take() {
                w.focus(&focus, cx);
            } else {
                form.items[0].1.update(cx, |field, cx| field.focus(w, cx));
            }
            let owner = form.items[0].1.entity_id();
            let host = cx.weak_entity();
            w.on_next_frame(move |_, cx| {
                let _ = host.update(cx, |app, cx| {
                    if app
                        .tasks
                        .form
                        .as_ref()
                        .is_some_and(|f| f.inline() && f.items[0].1.entity_id() == owner)
                    {
                        app.tasks.fit_inline_form();
                        cx.notify();
                    }
                });
            });
        }
        cx.notify();
    }
}
