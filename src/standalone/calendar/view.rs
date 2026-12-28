//! Apple Calendar agenda, event and settings popovers, and keyboard routing.
mod clock;
mod controls;
mod editor;
mod menu;
mod popover;
mod settings;
use super::*;
use accesskit::Role;
pub(super) use clock::Clock;
pub(super) use controls::EventControls;
pub(super) use menu::EventMenu;
use obim_native_editor::ui::context_menu::ContextMenuExt;
pub(super) use popover::{Popover, event_key};
use ui::{
    ActionExt, Button, Palette, backdrop, dot, error_message, focus_button, icon_button, mask,
    metrics, muted as detail, tip,
};

const EVENT_WIDTH: f32 = 428.;
pub(super) const AGENDA_CONNECT: &str = "agenda-connect";

pub(super) fn color(text: &str) -> u32 {
    text.strip_prefix('#')
        .filter(|s| s.len() == 6)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .unwrap_or(0x5788c4)
}

pub(super) fn month_colors(events: &[Arc<Event>]) -> impl Iterator<Item = u32> + '_ {
    let mut seen = std::collections::HashSet::new();
    events
        .iter()
        .map(|event| (event.calendar_id.as_str(), event.color.as_str()))
        .filter(move |(calendar, _)| seen.insert(*calendar))
        .take(2)
        .map(|(_, ink)| color(ink))
}

fn row() -> Div {
    ui::row().gap(px(8.))
}

fn column() -> Div {
    ui::column().gap(px(6.))
}

fn event_range(event: &Event, panel: &Panel, p: Palette) -> Div {
    let zone = match panel {
        Panel::ReadOnly(_, _, zone) => Some(zone.as_str()),
        _ => None,
    };
    let (start, end, zone) = event.detail_range(zone);
    column()
        .gap(px(4.))
        .mt(px(4.))
        .when(event.all_day, |el| el.child(detail("All day", p)))
        .children([("Starts", start), ("Ends", end)].map(|(label, value)| {
            row()
                .flex_wrap()
                .gap(px(4.))
                .child(detail(label, p).w(px(48.)))
                .child(value)
        }))
        .when_some(zone, |el, name| {
            el.child(detail(format!("Times in {name}"), p))
        })
}

impl State {
    fn can_retry_calendar_read(&self) -> bool {
        self.prefs.enabled && !self.loading && !self.connecting
    }
}

impl AppView {
    fn retry_calendar_read(&mut self, cx: &mut Context<Self>) {
        if self.calendar.can_retry_calendar_read() {
            self.refresh_calendar(cx);
        }
    }

    pub(super) fn recheck_access_button(
        &self,
        id: &'static str,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = if self.calendar.loading {
            "Checking access…"
        } else {
            "Recheck access"
        };
        Button::Ghost
            .action(
                id,
                label,
                self.calendar.can_retry_calendar_read(),
                p,
                cx.listener(|app, _, _, cx| app.retry_calendar_read(cx)),
            )
            .child(label)
    }

    pub(super) fn agenda_connect_button(
        &self,
        p: Palette,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let state = &self.calendar;
        if !state.enabled() || state.no_calendars() || !state.data.status.can_connect() {
            return None;
        }
        let label = CalendarSetting::Connect.label();
        let help = if state.connecting {
            "Waiting for permission…"
        } else {
            "Ask macOS for full access to your calendars."
        };
        let caption = if state.connecting { help } else { label };
        let button = Button::Ghost
            .action(
                AGENDA_CONNECT,
                label,
                !state.connecting && !state.modal(),
                p,
                cx.listener(|app, _, w, cx| {
                    if !app.calendar.connecting
                        && !app.calendar.modal()
                        && app.calendar.data.status.can_connect()
                        && let Some(key) = app.event_range_key()
                        && key.range.is_some()
                    {
                        app.load_calendar(key, true, w, cx);
                        cx.notify();
                    }
                }),
            )
            .w_full()
            .h_auto()
            .min_h(px(metrics::CONTROL))
            .py(px(4.))
            .bg(rgb(p.fill))
            .aria_description(help)
            .tooltip(tip(help, p))
            .child(div().min_w_0().text_center().child(caption));
        #[cfg(feature = "markdown-check")]
        let button = button
            .relative()
            .child(state.popover.trigger(AGENDA_CONNECT.into()));
        Some(button)
    }

    pub(in crate::standalone) fn calendar_event_action(
        &self,
        day: NaiveDate,
        p: Palette,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let state = &self.calendar;
        if !state.event_primary() || state.writable(None).next().is_none() {
            return None;
        }
        let key = event_key(day, None);
        let expanded = state.popover.expanded(&key);
        Some(
            Button::Ghost
                .control(
                    key.clone(),
                    format!("Add event for {}", day.format("%b %-d, %Y")),
                    p,
                )
                .on_click(cx.listener(move |app, _, w, cx| app.new_calendar_event(day, w, cx)))
                .relative()
                .aria_expanded(expanded)
                .aria_keyshortcuts("E")
                .a11y_synthetic_children(|b| {
                    b.parent_node().set_has_popup(accesskit::HasPopup::Dialog);
                })
                .tooltip(tip("New Apple Calendar event (E)\nNew task (N)", p))
                .px(px(7.))
                .gap(px(3.))
                .bg(rgb(if expanded { p.hover } else { p.fill }))
                .text_size(px(metrics::DETAIL))
                .font_weight(FontWeight::MEDIUM)
                .child("Add event")
                .child(state.popover.trigger(key)),
        )
    }

    pub(in crate::standalone) fn agenda_more_button(
        &self,
        id: &'static str,
        label: &'static str,
        p: Palette,
    ) -> Stateful<Div> {
        let button = Button::Ghost
            .text(id, "Show more", p)
            .aria_label(label)
            .w_full();
        #[cfg(feature = "markdown-check")]
        let button = button
            .relative()
            .child(self.calendar.popover.trigger(id.into()));
        button
    }

    pub(in crate::standalone) fn calendar_agenda(
        &self,
        day: NaiveDate,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let state = &self.calendar;
        if !state.prefs.enabled {
            return None;
        }
        let section = column()
            .id("agenda-events")
            .role(Role::Group)
            .aria_label("Events on selected day")
            .mt(px(6.));
        if state.needs_calendar_choice() {
            return Some(
                section.child(
                    Button::Ghost
                        .text("access-events", "Choose calendars", p)
                        .aria_description("No calendars are selected.")
                        .tooltip(tip("No calendars are selected.", p))
                        .on_click(cx.listener(|app, _, w, cx| app.show_calendar_settings(w, cx))),
                ),
            );
        }
        let events = state.events(day);
        // Keep access and recovery actions available even when a day has no events.
        let error = state.error.as_ref().or(state.watch_error.as_ref());
        if events.is_empty() && state.data.status == Access::Authorized && error.is_none() {
            return None;
        }
        let mut section = section
            .when(state.loading, |el| {
                el.a11y_synthetic_children(|b| b.parent_node().set_busy())
            })
            .when(!events.is_empty(), |el| {
                el.child(
                    row()
                        .child(
                            Button::Ghost
                                .control("event-settings", "Calendar settings", p)
                                .flex_1()
                                .justify_start()
                                .px(px(4.))
                                .text_color(rgb(p.muted))
                                .text_size(px(metrics::DETAIL))
                                .child("Events")
                                .child(mask(ui::icons::SETTINGS, p.muted).size(px(12.)))
                                .tooltip(tip("Apple Calendar settings", p))
                                .on_click(
                                    cx.listener(|app, _, w, cx| app.show_calendar_settings(w, cx)),
                                ),
                        )
                        .child(
                            icon_button(
                                "agenda-options",
                                "Event options (⇧F10)",
                                ui::icons::ELLIPSIS,
                                p,
                            )
                            .aria_label("Event options")
                            .aria_keyshortcuts("Shift+F10")
                            .menu_trigger(
                                &state.events_anchor,
                                matches!(state.panel, Some(Panel::Options(_))),
                            )
                            .on_click(cx.listener(|app, _, w, cx| app.event_keyboard_menu(w, cx))),
                        ),
                )
            });
        let limit = state
            .page
            .filter(|(d, _)| *d == day)
            .map_or(AGENDA_PAGE, |(_, n)| n);
        for event in events.iter().take(limit) {
            let key = event_key(day, Some(event));
            let expanded = state.popover.expanded(&key);
            let item = event.clone();
            let context = item.clone();
            let title = event.name().to_owned();
            let time = event.label(day);
            let mut label = format!("{title}, {time}, {}", event.calendar_name);
            if event.read_only
                || !state.prefs.allow_editing
                || !state.data.capabilities.details
                || !state.data.capabilities.update
            {
                label.push_str(", read-only");
            }
            let tooltip = if event.location.trim().is_empty() {
                label.clone()
            } else {
                format!("{label}\n{}", event.location.trim())
            };
            let stacked = width <= 250.;
            let title = div()
                .min_w_0()
                .line_clamp(3)
                .font_weight(FontWeight::MEDIUM)
                .child(title);
            let time = detail(time, p);
            let text = if stacked {
                column().gap(px(1.)).child(title).child(time)
            } else {
                row()
                    .items_start()
                    .child(title.flex_1())
                    .child(time.max_w(relative(0.4)).text_right().flex_shrink_0())
            };
            section = section.child(
                Button::Ghost
                    .control(key.clone(), label, p)
                    .relative()
                    .h_auto()
                    .gap(px(8.))
                    .aria_expanded(expanded)
                    .a11y_synthetic_children(|b| {
                        b.parent_node().set_has_popup(accesskit::HasPopup::Dialog)
                    })
                    .when(expanded, |el| el.bg(rgb(p.hover)))
                    .child(state.popover.trigger(key))
                    .tooltip(tip(tooltip, p))
                    .px(px(4.))
                    .py(px(6.))
                    .child(dot(color(&event.color)).flex_shrink_0())
                    .child(text.flex_1())
                    .on_context_menu(cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                        app.event_row_menu(day, context.clone(), e.position, w, cx);
                    }))
                    .on_click(
                        cx.listener(move |app, _, w, cx| app.open_event(item.clone(), w, cx)),
                    ),
            );
        }
        if events.len() > limit {
            section = section.child(
                self.agenda_more_button("more-events", "Show more events", p)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.calendar.page = Some((day, limit + AGENDA_PAGE));
                        cx.notify();
                    })),
            );
        }
        if let Some(error) = error {
            let warning = if events.is_empty() {
                error.clone()
            } else {
                format!("{error} Events may be out of date.")
            };
            section = section.child(error_message("calendar-loading-warning", warning, p));
            if state.data.status == Access::Authorized {
                section = section.child(
                    Button::Ghost
                        .action(
                            "refresh-events",
                            "Retry loading events",
                            state.can_retry_calendar_read(),
                            p,
                            cx.listener(|app, _, _, cx| app.retry_calendar_read(cx)),
                        )
                        .child("Retry loading events"),
                );
            }
        } else if events.is_empty()
            && let Some(label) = state.data.status.restriction()
        {
            section = section.child(detail(label, p).text_center().px(px(6.)));
        }
        if let Some(connect) = self.agenda_connect_button(p, cx) {
            section = section.child(connect);
        } else if state.data.status == Access::Unchecked {
            section = section.child(self.recheck_access_button("agenda-recheck", p, cx));
        } else if matches!(state.data.status, Access::Denied | Access::Restricted) {
            section = section.child(
                Button::Ghost.text("agenda-privacy", "Calendar privacy settings", p)
                    .on_click(cx.listener(|app, _, _, cx| {
                        if app.calendar.prefs.enabled && matches!(app.calendar.data.status, Access::Denied | Access::Restricted) {
                            cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars");
                        }
                    })),
            ).child(
                self.recheck_access_button("agenda-recheck", p, cx),
            );
        }
        Some(section)
    }

    pub(in crate::standalone) fn calendar_layer(
        &self,
        body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.calendar;
        let Some(panel) = &state.panel else {
            return body;
        };
        let viewport = w.viewport_size();
        let dropdown = state.dropdown();
        let sheet = state.picker_open(Picker::Review);
        let (width, height) = if sheet {
            (
                (zoom::base(viewport.width) - 32.).clamp(1., 500.),
                (zoom::base(viewport.height) - 48.).max(1.),
            )
        } else {
            (
                (zoom::base(viewport.width) - metrics::VIEWPORT_INSET * 2.)
                    .clamp(1., if dropdown { 308. } else { EVENT_WIDTH }),
                (zoom::base(viewport.height) - metrics::VIEWPORT_INSET * 2.).max(1.),
            )
        };
        let (heading, content) = match panel {
            Panel::Options(options) => {
                return body.child(options.render(p, &state.focus, w, cx));
            }
            Panel::Settings(picker) => (
                if sheet {
                    "Unfinished event saves"
                } else {
                    CalendarSetting::Pick(*picker).label()
                },
                self.calendar_options(p, height, cx),
            ),
            Panel::Loading(event) | Panel::Unavailable(event, _) | Panel::ReadOnly(event, ..) => (
                "Event details",
                column()
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(event.name().to_owned()),
                    )
                    .when(!event.location.is_empty(), |el| {
                        el.child(detail(event.location.clone(), p))
                    })
                    .child(
                        row()
                            .child(dot(color(&event.color)))
                            .child(event.calendar_name.clone()),
                    )
                    .child(event_range(event, panel, p))
                    .child(match panel {
                        Panel::Loading(_) => detail("Opening event details…", p),
                        Panel::Unavailable(_, error) => {
                            div().child(error_message("event-unavailable", error.to_owned(), p))
                        }
                        Panel::ReadOnly(_, reason, _) => detail(reason.clone(), p),
                        _ => unreachable!(),
                    })
                    .when(!matches!(panel, Panel::Loading(_)), |el| {
                        el.child(
                            row()
                                .mt(px(6.))
                                .pt(px(8.))
                                .border_t_1()
                                .border_color(rgb(p.line))
                                .flex_wrap()
                                .justify_end()
                                .when(matches!(panel, Panel::Unavailable(..)), |el| {
                                    el.child(
                                        focus_button(
                                            Button::Ghost.text(
                                                "event-retry",
                                                "Retry loading event details",
                                                p,
                                            ),
                                            &state.controls.retry,
                                            p,
                                            w,
                                        )
                                        .bg(rgb(p.fill))
                                        .on_click(
                                            cx.listener(|app, _, w, cx| {
                                                app.retry_event_detail(w, cx)
                                            }),
                                        ),
                                    )
                                })
                                .child(self.close_event_button("Close", p, w, cx))
                                .child(self.open_calendar_button(p, w, cx)),
                        )
                    }),
            ),
            Panel::Editor(form) => (
                if form.detail.is_some() {
                    "Edit event"
                } else {
                    "New event"
                },
                self.event_fields(form, width, p, w, cx),
            ),
        };
        let mut card = ui::popover(p)
            .id("calendar-dialog")
            .role(if dropdown { Role::Menu } else { Role::Dialog })
            .aria_label(heading)
            .track_focus(&state.focus)
            .w(px(width))
            .max_h(px(height))
            .p(px(if dropdown {
                4.
            } else if sheet {
                16.
            } else {
                12.
            }))
            .gap(px(if dropdown { 4. } else { 10. }))
            .rounded(px(if dropdown { 9. } else { 13. }))
            .bg(rgb(p.panel))
            .line_height(px(metrics::BODY_LINE))
            .on_mouse_down_out(cx.listener(move |app, event: &MouseDownEvent, w, cx| {
                if sheet {
                    if event.button == MouseButton::Left {
                        app.close_calendar_panel(w, cx);
                    }
                } else {
                    app.calendar_outside_click(event, w, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &menus::MoveLineDown, w, cx| app.event_alt_down(w, cx)))
            .on_action(cx.listener(|app, _: &menus::BlankLine, w, cx| app.submit_event(w, cx)))
            .on_action(
                cx.listener(|app, _: &menus::RefreshExplorer, w, cx| {
                    app.reload_current_event(w, cx)
                }),
            )
            .capture_key_down(cx.listener(|app, event, w, cx| app.calendar_input_key(event, w, cx)))
            .on_key_down(cx.listener(|app, event, w, cx| app.calendar_panel_key(event, w, cx)));
        if !dropdown {
            card = card.child(
                row()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(heading),
                    )
                    .when(!state.saving && !state.confirming(), |el| {
                        el.child(
                            icon_button("calendar-dialog-close", "Close", ui::icons::CLOSE, p)
                                .on_click(
                                    cx.listener(|app, _, w, cx| app.close_calendar_panel(w, cx)),
                                ),
                        )
                    }),
            );
        }
        if let Some(error) = &state.edit_error {
            card = card.child(error_message("event-edit-error", error.to_owned(), p));
        }
        if state.popover.switch_warning && state.data.status == Access::Authorized {
            card = card.child(error_message(
                "event-switch-warning",
                "Finish or cancel the current event before switching to another event.",
                p,
            ));
        }
        if !sheet {
            if !dropdown {
                // Scroll the whole event card, including a long recovery
                // message, on the smaller side of a compact window.
                card = card.overflow_y_scroll().track_scroll(
                    state
                        .form()
                        .map_or(&state.controls.scroll, |form| &form.scroll),
                );
            }
            let content = content.when(!dropdown, |el| el.flex_shrink_0());
            return body.child(state.popover.render(card.child(content), dropdown, p));
        }
        body.child(
            backdrop()
                .justify_center()
                .child(card.overflow_y_scroll().child(content.flex_shrink_0())),
        )
    }

    fn calendar_panel_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.saving || self.calendar.form().is_some_and(|f| f.held(cx)) {
            return;
        }
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        match key {
            "escape" => self.close_calendar_panel(w, cx),
            "enter" | "space" | " " if e.is_held => {}
            _ if matches!(self.calendar.panel, Some(Panel::Settings(_))) => {
                self.calendar_option_key(key, m.shift, w, cx)
            }
            _ => return,
        };
        cx.stop_propagation();
    }
}
