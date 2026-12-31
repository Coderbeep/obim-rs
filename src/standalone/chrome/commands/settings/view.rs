use super::*;

fn zoom_button(
    id: &'static str,
    label: &'static str,
    value: &'static str,
    choice: usize,
    disabled: bool,
    p: Palette,
    cx: &Context<AppView>,
) -> Stateful<Div> {
    Button::Ghost
        .action(
            id,
            label,
            !disabled,
            p,
            cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                app.apply_setting(Setting::Zoom, Some(choice), w, cx);
            }),
        )
        .px(px(9.))
        .rounded(px(6.))
        .text_size(px(metrics::DETAIL))
        .text_color(rgb(p.muted))
        .child(value)
}

impl Setting {
    pub(in crate::standalone::chrome::commands) fn controls(
        self,
        app: &AppView,
        group_name: &'static str,
        p: Palette,
        narrow: bool,
        cx: &Context<AppView>,
    ) -> Option<AnyElement> {
        if let Self::Kev(action) = self {
            return Some(kev::button(app, action, p, cx).into_any_element());
        }
        if let Some((id, label, caption)) = match self {
            Self::ConnectReminders => Some((
                "connect-reminders",
                "Connect Reminders",
                if narrow {
                    "Connect"
                } else {
                    "Connect Reminders"
                },
            )),
            Self::AddToCodex => Some(("add-to-codex", "Add to Codex", "Add to Codex")),
            _ => None,
        } {
            let button = if self == Self::AddToCodex && !app.codex_added() {
                Button::Primary
            } else {
                Button::Outline
            };
            return Some(
                button
                    .action(
                        id,
                        label,
                        self != Self::AddToCodex || !app.codex_pending(),
                        p,
                        cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            app.apply_setting(self, None, w, cx);
                        }),
                    )
                    .text_size(px(metrics::DETAIL))
                    .shadow_sm()
                    .child(caption)
                    .into_any_element(),
            );
        }
        if let Self::Calendar(CalendarSetting::Pick(picker)) = self {
            let label = CalendarSetting::Pick(picker).label();
            return Some(
                picker_button(
                    label,
                    label,
                    app.calendar.picker_label(picker),
                    app.calendar.picker_open(picker),
                    p,
                )
                .child(app.calendar.settings_anchor(picker))
                .max_w(px(if narrow { 110. } else { 175. }))
                .on_click(cx.listener(move |app, _, w, cx| {
                    cx.stop_propagation();
                    app.apply_setting(self, None, w, cx);
                }))
                .into_any_element(),
            );
        }
        if let Some((id, label)) = match self {
            Self::WindowControls => Some(("window-controls", "macOS window controls")),
            Self::Autosave => Some(("autosave", "Autosave")),
            Self::SelectionActions => Some(("selection-actions", "Selection actions")),
            Self::TagSuggestions => Some(("tag-suggestions", "Suggested tags")),
            Self::LocalKev => Some(("local-kev", "Use local Kev")),
            Self::KevServer => Some(("kev-server", "Use a separate Kev server on port 8009")),
            Self::Calendar(action) => Some((
                match action {
                    CalendarSetting::Enabled => "calendar-enabled",
                    CalendarSetting::Dots => "calendar-month-dots",
                    CalendarSetting::Editing => "calendar-editing",
                    CalendarSetting::ReloadPreferences
                    | CalendarSetting::ReloadReceipts
                    | CalendarSetting::Pick(_)
                    | CalendarSetting::Retry
                    | CalendarSetting::Connect
                    | CalendarSetting::Privacy => return None,
                },
                action.label(),
            )),
            Self::AgentAccess => Some(("agent-access", "Agent access")),
            Self::Reminder(ReminderAction::Toggle) => {
                Some(("reminder-sync", "Apple Reminders sync"))
            }
            Self::Reminder(ReminderAction::Notes) => Some(("reminder-notes", "Sync notes")),
            _ => None,
        } {
            let on = self.options(app)?.1 == 1;
            let locked =
                self == Self::Reminder(ReminderAction::Notes) && app.reminders.notes_locked();
            return Some(
                compact_switch(id, label, on, p)
                    .when(locked, |el| {
                        el.aria_description("Unavailable during a pending Reminders operation")
                    })
                    .on_click_if(
                        !locked,
                        cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            app.apply_setting(self, Some(usize::from(!on)), w, cx);
                        }),
                    )
                    .into_any_element(),
            );
        }
        if self == Self::Zoom {
            let (percent, out, inc, reset) = app.zoom_controls_state();
            if narrow {
                return Some(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .child(zoom_button("zoom-out", "Zoom out", "−", 0, out, p, cx))
                        .child(
                            Button::Ghost
                                .action(
                                    "zoom-value",
                                    "Reset zoom",
                                    !reset,
                                    p,
                                    cx.listener(|app, _, w, cx| {
                                        cx.stop_propagation();
                                        app.apply_setting(Setting::Zoom, Some(2), w, cx);
                                    }),
                                )
                                // The reset action is disabled at 100%, but the value stays readable.
                                .when(reset, |el| el.opacity(1.))
                                .aria_description(percent.clone())
                                .tooltip(tip("Reset zoom", p))
                                .h(px(metrics::COMPACT))
                                .px_0()
                                .child(keycap(percent, p)),
                        )
                        .child(zoom_button("zoom-in", "Zoom in", "+", 1, inc, p, cx))
                        .into_any_element(),
                );
            }
            return Some(
                div()
                    .id("zoom-controls")
                    .role(Role::Group)
                    .aria_label("Zoom controls")
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .border_1()
                    .border_color(rgb(p.line))
                    .rounded(px(8.))
                    .p(px(2.))
                    .child(zoom_button("zoom-out", "Zoom out", "−", 0, out, p, cx))
                    .child(
                        div()
                            .id("zoom-value")
                            .role(Role::Label)
                            .aria_label(percent.clone())
                            .min_w(px(56.))
                            .flex()
                            .justify_center()
                            .text_size(px(metrics::DETAIL))
                            .child(percent),
                    )
                    .child(zoom_button("zoom-in", "Zoom in", "+", 1, inc, p, cx))
                    .child(zoom_button("zoom-reset", "Reset", "Reset", 2, reset, p, cx))
                    .into_any_element(),
            );
        }
        let (choices, current) = self.options(app)?;
        if self == Self::CopyAgent {
            let enabled = app.agent_enabled();
            let formats = segments("agent-format", "Configuration format", p)
                .bg(rgb(p.hover))
                .gap_0()
                .children(choices.iter().enumerate().map(|(i, &label)| {
                    segment_action(
                        ("agent-format-choice", i),
                        label,
                        i == current,
                        enabled,
                        p.on_inset(),
                        cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            app.apply_setting(self, Some(i), w, cx);
                        }),
                    )
                    .w(px(58.))
                    .child(label)
                }));
            let copy = Button::Outline
                .action(
                    "copy-agent-settings",
                    format!("Copy {} configuration", choices[current]),
                    enabled,
                    p,
                    cx.listener(move |app, _, w, cx| {
                        cx.stop_propagation();
                        app.apply_setting(self, None, w, cx);
                    }),
                )
                .text_size(px(metrics::DETAIL))
                .shadow_sm()
                .child(mask(icons::COPY, p.muted).size(px(14.)))
                .child("Copy");
            return Some(
                row()
                    .max_w_full()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(formats)
                    .child(copy)
                    .into_any_element(),
            );
        }
        let group = match self {
            Self::Theme => "theme",
            Self::Sidebars => "sidebar-position",
            Self::Focus => "focus-layout",
            Self::TaskOpen => "task-open",
            Self::AgentMode => "agent-permissions",
            Self::TaskVisibility => "task-visibility",
            Self::Zoom
            | Self::ShortcutCard
            | Self::Shortcut(_)
            | Self::Reminder(_)
            | Self::Calendar(_)
            | Self::WindowControls
            | Self::Autosave
            | Self::SelectionActions
            | Self::TagSuggestions
            | Self::LocalKev
            | Self::KevServer
            | Self::Kev(_)
            | Self::ConnectReminders
            | Self::Section(_)
            | Self::Creation(_)
            | Self::RevealWorkspace
            | Self::AgentAccess
            | Self::AddToCodex
            | Self::CopyAgent => return None,
        };
        Some(
            segments(group, group_name, p)
                .max_w_full()
                .flex_wrap()
                .w(px(if self == Self::AgentMode { 264. } else { 220. }))
                .p(px(4.))
                .gap_0()
                .rounded(px(9.))
                .bg(rgb(p.hover))
                .children(choices.iter().enumerate().map(|(i, &label)| {
                    segment((group, i), label, i == current, p.on_inset())
                        .flex_1()
                        .min_w(px(match choices.len() {
                            2 => 92.,
                            3 if self == Self::AgentMode => 80.,
                            3 => 62.,
                            _ => 52.,
                        }))
                        .whitespace_nowrap()
                        .px(px(5.))
                        .h(px(25.))
                        .rounded(px(6.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            app.apply_setting(self, Some(i), w, cx);
                        }))
                        .child(label)
                }))
                .into_any_element(),
        )
    }
}

impl AppView {
    pub(super) fn zoom_controls_state(&self) -> (String, bool, bool, bool) {
        (
            format!("{:.0}%", (self.zoom * 100.).round()),
            self.zoom <= obim_native_editor::ui::zoom::MIN_ZOOM_FACTOR,
            self.zoom >= obim_native_editor::ui::zoom::MAX_ZOOM_FACTOR,
            self.zoom == obim_native_editor::ui::zoom::DEFAULT_ZOOM_FACTOR,
        )
    }

    fn binding_option(
        &self,
        index: usize,
        p: Palette,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let editor = self.editing_binding()?;
        let choice = *editor.choices(&self.chrome.bindings).get(index)?;
        let item = &SHORTCUTS[editor.item];
        let value = match choice {
            Choice::Change(i) => display(&self.chrome.bindings.values(item)[i]),
            Choice::Add => "Add shortcut".into(),
            Choice::Reset => "Reset to default".into(),
        };
        let row = div()
            .id(("shortcut", index))
            .role(Role::ListBoxOption)
            .aria_label(value.clone())
            .aria_selected(editor.selected == index)
            .when(editor.selected == index, |el| {
                el.bg(rgb(p.selected)).aria_active_descendant()
            })
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .w_full()
            .h(px(38.))
            .rounded(px(metrics::CONTROL_RADIUS))
            .cursor_pointer()
            .hover(move |e| e.bg(rgb(p.hover)))
            .on_click(cx.listener(move |app, _, w, cx| app.choose_shortcut(index, w, cx)));
        Some(match choice {
            Choice::Change(i) => row
                .child(keycap(value.clone(), p))
                .child(
                    div()
                        .text_color(rgb(p.muted))
                        .text_size(px(metrics::DETAIL))
                        .child("Change"),
                )
                .child(div().flex_1())
                .child(
                    Button::Danger
                        .control(("remove-shortcut", index), format!("Remove {value}"), p)
                        .text_size(px(metrics::DETAIL))
                        .h(px(metrics::COMPACT))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            app.remove_shortcut(i, cx);
                        }))
                        .child("Remove"),
                ),
            _ => row.child(value),
        })
    }

    pub(in crate::standalone::chrome::commands) fn binding_layer(
        &self,
        body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let editor = self.editing_binding().unwrap();
        let recording = editor.recording.is_some();
        let label = SHORTCUTS[editor.item].label;
        let viewport = w.viewport_size();
        let width = (zoom::base(viewport.width) - 32.).clamp(240., 460.);
        let count = editor.choices(&self.chrome.bindings).len();
        let room = (zoom::base(viewport.height) - 154.).max(40.);
        let host = cx.entity();
        let heading = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .w_full()
            .h(px(44.))
            .px(px(14.))
            .gap(px(6.))
            .border_b_1()
            .border_color(rgb(p.line))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .child(
                Button::Ghost
                    .text(
                        "back-to-settings",
                        if recording { "Cancel" } else { "Done" },
                        p,
                    )
                    .text_size(px(metrics::DETAIL))
                    .text_color(rgb(p.muted))
                    .on_click(cx.listener(|app, _, w, cx| app.back_to_settings(w, cx))),
            );
        let mut card = dialog("shortcut-choices", label, p)
            .track_focus(&editor.focus)
            .w(px(width))
            .on_key_down(cx.listener(Self::binding_key))
            .child(heading);
        if recording {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(room.min(100.)))
                    .child("Press a keyboard shortcut…"),
            );
        } else {
            card = card.child(
                uniform_list("binding-options", count, move |range, _, cx| {
                    host.update(cx, |app, cx| {
                        range
                            .filter_map(|index| app.binding_option(index, p, cx))
                            .collect()
                    })
                })
                .mx(px(5.))
                .my(px(5.))
                .h(px((count as f32 * 38.).min(room)))
                .track_scroll(&editor.scroll),
            );
        }
        let note = editor.error.clone().unwrap_or_else(|| {
            if recording {
                "Escape cancels recording".into()
            } else {
                "↑↓ Select    ↵ Change    ⌫ Remove".into()
            }
        });
        card = card.child(
            div()
                .border_t_1()
                .border_color(rgb(p.line))
                .px(px(14.))
                .py(px(9.))
                .text_size(px(metrics::DETAIL))
                .text_color(rgb(if editor.error.is_some() {
                    p.error
                } else {
                    p.muted
                }))
                .child(note),
        );
        body.child(
            backdrop()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _, w, cx| {
                        cx.stop_propagation();
                        app.back_to_settings(w, cx);
                    }),
                )
                .child(card),
        )
    }
}
