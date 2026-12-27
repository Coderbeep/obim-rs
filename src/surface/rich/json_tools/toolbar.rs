use super::*;

impl PlainTextEditor {
    pub(in crate::surface) fn json_toolbar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let state = self.markdown.as_ref()?;
        let tools = state.json.as_ref()?;
        let p = state.palette;
        let chrome = ui::Palette::for_dark(p.dark);
        let (icon, color, label, error) = match tools.data.as_deref() {
            None => (icons::CODE, p.muted, "Checking JSON…".to_string(), None),
            Some(Ok(_)) => (icons::CHECK, p.italic, "Valid JSON".to_string(), None),
            Some(Err(error)) => (
                icons::BAN,
                p.bold,
                format!("Invalid JSON on line {}", error.line + 1),
                Some(error),
            ),
        };
        let compact = self
            .viewport
            .borrow()
            .bounds
            .is_some_and(|b| zoom::base(b.size.width) < 435.);
        let mut status = div()
            .id("json-status")
            .flex()
            .min_w_0()
            .flex_grow(1.)
            .flex_basis(px(136.))
            .items_center()
            .gap(px(5.))
            .text_color(rgb(color))
            .child(icons::mask(icon, color).size(px(14.)))
            .child(div().min_w_0().truncate().child(label.clone()));
        if let Some(error) = error {
            let hint = format!("Go to error on line {}, {}", error.line + 1, error.message);
            status = status
                .role(Role::Button)
                .aria_label(hint.clone())
                .cursor_pointer()
                .tooltip(ui::tip(hint, chrome))
                .on_click(cx.listener(|s, _, w, cx| {
                    s.json_action(JsonAction::GoToError, w, cx);
                }))
                .when(!compact, |bar| {
                    bar.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(p.muted))
                            .child(error.message),
                    )
                });
        } else {
            status = status.role(Role::Status).aria_label(label);
        }
        let idle = !self.input.held() && tools.command.is_none();
        let edit = idle && tools.structure().is_some() && !self.input.session.is_read_only();
        let fold = idle && !state.large && tools.structure().is_some_and(|s| !s.folds.is_empty());
        let action = |id: &'static str,
                      name: &'static str,
                      hint: &'static str,
                      icon: Option<&'static [u8]>,
                      command: JsonAction,
                      enabled: bool| {
            let button = ui::tool_button(
                id,
                name,
                size(px(0.), px(ui::metrics::COMPACT)),
                p.inline_code,
                enabled,
                cx.listener(move |s, _, w, cx| {
                    s.json_action(command, w, cx);
                }),
            )
            .tooltip(ui::tip(hint, chrome))
            .px(px(6.));
            if let Some(icon) = icon {
                button.child(icons::mask(icon, p.ink).size(px(14.)))
            } else {
                button.child(name)
            }
        };
        Some(
            div()
                .id("json-tools")
                .role(Role::Group)
                .aria_label("JSON tools")
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(5.))
                .min_w_0()
                .w_full()
                .min_h(px(35.))
                .py(px(4.))
                .flex_wrap()
                .px(px(10.))
                .overflow_hidden()
                .bg(rgb(p.paper))
                .text_size(px(12.))
                .text_color(rgb(p.ink))
                .border_b_1()
                .border_color(rgb(p.rule))
                .child(status)
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(action(
                            "json-format",
                            "Format",
                            "Format JSON (Shift+Alt+F)",
                            None,
                            JsonAction::Format,
                            edit,
                        ))
                        .child(action(
                            "json-minify",
                            "Minify",
                            "Minify JSON (Shift+Alt+M)",
                            None,
                            JsonAction::Minify,
                            edit,
                        ))
                        .child(div().h(px(16.)).w(px(1.)).bg(rgb(p.rule)).mx(px(3.)))
                        .child(action(
                            "json-fold",
                            "Fold all",
                            "Fold all",
                            Some(icons::CHEVRONS_CLOSE),
                            JsonAction::FoldAll,
                            fold,
                        ))
                        .child(action(
                            "json-unfold",
                            "Unfold all",
                            "Unfold all",
                            Some(icons::EXPAND_ALL),
                            JsonAction::UnfoldAll,
                            fold,
                        )),
                )
                .into_any_element(),
        )
    }
}
