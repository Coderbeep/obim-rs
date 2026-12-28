//! Bounded, cancellable agenda reads and calendar selection.
use crate::{
    Access, Calendar, Capabilities, Detail, Event, Failure, Preferences, Provider, Query, Range,
    Rows, Zone, model::id,
};
use std::collections::{HashMap, HashSet};

const MAX_CALENDARS: usize = 500;
const MAX_EVENTS: usize = 10_000;
const MAX_PAGES: usize = 100;

/// A passive catalog read by default. Only set connect after an explicit
/// user action. A missing range or an empty selection skips the event read.
#[derive(Default)]
pub struct Read<'a> {
    pub connect: bool,
    pub range: Option<Range>,
    pub calendars: Option<&'a [String]>,
}

/// A single connection's authorized result. On a partial read failure only
/// the catalog is available. Pages are published together or discarded.
#[derive(Clone, Default)]
pub struct Snapshot {
    pub provider_id: String,
    pub capabilities: Capabilities,
    pub status: Access,
    pub calendars: Vec<Calendar>,
    pub system_default: Option<String>,
    pub rows: Rows,
    pub error: Option<String>,
}

impl Snapshot {
    fn empty(provider: &dyn Provider, status: Access) -> Self {
        Self {
            provider_id: provider.id().to_owned(),
            capabilities: provider.capabilities(),
            status,
            ..Self::default()
        }
    }

    pub fn writable<'a>(
        &'a self,
        prefs: &'a Preferences,
        source: Option<&'a str>,
    ) -> impl Iterator<Item = &'a Calendar> {
        self.calendars.iter().filter(move |calendar| {
            prefs.enabled
                && prefs.allow_editing
                && self.status == Access::Authorized
                && self.capabilities.writable()
                && prefs.visible(&calendar.id)
                && !calendar.read_only
                && source.is_none_or(|id| id == calendar.source_id)
        })
    }

    pub fn preferred_id<'a>(&'a self, prefs: &'a Preferences) -> Option<&'a str> {
        prefs
            .default_calendar_id
            .as_deref()
            .or(self.system_default.as_deref())
    }

    /// Never pick another account when the selected default is hidden,
    /// read-only or missing.
    pub fn destination(&self, prefs: &Preferences) -> Option<String> {
        if !self.capabilities.create {
            return None;
        }
        let preferred = self.preferred_id(prefs)?;
        self.writable(prefs, None)
            .find(|c| c.id == preferred)
            .map(|c| c.id.clone())
    }

    /// Inspect exactly the occurrence selected by the user. A read-only
    /// feed can use its summary without implementing a detail endpoint.
    pub fn open(
        &self,
        provider: &dyn Provider,
        prefs: &Preferences,
        event: &Event,
        display_zone: &str,
    ) -> Result<Detail, Failure> {
        let changed =
            || Failure::before("This event or its calendar changed. Refresh and reopen it.");
        if self.provider_id != provider.id()
            || event.provider_id != self.provider_id
            || self.status != Access::Authorized
            || !prefs.enabled
            || !prefs.visible(&event.calendar_id)
        {
            return Err(changed());
        }
        let calendar = self
            .calendars
            .iter()
            .find(|c| c.id == event.calendar_id)
            .ok_or_else(changed)?;
        // A caller can retain a stale summary between refreshes. Use the
        // latest row's permission and content, never the caller's copy.
        let event = self
            .rows
            .values()
            .flatten()
            .find(|row| row.same_occurrence(event))
            .map(|row| row.as_ref())
            .ok_or_else(changed)?;
        let capabilities = provider.capabilities();
        let mut detail = if self.capabilities.details && capabilities.details {
            provider.detail(event)?
        } else {
            Detail {
                event: event.clone(),
                source_id: calendar.source_id.clone(),
                item_id: event.id.clone(),
                display_time_zone: display_zone.to_string(),
                interval: None,
                version: None,
                read_only_reason: None,
            }
        };
        if !detail.valid()
            || !detail.event.same_occurrence(event)
            || detail.source_id != calendar.source_id
            || self.provider_id != provider.id()
        {
            return Err(changed());
        }
        if !prefs.allow_editing
            || event.read_only
            || calendar.read_only
            || !(self.capabilities.update && capabilities.update
                || self.capabilities.delete && capabilities.delete)
        {
            detail.version = None;
        }
        Ok(detail)
    }
}

/// Read one connection. The host still checks its generation and workspace
/// before publishing this result. The active callback stops further calls
/// if the user switches accounts, hides the panel or cancels the request.
pub fn read(
    provider: &dyn Provider,
    request: Read<'_>,
    zone: &impl Zone,
    active: impl Fn() -> bool,
) -> Result<Snapshot, Failure> {
    let provider_id = provider.id().to_owned();
    if !id(&provider_id) {
        return Err(Failure::before(
            "The calendar connection has no valid identity.",
        ));
    }
    let check = || {
        if !active() || provider.id() != provider_id {
            Err(Failure::before("Calendar request cancelled."))
        } else {
            Ok(())
        }
    };
    if request.connect {
        check()?;
        let status = provider.connect()?;
        check()?;
        if status != Access::Authorized {
            let mut denied = Snapshot::empty(provider, status);
            if status.can_connect() {
                denied.error = Some(
                    "Full access was not granted. Check calendar access, then reconnect.".into(),
                );
            }
            return Ok(denied);
        }
    }
    check()?;
    let catalog = provider.catalog()?;
    check()?;
    let mut snapshot = Snapshot::empty(provider, catalog.status);
    if catalog.status != Access::Authorized {
        return Ok(snapshot);
    }
    let mut ids = HashSet::new();
    if catalog.calendars.len() > MAX_CALENDARS
        || !catalog
            .calendars
            .iter()
            .all(|c| c.valid() && ids.insert(&c.id))
        || catalog
            .default_calendar_id
            .as_deref()
            .is_some_and(|s| !id(s))
    {
        return Err(Failure::before(
            "The calendar catalog is invalid or ambiguous.",
        ));
    }
    snapshot.calendars = catalog.calendars;
    snapshot.calendars.sort_by(|a, b| {
        (&a.source_title, &a.title, &a.id).cmp(&(&b.source_title, &b.title, &b.id))
    });
    snapshot.system_default = catalog.default_calendar_id;
    let Some(range) = request.range else {
        return Ok(snapshot);
    };
    let visible: HashMap<_, _> = snapshot
        .calendars
        .iter()
        .filter(|c| {
            request
                .calendars
                .is_none_or(|selected| selected.contains(&c.id))
        })
        .map(|c| (c.id.as_str(), c))
        .collect();
    if visible.is_empty() {
        return Ok(snapshot);
    }
    let (start, end) = range
        .bounds(zone)
        .ok_or_else(|| Failure::before("This month is outside the supported range."))?;
    let query = Query {
        start,
        end,
        calendar_ids: request.calendars.map(|_| {
            snapshot
                .calendars
                .iter()
                .filter(|c| visible.contains_key(c.id.as_str()))
                .map(|c| c.id.clone())
                .collect()
        }),
    };
    let mut events = vec![];
    let mut received = 0;
    let mut cursor: Option<String> = None;
    let mut seen = HashSet::new();
    for _ in 0..MAX_PAGES {
        check()?;
        let page = provider.events(&query, cursor.as_deref());
        check()?;
        let page = match page {
            Ok(page) => page,
            Err(error) => {
                snapshot.error = Some(error.message);
                return Ok(snapshot);
            }
        };
        if page.status != Access::Authorized {
            return Ok(Snapshot::empty(provider, page.status));
        }
        if page.events.len() > MAX_EVENTS - received {
            return Err(Failure::before("Too many events. Choose fewer calendars."));
        }
        received += page.events.len();
        for mut event in page.events {
            let Some(calendar) = visible.get(event.calendar_id.as_str()) else {
                continue;
            };
            if event.provider_id != provider_id || !event.valid() {
                return Err(Failure::before("Calendar returned an invalid event."));
            }
            event.read_only |= calendar.read_only;
            events.push(event);
        }
        let Some(next) = page.next else {
            snapshot.rows = range.rows(zone, events);
            return Ok(snapshot);
        };
        if next.is_empty() || next.len() > 8192 || !seen.insert(next.clone()) {
            return Err(Failure::before(
                "The calendar returned an invalid page cursor.",
            ));
        }
        cursor = Some(next);
    }
    Err(Failure::before(
        "Too many calendar pages. Choose fewer calendars.",
    ))
}
