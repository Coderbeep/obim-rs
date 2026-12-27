use super::*;
use crate::standalone::menus;

const OPERATOR_WIDTH: f32 = 66.;

impl AppView {
    fn filter_control(
        &self,
        picker: &Picker,
        control: &Control,
        pos: (usize, usize),
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        use EditRule::*;
        let action = control.action.clone();
        let icon = match action {
            Remove(_) => Some(CLOSE),
            Delete(_) => Some(icons::TRASH),
            Property(None) => Some(PLUS),
            Save => Some(icons::FILE_TEXT),
            Clear => Some(CLOSE),
            Range | Due(_) => Some(CALENDAR),
            Quick => Some(icons::FILTER),
            _ => None,
        };
        let narrow = matches!(action, Remove(_) | Delete(_));
        let field = matches!(action, Property(Some(_)) | Operator(_) | Values(_));
        let color = if matches!(action, Delete(_) | Clear) {
            p.error
        } else {
            p.text
        };
        let emphasis = if matches!(action, Delete(_) | Clear) {
            Button::Danger
        } else {
            Button::Ghost
        };
        let button = rule_control(
            emphasis.control(
                ("task-filter-option", pos.0 * 5 + pos.1),
                control.title.clone(),
                p,
            ),
            field && !matches!(action, Operator(_)),
            picker.cursor == pos,
            control.checked,
            p,
        )
        .tooltip(tip(control.title.clone(), p))
        .gap(px(4.))
        .when(narrow, |el| el.w(px(metrics::COMPACT)))
        .when(!narrow, |el| el.px(px(5.)).flex_1())
        .when(matches!(action, Operator(_)), |el| {
            el.flex_none()
                .w(px(OPERATOR_WIDTH))
                .text_size(px(metrics::DETAIL))
                .text_color(rgb(p.muted))
        })
        .when(matches!(action, Property(Some(_))), |el| el.max_w(px(119.)))
        .when_some(icon, |el, icon| {
            el.child(mask(icon, if color == p.error { color } else { p.muted }).size(px(14.)))
        })
        .when(!narrow, |el| {
            el.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(control.label.clone()),
            )
        })
        .when(matches!(action, Property(_) | Values(_) | Quick), |el| {
            el.child(
                (if field {
                    icons::Direction::Down
                } else {
                    icons::Direction::Right
                })
                .chevron(p.muted, px(11.)),
            )
        })
        .when(control.checked == Some(true), |el| {
            el.child(mask(icons::CHECK, p.muted).size(px(14.)))
        })
        .on_click(cx.listener(move |app, _, w, cx| app.filter_edit(action.clone(), w, cx)));
        #[cfg(feature = "markdown-check")]
        let button = {
            let bounds = picker.bounds.clone();
            let title = control.title.clone();
            button.child(
                canvas(
                    move |b, _, _| {
                        bounds.borrow_mut().insert(title.clone(), b);
                    },
                    |_, _, _, _| (),
                )
                .absolute()
                .inset_0(),
            )
        };
        button
    }

    pub(in crate::standalone::tasks::view::overlay) fn task_filters_panel(
        &self,
        picker: &Picker,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "markdown-check")]
        picker.bounds.borrow_mut().clear();
        let anchor = self.tasks.anchors.filter.bottom_right();
        let screen = w.viewport_size();
        let width = (screen.width - px(metrics::VIEWPORT_INSET) * 2.)
            .max(px(1.))
            .min(px(if picker.page == Page::Rules {
                392.
            } else {
                295.
            }));
        let top = anchor
            .y
            .min((screen.height - px(146.)).max(px(metrics::VIEWPORT_INSET)));
        let at = point(anchor.x, top);
        let rows = picker.visible.len();
        let row_height = if picker.page == Page::Rules { 36. } else { 32. };
        let height = (screen.height - top - px(67.))
            .max(px(40.))
            .min(px(row_height * rows.clamp(1, 12) as f32));
        let mut panel = rule_panel("task-filter-rules", "Task filters", &self.tasks.focus, p)
            .w(width)
            .on_key_down(cx.listener(Self::filter_rule_key))
            .on_mouse_down_out(cx.listener(|app, _: &MouseDownEvent, w, cx| {
                app.tasks.close_popup();
                app.focus_tasks(w, cx);
                w.prevent_default();
                cx.stop_propagation();
            }));
        let mut header = row()
            .h(px(32.))
            .w_full()
            .flex_shrink_0()
            .gap(px(5.))
            .px(px(4.))
            .text_size(px(metrics::DETAIL))
            .text_color(rgb(p.muted))
            .font_weight(FontWeight::MEDIUM)
            .border_b_1()
            .border_color(rgb(p.line));
        if picker.page != Page::Rules {
            header = header.child(
                arrow_button(
                    "back-to-filters",
                    "Back to filters",
                    false,
                    true,
                    p,
                    cx.listener(|app, _, w, cx| app.filter_edit(EditRule::Back, w, cx)),
                )
                .w(px(23.))
                .h(px(metrics::CONTROL)),
            );
        }
        if let Some((field, _)) = &picker.search {
            panel = menus::text_field_keys(panel, field);
            header = header.child(field_content(field.clone()).h(px(25.)));
        } else {
            let label = match picker.page {
                Page::Values { part, .. } => part.field_name(),
                _ => "Task filters",
            };
            header = header.child(div().flex_1().child(label));
        }
        if let Page::Values {
            part: Part::Property,
            has,
            ..
        } = picker.page
        {
            header = header.child(
                Button::Ghost
                    .control("yaml-operator", "Change YAML operator", p)
                    .h(px(22.))
                    .bg(rgb(p.fill))
                    .tooltip(tip("Switch YAML operator  Tab", p))
                    .child(if has { "Has" } else { "Without" })
                    .on_click(cx.listener(|app, _, w, cx| {
                        app.filter_edit(EditRule::Operator(Part::Property), w, cx)
                    })),
            );
        }
        if picker.page == Page::Rules {
            header = header.child(
                Button::Ghost
                    .control("close-filter-rules", "Close filters", p)
                    .h(px(22.))
                    .child("Done")
                    .on_click(cx.listener(|app, _, w, cx| app.filter_edit(EditRule::Back, w, cx))),
            );
        }
        panel = panel.child(header);
        if rows == 0 {
            panel = panel.child(
                div()
                    .text_color(rgb(p.muted))
                    .p(px(8.))
                    .child("No matching options"),
            );
        } else {
            let host = cx.entity();
            panel = panel.child(
                uniform_list("task-filter-choices", rows, move |range, _, cx| {
                    host.update(cx, |app, cx| {
                        let Some(Popup {
                            panel: Panel::Rules(picker),
                            ..
                        }) = &app.tasks.popup
                        else {
                            return Vec::new();
                        };
                        range
                            .filter_map(|row| {
                                picker.row(row).map(|items| {
                                    div()
                                        .h(px(row_height))
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.))
                                        .when(matches!(items[0].action, EditRule::Clear), |el| {
                                            el.border_t_1().border_color(rgb(p.line))
                                        })
                                        .children(items.iter().enumerate().flat_map(|(i, item)| {
                                            // Priority has a fixed operator, so it needs no tab stop.
                                            let fixed = matches!(
                                                item.action,
                                                EditRule::Values(Part::Priority)
                                            )
                                            .then(|| {
                                                div()
                                                    .flex_none()
                                                    .w(px(OPERATOR_WIDTH))
                                                    .pl(px(6.))
                                                    .text_size(px(metrics::DETAIL))
                                                    .text_color(rgb(p.muted))
                                                    .child("is")
                                                    .into_any_element()
                                            });
                                            let button =
                                                app.filter_control(picker, item, (row, i), p, cx);
                                            fixed.into_iter().chain([button.into_any_element()])
                                        }))
                                })
                            })
                            .collect()
                    })
                })
                .w_full()
                .h(height)
                .track_scroll(&picker.scroll),
            );
        }
        deferred(
            anchored()
                .position(at)
                .anchor(Anchor::TopRight)
                .offset(point(px(0.), px(metrics::POPOVER_GAP)))
                .snap_to_window_with_margin(px(metrics::VIEWPORT_INSET))
                .child(panel),
        )
        .with_priority(2)
        .into_any_element()
    }
}
