use super::*;
use obim_native_editor::ui::search as search_ui;

fn workspace_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    caption: &'static str,
    p: Palette,
) -> Stateful<Div> {
    Button::Outline
        .control(id, label, p)
        .px(px(9.))
        .text_size(px(metrics::DETAIL))
        .whitespace_nowrap()
        .child(caption)
}

impl Sheet {
    // Commands and Settings share the native input. Check ownership at
    // click time and leave any composition or menu intact.
    pub(super) fn clear_search_button(
        &self,
        id: &'static str,
        p: Palette,
        cx: &Context<AppView>,
    ) -> Stateful<Div> {
        let owner = self.field.entity_id();
        icon_button(id, "Clear search", icons::CLOSE, p).on_click(cx.listener(
            move |app, _, w, cx| {
                cx.stop_propagation();
                if let Some(sheet) = app.chrome.sheet.as_ref()
                    && sheet.field.entity_id() == owner
                    && sheet.field.read(cx).input.marked().is_none()
                    && !sheet.field.read(cx).context_menu_open(cx)
                {
                    sheet.field.update(cx, |field, cx| {
                        let len = field.input.session.snapshot().text().len_utf16_cu();
                        let _ = field.input.replace(Some(0..len), "");
                        field.focus(w, cx);
                        cx.notify();
                    });
                }
            },
        ))
    }

    pub(super) fn row(
        &self,
        app: &AppView,
        i: usize,
        p: Palette,
        narrow: bool,
        cx: &Context<AppView>,
    ) -> Stateful<Div> {
        let index = self.hits[i];
        let item = &self.entries[index];
        let field = self.field.entity_id();
        let settings = self.kind == Kind::Settings;
        let current = settings && !self.searching_settings() && item.label == "Switch workspace…";
        let workspace_controls =
            current || item.recent_workspace.is_some() || item.folder_caption.is_some();
        let reminder = match item.run {
            Run::Setting(settings::Setting::Reminder(action)) if settings => Some(action),
            _ => None,
        };
        let reminder_header =
            reminder == Some(settings::ReminderAction::Toggle) && !self.searching_settings();
        let reminder_action = reminder.is_some() && !item.settings_switch();
        let manual_sync = matches!(
            reminder,
            Some(settings::ReminderAction::Sync | settings::ReminderAction::Retry)
        );
        let connect_reminders =
            settings && matches!(item.run, Run::Setting(settings::Setting::ConnectReminders));
        let task_visibility =
            settings && matches!(item.run, Run::Setting(settings::Setting::TaskVisibility));
        let stacked =
            settings && narrow && !item.settings_switch() && !reminder_action && !connect_reminders;
        let choices = match item.run {
            _ if current => {
                let ready = self.workspace.is_some();
                Some(
                    row()
                        .flex_shrink_0()
                        .gap(px(5.))
                        .child(
                            Button::Ghost
                                .action(
                                    "reveal-workspace",
                                    "Reveal workspace in Finder",
                                    ready,
                                    p,
                                    cx.listener(move |app, _, w, cx| {
                                        cx.stop_propagation();
                                        app.reveal_settings_workspace(field, w, cx);
                                    }),
                                )
                                .text_size(px(metrics::DETAIL))
                                .child("Reveal"),
                        )
                        .child(
                            workspace_button(
                                "switch-workspace",
                                "Switch folder",
                                if narrow { "Switch" } else { "Switch folder" },
                                p,
                            )
                            .tooltip(tip(format!("Switch folder  {}", item.shortcut), p))
                            .on_click(cx.listener(
                                move |app, _, w, cx| {
                                    cx.stop_propagation();
                                    if app.chrome.sheet.as_ref().is_some_and(|sheet| {
                                        sheet.field.entity_id() == field
                                            && sheet.hits.get(i) == Some(&index)
                                    }) {
                                        app.run_command(i, w, cx);
                                    }
                                },
                            )),
                        )
                        .into_any_element(),
                )
            }
            Run::Setting(settings::Setting::ConnectReminders) if settings && item.enabled => {
                let control =
                    settings::Setting::ConnectReminders.controls(app, item.label, p, narrow, cx);
                Some(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .child(self.reminder_anchor.measure())
                        .children(control)
                        .into_any_element(),
                )
            }
            Run::Setting(settings::Setting::Creation(kind))
                if self.kind == Kind::Settings && item.enabled =>
            {
                let caption = item.folder_caption.as_deref().unwrap_or("Choose folder");
                Some(
                    self.folder_trigger(kind, caption, p, narrow, cx)
                        .into_any_element(),
                )
            }
            Run::Setting(setting)
                if settings
                    && (item.enabled
                        || matches!(
                            setting,
                            settings::Setting::Reminder(settings::ReminderAction::Notes)
                                | settings::Setting::AddToCodex
                                | settings::Setting::CopyAgent
                        )) =>
            {
                setting.controls(app, item.label, p, narrow, cx)
            }
            _ => None,
        };
        let active = self.cursor == i
            && !self.setting_lost
            && (self.kind != Kind::Reminders || item.enabled);
        let recent = i < self.recent_count;
        let detail = if item.detail.is_empty() {
            item.group
        } else {
            &item.detail
        };
        let icon = match item.label {
            "Insert template" | "New note from template" => icons::COPY,
            "Bold" => icons::TEXT_BOLD,
            "Italic" => icons::TEXT_ITALICS,
            "Inline code" => icons::CODE,
            "Insert Link" | "Insert link" => icons::LINK,
            "Open settings" => icons::SETTINGS,
            "Selection actions" => icons::INPUT_SELECTION,
            "Suggested tags" => icons::TAG,
            "Use local Kev" => icons::DESKTOP,
            _ if matches!(item.run, Run::Setting(settings::Setting::KevServer)) => icons::TERMINAL,
            _ if matches!(
                item.run,
                Run::Setting(settings::Setting::Kev(decisions::Manage::Remove))
            ) =>
            {
                icons::TRASH
            }
            _ if matches!(item.run, Run::Setting(settings::Setting::Kev(_))) => icons::REFRESH,
            "Apple Calendar" | "Apple Calendar settings" | "Daily notes" => icons::CALENDAR,
            "Apple Reminders" | "Apple Reminders settings" => icons::LIST_CHECK,
            _ if matches!(item.run, Run::Setting(settings::Setting::Calendar(_))) => {
                icons::CALENDAR
            }
            _ if matches!(item.run, Run::Setting(settings::Setting::Reminder(_))) => {
                icons::LIST_CHECK
            }
            _ if matches!(item.run, Run::Setting(settings::Setting::AgentAccess)) => icons::FOLDER,
            _ if matches!(item.run, Run::Setting(settings::Setting::AgentMode)) => icons::KEY,
            "Codex" if app.codex_added() && !app.codex_pending() => icons::CHECK,
            _ if matches!(item.run, Run::Setting(settings::Setting::CopyAgent)) => icons::CODE,
            "New tasks" => icons::BOARD,
            "Reveal workspace in Finder" => icons::FOLDER_OPEN,
            "Search files" => icons::SEARCH,
            "Zoom" => icons::ZOOM_IN,
            "Sidebar placement" => icons::SIDEBAR_LEFT,
            "Focus mode layout" => icons::EYE,
            "macOS window controls" | "Open tasks in" => icons::DESKTOP,
            "Hide completed tasks after" => icons::ARCHIVED,
            "Obim Editor" => icons::INFO,
            "Documentation" => icons::BOOK,
            "Report a problem" => icons::BUG,
            "Show keyboard shortcuts" | "Search all shortcuts" | "Show shortcut card" => icons::KEY,
            _ => match item.group {
                "Appearance" => icons::THEMES,
                "Workspace" if settings => icons::FOLDER,
                "Integrations" => icons::LINK,
                "Backup & export" => icons::FILE_EXPORT,
                "About & help" => icons::FILE_TEXT,
                "Shortcuts" => icons::KEY,
                "Files" => icons::FOLDER,
                "Notes" | "Markdown" | "Editor" => icons::PENCIL,
                "Tasks" | "Task Board" => icons::TASK,
                "Table" => icons::TABLE_ROW_ADD,
                "Navigation" => icons::SIGNPOST,
                _ => icons::TERMINAL,
            },
        };
        let enabled = item.enabled || self.kind == Kind::Help;
        let label = if current {
            self.workspace.as_ref().map_or_else(
                || SharedString::from("No workspace selected"),
                |folder| {
                    SharedString::from(
                        folder
                            .path
                            .file_name()
                            .unwrap_or(folder.path.as_os_str())
                            .to_string_lossy()
                            .into_owned(),
                    )
                },
            )
        } else {
            item.recent_workspace.as_ref().map_or_else(
                || {
                    self.list_picker.as_ref().map_or_else(
                        || SharedString::from(item.label),
                        |picker| SharedString::from(picker.label(index).to_owned()),
                    )
                },
                |recent| SharedString::from(recent.name()),
            )
        };
        let detail = if reminder_header
            || (!self.searching_settings() && enabled && (connect_reminders || task_visibility))
            || (!self.searching_settings()
                && reminder_action
                && !matches!(
                    reminder,
                    Some(settings::ReminderAction::Recover | settings::ReminderAction::Reload)
                ))
            || (!self.searching_settings()
                && reminder == Some(settings::ReminderAction::Notes)
                && enabled
                && app.reminders.enabled())
        {
            String::new()
        } else if recent {
            format!("Recent, {detail}")
        } else {
            detail.to_owned()
        };
        let label = match item.run {
            _ if manual_sync => item.settings_action().into(),
            Run::Setting(settings::Setting::Theme) if settings => "Color theme".into(),
            Run::Setting(settings::Setting::Focus) if settings => "Focus layout".into(),
            _ => label,
        };
        let detail = if settings && !self.searching_settings() {
            match item.run {
                Run::Setting(settings::Setting::Theme) if app.dark.is_none() => {
                    "Follows your system appearance.".to_owned()
                }
                Run::Setting(
                    settings::Setting::Theme
                    | settings::Setting::Zoom
                    | settings::Setting::WindowControls,
                ) => String::new(),
                Run::Setting(settings::Setting::Sidebars) => {
                    "Explorer and widgets stay on opposite sides of the editor.".to_owned()
                }
                Run::Setting(settings::Setting::Focus) => {
                    if app.chrome.layout == Layout::ActivePane {
                        "Shows only the active pane, without tabs, in focus mode."
                    } else {
                        "Keeps tabs and all panes visible in focus mode."
                    }
                    .to_owned()
                }
                _ => detail,
            }
        } else {
            detail
        };
        let editable = self.kind != Kind::Settings && item.run.shortcut_index().is_some();
        let subsetting = settings
            && !self.searching_settings()
            && item.group == "Integrations"
            && !matches!(item.label, "Apple Calendar" | "Apple Reminders");
        let id = if settings && item.group == "Integrations" {
            ElementId::from(SharedString::from(format!("integration-{}", item.label)))
        } else {
            ElementId::from(("command", index))
        };
        let expected = item.label;
        let query = ((self.kind == Kind::Commands && self.groups.is_none())
            || self.searching_settings())
        .then(|| self.field.read(cx).input.text());
        let mark = |text: SharedString| {
            if let Some(query) = &query {
                let spans = search_ui::ranges(&text, query);
                if !spans.is_empty() {
                    return search_ui::highlighted(text, spans, p).into_any_element();
                }
            }
            text.into_any_element()
        };
        let activate =
            move |app: &mut AppView, _: &ClickEvent, w: &mut Window, cx: &mut Context<AppView>| {
                if app.chrome.sheet.as_ref().is_some_and(|sheet| {
                    sheet.field.entity_id() == field
                        && sheet.hits.get(i) == Some(&index)
                        && sheet.entries[index].label == expected
                }) {
                    app.run_command(i, w, cx);
                }
            };
        let action =
            settings && enabled && choices.is_none() && !workspace_controls && !reminder_action;
        div()
            .id(id)
            .role(if reminder_action {
                Role::Button
            } else if settings {
                Role::Group
            } else {
                Role::ListBoxOption
            })
            .aria_label(label.clone())
            .aria_description(format!(
                "{}{}",
                if enabled { "" } else { "Unavailable. " },
                if reminder.is_some() || connect_reminders || task_visibility {
                    item.detail.as_str()
                } else {
                    &detail
                }
            ))
            .when(!item.shortcut.is_empty(), |row| {
                row.aria_keyshortcuts(item.shortcut.clone())
            })
            .when(!settings, |row| row.aria_selected(active))
            .when(active, |row| {
                row.aria_active_descendant()
                    .when(!settings, |row| row.bg(rgb(p.selected)))
            })
            .w_full()
            .when(!settings, |row| row.h(px(COMMAND_ROW_HEIGHT)))
            .when(settings, |row| {
                row.flex_shrink_0()
                    .min_h(px(if subsetting { 53. } else { 64. }))
                    .py(px(10.))
            })
            .flex()
            .items_center()
            .when(stacked, |el| el.flex_col().items_start())
            .when(reminder_header, |el| el.items_start())
            .gap(px(if settings && narrow { 7. } else { 12. }))
            .when(!settings, |row| row.rounded(px(9.)).px(px(12.)))
            .when(subsetting && !narrow, |row| row.pl(px(28.)))
            .when(
                !enabled && !matches!(item.run, Run::Setting(settings::Setting::CopyAgent)),
                |row| row.opacity(0.52),
            )
            // Reminders rows have one target. The switch consumes its own
            // click, while the rest of the row uses the same guarded command.
            .when(task_visibility && detail.is_empty(), |row| {
                row.tooltip(tip(item.detail.clone(), p))
            })
            .when(
                (reminder.is_some() || connect_reminders) && enabled,
                |row| {
                    row.cursor_pointer()
                        .hover(|style| style.bg(rgb(p.hover)))
                        .on_click(cx.listener(activate))
                        .when(!reminder_header && detail.is_empty(), |el| {
                            el.tooltip(tip(item.detail.clone(), p))
                        })
                },
            )
            .when(!settings, |row| {
                row.when(enabled && self.kind != Kind::Help, |row| {
                    row.cursor_pointer().on_click(cx.listener(activate))
                })
                .on_mouse_move(cx.listener(move |app, _, _, cx| {
                    if let Some(sheet) = &mut app.chrome.sheet
                        && sheet.field.entity_id() == field
                        && sheet.hits.get(i) == Some(&index)
                        && sheet.entries[index].label == expected
                        && (sheet.kind != Kind::Reminders || enabled)
                        && sheet.cursor != i
                    {
                        sheet.cursor = i;
                        cx.notify();
                    }
                }))
            })
            .when(!narrow && !subsetting, |row| {
                if item.group == "PDF"
                    || matches!(item.run, Run::Export | Run::Article | Run::OpenImported(_))
                {
                    row.child(icons::pdf_icon(px(metrics::ICON)))
                } else {
                    row.child(
                        mask(icon, p.muted)
                            .when(reminder_header, |icon| icon.mt(px(2.)))
                            .when(settings && !detail.is_empty(), |icon| icon.mt(px(-18.))),
                    )
                }
            })
            .child(
                div()
                    .min_w_0()
                    .when(stacked, |el| el.w_full().flex_shrink_0())
                    .when(!stacked, |el| el.flex_1())
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .when(settings, |label| {
                                label
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_height(px(metrics::BODY_LINE))
                                    .line_clamp(2)
                            })
                            .when(!settings, |label| {
                                label.truncate().font_weight(FontWeight::MEDIUM)
                            })
                            .child(mark(label.clone())),
                    )
                    .when(reminder_header, |body| {
                        body.children(app.reminder_status_row(p))
                    })
                    .when(!detail.is_empty(), |body| {
                        body.child(
                            div()
                                .when(settings, |el| el.line_clamp(2).line_height(px(17.)))
                                .when(!settings, |el| el.truncate())
                                .text_size(px(metrics::DETAIL))
                                .text_color(rgb(p.muted))
                                .child(mark(detail.into())),
                        )
                    }),
            )
            .when(reminder_action, |row| {
                let icon = if manual_sync {
                    mask(icons::REFRESH, p.muted).size(px(15.))
                } else {
                    icons::Direction::Right.chevron(p.muted, px(15.))
                };
                row.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .w(px(26.))
                        .child(icon),
                )
            })
            .when(action, |row| {
                let button = workspace_button(
                    ("settings-action", index),
                    label.clone(),
                    item.settings_action(),
                    p,
                )
                .on_click(cx.listener(activate));
                row.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(8.))
                        .when(stacked, |el| el.w_full())
                        .when(!item.shortcut.is_empty(), |el| {
                            if !matches!(item.run, Run::Setting(settings::Setting::Shortcut(_))) {
                                return el.child(keycap(item.shortcut.clone(), p));
                            }
                            if item.shortcuts.is_empty() {
                                return el.child(
                                    div()
                                        .text_size(px(metrics::DETAIL))
                                        .text_color(rgb(p.muted))
                                        .child("Unassigned"),
                                );
                            }
                            el.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .min_w_0()
                                    .max_w(px(190.))
                                    .gap(px(4.))
                                    .when(!stacked, |keys| keys.justify_end())
                                    .children(
                                        item.shortcuts
                                            .iter()
                                            .map(|key| keycap(menus::bindings::display(key), p)),
                                    ),
                            )
                        })
                        .child(button),
                )
            })
            .when_some(choices, |el, choices| el.child(choices))
            .when_some(item.recent_workspace.clone(), |row, target| {
                let recent_path = target.clone();
                row.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            workspace_button(
                                ("open-recent-workspace", index),
                                format!("Open {label} workspace"),
                                "Open",
                                p,
                            )
                            .on_click(cx.listener(
                                move |app, _, w, cx| {
                                    cx.stop_propagation();
                                    if app.chrome.sheet.as_ref().is_some_and(|sheet| {
                                        sheet.field.entity_id() == field
                                            && sheet.hits.get(i) == Some(&index)
                                            && sheet.entries[index].recent_workspace.as_ref()
                                                == Some(&recent_path)
                                    }) {
                                        app.run_command(i, w, cx);
                                    }
                                },
                            )),
                        )
                        .child(
                            Button::Ghost
                                .control(
                                    ("forget-workspace", index),
                                    format!("Remove {label} from recent workspaces"),
                                    p,
                                )
                                .tooltip(tip("Remove from recent workspaces  ⌘⌫", p))
                                .size(px(26.))
                                .px_0()
                                .child(mask(icons::TRASH, p.muted).size(px(14.)))
                                .on_click(cx.listener(move |app, _, w, cx| {
                                    cx.stop_propagation();
                                    if app
                                        .chrome
                                        .sheet
                                        .as_ref()
                                        .is_some_and(|sheet| sheet.field.entity_id() == field)
                                    {
                                        app.forget_workspace_setting(&target, w, cx);
                                    }
                                })),
                        ),
                )
            })
            .when(editable && active, |el| {
                el.child(
                    Button::Ghost
                        .control(
                            ("edit-command-shortcut", index),
                            format!("Edit shortcut for {label}"),
                            p,
                        )
                        .tooltip(tip("Edit shortcut  ⌥↵", p))
                        .size(px(26.))
                        .px_0()
                        .child(mask(icons::PENCIL, p.muted).size(px(14.)))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            if app.chrome.sheet.as_ref().is_some_and(|sheet| {
                                sheet.field.entity_id() == field
                                    && sheet.hits.get(i) == Some(&index)
                            }) {
                                app.edit_command_shortcut(i, w, cx);
                            }
                        })),
                )
            })
            .when(!settings && !item.shortcut.is_empty(), |el| {
                el.child(keycap(item.shortcut.clone(), p))
            })
    }
}

pub(super) fn commands_narrow(width: f32, kind: Kind) -> bool {
    width < if kind == Kind::Settings { 510. } else { 420. }
}

impl AppView {
    pub(in crate::standalone) fn command_layer(
        &self,
        body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let body = self.export_layer(body, p, w, cx);
        let body = self.article_notice(body, p, w, cx);
        let body = self.compose_notice(body, p, w, cx);
        let Some(sheet) = &self.chrome.sheet else {
            return body;
        };
        if sheet.binding.is_some() && sheet.shortcut_page().is_none() {
            return self.binding_layer(body, p, w, cx);
        }
        let title = match sheet.kind {
            Kind::Reminders => return self.reminder_list_layer(body, sheet, p, w, cx),
            Kind::Templates => return self.template_layer(sheet, body, p, w, cx),
            Kind::Article => return self.article_layer(sheet, body, p, w, cx),
            Kind::Extract => return self.compose_layer(sheet, body, p, w, cx),
            Kind::Help => "Keyboard shortcuts",
            Kind::Commands => "Commands",
            Kind::Settings => return self.settings_layer(body, sheet, p, w, cx),
        };
        let shortcut = match sheet.kind {
            Kind::Templates | Kind::Article | Kind::Reminders | Kind::Extract => {
                unreachable!()
            }
            Kind::Help => self.chrome.bindings.label(&menus::SearchShortcuts),
            Kind::Commands => self.chrome.bindings.label(&menus::CommandMenu),
            Kind::Settings => unreachable!(),
        };
        let viewport = w.viewport_size();
        let height = zoom::base(viewport.height);
        let surface = CommandSurface::new(zoom::base(viewport.width), height);
        let width = surface.width;
        let query_height = surface.query_height;
        let narrow = commands_narrow(width, sheet.kind);
        let small = height < 400.;
        let count = sheet.hits.len();
        let selection = sheet.hits.get(sheet.cursor).map(|&i| &sheet.entries[i]);
        let editable = selection.is_some_and(|e| e.run.shortcut_index().is_some());
        let chrome = 2.
            + query_height
            + 2. * search_ui::LIST_INSET
            + if small { 0. } else { search_ui::FOOTER_HEIGHT };
        let rows_height = surface.results_height(
            height,
            chrome,
            COMMAND_ROW_HEIGHT * count.max(2) as f32,
            COMMAND_ROW_HEIGHT,
        );
        let host = cx.entity();
        let hits = if count == 0 {
            div()
                .size_full()
                .flex()
                .justify_center()
                .items_center()
                .text_color(rgb(p.muted))
                .child(format!("No matching {}", title.to_lowercase()))
                .into_any_element()
        } else if let Some(groups) = &sheet.groups {
            sheet.actions_list(groups, p, narrow, cx)
        } else {
            uniform_list("command-results", count, move |range, _, cx| {
                host.update(cx, |app, cx| {
                    let Some(sheet) = &app.chrome.sheet else {
                        return Vec::new();
                    };
                    range
                        .take_while(|&i| i < sheet.hits.len())
                        .map(|i| sheet.row(app, i, p, narrow, cx))
                        .collect()
                })
            })
            .size_full()
            .track_scroll(&sheet.scroll)
            .into_any_element()
        };
        let show_context = sheet.kind == Kind::Commands && width >= 328.;
        let show_clear = sheet.field.read(cx).input.session.snapshot().len_bytes() > 0;
        let query = search_ui::header(icons::TERMINAL, px(query_height), false, p)
            .when(show_context, |bar| {
                let target = sheet
                    .resource
                    .as_ref()
                    .filter(|_| !sheet.board && width >= 454.)
                    .map(|path| {
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    });
                bar.child(search_ui::scope(
                    "Actions",
                    target,
                    px((width * 0.38 - 66.).max(60.)),
                    p,
                ))
            })
            .child(field_content(sheet.field.clone()))
            .when(!narrow && !show_clear && !shortcut.is_empty(), |el| {
                el.child(keycap(shortcut, p))
            })
            .when(show_clear, |row| {
                row.child(sheet.clear_search_button("clear-command-search", p, cx))
            });
        let choices = search_ui::results(
            "command-choices",
            "Results",
            px(rows_height),
            px(search_ui::LIST_INSET),
        )
        .child(hits)
        .when(count > 0, |view| {
            view.child(if let Some(groups) = &sheet.groups {
                VerticalScrollbar::list("action-scrollbar", groups, p.dark())
            } else {
                VerticalScrollbar::uniform("command-scrollbar", &sheet.scroll, p.dark())
            })
        });
        let card = surface
            .card("workspace-commands", title, p)
            .on_key_down(cx.listener(Self::command_key))
            .child(query)
            .child(choices)
            .when(!small, |el| {
                el.child(
                    search_ui::footer(p)
                        .when(!narrow, |row| row.child(keycap("↑↓", p)).child("Navigate"))
                        .child(div().flex_1())
                        .when(editable && !narrow, |row| {
                            row.child(keycap("⌥↵", p)).child("Edit shortcut")
                        })
                        .when(
                            sheet.kind != Kind::Help && selection.is_some_and(|e| e.enabled),
                            |row| row.child(keycap("↵", p)).child("Run"),
                        )
                        .child(keycap("esc", p))
                        .child(if sheet.parent.is_some() {
                            "Back"
                        } else {
                            "Close"
                        }),
                )
            });
        let overlay = surface
            .overlay(p)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, w, cx| {
                    app.dismiss_commands(w, cx);
                    cx.stop_propagation();
                }),
            )
            .child(menus::command_keys(card, &sheet.field, cx));
        body.child(sheet.opening.wrap(overlay, sheet.field.entity_id()))
    }
}
