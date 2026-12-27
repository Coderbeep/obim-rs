//! Native single-line fields use the editor's text services, clipboard and
//! local undo. Keep an immutable task snapshot until Save for stale-edit checks.
mod blockers;
use blockers::Blockers;
mod capture;
pub(super) mod choices;
mod controls;
use controls::EditorControls;
mod inline;
use inline::Slot;
mod date;
use super::*;
use super::{
    note::{Fields, Priority},
    write::Write,
};
use crate::standalone::{
    explorer::Folder,
    ui::{
        date_input::{display_date, input_date},
        date_picker,
    },
};
use board::{Due, ProjectEdit};
use choices::{Choices, display_tags, input_tags};
use std::sync::Weak;

pub(super) struct Search {
    pub field: Entity<PlainTextEditor>,
    _subscription: Subscription,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Title,
    Project,
    Due,
    Tags,
    Details,
    BlockedBy,
    Subtask,
    From,
    Through,
    Filter,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Project => "Project",
            Self::Due => "Due date",
            Self::Tags => "Tags",
            Self::Details => "Notes",
            Self::BlockedBy => "Blocked by",
            Self::Subtask => "Subtask",
            Self::From => "From",
            Self::Through => "Through",
            Self::Filter => "Filter name",
        }
    }
}

enum TaskEntry {
    Global,
    Board,
    Calendar(CalendarForm),
}

// Global capture can interrupt an inline editor. Its parked form keeps
// the focused control while this ID selects the exact draft to resume.
enum CaptureOrigin {
    Note(FocusHandle),
    Board(FocusHandle),
    Draft(EntityId),
}

struct CalendarForm {
    day: note::Date,
    reschedule: bool,
}

pub(super) struct CalendarDraft {
    previous: FocusHandle,
    folder: Weak<Folder>,
    original: Vec<String>,
    stage: Stage,
    priority: Option<Priority>,
    pub month: Option<(Option<note::Date>, note::Date)>,
}

#[derive(Clone, Copy)]
pub(super) enum Vacated {
    Row(Stage, usize),
    Board,
}

pub(super) struct Form {
    slot: Option<Slot>,
    // A folded column remembers which of its drafts to show on expansion.
    folded: Option<(String, Stage)>,
    resume_focus: std::cell::Cell<Option<FocusHandle>>,
    // Keep an interrupted edit inline even when the entire group disappears.
    pub vacated: Option<Vacated>,
    capture: Option<CaptureOrigin>,
    pub source: Option<capture::Source>,
    pub rename: Option<String>,
    pub task: Option<Arc<TaskNote>>,
    pub items: Vec<(Field, Entity<PlainTextEditor>)>,
    pub priorities: FocusHandle,
    pub controls: EditorControls,
    pub blockers: Blockers,
    pub priority: Option<Priority>,
    pub stage: Stage,
    // A provisional day. Only an explicit choice changes the text input.
    pub due_picker: Option<note::Date>,
    pub date_field: Field,
    pub choices: Option<Box<Choices>>,
    _validation: Vec<Subscription>,
    pub replace_filter: Option<board::FilterPart>,
    // Calendar drafts belong to the current workspace, independent of the
    // open board project, filtering and last active document.
    pub calendar: Option<CalendarDraft>,
}

const NAME_REQUIRED: &str = "Enter a task name.";
const NAME_LINE: &str = "Use a single line for the task name.";
const DATE_INVALID: &str = "Enter a real date in DD-MM-YYYY format.";

impl Form {
    pub fn validation(&self, cx: &App, submitting: bool) -> Option<(Field, &'static str)> {
        if self.kind() == Field::Title {
            let name = self.items[0].1.read(cx).input.text();
            if name.trim().is_empty() && (submitting || !name.is_empty()) {
                return Some((Field::Title, NAME_REQUIRED));
            }
            if name.trim().contains(char::is_control) {
                return Some((Field::Title, NAME_LINE));
            }
        }
        if matches!(self.kind(), Field::Title | Field::Due) {
            let due = self.text(Field::Due, cx);
            if !due.is_empty() && input_date(&due).is_none() {
                return Some((Field::Due, DATE_INVALID));
            }
            if note::blocker(&self.text(Field::BlockedBy, cx)).is_err() {
                return Some((Field::BlockedBy, note::BLOCKER_ERROR));
            }
        }
        None
    }

    pub fn kind(&self) -> Field {
        self.items[0].0
    }
    pub fn subtask(&self) -> bool {
        self.items[0].0 == Field::Subtask
    }

    pub(super) fn submit_issue(&self, cx: &App) -> Option<&'static str> {
        self.validation(cx, true).map(|(_, text)| text).or_else(|| {
            (self.subtask() && self.items[0].1.read(cx).input.text().trim().is_empty())
                .then_some("Enter a subtask.")
        })
    }

    pub(super) fn temporary_focus(&self, w: &Window, cx: &App) -> bool {
        self.choices
            .as_ref()
            .is_some_and(|picker| picker.search.field.read(cx).has_focus(w))
            || (self.vacated.is_some()
                && (self.controls.copy.is_focused(w)
                    || self.controls.recovery.is_focused(w)
                    || self.controls.cancel.is_focused(w)))
            || (self.inline()
                && self.vacated.is_none()
                && (self.controls.submit.is_focused(w)
                    || self.priorities.is_focused(w)
                    || self.blockers.focused(w).is_some()
                    || self
                        .items
                        .iter()
                        .any(|(_, field)| field.read(cx).has_focus(w))))
    }

    pub fn project(&self) -> bool {
        self.items[0].0 == Field::Project
    }

    pub fn heading(&self) -> &'static str {
        match self.kind() {
            Field::Project if self.rename.is_some() => "Rename project",
            Field::Project => "New project",
            Field::Subtask => "Add subtask",
            Field::Due => "Reschedule task",
            Field::From => "Filter by due date",
            Field::Filter => "Save filter",
            _ if self.task.is_some() => "Edit task",
            _ => "New task",
        }
    }

    pub(super) fn authored(&self, cx: &App) -> bool {
        self.calendar.as_ref().is_some_and(|draft| {
            self.stage != draft.stage
                || self.priority != draft.priority
                || (self.kind() == Field::Title && self.blockers.changed(self.task.as_deref()))
                || self
                    .items
                    .iter()
                    .zip(&draft.original)
                    .any(|((_, field), text)| field.read(cx).input.text() != *text)
        })
    }

    pub(super) fn stale(&self, app: &AppView) -> bool {
        self.vacated.is_some()
            || self.calendar.as_ref().is_some_and(|draft| {
                app.explorer.switching()
                    || app.explorer.opening.is_some()
                    || !app
                        .explorer
                        .folder
                        .as_ref()
                        .is_some_and(|folder| draft.folder.ptr_eq(&Arc::downgrade(folder)))
            })
    }

    fn copy_text(&self, cx: &App) -> String {
        let markdown = match self.collect(cx) {
            Ok(Write::New { source, .. }) => Some(source),
            Ok(Write::Note(_, Change::Fields(fields))) => {
                note::create(&fields, "", note::today()).ok()
            }
            Ok(Write::Note(task, Change::Due(date))) => {
                let mut fields = task.fields.clone();
                fields.due = date;
                note::create(&fields, "", note::today()).ok()
            }
            _ => None,
        };
        // Invalid or unfinished inputs must remain recoverable too.
        let mut text = markdown.unwrap_or_else(|| {
            let mut rows = vec![];
            if let Some(task) = &self.task {
                rows.push(task.path.display().to_string());
            }
            for (key, field) in &self.items {
                rows.push(format!("{}: {}", key.label(), field.read(cx).input.text()));
            }
            for id in self.blockers.ids() {
                rows.push(format!("Depends on: {id}"));
            }
            rows.push(format!("Stage: {}", self.stage.label()));
            if let Some(priority) = self.priority {
                rows.push(format!("Priority: {}", priority.label()));
            }
            rows.join(
                "
",
            )
        });
        // A new prerequisite may not have a persisted ID yet. Keep the
        // original target recoverable when copying a stale draft.
        for (id, task) in self.blockers.pending() {
            if task.id.is_none() {
                text.push_str(&format!(
                    "\n\nPending prerequisite: {} ({id})",
                    task.path.display()
                ));
            }
        }
        text
    }

    pub(super) fn selected_date(&self, cx: &App) -> Option<note::Date> {
        input_date(&self.text(Field::Due, cx))
    }

    fn date_range(&self, cx: &App) -> io::Result<Due> {
        let from = self.text(Field::From, cx);
        let through = self.text(Field::Through, cx);
        let invalid = || io::Error::other("Enter valid dates in DD-MM-YYYY format.");
        let start = input_date(&from).ok_or_else(invalid)?;
        let end = if through.is_empty() {
            start
        } else {
            input_date(&through).ok_or_else(invalid)?
        };
        if end < start {
            return Err(io::Error::other(
                "The end date must be on or after the start.",
            ));
        }
        Ok(Due::Range(start, end))
    }

    fn text(&self, key: Field, cx: &App) -> String {
        self.items
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, e)| e.read(cx).input.text().trim().to_owned())
            .unwrap_or_default()
    }

    fn collect(&self, cx: &App) -> io::Result<Write> {
        if self.project() {
            let name = note::normalize(&self.text(Field::Project, cx));
            if name.is_empty() {
                return Err(io::Error::other("Enter a project name."));
            }
            return Ok(Write::Project(ProjectEdit::Create {
                name,
                color: 0x89c0fa,
            }));
        }
        if self.subtask() {
            let text = self.text(Field::Subtask, cx);
            if text.is_empty() {
                return Err(io::Error::other("Enter a subtask."));
            }
            return Ok(Write::Note(
                self.task.clone().unwrap(),
                Change::Append(text),
            ));
        }
        let due = self.text(Field::Due, cx);
        let date = if due.is_empty() {
            None
        } else {
            Some(input_date(&due).ok_or_else(|| io::Error::other(DATE_INVALID))?)
        };
        if self.kind() == Field::Due {
            return Ok(Write::Note(self.task.clone().unwrap(), Change::Due(date)));
        }
        let project = note::normalize(&self.text(Field::Project, cx));
        let tags = self.text(Field::Tags, cx);
        let tags = if let Some(task) = &self.task
            && display_tags(&task.fields.tags) == tags
        {
            task.fields.tags.clone()
        } else {
            input_tags(&tags)
        };
        let fields = Fields {
            title: self.text(Field::Title, cx),
            due: date,
            project: if project.is_empty() {
                "Inbox".to_owned()
            } else {
                project
            },
            stage: if self.stage == Stage::Done {
                Stage::Backlog
            } else {
                self.stage
            },
            priority: self.priority,
            blocked_by: note::blocker(&self.text(Field::BlockedBy, cx))?,
            dependencies: self.blockers.ids().collect(),
            tags,
        };
        if let Some(task) = &self.task {
            return Ok(Write::Note(task.clone(), Change::Fields(fields)));
        }
        let today = note::today();
        let mut source = note::create(&fields, &self.creation_body(cx), today)?;
        if self.stage == Stage::Done {
            let task = note::parse(Path::new("new.md").into(), &source, SystemTime::now())
                .ok_or_else(|| io::Error::other("Couldn’t read the new task."))?;
            source = Change::Status(Status::Done).apply(&task, &source, today)?;
        }
        Ok(Write::New {
            title: fields.title,
            source,
            project: fields.project,
        })
    }
}

impl Tasks {
    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn prerequisite_choice_bounds(&self) -> Bounds<Pixels> {
        let picker = self
            .form
            .as_ref()
            .and_then(|f| f.choices.as_ref())
            .filter(|picker| picker.kind == Field::BlockedBy && picker.len() == 1)
            .expect("one matching blocking task");
        picker.scroll.0.borrow().base_handle.bounds()
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn task_form_scroll(&self) -> ScrollHandle {
        self.form.as_ref().unwrap().controls.scroll.clone()
    }

    pub(super) fn capturing(&self) -> bool {
        matches!(
            self.form.as_ref().and_then(|form| form.capture.as_ref()),
            Some(CaptureOrigin::Note(_))
        )
    }

    pub(super) fn preserve_capture_view(&self) -> bool {
        self.form
            .as_ref()
            .is_some_and(|form| form.capture.is_some())
    }

    pub fn appearance(&self, dark: Option<bool>, cx: &mut App) {
        for field in self
            .fields()
            .chain(
                self.origin
                    .iter()
                    .filter_map(|origin| origin.search.as_ref().map(|s| &s.field)),
            )
            .chain(
                self.parked
                    .iter()
                    .flat_map(|form| form.items.iter().map(|(_, field)| field)),
            )
        {
            field.update(cx, |e, cx| e.set_dark_mode(dark, cx));
        }
    }

    pub(in crate::standalone) fn field_menu_open(&self, cx: &App) -> bool {
        self.fields()
            .any(|field| field.read(cx).context_menu_open(cx))
    }

    pub(in crate::standalone) fn zoom_changed(&self, cx: &mut App) {
        self.sync_lists();
        for field in self.fields() {
            field.update(cx, |_, cx| cx.notify());
        }
    }

    fn fields(&self) -> impl Iterator<Item = &Entity<PlainTextEditor>> {
        self.form
            .iter()
            .flat_map(|form| form.items.iter().map(|(_, field)| field))
            .chain(
                self.form
                    .iter()
                    .filter_map(|form| form.choices.as_ref().map(|choices| &choices.search.field)),
            )
            .chain(self.search.iter().map(|s| &s.field))
            .chain(self.sort_search())
            .chain(self.filter_search_field())
    }
}

impl AppView {
    pub(super) fn settings_form(
        &mut self,
        key: Field,
        rename: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tasks.editing() {
            return;
        }
        self.tasks.popup = None;
        self.tasks.error = None;
        let initial = match key {
            Field::Project | Field::Filter => vec![(key, rename.clone().unwrap_or_default())],
            Field::From => {
                let (start, end) = match self.tasks.prefs.filters.due {
                    Due::Range(start, end) => (display_date(start), display_date(end)),
                    _ => (display_date(note::today()), String::new()),
                };
                vec![(Field::From, start), (Field::Through, end)]
            }
            _ => return,
        };
        let items: Vec<_> = initial
            .into_iter()
            .map(|(key, value)| (key, cx.new(|cx| date::field(key, &value, self.dark, w, cx))))
            .collect();
        items[0].1.update(cx, |field, cx| field.focus(w, cx));
        self.tasks.form = Some(Form {
            priorities: cx.focus_handle(),
            controls: EditorControls::new(cx),
            blockers: Blockers::new(None, cx),
            slot: None,
            folded: None,
            resume_focus: Default::default(),
            vacated: None,
            capture: None,
            source: None,
            rename,
            due_picker: None,
            date_field: Field::From,
            _validation: vec![],
            choices: None,
            replace_filter: None,
            calendar: None,
            task: None,
            items,
            stage: Stage::Backlog,
            priority: None,
        });
        cx.notify();
    }

    pub(super) fn toggle_task_date(&mut self, key: Field, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.tasks.form else {
            return;
        };
        let Some((_, field)) = form.items.iter().find(|(target, _)| *target == key) else {
            return;
        };
        if self.busy || field.read(cx).input.held() {
            return;
        }
        form.choices = None;
        if form.due_picker.take().is_none() || form.date_field != key {
            let date = input_date(&form.text(key, cx))
                .or_else(|| {
                    if key == Field::Through {
                        input_date(&form.text(Field::From, cx))
                    } else {
                        None
                    }
                })
                .filter(date_picker::valid);
            form.date_field = key;
            form.due_picker = Some(date.unwrap_or_else(note::today));
        }
        w.focus(&field.focus_handle(cx), cx);
        cx.notify();
    }

    // Capture before the editor changes the caret or the form handles Return.
    pub(super) fn task_date_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &mut self.tasks.form else {
            return;
        };
        let Some(day) = form.due_picker else { return };
        let m = event.keystroke.modifiers;
        if self.busy
            || m.platform
            || m.alt
            || m.control
            || form.items.iter().any(|(_, field)| {
                let editor = field.read(cx);
                editor.input.held() || editor.context_menu_open(cx)
            })
        {
            return;
        }
        match event.keystroke.key.as_str() {
            "enter" | "space" => self.fill_task_date(Some(day), w, cx),
            "tab" if form.kind() == Field::Due => {
                form.due_picker = None;
                cx.notify();
            }
            "escape" => {
                form.due_picker = None;
                cx.notify();
            }
            key => {
                form.due_picker = date_picker::moved_day(day, key);
                cx.notify();
                if form.due_picker.is_none() {
                    // Let Tab and typing reach the original form.
                    return;
                }
            }
        }
        cx.stop_propagation();
    }

    pub(super) fn fill_task_date(
        &mut self,
        date: Option<note::Date>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let Some(form) = self.tasks.form.as_mut() else {
            return;
        };
        form.due_picker = None;
        let Some((_, field)) = form.items.iter().find(|(key, _)| *key == form.date_field) else {
            return;
        };
        if let Some(calendar) = &mut form.calendar {
            calendar.month = None;
        }
        let value = date.map(display_date).unwrap_or_default();
        let result = field.update(cx, |editor, cx| {
            let snapshot = editor.input.session.snapshot();
            let edit = Edit::new(0..snapshot.text().len_bytes(), &value);
            editor.focus(w, cx);
            editor.apply_host_edit(snapshot.revision, edit, cx)
        });
        self.tasks.error = result.err().map(|e| e.to_string());
        cx.notify();
    }

    pub(in crate::standalone) fn new_task(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            || self.explorer.is_mutating()
            || (self.explorer.name_field().is_some() && !self.explorer.picker_open())
            || self.explorer.opening.is_some()
            || (self.tasks.editing() && !self.tasks.inline_form())
        {
            return;
        }
        if self.explorer.picker_open() {
            if !self.explorer.picker_can_switch(cx) {
                return;
            }
            self.close_picker(w, cx);
        }
        if self.explorer.folder.is_none() {
            self.pick_path(true, Some(crate::standalone::AfterFolder::NewTask), w, cx);
        } else {
            self.show_task_form(None, Stage::Backlog, false, TaskEntry::Global, w, cx);
        }
    }

    pub(in crate::standalone) fn new_calendar_task(
        &mut self,
        day: note::Date,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.explorer.folder.is_none() || !self.can_change_tab(cx) {
            return;
        }
        self.show_task_form(
            None,
            Stage::Backlog,
            false,
            TaskEntry::Calendar(CalendarForm {
                day,
                reschedule: false,
            }),
            w,
            cx,
        );
    }

    pub(super) fn edit_calendar_task(
        &mut self,
        task: Arc<TaskNote>,
        reschedule: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_edit_calendar_task(&task, cx) {
            return;
        }
        let day = self.calendar_day();
        let stage = task.fields.stage;
        self.show_task_form(
            Some(task),
            stage,
            false,
            TaskEntry::Calendar(CalendarForm { day, reschedule }),
            w,
            cx,
        );
    }

    pub(super) fn task_form(
        &mut self,
        task: Option<Arc<TaskNote>>,
        stage: Stage,
        subtask: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_task_form(task, stage, subtask, TaskEntry::Board, w, cx);
    }

    fn show_task_form(
        &mut self,
        task: Option<Arc<TaskNote>>,
        stage: Stage,
        subtask: bool,
        entry: TaskEntry,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() || self.explorer.folder.is_none() {
            return;
        }
        let mut capture = None;
        let (slot, calendar) = match entry {
            TaskEntry::Board => (
                Slot::for_board(&self.tasks, task.as_deref(), stage, subtask),
                None,
            ),
            TaskEntry::Calendar(form) => (None, Some(form)),
            TaskEntry::Global => {
                capture = Some(if let Some(form) = &self.tasks.form {
                    if !form.inline() || form.choices.is_some() || form.due_picker.is_some() {
                        return;
                    }
                    CaptureOrigin::Draft(form.items[0].1.entity_id())
                } else if self.tasks.shown {
                    CaptureOrigin::Board(w.focused(cx).unwrap_or_else(|| self.tasks.focus.clone()))
                } else {
                    CaptureOrigin::Note(
                        w.focused(cx)
                            .unwrap_or_else(|| self.editor.focus_handle(cx)),
                    )
                });
                if !self.park_board_draft(w, cx) {
                    return;
                }
                (None, None)
            }
        };
        if let Some(slot) = &slot {
            if self.resume_task_draft(slot, w, cx) {
                return;
            }
        } else if self.tasks.editing() {
            return;
        }
        let calendar_day = calendar.as_ref().map(|form| form.day);
        let source = matches!(capture, Some(CaptureOrigin::Note(_)))
            .then(|| capture::Source::from_note(self, cx))
            .flatten();
        // Only a board column supplies a project. Calendar starts in Inbox
        // like global capture and adds the day that the user chose.
        let fields = task.as_ref().map(|t| t.fields.clone()).unwrap_or_else(|| {
            let mut fields = Fields::new(if capture.is_some() || calendar_day.is_some() {
                ""
            } else {
                &self.tasks.prefs.project
            });
            fields.due = calendar_day;
            fields
        });
        let calendar_focus = calendar_day.map(|_| {
            w.focused(cx).unwrap_or_else(|| {
                if self.tasks.shown {
                    self.tasks.focus.clone()
                } else {
                    self.editor.focus_handle(cx)
                }
            })
        });
        self.explorer.cancel_open();
        self.tasks.popup = None;
        self.tasks.error = None;
        let mut items = vec![];
        let mut field = |key: Field, text: &str| {
            items.push((key, cx.new(|cx| date::field(key, text, self.dark, w, cx))));
        };
        let due = fields.due.map(display_date).unwrap_or_default();
        if subtask {
            field(Field::Subtask, "");
        } else if calendar.is_some_and(|form| form.reschedule) {
            field(Field::Due, &due);
        } else if slot.is_some() {
            field(Field::Title, &fields.title);
            field(Field::Tags, &display_tags(&fields.tags));
            field(Field::Due, &due);
            // Collection and Copy draft both need the original project.
            field(Field::Project, &fields.project);
            field(Field::BlockedBy, fields.blocked_by.as_deref().unwrap_or(""));
        } else {
            field(Field::Title, &fields.title);
            if task.is_none() {
                field(Field::Details, "");
            }
            field(Field::Project, &fields.project);
            field(Field::Due, &due);
            field(Field::Tags, &display_tags(&fields.tags));
            field(Field::BlockedBy, fields.blocked_by.as_deref().unwrap_or(""));
        }
        let calendar = calendar_focus.map(|previous| CalendarDraft {
            previous,
            folder: Arc::downgrade(self.explorer.folder.as_ref().unwrap()),
            original: items
                .iter()
                .map(|(_, field)| field.read(cx).input.text())
                .collect(),
            stage,
            priority: fields.priority,
            month: None,
        });
        let validation = items
            .iter()
            .filter(|(key, _)| {
                matches!(
                    key,
                    Field::Title | Field::Due | Field::Tags | Field::Subtask | Field::BlockedBy
                )
            })
            .map(|(_, field)| {
                let mut revision = field.read(cx).input.session.snapshot().revision;
                cx.observe(field, move |app, owner, cx| {
                    let current = owner.read(cx).input.session.snapshot().revision;
                    if current != revision
                        && app.tasks.form.as_ref().is_some_and(|form| {
                            form.items.iter().any(|(_, editor)| *editor == owner)
                        })
                    {
                        revision = current;
                        if matches!(
                            app.tasks.error.as_deref(),
                            Some(NAME_REQUIRED | NAME_LINE | DATE_INVALID | note::BLOCKER_ERROR)
                        ) {
                            app.tasks.error = None;
                        }
                        cx.notify();
                    }
                })
            })
            .collect();
        if slot.is_none() {
            items[0].1.update(cx, |e, cx| e.focus(w, cx));
        }
        self.tasks.form = Some(Form {
            priorities: cx.focus_handle(),
            controls: EditorControls::new(cx),
            blockers: Blockers::new((!subtask).then_some(&fields), cx),
            slot,
            folded: None,
            resume_focus: Default::default(),
            vacated: None,
            capture,
            source,
            rename: None,
            due_picker: None,
            date_field: Field::Due,
            _validation: validation,
            choices: None,
            replace_filter: None,
            calendar,
            task,
            items,
            priority: fields.priority,
            stage,
        });
        if self.tasks.inline_form() {
            self.focus_inline_draft(w, cx);
        } else if self.tasks.capturing() {
            self.refresh_tasks(w, cx);
        }
        cx.notify();
    }

    pub(super) fn copy_task_draft(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.tasks.form.as_mut()
            && (form.calendar.is_some() || form.vacated.is_some())
            && !self.busy
        {
            let text = form.copy_text(cx);
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            form.controls.copied = true;
            cx.notify();
        }
    }

    pub(super) fn close_task_form(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(form) = &self.tasks.form
            && form.authored(cx)
        {
            let owner = form.items[0].1.entity_id();
            self.busy = true;
            let response = w.prompt(
                PromptLevel::Warning,
                "Discard task changes?",
                None,
                &[
                    PromptButton::cancel("Keep editing"),
                    PromptButton::new("Discard changes"),
                ],
                cx,
            );
            cx.spawn_in(w, async move |app, cx| {
                let discard = matches!(response.await, Ok(1));
                let _ = app.update_in(cx, |app, w, cx| {
                    app.busy = false;
                    if discard
                        && app
                            .tasks
                            .form
                            .as_ref()
                            .is_some_and(|form| form.items[0].1.entity_id() == owner)
                    {
                        app.tasks.error = None;
                        app.finish_task_form(w, cx);
                    }
                    cx.notify();
                });
            })
            .detach();
            cx.notify();
            return;
        }
        self.tasks.error = None;
        self.finish_task_form(w, cx);
    }

    pub(super) fn finish_task_form(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let form = self.tasks.form.take();
        if form.as_ref().is_some_and(Form::inline) {
            self.tasks.sync_lists();
        }
        if let Some(CaptureOrigin::Note(previous) | CaptureOrigin::Board(previous)) =
            form.as_ref().and_then(|f| f.capture.as_ref())
        {
            w.focus(previous, cx);
        } else if let Some(CaptureOrigin::Draft(owner)) =
            form.as_ref().and_then(|f| f.capture.as_ref())
            && self.tasks.shown
            && let Some(index) = self
                .tasks
                .parked
                .iter()
                .position(|f| f.items[0].1.entity_id() == *owner)
        {
            self.tasks.form = Some(self.tasks.parked.swap_remove(index));
            self.tasks.reconcile_inline_form(None);
            self.focus_inline_draft(w, cx);
        } else if let Some(form) = form
            && form.calendar.is_some()
        {
            if form.stale(self) {
                if self.calendar_visible() {
                    w.focus(&self.inspector.focus, cx);
                } else {
                    self.return_to_editor(w, cx);
                }
            } else if let Some(draft) = form.calendar {
                w.focus(&draft.previous, cx);
            }
        } else if self.tasks.shown && !self.inspector.focus.is_focused(w) {
            self.focus_tasks(w, cx);
        }
        cx.notify();
    }

    pub(in crate::standalone) fn submit_task(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.reconcile_editor_choices(cx) {
            return;
        }
        let Some(form) = &self.tasks.form else {
            return;
        };
        if self.busy
            || form.choices.is_some()
            || form
                .items
                .iter()
                .any(|(_, field)| field.read(cx).input.marked().is_some())
        {
            return;
        }
        if form.stale(self) {
            cx.notify();
            return;
        }
        if form
            .source
            .as_ref()
            .is_some_and(|s| s.included && !s.current(self, cx))
        {
            self.tasks.error = Some(capture::CHANGED.into());
            cx.notify();
            return;
        }
        if let Some(day) = form.due_picker {
            self.fill_task_date(Some(day), w, cx);
            return;
        }
        if let Some((_, message)) = form.validation(cx, true) {
            self.tasks.error = Some(message.into());
            cx.notify();
            return;
        }
        let filters = match form.kind() {
            Field::Filter => Some(self.tasks.prefs.save_filter(&form.text(Field::Filter, cx))),
            Field::From => Some(form.date_range(cx).map(|due| {
                if let Some(origin) = form.replace_filter {
                    self.tasks.prefs.filters.remove(origin);
                }
                self.tasks.prefs.active_filter = None;
                self.tasks.prefs.filters.due = due;
            })),
            _ => None,
        };
        if let Some(result) = filters {
            if let Err(e) = result {
                self.tasks.error = Some(e.to_string());
                cx.notify();
            } else {
                self.close_task_form(w, cx);
                self.update_view(cx);
            }
            return;
        }
        if let Some(from) = &form.rename {
            let to = note::normalize(&form.text(Field::Project, cx));
            self.rename_project(from.clone(), to, w, cx);
            return;
        }
        let write = form.collect(cx).and_then(|write| {
            if let Write::Project(ProjectEdit::Create { name, .. }) = &write
                && self
                    .tasks
                    .view
                    .projects
                    .iter()
                    .any(|p| p.name.to_lowercase() == name.to_lowercase())
            {
                return Err(io::Error::other("A project with this name already exists."));
            }
            Ok(write)
        });
        match write {
            Ok(write) => self.commit_task_form(write, w, cx),
            Err(e) => {
                self.tasks.error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    pub(super) fn form_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &self.tasks.form else {
            return;
        };
        if self.busy
            || form.choices.is_some()
            || form
                .items
                .iter()
                .any(|(_, field)| field.read(cx).input.marked().is_some())
        {
            return;
        }
        if form.stale(self) && self.stale_task_key(event, w, cx) {
            cx.stop_propagation();
            return;
        }
        let Some(form) = &self.tasks.form else { return };
        if matches!(form.kind(), Field::Title | Field::Subtask)
            && self.task_editor_key(event, w, cx)
        {
            cx.stop_propagation();
            return;
        }
        let Some(form) = &self.tasks.form else { return };
        match event.keystroke.key.as_str() {
            "enter" if event.is_held || event.keystroke.modifiers.shift => {}
            "enter" => self.submit_task(w, cx),
            "escape" if !event.is_held => self.close_task_form(w, cx),
            "tab" if form.kind() == Field::Due => self.toggle_task_date(Field::Due, w, cx),
            "tab" => {
                if matches!(form.kind(), Field::Title | Field::Subtask) {
                    return;
                }
                let count = form.items.len();
                let current = form
                    .items
                    .iter()
                    .position(|(_, field)| field.read(cx).has_focus(w))
                    .unwrap_or_default();
                let step = if event.keystroke.modifiers.shift {
                    count - 1
                } else {
                    1
                };
                let next = (current + step) % count;
                form.items[next]
                    .1
                    .update(cx, |editor, cx| editor.focus(w, cx));
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn search_tasks(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.park_board_draft(w, cx) {
            return;
        }
        self.tasks.popup = None;
        let state = &mut self.tasks;
        if state.search.is_none() {
            let field = cx.new(|cx| {
                PlainTextEditor::single_line(
                    &state.prefs.filters.search,
                    "Search tasks",
                    "Search tasks…",
                    self.dark,
                    w,
                    cx,
                )
            });
            let subscription = cx.observe(&field, |app, owner, cx| {
                if app
                    .tasks
                    .search
                    .as_ref()
                    .is_none_or(|search| search.field != owner)
                {
                    return;
                }
                let text = owner.read(cx).input.text();
                if app.tasks.prefs.filters.search != text {
                    app.tasks.prefs.active_filter = None;
                    app.tasks.prefs.filters.search = text;
                    app.tasks.cursor = None;
                    app.tasks.reset_scroll();
                    app.project_tasks(cx);
                }
            });
            state.search = Some(Search {
                field,
                _subscription: subscription,
            });
        }
        state
            .search
            .as_ref()
            .unwrap()
            .field
            .update(cx, |e, cx| e.focus(w, cx));
        cx.notify();
    }

    pub(super) fn clear_task_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.park_board_draft(w, cx) {
            return;
        }
        self.tasks.search = None;
        if !self.tasks.prefs.filters.search.is_empty() {
            self.tasks.prefs.active_filter = None;
        }
        self.tasks.prefs.filters.search.clear();
        self.focus_tasks(w, cx);
        self.update_view(cx);
    }

    pub(in crate::standalone) fn task_menu_key(
        &mut self,
        key: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self
            .tasks
            .fields()
            .find(|f| f.read(cx).has_focus(w))
            .cloned();
        if key == "alt-down"
            && let Some(target) = self.tasks.form.as_ref().and_then(|form| {
                form.items.iter().find_map(|(key, field)| {
                    ((matches!(key, Field::Due | Field::From | Field::Through)
                        || (form.kind() == Field::Title
                            && matches!(key, Field::Project | Field::Tags)))
                        && Some(field) == focused.as_ref())
                    .then_some(*key)
                })
            })
        {
            if matches!(target, Field::Project | Field::Tags) {
                self.toggle_task_choices(target, w, cx);
            } else {
                self.toggle_task_date(target, w, cx);
            }
        } else if key == "cmd-f" {
            self.search_tasks(w, cx);
        } else if key == "cmd-enter" && self.tasks.editing() {
            self.submit_task(w, cx);
        } else if let Some(field) = focused {
            // The modal picker buttons reuse the corresponding field's
            // focus and local Undo stack. Don't paste into a hidden editor.
            if self
                .tasks
                .form
                .as_ref()
                .is_some_and(|form| form.modal_editor() && form.focused_picker(w, cx).is_some())
                && !matches!(key, "cmd-z" | "cmd-shift-z")
            {
                return;
            }
            if matches!(
                key,
                "cmd-z"
                    | "cmd-shift-z"
                    | "cmd-x"
                    | "cmd-c"
                    | "cmd-v"
                    | "cmd-shift-v"
                    | "cmd-a"
                    | "shift-f10"
            ) {
                if let Some(form) = &mut self.tasks.form
                    && form.due_picker.take().is_some()
                {
                    cx.notify();
                }
                field.update(cx, |editor, cx| editor.menu_key(key, w, cx));
            }
        } else if !self.tasks.editing() {
            self.task_shortcut(key, w, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{display_date, input_date, note};

    #[test]
    fn task_inputs_accept_civil_and_iso_dates_without_changing_the_yaml_schema() {
        let leap = note::date("2024-02-29").unwrap();
        assert_eq!(display_date(leap), "29-02-2024");
        for input in ["29-02-2024", "29022024", "2024-02-29"] {
            assert_eq!(input_date(input), Some(leap));
        }
        for input in [
            "29-02-2025",
            "2025-02-29",
            "29022025",
            "12-31-2024",
            "31-04-2026",
            "29-2-2024",
            "01-01-0000",
        ] {
            assert_eq!(input_date(input), None);
        }
        assert_eq!(note::date("29-02-2024"), None);
    }
}
