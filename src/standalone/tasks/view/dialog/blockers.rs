//! A single disclosure for the uncommon case. The reason is independent
//! of the task links: completing a task never deletes an external blocker.
use super::*;

impl AppView {
    pub(super) fn blocker_toggle(
        &self,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let form = self.tasks.form.as_ref().unwrap();
        let owner = form.items[0].1.entity_id();
        let expanded = form.blockers.expanded;
        let n = form.blocker_count(cx);
        let label = match (expanded, n) {
            (true, _) => "Hide blockers".to_string(),
            (_, 0) => "Add blocker".to_string(),
            (_, 1) => "1 blocker".to_string(),
            _ => format!("{n} blockers"),
        };
        let compact = form.inline() && width < 238.;
        let color = if n > 0 { p.document().warning } else { p.muted };
        focus_button(
            Button::Ghost.control("task-blockers", label.clone(), p),
            &form.blockers.toggle,
            p,
            w,
        )
        .children(form.focus_marker(form.blockers.toggle.is_focused(w)))
        .tooltip(tip(label.clone(), p))
        .aria_expanded(expanded)
        .text_size(px(metrics::DETAIL))
        .text_color(rgb(color))
        .px(px(5.))
        .h(px(metrics::COMPACT))
        .when(compact, |el| el.w(px(metrics::COMPACT)))
        .child(mask(icons::BAN, color).size(px(14.)))
        .when(!compact, |el| el.child(label))
        .on_click(cx.listener(move |app, _, w, cx| {
            cx.stop_propagation();
            app.toggle_blockers(owner, w, cx);
        }))
    }

    fn link_task_button(&self, p: Palette, w: &Window, cx: &Context<Self>) -> Div {
        let form = self.tasks.form.as_ref().unwrap();
        let owner = form.items[0].1.entity_id();
        let trigger = HitBox::default();
        let picker = form
            .choices
            .as_ref()
            .filter(|picker| picker.kind == Field::BlockedBy);
        let anchor = div()
            .relative()
            .flex_shrink_0()
            .child(
                focus_button(
                    Button::Outline.control(
                        "task-link-prerequisite",
                        "Link a task that blocks this one",
                        p,
                    ),
                    &form.blockers.pick,
                    p,
                    w,
                )
                .children(form.focus_marker(form.blockers.pick.is_focused(w)))
                .h(px(FIELD_HEIGHT))
                .px(px(7.))
                .aria_expanded(picker.is_some())
                .text_size(px(metrics::DETAIL))
                .child(mask(icons::LINK, p.muted).size(px(14.)))
                .child("Link task")
                .on_click(cx.listener(move |app, _, w, cx| {
                    cx.stop_propagation();
                    if app.current_task_field(owner) {
                        app.toggle_task_choices(Field::BlockedBy, w, cx);
                    }
                })),
            )
            .child(trigger.measure());
        match picker {
            None => anchor,
            Some(picker) => anchor.child(self.choice_panel(picker, trigger, 338., p, w, cx)),
        }
    }

    pub(super) fn task_blockers(
        &self,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let form = self.tasks.form.as_ref().unwrap();
        let owner = form.items[0].1.entity_id();
        let links = &self.tasks.view.dependencies;
        let mut section = column().flex_shrink_0().gap(px(6.));
        if form.blockers.expanded {
            let labelled = !form.inline() && width >= editor::LABELLED;
            let indent = if labelled { editor::LABEL_INSET } else { 0. };
            let reason = self.task_input(Field::BlockedBy, p, w, cx);
            let button = self.link_task_button(p, w, cx);
            let fields = if width >= 247. {
                row()
                    .gap(px(6.))
                    .child(div().flex_1().min_w_0().child(reason))
                    .child(button)
            } else {
                column()
                    .gap(px(6.))
                    .child(reason)
                    .child(row().child(button))
            };
            section = if labelled {
                section.child(editor::property("Blocked by", p, fields))
            } else {
                section.child(muted("Blocked by", p)).child(fields)
            };
            for link in &form.blockers.links {
                let id = link.id;
                let target = link.selected.as_ref().or_else(|| links.get(id));
                let (title, detail) = match target {
                    Some(task) => {
                        let prefix = match task.status {
                            _ if !task.issues.is_empty() => "Check metadata, ",
                            Status::Cancelled => "Cancelled, ",
                            Status::Done => "Done, ",
                            Status::Open => "",
                        };
                        (
                            task.fields.title.clone(),
                            format!("{prefix}{}, {}", task.fields.project, task.path.display()),
                        )
                    }
                    None => (missing_label(links, id), id.to_string()),
                };
                let label = format!("{title}, {detail}");
                let icon = if links.satisfied(id) {
                    icons::CHECK
                } else {
                    icons::LINK
                };
                section = section.child(
                    row()
                        .id(SharedString::from(format!("dependency-{id}")))
                        .role(Role::Group)
                        .ml(px(indent))
                        .aria_label(label.clone())
                        .tooltip(tip(label.clone(), p))
                        .flex_shrink_0()
                        .gap(px(7.))
                        .py(px(4.))
                        .pl(px(8.))
                        .pr(px(4.))
                        .rounded(px(7.))
                        .bg(rgb(p.fill))
                        .child(mask(icon, p.muted).size(px(14.)))
                        .child(
                            column()
                                .flex_1()
                                .child(div().truncate().child(title))
                                .child(muted(detail, p).truncate()),
                        )
                        .child(
                            focus_button(
                                icon_button(
                                    SharedString::from(format!("unlink-{id}")),
                                    format!("Remove dependency on {label}"),
                                    CLOSE,
                                    p,
                                ),
                                &link.remove,
                                p,
                                w,
                            )
                            .children(form.focus_marker(link.remove.is_focused(w)))
                            .on_click(cx.listener(
                                move |app, _, w, cx| {
                                    cx.stop_propagation();
                                    app.remove_prerequisite(owner, id, w, cx);
                                },
                            )),
                        ),
                );
            }
            if form.blockers.pending().any(|(_, task)| task.id.is_none()) {
                section = section.child(
                    muted("Saving adds a stable ID to each newly linked task.", p).ml(px(indent)),
                );
            }
        }
        if !form.inline() {
            section = section.child(row().child(self.blocker_toggle(width, p, w, cx)));
        }
        section
    }
}
