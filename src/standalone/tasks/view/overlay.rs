//! Board menu contents and commands. The shared menu handles interaction.
mod filters;
mod links;
mod quick_date;
mod sort;
use super::super::edit::Field;
use super::super::{
    board::{COLORS, ProjectEdit},
    write::Write,
};
use super::calendar::TaskAction;
use super::*;
use obim_native_editor::ui::context_menu::{ContextMenu, MenuHost, MenuItem, MenuTrigger};
use std::collections::BTreeSet;

// Sort and filter rules both have several actions per row and a single
// keyboard cursor. Reserve the focus border even on an unselected action.
fn rule_control(
    button: Stateful<Div>,
    field: bool,
    focused: bool,
    checked: Option<bool>,
    p: Palette,
) -> Stateful<Div> {
    button
        .relative()
        .px_0()
        .rounded(px(6.))
        .border_1()
        .border_color(if field {
            rgb(p.line).into()
        } else {
            transparent_black()
        })
        .when_some(checked, |el, checked| el.aria_selected(checked))
        .when(focused, |el| {
            el.aria_active_descendant()
                .bg(rgb(p.fill))
                .border_color(rgb(p.ring))
        })
}

fn rule_panel(
    id: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    p: Palette,
) -> Stateful<Div> {
    popover(p)
        .id(id)
        .role(Role::Group)
        .aria_label(label)
        .track_focus(focus)
        .line_height(px(metrics::BODY_LINE))
        .p(px(7.))
        .bg(rgb(p.panel))
        .shadow_md()
        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
}

#[derive(Default)]
pub(in crate::standalone::tasks) struct Anchors {
    pub(super) day: MenuTrigger,
    pub(super) calendar_task: MenuTrigger,
    pub(super) card: MenuTrigger,
    pub(super) drafts: MenuTrigger,
    pub(super) projects: MenuTrigger,
    pub(super) sort: MenuTrigger,
    pub(super) filter: MenuTrigger,
}

pub(super) enum Menu {
    Day(note::Date),
    CalendarTask(Arc<TaskNote>),
    Card(Arc<TaskNote>),
    Tags(Arc<TaskNote>),
    Priority(Arc<TaskNote>),
    Due(Arc<TaskNote>),
    Drafts,
    Projects,
    Project(String),
    Sort,
    Filter,
    Rules,
}

#[derive(Clone)]
enum CardAction {
    Open,
    OpenBlocker,
    Visit(Arc<TaskNote>),
    QuickDate,
    Priority(Option<Priority>),
    Repair,
    Trash,
    Edit,
    Add,
    Pin,
    Status(Status),
    Move(Stage),
    MoveProject(String),
}

#[derive(Clone)]
enum Choice {
    DailyNote { create: bool },
    DatedTask,
    CalendarTask(Arc<TaskNote>, TaskAction),
    NewEvent,
    Event(crate::standalone::calendar::DayEvent),
    ReviewEvents,
    EventSettings,
    ResumeDraft(EntityId),
    Task(CardAction),
    Settings(Field),
    Saved(usize, bool),
    Project(ProjectEdit),
    RenameProject(String),
    DeleteProject(String),
    RetryProject,
    ReviewProjectTask(Key),
    DismissProject,
    EditFilters,
    RemoveFilter(board::FilterPart),
    Due(Due),
    Priority(Option<Priority>),
    Tag(String),
    Property(String, bool),
    Clear,
}

pub(in crate::standalone::tasks) struct Popup {
    pub(super) source: Menu,
    panel: Panel,
}

enum Panel {
    Menu(ContextMenu<Choice>),
    Sort(sort::Picker),
    Rules(filters::Picker),
    Due(quick_date::QuickDate),
}

type Item = MenuItem<Choice>;

fn calendar_options(task: &Arc<TaskNote>, include_row_actions: bool) -> Vec<Item> {
    let action = |label: &'static str, action| {
        Item::action(label, Choice::CalendarTask(task.clone(), action))
    };
    let repair = !task.issues.is_empty();
    let mut items = vec![
        action("Edit task", TaskAction::Edit)
            .icon(icons::PENCIL)
            .disabled(repair),
        action("Reschedule", TaskAction::Reschedule)
            .icon(CALENDAR)
            .disabled(repair),
    ];
    // The row already has title, checkbox and Next day controls. The
    // keyboard's Day > Tasks submenu needs all of them as menu items.
    if include_row_actions {
        items.extend([
            Item::separator(),
            action("Next day", TaskAction::NextDay)
                .icon(icons::ARROW_RIGHT)
                .disabled(repair || task.next_day().is_none()),
            action("Complete task", TaskAction::Complete)
                .icon(icons::CHECKBOX)
                .disabled(repair),
            action("Open task", TaskAction::Open).icon(icons::FILE_TEXT),
        ]);
    }
    items
}

impl Tasks {
    fn priority_options(&self, task: &TaskNote) -> Vec<Item> {
        [
            Some(Priority::High),
            Some(Priority::Medium),
            Some(Priority::Low),
            None,
        ]
        .into_iter()
        .map(|value| {
            Item::action(
                value.map_or("No priority", Priority::label),
                Choice::Task(CardAction::Priority(value)),
            )
            .radio(value == task.fields.priority)
        })
        .collect()
    }

    fn card_options(&self, task: &TaskNote, dark: bool) -> Vec<Item> {
        use CardAction::{self as Card, Move, MoveProject};
        let active = task.status == Status::Open;
        let repair = !task.issues.is_empty();
        let pinned = self.is_pinned(&task.path);
        let command = |label: &'static str, action| Item::action(label, Choice::Task(action));
        let mut rows = vec![
            command("Open task", Card::Open)
                .icon(icons::FILE_TEXT)
                .shortcut("↵"),
            command(if pinned { "Unpin task" } else { "Pin task" }, Card::Pin)
                .icon(icons::PIN)
                .shortcut("P")
                .disabled(!active || repair || self.index.layout_error.is_some()),
            if active {
                command("Complete task", Card::Status(Status::Done)).icon(icons::CHECKBOX)
            } else {
                command("Reopen task", Card::Status(Status::Open)).icon(icons::REFRESH)
            }
            .shortcut("⌘↵")
            .disabled(repair),
        ];
        if active {
            rows.push(
                command("Cancel task", Card::Status(Status::Cancelled))
                    .icon(icons::BAN)
                    .disabled(repair),
            );
        }
        rows.push(Item::separator());
        if repair {
            rows.push(command("Repair metadata", Card::Repair).icon(icons::REFRESH));
            rows.push(Item::separator());
        }
        rows.push(
            command("Edit task", Card::Edit)
                .icon(icons::PENCIL)
                .shortcut("E")
                .disabled(repair),
        );
        if let Some(link) = task.blocker_link() {
            rows.push(
                command("Open blocker link", Card::OpenBlocker)
                    .detail(link.to_string())
                    .icon(icons::ARROW_UP_RIGHT),
            );
        }
        self.related_task_options(task, &mut rows);
        rows.push(
            command("Add subtask", Card::Add)
                .icon(icons::SUBTASKS)
                .shortcut("S")
                .disabled(repair),
        );
        rows.push(
            command("Change due date", Card::QuickDate)
                .icon(CALENDAR)
                .shortcut("D")
                .disabled(repair),
        );
        rows.push(
            Item::submenu("Change priority", self.priority_options(task))
                .icon(icons::FLAG_FILL)
                .disabled(repair),
        );
        if task.status != Status::Cancelled {
            rows.push(Item::separator());
            let projects = self
                .view
                .projects
                .iter()
                .map(|project| {
                    Item::action(
                        project.name.clone(),
                        Choice::Task(MoveProject(project.name.clone())),
                    )
                    .color(project.color)
                    .radio(task.fields.project.to_lowercase() == project.name.to_lowercase())
                })
                .collect();
            rows.push(
                Item::submenu("Move to", projects)
                    .icon(icons::LIST_UNORDERED)
                    .disabled(repair),
            );
            let stages = Stage::COLUMNS
                .into_iter()
                .map(|stage| {
                    command(stage.label(), Move(stage))
                        .radio(stage == task.column())
                        .color(stage_color(stage, dark))
                })
                .collect();
            rows.push(
                Item::submenu("Move to stage", stages)
                    .icon(icons::LIST_UNORDERED)
                    .disabled(repair),
            );
        }
        rows.push(Item::separator());
        rows.push(
            command("Move to Trash", Card::Trash)
                .icon(icons::TRASH)
                .danger(),
        );
        rows
    }

    fn project_options(&self, index: usize) -> Vec<Item> {
        let projects = &self.view.projects;
        let project = &projects[index];
        let name = &project.name;
        let inbox = name.eq_ignore_ascii_case("Inbox");
        let configured = project.configured;
        let usage = project.usage;
        let count = if usage == 1 {
            "1 task".into()
        } else {
            format!("{usage} tasks")
        };
        let visibility = if project.hidden { "Show" } else { "Hide" };
        let mut rows = vec![
            Item::message(count),
            Item::action(
                format!("{visibility} {}", project.name),
                Choice::Project(ProjectEdit::Hidden {
                    name: project.name.clone(),
                    hidden: !project.hidden,
                }),
            )
            .icon(if project.hidden {
                icons::EYE
            } else {
                icons::EYE_SLASH
            }),
        ];
        if !inbox || !self.linked_reminders {
            rows.push(
                Item::action("Rename project…", Choice::RenameProject(name.clone()))
                    .icon(icons::PENCIL),
            );
        }
        if project.movable() {
            for (label, arrow, to) in [
                (
                    "Move left",
                    "←",
                    projects[..index].iter().rev().find(|p| p.movable()),
                ),
                (
                    "Move right",
                    "→",
                    projects[index + 1..].iter().find(|p| p.movable()),
                ),
            ] {
                if let Some(target) = to {
                    rows.push(
                        Item::action(
                            label,
                            Choice::Project(ProjectEdit::Reorder {
                                name: name.clone(),
                                target: target.name.clone(),
                            }),
                        )
                        .glyph(arrow),
                    );
                }
            }
        }
        rows.push(Item::separator());
        let labels = [
            "Red",
            "Orange",
            "Yellow",
            "Green",
            "Light blue",
            "Blue",
            "Indigo",
            "Pink",
            "Purple",
            "Beige",
            "Gray",
            "Blush",
        ];
        rows.extend(COLORS.into_iter().zip(labels).map(|((_, color), label)| {
            Item::action(
                label,
                Choice::Project(ProjectEdit::Color {
                    name: project.name.clone(),
                    color,
                }),
            )
            .radio(project.color == color)
            .color(color)
        }));
        rows.push(Item::separator());
        let remove = Item::action(
            if inbox {
                "Reset Inbox settings…"
            } else {
                "Delete project…"
            },
            Choice::DeleteProject(name.clone()),
        )
        .disabled(inbox && !configured);
        rows.push(if inbox {
            remove.icon(icons::REFRESH)
        } else {
            remove.icon(icons::TRASH).danger()
        });
        rows
    }

    fn projects_menu(&self) -> Vec<Item> {
        if let Some(recovery) = &self.recovery {
            let mut rows = vec![
                Item::message(recovery.title()),
                Item::action("Retry remaining", Choice::RetryProject).icon(icons::REFRESH),
            ];
            if !recovery.pending().is_empty() {
                let paths = recovery
                    .pending()
                    .iter()
                    .map(|path| {
                        Item::action(
                            path.display().to_string(),
                            Choice::ReviewProjectTask(path.clone()),
                        )
                        .icon(icons::FILE_TEXT)
                    })
                    .collect();
                rows.push(Item::submenu("Review notes", paths).icon(icons::LIST_UNORDERED));
            }
            rows.push(Item::action("Dismiss", Choice::DismissProject).icon(CLOSE));
            return rows;
        }
        let mut rows =
            vec![Item::action("New project…", Choice::Settings(Field::Project)).icon(icons::PLUS)];
        if !self.view.projects.is_empty() {
            rows.push(Item::separator());
        }
        rows.extend(self.view.projects.iter().enumerate().map(|(i, project)| {
            let label = if project.hidden {
                format!("{} (hidden)", project.name)
            } else {
                project.name.clone()
            };
            Item::submenu(label, self.project_options(i)).color(project.color)
        }));
        rows
    }

    fn filters_menu(&self) -> Vec<Item> {
        let active = &self.prefs.filters;
        let mut rows = vec![
            Item::action("Clear filters", Choice::Clear).icon(CLOSE),
            Item::separator(),
        ];
        for due in [Due::All, Due::Overdue, Due::Today, Due::Week, Due::None] {
            rows.push(Item::action(due.label(), Choice::Due(due)).radio(active.due == due));
        }
        rows.push(
            Item::action("Date range…", Choice::Settings(Field::From))
                .radio(matches!(active.due, Due::Range(_, _)))
                .icon(CALENDAR),
        );
        rows.push(Item::separator());
        for priority in Priority::OPTIONS {
            let label = priority.map_or_else(
                || "No priority".to_string(),
                |p| format!("{} priority", p.label()),
            );
            rows.push(
                Item::action(label, Choice::Priority(priority))
                    .checked(active.priority.contains(&priority)),
            );
        }
        rows.push(Item::separator());
        let mut tags =
            vec![Item::action("No tags", Choice::Tag(String::new())).checked(active.has_tag(""))];
        let mut seen = HashSet::new();
        for tag in self
            .view
            .ordered
            .iter()
            .flat_map(|t| &t.fields.tags)
            .chain(&active.tags)
            .filter(|t| !t.is_empty() && seen.insert(note::normalize(t).to_lowercase()))
            .collect::<BTreeSet<_>>()
        {
            tags.push(
                Item::action(tag.clone(), Choice::Tag(tag.clone())).checked(active.has_tag(tag)),
            );
        }
        rows.push(Item::submenu("Tags", tags));
        let keys = self
            .view
            .ordered
            .iter()
            .flat_map(|t| &t.keys)
            .filter(|key| {
                key.as_str() != "type" && !crate::standalone::properties::task_managed(key)
            })
            .collect::<BTreeSet<_>>();
        for (label, has) in [
            ("Has YAML property", true),
            ("Without YAML property", false),
        ] {
            let properties = keys
                .iter()
                .copied()
                .map(|key| {
                    let selected = active
                        .property
                        .as_ref()
                        .is_some_and(|(k, present)| k == key && *present == has);
                    Item::action(key.clone(), Choice::Property(key.clone(), has)).checked(selected)
                })
                .collect();
            rows.push(Item::submenu(label, properties));
        }
        rows.push(Item::separator());
        rows.push(
            Item::action("Edit filters…", Choice::EditFilters)
                .icon(icons::PENCIL)
                .shortcut("⇧F"),
        );
        if active.active() || !self.prefs.saved.is_empty() {
            rows.push(Item::separator());
        }
        if active.active() {
            rows.push(Item::submenu(
                "Remove a filter",
                active
                    .chips()
                    .into_iter()
                    .map(|(part, label)| {
                        Item::action(label, Choice::RemoveFilter(part)).icon(CLOSE)
                    })
                    .collect(),
            ));
            rows.push(
                Item::action("Save filter…", Choice::Settings(Field::Filter)).icon(icons::PLUS),
            );
        }
        if !self.prefs.saved.is_empty() {
            let mut saved = vec![];
            let mut remove = vec![];
            for (i, filter) in self.prefs.saved.iter().enumerate() {
                saved.push(
                    Item::action(filter.name.clone(), Choice::Saved(i, false))
                        .radio(self.prefs.active_filter.as_ref() == Some(&filter.name)),
                );
                remove.push(
                    Item::action(format!("Remove {}", filter.name), Choice::Saved(i, true))
                        .danger(),
                );
            }
            saved.push(Item::separator());
            saved.push(Item::submenu("Remove a saved filter", remove).icon(icons::TRASH));
            rows.push(Item::submenu("Saved filters", saved));
        }
        rows
    }

    pub(in crate::standalone) fn close_popup(&mut self) {
        self.popup = None;
    }

    pub(in crate::standalone) fn popup_open(&self) -> bool {
        self.popup.is_some()
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn menu_row(&self, name: &str) -> Option<Bounds<Pixels>> {
        match &self.popup.as_ref()?.panel {
            Panel::Menu(menu) => menu.item_bounds(name),
            Panel::Sort(picker) => picker.item_bounds(name),
            Panel::Rules(picker) => picker.item_bounds(name),
            Panel::Due(_) => None,
        }
    }
}

fn toggle<T: PartialEq>(values: &mut Vec<T>, next: T) {
    if values.contains(&next) {
        values.retain(|v| *v != next);
    } else {
        values.push(next);
    }
}

impl AppView {
    pub(super) fn task_menu(
        &mut self,
        source: Menu,
        pointer: Option<Point<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.park_board_draft(w, cx) {
            return;
        }
        if matches!(source, Menu::Rules) {
            self.edit_task_filters(w, cx);
            return;
        }
        if matches!(source, Menu::Sort) {
            self.open_task_sort(w, cx);
            return;
        }
        let dark = Palette::resolve(self.dark, w.appearance()).dark();
        let existing_day = matches!(source, Menu::Day(day) if self.has_daily_note(day));
        let calendar = &self.calendar;
        let state = &mut self.tasks;
        let (label, anchor, items) = match &source {
            Menu::Day(day) => {
                let mut items = vec![
                    Item::message(day.format("%A, %B %-d, %Y").to_string()),
                    Item::action(
                        if existing_day {
                            "Open daily note"
                        } else {
                            "Create daily note"
                        },
                        Choice::DailyNote {
                            create: !existing_day,
                        },
                    )
                    .icon(icons::FILE_TEXT),
                    Item::action("New task", Choice::DatedTask)
                        .icon(PLUS)
                        .shortcut("N"),
                ];
                if calendar.can_add_event() {
                    items.push(
                        Item::action("New event", Choice::NewEvent)
                            .icon(CALENDAR)
                            .shortcut("E"),
                    );
                }
                let due = state.tasks_due_on(*day);
                if !due.is_empty() {
                    let rows = due
                        .into_iter()
                        .map(|task| {
                            Item::submenu(task.fields.title.clone(), calendar_options(task, true))
                        })
                        .collect();
                    items.push(Item::submenu("Tasks", rows).icon(icons::CHECKBOX));
                }
                if calendar.event_count(*day) > 0 {
                    let rows = calendar.day_event_items(*day, Choice::Event);
                    items.push(Item::submenu("Events", rows).icon(CALENDAR));
                }
                items.push(Item::separator());
                if calendar.enabled() {
                    items.push(Item::action(
                        "Review unfinished event saves…",
                        Choice::ReviewEvents,
                    ));
                }
                items.push(Item::action("Calendar settings…", Choice::EventSettings));
                ("Day actions", &state.anchors.day, items)
            }
            Menu::CalendarTask(task) => (
                "Task actions",
                &state.anchors.calendar_task,
                calendar_options(task, false),
            ),
            Menu::Card(task) => {
                state.cursor = Some(task.path.clone());
                (
                    "Task options",
                    &state.anchors.card,
                    state.card_options(task, dark),
                )
            }
            Menu::Due(task) => {
                if !task.issues.is_empty() {
                    return;
                }
                state.cursor = Some(task.path.clone());
                let day = task
                    .fields
                    .due
                    .filter(date_picker::valid)
                    .unwrap_or_else(note::today);
                let at = pointer.unwrap_or_else(|| state.anchors.card.bottom_right());
                state.popup = Some(Popup {
                    source,
                    panel: Panel::Due(quick_date::QuickDate { day, at }),
                });
                self.focus_tasks(w, cx);
                return;
            }
            Menu::Priority(task) => {
                if !task.issues.is_empty() {
                    return;
                }
                state.cursor = Some(task.path.clone());
                (
                    "Change priority",
                    &state.anchors.card,
                    state.priority_options(task),
                )
            }
            Menu::Tags(task) => {
                state.cursor = Some(task.path.clone());
                let items = task
                    .fields
                    .tags
                    .iter()
                    .map(|tag| {
                        Item::action(tag.clone(), Choice::Tag(tag.clone()))
                            .checked(state.prefs.filters.has_tag(tag))
                    })
                    .collect();
                ("Filter by task tags", &state.anchors.card, items)
            }
            Menu::Project(name) => {
                let Some(i) = state.view.projects.iter().position(|p| p.name == *name) else {
                    return;
                };
                (
                    "Project options",
                    &state.anchors.projects,
                    state.project_options(i),
                )
            }
            Menu::Drafts => {
                let mut items = vec![Item::heading("Resume draft")];
                items.extend(state.parked.iter().rev().map(|form| {
                    let owner = form.items[0].1.entity_id();
                    let target = form.draft_target().unwrap_or_default();
                    Item::action(form.draft_title(cx), Choice::ResumeDraft(owner))
                        .detail(format!("{}, {target}", form.heading()))
                        .icon(icons::PENCIL)
                }));
                ("Task drafts", &state.anchors.drafts, items)
            }
            Menu::Projects => ("Projects", &state.anchors.projects, state.projects_menu()),
            Menu::Sort | Menu::Rules => unreachable!("rules have a searchable picker"),
            Menu::Filter => ("Filter tasks", &state.anchors.filter, state.filters_menu()),
        };
        let panel = match pointer {
            Some(at) => ContextMenu::new(label, at, items),
            None if matches!(source, Menu::Projects) => {
                ContextMenu::new(label, anchor.bottom_left(), items)
            }
            None => {
                let mut at = anchor.bottom_right();
                if matches!(source, Menu::Card(_)) {
                    // Align with the card edge, including the inset around
                    // the ellipsis. Keep space for a submenu on the left.
                    at.x += px(12.);
                }
                ContextMenu::new(label, at, items).align_end()
            }
        };
        self.explorer.cancel_open();
        state.popup = Some(Popup {
            source,
            panel: Panel::Menu(panel),
        });
        self.focus_tasks(w, cx);
    }

    pub(super) fn popup_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        ContextMenu::<Choice>::key(self, e, w, cx)
    }

    pub(in crate::standalone) fn task_overlays(
        &self,
        root: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        if self.tasks.form.is_some() {
            return if self.tasks.inline_form() {
                root
            } else {
                root.child(self.task_dialog(p, w, cx))
            };
        }
        let root = root.children(self.task_undo_notice(p, w, cx));
        root.when_some(self.tasks.popup.as_ref(), |el, popup| {
            el.child(match &popup.panel {
                Panel::Menu(menu) => menu.render_with_palette(p, &self.tasks.focus, w, cx),
                Panel::Sort(picker) => self.task_sort_panel(picker, p, w, cx),
                Panel::Rules(picker) => self.task_filters_panel(picker, p, w, cx),
                Panel::Due(picker) => self.quick_date_panel(picker, p, w, cx),
            })
        })
    }

    fn perform_card_action(
        &mut self,
        task: Arc<TaskNote>,
        action: CardAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            CardAction::Open => self.open_task(&task, None, w, cx),
            CardAction::Visit(target) => self.visit_linked_task(&task, &target, w, cx),
            CardAction::OpenBlocker => {
                if let Some(link) = self
                    .tasks
                    .view
                    .ordered
                    .iter()
                    .find(|live| live.path == task.path && live.version == task.version)
                    .and_then(|live| live.blocker_link())
                {
                    cx.open_url(link.as_str());
                } else {
                    self.tasks.error = Some("The task changed. Check its blocker again.".into());
                    cx.notify();
                }
            }
            CardAction::QuickDate => self.task_menu(Menu::Due(task), None, w, cx),
            CardAction::Priority(priority) => {
                if task.fields.priority != priority {
                    let mut fields = task.fields.clone();
                    fields.priority = priority;
                    self.change_task(task, Change::Fields(fields), w, cx);
                }
            }
            CardAction::Repair => self.change_task(task, Change::Repair, w, cx),
            CardAction::Trash => self.confirm_trash_task(task, w, cx),
            CardAction::Edit | CardAction::Add => self.task_form(
                Some(task.clone()),
                task.fields.stage,
                matches!(action, CardAction::Add),
                w,
                cx,
            ),
            CardAction::Pin => self.pin_task(&task, w, cx),
            CardAction::Move(stage) if stage != task.column() => {
                self.move_task(task, stage, Insertion::First, w, cx)
            }
            CardAction::Move(_) => {}
            CardAction::MoveProject(project) => self.move_to_project(task, &project, w, cx),
            CardAction::Status(status) => self.change_task(task, Change::Status(status), w, cx),
        }
    }
}

impl MenuHost<Choice> for AppView {
    fn active_menu(&mut self) -> Option<&mut ContextMenu<Choice>> {
        match &mut self.tasks.popup.as_mut()?.panel {
            Panel::Menu(menu) => Some(menu),
            Panel::Sort(_) | Panel::Due(_) | Panel::Rules(_) => None,
        }
    }

    fn finish_menu(&mut self, choice: Option<Choice>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self.tasks.popup.take() else {
            return;
        };
        if matches!(popup.source, Menu::CalendarTask(_) | Menu::Day(_)) {
            w.focus(&self.inspector.focus, cx);
            if let Some(Choice::CalendarTask(task, action)) = choice {
                self.calendar_task_action(task, action, w, cx);
                return;
            }
        }
        if let Menu::Day(day) = popup.source {
            if self.calendar_visible() && self.calendar_day() == day && self.can_change_tab(cx) {
                match choice {
                    Some(Choice::DailyNote { create }) => {
                        self.leave_inspector(w, cx);
                        self.open_day(day, create, w, cx);
                    }
                    Some(Choice::DatedTask) => self.new_calendar_task(day, w, cx),
                    Some(Choice::NewEvent) => self.new_calendar_event(day, w, cx),
                    Some(Choice::Event(event)) => self.open_day_event(event, w, cx),
                    Some(Choice::ReviewEvents) if self.calendar.enabled() => {
                        self.review_event_saves(w, cx)
                    }
                    Some(Choice::EventSettings) => self.show_calendar_settings(w, cx),
                    _ => {}
                }
            }
            return;
        }
        let Some(choice) = choice else { return };
        let state = &mut self.tasks;
        if matches!(
            choice,
            Choice::Clear
                | Choice::Due(_)
                | Choice::Priority(_)
                | Choice::Tag(_)
                | Choice::Property(..)
                | Choice::RemoveFilter(_)
        ) {
            state.prefs.active_filter = None;
        }
        let filters = &mut state.prefs.filters;
        match choice {
            Choice::DailyNote { .. }
            | Choice::DatedTask
            | Choice::CalendarTask(..)
            | Choice::NewEvent
            | Choice::Event(_)
            | Choice::ReviewEvents
            | Choice::EventSettings => return,
            Choice::ResumeDraft(owner) => return self.resume_parked_task(owner, w, cx),
            Choice::Task(action) => {
                if let Menu::Card(task) | Menu::Priority(task) = popup.source {
                    self.perform_card_action(task, action, w, cx);
                }
                return;
            }
            Choice::EditFilters => return self.edit_task_filters(w, cx),
            Choice::Settings(key) => return self.settings_form(key, None, w, cx),
            Choice::RenameProject(name) => {
                return self.settings_form(Field::Project, Some(name), w, cx);
            }
            Choice::DeleteProject(name) => return self.confirm_delete_project(name, w, cx),
            Choice::RetryProject => return self.retry_project(w, cx),
            Choice::ReviewProjectTask(path) => {
                return self.request_note_at(path, true, None, w, cx);
            }
            Choice::DismissProject => return self.dismiss_project(w, cx),
            Choice::Project(edit) => {
                return self.write_task(Write::Project(edit), LayoutChange::default(), w, cx);
            }
            Choice::Saved(i, remove) => {
                if !remove {
                    state.search = None;
                }
                state.prefs.apply_saved(i, remove);
            }
            Choice::RemoveFilter(part) => return self.remove_task_filter(part, w, cx),
            Choice::Clear => {
                *filters = Filters::default();
                state.search = None;
            }
            Choice::Due(due) => filters.due = due,
            Choice::Priority(value) => toggle(&mut filters.priority, value),
            Choice::Tag(tag) => filters.toggle_tag(tag),
            Choice::Property(key, has) => {
                let next = Some((key, has));
                filters.property = if filters.property == next { None } else { next };
            }
        }
        self.update_view(cx);
    }
}
