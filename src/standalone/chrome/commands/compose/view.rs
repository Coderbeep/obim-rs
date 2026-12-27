use super::*;

impl AppView {
    fn cancel_compose(&mut self, owner: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        if !self.busy
            && self.chrome.sheet.as_ref().is_some_and(|s| {
                s.field.entity_id() == owner
                    && !s.field.read(cx).input.held()
                    && !s.field.read(cx).context_menu_open(cx)
            })
        {
            self.dismiss_commands(w, cx);
        }
    }

    pub(in crate::standalone::chrome::commands) fn compose_layer(
        &self,
        sheet: &Sheet,
        body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let owner = sheet.field.entity_id();
        let size = w.viewport_size();
        let width = (zoom::base(size.width) - 24.).clamp(182., 488.);
        let narrow = width < 330.;
        let title = "Extract selection to note";
        let target = format!("Beside {}", self.command_file_name());
        let value = sheet.field.read(cx).input.text();
        let problem = if !sheet.current(self) {
            Some("The workspace or note changed. Close this dialog and try again.".into())
        } else {
            sheet
                .workspace_notice
                .clone()
                .or_else(|| Sheet::note_name_error(&value))
        };
        let enabled = sheet.accepts_compose(self, cx)
            && !value.trim().is_empty()
            && Sheet::note_name_error(&value).is_none();
        let card = dialog("compose-note", title, p)
            .w(px(width))
            .max_h(px((zoom::base(size.height) - 24.).max(96.)))
            .overflow_y_scroll()
            .track_scroll(&sheet.settings_scroll)
            .p(px(if narrow { 12. } else { 18. }))
            .gap(px(12.))
            .text_size(px(metrics::BODY))
            .line_height(px(metrics::BODY_LINE))
            .when(self.busy, |el| {
                el.capture_key_down(|_, _, cx| cx.stop_propagation())
            })
            .when(!self.busy, |el| menus::text_field_keys(el, &sheet.field))
            .on_key_down(cx.listener(move |app, event: &KeyDownEvent, w, cx| {
                let key = event.keystroke.key.as_str();
                let m = event.keystroke.modifiers;
                if !matches!(key, "enter" | "escape" | "tab") {
                    return;
                }
                if !event.is_held {
                    match key {
                        "escape" => app.cancel_compose(owner, w, cx),
                        "enter" if !m.control && !m.platform && !m.shift && !m.function => {
                            app.compose_submit(owner, m.alt, w, cx)
                        }
                        _ => {}
                    }
                }
                cx.stop_propagation();
            }))
            .child(
                column()
                    .flex_shrink_0()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        muted(target.clone(), p)
                            .id("compose-path")
                            .truncate()
                            .tooltip(tip(target, p)),
                    ),
            )
            .child(
                labeled_field("compose-field", "Note name", true, problem.is_some(), p)
                    .w_full()
                    .h(px(36.))
                    .flex_shrink_0()
                    .px(px(9.))
                    .gap(px(8.))
                    .when(self.busy, |el| el.opacity(0.6))
                    .child(field_content(sheet.field.clone())),
            )
            .when_some(problem, |el, text| {
                el.child(error_message("compose-error", text, p))
            })
            .child(
                muted("The selection becomes a link. Undo keeps the new note.", p).flex_shrink_0(),
            )
            .child(
                row()
                    .flex_shrink_0()
                    .justify_end()
                    .gap(px(8.))
                    .when(!narrow, |el| {
                        el.child(muted("⌥↵  Also open", p).flex_1().truncate())
                    })
                    .child(
                        Button::Ghost
                            .action(
                                "compose-cancel",
                                "Cancel",
                                !self.busy,
                                p,
                                cx.listener(move |app, _, w, cx| app.cancel_compose(owner, w, cx)),
                            )
                            .aria_keyshortcuts("Escape")
                            .child("Cancel"),
                    )
                    .child(
                        Button::Primary
                            .action(
                                "compose-submit",
                                "Extract",
                                enabled,
                                p,
                                cx.listener(move |app, _, w, cx| {
                                    app.compose_submit(owner, false, w, cx)
                                }),
                            )
                            .aria_keyshortcuts("Enter Alt+Enter")
                            .aria_description("Option-Return also opens the note")
                            .child(if self.busy { "Working…" } else { "Extract" })
                            .when(!narrow, |el| el.child("↵")),
                    ),
            );
        // Keep the typed name when a click falls outside the dialog.
        body.child(backdrop().justify_center().child(card))
    }

    pub(in crate::standalone::chrome::commands) fn compose_notice(
        &self,
        body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(n) = self.chrome.composed.as_ref() else {
            return body;
        };
        if self.chrome.sheet_open()
            || self.explorer.picker_open()
            || self.external.reviewing()
            || self.calendar.modal()
            || self.explorer.switching()
            || !n.current(self)
        {
            return body;
        }
        let id = n.id;
        let width = (zoom::base(w.viewport_size().width) - 24.).clamp(180., 410.);
        let count = usize::from(self.undoable_day(cx).is_some())
            + usize::from(
                self.chrome
                    .export
                    .has_notice(cx.background_executor().now()),
            )
            + usize::from(!self.chrome.articles.is_empty());
        let title = "Created linked note";
        let path = n.note.path.display().to_string();
        let open = Button::Outline
            .text("open-composed", "Open", p)
            .aria_label(format!("Open {path}"))
            .on_click(cx.listener(move |app, _, w, cx| app.visit_composed(id, w, cx)));
        body.child(
            notice("composed", format!("{title}. {path}"), p)
                .right(px(12.))
                .bottom(px(40. + 80. * count as f32))
                .w(px(width))
                .p(px(12.))
                .when(width < 270., |el| el.flex_col().items_start())
                .child(notice_message(
                    title,
                    muted(path.clone(), p)
                        .id("composed-path")
                        .truncate()
                        .tooltip(tip(path, p)),
                ))
                .child(open),
        )
    }
}
