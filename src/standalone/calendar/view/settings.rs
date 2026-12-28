use super::*;
use uuid::Uuid;

struct OptionRow {
    action: OptionAction,
    label: String,
    hint: String,
    checked: Option<bool>,
    color: Option<u32>,
}

impl OptionRow {
    fn new(action: OptionAction, label: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            action,
            label: label.into(),
            hint: hint.into(),
            checked: None,
            color: None,
        }
    }

    fn check(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    fn calendar(mut self, calendar: &Calendar) -> Self {
        self.color = Some(color(&calendar.color));
        self
    }
}

impl State {
    pub(in crate::standalone::calendar) fn reveal_setting(&self) {
        if self.dropdown()
            && let Some(index) = self
                .settings_rows()
                .iter()
                .position(|row| row.action == self.selection)
        {
            self.settings_scroll.scroll_to_item(index);
        }
    }

    fn settings_rows(&self) -> Vec<OptionRow> {
        use OptionAction::*;
        let prefs = &self.prefs;
        // A live permission change may remove the parent control. Keep the
        // open menu inert until dismissed, without replacing it with Connect,
        // Enable or another action under the user's pointer.
        let Some(Panel::Settings(picker)) = self.panel else {
            return vec![];
        };
        if !prefs.enabled
            || self.prefs_error.is_some()
            || picker != Picker::Review && self.data.status != Access::Authorized
            || picker == Picker::Destination
                && (!prefs.allow_editing || !self.data.capabilities.create)
        {
            return vec![];
        }
        let mut rows = vec![];
        if picker == Picker::Visible {
            rows.push(
                OptionRow::new(
                    All,
                    "All calendars, including new ones",
                    "Visible calendars",
                )
                .check(prefs.visible_calendar_ids.is_none()),
            );
            for c in &self.data.calendars {
                let hint = format!(
                    "{}{}",
                    c.source_title,
                    if c.read_only { " (view only)" } else { "" }
                );
                rows.push(
                    OptionRow::new(Calendar(c.id.clone()), &c.title, hint)
                        .calendar(c)
                        .check(prefs.visible(&c.id)),
                );
            }
        }
        if picker == Picker::Destination {
            let preferred = prefs.default_calendar_id.as_ref();
            rows.push(
                OptionRow::new(
                    Default(None),
                    "Apple default",
                    self.data
                        .system_default
                        .as_ref()
                        .and_then(|id| self.data.calendars.iter().find(|c| &c.id == id))
                        .map_or_else(
                            || "Choose a visible, writable calendar.".to_owned(),
                            |calendar| {
                                if !prefs.visible(&calendar.id) {
                                    format!(
                                        "{} is hidden. Choose another calendar.",
                                        calendar.title
                                    )
                                } else if calendar.read_only {
                                    format!(
                                        "{} is view only. Choose another calendar.",
                                        calendar.title
                                    )
                                } else {
                                    calendar.display_name()
                                }
                            },
                        ),
                )
                .check(preferred.is_none()),
            );
            for c in self.writable(None) {
                rows.push(
                    OptionRow::new(Default(Some(c.id.clone())), &c.title, &c.source_title)
                        .calendar(c)
                        .check(preferred == Some(&c.id)),
                );
            }
        }
        if picker != Picker::Review {
            return rows;
        }
        if let Some(error) = &self.receipts_error {
            rows.push(OptionRow::new(
                ReloadReceipts,
                CalendarSetting::ReloadReceipts.label(),
                error,
            ));
        } else if !self.pending.is_empty() {
            rows.push(OptionRow::new(
                Open,
                "Open Apple Calendar",
                "Check if each event was saved.",
            ));
            for receipt in &self.pending {
                if let Ok(id) = Uuid::parse_str(&receipt.id) {
                    let interval = &receipt.input.interval;
                    let when = interval
                        .start_day
                        .map(|d| d.format("%d-%m-%Y").to_string())
                        .or_else(|| {
                            interval
                                .start
                                .as_ref()
                                .and_then(|s| s.parse::<chrono::DateTime<chrono::Utc>>().ok())
                                .map(|t| {
                                    t.with_timezone(&Local)
                                        .format("%-d %b %Y at %H:%M")
                                        .to_string()
                                })
                        })
                        .unwrap_or_else(|| {
                            receipt
                                .when
                                .with_timezone(&Local)
                                .format("%-d %b %Y at %H:%M")
                                .to_string()
                        });
                    rows.push(OptionRow::new(
                        Resolve(id),
                        format!("I checked “{}”", receipt.input.title),
                        format!("Save unconfirmed at {when}"),
                    ));
                }
            }
        }

        rows
    }
}

impl AppView {
    pub(in crate::standalone) fn change_calendar_setting(
        &mut self,
        setting: CalendarSetting,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use CalendarSetting::*;
        if self.calendar.modal()
            || self.provider_settings_id().is_none()
            || !self
                .calendar
                .integration_rows()
                .iter()
                .any(|(s, _, enabled)| s == &setting && *enabled)
        {
            return;
        }
        if !self.integrations_open() {
            self.show_provider_settings("Integrations", setting.label(), w, cx);
            if !self.integrations_open() {
                return;
            }
        }
        let action = match setting {
            Pick(picker) => {
                self.open_calendar_options(picker, w, cx);
                return;
            }
            ReloadPreferences => OptionAction::ReloadPreferences,
            ReloadReceipts => OptionAction::ReloadReceipts,
            Enabled => OptionAction::Enabled,
            Dots => OptionAction::Dots,
            Editing => OptionAction::Edit,
            Connect => OptionAction::Connect,
            Privacy => OptionAction::Privacy,
            Retry => OptionAction::Refresh,
        };
        self.calendar_apply(action, w, cx);
        if let Some(error) = self.calendar.edit_error.take() {
            Self::error("Apple Calendar", &error, w, cx);
        }
        self.refresh_provider_settings(cx);
    }

    pub(super) fn calendar_options(&self, p: Palette, height: f32, cx: &Context<Self>) -> Div {
        let options = self.calendar.settings_rows();
        let dropdown = self.calendar.dropdown();
        let review = self.calendar.picker_open(Picker::Review);
        if review && options.is_empty() {
            return detail("No unfinished event saves.", p).p(px(8.));
        }
        if options.is_empty() {
            return detail("This Calendar setting is no longer available.", p).p(px(8.));
        }
        let mut section = column().min_h_0();
        if review {
            section = section.child(detail(
                "Check these saves in Apple Calendar before clearing a notice. Clearing a notice leaves the event unchanged.",
                p,
            ));
        } else if let Some(error) = &self.calendar.error {
            section = section.child(error_message("calendar-option-error", error.to_owned(), p));
        }
        let separate_all = dropdown && options.len() > 1;
        let rows = options.into_iter().map(|option| {
            let action = option.action;
            let name = option.label.clone();
            let radio = matches!(action, OptionAction::Default(_));
            let help = format!("{}\n{}", option.label, option.hint);
            let disabled = self.calendar.connecting;
            let label = div()
                .min_w_0()
                .when(dropdown, |el| el.flex_1())
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(option.label);
            let text = if dropdown {
                row().flex_1().child(label).when(
                    !matches!(action, OptionAction::All | OptionAction::Default(None)),
                    |el| el.child(detail(option.hint.clone(), p).max_w(px(116.)).truncate()),
                )
            } else {
                column()
                    .flex_1()
                    .gap(px(2.))
                    .child(label)
                    .child(detail(option.hint.clone(), p).truncate())
            };
            row()
                .id(SharedString::from(format!("calendar-setting-{action:?}")))
                .role(if dropdown && radio {
                    Role::MenuItemRadio
                } else if dropdown {
                    Role::MenuItemCheckBox
                } else {
                    Role::Button
                })
                .aria_label(name)
                .aria_description(option.hint)
                .tooltip(tip(help, p))
                .h(px(if dropdown { metrics::FIELD } else { 50. }))
                .px(px(if dropdown { 7. } else { 10. }))
                .rounded(px(if dropdown {
                    metrics::SMALL_RADIUS
                } else {
                    metrics::CONTROL_RADIUS
                }))
                .when(separate_all && matches!(action, OptionAction::All), |el| {
                    el.mb(px(4.)).border_b_1().border_color(rgb(p.line))
                })
                .flex_shrink_0()
                .when_some(option.checked, |el, v| {
                    el.aria_toggled(accesskit::Toggled::from(v))
                })
                .when(action == self.calendar.selection, |el| {
                    el.aria_active_descendant().bg(rgb(p.fill))
                })
                .when(!disabled, |el| el.hover(move |e| e.bg(rgb(p.fill))))
                .on_click_if(
                    !disabled,
                    cx.listener(move |app, _, w, cx| {
                        app.apply_calendar_choice(action.clone(), w, cx);
                    }),
                )
                .when_some(option.color, |el, ink| el.child(dot(ink)))
                .child(text)
                .child(if dropdown {
                    div()
                        .size(px(15.))
                        .flex_shrink_0()
                        .when(option.checked == Some(true), |el| {
                            el.child(mask(ui::icons::CHECK, p.text).size(px(15.)))
                        })
                } else {
                    div().text_color(rgb(p.muted)).child("›")
                })
        });
        section.child(
            div()
                .id("calendar-settings-list")
                .overflow_y_scroll()
                .min_h_0()
                .max_h(px(if dropdown {
                    (height - 10.).clamp(metrics::FIELD, 320.)
                } else {
                    (height - 110.).clamp(72., 510.)
                }))
                .track_scroll(&self.calendar.settings_scroll)
                .children(rows),
        )
    }

    pub(super) fn calendar_option_key(
        &mut self,
        key: &str,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.calendar.dropdown() && key == "tab" {
            self.restore_calendar_focus(w, cx);
            return;
        }
        let rows = self.calendar.settings_rows();
        let n = rows.len();
        if n == 0 {
            return;
        }
        // A refresh may reorder, remove or replace the focused calendar.
        // Return must never silently select the account now at its index.
        let old = rows
            .iter()
            .position(|row| row.action == self.calendar.selection);
        let selected = match key {
            "home" => 0,
            "end" => n - 1,
            "up" | "tab" if key == "up" || shift => old.map_or(n - 1, |i| (i + n - 1) % n),
            "down" | "tab" => old.map_or(0, |i| (i + 1) % n),
            "enter" | "space" | " " => {
                if let Some(i) = old {
                    self.apply_calendar_choice(rows[i].action.clone(), w, cx);
                }
                return;
            }
            _ => return,
        };
        self.calendar.selection = rows[selected].action.clone();
        self.calendar.settings_scroll.scroll_to_item(selected);
        cx.notify();
    }

    fn apply_calendar_choice(
        &mut self,
        action: OptionAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Validate the active picker again. A catalog change can remove a
        // row between mouse-down and click or while a key is held.
        if self
            .calendar
            .settings_rows()
            .iter()
            .any(|r| r.action == action)
        {
            self.calendar_apply(action, w, cx);
        }
    }

    fn calendar_apply(&mut self, action: OptionAction, w: &mut Window, cx: &mut Context<Self>) {
        use OptionAction::*;
        if self.calendar.saving || self.calendar.connecting && action != Enabled {
            return;
        }
        if self.calendar.modal() {
            self.calendar.selection = action.clone();
        }
        let selected_destination = self.calendar.picker_open(Picker::Destination);
        let mut prefs = self.calendar.prefs.clone();
        self.calendar.edit_error = None;
        let enabling = !prefs.enabled && action == Enabled;
        match action {
            ReloadPreferences => {
                self.calendar.load(&self.explorer.store);
                if self.calendar.prefs_error.is_none() {
                    self.calendar.selection = Enabled;
                    if self.calendar.enabled() {
                        self.reload_receipts();
                    }
                }
                cx.notify();
                return;
            }
            ReloadReceipts => {
                self.reload_receipts();
                if self.calendar.picker_open(Picker::Review)
                    && self.calendar.pending.is_empty()
                    && self.calendar.receipts_error.is_none()
                {
                    self.restore_calendar_focus(w, cx);
                }
                cx.notify();
                return;
            }
            Enabled => prefs.enabled = !prefs.enabled,
            Dots => prefs.show_month_dots = !prefs.show_month_dots,
            Edit => prefs.allow_editing = !prefs.allow_editing,
            All => prefs.visible_calendar_ids = prefs.visible_calendar_ids.is_none().then(Vec::new),
            Calendar(id) => {
                let ids = prefs.visible_calendar_ids.get_or_insert_with(|| {
                    self.calendar
                        .data
                        .calendars
                        .iter()
                        .map(|c| c.id.clone())
                        .collect()
                });
                if ids.contains(&id) {
                    ids.retain(|v| v != &id);
                } else {
                    ids.push(id);
                }
            }
            Default(id) => prefs.default_calendar_id = id,
            Connect => {
                if let Some(key) = self.event_range_key() {
                    self.load_calendar(key, true, w, cx);
                    cx.notify();
                }
                return;
            }
            Refresh => {
                self.refresh_calendar(cx);
                return;
            }
            Privacy => {
                cx.open_url(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars",
                );
                return;
            }
            Open => {
                cx.open_url("file:///System/Applications/Calendar.app");
                return;
            }
            Resolve(id) => {
                let owner = self.calendar.edit_generation;
                let answer = w.prompt(PromptLevel::Warning, "Did you check this event in Apple Calendar?", Some("This clears the unconfirmed creation notice. It does not create, change or remove an event."),
                    &[PromptButton::cancel("Cancel"),PromptButton::new("Clear notice")], cx);
                cx.spawn_in(w, async move |app, cx| {
                    if matches!(answer.await, Ok(1)) {
                        let _ = app.update_in(cx, |app, w, cx| {
                            if !app.calendar.picker_open(Picker::Review)
                                || app.calendar.edit_generation != owner
                                || !app
                                    .calendar
                                    .pending
                                    .iter()
                                    .any(|receipt| Uuid::parse_str(&receipt.id) == Ok(id))
                            {
                                return;
                            }
                            if let Err(error) = receipts::resolve(
                                &app.explorer.store,
                                app.calendar.provider.id(),
                                id,
                            ) {
                                app.calendar.edit_error = Some(error.to_string());
                            }
                            app.reload_receipts();
                            if app.calendar.pending.is_empty()
                                && app.calendar.edit_error.is_none()
                                && app.calendar.receipts_error.is_none()
                            {
                                app.restore_calendar_focus(w, cx);
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
                return;
            }
        }
        match self
            .explorer
            .store
            .save(&self.calendar.settings_name(), &prefs)
        {
            Ok(()) => {
                self.calendar.prefs = prefs;
                if !self.calendar.prefs.enabled {
                    self.calendar.clear();
                    self.calendar.connecting = false;
                    self.calendar.selection = OptionAction::Enabled;
                } else if enabling {
                    self.reload_receipts();
                } else if selected_destination {
                    self.restore_calendar_focus(w, cx);
                } else if self.calendar.picker_open(Picker::Visible) {
                    // The menu stays open for multi-selection. Keep the
                    // underlying names, count and destination hint in sync.
                    self.refresh_provider_settings(cx);
                }
            }
            Err(error) => {
                self.calendar.edit_error = Some(format!("Couldn’t save Calendar settings. {error}"))
            }
        }
        cx.notify();
    }
}
