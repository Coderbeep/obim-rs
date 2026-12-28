//! Synthetic zone data makes the same schedules reproducible on any host.
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Utc};
use obim_calendar::{
    Draft, Event, Interval, Range, Zone,
    time::{END, END_TIME, START, START_TIME, TITLE},
};
use serde_json::json;

#[derive(Clone, Debug, PartialEq)]
struct Shift;
impl Zone for Shift {
    fn named(name: &str) -> Option<Self> {
        (name == "Test/Shift").then_some(Self)
    }

    fn offset(&self, instant: DateTime<Utc>) -> FixedOffset {
        let summer = (instant_at("2028-03-26T01:00:00Z")..instant_at("2028-10-29T01:00:00Z"))
            .contains(&instant);
        FixedOffset::east_opt(if summer { 7200 } else { 3600 }).unwrap()
    }
}
fn instant_at(text: &str) -> DateTime<Utc> {
    text.parse().unwrap()
}
fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}
fn draft(date: &str, now: &str) -> Draft<Shift> {
    let mut draft = Draft::new(
        day(date),
        "work".into(),
        instant_at(now),
        "Test/Shift".into(),
    )
    .unwrap();
    draft.change(TITLE, "Review".into());
    draft
}
fn event() -> Event {
    Event {
        provider_id: "local".into(),
        calendar_id: "work".into(),
        id: "weekly".into(),
        calendar_name: "Work".into(),
        title: "Review".into(),
        location: String::new(),
        color: "#122333".into(),
        start: instant_at("2028-02-29T23:30:00Z"),
        end: instant_at("2028-03-01T00:00:00Z"),
        all_day: false,
        start_day: None,
        end_day_exclusive: None,
        read_only: false,
    }
}

#[test]
fn month_queries_follow_civil_boundaries_across_offset_changes() {
    for (date, shift) in [("2028-03-22", -1), ("2028-10-21", 1)] {
        let range = Range::month(day(date));
        let (start, end) = range.bounds(&Shift).unwrap();
        assert_eq!(Shift.wall(start).date(), range.start);
        assert_eq!(Shift.wall(end).date(), range.end);
        assert_eq!(end - start, Duration::days(42) + Duration::hours(shift));
    }
    assert!(
        Range {
            start: day("2028-01-01"),
            end: day("2029-01-01")
        }
        .bounds(&Utc)
        .is_none()
    );
}

#[test]
fn real_time_rounding_and_steps_cross_gaps_but_manual_input_needs_valid_times() {
    let mut draft = draft("2028-03-26", "2028-03-26T00:45:37.918Z");
    assert_eq!(draft.fields[START_TIME], "03:00");
    assert_eq!(draft.fields[END_TIME], "03:30");
    draft.change(START_TIME, "02:30".into());
    assert!(draft.choices(0).is_empty());
    assert!(draft.input().is_err());
    draft.change(START_TIME, "01:45".into());
    assert_eq!(draft.fields[END_TIME], "03:15");
    draft.step(0, true).unwrap();
    assert_eq!(
        draft.input().unwrap().interval.start.as_deref(),
        Some("2028-03-26T01:00:00.000Z")
    );
}

#[test]
fn both_occurrences_of_an_ambiguous_time_are_explicit_and_keep_elapsed_duration() {
    let mut draft = draft("2028-10-29", "2028-10-28T00:00:00Z");
    draft.change(START_TIME, "02:45".into());
    assert!(draft.input().is_err());
    let choices = draft.choices(0);
    assert_eq!(choices.len(), 2);
    draft.choose(0, instant_at("2028-10-29T18:45:00Z"));
    assert!(draft.input().is_err());
    draft.choose(0, choices[0]);
    assert_eq!(draft.fields[END_TIME], "02:15");
    let early = draft.input().unwrap();
    draft.choose(0, choices[1]);
    assert_eq!(draft.fields[END_TIME], "03:15");
    let late = draft.input().unwrap();
    assert_ne!(early.interval.start, late.interval.start);
    assert_ne!(early.interval.end, late.interval.end);
    draft.change(END_TIME, "03:45".into());
    draft.choose(0, choices[0]);
    assert_eq!(draft.fields[END_TIME], "03:45");
}

#[test]
fn all_day_spans_are_civil_and_keep_the_existing_receipt_format() {
    let mut draft = draft("2028-02-29", "2028-02-01T01:00:00Z");
    draft.toggle_all_day();
    draft.change(END, "2028-03-01".into());
    draft.change(START, "2028-12-31".into());
    let interval = draft.input().unwrap().interval;
    let value = json!({"allDay":true,"startDay":"2028-12-31","endDayExclusive":"2029-01-02"});
    assert_eq!(serde_json::to_value(&interval).unwrap(), value);
    assert_eq!(serde_json::from_value::<Interval>(value).unwrap(), interval);
    draft.change(END, "2028-12-30".into());
    assert!(draft.input().is_err());
    draft.change(END, "2030-01-01".into());
    assert!(draft.input().is_err());
}

#[test]
fn identity_includes_connection_calendar_and_start_and_midnight_is_exclusive() {
    let first = event();
    let mut other_connection = first.clone();
    other_connection.provider_id = "remote".into();
    let mut other_calendar = first.clone();
    other_calendar.calendar_id = "home".into();
    let mut following = first.clone();
    following.start = first.end;
    following.end = first.end;
    let range = Range::month(day("2028-03-01"));
    let rows = range.rows(
        &Utc,
        vec![
            first.clone(),
            first.clone(),
            other_connection,
            other_calendar,
            following,
        ],
    );
    assert_eq!(rows[&day("2028-02-29")].len(), 3);
    assert_eq!(rows[&day("2028-03-01")].len(), 1);
    let shifted = range.rows(&Shift, vec![first]);
    assert_eq!(shifted.len(), 1);
    assert_eq!(shifted[&day("2028-03-01")].len(), 1);
}
