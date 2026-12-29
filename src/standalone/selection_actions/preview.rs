//! The selection stays focused. The popover only changes the proposed edit.
use super::*;
use accesskit::Role;
use ui::{Button, Palette, column, metrics, row};

fn label(action: Action) -> &'static str {
    match action {
        Action::BulletList => "Bullets",
        Action::NumberedList => "Numbered",
        Action::Checklist => "Checklist",
        Action::Equation => "Display equation",
        Action::InlineMath => "Inline math",
        Action::Link => "Insert link",
        Action::Quote => "Quotation",
        Action::NewTask | Action::Extract => unreachable!(),
    }
}

impl AppView {
    fn choose_preview(
        &mut self,
        target: &Rc<Target>,
        action: Option<Action>,
        cx: &mut Context<Self>,
    ) {
        if let Some(offer) = self.selection_actions.as_mut()
            && Rc::ptr_eq(&offer.target, target)
            && offer.preview.is_some()
            && action.is_none_or(|a| offer.prepared.get(a).is_some())
        {
            offer.preview = action;
            cx.notify();
        }
    }

    pub(in crate::standalone) fn preview_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(offer) = &self.selection_actions else {
            return;
        };
        let Some(current) = offer.preview else { return };
        let target = offer.target.clone();
        if e.keystroke.modifiers != Modifiers::default() || !self.active_target(&target, w, cx) {
            return;
        }
        if marker::bounds(self.editor.read(cx), offer.prepared.actions.len()).is_none() {
            self.choose_preview(&target, None, cx);
            return;
        }
        let key = e.keystroke.key.as_str();
        match key {
            "escape" => self.choose_preview(&target, None, cx),
            "enter" => {
                if !e.is_held {
                    self.confirm_rewrite(&target, current, w, cx)
                }
            }
            _ if current.list() => {
                let rows = &offer.prepared.rewrites;
                let Some(i) = rows.iter().position(|p| p.action == current) else {
                    return;
                };
                let Some(i) = ui::segment_index(i, rows.len(), key) else {
                    return;
                };
                self.choose_preview(&target, Some(rows[i].action), cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(in crate::standalone) fn selection_preview(
        &self,
        id: EntityId,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let offer = self.selection_actions.as_ref()?;
        let action = offer.preview?;
        if offer.target.editor != id {
            return None;
        }
        let plan = offer.prepared.get(action)?;
        let at = marker::bounds(self.editor.read(cx), offer.prepared.actions.len())?;
        let margin = px(metrics::VIEWPORT_INSET);
        let width = (w.viewport_size().width - margin * 2.).min(px(356.));
        let height = (w.viewport_size().height - px(150.)).clamp(px(54.), px(205.));
        let lists = action.list() && offer.prepared.rewrites.len() > 1;
        let heading = if lists {
            "Format as list"
        } else {
            label(action)
        };
        let target = offer.target.clone();
        let close =
            move |app: &mut AppView,
                  _: &MouseDownEvent,
                  _: &mut Window,
                  cx: &mut Context<AppView>| app.choose_preview(&target, None, cx);
        let cancel = offer.target.clone();
        let accept = offer.target.clone();
        let mut panel = ui::popover(p)
            .id("selection-preview")
            .role(Role::Dialog)
            .aria_label(heading)
            .w(width)
            .gap(px(10.))
            .p(px(12.))
            .on_mouse_down_out(cx.listener(close))
            .child(
                row()
                    .justify_between()
                    .child(div().font_weight(FontWeight::MEDIUM).child(heading))
                    .child(ui::muted("Preview", p)),
            );
        if lists {
            let group = ui::segments("list-format", "List style", p).children(
                offer.prepared.rewrites.iter().map(|plan| {
                    let a = plan.action;
                    let target = offer.target.clone();
                    ui::segment(("selection-style", a as usize), label(a), action == a, p)
                        .flex_1()
                        .min_w_0()
                        .child(label(a))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.choose_preview(&target, Some(a), cx)
                        }))
                }),
            );
            panel = panel.child(group);
        }
        let mut preview = column()
            .id(("rewrite-output", action as usize))
            .w_full()
            .max_h(height)
            .overflow_scroll()
            .rounded(px(7.))
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.line))
            .p(px(10.))
            .gap(px(8.));
        if let Some(picture) = &plan.picture {
            let fitted = picture.fit(zoom::base(width) - 48., 100.);
            preview = preview.child(
                row()
                    .w_full()
                    .flex_shrink_0()
                    .justify_center()
                    .py(px(6.))
                    .child(
                        img(fitted.image)
                            .w(px(fitted.width))
                            .h(px(fitted.height))
                            .object_fit(ObjectFit::Contain),
                    ),
            );
        }
        let source = plan.source().trim_matches(['\r', '\n']).to_owned();
        preview = preview.child(
            div()
                .flex_shrink_0()
                .font_family("Menlo")
                .text_size(px(metrics::DETAIL))
                .line_height(px(19.))
                .text_color(rgb(if plan.picture.is_some() {
                    p.label
                } else {
                    p.text
                }))
                .child(source),
        );
        panel = panel.child(preview).child(
            row()
                .justify_end()
                .gap(px(6.))
                .child(Button::Ghost.text("cancel-rewrite", "Cancel", p).on_click(
                    cx.listener(move |app, _, _, cx| app.choose_preview(&cancel, None, cx)),
                ))
                .child(Button::Primary.text("accept-rewrite", "Apply", p).on_click(
                    cx.listener(move |app, _, w, cx| app.confirm_rewrite(&accept, action, w, cx)),
                )),
        );
        // Keep the selected source visible when there is room on either side.
        let above = at.top() > w.viewport_size().height - at.bottom();
        let (anchor, y) = if above {
            (Anchor::BottomRight, at.top() - px(6.))
        } else {
            (Anchor::TopRight, at.bottom() + px(6.))
        };
        let position = point(at.right(), y);
        Some(
            deferred(
                anchored()
                    .position(position)
                    .anchor(anchor)
                    .snap_to_window_with_margin(margin)
                    .child(panel),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}
