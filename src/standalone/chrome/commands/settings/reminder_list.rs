//! List discovery is a child of Settings. The naming dialog has its own
//! field so that cancelling it returns to the previous account query.
use super::*;

impl AppView {
    pub(in crate::standalone::chrome::commands) fn reminder_list_layer(
        &self,
        body: Div,
        sheet: &Sheet,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let picker = sheet.list_picker.as_ref().unwrap();
        let id = sheet.field.entity_id();
        let parent = sheet
            .parent
            .as_deref()
            .and_then(|s| {
                if s.kind == Kind::Reminders {
                    s.parent.as_deref()
                } else {
                    Some(s)
                }
            })
            .filter(|s| s.kind == Kind::Settings && s.current(self));
        // The anchored list is a dropdown. Naming replaces Settings and
        // keeps its query and scroll state available for Back.
        let body = if let Some(settings) = parent.filter(|_| !picker.naming()) {
            self.settings_layer(body, settings, p, w, cx)
        } else {
            body
        };
        let overlay = backdrop().on_mouse_down(
            MouseButton::Left,
            cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                if app
                    .chrome
                    .sheet
                    .as_ref()
                    .is_some_and(|s| s.field.entity_id() == id)
                {
                    app.command_back(w, cx);
                }
            }),
        );
        let panel = popover(p)
            .id("reminder-list-panel")
            .role(if picker.naming() || parent.is_none() {
                Role::Dialog
            } else {
                Role::Group
            })
            .aria_label(if picker.naming() {
                "Create a Reminders list"
            } else {
                "Reminders list"
            })
            .on_key_down(cx.listener(Self::command_key));
        let width = (w.viewport_size().width - px(16.)).clamp(px(1.), px(410.));
        let height = (w.viewport_size().height - px(16.)).max(px(1.));
        let input = query_field(
            "reminder-list-query",
            if picker.naming() {
                "List name"
            } else {
                "Search Reminders lists and accounts"
            },
            !picker.naming(),
            p,
        )
        .child(field_content(sheet.field.clone()));
        if let Some(account) = picker.account_title() {
            let item = &sheet.entries[0];
            let allowed = !self.busy && item.enabled;
            let name = sheet.field.read(cx).input.text();
            let caption = if self.busy {
                "Creating…"
            } else {
                "Create list"
            };
            let panel = panel
                .w(width)
                .max_h(height)
                .p(px(16.))
                .gap(px(12.))
                .child(
                    div()
                        .id("reminder-naming-fields")
                        .overflow_y_scroll()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .gap(px(9.))
                        .child(
                            div()
                                .text_size(px(17.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("Create a list in {account}")),
                        )
                        .child(
                            div()
                                .pt(px(3.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("List name"),
                        )
                        .child(input)
                        .when(!item.enabled && !name.trim().is_empty(), |el| {
                            el.child(error_message(
                                "reminder-list-name-error",
                                item.detail.clone(),
                                p,
                            ))
                        }),
                )
                .child(
                    row()
                        .justify_end()
                        .flex_shrink_0()
                        .gap(px(8.))
                        .child(
                            Button::Outline
                                .action(
                                    "reminder-list-cancel",
                                    "Cancel",
                                    !self.busy,
                                    p,
                                    cx.listener(move |app, _, w, cx| {
                                        cx.stop_propagation();
                                        if app
                                            .chrome
                                            .sheet
                                            .as_ref()
                                            .is_some_and(|s| s.field.entity_id() == id)
                                        {
                                            app.command_back(w, cx);
                                        }
                                    }),
                                )
                                .text_size(px(metrics::DETAIL))
                                .child("Cancel"),
                        )
                        .child(
                            Button::Primary
                                .action(
                                    "reminder-list-create",
                                    "Create list",
                                    allowed,
                                    p,
                                    cx.listener(move |app, _, w, cx| {
                                        cx.stop_propagation();
                                        if app.chrome.sheet.as_ref().is_some_and(|s| {
                                            s.field.entity_id() == id
                                                && s.field.read(cx).input.text() == name
                                        }) {
                                            app.run_command(0, w, cx);
                                        }
                                    }),
                                )
                                .text_size(px(metrics::DETAIL))
                                .child(caption),
                        ),
                );
            return body.child(
                overlay
                    .justify_center()
                    .child(menus::text_field_keys(panel, &sheet.field)),
            );
        }
        let count = sheet.hits.len();
        let host = cx.entity();
        let list = if count == 0 {
            div()
                .size_full()
                .flex()
                .justify_center()
                .items_center()
                .text_color(rgb(p.muted))
                .child("No matching Reminders lists")
                .into_any_element()
        } else {
            uniform_list("reminder-list-choices", count, move |range, _, cx| {
                host.update(cx, |app, cx| {
                    let Some(sheet) = app
                        .chrome
                        .sheet
                        .as_ref()
                        .filter(|s| s.field.entity_id() == id)
                    else {
                        return Vec::new();
                    };
                    range
                        .take_while(|&i| i < sheet.hits.len())
                        .map(|i| sheet.row(app, i, p, true, cx))
                        .collect()
                })
            })
            .size_full()
            .track_scroll(&sheet.scroll)
            .into_any_element()
        };
        let gap = 5.;
        let panel = panel.p(px(PICKER_PADDING)).gap(px(gap)).child(input).child(
            div()
                .id("reminder-list-results")
                .role(Role::ListBox)
                .aria_label("Reminders list")
                .flex_1()
                .min_h_0()
                .child(list)
                .when(count > 0, |view| {
                    view.child(VerticalScrollbar::uniform(
                        "reminder-list-scrollbar",
                        &sheet.scroll,
                        p.dark(),
                    ))
                }),
        );
        let panel = menus::text_field_keys(panel, &sheet.field);
        let desired = px(PICKER_FRAME_HEIGHT + gap + COMMAND_ROW_HEIGHT * count.clamp(1, 6) as f32);
        if let Some(settings) = parent.filter(|parent| {
            parent.hits.iter().any(|&i| {
                matches!(
                    parent.entries[i].run,
                    Run::Setting(Setting::ConnectReminders)
                )
            })
        }) {
            body.child(overlay.bg(transparent_black()).child(settings_dropdown(
                settings.reminder_anchor.clone(),
                panel,
                desired,
            )))
        } else {
            body.child(
                overlay
                    .justify_center()
                    .child(panel.w(width).h(height.min(desired))),
            )
        }
    }
}

impl AppView {
    pub(in crate::standalone::chrome::commands) fn reminder_status_row(
        &self,
        p: Palette,
    ) -> Option<Div> {
        let summary = self.reminder_summary()?;
        let color = if summary.issue.is_some() {
            p.error
        } else if summary.synced {
            p.success
        } else {
            p.muted
        };
        Some(
            column()
                .gap(px(3.))
                .w_full()
                .text_size(px(metrics::DETAIL))
                .line_height(px(16.))
                .text_color(rgb(p.muted))
                .child(
                    div()
                        .id("reminder-identity")
                        .role(Role::Label)
                        .aria_label(summary.identity.clone())
                        .tooltip(tip(summary.identity.clone(), p))
                        .line_clamp(2)
                        .child(summary.identity),
                )
                .when(summary.issue.is_none() || summary.running, |body| {
                    body.child(
                        div()
                            .id("reminder-sync-status")
                            .role(Role::Status)
                            .aria_label(summary.status.clone())
                            .aria_description(summary.detail.clone())
                            .tooltip(tip(summary.detail.clone(), p))
                            .text_color(rgb(color))
                            .child(summary.status),
                    )
                })
                .when(summary.waiting_for_drafts, |el| {
                    el.child(div().line_clamp(3).child(summary.detail))
                })
                .when_some(summary.issue, |el, message| {
                    el.child(
                        error_message("reminder-sync-warning", message.clone(), p)
                            .tooltip(tip(message, p))
                            .line_clamp(3),
                    )
                }),
        )
    }
}
