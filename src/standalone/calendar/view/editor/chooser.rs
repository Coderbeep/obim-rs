//! Event pickers float over the agenda and remain reachable outside the
//! scrolled event card. Their parent controls retain keyboard focus.
use super::*;

pub(super) fn attached(
    trigger: Stateful<Div>,
    panel: Stateful<Div>,
    field: usize,
    form: &Form,
    p: Palette,
    w: &Window,
    cx: &Context<AppView>,
) -> Stateful<Div> {
    let owner = form.fields[field].entity_id();
    let (width, height, label) = match field {
        TITLE if form.actions_open => (180., 40., "More event actions"),
        TITLE => (276., 196., "Destination calendar"),
        START => (244., 290., "Choose start date"),
        END => (244., 290., "Choose end date"),
        START_TIME => (204., 172., "Choose start time"),
        END_TIME => (204., 172., "Choose end time"),
        _ => unreachable!(),
    };
    let actions = form.actions_open;
    let target = ui::HitBox::default();
    let viewport = w.viewport_size();
    let inset = px(metrics::VIEWPORT_INSET);
    let trigger_height = if field == TITLE {
        metrics::FIELD
    } else {
        metrics::CONTROL
    };
    let panel = ui::popover(p)
        .id(("event-chooser", owner))
        .role(if field == TITLE {
            Role::Menu
        } else {
            Role::Group
        })
        .aria_label(label)
        .relative()
        .w(px(width).min((viewport.width - inset * 2.).max(px(1.))))
        .p(px(4.))
        .rounded(px(9.))
        .bg(rgb(p.panel))
        .child(form.chooser_bounds.measure())
        .child(
            panel
                .max_h(px(height).min((viewport.height - inset * 2. - px(10.)).max(px(1.))))
                .overflow_y_scroll(),
        )
        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener({
            let target = target.clone();
            move |app, event: &MouseDownEvent, w, cx| {
                // A click outside the card is handled by calendar_outside_click.
                // A click on the trigger itself toggles the chooser on release.
                if let Some(form) = app.calendar.form_mut()
                    && form.fields[field].entity_id() == owner
                    && form.scroll.bounds().contains(&event.position)
                    && !target.get().contains(&event.position)
                {
                    if let Some(clock) = &form.clock {
                        w.focus(&form.fields[clock.field].focus_handle(cx), cx);
                    }
                    form.close_choosers();
                    cx.notify();
                }
            }
        }));
    trigger
        .relative()
        .child(reveal(form, field))
        .child(target.measure())
        .child(
            div().absolute().top_0().left_0().child(
                deferred(
                    anchored()
                        .position_mode(AnchoredPositionMode::Local)
                        .anchor(if actions {
                            Anchor::TopRight
                        } else {
                            Anchor::TopLeft
                        })
                        .attach(
                            Bounds::new(
                                Point::default(),
                                size(
                                    px(if actions { metrics::CONTROL } else { 0. }),
                                    px(trigger_height),
                                ),
                            ),
                            if actions {
                                Anchor::BottomRight
                            } else {
                                Anchor::BottomLeft
                            },
                        )
                        .offset(point(px(0.), px(metrics::POPOVER_GAP)))
                        .snap_to_window_with_margin(inset)
                        .child(panel),
                )
                .with_priority(2),
            ),
        )
}

impl AppView {
    pub(super) fn more_event_actions(
        &self,
        form: &Form,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let trigger = focus_button(
            icon_button(
                "more-event-actions",
                "More event actions",
                ui::icons::ELLIPSIS,
                p,
            ),
            &self.calendar.controls.more,
            p,
            w,
        )
        .aria_expanded(form.actions_open)
        .on_click(cx.listener(|app, _, w, cx| app.toggle_event_actions(w, cx)));
        if !form.actions_open {
            return trigger;
        }
        let menu = column().id("event-actions").child(
            Button::Danger
                .control("delete-event", "Delete event…", p)
                .role(Role::MenuItem)
                .aria_active_descendant()
                .tooltip(tip("Delete event (⌃Delete)", p))
                .justify_start()
                .gap(px(8.))
                .bg(rgb(p.fill))
                .child(mask(ui::icons::TRASH, p.error).size(px(14.)))
                .child("Delete event…")
                .on_click(cx.listener(|app, _, w, cx| {
                    cx.stop_propagation();
                    app.delete_from_actions(w, cx);
                })),
        );
        attached(trigger, menu, TITLE, form, p, w, cx)
    }

    pub(super) fn event_metadata(
        &self,
        form: &Form,
        calendar: Option<&Calendar>,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let name = calendar.map_or_else(|| "Choose a calendar".to_owned(), Calendar::display_name);
        let expanded = form.destination_focus.is_some();
        let can_change = self.calendar.can_change_destination(form) || expanded;
        let help = if can_change {
            format!("{name}\nChange calendar (⌥↓ in the title)")
        } else {
            name.clone()
        };
        let mut destination = focus_button(
            Button::Outline.action(
                "event-calendar",
                format!("Calendar: {name}"),
                can_change,
                p,
                cx.listener(|app, _, w, cx| app.toggle_event_calendars(w, cx)),
            ),
            &self.calendar.controls.destination,
            p,
            w,
        )
        // The destination still identifies the calendar receiving the event
        // when there are no other writable calendars to choose from.
        .when(!can_change, |el| el.opacity(1.))
        .tooltip(tip(help, p))
        .aria_expanded(expanded)
        .when(expanded, |el| el.border_color(rgb(p.ring)))
        .h(px(metrics::FIELD))
        .gap(px(8.))
        .flex_1()
        .child(dot(calendar.map_or(p.muted, |c| color(&c.color))).flex_shrink_0())
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(
            mask(ui::icons::CHEVRON, p.muted)
                .size(px(13.))
                .flex_shrink_0(),
        );
        if let Some(selected) = &form.destination_focus {
            let options = column()
                .id("event-calendar-options")
                .gap(px(2.))
                .track_scroll(&form.destination_scroll)
                .children(self.calendar.writable(form.source()).map(|c| {
                    let id = c.id.clone();
                    let name = c.display_name();
                    let checked = id == form.draft.calendar_id;
                    Button::Ghost
                        .control(
                            SharedString::from(format!("event-calendar-option-{id}")),
                            name.clone(),
                            p,
                        )
                        .role(Role::MenuItemRadio)
                        .aria_toggled(accesskit::Toggled::from(checked))
                        .tooltip(tip(name.clone(), p))
                        .when(&id == selected, |el| {
                            el.aria_active_descendant().bg(rgb(p.fill))
                        })
                        .gap(px(8.))
                        .child(dot(color(&c.color)))
                        .child(div().min_w_0().flex_1().truncate().child(name))
                        .when(checked, |el| {
                            el.child(mask(ui::icons::CHECK, p.text).size(px(13.)))
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            app.choose_event_calendar(id.clone(), cx)
                        }))
                }))
                .when(
                    self.calendar.writable(form.source()).next().is_none(),
                    |el| el.child(detail("No writable calendars available.", p).p(px(6.))),
                );
            destination = attached(destination, options, TITLE, form, p, w, cx);
        }
        row().flex_shrink_0().child(destination).child(
            focus_button(
                ui::switch("all-day", "All day", form.draft.all_day, false, p)
                    .rounded(px(metrics::CONTROL_RADIUS)),
                &self.calendar.controls.all_day,
                p,
                w,
            )
            .flex_row_reverse()
            .tooltip(tip("All day (⌃⇧A)", p))
            .gap(px(6.))
            .child(detail("All day", p))
            .on_click(cx.listener(|app, _, w, cx| app.set_all_day(w, cx))),
        )
    }
}
