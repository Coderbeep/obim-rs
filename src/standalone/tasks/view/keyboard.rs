use super::*;

impl AppView {
    pub(in crate::standalone) fn calendar_keypress(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.explorer.folder.is_none() {
            if key != "enter" {
                return false;
            }
            self.open_task_calendar(w, cx);
            return true;
        }
        if key == "u" && self.undo_task_action(None, w, cx) {
            return true;
        }
        if self.tasks.shown {
            if self.insight_key(key, w, cx) {
                return true;
            }
            if self.tasks.prefs.task_panel != board::TaskPanel::Day {
                return false;
            }
        }
        let day = self.calendar_day();
        let next = match key {
            "left" => day.pred_opt(),
            "right" => day.succ_opt(),
            "up" => day.checked_sub_days(chrono::Days::new(7)),
            "down" => day.checked_add_days(chrono::Days::new(7)),
            "pageup" | "pagedown" => Self::calendar_month(day, key == "pagedown"),
            "t" | "home" => Some(note::today()),
            "space" => {
                self.task_menu(Menu::Day(day), None, w, cx);
                None
            }
            "enter" | "d" => {
                self.open_calendar_day(day, w, cx);
                None
            }
            "n" => {
                self.new_calendar_task(day, w, cx);
                None
            }
            "e" if self.calendar.can_add_event() => {
                self.new_calendar_event(day, w, cx);
                None
            }
            _ => return false,
        };
        if let Some(day) = next {
            self.select_calendar_day(day, w, cx);
        }
        true
    }

    fn cycle_project(&mut self, back: bool, cx: &mut Context<Self>) {
        let board = &mut self.tasks;
        let visible: Vec<_> = board
            .view
            .projects
            .iter()
            .filter(|p| board.prefs.project_visible(p))
            .collect();
        if visible.is_empty() {
            return;
        }
        let index = visible
            .iter()
            .position(|p| p.name.to_lowercase() == board.prefs.project.to_lowercase())
            .unwrap_or_default();
        let step = if back { visible.len() - 1 } else { 1 };
        let next = (index + step) % visible.len();
        board.prefs.project = visible[next].name.clone();
        board.projects.scroll_to_item(next);
        self.update_view(cx);
    }

    pub(in crate::standalone::tasks) fn task_shortcut(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.tasks.selected() else {
            return;
        };
        match key {
            "shift-f10" => self.task_menu(Menu::Card(task), None, w, cx),
            "cmd-e" => self.task_form(Some(task.clone()), task.fields.stage, false, w, cx),
            "cmd-enter" | "cmd-shift-enter" => self.toggle_done(task, w, cx),
            "alt-up" | "alt-down" if self.tasks.prefs.manual() => {
                if task.column() == Stage::Done {
                    return;
                }
                let lane = &self.tasks.view.groups[task.column() as usize].tasks;
                let Some(i) = lane.iter().position(|t| t.path == task.path) else {
                    return;
                };
                if (key == "alt-up" && i == 0) || (key == "alt-down" && i + 1 == lane.len()) {
                    return;
                }
                let anchor = lane
                    .get(if key == "alt-up" { i - 1 } else { i + 2 })
                    .map(|t| t.path.clone());
                self.move_task(
                    task.clone(),
                    task.column(),
                    anchor.as_deref().map_or(Insertion::Last, Insertion::Before),
                    w,
                    cx,
                );
            }
            _ => {}
        }
    }

    fn toggle_done(&mut self, task: Arc<TaskNote>, w: &mut Window, cx: &mut Context<Self>) {
        let status = if task.status == Status::Open {
            Status::Done
        } else {
            Status::Open
        };
        self.change_task(task, Change::Status(status), w, cx);
    }

    fn navigate_task(&mut self, key: &str, cx: &mut Context<Self>) {
        let state = &mut self.tasks;
        state.hovered = None;
        let items: Vec<_> = state.visible_tasks().collect();
        if items.is_empty() {
            return;
        }
        let current = items
            .iter()
            .position(|(_, _, task)| state.cursor.as_ref() == Some(&task.path));
        let next = match (key, current) {
            ("end", _) | ("up", None) => items.len() - 1,
            ("home", _) | (_, None) => 0,
            ("down", Some(i)) => (i + 1).min(items.len() - 1),
            ("up", Some(i)) => i.saturating_sub(1),
            ("right", Some(i)) => items
                .iter()
                .position(|(g, _, _)| *g > items[i].0)
                .unwrap_or(i),
            ("left", Some(i)) => items
                .iter()
                .rposition(|(g, _, _)| *g < items[i].0)
                .and_then(|j| items.iter().position(|(g, _, _)| *g == items[j].0))
                .unwrap_or(i),
            _ => return,
        };
        let (g, i, task) = items[next];
        state.cursor = Some(task.path.clone());
        state.reveal_slot(g, i);
        cx.notify();
    }

    pub(super) fn board_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup_key(event, w, cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if self.busy || self.tasks.editing() || m.platform || m.alt || m.control {
            return;
        }
        // Holding Escape after dismissing a visit must not clear the restored
        // search or close the board underneath it.
        if key == "escape" && event.is_held {
            cx.stop_propagation();
            return;
        }
        if let Some(search) = &self.tasks.search
            && search.field.read(cx).has_focus(w)
        {
            if search.field.read(cx).input.marked().is_some() {
                return;
            }
            match key {
                "escape" => self.clear_task_search(w, cx),
                "enter" | "tab" => {
                    self.save_task_preferences();
                    self.focus_tasks(w, cx);
                    self.navigate_task("home", cx);
                }
                _ => return,
            }
        } else {
            if (m.shift || event.is_held) && matches!(key, "p" | "e" | "enter" | "space" | "f2") {
                return;
            }
            let task = matches!(key, "p" | "e" | "enter")
                .then(|| self.tasks.hovered_task())
                .flatten()
                .or_else(|| self.tasks.selected());
            match key {
                "u" if !event.is_held && !m.shift && self.undo_task_action(None, w, cx) => {}
                "j" if self.tasks.created_outside.is_some() => self.open_created_task(w, cx),
                "escape" if self.tasks.origin.is_none() && self.tasks.created_outside.is_some() => {
                    self.tasks.created_outside = None;
                    cx.notify();
                }
                "escape" | "k" if self.tasks.origin.is_some() => {
                    if !event.is_held && !m.shift {
                        self.finish_reveal(key == "k", w, cx);
                    }
                }
                "escape"
                    if self.tasks.search.is_some()
                        || !self.tasks.prefs.filters.search.is_empty() =>
                {
                    self.clear_task_search(w, cx)
                }
                "escape" if self.chrome.focused() => return,
                "escape" => self.toggle_tasks(w, cx),
                "home" | "end" | "up" | "down" | "right" | "left" => self.navigate_task(key, cx),
                "n" if m.shift
                    && !event.is_held
                    && self.tasks.loaded
                    && !self.tasks.parked.is_empty() =>
                {
                    self.task_menu(Menu::Drafts, None, w, cx)
                }
                "n" if !event.is_held => self.new_board_task(w, cx),
                "a" if m.shift && !event.is_held => self.show_board_agenda(w, cx),
                "c" => self.open_task_calendar(w, cx),
                "[" | "]" => self.cycle_project(key == "[", cx),
                "f" if self.tasks.loaded => self.task_menu(
                    if m.shift { Menu::Rules } else { Menu::Filter },
                    None,
                    w,
                    cx,
                ),
                "o" if self.tasks.loaded => self.task_menu(Menu::Sort, None, w, cx),
                "g" if self.tasks.loaded
                    && (self.tasks.index.layout_error.is_none()
                        || self.tasks.recovery.is_some()) =>
                {
                    self.task_menu(Menu::Projects, None, w, cx)
                }
                "/" => self.search_tasks(w, cx),
                "enter" | "space" if let Some(task) = task => self.open_task(&task, None, w, cx),
                "d" if let Some(task) = task => self.task_menu(Menu::Due(task), None, w, cx),
                "e" | "f2" if let Some(task) = task => {
                    self.task_form(Some(task.clone()), task.fields.stage, false, w, cx)
                }
                "p" if let Some(task) = task => self.pin_task(&task, w, cx),
                "t" if let Some(ref task) = task
                    && !task.fields.tags.is_empty() =>
                {
                    self.task_menu(Menu::Tags(task.clone()), None, w, cx);
                }
                "s" if m.shift
                    && let Some(task) = task =>
                {
                    if !task.checks.is_empty() && !event.is_held {
                        self.expand_subtasks(&task.path, w, cx);
                    }
                }
                "s" if let Some(task) = task => {
                    self.task_form(Some(task.clone()), task.fields.stage, true, w, cx)
                }
                _ => return,
            }
        }
        cx.stop_propagation();
    }
}
