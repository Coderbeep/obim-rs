//! Settings navigation stays available while the content area shows matching controls.
use super::*;

const GROUPS: &[(&str, &[&str])] = &[
    (
        "Preferences",
        &["Appearance", "Shortcuts", "Integrations", "Suggestions"],
    ),
    ("Workspace", &["Workspace", "Task Board", "Obim MCP"]),
    ("Data", &["Backup & export"]),
    ("Help", &["About & help"]),
];

const RAIL_WIDTH: f32 = 216.;
const CARD_RADIUS: f32 = 8.;

fn icon(section: &str) -> &'static [u8] {
    match section {
        "Appearance" => icons::THEMES,
        "Shortcuts" => icons::KEY,
        "Integrations" => icons::LINK,
        "Suggestions" => icons::INPUT_SELECTION,
        "Workspace" => icons::FOLDERS,
        "Task Board" => icons::BOARD,
        "Backup & export" => icons::FILE_EXPORT,
        "About & help" => icons::BOOK,
        _ => icons::TERMINAL,
    }
}

fn description(section: &str) -> &'static str {
    match section {
        "Appearance" => "Choose how Obim looks and arranges your workspace.",
        "Shortcuts" => "Find and change the keys you use across Obim.",
        "Suggestions" => "Choose the help you want while editing notes on this Mac.",
        "Workspace" => "Choose where Obim keeps and creates your files.",
        "Task Board" => "Choose how task cards open.",
        "Obim MCP" => {
            "Access is local to this Mac and ends when you switch workspaces or quit Obim."
        }
        _ => "",
    }
}

/// Search fallback for terms without a visible control, including gated options.
pub(super) fn pages() -> impl Iterator<Item = Entry> {
    GROUPS.iter().flat_map(|&(group, items)| items.iter().map(move |&name| {
        let terms = match name {
            "Appearance" => "theme color window sidebar layout zoom interface scale panels focus zen panes tabs",
            "Shortcuts" => "keyboard keys bindings",
            "Integrations" => "apple calendar events visible calendars month dots indicators event editing read only default destination apple reminders iphone icloud sync accounts lists privacy completed done hide week days",
            "Workspace" => "folder recent creation location",
            "Task Board" => "tasks opening projects",
            "Obim MCP" => "agents agent codex mcp server tools tasks notes access permissions copy configuration json token manual setup copy toml add to codex",
            "Backup & export" => "archive save copy",
            "About & help" => "version guide documentation support issues",
            _ => "",
        };
        let search = format!("{name} {group} {terms}");
        let detail = match name {
            "Integrations" => "Manage Apple Calendar and Reminders.",
            "Backup & export" => "Save a workspace backup or export a note.",
            "About & help" => "Find the app version, guide and support.",
            _ => description(name),
        };
        Entry::new(name, name, detail, &search,
            String::new(), true, Run::Setting(Setting::Section(name)))
    }))
}

fn group_title(entry: &Entry) -> Option<&'static str> {
    match entry.group {
        "Appearance" => Some(match entry.run {
            Run::Setting(Setting::Theme | Setting::Zoom) => "Display",
            _ => "Layout",
        }),
        "Workspace" => Some(match entry.run {
            Run::RecentWorkspace => "Recent workspaces",
            Run::Setting(Setting::Creation(_)) => "Creation locations",
            _ => "Current workspace",
        }),
        "Suggestions" => Some(match entry.run {
            Run::Setting(Setting::LocalKev) => "Decision model",
            _ => "In the editor",
        }),
        "Task Board" => Some("Behavior"),
        "Obim MCP" => Some(match entry.run {
            Run::Setting(Setting::AgentAccess | Setting::AgentMode) => "Workspace",
            _ => "Clients",
        }),
        "Shortcuts" => Some(
            if matches!(entry.run, Run::Setting(Setting::ShortcutCard)) {
                "Quick reference"
            } else {
                "Keyboard shortcuts"
            },
        ),
        "About & help" => Some(if entry.label == "Obim Editor" {
            "Obim"
        } else {
            "Help"
        }),
        "Integrations" => match entry.run {
            Run::Setting(Setting::Calendar(
                CalendarSetting::Pick(Picker::Visible) | CalendarSetting::Dots,
            )) => Some("Display"),
            Run::Setting(Setting::Calendar(
                CalendarSetting::Editing | CalendarSetting::Pick(Picker::Destination),
            )) => Some("Editing"),
            _ => None,
        },
        _ => None,
    }
}

fn sections() -> impl Iterator<Item = &'static str> {
    GROUPS.iter().flat_map(|(_, rows)| rows.iter().copied())
}

pub(super) struct SettingsLayout {
    width: f32,
    height: f32,
    pub(super) inset: f32,
    wide: bool,
    pub(super) narrow: bool,
}

impl SettingsLayout {
    pub(super) fn for_window(w: &Window) -> Self {
        let viewport = w.viewport_size();
        let vw = zoom::base(viewport.width);
        let vh = zoom::base(viewport.height);
        let wide = vw > 700.;
        let gap = if wide { 48. } else { 16. };
        let width = (vw - gap).clamp(180., 1152.);
        let height = (vh - gap).clamp(154., 800.);
        let page = width - if wide { RAIL_WIDTH } else { 0. };
        let inset = ((page - 832.) / 2.).max(if wide { 32. } else { 15. });
        let room = page - 2. * inset;
        let narrow = super::super::view::commands_narrow(room, Kind::Settings);
        Self {
            width,
            height,
            inset,
            wide,
            narrow,
        }
    }
}

impl Sheet {
    fn adjacent_section(&self, forward: bool) -> &'static str {
        let i = sections()
            .position(|s| s == self.section)
            .unwrap_or_default();
        let n = sections().count();
        sections()
            .nth((i + if forward { 1 } else { n - 1 }) % n)
            .unwrap()
    }

    fn settings_nav(&self, wide: bool, p: Palette, cx: &Context<AppView>) -> Stateful<Div> {
        let mut nav = div()
            .id("settings-sections")
            .role(Role::TabList)
            .aria_label("Settings sections")
            .flex()
            .min_h_0()
            .min_w_0()
            .gap(px(2.))
            .when(wide, |el| el.flex_col().flex_1().overflow_y_scroll())
            .when(!wide, |el| el.w_full().h(px(34.)).overflow_x_scroll())
            .track_scroll(&self.nav_scroll);
        for (i, &(heading, items)) in GROUPS.iter().enumerate() {
            let mut first = true;
            for &section in items {
                let active = section == self.section && !self.searching_settings();
                let entry =
                    row()
                        .id(SharedString::from(format!("settings-section-{section}")))
                        .role(Role::Tab)
                        .aria_label(section)
                        .aria_selected(active)
                        .h(px(32.))
                        .flex_shrink_0()
                        .gap(px(9.))
                        .px(px(10.))
                        .rounded(px(metrics::CONTROL_RADIUS))
                        .cursor_pointer()
                        .text_size(px(metrics::BODY))
                        .whitespace_nowrap()
                        .when(active, |el| {
                            el.bg(rgb(p.hover)).font_weight(FontWeight::MEDIUM)
                        })
                        .when(!active, |el| el.hover(move |el| el.bg(rgb(p.hover))))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.select_settings_section(section, w, cx)
                        }))
                        .child(mask(icon(section), if active { p.text } else { p.muted }))
                        .child(section);
                nav = nav.child(
                    div()
                        .flex_shrink_0()
                        .when(wide && first, |el| {
                            el.child(
                                div()
                                    .h(px(if i == 0 { 24. } else { 40. }))
                                    .flex()
                                    .items_end()
                                    .px(px(10.))
                                    .pb(px(5.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(p.muted))
                                    .child(heading),
                            )
                        })
                        .child(entry),
                );
                first = false;
            }
        }
        nav
    }

    fn settings_search(&self, p: Palette, cx: &Context<AppView>) -> Stateful<Div> {
        query_field("settings-search", "Search settings and shortcuts", true, p)
            .pr(px(5.))
            .rounded(px(8.))
            .cursor_text()
            .child(field_content(self.field.clone()))
            .when(!self.field.read(cx).input.text().is_empty(), |el| {
                el.child(
                    self.clear_search_button("clear-settings-query", p, cx)
                        .size(px(22.)),
                )
            })
    }

    pub(super) fn keyboard_marker(&self, index: usize, keyboard: bool, p: Palette) -> Option<Div> {
        (keyboard && self.cursor == index && !self.setting_lost).then(|| {
            div()
                .absolute()
                .left(px(-7.))
                .bottom(px(18.))
                .w(px(2.))
                .h(px(24.))
                .rounded_full()
                .bg(rgb(p.ring))
        })
    }

    fn settings_rows(
        &self,
        app: &AppView,
        layout: &SettingsLayout,
        keyboard: bool,
        p: Palette,
        cx: &Context<AppView>,
    ) -> Stateful<Div> {
        let mut list = div()
            .id("command-choices")
            .role(Role::Group)
            .aria_label(if self.searching_settings() {
                "Search results"
            } else {
                self.section
            })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.settings_scroll)
            .px(px(layout.inset))
            .pb(px(14.));
        if self.hits.is_empty() {
            return list.child(
                div()
                    .id("settings-empty-search")
                    .role(Role::Status)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .py(px(if layout.narrow { 24. } else { 48. }))
                    .text_center()
                    .child(mask(icons::SEARCH, p.muted).size(px(22.)))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child("No matching settings"),
                    )
                    .child(
                        div()
                            .text_size(px(metrics::BODY))
                            .text_color(rgb(p.muted))
                            .child("Try a different name or keyboard shortcut."),
                    ),
            );
        }
        let mut previous = None;
        for (i, &index) in self.hits.iter().enumerate() {
            let entry = &self.entries[index];
            let title = if !self.searching_settings() {
                group_title(entry)
            } else if matches!(entry.run, Run::Setting(Setting::Section(_))) {
                Some("Related settings")
            } else {
                Some(entry.group)
            };
            let heading = title != previous && title.is_some();
            let reminders = entry.label == "Apple Reminders" && !self.searching_settings();
            let separator = i != 0 && !heading;
            let agent_status_visible = !self.searching_settings()
                && match entry.run {
                    Run::Setting(Setting::AgentAccess) => app.agent_enabled(),
                    Run::Setting(Setting::AgentMode) => {
                        app.agent_mode() != 1 && app.reminders.enabled()
                    }
                    _ => false,
                };
            list = list.child(
                div()
                    .when(heading, |el| {
                        el.child(
                            div()
                                .h(px(if i == 0 { 42. } else { 56. }))
                                .flex()
                                .items_end()
                                .pl(px(if !self.searching_settings() && entry.group == "Integrations" && !layout.narrow {
                                    28.
                                } else {
                                    0.
                                }))
                                .pb(px(9.))
                                .text_size(px(15.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(title.unwrap()),
                        )
                    })
                    .when(reminders, |el| el.pt(px(14.)).mt(px(10.)))
                    .when(separator, |el| el.border_t_1().border_color(rgb(p.line)))
                    .child(self.row(app, i, p, layout.narrow, cx)
                        .relative()
                        .children(self.keyboard_marker(i, keyboard, p)))
                    .when(agent_status_visible, |el| {
                        el.child(agent_status(app, layout.narrow, p))
                    })
                    .when_some(self.folder_error.as_ref().filter(|(kind, _)| {
                        matches!(entry.run, Run::Setting(Setting::Creation(target)) if target == *kind)
                    }), |el, (_, message)| el.child(
                        error_message("creation-folder-failure", message.clone(), p)
                            .px(px(12.)).py(px(6.))
                    )),
            );
            previous = title;
        }
        if self.section == "Suggestions" && !self.searching_settings() && app.decisions.kev {
            use decisions::Status;
            let (color, message) = match decisions::status() {
                Status::Starting => (p.muted, "Starting Kev 0.8B on this Mac…".to_string()),
                Status::Ready => (p.success, "Kev 0.8B is ready on this Mac.".to_string()),
                Status::Answered(ms) => (
                    p.success,
                    format!("Kev answered the last request in {ms} ms."),
                ),
                Status::Unavailable if decisions::installed() => (
                    p.muted,
                    "Using built-in rules. Switch Kev off and on to retry.".to_string(),
                ),
                Status::Unavailable => (
                    p.muted,
                    "Using built-in rules. Check the local Kev server on port 8009.".to_string(),
                ),
                Status::Idle if !app.decisions.tags && !app.decisions.selection => {
                    (p.muted, "Enable a suggestion type to use Kev.".to_string())
                }
                Status::Idle => (
                    p.muted,
                    "Waiting for a selection or note to rank.".to_string(),
                ),
            };
            list = list.child(
                row()
                    .gap(px(7.))
                    .pt(px(8.))
                    .text_size(px(metrics::DETAIL))
                    .text_color(rgb(p.muted))
                    .child(dot(color))
                    .child(message),
            );
        }
        if self.section == "Obim MCP" && !self.searching_settings() && app.agent_enabled() {
            list = list.child(
                div()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(rgb(p.line))
                    .text_size(px(metrics::DETAIL))
                    .line_height(px(17.))
                    .text_color(rgb(p.muted))
                    .child(
                        "Keep the token private. Turning off access revokes it for all clients.",
                    ),
            );
        }
        list
    }
}

fn agent_status(app: &AppView, narrow: bool, p: Palette) -> Div {
    column()
        .pl(px(if narrow { 0. } else { 28. }))
        .text_size(px(metrics::DETAIL))
        .line_height(px(17.))
        .text_color(rgb(p.muted))
        .gap(px(6.))
        .when(app.agent_enabled(), |el| {
            let activity = app
                .agent_activity()
                .map(|last| format!("Last request {last}"))
                .unwrap_or_else(|| "Waiting for the first request".to_owned());
            el.child(live_status(
                row()
                    .id("agent-session")
                    .role(Role::Status)
                    .aria_label("Agent activity")
                    .gap(px(7.))
                    .child(dot(p.success))
                    .child(activity.clone()),
                activity,
            ))
        })
        .when(app.agent_mode() != 1 && app.reminders.enabled(), |el| {
            el.child("Task changes sync to your connected Apple Reminders list.")
        })
}

impl AppView {
    pub(in crate::standalone::chrome::commands) fn settings_layer(
        &self,
        body: Div,
        sheet: &Sheet,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let layout = SettingsLayout::for_window(w);
        let wide = layout.wide;
        let short = layout.height < 330.;
        let title = if sheet.searching_settings() {
            "Search results"
        } else {
            sheet.section
        };
        let details = description(title);
        let close = || {
            icon_button("settings-close", "Close settings", icons::CLOSE, p)
                .on_click(cx.listener(|app, _, w, cx| app.dismiss_commands(w, cx)))
        };
        // Match the exposed rail corners to the inside of the card border.
        let radius = px(CARD_RADIUS) - gpui::px(1.);
        let nav = column()
            .relative()
            .flex_shrink_0()
            .bg(rgb(p.panel))
            .px(px(12.))
            .py(px(if short { 6. } else { 14. }))
            .gap(px(if wide { 20. } else { 8. }))
            .border_color(rgb(p.line))
            .when(wide, |el| {
                el.rounded_l(radius).border_r_1().h_full().w(px(RAIL_WIDTH))
            })
            .when(!wide, |el| el.rounded_t(radius).border_b_1().w_full())
            .child(
                row()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .child(
                        sheet
                            .settings_search(p, cx)
                            .flex_1()
                            .when(sheet.binding.is_some(), |el| {
                                el.opacity(0.55).child(div().absolute().inset_0().occlude())
                            }),
                    )
                    .when(!wide, |el| el.child(close())),
            )
            .child(sheet.settings_nav(wide, p, cx))
            .when(wide, |el| {
                el.child(VerticalScrollbar::scroll(
                    "settings-navigation-scrollbar",
                    &sheet.nav_scroll,
                    p.dark(),
                ))
            });
        let heading = div()
            .flex()
            .items_start()
            .flex_shrink_0()
            .pl(px(layout.inset))
            .pr(px(14.))
            .pt(px(if short {
                4.
            } else if wide {
                32.
            } else {
                12.
            }))
            .pb(px(if short { 3. } else { 13. }))
            .child(
                column()
                    .flex_1()
                    .gap(px(4.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(if short {
                                15.
                            } else if wide {
                                24.
                            } else {
                                19.
                            }))
                            .line_height(px(if short { 23. } else { 31. }))
                            .child(if title == "Shortcuts" {
                                "Keyboard shortcuts"
                            } else {
                                title
                            }),
                    )
                    .when(!details.is_empty() && !short, |el| {
                        el.child(
                            div()
                                .line_height(px(metrics::BODY_LINE))
                                .text_size(px(metrics::BODY))
                                .text_color(rgb(p.muted))
                                .child(details),
                        )
                    }),
            )
            .when(wide, |el| {
                el.child(close().when(!short, |btn| btn.mt(px(-18.))))
            });
        let page = column()
            .relative()
            .flex_1()
            .min_h_0()
            .pb(px(if short { 4. } else { 10. }))
            .when(wide || layout.height >= 225., |el| el.child(heading))
            .when(
                sheet.setting_lost && sheet.workspace_notice.is_none() && !sheet.hits.is_empty(),
                |el| {
                    el.child(
                        div()
                            .id("settings-selection-changed")
                            .role(Role::Status)
                            .text_size(px(metrics::DETAIL))
                            .text_color(rgb(p.muted))
                            .px(px(layout.inset))
                            .pb(px(6.))
                            .child("Options changed. Choose a setting to continue."),
                    )
                },
            )
            .when_some(
                sheet
                    .workspace_notice
                    .as_ref()
                    .filter(|_| sheet.section == "Workspace" || sheet.searching_settings()),
                |el, text| {
                    el.child(
                        div()
                            .id("recent-workspace-removed")
                            .role(Role::Status)
                            .text_size(px(metrics::DETAIL))
                            .line_height(px(16.))
                            .text_color(rgb(p.muted))
                            .tooltip(tip(text.clone(), p))
                            .when(short, |el| el.truncate())
                            .when(!short, |el| el.line_clamp(2))
                            .px(px(layout.inset))
                            .pb(px(6.))
                            .child(text.clone()),
                    )
                },
            )
            .map(|el| {
                if let Some(keys) = sheet.shortcut_page() {
                    el.child(keys.view(self, sheet, &layout, p, w, cx))
                } else {
                    el.child(sheet.settings_rows(self, &layout, w.last_input_was_keyboard(), p, cx))
                }
            })
            .child(VerticalScrollbar::scroll(
                "settings-scrollbar",
                &sheet.settings_scroll,
                p.dark(),
            ));
        let card = dialog("workspace-commands", "Settings", p)
            .when(wide, |el| el.flex_row())
            .w(px(layout.width))
            .h(px(layout.height))
            .rounded(px(CARD_RADIUS))
            .bg(rgb(p.document().paper))
            // Option + arrows resolve to the global line commands before key events.
            .capture_key_down(cx.listener(Self::setting_arrow))
            .on_action(cx.listener(|app, _: &menus::Find, w, cx| app.focus_settings_search(w, cx)))
            .on_action(cx.listener(|app, _: &menus::MoveLineUp, w, cx| {
                app.step_settings_section(false, w, cx)
            }))
            .on_action(cx.listener(|app, _: &menus::MoveLineDown, w, cx| {
                app.step_settings_section(true, w, cx)
            }))
            .on_key_down(cx.listener(Self::command_key))
            .child(nav)
            .child(page);
        body.child(
            backdrop()
                .bg(p.dialog_overlay())
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _, w, cx| {
                        app.dismiss_commands(w, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(menus::command_keys(card, &sheet.field, cx)),
        )
        .when_some(sheet.folder_menu.as_deref(), |el, menu| {
            el.child(menu.layer(sheet, p, cx))
        })
    }

    pub(in crate::standalone::chrome::commands) fn select_settings_section(
        &mut self,
        section: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = self.chrome.sheet.as_mut() else {
            return;
        };
        if sheet.kind != Kind::Settings
            || sheet.binding.is_some()
            || sheet.folder_menu.is_some()
            || sheet.field.read(cx).input.held()
            || sheet.field.read(cx).input.marked().is_some()
            || sheet.shortcut_field_busy(cx)
            || sheet.field.read(cx).context_menu_open(cx)
        {
            return;
        }
        sheet.settings_search_origin = None;
        sheet.section = section;
        sheet.shortcuts = (section == "Shortcuts").then(|| keyboard::Page::new(self.dark, w, cx));
        sheet.workspace_notice = None;
        sheet.folder_error = None;
        sheet.field.update(cx, |field, cx| {
            let len = field.input.session.snapshot().text().len_utf16_cu();
            if len > 0 {
                let _ = field.input.replace(Some(0..len), "");
            }
            field.focus(w, cx);
            cx.notify();
        });
        sheet.filter("", &self.chrome.history);
        if let Some(page) = sheet.shortcut_page() {
            page.focus_search(w, cx);
        }
        if section == "Integrations" {
            self.prepare_integration_settings(cx);
        }
        cx.notify();
    }

    fn step_settings_section(&mut self, forward: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = &self.chrome.sheet {
            let next = sheet.adjacent_section(forward);
            self.select_settings_section(next, w, cx);
        }
    }
}

impl Sheet {
    pub(in crate::standalone::chrome::commands) fn reveal_section(&self) {
        if !self.searching_settings()
            && let Some(i) = sections().position(|s| s == self.section)
        {
            self.nav_scroll.scroll_to_item(i);
        }
    }
}
