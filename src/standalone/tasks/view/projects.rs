use super::super::{
    board::{Project, ProjectEdit},
    write::{ProjectRecovery, Write},
};
use super::*;

#[derive(Clone)]
struct DragProject(Project, Palette);

impl Render for DragProject {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.1;
        body(p)
            .flex()
            .items_center()
            .gap(px(7.))
            .px(px(10.))
            .h(px(30.))
            .rounded(px(metrics::CONTROL_RADIUS))
            .max_w(px(208.))
            .shadow_md()
            .bg(rgb(p.page))
            .border_1()
            .border_color(rgb(p.ring))
            .child(dot(self.0.color))
            .child(div().truncate().child(self.0.name.clone()))
    }
}

impl Tasks {
    /// Translate the insertion edge in the visible strip to a configured
    /// project. Hidden projects and the permanent first Inbox cannot be targets.
    fn project_drop(&self, source: &str, target: &str, after: bool) -> Option<ProjectEdit> {
        let visible = self
            .index
            .layout
            .projects
            .iter()
            .filter(|p| p.movable())
            .collect::<Vec<_>>();
        let from = visible.iter().position(|p| p.name == source)?;
        let insertion = visible.iter().position(|p| p.name == target)? + usize::from(after);
        let to = insertion - usize::from(from < insertion);
        (from != to).then(|| ProjectEdit::Reorder {
            name: source.to_owned(),
            target: visible[to].name.clone(),
        })
    }
}

impl AppView {
    pub(super) fn draggable_project(
        &self,
        el: Stateful<Div>,
        project: &Project,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let target = project.name.clone();
        let bounds = HitBox::default();
        let marker = bounds.clone();
        el.relative()
            .child(bounds.measure())
            .on_drag(DragProject(project.clone(), p), |value, _, _, cx| {
                cx.new(|_| value.clone())
            })
            .drag_over::<DragProject>(move |el, _, w, _| {
                let edge = el.border_color(rgb(p.accent));
                if w.mouse_position().x < marker.get().center().x {
                    edge.border_l_2()
                } else {
                    edge.border_r_2()
                }
            })
            .on_drop(cx.listener(move |app, drag: &DragProject, w, cx| {
                let after = w.mouse_position().x >= bounds.get().center().x;
                if let Some(edit) = app.tasks.project_drop(&drag.0.name, &target, after) {
                    app.write_task(Write::Project(edit), LayoutChange::default(), w, cx);
                }
                cx.stop_propagation();
            }))
    }

    pub(super) fn project_warning(
        &self,
        recovery: &ProjectRecovery,
        p: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let remaining = match recovery.remaining() {
            0 => "Only board settings remain.".to_owned(),
            1 => "1 task remains.".to_owned(),
            n => format!("{n} tasks remain."),
        };
        let detail = format!("{remaining} {}", recovery.error);
        div()
            .id("project-recovery")
            .role(Role::Alert)
            .aria_label(recovery.title())
            .flex()
            .flex_col()
            .mx(px(14.))
            .mb(px(6.))
            .gap(px(4.))
            .p(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(p.line))
            .child(
                div()
                    .text_color(rgb(p.error))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(recovery.title()),
            )
            .child(
                div()
                    .id("project-recovery-error")
                    .min_w_0()
                    .line_clamp(2)
                    .tooltip(tip(detail.clone(), p))
                    .child(detail),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(4.))
                    .child(
                        Button::Primary
                            .control("project-retry", "Retry remaining", p)
                            .child("Retry remaining")
                            .on_click(cx.listener(|app, _, w, cx| app.retry_project(w, cx))),
                    )
                    .when_some(recovery.pending().first().cloned(), |row, path| {
                        row.child(
                            Button::Ghost
                                .control("project-review-note", "Open note", p)
                                .tooltip(tip(path.display().to_string(), p))
                                .child("Open note")
                                .on_click(cx.listener(move |app, _, w, cx| {
                                    app.request_note_at(path.clone(), true, None, w, cx);
                                })),
                        )
                    })
                    .child(
                        Button::Ghost
                            .control("project-dismiss", "Dismiss", p)
                            .child("Dismiss")
                            .on_click(cx.listener(|app, _, w, cx| app.dismiss_project(w, cx))),
                    ),
            )
    }
}
