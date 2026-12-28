//! Render visible cards only, with one list per column or one stacked list.
use super::*;
mod rows;
use rows::{Row, Rows};

const GUTTER: f32 = 12.;

fn inner_width(width: f32, inset: f32) -> f32 {
    // GPUI's one-pixel borders stay fixed as the logical gutters zoom.
    (width - 2. * inset - zoom::base(gpui::px(2.))).max(1.)
}

#[derive(Clone, Copy)]
pub(super) struct CardSpace {
    pub width: f32,
    pub columns: bool,
}

impl AppView {
    pub(in crate::standalone) fn toggle_task_column(
        &mut self,
        stage: Stage,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.tasks.board_visible() {
            return;
        }
        let collapsed = !self.tasks.prefs.collapsed.contains(&stage);
        if collapsed {
            if !self.fold_task_draft(stage, w, cx) {
                self.tasks.reveal_inline_form();
                return;
            }
            let state = &mut self.tasks;
            state.prefs.collapsed.insert(stage);
            if state.selected_slot().is_none() {
                state.cursor = None;
            }
        } else {
            self.tasks.prefs.collapsed.remove(&stage);
            self.unfold_task_draft(stage, w, cx);
        }
        self.tasks.sync_lists();
        self.save_task_preferences();
        if self.tasks.inline_form() {
            cx.notify();
        } else {
            self.focus_tasks(w, cx);
        }
    }

    pub(super) fn lane(
        &self,
        group: &Group,
        index: usize,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let stage = group.stage;
        let collapsed = self.tasks.prefs.collapsed.contains(&stage);
        let mut lane = div()
            .id(("task-lane", index))
            .role(Role::Group)
            .aria_label(stage.label())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_w_0()
            .min_h_0()
            .rounded(px(12.))
            .w(px(if collapsed { 44. } else { width }))
            .when(!collapsed, |el| el.h_full())
            .when(collapsed, |el| el.self_start().max_h(relative(1.)))
            .overflow_hidden()
            .bg(rgb(p.hover))
            .border_1()
            .border_color(rgb(p.line))
            .drag_over::<DragTask>(move |el, _, _, _| {
                el.border_color(rgb(stage_color(stage, p.dark())))
            })
            .on_drop(cx.listener(move |app, drag: &DragTask, w, cx| {
                if !app.tasks.inline_form() {
                    app.move_task(drag.0.clone(), stage, Insertion::Last, w, cx);
                }
                cx.stop_propagation();
            }))
            .child(self.group_header(group, collapsed, p, cx));
        if !collapsed {
            let entity = cx.entity();
            let rows = self.tasks.lane_rows(group);
            let area = CardSpace {
                width: inner_width(width, GUTTER),
                columns: true,
            };
            let mut cards = div()
                .relative()
                .flex_1()
                .min_h_0()
                .px(px(GUTTER))
                .overflow_hidden();
            if rows.count() == 0 {
                cards = cards.child(self.empty_column(stage, p, cx));
            } else {
                cards = cards
                    .child(
                        list(self.tasks.lanes[index].clone(), move |row, w, cx| {
                            entity.update(cx, |app, cx| {
                                let Some(group) = app.tasks.view.groups.get(index) else {
                                    return div().into_any_element();
                                };
                                div()
                                    .w_full()
                                    .pb(px(GUTTER))
                                    .child(app.group_item(group, rows.at(row), area, p, w, cx))
                                    .into_any_element()
                            })
                        })
                        .size_full(),
                    )
                    .child(VerticalScrollbar::list(
                        ("lane-scrollbar", index),
                        &self.tasks.lanes[index],
                        p.dark(),
                    ));
            }
            lane = lane.child(cards);
        }
        lane.into_any_element()
    }

    fn group_item(
        &self,
        group: &Group,
        row: Row,
        area: CardSpace,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        match row {
            Row::Editor if self.tasks.inline_form() => div()
                .w_full()
                .min_w_0()
                .track_focus(&self.tasks.inline_focus)
                .child(self.inline_task_editor(area.width, p, w, cx))
                .into_any_element(),
            Row::Draft => self.tasks.column_draft(group.stage).map_or_else(
                || div().into_any_element(),
                |form| self.draft_preview(form, p, cx).into_any_element(),
            ),
            Row::Card(i) => group.tasks.get(i).map_or_else(
                || div().into_any_element(),
                |task| {
                    let card = self.task_card(task, area, p, w, cx);
                    let mut previews = self
                        .tasks
                        .parked
                        .iter()
                        .filter(|form| {
                            form.task
                                .as_ref()
                                .is_some_and(|t| t.path == task.path && t.version == task.version)
                        })
                        .peekable();
                    if previews.peek().is_none() {
                        return card;
                    }
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(card)
                        .children(previews.map(|form| self.draft_preview(form, p, cx)))
                        .into_any_element()
                },
            ),
            Row::Empty => self.empty_column(group.stage, p, cx).into_any_element(),
            _ => div().into_any_element(),
        }
    }

    fn draft_preview(&self, form: &Form, p: Palette, cx: &Context<Self>) -> Stateful<Div> {
        let owner = form.items[0].1.entity_id();
        let title = form.draft_title(cx);
        let summary = form.draft_summary(cx);
        card::card_surface(
            ("paused-task", owner),
            format!("Resume {}, {title}, {summary}", form.heading()),
            false,
            false,
            p,
        )
        .p(px(10.))
        .tooltip(tip(format!("Resume draft, {summary}"), p))
        .child(
            row()
                .gap(px(6.))
                .child(mask(icons::PENCIL, p.muted).size(px(14.)).flex_shrink_0())
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                ),
        )
        .child(muted(summary, p).truncate())
        .on_click(cx.listener(move |app, _, w, cx| {
            cx.stop_propagation();
            app.resume_parked_task(owner, w, cx);
        }))
    }

    fn empty_column(&self, stage: Stage, p: Palette, cx: &Context<Self>) -> Stateful<Div> {
        let label = if self.tasks.prefs.filters.active() {
            "No matching tasks".to_owned()
        } else {
            format!("No tasks in {}", stage.label().to_lowercase())
        };
        let add = format!("Add task to {}", stage.label());
        Button::Ghost
            .control("empty-column", add.clone(), p)
            .w_full()
            .h(px(112.))
            .text_color(rgb(p.muted))
            .text_size(px(metrics::BODY))
            .tooltip(tip(add, p))
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |app, _, w, cx| app.task_form(None, stage, false, w, cx)))
    }

    pub(super) fn stacked_row(
        &self,
        mut row: usize,
        layouts: &[Rows],
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = row;
        for (i, (group, rows)) in self.tasks.view.groups.iter().zip(layouts).enumerate() {
            let count = rows.stacked_count();
            if row >= count {
                row -= count;
                continue;
            }
            let first = row == 0;
            let last = row + 1 == count;
            let stage = group.stage;
            let mut wrap = div()
                .id(("stacked-group", id))
                .w_full()
                .bg(rgb(p.hover))
                .border_color(rgb(p.line))
                .border_x_1()
                .when(first, |el| el.rounded_t(px(12.)).border_t_1())
                .when(last, |el| el.rounded_b(px(12.)).border_b_1())
                .drag_over::<DragTask>(move |el, _, _, _| {
                    el.border_color(rgb(stage_color(stage, p.dark())))
                })
                .on_drop(cx.listener(move |app, drag: &DragTask, w, cx| {
                    if !app.tasks.inline_form() {
                        app.move_task(drag.0.clone(), stage, Insertion::Last, w, cx);
                    }
                    cx.stop_propagation();
                }));
            if first {
                wrap = wrap.child(self.group_header(group, false, p, cx));
            } else {
                let inset = if width < 270. { 6. } else { GUTTER };
                let area = CardSpace {
                    width: inner_width(width, inset),
                    columns: false,
                };
                wrap = wrap.px(px(inset)).pb(px(GUTTER));
                wrap = wrap.child(self.group_item(group, rows.at(row - 1), area, p, w, cx));
            }
            return div()
                .w_full()
                .when(first, |el| el.pt(px(if width < 500. { 10. } else { 16. })))
                .when(last && i + 1 == self.tasks.view.groups.len(), |el| {
                    el.pb(px(16.))
                })
                .child(wrap)
                .into_any_element();
        }
        div().into_any_element()
    }

    fn group_header(&self, group: &Group, vertical: bool, p: Palette, cx: &Context<Self>) -> Div {
        let stage = group.stage;
        let collapsed = self.tasks.prefs.collapsed.contains(&stage);
        let toggle = format!(
            "{} {}",
            if collapsed { "Expand" } else { "Collapse" },
            stage.label()
        );
        let mut header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .when(!vertical, |el| el.h(px(44.)))
            .when(vertical, |el| el.flex_col().py(px(16.)));
        header = header.child(
            Button::Ghost
                .control("column-toggle", toggle.clone(), p.on_inset())
                .justify_start()
                .gap(px(8.))
                .px(px(4.))
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(14.))
                .when(vertical, |el| el.h_auto().flex_col().gap(px(12.)))
                .when(!vertical, |el| el.flex_1())
                .aria_expanded(!collapsed)
                .tooltip(tip(toggle, p))
                .rounded(px(6.))
                .on_click(cx.listener(move |app, _, w, cx| app.toggle_task_column(stage, w, cx)))
                .child(dot(stage_color(stage, p.dark())))
                .when(!vertical, |el| {
                    el.child(div().truncate().child(stage.label()))
                })
                .when(vertical, |el| {
                    let label = stage
                        .label()
                        .chars()
                        .map(|c| c.to_string())
                        .collect::<Vec<_>>()
                        .join("\n");
                    el.child(
                        div()
                            .text_center()
                            .text_size(px(metrics::DETAIL))
                            .line_height(px(14.))
                            .child(label),
                    )
                })
                .child(count(group.tasks.len(), p)),
        );
        if !collapsed {
            header = header.child(
                icon_button(
                    "add-in-column",
                    format!("Add task to {}", stage.label()),
                    PLUS,
                    p.on_inset(),
                )
                .on_click(cx.listener(move |app, _, w, cx| {
                    if !app.tasks.prefs.collapsed.contains(&stage) {
                        app.task_form(None, stage, false, w, cx);
                    }
                })),
            );
        }
        header
    }
}
