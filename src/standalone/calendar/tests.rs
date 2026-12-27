use super::{
    Access, Detail, Event, Key, Local, NaiveDate, Range, Reply, Request, check, explorer, history,
    protocol, read, receipts, time,
};
use check::{DAY, Fake};
use chrono::{Days, Duration, TimeZone, Utc};
use protocol::{Input, stamp};
use serde_json::json;
use time::Draft;
use time::{END, END_TIME, START, START_TIME};
use uuid::Uuid;

#[test]
fn apple_calendar_form_and_visitor_round_trip() {
    check::run(None);
}

#[test]
fn access_explanations_describe_restrictions_without_repeating_connect() {
    for (status, can_connect, explain) in [
        (Access::Unchecked, false, false),
        (Access::NotDetermined, true, false),
        (Access::WriteOnly, true, true),
        (Access::Denied, false, true),
        (Access::Restricted, false, true),
        (Access::Authorized, false, false),
    ] {
        assert_eq!(status.can_connect(), can_connect, "{status:?}");
        assert_eq!(status.restriction().is_some(), explain, "{status:?}");
    }
}

#[test]
fn read_only_ranges_show_inclusive_calendar_days_and_both_local_times_in_the_event_zone() {
    let mut event: Event = serde_json::from_value(check::sample("holiday")).unwrap();
    assert_eq!(
        event.detail_range(None),
        ("29-02-2024".into(), "29-02-2024".into(), None)
    );
    event.end_day_exclusive = Some("2024-03-03".parse().unwrap());
    assert_eq!(event.detail_range(Some("Pacific/Auckland")).1, "02-03-2024");
    let mut night: Event = serde_json::from_value(check::sample("pickup")).unwrap();
    night.start = "2024-12-31T22:30:00Z".parse().unwrap();
    night.end = "2025-01-01T00:15:00Z".parse().unwrap();
    let (start, end, zone) = night.detail_range(Some("Europe/Warsaw"));
    assert_eq!(start, "31-12-2024 at 23:30");
    assert_eq!(end, "01-01-2025 at 01:15");
    assert_eq!(
        zone.as_deref(),
        (time::system_zone() != "Europe/Warsaw").then_some("Europe/Warsaw")
    );
    assert_eq!(
        night.detail_range(Some("Unknown/TestZone")),
        night.detail_range(None)
    );
}

#[test]
fn clock_assist_preserves_invalid_or_partial_input_and_caret_positions() {
    for (input, caret, output, next) in [
        ("0", 1, "0", 1),
        ("09", 2, "09:", 3),
        ("0938", 4, "09:38", 5),
        ("0938", 1, "09:38", 1),
        ("09::38", 4, "09:38", 3),
        ("9:38", 4, "09:38", 5),
        ("9:38", 1, "9:38", 1),
        ("25:68", 5, "25:68", 5),
        ("9:3", 3, "9:3", 3),
        ("12:π", 5, "12:π", 5),
    ] {
        assert_eq!(time::assist_time(input, caret), (output.to_owned(), next));
    }
}

fn draft() -> Draft {
    let mut draft = Draft::new(DAY.parse().unwrap(), "work".into(), Local::now());
    draft.fields[0] = "Session".into();
    draft
}

#[test]
fn all_day_includes_the_last_date_but_excludes_midnight_and_carries_its_span() {
    let mut form = draft();
    form.toggle_all_day();
    form.change(END, "2024-03-01".into());
    form.change(START, "2024-12".into());
    assert!(form.input().is_err());
    form.change(START, "2024-12-31".into());
    assert_eq!(form.fields[END], "2025-01-01");
    let interval = form.input().unwrap().interval;
    assert_eq!(
        serde_json::to_value(interval).unwrap(),
        json!({"allDay":true,"startDay":"2024-12-31","endDayExclusive":"2025-01-02"})
    );
    form.change(END, "2024-12-30".into());
    assert!(form.input().is_err());
    form.change(END, "2026-01-01".into());
    assert!(form.input().is_err());
}

#[test]
fn time_zone_gaps_and_folds_retain_elapsed_duration_and_exact_choices() {
    let mut form = draft();
    form.zone = "Europe/Warsaw".into();
    form.change(START, "2026-03-29".into());
    form.change(START_TIME, "02:30".into());
    assert!(form.choices(0).is_empty());
    assert!(form.input().is_err());
    form.change(START_TIME, "01:45".into());
    assert_eq!(form.fields[END_TIME], "03:15");
    let timed = form.input().unwrap().interval;
    assert_eq!(timed.start.as_deref(), Some("2026-03-29T00:45:00.000Z"));
    assert_eq!(timed.end.as_deref(), Some("2026-03-29T01:15:00.000Z"));
    form.change(START, "2026-10-25".into());
    form.change(START_TIME, "02:15".into());
    assert!(form.input().is_err());
    let choices = form.choices(0);
    assert_eq!(choices.len(), 2);
    for (i, t) in choices.into_iter().enumerate() {
        form.choose(0, t);
        assert_eq!(form.fields[END_TIME], "02:45");
        let interval = form.input().unwrap().interval;
        assert_eq!(
            interval.start.as_deref(),
            Some(format!("2026-10-25T0{i}:15:00.000Z").as_str())
        );
        assert_eq!(
            interval.end.as_deref(),
            Some(format!("2026-10-25T0{i}:45:00.000Z").as_str())
        );
    }
}

fn warsaw_draft(start: &str, end: &str) -> Draft {
    let mut value = check::detail("pickup");
    value["event"]["start"] = json!(start);
    value["event"]["end"] = json!(end);
    value["interval"] =
        json!({"allDay":false, "start":start, "end":end, "timeZone":"Europe/Warsaw"});
    let detail: Detail = serde_json::from_value(value).unwrap();
    Draft::for_event(&detail, None).unwrap()
}

#[test]
fn resolving_a_repeated_start_after_an_explicit_end_preserves_the_end() {
    let mut form = warsaw_draft("2026-10-24T23:15:17.125Z", "2026-10-24T23:45:23.987Z");
    form.change(START_TIME, "02:15".into());
    form.change(END_TIME, "03:30".into());
    assert!(form.input().is_err());
    let occurrences = form.choices(0);
    form.choose(0, occurrences[1]);
    let interval = form.input().unwrap().interval;
    assert_eq!(interval.start.as_deref(), Some("2026-10-25T01:15:00.000Z"));
    assert_eq!(interval.end.as_deref(), Some("2026-10-25T02:30:00.000Z"));
    form.step(0, true).unwrap();
    assert_eq!(form.fields[END_TIME], "03:45");
    form.change(START, "2026-10-26".into());
    assert_eq!(form.fields[END_TIME], "03:45");
}

#[test]
fn choosing_an_already_selected_clock_offset_preserves_exact_seconds() {
    let mut form = warsaw_draft("2026-10-25T00:15:17.125Z", "2026-10-25T01:45:23.987Z");
    let initial = form.input().unwrap();
    form.choose(0, form.choices(0)[0]);
    form.choose(1, form.choices(1)[1]);
    assert_eq!(form.input().unwrap(), initial);
}

#[test]
fn timeline_steps_preserve_seconds_and_distinguish_repeated_minutes() {
    let mut form = warsaw_draft("2026-10-25T00:15:17.125Z", "2026-10-25T00:45:23.987Z");
    let fields = form.fields.clone();
    for _ in 0..4 {
        form.step(0, true).unwrap();
    }
    assert_eq!(form.fields, fields);
    let times = form.input().unwrap().interval;
    assert_eq!(times.start.as_deref(), Some("2026-10-25T01:15:17.125Z"));
    assert_eq!(times.end.as_deref(), Some("2026-10-25T01:45:23.987Z"));
    let occurrences = form.choices(0);
    assert_eq!(form.offset_label(occurrences[0]), "GMT+02:00");
    assert_eq!(form.offset_label(occurrences[1]), "GMT+01:00");
    assert!(!form.selected(0, occurrences[0]));
    assert!(form.selected(0, occurrences[1]));
    form.step(1, true).unwrap();
    form.step(0, false).unwrap();
    let times = form.input().unwrap().interval;
    assert_eq!(times.start.as_deref(), Some("2026-10-25T01:00:17.125Z"));
    assert_eq!(times.end.as_deref(), Some("2026-10-25T01:45:23.987Z"));
    form.change(START_TIME, "02:1".into());
    assert!(!form.valid_endpoint(0));
    assert!(form.valid_endpoint(1));
    form.change(START_TIME, "02:15".into());
    assert!(form.valid_endpoint(0));
    assert_eq!(
        form.input().unwrap().interval.start.as_deref(),
        Some("2026-10-25T00:15:17.125Z")
    );
    form.change(START_TIME, "02:14".into());
    assert!(form.step(0, true).is_err());
    assert_eq!(form.fields[START_TIME], "02:14");
}

#[test]
fn timeline_steps_cross_the_spring_gap_but_never_normalize_a_typed_gap() {
    let mut form = warsaw_draft("2026-03-29T00:45:17.000Z", "2026-03-29T01:45:23.000Z");
    form.step(0, true).unwrap();
    assert_eq!(form.fields[START_TIME], "03:00");
    assert_eq!(form.fields[END_TIME], "04:00");
    let interval = form.input().unwrap().interval;
    assert_eq!(interval.start.as_deref(), Some("2026-03-29T01:00:17.000Z"));
    assert_eq!(interval.end.as_deref(), Some("2026-03-29T02:00:23.000Z"));
    form.change(START_TIME, "02:45".into());
    assert!(form.step(0, true).is_err());
    assert_eq!(form.fields[START_TIME], "02:45");
    assert!(form.input().is_err());
}

#[test]
fn one_day_steps_restore_an_overnight_end_and_the_last_valid_span() {
    let mut form = draft();
    form.zone = "UTC".into();
    form.change(START_TIME, "23:45".into());
    assert_eq!(form.fields[END], "2024-03-01");
    form.toggle_all_day();
    form.step(1, false).unwrap();
    assert_eq!(form.fields[END], DAY);
    form.toggle_all_day();
    assert_eq!(form.fields[END], "2024-03-01");
    assert_eq!(form.fields[END_TIME], "00:15");
    form.toggle_all_day();
    form.change(END, "2024-02-28".into());
    form.step(0, true).unwrap();
    assert_eq!(form.fields[START], "2024-03-01");
    assert_eq!(form.fields[END], "2024-03-02");
    assert_eq!(
        form.input()
            .unwrap()
            .interval
            .end_day_exclusive
            .unwrap()
            .to_string(),
        "2024-03-03"
    );
}

#[test]
fn local_grouping_deduplicates_occurrences_and_maintains_half_open_intervals() {
    let date: NaiveDate = DAY.parse().unwrap();
    let next = date + Days::new(1);
    let range = Range::month(date);
    let midnight = Local
        .from_local_datetime(&next.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .unwrap()
        .to_utc();
    let timed = |id: &str, start, end| {
        let mut event: Event = serde_json::from_value(check::sample(id)).unwrap();
        event.start = start;
        event.end = end;
        event
    };
    let all: Event = serde_json::from_value(check::sample("holiday")).unwrap();
    let evening = timed("evening", midnight - Duration::hours(2), midnight);
    let point = timed("point", midnight, midnight);
    let overnight = timed(
        "overnight",
        midnight - Duration::hours(1),
        midnight + Duration::minutes(1),
    );
    let rows = range.rows(vec![overnight.clone(), point, all, overnight, evening]);
    let ids = |d| rows[&d].iter().map(|e| e.id.as_str()).collect::<Vec<_>>();
    assert_eq!(ids(date), ["holiday", "evening", "overnight"]);
    assert_eq!(ids(next), ["overnight", "point"]);
    assert_eq!(rows.len(), 2);
    assert!(rows[&date][2].label(date).contains("Mar 1"));
    let query = serde_json::to_value(range.query(Some(vec!["work".into()])).unwrap()).unwrap();
    assert_eq!(query["calendarIds"], json!(["work"]));
    assert_eq!(query["start"].as_str().unwrap().len(), 24);
}

#[test]
fn month_dots_distinguish_calendars_and_leave_room_for_notes_and_tasks() {
    let rows = ["work", "work", "home", "travel"]
        .into_iter()
        .enumerate()
        .map(|(i, calendar)| {
            let mut event: Event =
                serde_json::from_value(check::sample(&format!("event-{i}"))).unwrap();
            event.calendar_id = calendar.into();
            event.color = format!("#{:06x}", i + 1);
            std::sync::Arc::new(event)
        })
        .collect::<Vec<_>>();
    assert_eq!(super::view::month_colors(&rows).collect::<Vec<_>>(), [1, 3]);
}

#[test]
fn passive_access_and_visible_calendar_filters_are_enforced_locally() {
    let provider = Fake::default();
    let date = DAY.parse().unwrap();
    let mut key = Key {
        workspace: None,
        range: Some(Range::month(date)),
        calendars: Some(vec!["work".into()]),
        zone: time::system_zone(),
    };
    assert_eq!(
        read(&provider, &key, false, || true).unwrap().status,
        Access::NotDetermined
    );
    assert_eq!(provider.requests.lock().unwrap().len(), 1);
    let events = read(&provider, &key, true, || true).unwrap();
    assert_eq!(events.rows[&date].len(), 1);
    assert_eq!(events.rows[&date][0].calendar_id, "work");
    key.calendars = Some(vec![]);
    let empty = read(&provider, &key, false, || true).unwrap();
    assert!(empty.rows.is_empty());
    let requests = provider.requests.lock().unwrap();
    assert_eq!(
        requests.iter().filter(|v| v["type"] == "connect").count(),
        1
    );
    assert_eq!(requests.iter().filter(|v| v["type"] == "events").count(), 1);
}

#[test]
fn hiding_the_host_between_provider_calls_cancels_the_remaining_reads() {
    let key = Key {
        workspace: None,
        range: Some(Range::month(DAY.parse().unwrap())),
        calendars: None,
        zone: time::system_zone(),
    };
    for connect in [false, true] {
        let provider = Fake::default();
        *provider.granted.lock().unwrap() = true;
        // The owner disappears while the first helper is returning. Neither
        // a follow-up catalog read nor an event read may start afterwards.
        let _ = read(&provider, &key, connect, || {
            provider.requests.lock().unwrap().is_empty()
        });
        let requests = provider.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0]["type"],
            if connect { "connect" } else { "calendars" }
        );
    }
}

fn input() -> Input {
    draft().input().unwrap()
}

#[test]
fn an_unconfirmed_create_is_never_replayed_after_a_lost_ack_or_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("receipts");
    let provider = Fake::default();
    *provider.granted.lock().unwrap() = true;
    let attempt = Uuid::new_v4();
    *provider.fail_create.lock().unwrap() = Some(true);
    let lost = receipts::create(&path, dir.path(), attempt, input(), &provider).unwrap_err();
    assert!(lost.uncertain);
    *provider.fail_create.lock().unwrap() = None;
    for id in [attempt, Uuid::new_v4()] {
        assert!(receipts::create(&path, dir.path(), id, input(), &provider).is_err());
    }
    assert_eq!(provider.requests.lock().unwrap().len(), 1);
    let pending = receipts::unresolved(&path).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, attempt.to_string());
    assert_eq!(pending[0].workspace, dir.path());
    receipts::resolve(&path, attempt).unwrap();
    let confirmed = Uuid::new_v4();
    receipts::create(&path, dir.path(), confirmed, input(), &provider).unwrap();
    assert!(receipts::create(&path, dir.path(), confirmed, input(), &provider).is_err());
    assert_eq!(provider.requests.lock().unwrap().len(), 2);
    assert!(receipts::unresolved(&path).unwrap().is_empty());
    *provider.fail_create.lock().unwrap() = Some(false);
    let refused =
        receipts::create(&path, dir.path(), Uuid::new_v4(), input(), &provider).unwrap_err();
    assert!(!refused.uncertain);
    assert!(receipts::unresolved(&path).unwrap().is_empty());
}

#[test]
fn timed_history_is_bound_to_the_source_item_and_matching_all_day_dates() {
    let dir = tempfile::tempdir().unwrap();
    let store = explorer::Store::at(dir.path());
    let mut detail: Detail = serde_json::from_value(check::detail("pickup")).unwrap();
    let mut form = Draft::for_event(&detail, None).unwrap();
    assert_eq!(form.fields[START_TIME], "10:00");
    form.toggle_all_day();
    let patch = form.input().unwrap();
    let history = history::History::prepare(&store, &detail, Some(&patch))
        .unwrap()
        .unwrap();
    history.finish(&store, true).unwrap();
    detail.event.start_day = patch.interval.start_day;
    detail.event.end_day_exclusive = patch.interval.end_day_exclusive;
    detail.event.all_day = true;
    detail.event.id = "different-occurrence-id".into();
    detail.interval = Some(patch.interval);
    let previous = history::previous(&store, &detail).unwrap();
    let restored = Draft::for_event(&detail, Some(&previous)).unwrap();
    assert_eq!(restored.fields[START_TIME], "10:00");
    detail.reference.source_id = "another account".into();
    assert!(history::previous(&store, &detail).is_none());
    detail.reference.source_id = "account".into();
    detail.event.start_day = None;
    assert!(history::previous(&store, &detail).is_none());
}

#[test]
fn malformed_rows_wrong_occurrences_and_missing_mutation_results_are_rejected() {
    let request = Request::Detail {
        id: "different".into(),
        start: stamp(Utc::now()),
    };
    let response: Reply = serde_json::from_value(
        json!({"success":true,"status":"authorized","detail":check::detail("pickup")}),
    )
    .unwrap();
    assert!(response.checked(&request).is_err());
    let response: Reply =
        serde_json::from_value(json!({"success":true,"status":"authorized"})).unwrap();
    assert!(
        response
            .checked(&Request::Create { input: input() })
            .unwrap_err()
            .uncertain
    );
    let mut event = check::sample("holiday");
    event["endDayExclusive"] = json!(DAY);
    let response: Reply =
        serde_json::from_value(json!({"success":true,"status":"authorized","events":[event]}))
            .unwrap();
    assert!(
        response
            .checked(&Range::month(DAY.parse().unwrap()).query(None).unwrap())
            .is_err()
    );
}

#[test]
fn editable_details_require_a_consistent_interval_revision_and_capability() {
    let request = Request::Detail {
        id: "pickup".into(),
        start: check::sample("pickup")["start"]
            .as_str()
            .unwrap()
            .to_owned(),
    };
    let valid = |detail| {
        serde_json::from_value::<Reply>(
            json!({"success":true,"status":"authorized","detail":detail}),
        )
        .unwrap()
        .checked(&request)
        .is_ok()
    };
    let detail = check::detail("pickup");
    assert!(valid(detail.clone()));
    for (field, invalid) in [
        ("/revision", json!(null)),
        ("/revision", json!("bad-revision")),
        ("/interval", json!(null)),
        ("/interval/start", json!("2024-01-02T09:30:00.000Z")),
        ("/interval/timeZone", json!("GMT+06:00")),
        ("/readOnlyReason", json!("Invitation")),
        ("/reference/sourceId", json!("")),
        ("/event/readOnly", json!(true)),
        ("/event/color", json!("#zzzzzz")),
    ] {
        let mut candidate = detail.clone();
        *candidate.pointer_mut(field).unwrap() = invalid;
        assert!(!valid(candidate), "{field}");
    }
    let mut readonly = detail;
    readonly["canEdit"] = json!(false);
    readonly["interval"] = json!(null);
    readonly["revision"] = json!(null);
    readonly["readOnlyReason"] = json!("Floating event");
    assert!(valid(readonly));
}
