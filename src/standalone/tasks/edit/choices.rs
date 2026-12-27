//! Searchable suggestions for task fields. Selections edit only the draft,
//! through the same local undo history as a typed change.
use super::*;

// A tag in YAML can contain a literal comma. Preserve it across editing,
// toggling another tag, clipboard paste and undo in the single-line field.
pub(super) fn display_tags(tags: &[String]) -> String {
    tags.iter()
        .map(|s| s.replace('\\', "\\\\").replace(',', "\\,"))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(in crate::standalone::tasks) fn input_tags(text: &str) -> Vec<String> {
    let mut chars = text.chars().peekable();
    let mut tags = vec![];
    let mut value = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\\' if matches!(chars.peek(), Some(',' | '\\')) => value.push(chars.next().unwrap()),
            ',' => tags.push(std::mem::take(&mut value)),
            _ => value.push(c),
        }
    }
    tags.push(value);
    note::tags(tags.iter().map(String::as_str))
}

#[derive(PartialEq, Eq)]
pub(in crate::standalone::tasks) struct Choice {
    pub name: String,
    pub color: Option<u32>,
    pub selected: bool,
}

pub(in crate::standalone::tasks) struct Choices {
    pub kind: Field,
    pub search: Search,
    options: Vec<Choice>,
    // Frozen alongside options. Even identical titles in the same project
    // resolve to their own path and revision, never to the first text match.
    targets: Vec<Arc<TaskNote>>,
    query: String,
    visible: Vec<usize>,
    create: Option<Choice>,
    pub cursor: usize,
    pub scroll: UniformListScrollHandle,
}

impl Choices {
    fn task_options(targets: &[Arc<TaskNote>]) -> Vec<Choice> {
        targets
            .iter()
            .map(|task| Choice {
                name: task.fields.title.clone(),
                selected: false,
                color: None,
            })
            .collect()
    }

    fn refresh_targets(&mut self, targets: Vec<Arc<TaskNote>>) {
        let selected = self.target(self.cursor).map(|t| t.path.clone());
        self.options = Self::task_options(&targets);
        self.targets = targets;
        self.filter(self.query.clone());
        if let Some(path) = selected
            && let Some(row) = self
                .visible
                .iter()
                .position(|&i| self.targets[i].path == path)
        {
            self.cursor = row;
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
    }

    pub fn len(&self) -> usize {
        self.visible.len() + usize::from(self.create.is_some())
    }

    pub fn row(&self, row: usize) -> Option<&Choice> {
        if row == self.visible.len() {
            self.create.as_ref()
        } else {
            self.options.get(*self.visible.get(row)?)
        }
    }

    pub fn is_create(&self, row: usize) -> bool {
        row == self.visible.len() && self.create.is_some()
    }

    pub fn target(&self, row: usize) -> Option<&Arc<TaskNote>> {
        self.targets.get(*self.visible.get(row)?)
    }

    fn filter(&mut self, query: String) {
        let key = query.to_lowercase();
        let mut exact = None;
        self.visible.clear();
        for (i, option) in self.options.iter().enumerate() {
            let name = option.name.to_lowercase();
            if name.contains(&key)
                || self.targets.get(i).is_some_and(|task| {
                    task.fields.project.to_lowercase().contains(&key)
                        || task.path.to_string_lossy().to_lowercase().contains(&key)
                })
            {
                if name == key || (key.is_empty() && option.selected && exact.is_none()) {
                    exact = Some(self.visible.len());
                }
                self.visible.push(i);
            }
        }
        self.create =
            (self.kind == Field::Tags && !query.is_empty() && exact.is_none()).then(|| Choice {
                name: query.clone(),
                color: None,
                selected: false,
            });
        self.query = query;
        self.cursor = exact.unwrap_or(if self.create.is_some() {
            self.visible.len()
        } else {
            0
        });
        if self.len() > 0 {
            self.scroll
                .scroll_to_item(self.cursor, ScrollStrategy::Nearest);
        }
    }
}

fn replace_field(field: &Entity<PlainTextEditor>, value: &str, cx: &mut App) -> Result<(), String> {
    field.update(cx, |editor, cx| {
        if editor.input.text() == value {
            return Ok(());
        }
        let snapshot = editor.input.session.snapshot();
        let edit = Edit::new(0..snapshot.text().len_bytes(), value);
        editor
            .apply_host_edit(snapshot.revision, edit, cx)
            .map_err(|e| e.to_string())
    })
}

impl AppView {
    // The workspace may be rescanned while a dialog or its picker is open.
    // Only new captures follow project deletion back to Inbox. Never rewrite
    // the original project of an existing task or a column-owned draft.
    pub(in crate::standalone::tasks) fn reconcile_editor_choices(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(form) = self.tasks.form.as_ref() else {
            return true;
        };
        if !self.busy
            && !form.stale(self)
            && form
                .choices
                .as_ref()
                .is_some_and(|picker| picker.kind == Field::BlockedBy)
        {
            let targets = form.candidates(&self.tasks.view);
            if let Some(picker) = self.tasks.form.as_mut().and_then(|f| f.choices.as_mut()) {
                picker.refresh_targets(targets);
            }
        }
        let Some(form) = self.tasks.form.as_ref() else {
            return true;
        };
        if self.busy
            || !self.tasks.loaded
            || !form.modal_editor()
            || (form.capture.is_none() && form.calendar.is_none())
            || form.stale(self)
            || self.tasks.index.layout_error.is_some()
        {
            return true;
        }
        let choosing = form
            .choices
            .as_ref()
            .is_some_and(|picker| picker.kind == Field::Project);
        if form.task.is_some() && !choosing {
            return true;
        }
        let current = form.text(Field::Project, cx);
        let mut options = self.task_choices(Field::Project, &current, cx);
        let canonical = options
            .iter()
            .find(|option| option.selected)
            .map_or("Inbox", |option| option.name.as_str());
        if form.task.is_none() && canonical != current {
            let (index, (_, field)) = form
                .items
                .iter()
                .enumerate()
                .find(|(_, (key, _))| *key == Field::Project)
                .unwrap();
            if let Err(message) = replace_field(field, canonical, cx) {
                self.tasks.error = Some(message);
                cx.notify();
                return false;
            }
            if let Some(calendar) = self.tasks.form.as_mut().unwrap().calendar.as_mut()
                && calendar.original[index] == current
            {
                calendar.original[index] = canonical.to_owned();
            }
            if choosing {
                let selected = canonical.to_lowercase();
                for option in &mut options {
                    option.selected = option.name.to_lowercase() == selected;
                }
            }
            cx.notify();
        }
        if choosing
            && let Some(picker) = self.tasks.form.as_mut().and_then(|f| f.choices.as_mut())
            && picker.options != options
        {
            picker.options = options;
            picker.filter(picker.query.clone());
            cx.notify();
        }
        true
    }

    fn task_choices(&self, kind: Field, current: &str, cx: &App) -> Vec<Choice> {
        if kind == Field::Project {
            // Calendar uses the lightweight workspace projection. It still
            // needs configured projects that have no matching task yet.
            let key = note::normalize(current).to_lowercase();
            let key = if key.is_empty() { "inbox" } else { &key };
            return self
                .tasks
                .index
                .layout
                .with_discovered(&self.tasks.view.ordered)
                .into_iter()
                .map(|project| Choice {
                    selected: project.name.to_lowercase() == key,
                    name: project.name,
                    color: Some(project.color),
                })
                .collect();
        }
        let selected = input_tags(current);
        let suggestions = self
            .explorer
            .property_values("tags", &self.property_buffers(cx));
        let tags = self.tasks.tag_options(&selected, &suggestions);
        let keys: HashSet<_> = selected.iter().map(|tag| tag.to_lowercase()).collect();
        tags.into_iter()
            .map(|name| Choice {
                selected: keys.contains(&name.to_lowercase()),
                name,
                color: None,
            })
            .collect()
    }

    pub(in crate::standalone::tasks) fn toggle_task_choices(
        &mut self,
        kind: Field,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &self.tasks.form else { return };
        if self.busy
            || form.kind() != Field::Title
            || form.stale(self)
            || form
                .items
                .iter()
                .any(|(_, field)| field.read(cx).input.held())
        {
            return;
        }
        if form
            .choices
            .as_ref()
            .is_some_and(|picker| picker.kind == kind)
        {
            self.dismiss_task_choices(w, cx);
            return;
        }
        let prompt = match kind {
            Field::Project => "Search projects",
            Field::Tags => "Search tags",
            Field::BlockedBy if form.blockers.expanded => "Search tasks, projects or paths",
            _ => return,
        };
        let (options, targets) = if kind == Field::BlockedBy {
            let targets = form.candidates(&self.tasks.view);
            let options = Choices::task_options(&targets);
            (options, targets)
        } else {
            (self.task_choices(kind, &form.text(kind, cx), cx), vec![])
        };
        let field = cx.new(|cx| PlainTextEditor::search_field(prompt, self.dark, w, cx));
        let subscription = cx.observe(&field, |app, owner, cx| {
            let Some(picker) = app
                .tasks
                .form
                .as_mut()
                .and_then(|f| f.choices.as_mut())
                .filter(|picker| picker.search.field == owner)
            else {
                return;
            };
            let query = note::normalize(&owner.read(cx).input.text());
            if query != picker.query {
                picker.filter(query);
                cx.notify();
            }
        });
        field.update(cx, |editor, cx| editor.focus(w, cx));
        let mut picker = Box::new(Choices {
            kind,
            options,
            targets,
            query: String::new(),
            cursor: 0,
            visible: vec![],
            create: None,
            scroll: UniformListScrollHandle::new(),
            search: Search {
                field,
                _subscription: subscription,
            },
        });
        picker.filter(String::new());
        let form = self.tasks.form.as_mut().unwrap();
        form.due_picker = None;
        form.choices = Some(picker);
        cx.notify();
    }

    pub(in crate::standalone::tasks) fn dismiss_task_choices(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(form) = &mut self.tasks.form
            && let Some(picker) = form.choices.take()
            && let Some((_, field)) = form.items.iter().find(|(key, _)| *key == picker.kind)
        {
            if picker.kind == Field::BlockedBy {
                w.focus(&form.blockers.pick, cx);
            } else {
                w.focus(&field.focus_handle(cx), cx);
            }
            cx.notify();
        }
    }

    pub(in crate::standalone::tasks) fn pick_task_choice(
        &mut self,
        owner: EntityId,
        row: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tasks.form.as_ref().is_none_or(|form| form.stale(self)) {
            return;
        }
        let form = self.tasks.form.as_mut().unwrap();
        let Some(picker) = form.choices.as_mut() else {
            return;
        };
        if owner != picker.search.field.entity_id() || picker.search.field.read(cx).input.held() {
            return;
        }
        let Some(choice) = picker.row(row) else {
            return;
        };
        if picker.kind == Field::BlockedBy {
            if let Some(task) = picker.target(row).cloned() {
                self.select_prerequisite(task, w, cx);
            }
            return;
        }
        let Some((_, field)) = form.items.iter().find(|(key, _)| *key == picker.kind) else {
            return;
        };
        let value = if picker.kind == Field::Project {
            choice.name.clone()
        } else {
            let mut tags = input_tags(&field.read(cx).input.text());
            let key = choice.name.to_lowercase();
            if choice.selected {
                tags.retain(|tag| tag.to_lowercase() != key);
            } else {
                tags.push(choice.name.clone());
            }
            display_tags(&tags)
        };
        if let Err(message) = replace_field(field, &value, cx) {
            self.tasks.error = Some(message);
            cx.notify();
            return;
        }
        self.tasks.error = None;
        if picker.kind == Field::Project {
            self.dismiss_task_choices(w, cx);
            return;
        }
        if let Some(&index) = picker.visible.get(row) {
            picker.options[index].selected = !picker.options[index].selected;
            picker.cursor = row;
        } else if let Some(mut new) = picker.create.take() {
            new.selected = true;
            picker.options.push(new);
            self.tasks.error = replace_field(&picker.search.field, "", cx).err();
            picker.filter(String::new());
            picker.cursor = picker.options.len() - 1;
            picker
                .scroll
                .scroll_to_item(picker.cursor, ScrollStrategy::Nearest);
        }
        w.focus(&picker.search.field.focus_handle(cx), cx);
        cx.notify();
    }

    pub(in crate::standalone::tasks) fn task_choice_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.tasks.form.as_mut().and_then(|f| f.choices.as_mut()) else {
            return;
        };
        let input = picker.search.field.read(cx);
        let m = event.keystroke.modifiers;
        if self.busy
            || input.input.held()
            || input.context_menu_open(cx)
            || m.platform
            || m.control
            || m.alt
        {
            return;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "escape" if event.is_held => {}
            "escape" | "tab" => self.dismiss_task_choices(w, cx),
            "up" | "down" if picker.len() > 0 => {
                let step = if key == "up" { picker.len() - 1 } else { 1 };
                picker.cursor = (picker.cursor + step) % picker.len();
                picker
                    .scroll
                    .scroll_to_item(picker.cursor, ScrollStrategy::Nearest);
                cx.notify();
            }
            "enter" => {
                if !event.is_held {
                    let owner = picker.search.field.entity_id();
                    let row = picker.cursor;
                    self.pick_task_choice(owner, row, w, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::{display_tags, input_tags};

    #[test]
    fn escaped_tags_round_trip_when_adding_removing_and_typing() {
        let values = vec![
            r"cars, trains".to_owned(),
            r"one\two".into(),
            r"x\, y".into(),
            "Café".into(),
        ];
        let text = display_tags(&values);
        assert_eq!(input_tags(&text), values);
        assert_eq!(input_tags(&format!("{text}, extra, café")).len(), 5);
        assert_eq!(input_tags(r"C:\notes, A\,B, A\,b, "), [r"C:\notes", "A,B"]);
    }
}
