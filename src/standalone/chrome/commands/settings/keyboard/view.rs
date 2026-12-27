use super::*;

struct Controls<'a> {
    page: &'a Page,
    sheet: &'a Sheet,
    bindings: &'a Bindings,
    p: Palette,
    focused: bool,
    cx: &'a Context<'a, AppView>,
}

impl Controls<'_> {
    fn button(&self, action: Button, name: impl Into<SharedString>) -> Stateful<Div> {
        let p = self.p;
        let name = name.into();
        let recording = self.sheet.binding.is_some();
        let active = self.page.selected == Some(action);
        let disabled = recording
            || match action {
                Button::ResetAll => !self.bindings.has_overrides(),
                Button::Add(i) => self.bindings.values(&SHORTCUTS[i]).len() >= MAX,
                _ => false,
            };
        let owner = self.page.field.entity_id();
        ui::Button::Ghost
            .action(
                SharedString::from(format!("shortcut-{action:?}")),
                name.clone(),
                !disabled,
                p,
                self.cx.listener(move |app, _, w, cx| {
                    cx.stop_propagation();
                    if app
                        .chrome
                        .sheet
                        .as_ref()
                        .and_then(Sheet::shortcut_page)
                        .is_some_and(|page| page.field.entity_id() == owner)
                    {
                        app.shortcut_action(action, w, cx);
                    }
                }),
            )
            .when(active, |el| el.track_focus(&self.page.focus))
            .px_0()
            .rounded(px(6.))
            .text_size(px(metrics::DETAIL))
            .whitespace_nowrap()
            .border_1()
            .border_color(if active && (self.focused || recording) {
                rgb(p.ring)
            } else {
                rgba(0)
            })
            .when(active && recording, |el| el.opacity(1.))
            .when(!disabled, |el| el.tooltip(tip(name, p)))
    }

    fn binding(&self, action: Button) -> Div {
        let p = self.p;
        let i = action.item().unwrap();
        let title = label(i);
        let base = row().flex_shrink_0();
        if self.sheet.binding.is_some() && self.page.selected == Some(action) {
            return base
                .gap(px(3.))
                .flex_wrap()
                .child(
                    self.button(action, format!("Record shortcut for {title}"))
                        .bg(rgb(p.page))
                        .px(px(6.))
                        .child("Press keys…"),
                )
                .child(
                    ui::Button::Ghost
                        .control("cancel-shortcut", "Cancel recording", p)
                        .px(px(5.))
                        .rounded(px(6.))
                        .text_size(px(metrics::DETAIL))
                        .on_click(
                            self.cx
                                .listener(|app, _, w, cx| app.back_to_settings(w, cx)),
                        )
                        .child("Cancel"),
                );
        }
        let Button::Edit(_, slot) = action else {
            return base.child(
                self.button(action, format!("Add shortcut for {title}"))
                    .w(px(metrics::CONTROL))
                    .child(mask(icons::PLUS, p.muted).size(px(metrics::ICON))),
            );
        };
        let command = &SHORTCUTS[i];
        let Some(key) = self.bindings.values(command).get(slot) else {
            return base.child(
                self.button(action, format!("Edit {title} shortcut"))
                    .px(px(6.))
                    .text_color(rgb(p.muted))
                    .child("Unassigned"),
            );
        };
        let chord = display(key);
        let effective = self.bindings.effective_values(command).any(|k| k == key);
        let edit = if effective {
            format!("Edit {title} shortcut {chord}")
        } else {
            format!("{chord} is assigned to another command. Edit this default")
        };
        base.child(
            self.button(action, edit).px(px(2.)).child(
                keycap(chord.clone(), p).when(!effective, |el| el.line_through().opacity(0.6)),
            ),
        )
        .child(
            self.button(
                Button::Remove(i, slot),
                format!("Remove {chord} from {title}"),
            )
            .w(px(21.))
            .child(mask(icons::CLOSE, p.muted).size(px(12.))),
        )
    }

    fn row(&self, i: usize, narrow: bool) -> Stateful<Div> {
        let p = self.p;
        let command = &SHORTCUTS[i];
        let keys = self.bindings.values(command);
        let detail = match command.id {
            "search-files" => Some("File names and note contents."),
            "close-current-tab" => Some("Unsaved work is preserved."),
            "focus-mode" => Some("Press Escape twice to exit."),
            "zoom-in" => Some("Zoom shortcuts also apply to the focused PDF."),
            _ => None,
        };
        let stack =
            narrow || keys.len() > 3 || self.sheet.binding.as_ref().is_some_and(|ed| ed.item == i);
        let info = div()
            .min_w_0()
            .when(!stack, |el| el.flex_1())
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(20.))
                    .child(label(i)),
            )
            .when_some(detail, |el, text| {
                el.child(
                    div()
                        .text_size(px(metrics::DETAIL))
                        .line_height(px(17.))
                        .text_color(rgb(p.muted))
                        .child(text),
                )
            });
        let actions = row()
            .flex_wrap()
            .gap(px(4.))
            .when(!stack, |el| el.justify_end())
            .children((0..keys.len().max(1)).map(|slot| self.binding(Button::Edit(i, slot))))
            .child(self.binding(Button::Add(i)))
            .when(self.bindings.customized(command), |el| {
                el.child(
                    self.button(Button::Reset(i), format!("Reset {} to defaults", label(i)))
                        .px(px(5.))
                        .text_color(rgb(p.muted))
                        .child("Reset"),
                )
            });
        column()
            .id(("shortcut-row", i))
            .role(Role::Group)
            .aria_label(label(i))
            .justify_center()
            .min_h(px(56.))
            .py(px(12.))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .when(stack, |el| el.flex_col())
                    .when(!stack, |el| el.items_center())
                    .child(info)
                    .child(actions),
            )
            .when_some(
                self.sheet
                    .binding
                    .as_ref()
                    .filter(|ed| ed.item == i)
                    .and_then(|ed| ed.error.as_ref()),
                |el, msg| el.child(error(msg, p)),
            )
    }
}

fn error(message: &str, p: Palette) -> Stateful<Div> {
    error_message("shortcut-error", message.to_owned(), p)
        .line_height(px(17.))
        .pt(px(6.))
}

fn heading(title: &'static str, p: Palette) -> Div {
    div()
        .pt(px(17.))
        .pb(px(7.))
        .text_size(px(metrics::BODY))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p.muted))
        .child(title)
}

impl Page {
    pub(in crate::standalone::chrome::commands::settings) fn view(
        &self,
        app: &AppView,
        sheet: &Sheet,
        layout: &sections::SettingsLayout,
        p: Palette,
        w: &Window,
        cx: &Context<AppView>,
    ) -> Div {
        let focused = self.focus.is_focused(w);
        let controls = Controls {
            page: self,
            sheet,
            bindings: &app.chrome.bindings,
            p,
            focused,
            cx,
        };
        let narrow = layout.narrow;
        let margin = layout.inset;
        let tiny = zoom::base(w.viewport_size().width) < 380.;
        let search = query_field("shortcut-search", "Search shortcuts", true, p)
            .h(px(32.))
            .flex_1()
            .px(px(8.))
            .when(self.field.read(cx).has_focus(w), |el| {
                el.border_color(rgb(p.ring))
            })
            .bg(rgb(p.page))
            .rounded(px(8.))
            .child(field_content(self.field.clone()))
            .when(sheet.binding.is_some(), |el| {
                el.opacity(0.55).child(div().absolute().inset_0().occlude())
            });
        let toolbar = div()
            .flex_shrink_0()
            .px(px(margin))
            .child(
                row()
                    .gap(px(6.))
                    .child(menus::command_keys(search, &self.field, cx))
                    .child(
                        controls
                            .button(Button::ResetAll, "Reset all to defaults")
                            .px(px(6.))
                            .map(|el| {
                                if tiny {
                                    el.child(mask(icons::REFRESH, p.muted).size(px(15.)))
                                } else {
                                    el.child("Reset all to defaults")
                                }
                            }),
                    ),
            )
            .when_some(self.error.as_ref(), |el, msg| el.child(error(msg, p)));
        let mut list = div()
            .id("command-choices")
            .role(Role::Group)
            .aria_label("Keyboard shortcuts")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&sheet.settings_scroll)
            .px(px(margin))
            .pb(px(18.));
        let mut previous = "";
        let keyboard = w.last_input_was_keyboard() && !focused;
        for (pos, &hit) in sheet.hits.iter().enumerate() {
            let Some(i) = sheet.entries[hit].run.shortcut_index() else {
                continue;
            };
            let group = SHORTCUTS[i].group;
            list = list.child(
                div()
                    .relative()
                    .children(sheet.keyboard_marker(pos, keyboard, p))
                    .when(group != previous, |el| el.child(heading(group, p)))
                    .when(group == previous, |el| {
                        el.border_t_1().border_color(rgb(p.line))
                    })
                    .child(controls.row(i, narrow)),
            );
            previous = group;
        }
        if sheet.hits.is_empty() {
            list = list.child(
                div()
                    .id("no-matching-shortcuts")
                    .role(Role::Status)
                    .text_color(rgb(p.muted))
                    .py(px(20.))
                    .px(px(8.))
                    .line_clamp(3)
                    .child(format!("No shortcuts match “{}”.", self.query)),
            );
        }
        list = list.child(
            div().child(heading("Quick reference", p)).child(
                div()
                    .flex()
                    .gap(px(8.))
                    .py(px(12.))
                    .when(narrow, |el| el.flex_col().items_start())
                    .when(!narrow, |el| el.items_center())
                    .child(
                        div()
                            .min_w_0()
                            .when(!narrow, |el| el.flex_1())
                            .child(div().font_weight(FontWeight::MEDIUM).child("Shortcut card"))
                            .child(
                                div()
                                    .text_size(px(metrics::DETAIL))
                                    .text_color(rgb(p.muted))
                                    .child("Keep a shortcut reference visible while you work."),
                            ),
                    )
                    .child(
                        controls
                            .button(Button::Card, "Show shortcut card")
                            .bg(rgb(p.page))
                            .shadow_sm()
                            .px(px(8.))
                            .child("Show shortcut card"),
                    ),
            ),
        );
        column().min_h_0().flex_1().child(toolbar).child(list)
    }
}
