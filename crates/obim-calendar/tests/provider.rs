//! A provider with its own cursors, identifiers and opaque versions.
//! No Apple wire types, OS clock, network or filesystem are involved.
use chrono::{Duration, NaiveDate, Utc};
use obim_calendar::{
    Access, Action, Calendar, Capabilities, Catalog, CreateJournal, Detail, Draft, Event, Failure,
    Input, Interval, Page, Patch, Preferences, Provider, Query, Range, Read, Snapshot, Version,
    read, stamp,
    time::{START_TIME, TITLE},
};
use std::sync::Mutex;

fn day() -> NaiveDate {
    "2028-02-29".parse().unwrap()
}

fn preferences() -> Preferences {
    Preferences {
        enabled: true,
        allow_editing: true,
        ..Default::default()
    }
}

fn calendar(id: &str, source: &str) -> Calendar {
    Calendar {
        id: id.into(),
        title: id.into(),
        source_id: source.into(),
        source_title: source.into(),
        read_only: false,
        color: "#5513af".into(),
    }
}

fn occurrence() -> Event {
    Event {
        provider_id: "local".into(),
        calendar_id: "team".into(),
        calendar_name: "Team".into(),
        id: "weekly-review".into(),
        title: "Review".into(),
        location: "Room 4".into(),
        color: "#AABBCC".into(),
        start: "2028-02-29T10:00:12.123Z".parse().unwrap(),
        end: "2028-02-29T11:00:17.456Z".parse().unwrap(),
        start_day: None,
        end_day_exclusive: None,
        all_day: false,
        read_only: false,
    }
}

fn detail(event: &Event) -> Detail {
    Detail {
        event: event.clone(),
        source_id: "company".into(),
        item_id: "42".into(),
        display_time_zone: "UTC".into(),
        read_only_reason: None,
        version: Some(Version {
            locator: vec![0, 255, 42],
            revision: "rev/2-B".into(),
        }),
        interval: Some(Interval {
            start: Some(stamp(event.start)),
            end: Some(stamp(event.end)),
            time_zone: Some("UTC".into()),
            all_day: false,
            start_day: None,
            end_day_exclusive: None,
        }),
    }
}

fn page(events: Vec<Event>, next: Option<&str>) -> Page {
    Page {
        status: Access::Authorized,
        events,
        next: next.map(str::to_owned),
    }
}

struct Memory {
    connection: &'static str,
    caps: Capabilities,
    status: Access,
    calendars: Vec<Calendar>,
    pages: Mutex<Vec<Result<Page, Failure>>>,
    calls: Mutex<Vec<String>>,
    revision: &'static str,
    lost_create: bool,
    wrong_time: bool,
    wrong_occurrence: bool,
    wrong_detail: bool,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            connection: "local",
            caps: Capabilities {
                details: true,
                create: true,
                update: true,
                delete: true,
                watch: false,
            },
            status: Access::Authorized,
            calendars: vec![calendar("team", "company"), calendar("home", "personal")],
            pages: Mutex::new(vec![Ok(page(vec![occurrence()], None))]),
            calls: Mutex::new(vec![]),
            revision: "rev/2-B",
            lost_create: false,
            wrong_time: false,
            wrong_occurrence: false,
            wrong_detail: false,
        }
    }
}

impl Memory {
    fn record(&self, name: &str) {
        self.calls.lock().unwrap().push(name.into())
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn load(&self) -> Snapshot {
        read(
            self,
            Read {
                range: Some(Range::month(day())),
                ..Default::default()
            },
            &Utc,
            || true,
        )
        .unwrap()
    }
    fn check(&self, detail: &Detail) -> Result<(), Failure> {
        let version = detail.version.as_ref().unwrap();
        assert_eq!(version.locator, [0, 255, 42]);
        if version.revision != self.revision {
            return Err(Failure::before("Changed elsewhere"));
        }
        Ok(())
    }
}

impl Provider for Memory {
    fn id(&self) -> &str {
        self.connection
    }
    fn capabilities(&self) -> Capabilities {
        self.caps
    }
    fn connect(&self) -> Result<Access, Failure> {
        self.record("connect");
        Ok(self.status)
    }
    fn catalog(&self) -> Result<Catalog, Failure> {
        self.record("catalog");
        Ok(Catalog {
            status: self.status,
            calendars: self.calendars.clone(),
            default_calendar_id: Some("team".into()),
        })
    }
    fn events(&self, query: &Query, cursor: Option<&str>) -> Result<Page, Failure> {
        assert!(query.start < query.end);
        if let Some(ids) = &query.calendar_ids {
            assert_eq!(ids, &["team"])
        }
        self.record(cursor.unwrap_or("start"));
        self.pages.lock().unwrap().remove(0)
    }
    fn detail(&self, event: &Event) -> Result<Detail, Failure> {
        self.record("detail");
        let mut item = event.clone();
        if self.wrong_detail {
            item.start += Duration::minutes(1);
        }
        Ok(detail(&item))
    }
    fn verify_interval(&self, interval: &Interval) -> Result<(), Failure> {
        assert!(interval.valid());
        self.record("preflight");
        Ok(())
    }
    fn create(&self, input: &Input, attempt: &str) -> Result<Event, Failure> {
        assert_eq!(attempt, "local:attempt-1");
        self.record("create");
        if self.lost_create {
            return Err(Failure::uncertain("Transport closed"));
        }
        let mut event = occurrence();
        event.id = "new".into();
        event.title = input.title.clone();
        event.start = input.interval.start.as_ref().unwrap().parse().unwrap();
        event.end = input.interval.end.as_ref().unwrap().parse().unwrap();
        if self.wrong_time {
            event.end += Duration::minutes(1);
        }
        Ok(event)
    }
    fn update(&self, original: &Detail, patch: &Patch) -> Result<Event, Failure> {
        self.record("update");
        self.check(original)?;
        let mut event = original.event.clone();
        if let Some(title) = &patch.title {
            // A title-only edit must leave subminute precision untouched.
            assert!(patch.interval.is_none() && patch.calendar_id.is_none());
            event.title.clone_from(title);
        }
        if let Some(destination) = &patch.calendar_id {
            event.calendar_id.clone_from(destination);
            event.id = "moved".into();
        }
        if let Some(schedule) = &patch.interval {
            event.start = schedule.start.as_ref().unwrap().parse().unwrap();
            event.end = schedule.end.as_ref().unwrap().parse().unwrap();
        }
        if self.wrong_occurrence {
            event.id = "someone-else".into();
        }
        if self.wrong_time {
            event.end += Duration::seconds(1);
        }
        Ok(event)
    }
    fn delete(&self, original: &Detail) -> Result<(), Failure> {
        self.record("delete");
        self.check(original)
    }
}

#[test]
fn catalog_only_and_missing_or_empty_selections_skip_events_and_never_connect() {
    let provider = Memory::default();
    let catalog = read(&provider, Read::default(), &Utc, || true).unwrap();
    let mut prefs = preferences();
    assert_eq!(catalog.destination(&prefs).as_deref(), Some("team"));
    prefs.default_calendar_id = Some("missing".into());
    assert_eq!(catalog.destination(&prefs), None);
    for ids in [vec![], vec!["missing".to_owned()]] {
        let request = Read {
            range: Some(Range::month(day())),
            calendars: Some(&ids),
            connect: false,
        };
        assert!(
            read(&provider, request, &Utc, || true)
                .unwrap()
                .rows
                .is_empty()
        );
    }
    assert_eq!(provider.calls(), ["catalog", "catalog", "catalog"]);
}

#[test]
fn only_explicit_connect_can_request_permission_and_a_denial_exposes_nothing() {
    let provider = Memory {
        status: Access::Denied,
        ..Default::default()
    };
    let blocked = provider.load();
    assert!(blocked.rows.is_empty() && blocked.calendars.is_empty());
    let request = Read {
        connect: true,
        ..Default::default()
    };
    assert_eq!(
        read(&provider, request, &Utc, || true).unwrap().status,
        Access::Denied
    );
    assert_eq!(provider.calls(), ["catalog", "connect"]);
}

#[test]
fn pages_deduplicate_the_same_occurrence_and_drop_hidden_and_unknown_calendars() {
    let provider = Memory::default();
    let mut later = occurrence();
    later.start += Duration::hours(2);
    later.end += Duration::hours(2);
    let mut hidden = occurrence();
    hidden.calendar_id = "home".into();
    let mut unknown = occurrence();
    unknown.calendar_id = "unknown".into();
    *provider.pages.lock().unwrap() = vec![
        Ok(page(vec![occurrence(), hidden], Some("page-B"))),
        Ok(page(vec![unknown, later, occurrence()], None)),
    ];
    let ids = ["team".into(), "missing".into()];
    let request = Read {
        range: Some(Range::month(day())),
        calendars: Some(&ids),
        connect: false,
    };
    let snapshot = read(&provider, request, &Utc, || true).unwrap();
    assert_eq!(snapshot.rows[&day()].len(), 2);
    assert_eq!(provider.calls(), ["catalog", "start", "page-B"]);
}

#[test]
fn no_partial_agenda_survives_revocation_or_a_failed_page() {
    for second in [
        Ok(Page {
            status: Access::Denied,
            events: vec![occurrence()],
            next: None,
        }),
        Err(Failure::before("Offline")),
    ] {
        let provider = Memory::default();
        *provider.pages.lock().unwrap() = vec![Ok(page(vec![occurrence()], Some("next"))), second];
        let result = provider.load();
        assert!(result.rows.is_empty());
        if result.status == Access::Denied {
            assert!(result.calendars.is_empty());
        } else {
            assert_eq!(result.error.as_deref(), Some("Offline"));
        }
    }
}

#[test]
fn cursor_loops_cancellation_and_ambiguous_catalogs_stop_the_read() {
    let request = || Read {
        range: Some(Range::month(day())),
        ..Default::default()
    };
    let mut provider = Memory::default();
    *provider.pages.lock().unwrap() = vec![
        Ok(page(vec![], Some("again"))),
        Ok(page(vec![], Some("again"))),
    ];
    assert!(read(&provider, request(), &Utc, || true).is_err());
    assert_eq!(provider.calls(), ["catalog", "start", "again"]);
    provider.calls.lock().unwrap().clear();
    *provider.pages.lock().unwrap() = vec![Ok(page(vec![], Some("again")))];
    assert!(read(&provider, request(), &Utc, || provider.calls().len() < 2).is_err());
    assert_eq!(provider.calls(), ["catalog", "start"]);
    provider.calendars.push(calendar("team", "other"));
    assert!(read(&provider, request(), &Utc, || true).is_err());
    assert_eq!(provider.calls().last().unwrap(), "catalog");
}

#[test]
fn feed_only_provider_needs_no_details_writes_or_subscription() {
    let provider = Memory {
        caps: Capabilities::default(),
        ..Default::default()
    };
    let snapshot = provider.load();
    let prefs = preferences();
    let item = snapshot
        .open(&provider, &prefs, &occurrence(), "UTC")
        .unwrap();
    assert!(!item.can_edit());
    assert!(snapshot.destination(&prefs).is_none());
    assert!(
        snapshot
            .plan(&prefs, &new_draft(), None, Action::Save)
            .is_err()
    );
    assert_eq!(provider.calls(), ["catalog", "start"]);
}

#[test]
fn another_connection_or_a_different_occurrence_cannot_satisfy_an_open_request() {
    let provider = Memory {
        wrong_detail: true,
        ..Default::default()
    };
    let snapshot = provider.load();
    let prefs = preferences();
    let other = Memory {
        connection: "remote",
        ..Default::default()
    };
    assert!(snapshot.open(&other, &prefs, &occurrence(), "UTC").is_err());
    assert!(other.calls().is_empty());
    assert!(
        snapshot
            .open(&provider, &prefs, &occurrence(), "UTC")
            .is_err()
    );
    let mut stale = occurrence();
    stale.id = "removed".into();
    assert!(snapshot.open(&provider, &prefs, &stale, "UTC").is_err());
    assert_eq!(provider.calls(), ["catalog", "start", "detail"]);
}

fn new_draft() -> Draft<Utc> {
    let mut draft = Draft::new(day(), "team".into(), instant_now(), "UTC".into()).unwrap();
    draft.change(TITLE, "Plan".into());
    draft.change(START_TIME, "11:15".into());
    draft
}
fn instant_now() -> chrono::DateTime<Utc> {
    "2028-02-20T08:00:00Z".parse().unwrap()
}

#[test]
fn edits_keep_the_opaque_version_and_send_only_the_changed_title() {
    let provider = Memory::default();
    let snapshot = provider.load();
    let prefs = preferences();
    let original = snapshot
        .open(&provider, &prefs, &occurrence(), "UTC")
        .unwrap();
    let mut draft = Draft::<Utc>::for_event(&original, None).unwrap();
    assert!(
        snapshot
            .plan(&prefs, &draft, Some(&original), Action::Save)
            .is_err()
    );
    draft.change(TITLE, "New title".into());
    let edit = snapshot
        .plan(&prefs, &draft, Some(&original), Action::Save)
        .unwrap();
    assert_eq!(
        edit.updated_input().unwrap().interval.start.as_deref(),
        Some("2028-02-29T10:00:12.123Z")
    );
    edit.execute(&provider, || Ok(()), None).unwrap();
    assert_eq!(provider.calls(), ["catalog", "start", "detail", "update"]);
}

#[test]
fn destination_and_original_stay_bound_to_one_account_and_current_permissions() {
    let mut provider = Memory::default();
    let snapshot = provider.load();
    let mut prefs = preferences();
    let original = detail(&occurrence());
    let mut draft = Draft::<Utc>::for_event(&original, None).unwrap();
    draft.calendar_id = "home".into();
    assert!(
        snapshot
            .plan(&prefs, &draft, Some(&original), Action::Save)
            .is_err()
    );
    draft.calendar_id = "team".into();
    prefs.visible_calendar_ids = Some(vec!["home".into()]);
    assert!(
        snapshot
            .plan(&prefs, &draft, Some(&original), Action::Delete)
            .is_err()
    );
    prefs.visible_calendar_ids = None;
    let delete = || {
        snapshot
            .plan(&prefs, &draft, Some(&original), Action::Delete)
            .unwrap()
    };
    let other = Memory {
        connection: "remote",
        ..Default::default()
    };
    assert!(delete().execute(&other, || Ok(()), None).is_err());
    provider.caps.delete = false;
    assert!(delete().execute(&provider, || Ok(()), None).is_err());
    provider.caps.delete = true;
    assert!(
        delete()
            .execute(&provider, || Err(Failure::before("Switched folders")), None)
            .is_err()
    );
    assert_eq!(provider.calls(), ["catalog", "start"]);
    provider.revision = "newer";
    assert!(
        !delete()
            .execute(&provider, || Ok(()), None)
            .unwrap_err()
            .uncertain
    );
    assert_eq!(provider.calls(), ["catalog", "start", "delete"]);
}

#[derive(Default)]
struct Journal {
    pending: bool,
    confirmed: bool,
    refused: bool,
    fail_confirm: bool,
}

impl CreateJournal for Journal {
    fn claim(&mut self, provider: &str, _: &Input) -> Result<String, Failure> {
        if self.pending || self.confirmed {
            return Err(Failure::before("Already used"));
        }
        self.pending = true;
        Ok(format!("{provider}:attempt-1"))
    }
    fn confirm(&mut self, event: &Event) -> Result<(), Failure> {
        assert_eq!(event.id, "new");
        if self.fail_confirm {
            return Err(Failure::before("Disk full"));
        }
        self.pending = false;
        self.confirmed = true;
        Ok(())
    }
    fn reject(&mut self) -> Result<(), Failure> {
        self.pending = false;
        self.refused = true;
        Ok(())
    }
}

#[test]
fn verified_create_claims_once_and_never_guesses_an_alternative_calendar() {
    let provider = Memory::default();
    let snapshot = provider.load();
    let create = || {
        snapshot
            .plan(&preferences(), &new_draft(), None, Action::Save)
            .unwrap()
    };
    assert!(create().execute(&provider, || Ok(()), None).is_err());
    let mut journal = Journal::default();
    create()
        .execute(&provider, || Ok(()), Some(&mut journal))
        .unwrap();
    assert!(journal.confirmed && !journal.pending);
    assert!(
        create()
            .execute(&provider, || Ok(()), Some(&mut journal))
            .is_err()
    );
    assert_eq!(
        provider.calls().iter().filter(|s| *s == "create").count(),
        1
    );
}

#[test]
fn lost_or_inconsistent_acknowledgements_and_local_confirmation_failures_stay_pending() {
    for case in 0..3 {
        let provider = Memory {
            lost_create: case == 0,
            wrong_time: case == 1,
            ..Default::default()
        };
        let snapshot = provider.load();
        let create = || {
            snapshot
                .plan(&preferences(), &new_draft(), None, Action::Save)
                .unwrap()
        };
        let mut journal = Journal {
            fail_confirm: case == 2,
            ..Default::default()
        };
        let error = create()
            .execute(&provider, || Ok(()), Some(&mut journal))
            .unwrap_err();
        assert!(error.uncertain);
        assert!(journal.pending && !journal.confirmed && !journal.refused);
        assert!(
            create()
                .execute(&provider, || Ok(()), Some(&mut journal))
                .is_err()
        );
        assert_eq!(
            provider.calls().iter().filter(|s| *s == "create").count(),
            1
        );
    }
}

#[test]
fn a_mismatched_update_acknowledgement_is_uncertain() {
    for wrong_time in [true, false] {
        let provider = Memory {
            wrong_time,
            wrong_occurrence: !wrong_time,
            ..Default::default()
        };
        let snapshot = provider.load();
        let item = detail(&occurrence());
        let mut draft = Draft::<Utc>::for_event(&item, None).unwrap();
        draft.change(TITLE, "Updated".into());
        let plan = snapshot
            .plan(&preferences(), &draft, Some(&item), Action::Save)
            .unwrap();
        assert!(
            plan.execute(&provider, || Ok(()), None)
                .unwrap_err()
                .uncertain
        );
    }
}

#[test]
fn same_source_moves_and_rescheduling_use_the_original_version_and_verify_the_new_schedule() {
    let mut provider = Memory::default();
    provider.calendars.push(calendar("project", "company"));
    let snapshot = provider.load();
    let item = snapshot
        .open(&provider, &preferences(), &occurrence(), "UTC")
        .unwrap();
    let mut draft = Draft::<Utc>::for_event(&item, None).unwrap();
    draft.calendar_id = "project".into();
    draft.change(START_TIME, "12:15".into());
    let plan = snapshot
        .plan(&preferences(), &draft, Some(&item), Action::Save)
        .unwrap();
    let expected = plan.updated_input().unwrap();
    assert_eq!(expected.calendar_id, "project");
    assert_eq!(
        expected.interval.start.as_deref(),
        Some("2028-02-29T12:15:00.000Z")
    );
    plan.execute(&provider, || Ok(()), None).unwrap();
    assert_eq!(
        provider.calls(),
        ["catalog", "start", "detail", "preflight", "update"]
    );
}

#[test]
fn disabled_editing_and_independent_update_and_delete_permissions_are_respected() {
    let mut provider = Memory::default();
    provider.caps.update = false;
    provider.caps.create = false;
    let snapshot = provider.load();
    let mut prefs = preferences();
    prefs.allow_editing = false;
    let view = snapshot
        .open(&provider, &prefs, &occurrence(), "UTC")
        .unwrap();
    assert!(!view.can_edit());
    prefs.allow_editing = true;
    let item = snapshot
        .open(&provider, &prefs, &occurrence(), "UTC")
        .unwrap();
    let mut draft = Draft::<Utc>::for_event(&item, None).unwrap();
    draft.change(TITLE, "Changed".into());
    assert!(
        snapshot
            .plan(&prefs, &draft, Some(&item), Action::Save)
            .is_err()
    );
    let delete = snapshot
        .plan(&prefs, &draft, Some(&item), Action::Delete)
        .unwrap();
    delete.execute(&provider, || Ok(()), None).unwrap();
    assert_eq!(
        provider.calls(),
        ["catalog", "start", "detail", "detail", "delete"]
    );
}

#[test]
fn a_stale_feed_row_cannot_substitute_content_or_route_another_connections_events() {
    let provider = Memory {
        caps: Capabilities::default(),
        ..Default::default()
    };
    let snapshot = provider.load();
    let mut stale = occurrence();
    stale.title = "Old title".into();
    let latest = snapshot
        .open(&provider, &preferences(), &stale, "UTC")
        .unwrap();
    assert_eq!(latest.event.title, "Review");
    let mut foreign = occurrence();
    foreign.provider_id = "different".into();
    *provider.pages.lock().unwrap() = vec![Ok(page(vec![foreign], None))];
    let request = Read {
        range: Some(Range::month(day())),
        ..Default::default()
    };
    assert!(read(&provider, request, &Utc, || true).is_err());
}

#[test]
fn cancellation_after_preflight_or_after_claim_never_dispatches_a_create() {
    use std::cell::Cell;
    for stop in [2, 3] {
        let provider = Memory::default();
        let snapshot = provider.load();
        let mut journal = Journal::default();
        let calls = Cell::new(0);
        let plan = snapshot
            .plan(&preferences(), &new_draft(), None, Action::Save)
            .unwrap();
        let error = plan
            .execute(
                &provider,
                || {
                    calls.set(calls.get() + 1);
                    if calls.get() == stop {
                        return Err(Failure::before("Workspace changed"));
                    }
                    Ok(())
                },
                Some(&mut journal),
            )
            .unwrap_err();
        assert!(!error.uncertain);
        assert!(!journal.pending && !journal.confirmed);
        assert_eq!(journal.refused, stop == 3);
        assert_eq!(provider.calls(), ["catalog", "start", "preflight"]);
    }
}

#[test]
fn excessive_calendars_events_and_pages_fail_without_exposing_partial_results() {
    let request = || Read {
        range: Some(Range::month(day())),
        ..Default::default()
    };
    let provider = Memory {
        calendars: (0..501)
            .map(|i| calendar(&i.to_string(), "company"))
            .collect(),
        ..Default::default()
    };
    assert!(read(&provider, request(), &Utc, || true).is_err());
    assert_eq!(provider.calls(), ["catalog"]);

    let provider = Memory::default();
    *provider.pages.lock().unwrap() = (0..100)
        .map(|i| Ok(page(vec![], Some(&format!("next-{i}")))))
        .collect();
    assert!(read(&provider, request(), &Utc, || true).is_err());
    assert_eq!(provider.calls().len(), 101);

    let provider = Memory::default();
    *provider.pages.lock().unwrap() = vec![
        Ok(page(vec![occurrence(); 10_000], Some("last"))),
        Ok(page(vec![occurrence()], None)),
    ];
    assert!(read(&provider, request(), &Utc, || true).is_err());
    assert_eq!(provider.calls(), ["catalog", "start", "last"]);
}
