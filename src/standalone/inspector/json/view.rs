use super::*;
use accesskit::Role;

impl AppView {
    fn json_row(
        &self,
        position: usize,
        focused: bool,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let tree = self.inspector.json.as_ref()?;
        let data = tree.data.as_ref()?;
        let index = *tree.visible.get(position)?;
        let item = data.as_ref().as_ref().ok()?.nodes.get(index)?;
        let open = tree.expanded.contains(&item.id);
        let line = item.line + 1;
        let label = if item.label.is_empty() {
            "\"\"".to_string()
        } else {
            item.label
                .replace('\n', "\\n")
                .replace('\r', "\\r")
                .replace('\t', "\\t")
        };
        let indent = (12. * item.depth as f32).min((width - 166.).max(0.));
        let target = data.clone();
        let branch = data.clone();
        let button = super::super::view::branch_toggle(
            ("json-branch", index),
            &label,
            item.branch,
            open,
            p,
            cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                app.json_tree_action(&branch, Some(index), false, w, cx);
            }),
        );
        Some(
            row()
                .id(("json-entry", index))
                .role(Role::TreeItem)
                .aria_label(format!("{label} line {line}, {}", item.kind))
                .aria_level(item.depth + 1)
                .when(item.branch, |el| el.aria_expanded(open))
                .tooltip(tip(format!("{label} (line {line})\n{}", item.preview), p))
                .w_full()
                .h(px(26.))
                .overflow_hidden()
                .pl(px(4. + indent))
                .pr(px(6.))
                .gap(px(5.))
                .rounded(px(6.))
                .cursor_pointer()
                .border_1()
                .border_color(transparent_black())
                .hover(move |el| el.bg(rgb(p.hover)))
                .when(focused && tree.cursor == Some(position), |el| {
                    el.aria_active_descendant()
                        .border_color(rgb(p.ring))
                        .bg(rgb(p.fill))
                })
                .on_click(cx.listener(move |app, _, w, cx| {
                    app.json_tree_action(&target, Some(index), true, w, cx)
                }))
                .child(button)
                .child(
                    div()
                        .max_w(px((width - indent - 100.) * 0.62))
                        .min_w_0()
                        .truncate()
                        .child(label),
                )
                .child(muted(item.preview.clone(), p).flex_1().min_w_0().truncate())
                .child(
                    muted(format!("L{line}"), p)
                        .flex_shrink_0()
                        .text_size(px(metrics::CAPTION)),
                ),
        )
    }

    pub(in crate::standalone::inspector) fn json_widget(
        &self,
        tree: &Tree,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let mut header = row()
            .h(px(dock::HEADER))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(7.))
            .child(mask(icons::CODE, p.muted))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::MEDIUM)
                    .child("JSON structure"),
            );
        let mut body = column()
            .id("json-structure")
            .relative()
            .role(Role::Tree)
            .aria_label("JSON structure")
            .min_h_0()
            .flex_1()
            .px(px(6.))
            .pb(px(8.))
            .overflow_hidden();
        match tree.data.as_deref() {
            None => {
                body = body.child(
                    div()
                        .p(px(12.))
                        .text_color(rgb(p.muted))
                        .child("Checking JSON…"),
                )
            }
            Some(Err(error)) => {
                let message = if error.message.starts_with("This JSON is too")
                    || error.message.starts_with("JSON tools")
                {
                    error.message
                } else {
                    "Fix the JSON syntax error to inspect its structure."
                };
                body = body.child(
                    column()
                        .p(px(16.))
                        .items_center()
                        .gap(px(6.))
                        .text_center()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child("No JSON structure"),
                        )
                        .child(div().text_color(rgb(p.muted)).child(message)),
                );
            }
            Some(Ok(info)) => {
                if info.nodes.iter().any(|node| node.branch) {
                    let all = info
                        .nodes
                        .iter()
                        .all(|n| !n.branch || tree.expanded.contains(&n.id));
                    let target = tree.data.clone().unwrap();
                    header = header.child(
                        icon_button(
                            "json-expand-all",
                            if all {
                                "Collapse structure"
                            } else {
                                "Expand structure"
                            },
                            if all {
                                icons::CHEVRONS_CLOSE
                            } else {
                                icons::EXPAND_ALL
                            },
                            p,
                        )
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.json_tree_action(&target, None, false, w, cx)
                        })),
                    );
                }
                let host = cx.entity();
                let focused = self.inspector.focus.is_focused(w);
                let list = uniform_list("json-items", tree.visible.len(), move |range, _, cx| {
                    host.update(cx, |app, cx| {
                        range
                            .filter_map(|pos| app.json_row(pos, focused, width, p, cx))
                            .collect()
                    })
                })
                .track_scroll(&tree.scroll)
                .flex_1()
                .min_h_0()
                .w_full();
                body = body.child(list).child(VerticalScrollbar::uniform(
                    "json-tree-scrollbar",
                    &tree.scroll,
                    p.dark(),
                ));
                if info.truncated {
                    body = body.child(
                        muted("Showing the first 1,500 nodes.", p)
                            .flex_shrink_0()
                            .p(px(5.)),
                    );
                }
            }
        }
        column()
            .size_full()
            .overflow_hidden()
            .bg(rgb(p.panel))
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(p.line))
            .child(header)
            .child(body)
    }
}
