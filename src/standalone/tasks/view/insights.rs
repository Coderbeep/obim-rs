//! The board inspector follows the entire live workspace, independently of
//! project visibility, filters, sorted columns and the board's keyboard cursor.
#[cfg(test)]
mod tests;

use super::*;
use board::{DueBucket, Layout, TaskPanel};
use note::Date;
use obim_native_editor::ui::date_input::display_date;

/// Local to this board tab. These narrow the live workspace, never the
/// project's saved filters or the Calendar's deadlines.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Review {
    #[default]
    All,
    Ready,
    Undated,
    Blocked,
}

impl Review {
    const OPTIONS: [(Self, &'static str, &'static str); 4] = [
        (Self::All, "All", "All open tasks  A"),
        (
            Self::Ready,
            "Ready",
            "Open tasks without blockers or metadata errors  R",
        ),
        (Self::Undated, "No date", "Tasks without a due date  N"),
        (Self::Blocked, "Blocked", "Tasks with a blocker  B"),
    ];

    fn includes(self, task: &TaskNote, links: &board::Dependencies) -> bool {
        match self {
            Self::All => true,
            Self::Ready => links.ready(task),
            Self::Undated => task.fields.due.is_none(),
            Self::Blocked => links.blocked(task),
        }
    }

    fn empty(self) -> &'static str {
        match self {
            Self::All => "No open tasks in this workspace.",
            Self::Ready => "No tasks ready. Check All for blockers or metadata errors.",
            Self::Undated => "No open tasks without a due date.",
            Self::Blocked => "No blocked tasks. Use Add blocker when editing a task.",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Bucket {
    Due(DueBucket),
    Undated,
    Blocked,
    Pinned,
}

impl Bucket {
    fn title(self) -> &'static str {
        match self {
            Self::Due(DueBucket::Overdue) => "Overdue",
            Self::Due(DueBucket::Today) => "Today",
            Self::Due(DueBucket::Week) => "Next 7 days",
            Self::Due(DueBucket::Later) => "Later",
            Self::Undated => "No due date",
            Self::Blocked => "Blocked without a due date",
            Self::Pinned => "Pinned tasks",
        }
    }

    fn limit(self) -> usize {
        if self == Self::Pinned { 5 } else { 3 }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Target {
    Task(Key),
    More(Bucket),
}

enum Row {
    Heading(Bucket, usize),
    Task(Arc<TaskNote>),
    More(Bucket, usize),
}

impl Row {
    fn target(&self) -> Option<Target> {
        match self {
            Self::Heading(..) => None,
            Self::Task(task) => Some(Target::Task(task.path.clone())),
            Self::More(group, _) => Some(Target::More(*group)),
        }
    }
}

pub(in crate::standalone::tasks) struct Insights {
    review: Review,
    rows: Vec<Row>,
    expanded: HashSet<Bucket>,
    cursor: Option<Target>,
    list: ListState,
}

impl Default for Insights {
    fn default() -> Self {
        Self {
            review: Review::default(),
            rows: vec![],
            expanded: HashSet::new(),
            cursor: None,
            list: ListState::new(0, ListAlignment::Top, px(120.)),
        }
    }
}

impl Insights {
    pub(in crate::standalone::tasks) fn refresh(
        &mut self,
        view: &Projection,
        layout: &Layout,
        panel: TaskPanel,
        today: Date,
    ) {
        self.rows.clear();
        if panel != TaskPanel::Day {
            let active = view
                .ordered
                .iter()
                .filter(|task| task.status == Status::Open);
            if panel == TaskPanel::Pinned {
                let pins = active
                    .filter(|task| layout.pins.contains(&task.path))
                    .collect::<Vec<_>>();
                self.append(Bucket::Pinned, &pins);
            } else {
                let (mut scheduled, mut undated): (Vec<_>, Vec<_>) = active
                    .filter(|task| self.review.includes(task, &view.dependencies))
                    .partition(|task| task.fields.due.is_some());
                scheduled.sort_by(|a, b| board::agenda(a, b));
                let mut remaining = scheduled.as_slice();
                for group in [
                    DueBucket::Overdue,
                    DueBucket::Today,
                    DueBucket::Week,
                    DueBucket::Later,
                ] {
                    let end = remaining.partition_point(|task| {
                        task.fields
                            .due
                            .is_some_and(|due| DueBucket::for_day(due, today) == group)
                    });
                    self.append(Bucket::Due(group), &remaining[..end]);
                    remaining = &remaining[end..];
                }

                // Keep dated blockers by their deadlines. With no deadline,
                // put actionable work first and keep manual order within ties.
                undated.sort_by_cached_key(|task| {
                    let f = &task.fields;
                    let stage = match f.stage {
                        Stage::Doing => 0,
                        Stage::Review => 1,
                        _ => 2,
                    };
                    (
                        view.dependencies.blocked(task),
                        f.priority.is_none(),
                        f.priority,
                        stage,
                    )
                });
                let split = undated.partition_point(|task| !view.dependencies.blocked(task));
                self.append(Bucket::Undated, &undated[..split]);
                if split < undated.len() {
                    self.append(Bucket::Blocked, &undated[split..]);
                }
            }
        }
        sync_list(&self.list, self.rows.len());
        if self.position().is_none() {
            self.cursor = None;
        }
    }

    fn append(&mut self, bucket: Bucket, tasks: &[&Arc<TaskNote>]) {
        if tasks.is_empty() && bucket != Bucket::Pinned {
            return;
        }
        let limit = bucket.limit();
        self.rows.push(Row::Heading(bucket, tasks.len()));
        let count = if self.expanded.contains(&bucket) {
            tasks.len()
        } else {
            limit
        };
        self.rows.extend(
            tasks
                .iter()
                .take(count)
                .map(|task| Row::Task((*task).clone())),
        );
        if tasks.len() > limit {
            self.rows.push(Row::More(bucket, tasks.len()));
        }
    }

    fn position(&self) -> Option<usize> {
        let cursor = self.cursor.as_ref()?;
        self.rows
            .iter()
            .position(|row| row.target().as_ref() == Some(cursor))
    }

    fn select(&mut self, index: usize) {
        self.cursor = self.rows[index].target();
        reveal(&self.list, index);
    }

    fn step(&mut self, key: &str) {
        let current = self.position();
        let backward = matches!(key, "up" | "end");
        let from = if matches!(key, "home" | "end") {
            None
        } else {
            current
        };
        let selectable = |&i: &usize| !matches!(self.rows[i], Row::Heading(..));
        let next = if backward {
            (0..from.unwrap_or(self.rows.len())).rev().find(selectable)
        } else {
            (from.map_or(0, |i| i + 1)..self.rows.len()).find(selectable)
        };
        if let Some(i) = next {
            self.select(i);
        }
    }
}

#[cfg(feature = "markdown-check")]
impl Tasks {
    /// Count distinct selectable files, including rows below the fold.
    pub(in crate::standalone) fn insight_file_count(&self) -> usize {
        self.insights
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Task(task) => Some(&task.path),
                _ => None,
            })
            .collect::<HashSet<_>>()
            .len()
    }

    pub(in crate::standalone) fn insight_bounds(&self, path: &Path) -> Option<Bounds<Pixels>> {
        let row = self
            .insights
            .rows
            .iter()
            .position(|row| matches!(row, Row::Task(task) if task.path.as_ref() == path))?;
        self.insights.list.bounds_for_item(row)
    }
}

impl AppView {
    pub(super) fn show_board_agenda(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.tasks.shown
            || self.explorer.folder.is_none()
            || !self.park_board_draft(w, cx)
            || !self.can_change_tab(cx)
        {
            return;
        }
        self.show_calendar(w, cx);
        self.switch_insight(TaskPanel::Agenda, w, cx);
    }

    fn review_tasks(&mut self, review: Review, w: &mut Window, cx: &mut Context<Self>) {
        if !self.tasks.shown
            || self.tasks.prefs.task_panel != TaskPanel::Agenda
            || !self.park_board_draft(w, cx)
        {
            return;
        }
        let state = &mut self.tasks;
        if state.insights.review != review {
            state.insights.review = review;
            state.insights.cursor = None;
            state.insights.list.scroll_to(ListOffset::default());
            state.insights.refresh(
                &state.view,
                &state.index.layout,
                TaskPanel::Agenda,
                note::today(),
            );
        }
        w.focus(&self.inspector.focus, cx);
        cx.notify();
    }

    fn agenda_controls(&self, width: f32, p: Palette, cx: &Context<Self>) -> Stateful<Div> {
        let mut controls = segments("task-review", "Review open tasks across all projects", p)
            .flex_col()
            .items_stretch()
            .mt(px(4.));
        let per_row = if width < 236. { 2 } else { 4 };
        for choices in Review::OPTIONS.chunks(per_row) {
            let mut line = row().gap(px(2.));
            for &(review, label, hint) in choices {
                line = line.child(
                    segment(
                        ("agenda-scope", review as usize),
                        hint,
                        self.tasks.insights.review == review,
                        p,
                    )
                    .flex_1()
                    .min_w_0()
                    .px(px(2.))
                    .tooltip(tip(hint, p))
                    .child(div().truncate().child(label))
                    .on_click(cx.listener(move |app, _, w, cx| app.review_tasks(review, w, cx))),
                );
            }
            controls = controls.child(line);
        }
        controls
    }

    fn switch_insight(&mut self, panel: TaskPanel, w: &mut Window, cx: &mut Context<Self>) {
        if !self.park_board_draft(w, cx) {
            return;
        }
        if self.tasks.prefs.task_panel != panel {
            let state = &mut self.tasks;
            state.prefs.task_panel = panel;
            state.insights.cursor = None;
            state.insights.list.scroll_to(ListOffset::default());
            state
                .insights
                .refresh(&state.view, &state.index.layout, panel, note::today());
            self.save_task_preferences();
        }
        w.focus(&self.inspector.focus, cx);
        cx.notify();
    }

    fn expand_insight(&mut self, group: Bucket, w: &mut Window, cx: &mut Context<Self>) {
        if !self.park_board_draft(w, cx) {
            return;
        }
        let state = &mut self.tasks;
        if !state.insights.expanded.remove(&group) {
            state.insights.expanded.insert(group);
        }
        // Keep the beginning of the group on screen when expanding a long
        // backlog. Do not jump the keyboard past all newly revealed items.
        state.insights.refresh(
            &state.view,
            &state.index.layout,
            state.prefs.task_panel,
            note::today(),
        );
        if let Some(start) = state
            .insights
            .rows
            .iter()
            .position(|r| matches!(r, Row::Heading(g, _) if *g == group))
        {
            let offset = if state.insights.expanded.contains(&group) {
                group.limit() + 1
            } else {
                1
            };
            if matches!(state.insights.rows.get(start + offset), Some(Row::Task(_))) {
                state.insights.select(start + offset);
            }
        }
        w.focus(&self.inspector.focus, cx);
        cx.notify();
    }

    fn visit_insight(
        &mut self,
        task: &Arc<TaskNote>,
        open_note: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A click can outlive a refresh or a switch to another panel. Check
        // the drawn task before taking focus or parking an unrelated draft.
        if !self.tasks.shown || !self.tasks.loaded || !self.tasks.insights.rows.iter().any(|row| {
            matches!(row,
                Row::Task(current) if current.path == task.path && current.version == task.version
            )
        }) || !self.park_board_draft(w, cx) || !self.can_change_tab(cx)
        {
            return;
        }
        self.tasks.insights.cursor = Some(Target::Task(task.path.clone()));
        if open_note {
            self.leave_inspector(w, cx);
            self.open_task(task, None, w, cx);
            return;
        }
        self.reveal_task_card(task, w, cx);
    }

    // The caller has checked the actual row or link the user activated and
    // parked its draft. Chained visits continue to share one return point.
    pub(super) fn reveal_task_card(
        &mut self,
        task: &Arc<TaskNote>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.tasks;
        let Some(project) = state.view.project(&task.fields.project).cloned() else {
            return;
        };
        state.begin_reveal();
        let prefs = &mut state.prefs;
        prefs.revealed_project = project.hidden.then(|| project.name.clone());
        prefs.project = project.name.clone();
        prefs.collapsed.remove(&task.column());
        if !prefs.filters.matches(task, note::today()) {
            prefs.filters = Filters::default();
            prefs.active_filter = None;
            state.search = None;
        }
        let slot = state
            .view
            .projects
            .iter()
            .filter(|p| prefs.project_visible(p))
            .position(|p| p.name == project.name);
        self.update_view(cx);
        if let Some(index) = slot {
            self.tasks.projects.scroll_to_item(index);
        }
        self.tasks.cursor = Some(task.path.clone());
        if let Some((group, index)) = self.tasks.selected_slot() {
            self.tasks.reveal_slot(group, index);
            // Replacing the owned timer cancels a previous reveal, including
            // a second request for the same card before its highlight ends.
            let expiry = cx.spawn(async move |app, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(3))
                    .await;
                let _ = app.update(cx, |app, cx| {
                    app.tasks.agenda_highlight = None;
                    cx.notify();
                });
            });
            self.tasks.agenda_highlight = Some((task.path.clone(), expiry));
        }
        if self.inspector.visible {
            self.leave_inspector(w, cx);
        }
        self.focus_tasks(w, cx);
    }

    pub(super) fn insight_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let panel = self.tasks.prefs.task_panel;
        match key {
            "a" if panel == TaskPanel::Agenda => self.review_tasks(Review::All, w, cx),
            "r" if panel == TaskPanel::Agenda => self.review_tasks(Review::Ready, w, cx),
            "n" if panel == TaskPanel::Agenda => self.review_tasks(Review::Undated, w, cx),
            "b" if panel == TaskPanel::Agenda => self.review_tasks(Review::Blocked, w, cx),
            "a" => self.switch_insight(TaskPanel::Agenda, w, cx),
            "p" => self.switch_insight(TaskPanel::Pinned, w, cx),
            "c" => self.switch_insight(TaskPanel::Day, w, cx),
            _ if panel == TaskPanel::Day => return false,
            "up" | "down" | "home" | "end" => {
                self.tasks.insights.step(key);
                cx.notify();
            }
            "enter" | "space" | "d" => {
                if self.tasks.insights.cursor.is_none() {
                    self.tasks.insights.step("home");
                }
                let insights = &self.tasks.insights;
                match insights.position().and_then(|i| insights.rows.get(i)) {
                    Some(Row::Task(task)) => {
                        self.visit_insight(&task.clone(), key != "enter", w, cx)
                    }
                    Some(Row::More(group, _)) => self.expand_insight(*group, w, cx),
                    _ => {}
                }
            }
            "left" | "right" => {
                let next = match (panel, key) {
                    (TaskPanel::Agenda, "right") => TaskPanel::Pinned,
                    (TaskPanel::Pinned, "left") => TaskPanel::Agenda,
                    _ => TaskPanel::Day,
                };
                self.switch_insight(next, w, cx);
            }
            _ => return false,
        }
        true
    }

    fn scrollable_day(&self, width: f32, p: Palette, cx: &Context<Self>) -> AnyElement {
        div()
            .relative()
            .size_full()
            .child(self.calendar_day_panel(width, p, cx))
            .child(VerticalScrollbar::scroll(
                "day-scrollbar",
                &self.tasks.day_scroll,
                p.dark(),
            ))
            .into_any_element()
    }

    pub(in crate::standalone) fn task_calendar(
        &self,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        if !self.tasks.shown || self.explorer.folder.is_none() || self.explorer.opening.is_some() {
            return self.scrollable_day(width, p, cx);
        }
        let panel = self.tasks.prefs.task_panel;
        let mut tabs = div()
            .id("task-insights")
            .role(Role::TabList)
            .aria_label("Task views")
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.));
        for (i, (kind, label, hint)) in [
            (TaskPanel::Day, "Day", "Calendar  C"),
            (
                TaskPanel::Agenda,
                "Agenda",
                "Agenda across all projects  ⇧A",
            ),
            (TaskPanel::Pinned, "Pinned", "Pinned tasks  P"),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = panel == kind;
            tabs = tabs.child(
                Button::Ghost
                    .control(("insight-tab", i), label, p)
                    .role(Role::Tab)
                    .aria_selected(selected)
                    .h(px(24.))
                    .px(px(4.))
                    .min_w_0()
                    .flex_1()
                    .text_size(px(metrics::DETAIL))
                    .text_color(rgb(if selected { p.text } else { p.muted }))
                    .when(selected, |el| {
                        el.bg(rgb(p.fill)).font_weight(FontWeight::MEDIUM)
                    })
                    .tooltip(tip(hint, p))
                    .child(div().truncate().child(label))
                    .on_click(cx.listener(move |app, _, w, cx| app.switch_insight(kind, w, cx))),
            );
        }
        let content = if panel == TaskPanel::Day {
            self.scrollable_day(width, p, cx)
        } else if !self.tasks.loaded {
            div()
                .p(px(12.))
                .text_color(rgb(p.muted))
                .child(if self.tasks.scanning {
                    "Loading tasks…"
                } else {
                    "Tasks unavailable."
                })
                .into_any_element()
        } else if panel == TaskPanel::Agenda && self.tasks.insights.rows.is_empty() {
            muted(self.tasks.insights.review.empty(), p)
                .p(px(12.))
                .into_any_element()
        } else {
            let entity = cx.entity();
            list(self.tasks.insights.list.clone(), move |row, w, cx| {
                entity.update(cx, |app, cx| app.insight_row(row, p, w, cx))
            })
            .size_full()
            .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(tabs)
            .when(panel == TaskPanel::Agenda, |el| {
                el.child(self.agenda_controls(width, p, cx))
            })
            .when(panel != TaskPanel::Day, |el| {
                el.when_some(self.tasks.error.as_deref(), |el, error| {
                    el.child(self.calendar_task_error(error, p, cx))
                })
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(content)
                    .when(panel != TaskPanel::Day && self.tasks.loaded, |view| {
                        view.child(VerticalScrollbar::list(
                            "insights-scrollbar",
                            &self.tasks.insights.list,
                            p.dark(),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn insight_row(&self, index: usize, p: Palette, w: &Window, cx: &Context<Self>) -> AnyElement {
        let insights = &self.tasks.insights;
        let Some(row) = insights.rows.get(index) else {
            return div().into_any_element();
        };
        let active = self.inspector.focus.is_focused(w)
            && row
                .target()
                .is_some_and(|target| insights.cursor.as_ref() == Some(&target));
        match row {
            Row::Heading(group, n) => div()
                .id(("task-insight-heading", index))
                .role(Role::Heading)
                .aria_label(format!("{}, {n}", group.title()))
                .flex()
                .flex_col()
                .gap(px(6.))
                .pt(px(12.))
                .pb(px(6.))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .px(px(4.))
                        .items_center()
                        .font_weight(FontWeight::MEDIUM)
                        .gap(px(4.))
                        .text_color(rgb(match group {
                            Bucket::Due(DueBucket::Overdue) if *n > 0 => p.error,
                            Bucket::Blocked => p.document().warning,
                            _ => p.muted,
                        }))
                        .child(div().min_w_0().child(group.title()))
                        .child(count(*n, p)),
                )
                .when(*group == Bucket::Pinned && *n == 0, |el| {
                    el.child(
                        div()
                            .text_color(rgb(p.muted))
                            .text_size(px(metrics::DETAIL))
                            .child("Press P on an open task to pin it here."),
                    )
                })
                .into_any_element(),
            Row::More(group, n) => {
                let group = *group;
                let expanded = insights.expanded.contains(&group);
                let label = if expanded {
                    "Show fewer".to_owned()
                } else {
                    format!("Show all {n}")
                };
                Button::Ghost
                    .control(
                        ("more-tasks", index),
                        format!("{label}, {}", group.title()),
                        p,
                    )
                    .aria_expanded(expanded)
                    .text_size(px(metrics::DETAIL))
                    .text_color(rgb(p.muted))
                    .when(active, |el| el.bg(rgb(p.fill)).aria_active_descendant())
                    .child(label)
                    .on_click(cx.listener(move |app, _, w, cx| app.expand_insight(group, w, cx)))
                    .into_any_element()
            }
            Row::Task(task) => {
                let jump = task.clone();
                let open = task.clone();
                let f = &task.fields;
                let project = self.tasks.view.project(&f.project);
                let blocked = self
                    .tasks
                    .view
                    .dependencies
                    .blocker_summary(task)
                    .or_else(|| {
                        (!task.issues.is_empty()).then(|| "Review task metadata".to_owned())
                    });
                let mut label = format!("{}, {}, {}", f.title, f.project, task.path.display());
                if let Some(reason) = &blocked {
                    label.push_str(", ");
                    label.push_str(reason);
                }
                let mut metadata = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(7.))
                    .gap_y(px(4.))
                    .min_w_0()
                    .text_size(px(metrics::DETAIL))
                    .line_height(px(16.))
                    .text_color(rgb(p.muted))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .max_w_full()
                            .min_w_0()
                            .gap(px(4.))
                            .px(px(6.))
                            .h(px(20.))
                            .rounded(px(metrics::SMALL_RADIUS))
                            .border_1()
                            .border_color(rgb(p.line))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text))
                            .child(dot(project.map_or(p.muted, |project| project.color)))
                            .child(div().min_w_0().truncate().child(f.project.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .h(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(dot(f.stage.color(p.dark())))
                            .child(f.stage.label()),
                    );
                if let Some(priority) = f.priority {
                    metadata = metadata.child(
                        card::badge(p.text, p)
                            .child(mask(icons::FLAG_FILL, p.text).size(px(14.)))
                            .child(priority.label()),
                    );
                }
                if let Some(due) = f.due {
                    metadata = metadata.child(
                        card::badge(p.text, p)
                            .child(mask(CALENDAR, p.text).size(px(14.)))
                            .child(display_date(due)),
                    );
                }
                let reveal = Button::Ghost
                    .control("reveal-task", format!("Show task on board, {label}"), p)
                    .tooltip(tip(label.clone(), p))
                    .flex_1()
                    .min_w_0()
                    .h_auto()
                    .px_0()
                    .flex_col()
                    .items_stretch()
                    .gap(px(4.))
                    .when(active, |el| el.aria_active_descendant())
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(2)
                            .child(f.title.clone()),
                    )
                    .when_some(blocked, |el, reason| {
                        el.child(
                            div()
                                .min_w_0()
                                .line_clamp(2)
                                .text_size(px(metrics::DETAIL))
                                .line_height(px(17.))
                                .text_color(rgb(p.document().warning))
                                .child(reason),
                        )
                    })
                    .child(metadata)
                    .on_click(
                        cx.listener(move |app, _, w, cx| app.visit_insight(&jump, false, w, cx)),
                    );
                let open_note = icon_button(
                    "open-insight-note",
                    format!("Open task note, {label}"),
                    icons::ARROW_UP_RIGHT,
                    p,
                )
                .size(px(metrics::COMPACT))
                .when(!active, |el| {
                    el.opacity(0.)
                        .group_hover("task-insight", |style| style.opacity(1.))
                })
                .on_click(cx.listener(move |app, _, w, cx| app.visit_insight(&open, true, w, cx)));
                div()
                    .pb(px(6.))
                    .child(
                        div()
                            .id(task.path.clone())
                            .group("task-insight")
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .px(px(9.))
                            .py(px(10.))
                            .rounded(px(9.))
                            .border_1()
                            .border_color(rgb(if active { p.ring } else { p.line }))
                            .bg(rgb(p.page))
                            .hover(move |el| el.border_color(rgb(p.ring)))
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(6.))
                                    .child(reveal)
                                    .child(open_note),
                            )
                            .when(!task.issues.is_empty(), |el| {
                                el.child(
                                    error_message(
                                        "insight-repair",
                                        format!(
                                            "{} Open the task to repair.",
                                            task.issues.join(" ")
                                        ),
                                        p,
                                    )
                                    .line_height(px(17.)),
                                )
                            }),
                    )
                    .into_any_element()
            }
        }
    }
}
