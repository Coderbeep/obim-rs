//! An in-memory provider. Neither the virtual window nor these fixtures
//! start a helper, inspect the user's calendars or request permission.
mod integrations;
use super::*;
use bridge::Transport;
use chrono::{NaiveDateTime, TimeZone};
use explorer::check::Check;
use obim_calendar::{CreateJournal, Interval, Notify, stamp};
use protocol::{Reply, Request};
use serde_json::{Value, json};
use std::{fs, sync::Mutex};

pub(super) const DAY: &str = "2024-02-29";

type WeakNotify = std::sync::Weak<dyn Fn(Result<(), String>) + Send + Sync>;

#[derive(Default)]
pub(in crate::standalone) struct Fake {
    pub granted: Mutex<bool>,
    pub requests: Mutex<Vec<Value>>,
    stream: Mutex<Option<WeakNotify>>,
    pub fail_create: Mutex<Option<bool>>,
    fail_catalog: Mutex<bool>,
    fail_detail: Mutex<bool>,
    recurring_detail: Mutex<bool>,
    pub fail_update: Mutex<bool>,
}

#[cfg(test)]
impl AppView {
    pub(in crate::standalone) fn simulated_calendar(&mut self) -> Arc<Fake> {
        let provider = Arc::new(Fake::default());
        *provider.granted.lock().unwrap() = true;
        self.calendar.provider = Arc::new(Apple(provider.clone()));
        self.calendar.prefs.enabled = true;
        self.calendar.prefs.allow_editing = true;
        provider
    }
}

fn at(day: &str, time: &str) -> String {
    let time = NaiveDateTime::parse_from_str(&format!("{day} {time}"), "%Y-%m-%d %H:%M").unwrap();
    stamp(
        Local
            .from_local_datetime(&time)
            .earliest()
            .unwrap()
            .to_utc(),
    )
}

pub(super) fn sample(id: &str) -> Value {
    let readonly = id == "holiday";
    let mut event = json!({
        "id":id, "calendarId":if readonly {"holidays"} else {"work"},
        "calendarName":if readonly {"Holidays"} else {"Observatory"},
        "color":if readonly {"#39A285"} else {"#8F71D6"},
        "title":if readonly {"Leap day"} else {"Pick up the telescope"},
        "location":if readonly {""} else {"West terrace"},
        "start":at(DAY,if readonly {"00:00"} else {"10:00"}),
        "end":if readonly {at("2024-03-01","00:00")} else {at(DAY,"10:30")},
        "allDay":readonly,"readOnly":readonly,
    });
    if readonly {
        event["startDay"] = json!(DAY);
        event["endDayExclusive"] = json!("2024-03-01");
    }
    event
}

pub(super) fn detail(id: &str) -> Value {
    let row = sample(id);
    let readonly = id == "holiday";
    let interval = if readonly {
        json!({"allDay":true,"startDay":DAY,"endDayExclusive":"2024-03-01"})
    } else {
        json!({"allDay":false,"start":row["start"],"end":row["end"],"timeZone":time::system_zone()})
    };
    json!({
        "event":row, "canEdit":!readonly, "interval":interval,
        "reference":{"id":id,"sourceId":"account","calendarId":row["calendarId"],"eventIdentifier":id,
            "itemIdentifier":id,"lookupStart":row["start"],"original":"10000","displayTimeZone":time::system_zone()},
        "revision":"a".repeat(64), "readOnlyReason":if readonly {Some("Calendar is view only.")} else {None}
    })
}

fn apply_interval(row: &mut Value, interval: &Interval) {
    row["allDay"] = json!(interval.all_day);
    row["startDay"] = json!(interval.start_day);
    row["endDayExclusive"] = json!(interval.end_day_exclusive);
    if interval.all_day {
        row["start"] = json!(at(&interval.start_day.unwrap().to_string(), "00:00"));
        row["end"] = json!(at(
            &interval.end_day_exclusive.unwrap().to_string(),
            "00:00"
        ));
    } else {
        row["start"] = json!(interval.start);
        row["end"] = json!(interval.end);
    }
}

impl Transport for Fake {
    fn perform(&self, request: &Request) -> Result<Reply, Failure> {
        self.requests
            .lock()
            .unwrap()
            .push(serde_json::to_value(request).unwrap());
        if matches!(request, Request::Connect) {
            *self.granted.lock().unwrap() = true;
        }
        let granted = *self.granted.lock().unwrap();
        let mut result =
            json!({"success":true,"status":if granted {"authorized"} else {"notDetermined"}});
        match request {
            Request::Connect => {}
            Request::Calendars => {
                if std::mem::take(&mut *self.fail_catalog.lock().unwrap()) {
                    return Err(Failure::before("Could not check Calendar access."));
                }
                result["calendars"] = if granted {
                    json!([
                        {"id":"work","title":"Observatory","sourceId":"account","sourceTitle":"iCloud","color":"#8F71D6","readOnly":false},
                        {"id":"holidays","title":"Holidays","sourceId":"account","sourceTitle":"iCloud","color":"#39A285","readOnly":true},
                        {"id":"home","title":"Home","sourceId":"other","sourceTitle":"On My Mac","color":"#DD8124","readOnly":false}
                    ])
                } else {
                    json!([])
                };
                result["defaultCalendarId"] = json!("work");
            }
            Request::Events { .. } => {
                assert!(granted);
                result["events"] = json!([sample("holiday"), sample("pickup"), sample("pickup")]);
            }
            Request::Detail { id, .. } => {
                if std::mem::take(&mut *self.fail_detail.lock().unwrap()) {
                    return Err(Failure::before(
                        "Event details are temporarily unavailable.",
                    ));
                }
                result["detail"] = detail(id);
                if std::mem::take(&mut *self.recurring_detail.lock().unwrap()) {
                    // A summary may look writable until the helper inspects
                    // the series. No editable interval or revision is available.
                    let detail = &mut result["detail"];
                    detail["canEdit"] = json!(false);
                    detail["readOnlyReason"] = json!("Edit recurring events in Apple Calendar.");
                    detail["revision"] = Value::Null;
                    detail["interval"] = Value::Null;
                }
            }
            Request::ResolveWallTime {
                day,
                time,
                time_zone,
            } => {
                let wall =
                    NaiveDateTime::parse_from_str(&format!("{day} {time}"), "%Y-%m-%d %H:%M")
                        .unwrap();
                let times = MacZone::named(time_zone).unwrap().choices(wall);
                result["times"] = json!(times.into_iter().map(stamp).collect::<Vec<_>>());
            }
            Request::Create { input } => {
                if let Some(uncertain) = *self.fail_create.lock().unwrap() {
                    return Err(Failure {
                        uncertain,
                        message: "Connection interrupted.".into(),
                    });
                }
                let mut row = sample("new");
                row["title"] = json!(input.title);
                row["calendarId"] = json!(input.calendar_id);
                apply_interval(&mut row, &input.interval);
                result["event"] = row;
            }
            Request::Update {
                expected_revision,
                patch,
                ..
            } => {
                assert_eq!(expected_revision, &"a".repeat(64));
                if std::mem::take(&mut *self.fail_update.lock().unwrap()) {
                    return Err(Failure::before("This event changed in Apple Calendar."));
                }
                let mut row = sample("pickup");
                if let Some(calendar) = &patch.calendar_id {
                    row["calendarId"] = json!(calendar);
                }
                if let Some(interval) = &patch.interval {
                    apply_interval(&mut row, interval);
                }
                if let Some(title) = &patch.title {
                    row["title"] = json!(title);
                }
                result["event"] = row;
            }
            Request::Delete {
                expected_revision, ..
            } => {
                assert_eq!(expected_revision, &"a".repeat(64));
                result["deleted"] = json!(true);
            }
        }
        serde_json::from_value(result).map_err(Failure::uncertain)
    }

    fn watch(&self, events: Notify) -> Result<Box<dyn Send>, String> {
        *self.stream.lock().unwrap() = Some(Arc::downgrade(&events));
        Ok(Box::new(events))
    }
}

fn type_title(h: &mut Check, title: &str) {
    h.update(|app, _, cx| {
        app.calendar.form().unwrap().fields[0].update(cx, |field, cx| {
            field.input.replace(None, title).unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.update(|app, _, _| assert_eq!(app.calendar.form().unwrap().draft.fields[0], title));
}

fn revoke(h: &mut Check, provider: &Fake, day: NaiveDate) {
    *provider.granted.lock().unwrap() = false;
    h.update(|app, _, cx| app.refresh_calendar(cx));
    h.draw();
    h.draw();
    h.update(|app, _, _| {
        assert_eq!(app.calendar.data.status, Access::NotDetermined);
        assert_eq!(app.calendar.event_count(day), 0);
        assert!(app.calendar.watch.is_none());
        assert!(app.calendar.data.calendars.is_empty());
        assert!(!app.calendar.editable_form());
    });
}

fn exercise_agenda_connect(h: &mut Check, provider: &Fake, day: NaiveDate) {
    let id = view::AGENDA_CONNECT.into();
    let connect = |app: &AppView, cx: &Context<AppView>, enabled| {
        let button = app.agenda_connect_button(ui::Palette::LIGHT, cx).unwrap();
        let mut node = accesskit::Node::new(button.a11y_role().unwrap());
        button.write_a11y_info(&mut node);
        assert_eq!(node.role(), accesskit::Role::Button);
        assert_eq!(node.label(), Some("Connect Apple Calendar"));
        assert_eq!(node.supports_action(accesskit::Action::Click), enabled);
    };
    let target = h.update(|app, _, cx| {
        assert_eq!(app.calendar.data.status, Access::NotDetermined);
        assert!(app.calendar.data.status.restriction().is_none());
        assert!(
            app.calendar_event_action(day, ui::Palette::LIGHT, cx)
                .is_none()
        );
        connect(app, cx, true);
        app.calendar.connecting = true;
        connect(app, cx, false);
        app.calendar.connecting = false;
        app.calendar.popover.rect(&id).unwrap()
    });
    h.capture("calendar-connect-compact.png");
    let prompts = || {
        provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["type"] == "connect")
            .count()
    };
    assert_eq!(prompts(), 0);
    // The full button, including the space outside its caption, requests access.
    h.click(
        f32::from(target.left() + px(8.)),
        f32::from(target.center().y),
    );
    h.draw();
    h.update(|app, _, cx| {
        assert_eq!(app.calendar.data.status, Access::Authorized);
        assert_eq!(app.calendar.event_count(day), 2);
        assert!(app.agenda_connect_button(ui::Palette::LIGHT, cx).is_none());
        assert!(app.calendar.popover.rect(&id).is_none());
    });
    assert_eq!(prompts(), 1);
    h.capture("calendar-events-compact.png");
}

fn exercise_access_retry(h: &mut Check, provider: &Fake) {
    let check_action = |app: &AppView, cx: &Context<AppView>, enabled| {
        let button = app.recheck_access_button("event-recheck", ui::Palette::LIGHT, cx);
        let mut node = accesskit::Node::new(button.a11y_role().unwrap());
        button.write_a11y_info(&mut node);
        assert_eq!(node.supports_action(accesskit::Action::Click), enabled);
    };

    // Hold the loading state across frames so the virtual provider cannot
    // finish before we exercise activation and both directions of Tab.
    h.update(|app, w, cx| {
        assert!(app.calendar.controls.retry.is_focused(w));
        app.calendar.loading = true;
        check_action(app, cx, false);
        cx.notify();
    });
    h.draw();
    h.key("enter");
    h.key("space");
    h.key("tab");
    h.key("shift-tab");
    h.update(|app, w, cx| {
        assert!(!app.calendar.refresh);
        assert!(app.calendar.controls.close.is_focused(w));
        app.calendar.loading = false;
        cx.notify();
    });
    h.draw();
    h.key("tab");
    *provider.fail_catalog.lock().unwrap() = true;
    h.key("space");
    h.draw();
    h.update(|app, w, cx| {
        assert_eq!(app.calendar.data.status, Access::Unchecked);
        assert!(app.calendar.error.is_some());
        assert!(app.calendar.controls.retry.is_focused(w));
        check_action(app, cx, true);
    });
}

fn exercise_time_controls(h: &mut Check) {
    h.key("tab");
    h.key("alt-down");
    h.update(|app, _, _| assert!(app.calendar.form().unwrap().clock.is_some()));
    h.key("up");
    h.key("escape");
    h.update(|app, w, cx| {
        let form = app.calendar.form().unwrap();
        assert!(form.clock.is_none());
        assert!(form.fields[time::START_TIME].read(cx).has_focus(w));
        assert_eq!(form.draft.fields[time::START_TIME], "10:00");
    });
    for key in [
        "alt-down",
        "0",
        "9",
        "tab",
        "3",
        "8",
        "ctrl-enter",
        "cmd-enter",
    ] {
        h.key(key);
    }
    h.update(|app, _, _| {
        let form = app.calendar.form().unwrap();
        assert!(form.clock.is_some());
        assert_eq!(form.draft.fields[time::START_TIME], "10:00");
    });
    h.capture("calendar-time-picker.png");
    h.key("enter");
    h.update(|app, _, _| {
        let form = app.calendar.form().unwrap();
        assert_eq!(form.draft.fields[time::START_TIME], "09:38");
        assert_eq!(form.draft.fields[time::END_TIME], "10:08");
    });
    h.key("up");
    h.update(|app, _, _| {
        let form = app.calendar.form().unwrap();
        assert_eq!(form.draft.fields[time::START_TIME], "09:53");
        assert_eq!(form.draft.fields[time::END_TIME], "10:23");
    });
}

fn row_menu(h: &mut Check, day: NaiveDate) {
    h.update(|app, w, cx| {
        let current = app
            .calendar
            .events(day)
            .iter()
            .find(|row| row.id == "pickup")
            .unwrap()
            .clone();
        app.event_row_menu(day, current, point(px(950.), px(525.)), w, cx);
    });
    h.draw();
    h.update(|app, _, _| assert!(matches!(app.calendar.panel, Some(Panel::Options(_)))));
}

fn trigger(h: &mut Check, day: NaiveDate, id: Option<&str>) -> Bounds<Pixels> {
    h.update(|app, _, _| {
        let event = id.map(|id| {
            app.calendar
                .events(day)
                .iter()
                .find(|row| row.id == id)
                .unwrap()
                .as_ref()
        });
        app.calendar
            .popover
            .rect(&view::event_key(day, event))
            .expect("visible event trigger")
    })
}

fn click(h: &mut Check, bounds: Bounds<Pixels>) {
    let at = bounds.center();
    h.click(zoom::base(at.x), zoom::base(at.y));
}

fn popover_bounds(h: &mut Check) -> Bounds<Pixels> {
    h.update(|app, w, _| {
        let rect = app.calendar.popover.bounds.get();
        let size = w.viewport_size();
        assert!(app.calendar.modal() && !rect.is_empty());
        assert!(rect.left() >= px(8.) && rect.top() >= px(8.), "{rect:?}");
        assert!(
            rect.right() <= size.width - px(8.) && rect.bottom() <= size.height - px(8.),
            "{rect:?}"
        );
        rect
    })
}

fn chooser_bounds(h: &mut Check) -> Bounds<Pixels> {
    h.update(|app, w, _| {
        let form = app.calendar.form().unwrap();
        let rect = form.chooser_bounds.get();
        let size = w.viewport_size();
        assert!(form.choosing() && !rect.is_empty());
        assert!(rect.left() >= px(0.) && rect.top() >= px(0.), "{rect:?}");
        assert!(
            rect.right() <= size.width && rect.bottom() <= size.height,
            "{rect:?}"
        );
        rect
    })
}

fn exercise_local_review(h: &mut Check, day: NaiveDate) {
    let open = |host: &mut Check| {
        host.key("space");
        host.update(|app, _, _| {
            assert!(
                app.tasks
                    .menu_row("Review unfinished event saves…")
                    .is_some()
            );
        });
        for key in ["end", "up", "enter"] {
            host.key(key);
        }
        host.update(|app, _, _| assert!(app.calendar.picker_open(Picker::Review)));
    };
    open(h);
    h.key("enter");
    let (store, root) = h.update(|app, _, _| {
        assert!(app.calendar.pending.is_empty());
        (
            app.explorer.store.clone(),
            app.explorer.root().unwrap().to_owned(),
        )
    });
    h.key("escape");
    // A lost acknowledgment survives closing the review. Listing it while
    // all calendars are hidden never re-attempts the provider write.
    let dir = receipts::directory(&store, apple::ID).unwrap();
    let mut draft = time::Draft::new(
        day,
        "work".into(),
        Local::now().to_utc(),
        time::system_zone(),
    )
    .unwrap();
    draft.change(time::TITLE, "Night sky calibration".into());
    let id = uuid::Uuid::new_v4();
    receipts::Journal::new(&store, &root, id)
        .claim(apple::ID, &draft.input().unwrap())
        .unwrap();
    open(h);
    h.key("end");
    h.update(|app, _, _| {
        assert_eq!(app.calendar.selection, OptionAction::Resolve(id));
        assert_eq!(app.calendar.pending.len(), 1);
    });
    h.capture("calendar-unfinished-saves.png");
    h.key("escape");
    assert_eq!(receipts::unresolved(&dir).unwrap().len(), 1);
    receipts::resolve(&store, apple::ID, id).unwrap();
}

fn exercise_visibility(h: &mut Check, day: NaiveDate, provider: &Fake) {
    h.update(|app, _, cx| {
        let state = &mut app.calendar;
        assert!(state.event_primary());
        assert_eq!(
            state.month_event_summary(day).as_deref(),
            Some("2 events, Holidays, Observatory")
        );
        state.prefs.show_month_dots = false;
        assert!(state.month_event_summary(day).is_none());
        assert_eq!(state.event_dots(day).count(), 0);
        assert_eq!(state.event_count(day), 2);
        state.prefs.show_month_dots = true;
        state.prefs.allow_editing = false;
        cx.notify();
    });
    h.draw();
    h.update(|app, _, _| {
        assert!(!app.calendar.event_primary());
        assert!(
            app.calendar
                .popover
                .rect(&view::event_key(day, None))
                .is_none()
        );
    });
    h.capture("calendar-tasks-primary.png");
    let before = provider.requests.lock().unwrap().len();
    h.update(|app, _, cx| {
        app.calendar.prefs.allow_editing = true;
        app.calendar.prefs.visible_calendar_ids = Some(vec![]);
        cx.notify();
    });
    h.draw();
    h.key("pagedown");
    h.key("pageup");
    h.update(|app, _, _| {
        assert_eq!(app.calendar_day(), day);
        assert!(!app.calendar.event_primary());
        assert_eq!(app.calendar.event_count(day), 0);
        assert!(app.calendar.watch.is_none());
        assert!(app.calendar.key.is_none());
    });
    h.capture("calendar-none-selected.png");
    exercise_local_review(h, day);
    assert_eq!(provider.requests.lock().unwrap().len(), before);
    h.update(|app, _, cx| {
        app.calendar.prefs.visible_calendar_ids = None;
        cx.notify();
    });
    h.draw();
    h.draw();
    h.key("space");
    h.update(|app, _, _| {
        assert!(app.tasks.menu_row("New task").is_some());
        assert!(app.tasks.menu_row("New event").is_some());
    });
    h.key("escape");
}

fn exercise_unknown_creation(h: &mut Check, provider: &Fake) {
    let creates = || {
        provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|v| v["type"] == "create")
            .count()
    };
    let count = creates();
    *provider.fail_create.lock().unwrap() = Some(true);
    h.key("e");
    type_title(h, "Interrupted observation");
    h.key("enter");
    assert_eq!(creates(), count);
    h.key("cmd-enter");
    h.draw();
    h.update(|app, w, cx| {
        assert!(app.calendar.form().unwrap().uncertain);
        assert!(!app.calendar.editable_form());
        app.show_calendar_settings(w, cx);
        assert!(!app.integrations_open());
        app.review_uncertain_create(app.calendar.edit_generation.wrapping_sub(1), w, cx);
        assert!(app.calendar.form().unwrap().uncertain);
    });
    h.capture("calendar-uncertain-create-compact.png");
    *provider.fail_create.lock().unwrap() = None;
    for key in ["enter", "cmd-enter", "ctrl-enter", "tab"] {
        h.key(key);
    }
    h.update(|app, w, _| assert!(app.calendar.controls.review.is_focused(w)));
    h.key("enter");
    h.update(|app, _, _| {
        assert!(app.calendar.picker_open(Picker::Review));
        assert_eq!(app.calendar.pending.len(), 1);
        assert_eq!(
            app.calendar.pending[0].input.title,
            "Interrupted observation"
        );
    });
    h.key("end");
    h.capture("calendar-review-compact.png");
    h.key("escape");
    h.update(|app, w, _| {
        assert!(app.inspector.focus.is_focused(w));
        let dir = app.calendar.receipts_dir(&app.explorer.store).unwrap();
        assert_eq!(receipts::unresolved(&dir).unwrap().len(), 1);
    });
    assert_eq!(creates(), count + 1);
}

fn exercise_popovers(h: &mut Check, day: NaiveDate) {
    let holiday = trigger(h, day, Some("holiday"));
    let details = popover_bounds(h);
    assert_eq!(details.right() + px(8.), holiday.left());
    h.update(|app, w, _| assert!(app.calendar.controls.close.is_focused(w)));
    h.key("tab");
    h.update(|app, w, _| assert!(app.calendar.controls.open.is_focused(w)));
    h.capture("calendar-event-details.png");
    h.key("shift-tab");
    h.update(|app, w, _| assert!(app.calendar.controls.close.is_focused(w)));
    // Replacing an unmodified card takes only one click, with keyboard
    // focus in the new event title. The same row keeps its existing editor.
    let pickup = trigger(h, day, Some("pickup"));
    click(h, pickup);
    h.draw();
    h.update(|app, w, cx| assert!(app.calendar.form().unwrap().fields[0].read(cx).has_focus(w)));
    let editor = popover_bounds(h);
    assert_eq!(editor.right() + px(8.), pickup.left());
    let generation = h.update(|app, _, _| app.calendar.edit_generation);
    for key in ["tab", "space", "cmd-enter", "ctrl-enter"] {
        h.key(key);
    }
    h.update(|app, w, _| {
        assert!(app.calendar.controls.more.is_focused(w));
        assert!(app.calendar.form().unwrap().actions_open);
    });
    chooser_bounds(h);
    h.capture("calendar-event-actions.png");
    h.key("enter");
    let keep = h.update(|app, w, _| {
        let ask = app.calendar.form().unwrap().confirm.as_ref().unwrap();
        assert!(ask.keep.is_focused(w) && ask.kind == edit::Decision::Delete);
        ask.keep.clone()
    });
    h.capture("calendar-delete-confirm.png");
    // A click outside the form must not confirm or throw away the editor.
    h.click(8., 8.);
    h.update(|app, _, _| assert!(app.calendar.confirming()));
    h.key("escape");
    h.key("ctrl-delete");
    h.update(|app, w, cx| {
        app.answer_event_confirmation(&keep, true, w, cx);
        assert!(app.calendar.confirming() && !app.calendar.saving);
    });
    h.key("escape");
    h.update(|app, w, _| {
        assert!(app.calendar.controls.more.is_focused(w));
        assert!(!app.calendar.form().unwrap().choosing());
    });
    h.key("shift-tab");
    click(h, pickup);
    h.update(|app, _, _| assert_eq!(app.calendar.edit_generation, generation));

    // The form is independent of the agenda. A missing row during a
    // refresh keeps the last visible anchor and never jumps to another row.
    let rows = h.update(|app, _, cx| {
        cx.notify();
        Arc::make_mut(&mut app.calendar.data)
            .rows
            .remove(&day)
            .unwrap()
    });
    h.draw();
    assert_eq!(popover_bounds(h), editor);
    h.update(|app, _, cx| {
        Arc::make_mut(&mut app.calendar.data).rows.insert(day, rows);
        cx.notify();
    });
    h.draw();
    let new = trigger(h, day, None);
    click(h, new);
    h.update(|app, _, _| assert!(app.calendar.form().unwrap().detail.is_none()));
    let original = popover_bounds(h);
    assert_eq!(original.right() + px(8.), new.left());
    h.capture("calendar-new-event.png");
    h.key("tab");
    h.update(|app, w, _| assert!(app.calendar.controls.destination.is_focused(w)));
    h.key("space");
    let menu = chooser_bounds(h);
    assert_eq!(popover_bounds(h), original);
    h.capture("calendar-event-chooser.png");
    // Click a different account and then restore the original one. Neither
    // action should close the event editor or change its placement.
    h.click(
        zoom::base(menu.center().x),
        zoom::base(menu.top() + px(18.)),
    );
    h.update(|app, _, _| {
        let form = app.calendar.form().unwrap();
        assert!(!form.choosing());
        assert_eq!(form.draft.calendar_id, "home");
    });
    for key in ["alt-down", "end", "enter"] {
        h.key(key);
    }
    h.update(|app, _, _| assert!(!app.calendar.form().unwrap().changed()));
    // Dismissal must not eat the pointer event or steal focus back from
    // the note. Returning with Escape, however, targets the selected day.
    h.click(440., 325.);
    h.update(|app, w, cx| {
        assert!(!app.calendar.modal());
        assert!(app.editor.read(cx).has_focus(w));
    });
    click(h, holiday);
    h.draw();
    h.key("escape");
    h.update(|app, w, _| assert!(app.inspector.focus.is_focused(w)));
    click(h, holiday);
    h.draw();
    h.update(|app, _, _| assert!(matches!(app.calendar.panel, Some(Panel::ReadOnly(..)))));
}

fn exercise_event_menu(h: &mut Check, day: NaiveDate, provider: &Fake) {
    h.key("shift-f10");
    h.update(|app, _, _| assert!(matches!(app.calendar.panel, Some(Panel::Options(_)))));
    h.key("end");
    h.key("right");
    h.capture("calendar-event-options.png");
    h.key("escape");
    h.update(|app, _, _| assert!(matches!(app.calendar.panel, Some(Panel::Options(_)))));
    h.key("escape");
    h.update(|app, w, _| {
        assert!(app.inspector.focus.is_focused(w));
        assert!(!app.calendar.modal());
    });

    // A provider refresh moved the row while a destructive menu was open.
    // Even the same ID on the same calendar can no longer be the target.
    row_menu(h, day);
    h.key("end");
    h.update(|app, _, cx| {
        let rows = Arc::make_mut(&mut app.calendar.data)
            .rows
            .get_mut(&day)
            .unwrap();
        let row = rows.iter_mut().find(|row| row.id == "pickup").unwrap();
        Arc::make_mut(row).start += chrono::Duration::minutes(1);
        cx.notify();
    });
    h.key("enter");
    h.update(|app, _, cx| {
        assert!(!app.calendar.modal());
        app.refresh_calendar(cx);
    });
    h.draw();
    h.draw();
    // The day menu must honor the same occurrence check. Simulate moving
    // the last item to a new account without changing its ID or start.
    h.key("space");
    h.update(|app, _, _| assert!(app.tasks.menu_row("Events").is_some()));
    for key in ["end", "up", "up", "right", "end"] {
        h.key(key);
    }
    h.update(|app, _, cx| {
        let rows = Arc::make_mut(&mut app.calendar.data)
            .rows
            .get_mut(&day)
            .unwrap();
        let row = rows.iter_mut().find(|row| row.id == "pickup").unwrap();
        Arc::make_mut(row).calendar_id = "home".into();
        cx.notify();
    });
    h.key("enter");
    h.update(|app, _, cx| {
        assert!(!app.calendar.modal() && !app.tasks.popup_open());
        app.refresh_calendar(cx);
    });
    h.draw();
    h.draw();
    assert!(
        !provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| r["type"] == "detail" || r["type"] == "delete")
    );

    // The first event is view-only. End must skip its disabled Delete action.
    for key in ["shift-f10", "home", "right", "end", "enter"] {
        h.key(key);
    }
}

fn long_agenda(day: NaiveDate) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Agenda");
    fs::create_dir(&root).unwrap();
    for i in 0..=AGENDA_PAGE {
        fs::write(root.join(format!("Note{i}.md")), format!(
            "---\ntype: task\ntask-status: open\ntask-title: Check {i}\ntask-stage: doing\ntask-project: Lab\ntask-due: {day}\n---\n"
        )).unwrap();
    }
    let provider = Arc::new(Fake::default());
    *provider.granted.lock().unwrap() = true;
    let mut host = Check::new(None, 1160., 1140.);
    host.choose(&root);
    host.update(|app, w, cx| {
        app.calendar.provider = Arc::new(Apple(provider));
        app.calendar.prefs.enabled = true;
        app.select_calendar_day(day, w, cx);
    });
    host.draw();
    host.draw();
    host.update(|app, _, cx| {
        assert_eq!(app.calendar_count(day), AGENDA_PAGE + 1);
        assert!(app.calendar.data.status == Access::Authorized);
        let rows = Arc::make_mut(&mut app.calendar.data)
            .rows
            .get_mut(&day)
            .unwrap();
        for index in rows.len()..=AGENDA_PAGE {
            let mut item: Event = serde_json::from_value(sample(&format!("row{index}"))).unwrap();
            item.provider_id = apple::ID.to_owned();
            rows.push(Arc::new(item));
        }
        cx.notify();
    });
    host.draw();
    let more = |host: &mut Check, id: &'static str| {
        host.update(|app, _, _| app.calendar.popover.rect(&id.into()))
    };
    let events = more(&mut host, "more-events").unwrap();
    assert!(more(&mut host, "calendar-more-tasks").is_some());
    click(&mut host, events);
    assert!(more(&mut host, "more-events").is_none());
    let tasks = more(&mut host, "calendar-more-tasks").unwrap();
    click(&mut host, tasks);
    assert!(more(&mut host, "calendar-more-tasks").is_none());
    host.update(|app, _, cx| {
        assert_eq!(app.calendar_day(), day);
        // An empty day must stay empty during a refresh. Losing the selected
        // account still leaves a route back to calendar selection.
        Arc::make_mut(&mut app.calendar.data).rows.clear();
        let p = ui::Palette::LIGHT;
        for loading in [true, false] {
            app.calendar.loading = loading;
            assert!(app.calendar_agenda(day, 270., p, cx).is_none());
        }
        app.calendar.prefs.visible_calendar_ids = Some(vec!["removed-account".to_owned()]);
        assert!(app.calendar.needs_calendar_choice());
        assert!(app.calendar_agenda(day, 270., p, cx).is_some());
        assert!(!app.calendar.no_calendars());
    });
}

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    integrations::run(output.clone());
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Program");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("Field notes.md"),
        "# Field notes\n\nThe night sky in February.",
    )
    .unwrap();
    let store = explorer::Store::at(&dir.path().join("Preferences"));
    let provider = Arc::new(Fake::default());
    let day: NaiveDate = DAY.parse().unwrap();
    long_agenda(day);
    let mut h = Check::new(output.clone(), 1160., 780.);
    h.choose(&root);
    h.row("Field notes.md");
    h.update(|app, w, cx| {
        app.explorer.store = store.clone();
        app.calendar.provider = Arc::new(Apple(provider.clone()));
        app.select_calendar_day(day, w, cx);
    });
    h.draw();
    h.key("space");
    h.update(|app, _, _| {
        assert!(app.tasks.menu_row("Calendar settings…").is_some());
        assert!(
            app.tasks
                .menu_row("Review unfinished event saves…")
                .is_none()
        );
    });
    h.key("end");
    h.key("enter");
    let settings = h.update(|app, _, _| {
        assert!(app.integrations_open() && !app.calendar.modal());
        app.provider_settings_id().unwrap()
    });
    assert!(provider.requests.lock().unwrap().is_empty());
    h.key("enter");
    h.draw();
    h.update(|app, _, _| assert_eq!(app.calendar.data.status, Access::NotDetermined));
    assert_eq!(provider.requests.lock().unwrap().len(), 1);
    h.key("down");
    h.key("enter");
    h.draw();
    h.update(|app, _, _| {
        assert_eq!(app.calendar.data.status, Access::Authorized);
        assert_eq!(app.calendar.event_count(day), 2);
        assert!(!app.calendar.prefs.allow_editing);
    });
    h.capture("calendar-settings.png");
    // Connect disappeared. Navigate explicitly to Allow event editing.
    for key in ["home", "down", "down", "down", "enter"] {
        h.key(key);
    }
    h.update(|app, _, _| {
        assert_eq!(app.provider_settings_id(), Some(settings));
        assert!(app.calendar.prefs.allow_editing);
    });
    h.key("escape");
    h.draw();
    h.update(|app, w, _| {
        assert!(app.calendar.can_add_event());
        assert!(app.inspector.focus.is_focused(w));
    });
    exercise_visibility(&mut h, day, &provider);
    let watcher = provider.stream.lock().unwrap().clone().unwrap();
    let n = provider.requests.lock().unwrap().len();
    watcher.upgrade().unwrap()(Ok(()));
    h.draw();
    h.draw();
    assert!(provider.requests.lock().unwrap().len() > n);
    h.capture("calendar-events.png");
    exercise_event_menu(&mut h, day, &provider);
    h.draw();
    h.update(|app, _, _| assert!(matches!(app.calendar.panel, Some(Panel::ReadOnly(..)))));
    exercise_popovers(&mut h, day);
    h.key("enter");
    h.update(|app, _, _| assert!(!app.calendar.modal()));
    *provider.recurring_detail.lock().unwrap() = true;
    row_menu(&mut h, day);
    for key in ["end", "enter", "ctrl-delete", "ctrl-enter", "cmd-enter"] {
        h.key(key);
    }
    h.update(|app, w, _| {
        let Some(Panel::ReadOnly(event, reason, _)) = &app.calendar.panel else {
            panic!("a recurring event must stay in the details card");
        };
        assert_eq!(event.id, "pickup");
        assert_eq!(reason, "Edit recurring events in Apple Calendar.");
        assert!(app.calendar.controls.close.is_focused(w));
    });
    h.capture("calendar-recurring-detail.png");
    revoke(&mut h, &provider, day);
    h.update(|app, _, _| assert!(!app.calendar.modal()));
    h.capture("calendar-connect.png");
    assert!(watcher.upgrade().is_none());
    *provider.granted.lock().unwrap() = true;
    h.update(|app, _, cx| app.refresh_calendar(cx));
    h.draw();
    h.draw();
    *provider.fail_detail.lock().unwrap() = true;
    row_menu(&mut h, day);
    h.key("end");
    h.key("enter");
    h.draw();
    h.update(|app, _, _| assert!(matches!(app.calendar.panel, Some(Panel::Unavailable(..)))));
    assert!(
        !provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| r["type"] == "delete")
    );
    h.update(|app, w, _| assert!(app.calendar.controls.retry.is_focused(w)));
    h.capture("calendar-detail-retry.png");
    h.key("shift-tab");
    h.update(|app, w, _| assert!(app.calendar.controls.open.is_focused(w)));
    h.key("tab");
    h.key("enter");
    h.draw();
    h.capture("calendar-edit.png");
    h.update(|app, _, _| {
        let form = app.calendar.form().unwrap();
        assert_eq!(app.calendar.writable(form.source()).count(), 1);
    });
    type_title(&mut h, "Pick up the tripod");
    let other = trigger(&mut h, day, Some("holiday"));
    click(&mut h, other);
    h.update(|app, _, _| {
        let form = app.calendar.form().unwrap();
        assert_eq!(form.draft.fields[0], "Pick up the tripod");
        assert_eq!(form.detail.as_ref().unwrap().event.id, "pickup");
    });
    h.capture("calendar-dirty-event-switch.png");
    revoke(&mut h, &provider, day);
    h.key("cmd-enter");
    h.key("ctrl-shift-a");
    h.update(|app, _, _| {
        let form = app.calendar.form().unwrap();
        assert_eq!(form.draft.fields[0], "Pick up the tripod");
        assert!(form.detail.as_ref().unwrap().event.location.is_empty());
        assert!(!form.draft.all_day);
    });
    h.capture("calendar-access-blocked.png");
    exercise_access_retry(&mut h, &provider);
    *provider.granted.lock().unwrap() = true;
    h.key("enter");
    h.draw();
    h.update(|app, w, cx| {
        let form = app.calendar.form().unwrap();
        assert_eq!(form.draft.fields[0], "Pick up the tripod");
        assert!(form.fields[0].read(cx).has_focus(w));
        assert!(app.calendar.editable_form());
    });
    // A single eligible destination is disabled and skipped in the tab order.
    h.key("tab");
    h.key("tab");
    h.update(|app, w, _| assert!(app.calendar.controls.all_day.is_focused(w)));
    h.key("tab");
    h.update(|app, w, cx| assert!(app.calendar.form().unwrap().fields[1].read(cx).has_focus(w)));
    let card = popover_bounds(&mut h);
    h.key("alt-down");
    h.update(|app, _, _| assert!(app.calendar.form().unwrap().picker.is_some()));
    chooser_bounds(&mut h);
    assert_eq!(popover_bounds(&mut h), card);
    h.capture("calendar-event-date-picker.png");
    h.click(440., 325.);
    h.update(|app, _, _| {
        let form = app.calendar.form().unwrap();
        assert!(!form.choosing());
        assert_eq!(form.draft.fields[time::START], DAY);
    });
    h.key("alt-down");
    h.key("right");
    h.key("enter");
    h.update(|app, _, cx| {
        let form = app.calendar.form().unwrap();
        assert_eq!(form.draft.fields[3], "2024-03-01");
        assert_eq!(form.fields[time::START].read(cx).input.text(), "01-03-2024");
        assert_eq!(form.fields[time::END].read(cx).input.text(), "01-03-2024");
    });
    exercise_time_controls(&mut h);
    h.key("enter");
    assert!(
        !provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| r["type"] == "update" || r["type"] == "resolve-wall-time")
    );
    h.key("ctrl-enter");
    h.draw();
    h.update(|app, _, _| assert!(!app.calendar.modal(), "{:?}", app.calendar.edit_error));
    h.update(|app, _, _| {
        assert_eq!(app.calendar.destination().as_deref(), Some("work"));
        app.calendar.prefs.default_calendar_id = Some("holidays".into());
        assert!(app.calendar.destination().is_none());
        app.calendar.prefs.default_calendar_id = Some("disconnected".into());
    });
    h.key("e");
    h.update(|app, _, _| assert!(app.calendar.form().is_some()));
    type_title(&mut h, "Evening observations");
    h.key("cmd-enter");
    h.update(|app, _, _| {
        assert!(app.calendar.form().unwrap().draft.calendar_id.is_empty());
        assert!(app.calendar.edit_error.is_none());
    });
    h.key("alt-down");
    h.key("escape");
    h.update(|app, _, _| assert!(app.calendar.form().unwrap().draft.calendar_id.is_empty()));
    h.key("alt-down");
    h.key("end");
    h.capture("calendar-destination.png");
    let catalog = h.update(|app, w, cx| {
        assert_eq!(
            app.calendar.form().unwrap().destination_focus.as_deref(),
            Some("work")
        );
        let catalog = app.calendar.data.calendars.clone();
        Arc::make_mut(&mut app.calendar.data)
            .calendars
            .retain(|c| c.id != "work");
        app.reconcile_calendar_access(Access::Authorized, w, cx);
        cx.notify();
        catalog
    });
    h.draw();
    for key in ["enter", "space"] {
        h.key(key);
        h.update(|app, _, _| {
            let form = app.calendar.form().unwrap();
            assert!(form.draft.calendar_id.is_empty());
            assert_eq!(form.destination_focus.as_deref(), Some("work"));
        });
    }
    // Move to the remaining account, then refresh it into another row.
    h.key("down");
    h.update(|app, w, cx| {
        assert_eq!(
            app.calendar.form().unwrap().destination_focus.as_deref(),
            Some("home")
        );
        Arc::make_mut(&mut app.calendar.data).calendars = catalog;
        Arc::make_mut(&mut app.calendar.data).calendars.reverse();
        app.reconcile_calendar_access(Access::Authorized, w, cx);
        cx.notify();
    });
    h.draw();
    h.key("enter");
    h.update(|app, _, _| assert_eq!(app.calendar.form().unwrap().draft.calendar_id, "home"));
    h.key("alt-down");
    h.key("home");
    h.key("enter");
    h.update(|app, _, _| assert_eq!(app.calendar.form().unwrap().draft.calendar_id, "work"));
    h.key("ctrl-shift-a");
    h.update(|app, _, _| assert!(app.calendar.form().unwrap().draft.all_day));
    h.key("shift-tab");
    h.update(|app, w, _| assert!(app.calendar.controls.save.is_focused(w)));
    h.key("enter");
    h.draw();
    h.update(|app, _, _| assert!(!app.calendar.modal(), "{:?}", app.calendar.edit_error));
    assert!(
        receipts::unresolved(&receipts::directory(&store, apple::ID).unwrap())
            .unwrap()
            .is_empty()
    );
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    let requests = provider.requests.lock().unwrap();
    for kind in ["create", "update", "connect"] {
        assert_eq!(
            requests.iter().filter(|v| v["type"] == kind).count(),
            1,
            "{kind}"
        );
    }
    drop(requests);
    let watcher = provider.stream.lock().unwrap().clone().unwrap();
    h.key("cmd-alt-i");
    h.draw();
    assert!(watcher.upgrade().is_none());

    let narrow_provider = Arc::new(Fake::default());
    let mut narrow = Check::new(output, 390., 560.);
    narrow.choose(&root);
    narrow.update(|app, w, cx| {
        app.explorer.store = store.clone();
        app.calendar.provider = Arc::new(Apple(narrow_provider.clone()));
        app.calendar.load(&store);
        app.appearance(Some(true), cx);
        app.select_calendar_day(day, w, cx);
    });
    narrow.draw();
    narrow.draw();
    exercise_agenda_connect(&mut narrow, &narrow_provider, day);
    narrow.update(|app, w, cx| app.open_calendar_event(day, "pickup", w, cx));
    narrow.draw();
    narrow.update(|app, _, _| assert!(app.calendar.form().is_some()));
    let compact = popover_bounds(&mut narrow);
    assert!(compact.size.width <= px(374.));
    narrow.update(|app, _, _| {
        let item = app
            .calendar
            .events(day)
            .iter()
            .find(|e| e.id == "pickup")
            .unwrap();
        if let Some(trigger) = app.calendar.popover.rect(&view::event_key(day, Some(item))) {
            assert!(compact.bottom() <= trigger.top() || compact.top() >= trigger.bottom());
        }
    });
    narrow.capture("calendar-edit-compact.png");
    for key in ["tab", "tab", "tab", "tab", "alt-down"] {
        narrow.key(key);
    }
    narrow.update(|app, _, _| assert!(app.calendar.form().unwrap().clock.is_some()));
    chooser_bounds(&mut narrow);
    assert_eq!(popover_bounds(&mut narrow), compact);
    narrow.capture("calendar-time-picker-compact.png");
    narrow.key("escape");
    narrow.key("escape");
    exercise_unknown_creation(&mut narrow, &narrow_provider);
    narrow.update(|app, w, cx| app.show_calendar_settings(w, cx));
    narrow.draw();
    narrow.update(|app, _, _| assert!(app.integrations_open() && !app.calendar.modal()));
    narrow.key("enter");
    narrow.update(|app, _, _| {
        assert!(!app.calendar.prefs.enabled);
        assert!(app.calendar.watch.is_none());
        assert_eq!(app.calendar.event_count(day), 0);
    });
    narrow.key("escape");
    // A definite failure leaves the exact draft available for review.
    h.update(|app, w, cx| app.select_calendar_day(day, w, cx));
    h.draw();
    h.draw();
    h.update(|app, w, cx| app.open_calendar_event(day, "pickup", w, cx));
    h.draw();
    type_title(&mut h, "Collect the new lens");
    *provider.fail_update.lock().unwrap() = true;
    h.key("cmd-enter");
    h.draw();
    h.update(|app, _, cx| {
        assert!(app.can_reload_event(cx));
        assert_eq!(
            app.calendar.form().unwrap().draft.fields[0],
            "Collect the new lens"
        );
    });
    h.capture("calendar-event-conflict.png");
    h.key("cmd-r");
    h.update(|app, w, _| {
        let ask = app.calendar.form().unwrap().confirm.as_ref().unwrap();
        assert!(ask.keep.is_focused(w) && ask.kind == edit::Decision::Reload);
    });
    h.capture("calendar-confirm-reload.png");
    h.key("escape");
    h.key("escape");
    h.update(|app, w, _| {
        let ask = app.calendar.form().unwrap().confirm.as_ref().unwrap();
        assert!(ask.keep.is_focused(w) && ask.kind == edit::Decision::Discard);
    });
    h.capture("calendar-confirm-discard.png");
    h.key("escape");
    println!(
        "Passed simulated Apple Calendar opt-in, revocation and draft recovery, details retry, date and time pickers, explicit destinations, create and edit, disabled and compact layouts."
    );
}
