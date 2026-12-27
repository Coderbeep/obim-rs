//! Board cards and the separate task, project and filter dialogs.
mod blockers;
mod choices;
mod editor;
use super::super::edit::{Field, Form};
use super::*;
use date_picker::DateAction;

use metrics::FIELD as FIELD_HEIGHT;

impl Form {
    // Measure the newly focused control after layout, including wrapping,
    // validation messages and workspace zoom. A subsequent manual scroll
    // must not snap back to the same control on every frame.
    fn focus_marker(&self, focused: bool) -> Option<impl IntoElement + use<>> {
        if !focused || !self.controls.reveal.replace(false) {
            return None;
        }
        let scroll = (!self.inline()).then(|| self.controls.scroll.clone());
        Some(
            canvas(
                move |bounds, w, _| {
                    let Some(scroll) = scroll else {
                        w.request_autoscroll(bounds);
                        return;
                    };
                    let area = scroll.bounds();
                    let delta = if bounds.top() < area.top() {
                        area.top() - bounds.top()
                    } else if bounds.bottom() > area.bottom() {
                        area.bottom() - bounds.bottom()
                    } else {
                        return;
                    };
                    let offset = scroll.offset() + point(px(0.), delta);
                    scroll.set_offset(offset);
                    w.request_animation_frame();
                },
                |_, _, _, _| (),
            )
            .absolute()
            .inset_0(),
        )
    }
}

// A deferred child escapes the lane's scroll mask. An attached anchor flips
// above the field near the window edge and follows the field while scrolling.
fn field_panel(panel: impl IntoElement) -> Div {
    div().absolute().left_0().top_0().child(
        deferred(
            anchored()
                .position_mode(AnchoredPositionMode::Local)
                .anchor(Anchor::TopLeft)
                .attach(
                    Bounds::new(Point::default(), size(px(0.), px(FIELD_HEIGHT))),
                    Anchor::BottomLeft,
                )
                .offset(point(px(0.), px(metrics::POPOVER_GAP)))
                .snap_to_window_with_margin(px(metrics::VIEWPORT_INSET))
                .child(panel),
        )
        .with_priority(2),
    )
}

impl AppView {
    fn task_form_shell(&self, p: Palette, cx: &Context<Self>) -> Stateful<Div> {
        let form = self.tasks.form.as_ref().unwrap();
        let id = ("task-form", form.items[0].1.entity_id());
        let shell = if form.inline() {
            column()
                .id(id)
                .role(Role::Group)
                .aria_label(form.heading())
                .font_family(metrics::FONT)
                .text_color(rgb(p.text))
                .border_1()
                .border_color(rgb(p.line))
        } else {
            obim_native_editor::ui::dialog(id, form.heading(), p)
        };
        shell
            .text_size(px(metrics::BODY))
            .line_height(px(metrics::BODY_LINE))
            .bg(rgb(p.page))
            .capture_key_down(cx.listener(Self::task_date_key))
            .on_key_down(cx.listener(Self::form_key))
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
    }

    pub(super) fn inline_task_editor(
        &self,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let form = self.tasks.form.as_ref().unwrap();
        form.remember_focus(w, cx);
        let child = form.subtask();
        let indent = if child {
            (width - 166.).clamp(0., 24.)
        } else {
            0.
        };
        let padding = if child && width >= 216. { 12. } else { 8. };
        let available = (width - indent - 2. * padding - 2.).max(0.);
        let card = self
            .task_form_shell(p, cx)
            .relative()
            .occlude()
            .cursor_default()
            .w_full()
            .flex_shrink_0()
            .gap(px(8.))
            .p(px(padding))
            .rounded(px(9.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .when_some(form.recovery_target(), |el, target| {
                el.child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(metrics::DETAIL))
                        .truncate()
                        .child(format!("{}, {target}", form.heading())),
                )
            })
            .child(self.task_editor_fields(available, p, w, cx));
        let card = self
            .task_form_actions(card, available, p, w, cx)
            .when(self.busy, |el| {
                el.child(div().absolute().inset_0().occlude())
            });
        div()
            .w_full()
            .min_w_0()
            .pl(px(indent))
            .child(card)
            .into_any_element()
    }

    fn task_date_button(
        &self,
        key: Field,
        field: &Entity<PlainTextEditor>,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let selection = self
            .tasks
            .form
            .as_ref()
            .filter(|f| f.date_field == key)
            .and_then(|f| f.due_picker);
        let trigger = HitBox::default();
        let (id, label) = match key {
            Field::From => ("task-from-calendar", "Choose start date  ⌥↓"),
            Field::Through => ("task-through-calendar", "Choose end date  ⌥↓"),
            _ => ("task-due-calendar", "Choose due date  ⌥↓"),
        };
        let owner = field.entity_id();
        let selected = date_input::input_date(field.read(cx).input.text().trim());
        let calendar_button = date_picker::trigger(id, label, selected, selection.is_some(), p)
            .on_click(cx.listener(move |app, _, w, cx| {
                if app.current_task_field(owner) {
                    app.toggle_task_date(key, w, cx);
                }
            }));
        let anchor = div()
            .relative()
            .flex_shrink_0()
            .child(calendar_button)
            .child(trigger.measure());
        let Some(day) = selection else { return anchor };
        let grid = date_picker::month_grid(day, p, |action| {
            cx.listener(move |app, _, w, cx| {
                if !app.current_task_field(owner) {
                    return;
                }
                let form = app.tasks.form.as_mut().unwrap();
                if form.date_field != key || form.due_picker != Some(day) {
                    return;
                }
                match action {
                    DateAction::Choose(date) => {
                        let clear = key == Field::Due && Some(date) == selected;
                        app.fill_task_date((!clear).then_some(date), w, cx)
                    }
                    DateAction::Browse(date) => {
                        form.due_picker = Some(date);
                        cx.notify();
                    }
                }
            })
        });
        let panel = task_picker(254., p, w)
            .id("task-due-picker")
            .role(Role::Group)
            .aria_label(label)
            .p(px(4.))
            .overflow_y_scroll()
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                if !trigger.get().contains(&event.position)
                    && let Some(form) = &mut app.tasks.form
                    && form.date_field == key
                    && form
                        .items
                        .iter()
                        .any(|(_, field)| field.entity_id() == owner)
                {
                    form.due_picker = None;
                    cx.notify();
                }
            }))
            .child(grid)
            .when(key == Field::Due, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_between()
                        .mt(px(4.))
                        .pt(px(4.))
                        .border_t_1()
                        .border_color(rgb(p.line))
                        .children(
                            [("Today", Some(0)), ("Tomorrow", Some(1)), ("Clear", None)]
                                .into_iter()
                                .enumerate()
                                .map(|(i, (name, days))| {
                                    Button::Ghost
                                        .text(("set-due", i), name, p)
                                        .px(px(6.))
                                        .text_size(px(metrics::DETAIL))
                                        .on_click(cx.listener(move |app, _, w, cx| {
                                            if app.current_task_field(owner)
                                                && app.tasks.form.as_ref().is_some_and(|form| {
                                                    form.date_field == key
                                                        && form.due_picker == Some(day)
                                                })
                                            {
                                                app.fill_task_date(
                                                    days.map(|n| {
                                                        note::today() + chrono::Days::new(n)
                                                    }),
                                                    w,
                                                    cx,
                                                );
                                            }
                                        }))
                                }),
                        ),
                )
            });
        anchor.child(field_panel(panel))
    }

    pub(super) fn task_dialog(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let form = self.tasks.form.as_ref().unwrap();
        let reschedule = form.kind() == Field::Due;
        let editor = form.kind() == Field::Title;
        // A 390 × 558 window at 150% zoom still fits all the basic
        // controls. Spend less room on vertical chrome before scrolling.
        let short = editor && zoom::base(w.viewport_size().height) < 420.;
        let margin = if editor || reschedule { 32. } else { 22. };
        let width = (zoom::base(w.viewport_size().width) - margin).clamp(
            1.,
            if editor {
                480.
            } else if reschedule {
                384.
            } else {
                456.
            },
        );
        let padding = if width < 330. { 12. } else { 18. };
        let available = (width - 2. * padding - 2.).max(0.);
        let frame = self
            .task_form_shell(p, cx)
            .p(px(padding))
            .when(short, |el| el.py(px(8.)))
            .gap(px(if short { 7. } else { 12. }))
            .rounded(px(14.))
            .w(px(width))
            .max_h((w.viewport_size().height - px(if short { 16. } else { margin })).max(px(1.)))
            .overflow_hidden()
            .child(
                row()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(16.))
                            .child(form.heading()),
                    )
                    .child(
                        icon_button("dismiss-task", "Cancel  Esc", CLOSE, p)
                            .on_click(cx.listener(|app, _, w, cx| app.close_task_form(w, cx))),
                    ),
            );
        let mut content = column()
            .id(("task-form-body", form.items[0].1.entity_id()))
            .gap(px(12.))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&form.controls.scroll);
        if editor
            && !form.stale(self)
            && let Some(message) = &self.tasks.index.layout_error
        {
            let owner = form.items[0].1.entity_id();
            content = content.child(
                error_message("task-layout-warning", message.clone(), p)
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(4.))
                    .child("You can still save the note. The board order will stay unchanged.")
                    .child(
                        row().flex_wrap().gap(px(6.)).children(
                            [
                                (
                                    "reveal-task-layout",
                                    "Reveal configuration file",
                                    &form.controls.reveal_layout,
                                    true,
                                ),
                                (
                                    "reload-task-layout",
                                    "Reload layout",
                                    &form.controls.reload_layout,
                                    false,
                                ),
                            ]
                            .into_iter()
                            .map(|(id, label, focus, reveal)| {
                                focus_button(Button::Ghost.text(id, label, p), focus, p, w)
                                    .on_click(cx.listener(move |app, _, w, cx| {
                                        app.task_layout_help(owner, reveal, w, cx);
                                    }))
                            }),
                        ),
                    ),
            );
        }
        if form.subtask() || form.calendar.is_some() {
            content = content.child(
                div()
                    .flex_shrink_0()
                    .truncate()
                    .text_color(rgb(p.muted))
                    .child(form.task.as_ref().map_or_else(
                        || "Create a workspace task for the selected day.".to_owned(),
                        |task| task.fields.title.clone(),
                    )),
            );
        }
        if editor || form.subtask() {
            content = content.child(self.task_editor_fields(available, p, w, cx));
        } else {
            for (key, _) in &form.items {
                content = content.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(metrics::DETAIL))
                                .child(div().font_weight(FontWeight::MEDIUM).child(key.label()))
                                .when(*key == Field::Through, |el| {
                                    el.child(
                                        div()
                                            .truncate()
                                            .text_color(rgb(p.muted))
                                            .child("Leave blank for one day"),
                                    )
                                }),
                        )
                        .child(self.task_input(*key, p, w, cx)),
                );
            }
        }
        if reschedule && let Some(calendar) = &form.calendar {
            let selected = form.selected_date(cx);
            let owner = form.items[0].1.entity_id();
            let month = form
                .due_picker
                .or_else(|| {
                    calendar
                        .month
                        .filter(|(before, _)| *before == selected)
                        .map(|(_, day)| day)
                })
                .or(selected)
                .unwrap_or_else(|| self.calendar_day());
            let grid = date_picker::month_grid_with_selection(
                month,
                form.due_picker.or(selected),
                p,
                |action| {
                    cx.listener(move |app, _, w, cx| {
                        if !app.current_task_field(owner) {
                            return;
                        }
                        let form = app.tasks.form.as_mut().unwrap();
                        match action {
                            DateAction::Choose(day) => {
                                app.fill_task_date((Some(day) != selected).then_some(day), w, cx);
                            }
                            DateAction::Browse(day) => {
                                if form.due_picker.is_some() {
                                    form.due_picker = Some(day);
                                } else if let Some(calendar) = &mut form.calendar {
                                    calendar.month = Some((selected, day));
                                }
                                cx.notify();
                            }
                        }
                    })
                },
            );
            content = content.child(
                div()
                    .id("reschedule-calendar")
                    .role(Role::Group)
                    .aria_label("Choose a due date")
                    .flex_shrink_0()
                    .border_1()
                    .rounded(px(8.))
                    .border_color(rgb(if form.due_picker.is_some() {
                        p.ring
                    } else {
                        p.line
                    }))
                    .child(grid)
                    .child(
                        div()
                            .text_size(px(metrics::CAPTION))
                            .text_center()
                            .text_color(rgb(p.muted))
                            .pb(px(4.))
                            .child(if form.due_picker.is_some() {
                                "Arrow keys to move, Return to select"
                            } else {
                                "Tab to browse dates"
                            }),
                    ),
            );
        }
        if let Some(name) = &form.rename {
            let count = self
                .tasks
                .view
                .projects
                .iter()
                .find(|p| p.name == *name)
                .map_or(0, |p| p.usage);
            let detail = match count {
                0 => "This project is empty.".into(),
                1 => "This changes the project in 1 task. Unsaved edits stay in the draft.".into(),
                _ => format!(
                    "This changes the project in {count} tasks, including completed and cancelled tasks. Unsaved edits stay in drafts."
                ),
            };
            content = content.child(muted(detail, p).flex_shrink_0());
        }
        let content = self.task_form_actions(frame.child(content), available, p, w, cx);
        backdrop()
            .when(
                (form.calendar.is_some() || editor)
                    && !self.busy
                    && form.due_picker.is_none()
                    && form.choices.is_none()
                    && !self.tasks.field_menu_open(cx),
                |el| {
                    el.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, _, w, cx| {
                            app.close_task_form(w, cx);
                            cx.stop_propagation();
                        }),
                    )
                },
            )
            .justify_center()
            .child(content)
            .when(self.busy, |el| {
                el.child(div().absolute().inset_0().occlude())
            })
    }

    pub(in crate::standalone::tasks) fn task_layout_help(
        &mut self,
        owner: EntityId,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tasks.index.layout_error.is_none()
            || !self.current_task_field(owner)
            || !self.tasks.form.as_ref().is_some_and(Form::modal_editor)
        {
            return;
        }
        if !reveal {
            self.tasks.error = None;
            self.refresh_tasks(w, cx);
        } else if let Some(folder) = &self.explorer.folder {
            match folder.task_layout_path() {
                Ok(path) => cx.reveal_path(&path),
                Err(_) => {
                    self.tasks.error = Some(
                        "Could not locate .todo/taskboard.json. Reload the layout to check again."
                            .into(),
                    );
                    cx.notify();
                }
            }
        }
    }

    fn current_task_field(&self, owner: EntityId) -> bool {
        !self.busy
            && self.tasks.form.as_ref().is_some_and(|form| {
                !form.stale(self)
                    && form
                        .items
                        .iter()
                        .any(|(_, field)| field.entity_id() == owner)
            })
    }

    fn task_form_actions(
        &self,
        mut content: Stateful<Div>,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let form = self.tasks.form.as_ref().unwrap();
        let reschedule = form.kind() == Field::Due;
        let stale = form.stale(self);
        let issue = form.validation(cx, self.tasks.error.is_some());
        let invalid = form.submit_issue(cx);
        if let Some((_, text)) = issue {
            content = content.child(error_message("task-validation", text, p));
        }
        if stale {
            content = content.child(
                error_message(
                    "stale-calendar-task",
                    if form.vacated.is_some() && form.is_inline_create() {
                        "This column is unavailable. Copy your draft or cancel to continue."
                    } else if form.vacated.is_some() {
                        "This task changed or left the view. Copy your draft or cancel to continue."
                    } else {
                        "The workspace changed. Saving is blocked. Copy this draft before discarding it."
                    },
                    p,
                )
                .track_focus(&form.controls.recovery)
                .text_size(px(metrics::BODY)),
            );
        }
        if let Some(error) = &self.tasks.error
            && !issue.is_some_and(|(_, message)| message == error)
        {
            content = content
                .child(error_message("task-error", error.clone(), p).text_size(px(metrics::BODY)));
        }
        let submit = if self.busy {
            "Saving…"
        } else {
            match form.kind() {
                Field::Project if form.rename.is_some() => "Rename project",
                Field::Project => "Create project",
                Field::From => "Apply dates",
                Field::Filter => "Save filter",
                Field::Subtask => "Add subtask",
                Field::Due => "Save date",
                _ if form.task.is_some() => "Save changes",
                _ => "Add task",
            }
        };
        let task = matches!(form.kind(), Field::Title | Field::Subtask);
        // Keep Add blocker readable on a single-column board. Shorten
        // the adjacent action before falling back to an icon-only toggle.
        let inline = form.inline() && !form.subtask();
        let compact = task && (width < 196. || (inline && width < 291.));
        let short = if compact && !self.busy && form.task.is_some() && !form.subtask() {
            "Save"
        } else if compact && !self.busy && width < 156. {
            "Add"
        } else {
            submit
        };
        let owner = form.items[0].1.entity_id();
        content.child(
            div()
                .flex()
                .flex_shrink_0()
                .justify_end()
                .items_center()
                .gap(px(if compact || form.subtask() { 4. } else { 8. }))
                .when(task, |el| {
                    el.border_t_1()
                        .border_color(rgb(p.line))
                        .pt(px(8.))
                        .text_size(px(metrics::DETAIL))
                })
                .flex_wrap()
                .when(inline && !stale, |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .child(self.blocker_toggle(width, p, w, cx)),
                    )
                })
                .when(stale, |el| {
                    let label = if form.controls.copied {
                        "Draft copied"
                    } else {
                        "Copy draft"
                    };
                    el.child(
                        focus_button(
                            Button::Ghost.text("copy-calendar-draft", label, p),
                            &form.controls.copy,
                            p,
                            w,
                        )
                        .on_click(cx.listener(|app, _, _, cx| app.copy_task_draft(cx))),
                    )
                })
                .when(reschedule && !stale, |el| {
                    el.child(
                        Button::Ghost
                            .text("clear-task-date", "Clear date", p)
                            .on_click(cx.listener(move |app, _, w, cx| {
                                if app.current_task_field(owner) {
                                    app.fill_task_date(None, w, cx);
                                }
                            })),
                    )
                })
                .child(
                    Button::Ghost
                        .text("cancel-form", "Cancel", p)
                        .when(task || stale, |el| {
                            focus_button(el, &form.controls.cancel, p, w)
                        })
                        .when(compact, |el| el.px(px(5.)))
                        .when(form.subtask(), |el| el.h(px(metrics::COMPACT)))
                        .on_click(cx.listener(|app, _, w, cx| app.close_task_form(w, cx))),
                )
                .when(!stale, |el| {
                    el.child(
                        Button::Primary
                            .action(
                                "save-task",
                                submit,
                                invalid.is_none() && !self.busy,
                                p,
                                cx.listener(move |app, _, w, cx| {
                                    if app.current_task_field(owner) {
                                        app.submit_task(w, cx);
                                    }
                                }),
                            )
                            .when(task, |el| {
                                el.track_focus(&form.controls.submit)
                                    .when(form.controls.submit.is_focused(w), |el| {
                                        el.border_2().border_color(rgb(p.ring))
                                    })
                            })
                            .when(compact, |el| el.px(px(6.)))
                            .when(form.subtask(), |el| el.h(px(metrics::COMPACT)))
                            .child(short)
                            .when(task && !self.busy && !compact, |el| {
                                el.child(div().ml(px(6.)).opacity(0.75).child("↵"))
                            })
                            .when_some(invalid, |el, message| el.aria_description(message)),
                    )
                }),
        )
    }
}
