//! GPUI presentation. Paths, rather than row numbers, identify tasks across
//! filtering, asynchronous rescans, menu actions and lane moves.
mod calendar;
mod card;
mod dialog;
mod insights;
mod keyboard;
pub(super) use insights::Insights;
mod lane;
mod overlay;
mod projects;

use super::*;
use super::{
    board::{Due, Group, Sort},
    note::Priority,
};
use accesskit::Role;
use card::DragTask;
use obim_native_editor::ui::context_menu::ContextMenuExt;
use obim_native_editor::ui::*;
use overlay::Menu;
pub(super) use overlay::{Anchors, Popup};

use icons::{CALENDAR, CLOSE, PLUS, SORT_DOWN as SORT};

// A draft or quick-edit picker stays inside the window at any workspace zoom.
// The host supplies its anchor and decides when the picker closes.
fn task_picker(width: f32, p: Palette, w: &Window) -> Div {
    let viewport = w.viewport_size();
    let margin = px(metrics::VIEWPORT_INSET) * 2.;
    popover(p)
        .line_height(px(metrics::BODY_LINE))
        .rounded(px(9.))
        .shadow_md()
        .w(px(width).min((viewport.width - margin).max(px(1.))))
        .max_h((viewport.height - margin).max(px(1.)))
}

fn count(value: usize, p: Palette) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(18.))
        .min_w(px(18.))
        .px(px(5.))
        .text_size(px(metrics::CAPTION))
        .font_weight(FontWeight::MEDIUM)
        .rounded(px(metrics::SMALL_RADIUS))
        .bg(rgb(p.fill))
        .text_color(rgb(p.muted))
        .child(value.to_string())
}

#[cfg(feature = "markdown-check")]
impl Tasks {
    pub(in crate::standalone) fn project_tab_bounds(&self, index: usize) -> Bounds<Pixels> {
        let mut tab = self.projects.bounds_for_item(index).expect("project tab");
        tab.origin += self.projects.offset();
        tab
    }

    pub(in crate::standalone) fn project_menu_button(&self) -> Point<Pixels> {
        self.anchors.projects.bottom_right() - point(px(14.), px(18.))
    }

    pub(in crate::standalone) fn task_filter_button(&self) -> Point<Pixels> {
        self.anchors.filter.bottom_right() - point(px(14.), px(18.))
    }

    pub(in crate::standalone) fn task_sort_button(&self) -> Point<Pixels> {
        self.anchors.sort.bottom_right() - point(px(14.), px(18.))
    }
}

impl AppView {
    fn remove_task_filter(
        &mut self,
        part: board::FilterPart,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.park_board_draft(w, cx) {
            return;
        }
        self.tasks.prefs.filters.remove(part);
        self.tasks.prefs.active_filter = None;
        if part == board::FilterPart::Search {
            self.tasks.search = None;
        }
        self.focus_tasks(w, cx);
        self.update_view(cx);
    }

    pub(in crate::standalone) fn open_task_calendar(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx) || self.explorer.opening.is_some() {
            return;
        }
        if self.explorer.folder.is_none() {
            self.pick_path(true, Some(crate::standalone::AfterFolder::Calendar), w, cx);
            return;
        }
        let day = if self.tasks.shown {
            self.tasks.selected().and_then(|task| task.fields.due)
        } else {
            self.task_day(self.editor.entity_id())
        };
        let day = day
            .or(self.tasks.prefs.calendar_day)
            .filter(|day| board::calendar_date(*day))
            .unwrap_or_else(note::today);
        self.select_calendar_day(day, w, cx);
    }

    pub(in crate::standalone) fn select_calendar_day(
        &mut self,
        day: note::Date,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx)
            || !board::calendar_date(day)
            || self.explorer.folder.is_none()
            || self.explorer.opening.is_some()
        {
            return;
        }
        self.tasks.prefs.calendar_day = Some(day);
        self.tasks.prefs.task_panel = board::TaskPanel::Day;
        self.save_task_preferences();
        self.show_calendar(w, cx);
    }

    fn task_search_control(&self, width: f32, p: Palette, cx: &Context<Self>) -> AnyElement {
        let Some(search) = &self.tasks.search else {
            return icon_button(
                "task-search",
                self.chrome
                    .bindings
                    .hint("Search tasks", &crate::standalone::menus::Find),
                icons::SEARCH,
                p,
            )
            .on_click(cx.listener(|app, _, w, cx| app.search_tasks(w, cx)))
            .into_any_element();
        };
        let target = (width - 164.).clamp(96., 216.);
        let field = labeled_field("task-search-input", "Search tasks", true, false, p)
            .w(px(target))
            .min_w_0()
            .h(px(28.))
            .pl(px(7.))
            .gap(px(5.))
            .rounded(px(6.))
            .overflow_hidden()
            .child(mask(icons::SEARCH, p.muted).size(px(14.)))
            .child(field_content(search.field.clone()))
            .child(
                icon_button("clear-search", "Clear search", CLOSE, p)
                    .size(px(24.))
                    .on_click(cx.listener(|app, _, w, cx| app.clear_task_search(w, cx))),
            );
        if cx.is_test() || cx.reduce_motion() {
            return field.into_any_element();
        }
        field
            .with_animation(
                ("task-search-expand", search.field.entity_id()),
                Animation::new(std::time::Duration::from_millis(160))
                    .with_easing(|t| 1. - (1. - t).powi(3)),
                move |el, t| el.w(px(28. + (target - 28.) * t)),
            )
            .into_any_element()
    }

    fn task_toolbar(&self, width: f32, p: Palette, cx: &Context<Self>) -> Stateful<Div> {
        let state = &self.tasks;
        let prefs = &state.prefs;
        let ready = self.explorer.folder.is_some() && self.explorer.opening.is_none();
        let projects = ready && state.loaded;
        let wrap = projects && width < 600.;
        // The expanded search replaces a small icon with a text field.
        // Give that space back to the project tabs before clipping names.
        let tools = width >= if state.search.is_some() { 900. } else { 720. };
        let filtered = prefs.filters.active();
        let mut bar = div()
            .w_full()
            .h(px(if wrap { 40. } else { 48. }))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(if width < 340. { 1. } else { 4. }));
        if ready {
            if projects && !wrap {
                bar = bar.child(self.task_projects(p, cx));
            } else if !wrap {
                bar = bar.child(div().flex_1());
            }
            bar = bar
                .child(
                    Button::Ghost
                        .control("task-agenda", "Agenda across all projects", p)
                        .tooltip(tip("Agenda across all projects  ⇧A", p))
                        .child(mask(icons::LIST_UNORDERED, p.muted))
                        .when(tools, |el| el.child("Agenda"))
                        .on_click(cx.listener(|app, _, w, cx| app.show_board_agenda(w, cx))),
                )
                .child(
                    Button::Ghost
                        .control("task-sort", prefs.sorting.summary(), p)
                        .menu_trigger(
                            &state.anchors.sort,
                            state
                                .popup
                                .as_ref()
                                .is_some_and(|p| matches!(p.source, Menu::Sort)),
                        )
                        .tooltip(tip(prefs.sorting.summary(), p))
                        .when(!prefs.sorting.rules().is_empty(), |el| el.bg(rgb(p.fill)))
                        .child(mask(SORT, p.muted))
                        .when(tools, |el| el.child("Sort"))
                        .when(!prefs.sorting.rules().is_empty(), |el| {
                            el.child(count(prefs.sorting.rules().len(), p))
                        })
                        .on_click(
                            cx.listener(|app, _, w, cx| app.task_menu(Menu::Sort, None, w, cx)),
                        ),
                )
                .child(
                    Button::Ghost
                        .control("task-filters", "Filter tasks", p)
                        .menu_trigger(
                            &state.anchors.filter,
                            state
                                .popup
                                .as_ref()
                                .is_some_and(|p| matches!(p.source, Menu::Filter | Menu::Rules)),
                        )
                        .tooltip(tip("Edit filters  ⇧F", p))
                        .when(filtered, |el| el.bg(rgb(p.fill)))
                        .child(mask(icons::FILTER, p.muted))
                        .when(tools, |el| el.child("Filter"))
                        .on_click(
                            cx.listener(|app, _, w, cx| app.task_menu(Menu::Rules, None, w, cx)),
                        ),
                )
                .child(self.task_search_control(width, p, cx))
                .when(wrap, |bar| bar.child(div().flex_1()))
                .when(state.loaded && !state.parked.is_empty(), |bar| {
                    bar.child(
                        Button::Ghost
                            .control("task-drafts", "Resume a task draft", p)
                            .menu_trigger(
                                &state.anchors.drafts,
                                state
                                    .popup
                                    .as_ref()
                                    .is_some_and(|p| matches!(p.source, Menu::Drafts)),
                            )
                            .tooltip(tip("Resume draft  ⇧N", p))
                            .px(px(5.))
                            .child(mask(icons::PENCIL, p.muted))
                            .when(tools, |el| el.child("Drafts"))
                            .when(width >= 720., |el| el.child(count(state.parked.len(), p)))
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.task_menu(Menu::Drafts, None, w, cx)
                            })),
                    )
                });
        } else {
            bar = bar.child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Task Board"),
            );
        }
        div()
            .id("task-board-toolbar")
            .role(Role::Toolbar)
            .aria_label("Task board controls")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .px(px(if width < 490. { 8. } else { 12. }))
            .border_b_1()
            .border_color(rgb(p.line))
            .when(wrap, |el| {
                el.child(self.task_projects(p, cx).flex_none().w_full())
            })
            .child(bar)
    }

    fn task_projects(&self, p: Palette, cx: &Context<Self>) -> Div {
        let state = &self.tasks;
        let selected = state.prefs.project.to_lowercase();
        let mut row = div()
            .flex()
            .flex_1()
            .min_w_0()
            .h(px(38.))
            .gap(px(5.))
            .items_center()
            .id("project-tabs")
            .track_scroll(&state.projects)
            .overflow_x_scroll();
        let mut current = None;
        for (i, project) in state
            .view
            .projects
            .iter()
            .filter(|p| state.prefs.project_visible(p))
            .enumerate()
        {
            let active = project.name.to_lowercase() == selected;
            if active {
                current = Some(i);
            }
            let name = project.name.clone();
            let destination = name.clone();
            let setting = name.clone();
            row = row.child(
                Button::Ghost
                    .control(("project", i), name.clone(), p)
                    .role(Role::Tab)
                    .aria_selected(active)
                    .max_w(px(208.))
                    .gap(px(7.))
                    .font_weight(FontWeight::MEDIUM)
                    .when(active, |el| el.bg(rgb(p.fill)))
                    .tooltip(tip(
                        if project.hidden {
                            format!("{name} (temporarily shown)")
                        } else {
                            name.clone()
                        },
                        p,
                    ))
                    .child(dot(project.color))
                    .child(div().truncate().child(name.clone()))
                    .on_context_menu(cx.listener(move |app, event: &MouseDownEvent, w, cx| {
                        if app.tasks.index.layout_error.is_none() && app.tasks.recovery.is_none() {
                            app.task_menu(
                                Menu::Project(setting.clone()),
                                Some(event.position),
                                w,
                                cx,
                            );
                        }
                    }))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if !app.park_board_draft(w, cx) {
                            return;
                        }
                        app.tasks.prefs.project = name.clone();
                        app.focus_tasks(w, cx);
                        app.update_view(cx);
                    }))
                    .when(
                        state.recovery.is_none()
                            && state.index.layout_error.is_none()
                            && project.movable(),
                        |el| self.draggable_project(el, project, p, cx),
                    )
                    .drag_over::<DragTask>(move |el, _, _, _| el.bg(rgb(p.fill)))
                    .on_drop(cx.listener(move |app, drag: &DragTask, w, cx| {
                        app.move_to_project(drag.0.clone(), &destination, w, cx);
                    })),
            );
        }
        let app = cx.entity();
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .items_center()
            .on_children_prepainted(move |_, w, cx| {
                // Restore or wrap the project strip using its measured viewport.
                // Ordinary repaints must leave manual scrolling alone.
                let tasks = &app.read(cx).tasks;
                let viewport = tasks.projects.bounds();
                let layout = current.map(|i| (i, viewport.size.width));
                if tasks.project_layout.replace(layout) != layout
                    && let Some(i) = current
                    && let Some(mut tab) = tasks.projects.bounds_for_item(i)
                {
                    tab.origin += tasks.projects.offset();
                    if tab.left() < viewport.left() || tab.right() > viewport.right() {
                        tasks.projects.scroll_to_item(i);
                        w.request_animation_frame();
                    }
                }
            })
            .when(
                state.index.layout_error.is_none() || state.recovery.is_some(),
                |el| {
                    el.child(
                        icon_button("manage-projects", "Manage projects", icons::ELLIPSIS, p)
                            .menu_trigger(
                                &state.anchors.projects,
                                state
                                    .popup
                                    .as_ref()
                                    .is_some_and(|p| matches!(p.source, Menu::Projects)),
                            )
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.task_menu(Menu::Projects, None, w, cx)
                            })),
                    )
                },
            )
            .child(row)
    }

    fn open_created_task(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((path, _)) = self.tasks.created_outside.take() {
            self.open_task_editor(path, None, w, cx);
        }
    }

    fn visit_header(
        &self,
        project: &str,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let back = if project.is_empty() {
            "Back to board".to_owned()
        } else {
            format!("Back to {project}")
        };
        let compact = width < 360.;
        row()
            .id("task-review-return")
            .role(Role::Toolbar)
            .aria_label("Project visit")
            .flex_shrink_0()
            .h(px(if compact { 36. } else { 40. }))
            .px(px(if compact { 4. } else { 8. }))
            .gap(px(4.))
            .border_b_1()
            .border_color(rgb(p.line))
            .text_size(px(metrics::DETAIL))
            .child(
                Button::Ghost
                    .control("task-review-back", back.clone(), p)
                    .aria_keyshortcuts("Escape")
                    .flex_shrink_1()
                    .text_color(rgb(p.accent))
                    .tooltip(tip(
                        format!("{back} with previous filters and selection  Esc"),
                        p,
                    ))
                    .child(icons::Direction::Left.chevron(p.accent, px(13.)))
                    .child(div().min_w_0().truncate().child(if width < 240. {
                        "Back".to_owned()
                    } else {
                        back
                    }))
                    .child(keycap("Esc", p))
                    .on_click(cx.listener(|app, _, w, cx| app.finish_reveal(false, w, cx))),
            )
            .child(div().flex_1())
            .child(
                Button::Ghost
                    .control("task-review-keep", "Keep this board view", p)
                    .aria_keyshortcuts("K")
                    .tooltip(tip(
                        "Keep this view (K). Hidden tabs stay hidden after reopening.",
                        p,
                    ))
                    .child(if compact { "Keep" } else { "Keep view" })
                    .child(keycap("K", p))
                    .on_click(cx.listener(|app, _, w, cx| app.finish_reveal(true, w, cx))),
            )
    }

    fn task_feedback(&self, p: Palette, cx: &Context<Self>) -> Div {
        let state = &self.tasks;
        let mut feedback = div().flex().flex_col().flex_shrink_0();
        if let Some(recovery) = &state.recovery {
            feedback = feedback.child(self.project_warning(recovery, p, cx));
        }
        let filters = &state.prefs.filters;
        if filters.has_rules() || (state.search.is_none() && filters.active()) {
            let n = state
                .view
                .groups
                .iter()
                .map(|g| g.tasks.len())
                .sum::<usize>();
            let mut chips = div()
                .id("task-filter-chips")
                .flex()
                .min_w_0()
                .flex_1()
                .gap(px(5.))
                .items_center()
                .overflow_x_scroll();
            if let Some(name) = &state.prefs.active_filter {
                chips = chips.child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(140.))
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone()),
                );
            }
            for (part, label) in state.prefs.filters.chips() {
                if part == board::FilterPart::Search && state.search.is_some() {
                    continue;
                }
                chips = chips.child(
                    Button::Ghost
                        .control(
                            ("remove-task-filter", part as usize),
                            part.remove_label(),
                            p,
                        )
                        .h(px(23.))
                        .gap(px(6.))
                        .bg(rgb(p.fill))
                        .text_color(rgb(p.text))
                        .tooltip(tip(format!("{}, {label}", part.remove_label()), p))
                        .child(div().max_w(px(190.)).truncate().child(label))
                        .child(mask(CLOSE, p.muted).size(px(12.)))
                        .on_click(
                            cx.listener(move |app, _, w, cx| app.remove_task_filter(part, w, cx)),
                        ),
                );
            }
            feedback = feedback.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(12.))
                    .h(px(32.))
                    .text_size(px(metrics::DETAIL))
                    .text_color(rgb(p.muted))
                    .child(chips)
                    .child(
                        div()
                            .flex_shrink_0()
                            .child(format!("{n} {}", if n == 1 { "match" } else { "matches" })),
                    )
                    .child(
                        Button::Ghost
                            .control("reset-task-filters", "Clear filters", p)
                            .child("Clear filters")
                            .on_click(cx.listener(|app, _, w, cx| {
                                if !app.park_board_draft(w, cx) {
                                    return;
                                }
                                app.tasks.prefs.filters = Filters::default();
                                app.tasks.prefs.active_filter = None;
                                app.clear_task_search(w, cx);
                            })),
                    ),
            );
        }
        if let Some((_, message)) = &state.created_outside {
            feedback = feedback.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(12.))
                    .py(px(3.))
                    .text_size(px(metrics::DETAIL))
                    .text_color(rgb(p.muted))
                    .child(
                        div()
                            .id("created-outside-view")
                            .role(Role::Status)
                            .flex_1()
                            .min_w_0()
                            .line_clamp(2)
                            .tooltip(tip(message.clone(), p))
                            .child(message.clone()),
                    )
                    .child(
                        Button::Ghost
                            .control("open-created-task", "Open task", p)
                            .bg(rgb(p.fill))
                            .text_color(rgb(p.text))
                            .tooltip(tip("Open task  J", p))
                            .child("Open task")
                            .on_click(cx.listener(|app, _, w, cx| app.open_created_task(w, cx))),
                    )
                    .child(
                        icon_button("dismiss-created-task", "Dismiss", CLOSE, p).on_click(
                            cx.listener(|app, _, _, cx| {
                                app.tasks.created_outside = None;
                                cx.notify();
                            }),
                        ),
                    ),
            );
        }
        let message = state
            .error
            .as_ref()
            .filter(|_| state.form.is_none())
            .cloned()
            .or_else(|| state.index.layout_error.clone())
            .or_else(|| {
                (state.index.skipped > 0).then(|| {
                    format!(
                        "Skipped {} unreadable or oversized entries.",
                        state.index.skipped
                    )
                })
            });
        if let Some(message) = message {
            feedback = feedback.child(
                div()
                    .flex()
                    .px(px(16.))
                    .items_center()
                    .gap(px(8.))
                    .text_color(rgb(p.error))
                    .child(
                        error_message("task-error", message, p)
                            .text_size(px(metrics::BODY))
                            .flex_1(),
                    )
                    .child(
                        Button::Ghost
                            .control("tasks-retry", "Refresh", p)
                            .child("Refresh")
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.tasks.error = None;
                                app.refresh_tasks(w, cx);
                            })),
                    ),
            );
        } else if self.changed(cx) && self.explorer.current.is_some() {
            feedback = feedback.child(
                div()
                    .text_size(px(metrics::DETAIL))
                    .px(px(16.))
                    .text_color(rgb(p.muted))
                    .truncate()
                    .child(format!(
                        "Unsaved changes in {}. Press ⌘S to save.",
                        self.current_name()
                    )),
            );
        }
        feedback
    }

    pub(in crate::standalone) fn task_board(
        &self,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let Some(origin) = &self.tasks.origin else {
            return self.board_contents(width, p, w, cx);
        };
        // The original lists and search editor stay parked in BoardOrigin.
        // Scope the backdrop to this pane so the inspector remains interactive.
        let inset = if width < 600. { 6. } else { 16. };
        let inner = (width - 2. * (inset + zoom::base(gpui::px(1.)))).max(1.);
        let visit = obim_native_editor::ui::dialog(
            "task-review-visit",
            format!("Visiting {}", self.tasks.prefs.project),
            p,
        )
        .aria_description("Escape returns to the previous board. K keeps this view.")
        .size_full()
        .child(self.visit_header(&origin.project, inner, p, cx))
        .child(self.board_contents(inner, p, w, cx).flex_1().min_h_0());
        div()
            .id("task-review-pane")
            .relative()
            .size_full()
            .bg(rgb(p.page))
            .child(
                backdrop()
                    .p(px(inset))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, _, w, cx| {
                            app.finish_reveal(false, w, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(visit),
            )
    }

    fn board_contents(
        &self,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let state = &self.tasks;
        let mut board = body(p)
            .id("task-board")
            .role(Role::Group)
            .aria_label("Task Board")
            .when(!state.popup_open(), |el| el.track_focus(&state.focus))
            .on_key_down(cx.listener(Self::board_key))
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(rgb(p.page))
            .child(self.task_toolbar(width, p, cx));
        if self.explorer.folder.is_none() || self.explorer.opening.is_some() {
            let opening = self.explorer.opening.is_some();
            return board.child(
                div()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(mask(icons::BOARD, p.muted).size(px(30.)))
                    .child(if opening {
                        "Opening folder…"
                    } else {
                        "Open a folder to see its tasks."
                    })
                    .when(!opening, |el| {
                        el.child(
                            Button::Primary
                                .control("tasks-choose", "Open folder…", p)
                                .child("Open folder…")
                                .on_click(cx.listener(|app, _, w, cx| app.open(true, w, cx))),
                        )
                    }),
            );
        }
        board = board.child(self.task_feedback(p, cx));
        if state.inline_recovery() {
            // Keep the draft accessible even when its project disappears.
            let inset = if width < 550. { 10. } else { 20. };
            let available = (width - 2. * inset).clamp(1., 440.);
            board = board.child(
                div()
                    .id("task-board-recovery")
                    .track_focus(&state.inline_focus)
                    .w(px(available))
                    .mx(px(inset))
                    .my(px(6.))
                    .min_h_0()
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .child(self.inline_task_editor(available, p, w, cx)),
            );
        }
        if !state.loaded {
            return board.child(div().px(px(18.)).text_color(rgb(p.muted)).child(
                if state.scanning {
                    "Loading tasks…"
                } else {
                    "Tasks unavailable."
                },
            ));
        }
        if state.prefs.project.is_empty() {
            return board.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child("No visible projects"),
                    )
                    .child(
                        div()
                            .text_color(rgb(p.muted))
                            .child("Show a project or create a new one."),
                    )
                    .when(state.index.layout_error.is_none(), |el| {
                        el.child(
                            Button::Primary
                                .control("empty-manage-projects", "Manage projects", p)
                                .child("Manage projects")
                                .on_click(cx.listener(|app, _, w, cx| {
                                    app.task_menu(Menu::Projects, None, w, cx)
                                })),
                        )
                    }),
            );
        }
        if width <= 760. {
            let entity = cx.entity();
            let inset = if width < 550. { 10. } else { 20. };
            let row_width = (width - 2. * inset).max(1.);
            let layouts = state
                .view
                .groups
                .iter()
                .map(|g| state.lane_rows(g))
                .collect::<Vec<_>>();
            return board.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .px(px(inset))
                    .relative()
                    .child(
                        list(state.stacked.clone(), move |row, w, cx| {
                            entity.update(cx, |app, cx| {
                                app.stacked_row(row, &layouts, row_width, p, w, cx)
                            })
                        })
                        .size_full(),
                    )
                    .child(VerticalScrollbar::list(
                        "stacked-board-scrollbar",
                        &state.stacked,
                        p.dark(),
                    )),
            );
        }
        // Preserve the reference board's 24rem minimum column width. When
        // the available space is smaller the entire board scrolls sideways.
        let (padding, gap) = (20., 16.);
        let mut lanes = div()
            .id("task-lanes")
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap(px(gap))
            .px(px(padding))
            .py(px(padding))
            .track_scroll(&state.scroll)
            .overflow_x_scroll();
        let collapsed = state.prefs.collapsed.len();
        let available = ((width - 2. * padding - 3. * gap - 44. * collapsed as f32)
            / (4 - collapsed).max(1) as f32)
            .max(384.);
        for (i, group) in state.view.groups.iter().enumerate() {
            lanes = lanes.child(self.lane(group, i, available, p, cx));
        }
        board.child(lanes)
    }
}

fn stage_color(stage: Stage, dark: bool) -> u32 {
    match (stage, dark) {
        (Stage::Backlog, _) => 0x929292,
        (Stage::Doing, false) => 0x2b7fff,
        (Stage::Doing, true) => 0x8ec5ff,
        (Stage::Review, false) => 0xff6900,
        (Stage::Review, true) => 0xffb86a,
        (Stage::Done, false) => 0x00b95c,
        (Stage::Done, true) => 0x7bf1a8,
    }
}

fn missing_label(links: &board::Dependencies, id: uuid::Uuid) -> String {
    let label = if links.ambiguous(id) {
        "Duplicate task ID"
    } else {
        "Missing task"
    };
    format!("{label} ({:.8})", id.to_string())
}

fn blocker_summary(links: &board::Dependencies, task: &TaskNote) -> Option<String> {
    let mut parts = Vec::new();
    for &id in &task.fields.dependencies {
        if links.satisfied(id) {
            continue;
        }
        parts.push(match links.get(id) {
            None => missing_label(links, id),
            Some(t) if !t.issues.is_empty() => format!("{} (check metadata)", t.fields.title),
            Some(t) if t.status == Status::Cancelled => {
                format!("{} (cancelled)", t.fields.title)
            }
            Some(t) => t.fields.title.clone(),
        });
    }
    match (parts.is_empty(), task.fields.blocked_by.as_deref()) {
        (true, None) => None,
        (true, Some(reason)) => Some(format!("Blocked. {reason}")),
        (false, None) => Some(format!("Blocked by {}", parts.join(", "))),
        (false, Some(reason)) => Some(format!("Blocked by {}. {reason}", parts.join(", "))),
    }
}
