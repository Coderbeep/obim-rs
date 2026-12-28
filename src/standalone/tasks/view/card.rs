use super::{lane::CardSpace, *};
use chrono::Days;
use std::time::Duration;

// Keep the checkbox and blocker icon in one gutter. Everything else starts
// at the title, including wrapped metadata and the first visible tag.
const LEADING: f32 = 20.;
const TITLE_GAP: f32 = 5.;
const TEXT_INSET: f32 = LEADING + TITLE_GAP;
const CHIP_SPACING: f32 = 6.;
const CHIP_PADDING: f32 = 6.;
const CHIP_ICON: f32 = 14.;
const CHIP_GAP: f32 = 4.;

// Keep space for the actual overflow count. A single long tag can truncate
// while the +N button remains a complete, reachable target.
fn fitting_tags(tags: &[String], width: f32, mut measure: impl FnMut(&str) -> f32) -> usize {
    let mut used = 0.;
    let mut shown = 0;
    for (i, tag) in tags.iter().enumerate() {
        used += if i > 0 { CHIP_SPACING } else { 0. };
        used += 2. * CHIP_PADDING + CHIP_ICON + CHIP_GAP + measure(tag);
        if used > width {
            break;
        }
        let remaining = tags.len() - i - 1;
        if remaining == 0
            || used + CHIP_SPACING + 2. * CHIP_PADDING + measure(&format!("+{remaining}")) <= width
        {
            shown = i + 1;
        }
    }
    shown.max(usize::from(!tags.is_empty() && width >= 80.))
}

fn completion(
    id: impl Into<ElementId>,
    title: &str,
    done: bool,
    enabled: bool,
    p: Palette,
    listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let verb = if done { "Reopen" } else { "Complete" };
    checkbox_action(id, title.to_owned(), done, enabled, p, listener)
        .tooltip(tip(format!("{verb} {title}"), p))
}

// Both saved tasks and parked drafts are keyboard-addressable cards. A saved
// task may additionally highlight the result of a reveal from the inspector.
pub(super) fn card_surface(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    highlighted: bool,
    p: Palette,
) -> Stateful<Div> {
    column()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .gap(px(4.))
        .w_full()
        .flex_shrink_0()
        .bg(rgb(p.page))
        .cursor_pointer()
        .border_1()
        .rounded(px(9.))
        .border_color(rgb(if active { p.ring } else { p.line }))
        .when(highlighted, |el| {
            el.border_2().border_color(rgb(p.ring)).bg(rgb(p.hover))
        })
        .when(active, |el| el.aria_active_descendant())
        .when(!highlighted, |el| {
            el.hover(move |el| el.bg(rgb(p.panel)).border_color(rgb(p.ring)))
        })
}

fn visible_tags(tags: &[String], width: f32, w: &Window) -> usize {
    fitting_tags(tags, width, |label| {
        // Avoid shaping pathological YAML values solely to discard them.
        if label.len() > 1024 {
            return width;
        }
        let mut run = w.text_style().to_run(label.len());
        run.font = font(metrics::FONT);
        let line =
            w.text_system()
                .shape_line(label.to_owned().into(), px(metrics::CAPTION), &[run], None);
        zoom::base(line.width).ceil()
    })
}

#[derive(Clone)]
pub(super) struct DragTask(pub Arc<TaskNote>, Palette);

fn edge_pan(bounds: Bounds<Pixels>, pos: Point<Pixels>, current: Pixels, limit: Pixels) -> Pixels {
    if !bounds.contains(&pos) {
        return current;
    }
    let step = if pos.x < bounds.left() + px(36.) {
        px(18.)
    } else if pos.x > bounds.right() - px(36.) {
        px(-18.)
    } else {
        return current;
    };
    (current + step).clamp(-limit, px(0.))
}

impl DragTask {
    fn start(&self, scroll: Option<ScrollHandle>, w: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            if let Some(scroll) = scroll {
                // A pointer held at an edge keeps revealing distant columns.
                // The lifetime of the drag preview also bounds this timer.
                cx.spawn_in(w, async move |preview, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(32))
                            .await;
                        let active = preview.update_in(cx, |_, w, cx| {
                            if !cx.has_active_drag() {
                                return false;
                            }
                            let old = scroll.offset();
                            let x = edge_pan(
                                scroll.bounds(),
                                w.mouse_position(),
                                old.x,
                                scroll.max_offset().x,
                            );
                            if x != old.x {
                                scroll.set_offset(point(x, old.y));
                                w.refresh();
                            }
                            true
                        });
                        if !matches!(active, Ok(true)) {
                            break;
                        }
                    }
                })
                .detach();
            }
            self.clone()
        })
    }
}

impl Render for DragTask {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.1;
        body(p)
            .rounded(px(9.))
            .w(px(215.))
            .p(px(12.))
            .bg(rgb(p.page))
            .border_1()
            .border_color(rgb(p.ring))
            .shadow_md()
            .line_clamp(2)
            .child(self.0.fields.title.clone())
    }
}

fn due_label(due: note::Date, today: note::Date) -> String {
    if due == today {
        "Today".into()
    } else if due == today + Days::new(1) {
        "Tomorrow".into()
    } else if due + Days::new(1) == today {
        "Yesterday".into()
    } else if due.format("%Y").to_string() == today.format("%Y").to_string() {
        due.format("%b %-d").to_string()
    } else {
        due.format("%b %-d, %Y").to_string()
    }
}

pub(super) fn badge(color: u32, p: Palette) -> Div {
    row()
        .flex_shrink_0()
        .h(px(20.))
        .px(px(CHIP_PADDING))
        .gap(px(CHIP_GAP))
        .rounded(px(metrics::SMALL_RADIUS))
        .bg(rgb(p.hover))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(color))
}

impl AppView {
    fn metadata(&self, task: &Arc<TaskNote>, p: Palette, cx: &Context<Self>) -> Div {
        let f = &task.fields;
        let mut row = row()
            .flex_wrap()
            .gap_x(px(CHIP_SPACING))
            .gap_y(px(4.))
            .text_size(px(metrics::DETAIL))
            .text_color(rgb(p.muted))
            .line_height(px(17.));
        if !task.checks.is_empty() {
            row = row.child(self.progress(task, p, cx));
        }
        let editable = task.issues.is_empty() && task.status != Status::Cancelled;
        let action =
            |id: &'static str, color, enabled, label: String, menu: fn(Arc<TaskNote>) -> Menu| {
                badge(color, p).max_w_full().id(id).when(enabled, |el| {
                    let owner = task.clone();
                    el.role(Role::Button)
                        .aria_label(label.clone())
                        .tooltip(tip(label, p))
                        .cursor_pointer()
                        .hover(move |el| el.bg(rgb(p.fill)))
                        .on_click(cx.listener(move |app, event: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            app.task_menu(menu(owner.clone()), Some(event.position()), w, cx);
                        }))
                })
            };
        if let Some(priority) = f.priority {
            let color = match priority {
                Priority::High => p.error,
                Priority::Medium => p.accent,
                Priority::Low => p.muted,
            };
            row = row.child(
                action(
                    "task-priority",
                    color,
                    editable,
                    format!("Change priority for {}", f.title),
                    Menu::Priority,
                )
                .child(mask(icons::FLAG_FILL, color).size(px(CHIP_ICON)))
                .child(div().truncate().child(priority.label())),
            );
        }
        if let Some(due) = f.due {
            let today = note::today();
            let color = if task.status != Status::Open {
                p.muted
            } else if due < today {
                p.error
            } else if due == today {
                p.accent
            } else {
                p.muted
            };
            row = row.child(
                action(
                    "task-due",
                    color,
                    editable && date_picker::valid(&due),
                    format!("Change due date for {}  D", f.title),
                    Menu::Due,
                )
                .child(mask(CALENDAR, color).size(px(CHIP_ICON)))
                .child(div().truncate().child(due_label(due, today))),
            );
        }
        row
    }

    pub(super) fn task_card(
        &self,
        task: &Arc<TaskNote>,
        area: CardSpace,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let state = &self.tasks;
        let active = state.cursor.as_ref() == Some(&task.path) && state.focus.is_focused(w);
        let highlighted = state.agenda_highlighted(&task.path);
        let editing = state.inline_form();
        let done = task.status != Status::Open;
        let pinned = !done && state.is_pinned(&task.path);
        let f = &task.fields;
        let options_open = state.popup.as_ref().is_some_and(
            |popup| matches!(&popup.source, Menu::Card(owner) if owner.path == task.path),
        );
        let opened = task.clone();
        let toggled = task.clone();
        let options = task.clone();
        let trigger = if active {
            state.anchors.card.clone()
        } else {
            Default::default()
        };
        let context = task.clone();
        let hovered = task.path.clone();
        let anchor = task.clone();
        let padding = if area.width < 230. { 8. } else { 12. };
        let border = zoom::base(gpui::px(1.));
        let text_width = (area.width - 2. * (padding + border) - TEXT_INSET).max(0.);
        let blocker = if done {
            None
        } else {
            blocker_summary(&state.view.dependencies, task)
        };
        let mut card = card_surface(
            task.path.clone(),
            format!(
                "Open task {}, {}, {}",
                f.title,
                f.project,
                task.path.display()
            ),
            active,
            highlighted,
            p,
        )
        .group("task-card")
        .p(px(if highlighted {
            padding - border
        } else {
            padding
        }))
        .when_some(blocker.clone(), |el, reason| el.aria_description(reason))
        .tooltip(tip(task.path.display().to_string(), p))
        // The first keystroke must not synthesize a pointer exit before
        // E/P/Return can resolve their hovered card.
        .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
        .on_hover(cx.listener(move |app, inside: &bool, _, _| {
            if *inside {
                app.tasks.hovered = Some(hovered.clone());
            } else if app.tasks.hovered.as_ref() == Some(&hovered) {
                app.tasks.hovered = None;
            }
        }))
        .on_context_menu(cx.listener(move |app, e: &MouseDownEvent, w, cx| {
            app.task_menu(Menu::Card(context.clone()), Some(e.position), w, cx);
        }))
        .on_click(cx.listener(move |app, _, w, cx| {
            if app.park_board_draft(w, cx) {
                app.open_task(&opened, None, w, cx);
            }
        }))
        .when(!editing && task.issues.is_empty(), |el| {
            let scroll = area.columns.then(|| state.scroll.clone());
            let bounds = HitBox::default();
            let edge = bounds.clone();
            let stage = task.column();
            let key = task.path.clone();
            let manual =
                stage != Stage::Done && state.prefs.manual() && state.index.layout_error.is_none();
            el.relative()
                .child(bounds.measure())
                .on_drag(DragTask(task.clone(), p), move |value, _, w, cx| {
                    value.start(scroll.clone(), w, cx)
                })
                .drag_over::<DragTask>(move |el, drag, w, _| {
                    if drag.0.path == key || !manual {
                        return el;
                    }
                    let border = el.border_color(rgb(p.accent));
                    if w.mouse_position().y < edge.get().center().y {
                        border.border_t_2()
                    } else {
                        border.border_b_2()
                    }
                })
                .on_drop(cx.listener(move |app, drag: &DragTask, w, cx| {
                    // Resolve the edge from the release position. A fast drag
                    // can arrive before another frame paints the indicator.
                    let after = w.mouse_position().y >= bounds.get().center().y;
                    if drag.0.path != anchor.path
                        && !app.tasks.inline_form()
                        && let Some(group) = app.tasks.view.groups.get(stage as usize)
                        && group.stage == stage
                        && group.tasks.iter().any(|t| t.path == anchor.path)
                    {
                        let before = group
                            .tasks
                            .iter()
                            .filter(|t| t.path != drag.0.path)
                            .skip_while(|t| t.path != anchor.path)
                            .nth(usize::from(after))
                            .map(|task| task.path.clone());
                        app.move_task(
                            drag.0.clone(),
                            stage,
                            before.as_deref().map_or(Insertion::Last, Insertion::Before),
                            w,
                            cx,
                        );
                    }
                    cx.stop_propagation();
                }))
        })
        .child(
            div()
                .flex()
                .items_start()
                .min_w_0()
                .gap(px(TITLE_GAP))
                .child(
                    completion(
                        "task-complete",
                        &f.title,
                        done,
                        task.issues.is_empty(),
                        p,
                        cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            if !app.park_board_draft(w, cx) {
                                return;
                            }
                            app.change_task(
                                toggled.clone(),
                                Change::Status(if done { Status::Open } else { Status::Done }),
                                w,
                                cx,
                            );
                        }),
                    )
                    .w(px(LEADING))
                    .h(px(metrics::COMPACT)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_clamp(2)
                        .text_size(px(14.))
                        .line_height(px(metrics::COMPACT))
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(done, |el| el.opacity(0.88))
                        .child(f.title.clone()),
                )
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .size(px(metrics::COMPACT))
                        .when(pinned && !active && !options_open, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .group_hover("task-card", |style| style.opacity(0.))
                                    .child(mask(icons::PIN, p.muted).size(px(16.))),
                            )
                        })
                        .child(
                            icon_button(
                                "task-menu",
                                format!("Task actions for {}", f.title),
                                icons::ELLIPSIS,
                                p,
                            )
                            .size(px(metrics::COMPACT))
                            .when(!active && !options_open, |el| {
                                el.opacity(0.)
                                    .group_hover("task-card", |style| style.opacity(1.))
                            })
                            .menu_trigger(&trigger, options_open)
                            .on_click(cx.listener(
                                move |app, _: &ClickEvent, w, cx| {
                                    cx.stop_propagation();
                                    app.tasks.anchors.card = trigger.clone();
                                    app.task_menu(Menu::Card(options.clone()), None, w, cx);
                                },
                            )),
                        ),
                ),
        );
        if let Some(label) = blocker {
            let links = &state.view.dependencies;
            let mut active_links = f.dependencies.iter().filter(|&&id| !links.satisfied(id));
            let target = active_links
                .next()
                .and_then(|&id| links.get(id))
                .filter(|_| active_links.next().is_none())
                .cloned();
            let owner = task.clone();
            card = card.child(
                div()
                    .id("task-blocker")
                    .flex()
                    .items_start()
                    .min_w_0()
                    .gap(px(TITLE_GAP))
                    .text_size(px(metrics::DETAIL))
                    .line_height(px(metrics::BODY_LINE))
                    .text_color(rgb(p.document().warning))
                    .tooltip(tip(
                        target.as_ref().map_or_else(
                            || label.clone(),
                            |t| {
                                format!(
                                    "Show {}, {}, {}",
                                    t.fields.title,
                                    t.fields.project,
                                    t.path.display()
                                )
                            },
                        ),
                        p,
                    ))
                    .when_some(target.clone(), |el, target| {
                        el.role(Role::Button)
                            .aria_label(format!("Show prerequisite {}", target.fields.title))
                            .cursor_pointer()
                            .hover(|style| style.underline())
                            .on_click(cx.listener(move |app, _, w, cx| {
                                cx.stop_propagation();
                                app.visit_linked_task(&owner, &target, w, cx);
                            }))
                    })
                    .child(
                        row()
                            .flex_shrink_0()
                            .w(px(LEADING))
                            .h(px(metrics::BODY_LINE))
                            .justify_center()
                            .child(mask(icons::BAN, p.document().warning).size(px(14.))),
                    )
                    .child(div().flex_1().min_w_0().line_clamp(2).child(label))
                    .when(target.is_some(), |el| {
                        el.child(
                            mask(icons::ARROW_RIGHT, p.document().warning)
                                .size(px(13.))
                                .mt(px(3.)),
                        )
                    }),
            );
        }
        if !task.card_text.is_empty() {
            card = card.child(
                div()
                    .ml(px(TEXT_INSET))
                    .min_w_0()
                    .line_clamp(2)
                    .text_color(rgb(p.muted))
                    .child(task.card_text.clone()),
            );
        }
        if !task.issues.is_empty() {
            let owner = task.clone();
            let issue = task.issues.join(" ");
            card = card.child(
                Button::Ghost
                    .control(
                        "repair-task",
                        format!("Repair metadata for {}: {issue}", f.title),
                        p,
                    )
                    .h(px(20.))
                    .ml(px(TEXT_INSET))
                    .px(px(0.))
                    .justify_start()
                    .text_size(px(metrics::DETAIL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.archive))
                    .tooltip(tip(issue, p))
                    .child(mask(icons::REFRESH, p.archive).size(px(12.)))
                    .child(div().truncate().child("Repair metadata"))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        cx.stop_propagation();
                        if app.park_board_draft(w, cx) {
                            app.change_task(owner.clone(), Change::Repair, w, cx);
                        }
                    })),
            );
        }
        if f.due.is_some() || f.priority.is_some() || !task.checks.is_empty() {
            card = card.child(self.metadata(task, p, cx).ml(px(TEXT_INSET)));
        }
        if !f.tags.is_empty() {
            let mut tags = row()
                .ml(px(TEXT_INSET))
                .gap(px(CHIP_SPACING))
                .overflow_hidden();
            let shown = visible_tags(&f.tags, text_width, w);
            let labels = f
                .tags
                .iter()
                .take(shown)
                .cloned()
                .chain((f.tags.len() > shown).then(|| format!("+{}", f.tags.len() - shown)));
            for (i, label) in labels.enumerate() {
                let owner = task.clone();
                let more = i == shown;
                let description = if more {
                    format!("Show {} more tags", f.tags.len() - shown)
                } else {
                    format!("Show all tags for {label}")
                };
                tags = tags.child(
                    Button::Ghost
                        .control(("tag", i), description, p)
                        .min_w_0()
                        .when(!more, |el| el.flex_shrink_1())
                        .h(px(20.))
                        .px(px(CHIP_PADDING))
                        .gap(px(CHIP_GAP))
                        .rounded(px(metrics::SMALL_RADIUS))
                        .bg(rgb(p.hover))
                        .text_color(rgb(p.muted))
                        .text_size(px(metrics::CAPTION))
                        .tooltip(tip("Show all tags  T", p))
                        .when(!more, |el| {
                            el.child(mask(icons::TAG, p.muted).size(px(CHIP_ICON)))
                        })
                        .child(div().truncate().child(label))
                        .on_click(cx.listener(move |app, event: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            app.task_menu(Menu::Tags(owner.clone()), Some(event.position()), w, cx);
                        })),
                );
            }
            card = card.child(tags);
        }
        if task.checks.is_empty() || !state.subtasks_expanded(&task.path) {
            return card.into_any_element();
        }
        // Keep children beside the parent's card, outside its click, drag and
        // context-menu handlers. A new subtask form follows this list row.
        let mut children = column()
            .id(format!("task-checks-{}", task.path.display()))
            .role(Role::Group)
            .aria_label(format!("Subtasks of {}", f.title))
            .mt(px(6.))
            .ml(px(24.))
            .gap(px(6.));
        for (i, check) in task.checks.iter().enumerate() {
            let owner = task.clone();
            let jump = task.clone();
            let target = check.clone();
            let indent = (check.depth.min(5) as f32 * 16.).min((area.width - 144.).max(0.));
            children = children.child(
                div()
                    .flex()
                    .min_w_0()
                    .items_start()
                    .gap(px(8.))
                    .ml(px(indent))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .hover(move |el| el.bg(rgb(p.fill)))
                    .child(completion(
                        ("subtask", i),
                        check.label(),
                        check.checked,
                        true,
                        p,
                        cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            if app.park_board_draft(w, cx) {
                                app.change_task(owner.clone(), Change::Toggle(i), w, cx);
                            }
                        }),
                    ))
                    .child(
                        div()
                            .id(("jump", i))
                            .role(Role::Button)
                            .aria_label(format!("Open subtask {}", check.label()))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .line_clamp(3)
                            .line_height(px(24.))
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(check.checked, |el| {
                                el.line_through().text_color(rgb(p.muted))
                            })
                            .child(check.label().to_string())
                            .on_click(cx.listener(move |app, _, w, cx| {
                                cx.stop_propagation();
                                if app.park_board_draft(w, cx) {
                                    app.open_task(&jump, Some(target.clone()), w, cx);
                                }
                            })),
                    ),
            );
        }
        if state.inline_path() != Some(task.path.as_ref()) {
            let task = task.clone();
            children = children.child(
                Button::Ghost
                    .control("append-check", "Add subtask", p)
                    .h(px(22.))
                    .justify_start()
                    .text_color(rgb(p.muted))
                    .child(mask(PLUS, p.muted).size(px(13.)))
                    .child("Add subtask")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        cx.stop_propagation();
                        app.task_form(Some(task.clone()), task.fields.stage, true, w, cx);
                    })),
            );
        }
        div()
            .w_full()
            .min_w_0()
            .child(card)
            .child(children)
            .into_any_element()
    }

    fn progress(&self, task: &TaskNote, p: Palette, cx: &Context<Self>) -> Stateful<Div> {
        let expanded = self.tasks.subtasks_expanded(&task.path);
        let completed = task.checks.iter().filter(|c| c.checked).count();
        let key = task.path.clone();
        let n = task.checks.len();
        badge(p.muted, p)
            .id("expand-checks")
            .role(Role::Button)
            .aria_label(format!("{completed} of {n} subtasks completed"))
            .max_w_full()
            .cursor_pointer()
            .hover(move |el| el.bg(rgb(p.fill)))
            .active(|el| el.opacity(0.75))
            .aria_expanded(expanded)
            .tooltip(tip(
                if expanded {
                    "Hide subtasks"
                } else {
                    "Show subtasks"
                },
                p,
            ))
            .child(mask(icons::SUBTASKS, p.muted).size(px(CHIP_ICON)))
            .child(div().truncate().child(format!("{completed}/{n}")))
            .on_click(cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                if app.park_board_draft(w, cx) {
                    app.expand_subtasks(&key, w, cx);
                }
            }))
    }

    pub(super) fn expand_subtasks(&mut self, key: &Key, w: &mut Window, cx: &mut Context<Self>) {
        if self.tasks.subtasks_expanded(key) {
            self.tasks.prefs.expanded.remove(key);
            if let Some((_, collapsed)) = &mut self.tasks.search_collapsed {
                collapsed.insert(key.clone());
            }
        } else {
            self.tasks.prefs.expanded.insert(key.clone());
        }
        self.tasks.cursor = Some(key.clone());
        self.tasks.sync_lists();
        self.save_task_preferences();
        self.focus_tasks(w, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{edge_pan, fitting_tags};
    use gpui::{Bounds, point, px, size};

    #[test]
    fn card_tags_fit_the_available_space_and_leave_the_overflow_target_visible() {
        let tags = ["one", "two", "six"].map(str::to_owned);
        let measure = |s: &str| s.len() as f32 * 6.;
        assert_eq!(fitting_tags(&tags, 156., measure), 3);
        assert_eq!(fitting_tags(&tags, 155., measure), 2);
        assert_eq!(fitting_tags(&tags, 132., measure), 2);
        assert_eq!(fitting_tags(&tags, 131., measure), 1);
        assert_eq!(fitting_tags(&tags, 100., measure), 1);
        assert_eq!(fitting_tags(&tags, 40., measure), 0);
        let large = ["x".repeat(2048), "other".to_owned()];
        assert_eq!(fitting_tags(&large, 175., measure), 1);
    }

    #[test]
    fn dragging_along_a_board_edge_pans_only_inside_the_visible_canvas() {
        let bounds = Bounds::new(point(px(300.), px(100.)), size(px(800.), px(640.)));
        let pan = |x, y, offset| edge_pan(bounds, point(px(x), px(y)), px(offset), px(120.));
        assert_eq!(pan(308., 330., -40.), px(-22.));
        assert_eq!(pan(1092., 330., -40.), px(-58.));
        assert_eq!(pan(308., 330., -4.), px(0.));
        assert_eq!(pan(1092., 330., -118.), px(-120.));
        assert_eq!(pan(630., 330., -40.), px(-40.));
        assert_eq!(pan(1092., 75., -40.), px(-40.));
    }
}
