use super::*;
use crate::standalone::{
    menus,
    tasks::edit::choices::{Choices, input_tags},
};

const TASK_HEIGHT: f32 = 46.;

fn option(
    picker: &Choices,
    row: usize,
    p: Palette,
    cx: &Context<AppView>,
) -> Option<Stateful<Div>> {
    let choice = picker.row(row)?;
    let owner = picker.search.field.entity_id();
    let create = picker.is_create(row);
    let name = choice.name.clone();
    let task = picker.target(row);
    let target = task.map(|t| (t.path.clone(), t.version));
    let detail = task.map(|t| format!("{}, {}", t.fields.project, t.path.display()));
    let label = if create {
        format!("Create “{name}”")
    } else if let Some(detail) = &detail {
        format!("{name}, {detail}")
    } else {
        name.clone()
    };
    Some(
        Button::Ghost
            .control(("task-draft-choice", row), label.clone(), p)
            .role(Role::ListBoxOption)
            .aria_selected(choice.selected)
            .tooltip(tip(label.clone(), p))
            .gap(px(8.))
            .w_full()
            .rounded(px(6.))
            .when(choice.selected, |el| {
                el.bg(rgb(p.hover)).font_weight(FontWeight::MEDIUM)
            })
            .when(picker.cursor == row, |el| {
                el.aria_active_descendant().bg(rgb(p.fill))
            })
            .when_some(choice.color, |el, color| el.child(dot(color)))
            .when(task.is_none() && choice.color.is_none(), |el| {
                el.child(mask(if create { PLUS } else { icons::TAG }, p.muted).size(px(14.)))
            })
            .when(task.is_none(), |el| {
                el.child(div().min_w_0().flex_1().truncate().child(label))
            })
            .when_some(detail, |el, detail| {
                el.h(px(TASK_HEIGHT))
                    .child(mask(icons::TASK, p.muted).size(px(15.)))
                    .child(
                        column()
                            .gap_0()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(name.clone()))
                            .child(muted(detail, p).text_size(px(metrics::DETAIL)).truncate()),
                    )
            })
            .when(choice.selected, |el| {
                el.child(mask(icons::CHECK, p.text).size(px(14.)))
            })
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                // The input may have refiltered the list after mouse-down.
                if let Some(picker) = app.tasks.form.as_ref().and_then(|f| f.choices.as_ref())
                    && picker.is_create(row) == create
                    && picker.target(row).map(|t| (t.path.clone(), t.version)) == target
                    && picker.row(row).is_some_and(|item| item.name == name)
                {
                    app.pick_task_choice(owner, row, w, cx);
                }
            })),
    )
}

impl AppView {
    pub(super) fn task_choice_field(
        &self,
        kind: Field,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let form = self.tasks.form.as_ref().unwrap();
        let picker = form.choices.as_ref().filter(|picker| picker.kind == kind);
        let field = &form.items.iter().find(|(key, _)| *key == kind).unwrap().1;
        let owner = field.entity_id();
        let text = field.read(cx).input.text();
        let modal = form.modal_editor();
        let focused = field.read(cx).has_focus(w);
        let direct = !modal && (focused || field.read(cx).context_menu_open(cx));
        let project = kind == Field::Project;
        let (id, label) = if project {
            ("task-project-options", "Choose project")
        } else {
            ("task-tag-options", "Choose tags")
        };
        let tags = if project { vec![] } else { input_tags(&text) };
        let summary = if project {
            if text.trim().is_empty() {
                "Inbox".to_owned()
            } else {
                text
            }
        } else if tags.is_empty() {
            if modal && width >= 148. {
                "Choose tags"
            } else {
                "Tags"
            }
            .to_owned()
        } else {
            tags.join(", ")
        };
        let ink = project.then(|| {
            let key = note::normalize(&summary).to_lowercase();
            self.tasks
                .view
                .projects
                .iter()
                .chain(self.tasks.index.layout.projects.iter())
                .find(|item| item.name.to_lowercase() == key)
                .map_or(0x89c0fa, |item| item.color)
        });
        let leading = || {
            if let Some(ink) = ink {
                dot(ink).into_any_element()
            } else {
                mask(icons::TAG, p.muted).size(px(14.)).into_any_element()
            }
        };
        let toggle =
            move |app: &mut AppView, _: &ClickEvent, w: &mut Window, cx: &mut Context<AppView>| {
                cx.stop_propagation();
                if app.current_task_field(owner) {
                    app.toggle_task_choices(kind, w, cx);
                }
            };
        let trigger = HitBox::default();
        let expanded = picker.is_some();
        // The modal buttons share their draft fields' focus handles and
        // local Undo, without accepting edits into an invisible text input.
        // Inline tags also offer direct comma-separated keyboard entry.
        let anchor = div()
            .relative()
            .children(form.focus_marker(focused))
            .min_w_0()
            .w_full()
            .h(px(FIELD_HEIGHT))
            .flex_shrink_0()
            .when(!modal, |el| {
                el.child(
                    field_frame(p, direct, false)
                        .size_full()
                        .gap(px(6.))
                        .pl(px(8.))
                        .when(!direct, |el| el.opacity(0.))
                        .child(leading())
                        .child(field_content(field.clone()).h_full().pt(px(2.)))
                        .when(direct, |el| {
                            el.child(
                                icon_button(id, format!("{label}  ⌥↓"), icons::CHEVRON, p)
                                    .aria_expanded(expanded)
                                    .on_click(cx.listener(toggle)),
                            )
                        }),
                )
            })
            .when(!direct, |el| {
                el.child(
                    Button::Outline
                        .control(id, label, p)
                        .when(modal, |el| el.track_focus(&field.focus_handle(cx)))
                        .aria_description(summary.clone())
                        .aria_expanded(expanded)
                        .tooltip(tip(format!("{summary}\n{label}  ⌥↓"), p))
                        .absolute()
                        .inset_0()
                        .occlude()
                        .h_full()
                        .gap(px(7.))
                        .border_color(rgb(if expanded || focused { p.ring } else { p.line }))
                        .child(leading())
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .when(!project && tags.is_empty(), |el| {
                                    el.text_color(rgb(p.muted))
                                })
                                .child(summary),
                        )
                        .when(tags.len() > 1, |el| el.child(count(tags.len(), p)))
                        .when(project, |el| {
                            el.child(div().h(px(14.)).w(px(1.)).bg(rgb(p.line)))
                        })
                        .child(
                            (if expanded {
                                icons::Direction::Up
                            } else {
                                icons::Direction::Down
                            })
                            .chevron(p.muted, px(12.)),
                        )
                        .on_click(cx.listener(toggle)),
                )
            })
            .child(trigger.measure());
        let Some(picker) = picker else { return anchor };
        let width = if project { 208. } else { width.max(208.) };
        anchor.child(self.choice_panel(picker, trigger, width, p, w, cx))
    }

    pub(super) fn choice_panel(
        &self,
        picker: &Choices,
        trigger: HitBox,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let kind = picker.kind;
        let field = &picker.search.field;
        let owner = field.entity_id();
        let panel = task_picker(width, p, w)
            .id(("task-draft-choices", owner))
            .role(Role::Group)
            .aria_label(kind.label())
            .overflow_y_scroll()
            .p(px(5.))
            .capture_key_down(cx.listener(Self::task_choice_key))
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(move |app, event: &MouseDownEvent, w, cx| {
                if !trigger.get().contains(&event.position)
                    && let Some(picker) = app.tasks.form.as_ref().and_then(|f| f.choices.as_ref())
                    && picker.search.field.entity_id() == owner
                    && !picker.search.field.read(cx).context_menu_open(cx)
                {
                    app.dismiss_task_choices(w, cx);
                }
            }))
            .child(
                field_content(field.clone())
                    .flex_none()
                    .h(px(metrics::FIELD))
                    .mb(px(4.))
                    .px(px(7.))
                    .pt(px(2.))
                    .border_b_1()
                    .border_color(rgb(p.line)),
            );
        let mut panel = menus::text_field_keys(panel, field);
        if picker.len() == 0 {
            let text = match kind {
                Field::Project => "No matching projects",
                Field::BlockedBy if !self.tasks.loaded || self.tasks.scanning => "Loading tasks…",
                Field::BlockedBy => "No matching open tasks",
                _ => "No matching tags",
            };
            panel = panel.child(div().p(px(7.)).text_color(rgb(p.muted)).child(text));
        } else {
            let host = cx.entity();
            let (row_height, limit) = if kind == Field::BlockedBy {
                (TASK_HEIGHT, 5)
            } else {
                (metrics::CONTROL, 7)
            };
            let height = px(row_height * picker.len().min(limit) as f32)
                .min((w.viewport_size().height - px(68.)).max(px(metrics::CONTROL)));
            let list = uniform_list("task-field-options", picker.len(), move |range, _, cx| {
                host.update(cx, |app, cx| {
                    let Some(picker) = app
                        .tasks
                        .form
                        .as_ref()
                        .and_then(|form| form.choices.as_ref())
                        .filter(|picker| picker.search.field.entity_id() == owner)
                    else {
                        return vec![];
                    };
                    range.filter_map(|row| option(picker, row, p, cx)).collect()
                })
            })
            .track_scroll(&picker.scroll)
            .w_full()
            .h(height);
            panel = panel.child(
                div()
                    .id("task-choice-list")
                    .role(Role::ListBox)
                    .aria_label(kind.label())
                    .child(list),
            );
        }
        field_panel(panel)
    }
}
