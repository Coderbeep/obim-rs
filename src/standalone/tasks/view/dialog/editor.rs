//! The board supplies the project and column. The global and Calendar
//! dialogs also offer explicit project and workflow controls.
use super::*;

const TWO_COLUMNS: f32 = 272.;
const DATE_WIDTH: f32 = 136.;
const GAP: f32 = 8.;
const LABEL: f32 = 66.;
pub(super) const LABEL_INSET: f32 = LABEL + GAP;
pub(super) const LABELLED: f32 = TWO_COLUMNS + LABEL_INSET;
const PRIORITIES: [Option<Priority>; 4] = [
    Some(Priority::High),
    Some(Priority::Medium),
    Some(Priority::Low),
    None,
];

// Keep the same reading order when the segments wrap into a second row.
fn navigate_priority(priority: &mut Option<Priority>, key: &str) -> bool {
    navigate_segment(&PRIORITIES, priority, key)
}

fn navigate_segment<T: Copy + PartialEq>(values: &[T], value: &mut T, key: &str) -> bool {
    let Some(current) = values.iter().position(|v| *v == *value) else {
        return false;
    };
    let Some(target) = segment_index(current, values.len(), key) else {
        return false;
    };
    *value = values[target];
    true
}

fn row() -> Div {
    obim_native_editor::ui::row().flex_shrink_0().gap(px(GAP))
}

fn column() -> Div {
    obim_native_editor::ui::column()
        .gap(px(GAP))
        .flex_shrink_0()
}

pub(super) fn property(label: &'static str, p: Palette, control: impl IntoElement) -> Div {
    row()
        .child(muted(label, p).flex_shrink_0().w(px(LABEL)))
        .child(div().flex_1().min_w_0().child(control))
}

fn input(form: &Form, key: Field) -> &Entity<PlainTextEditor> {
    &form
        .items
        .iter()
        .find(|(k, _)| *k == key)
        .expect("mounted task field")
        .1
}

impl AppView {
    pub(super) fn task_input(
        &self,
        key: Field,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let form = self.tasks.form.as_ref().unwrap();
        let field = input(form, key);
        let date = matches!(key, Field::Due | Field::From | Field::Through);
        let picker = date && form.kind() != Field::Due;
        let error = form
            .validation(cx, self.tasks.error.is_some())
            .filter(|(target, _)| *target == key)
            .map(|(_, text)| text);
        labeled_field(
            ("task-input", field.entity_id()),
            if key == Field::Title {
                "Task name"
            } else {
                key.label()
            },
            field.read(cx).has_focus(w),
            error.is_some(),
            p,
        )
        .when_some(error, |el, text| el.aria_description(text))
        .relative()
        .children(form.focus_marker(field.read(cx).has_focus(w)))
        .child(
            field_content(field.clone())
                .h_full()
                .pl(px(7.))
                .pr(px(if picker { 1. } else { 7. }))
                .pt(px(2.)),
        )
        .when(picker, |el| {
            el.child(self.task_date_button(key, field, p, w, cx))
        })
    }

    fn task_priorities(
        &self,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let form = self.tasks.form.as_ref().unwrap();
        let owner = form.items[0].1.entity_id();
        let focused = form.priorities.is_focused(w);
        let mut group = segments("task-priorities", "Choose priority", p)
            .flex_col()
            .items_stretch()
            .track_focus(&form.priorities)
            .relative()
            .children(form.focus_marker(focused))
            .on_key_down(cx.listener(move |app, event: &KeyDownEvent, _, cx| {
                let m = event.keystroke.modifiers;
                if m.alt || m.control || m.platform || m.shift || !app.current_task_field(owner) {
                    return;
                }
                let form = app.tasks.form.as_mut().unwrap();
                if navigate_priority(&mut form.priority, &event.keystroke.key) {
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        let count = if width >= TWO_COLUMNS { 4 } else { 2 };
        let icons = width >= 144.;
        for (r, values) in PRIORITIES.chunks(count).enumerate() {
            let mut strip = row().gap(px(2.));
            for (i, &value) in values.iter().enumerate() {
                let label = value.map_or("None", Priority::label);
                strip = strip.child(
                    segment(
                        ("priority", r * count + i),
                        label,
                        form.priority == value,
                        p,
                    )
                    .flex_1()
                    .tooltip(tip(label, p))
                    .when(focused && form.priority == value, |el| {
                        el.border_1()
                            .border_color(rgb(p.ring))
                            .aria_active_descendant()
                    })
                    .when_some(value.filter(|_| icons), |el, priority| {
                        let ink = match priority {
                            Priority::High => p.error,
                            Priority::Medium => p.accent,
                            Priority::Low => p.muted,
                        };
                        el.child(mask(icons::FLAG_FILL, ink).size(px(12.)))
                    })
                    .child(div().min_w_0().truncate().child(label))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.current_task_field(owner) {
                            let form = app.tasks.form.as_mut().unwrap();
                            form.priority = value;
                            w.focus(&form.priorities, cx);
                            cx.notify();
                        }
                    })),
                );
            }
            group = group.child(strip);
        }
        group
    }

    fn task_stages(&self, width: f32, p: Palette, w: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let form = self.tasks.form.as_ref().unwrap();
        let owner = form.items[0].1.entity_id();
        let focused = form.controls.stages.is_focused(w);
        // A completed task retains its previous active stage in the note.
        // Only creation offers Done as a destination in this dialog.
        let n = if form.task.is_some() { 3 } else { 4 };
        let mut group = segments("task-stages", "Choose stage", p)
            .flex_col()
            .items_stretch()
            .track_focus(&form.controls.stages)
            .relative()
            .children(form.focus_marker(focused))
            .on_key_down(cx.listener(move |app, event: &KeyDownEvent, _, cx| {
                let m = event.keystroke.modifiers;
                if m.alt || m.control || m.platform || m.shift || !app.current_task_field(owner) {
                    return;
                }
                let form = app.tasks.form.as_mut().unwrap();
                if form.controls.expanded
                    && navigate_segment(&Stage::COLUMNS[..n], &mut form.stage, &event.keystroke.key)
                {
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        let columns = if width >= TWO_COLUMNS { n } else { 2 };
        for (r, values) in Stage::COLUMNS[..n].chunks(columns).enumerate() {
            group = group.child(row().gap(px(2.)).children(
                values.iter().copied().enumerate().map(|(i, stage)| {
                    let label = stage.label();
                    segment(("stage", r * columns + i), label, form.stage == stage, p)
                        .flex_1()
                        .tooltip(tip(label, p))
                        .when(focused && form.stage == stage, |el| {
                            el.border_1()
                                .border_color(rgb(p.ring))
                                .aria_active_descendant()
                        })
                        .when(width >= 304., |el| {
                            el.child(dot(stage_color(stage, p.dark())))
                        })
                        .child(div().min_w_0().truncate().child(label))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.current_task_field(owner) {
                                let form = app.tasks.form.as_mut().unwrap();
                                if form.controls.expanded {
                                    form.stage = stage;
                                    w.focus(&form.controls.stages, cx);
                                    cx.notify();
                                }
                            }
                        }))
                }),
            ));
        }
        group
    }

    fn task_notes(&self, width: f32, p: Palette, w: &Window, cx: &Context<Self>) -> Div {
        let form = self.tasks.form.as_ref().unwrap();
        let owner = form.items[0].1.entity_id();
        let mut notes = column();
        if let Some(source) = &form.source {
            if source.oversized {
                notes = notes.child(muted("Select up to 32 KiB to include a passage.", p));
            }
            if let Some(label) = source.label() {
                let name = source.name();
                let full = name
                    .as_ref()
                    .map_or_else(|| label.to_string(), |name| format!("{label}, {name}"));
                notes = notes.child(
                    focus_button(
                        checkbox_row("include-task-source", full.clone(), source.included, p)
                            .min_w_0()
                            .tooltip(tip(full, p))
                            .child(div().min_w_0().truncate().child(label))
                            .when_some(name, |el, name| {
                                el.child(muted(name, p).flex_1().min_w_0().truncate().text_right())
                            }),
                        &source.focus,
                        p,
                        w,
                    )
                    .children(form.focus_marker(source.focus.is_focused(w)))
                    .on_click(
                        cx.listener(move |app, _, w, cx| app.toggle_task_source(owner, w, cx)),
                    ),
                );
                if source.included {
                    if let Some(text) = &source.excerpt {
                        notes = notes.child(
                            div()
                                .pl(px(9.))
                                .border_l_2()
                                .border_color(rgb(p.line))
                                .child(
                                    div()
                                        .line_clamp(2)
                                        .child(text.chars().take(240).collect::<String>()),
                                ),
                        );
                    }
                    notes = notes.child(
                        muted("Task agents can read this copy. Sync notes also shares it with Reminders.", p)
                            .text_size(px(metrics::DETAIL)),
                    );
                }
            }
        }
        let input = self.task_input(Field::Details, p, w, cx);
        if width >= LABELLED {
            notes.child(property("Notes", p, input))
        } else {
            notes.child(input)
        }
    }

    fn task_extra_options(&self, width: f32, p: Palette, w: &Window, cx: &Context<Self>) -> Div {
        let form = self.tasks.form.as_ref().unwrap();
        let owner = form.items[0].1.entity_id();
        let expanded = form.controls.expanded;
        let details = form.items.iter().find(|(key, _)| *key == Field::Details);
        let notes =
            details.is_some_and(|(_, field)| !field.read(cx).input.text().trim().is_empty());
        let label = if expanded {
            "Fewer options"
        } else {
            "More options"
        };
        let blockers = form.blocker_count(cx);
        let summary = [
            (!form.quick_notes() && notes).then_some("Notes"),
            (!form.quick_notes() && form.source.as_ref().is_some_and(|s| s.included))
                .then_some("Source"),
            (form.stage != Stage::Backlog).then(|| form.stage.label()),
            (blockers > 0).then_some("Blockers"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
        let mut options = column().child(
            row()
                .child(
                    focus_button(
                        Button::Ghost.control("task-more-options", label, p),
                        &form.controls.options,
                        p,
                        w,
                    )
                    .aria_expanded(expanded)
                    .children(form.focus_marker(form.controls.options.is_focused(w)))
                    .text_size(px(metrics::DETAIL))
                    .text_color(rgb(p.muted))
                    .h(px(metrics::COMPACT))
                    .px(px(5.))
                    .child(
                        (if expanded {
                            icons::Direction::Up
                        } else {
                            icons::Direction::Down
                        })
                        .chevron(p.muted, px(12.)),
                    )
                    .child(label)
                    .on_click(
                        cx.listener(move |app, _, w, cx| app.toggle_task_options(owner, w, cx)),
                    ),
                )
                .when(!expanded && !summary.is_empty(), |el| {
                    el.child(muted(summary, p).flex_1().min_w_0().truncate().text_right())
                }),
        );
        if expanded {
            if details.is_some() && !form.quick_notes() {
                options = options.child(self.task_notes(width, p, w, cx));
            }
            let stage = if width >= LABELLED {
                property("Stage", p, self.task_stages(width - LABEL - GAP, p, w, cx))
            } else {
                div().child(self.task_stages(width, p, w, cx))
            };
            options = options
                .child(stage)
                .child(self.task_blockers(width, p, w, cx));
        }
        options
    }

    pub(super) fn task_editor_fields(
        &self,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let form = self.tasks.form.as_ref().unwrap();
        if form.subtask() {
            let title = form
                .task
                .as_ref()
                .map(|task| task.fields.title.as_str())
                .unwrap_or_default();
            return row()
                .relative()
                .child(
                    div()
                        .size(px(16.))
                        .mx(px(4.))
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(p.ring)),
                )
                .child(
                    div()
                        .id("new-subtask-input")
                        .aria_label(format!("New subtask for {title}"))
                        .min_w_0()
                        .flex_1()
                        .h(px(24.))
                        .overflow_hidden()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(input(form, Field::Subtask).clone()),
                )
                .when(form.stale(self), |el| {
                    el.opacity(0.55).child(div().absolute().inset_0().occlude())
                });
        }
        let mut fields = column()
            .relative()
            .child(self.task_input(Field::Title, p, w, cx));
        if form.quick_notes() {
            fields = fields.child(self.task_notes(width, p, w, cx));
        }
        let due = self.task_input(Field::Due, p, w, cx);
        if form.modal_editor() && width >= LABELLED {
            let inner = width - LABEL - GAP;
            return fields
                .gap(px(10.))
                .child(property(
                    "Tags",
                    p,
                    self.task_choice_field(Field::Tags, inner, p, w, cx),
                ))
                .child(property("Due date", p, due))
                .child(property(
                    "Priority",
                    p,
                    self.task_priorities(inner, p, w, cx),
                ))
                .child(property(
                    "Project",
                    p,
                    self.task_choice_field(Field::Project, inner, p, w, cx),
                ))
                .child(self.task_extra_options(width, p, w, cx))
                .when(form.stale(self), |el| {
                    el.opacity(0.55).child(div().absolute().inset_0().occlude())
                });
        }
        let paired = width >= TWO_COLUMNS;
        let tag_width = if paired {
            width - DATE_WIDTH - GAP
        } else {
            width
        };
        let tags = self.task_choice_field(Field::Tags, tag_width, p, w, cx);
        fields = fields.child(if paired {
            row()
                .child(div().flex_1().min_w_0().child(tags))
                .child(due.w(px(DATE_WIDTH)))
        } else {
            column().child(tags).child(due)
        });
        fields = fields.child(self.task_priorities(width, p, w, cx));
        if !form.inline() {
            fields = fields
                .child(self.task_choice_field(Field::Project, width, p, w, cx))
                .child(self.task_extra_options(width, p, w, cx));
        } else if form.blockers.expanded {
            fields = fields.child(self.task_blockers(width, p, w, cx));
        }
        fields.when(form.stale(self), |el| {
            el.opacity(0.55).child(div().absolute().inset_0().occlude())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Priority, navigate_priority};

    #[test]
    fn priority_arrows_wrap_while_enter_tab_and_escape_stay_with_the_form() {
        let mut priority = None;
        for (key, selected) in [
            ("right", Some(Priority::High)),
            ("down", Some(Priority::Medium)),
            ("right", Some(Priority::Low)),
            ("down", None),
            ("up", Some(Priority::Low)),
            ("home", Some(Priority::High)),
            ("left", None),
            ("home", Some(Priority::High)),
            ("end", None),
        ] {
            assert!(navigate_priority(&mut priority, key));
            assert_eq!(priority, selected);
        }
        for key in ["enter", "tab", "escape"] {
            assert!(!navigate_priority(&mut priority, key));
            assert_eq!(priority, None);
        }
    }
}
