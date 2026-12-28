//! Wire data shared with Obim's EventKit helper. Only Connect can ask macOS
//! for permission. An unsuccessful mutation with no known outcome is uncertain.
use super::{apple::ID, time::MacZone};
use chrono::{DateTime, Utc};
use obim_calendar::{
    Access, Calendar, Event, Failure, Input, Interval, Patch, Version, Zone, stamp,
};
use serde::{Deserialize, Serialize};

fn canonical(value: &str) -> Option<DateTime<Utc>> {
    let instant = value.parse().ok()?;
    (value.len() == 24 && stamp(instant) == value).then_some(instant)
}

fn id(value: &str) -> bool {
    !value.is_empty() && !value.contains(char::is_control) && value.encode_utf16().count() <= 4096
}

pub(super) trait AccessHint {
    fn restriction(self) -> Option<&'static str>;
}

impl AccessHint for Access {
    /// Only show a separate explanation when macOS reports a restriction.
    fn restriction(self) -> Option<&'static str> {
        match self {
            Self::Denied => Some("Enable Calendar access for Obim Editor in System Settings."),
            Self::Restricted => Some("Calendar access is restricted on this Mac."),
            Self::WriteOnly => Some("Full Calendar access is needed to show events."),
            Self::Unchecked | Self::NotDetermined | Self::Authorized => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Reference {
    pub id: String,
    pub calendar_id: String,
    pub source_id: String,
    pub event_identifier: String,
    pub item_identifier: String,
    pub original: String,
    pub lookup_start: String,
    pub display_time_zone: String,
}

impl Reference {
    fn valid(&self, event: &Event) -> bool {
        self.id == event.id
            && self.calendar_id == event.calendar_id
            && id(&self.source_id)
            && id(&self.event_identifier)
            && id(&self.item_identifier)
            && !self.original.is_empty()
            && self.original.len() <= 128
            && !self.display_time_zone.is_empty()
            && self.display_time_zone.len() <= 256
            && canonical(&self.lookup_start).is_some_and(|raw| {
                // For all-day events the helper normalizes its summary to
                // the start of the civil day but keeps the raw lookup instant.
                raw == event.start
                    || (event.all_day
                        && raw >= event.start
                        && raw < event.end
                        && MacZone::named(&self.display_time_zone)
                            .is_some_and(|zone| Some(zone.wall(raw).date()) == event.start_day))
            })
    }

    pub fn from_detail(detail: &obim_calendar::Detail) -> Result<(Self, String), Failure> {
        let invalid = || Failure::before("Reopen the event before changing it.");
        let version = detail.version.as_ref().ok_or_else(invalid)?;
        let reference: Self = serde_json::from_slice(&version.locator).map_err(|_| invalid())?;
        if detail.event.provider_id != ID
            || !detail.can_edit()
            || !reference.valid(&detail.event)
            || reference.item_identifier != detail.item_id
            || reference.source_id != detail.source_id
            || reference.display_time_zone != detail.display_time_zone
            || !revision(&version.revision)
        {
            return Err(invalid());
        }
        Ok((reference, version.revision.clone()))
    }
}

fn revision(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Detail {
    pub event: Event,
    pub reference: Reference,
    pub revision: Option<String>,
    pub interval: Option<Interval>,
    pub can_edit: bool,
    pub read_only_reason: Option<String>,
}

impl Detail {
    fn valid(&self, requested: &str) -> bool {
        let event = &self.event;
        event.valid()
            && event.id == requested
            && self.reference.valid(event)
            && self.revision.as_deref().is_none_or(revision)
            && self.interval.as_ref().is_none_or(|interval| {
                interval.matches(event)
                    && interval
                        .time_zone
                        .as_deref()
                        .is_none_or(|name| super::time::editable_zone(name).is_some())
            })
            && (!self.can_edit
                || (!event.read_only
                    && self.revision.is_some()
                    && self.interval.is_some()
                    && self.read_only_reason.is_none()))
    }

    // Only the Apple adapter encodes and decodes the helper reference.
    pub fn into_detail(self) -> Result<obim_calendar::Detail, Failure> {
        let version = if self.can_edit {
            Some(Version {
                locator: serde_json::to_vec(&self.reference).map_err(Failure::before)?,
                revision: self
                    .revision
                    .ok_or_else(|| Failure::before("Missing event revision."))?,
            })
        } else {
            None
        };
        Ok(obim_calendar::Detail {
            event: self.event,
            source_id: self.reference.source_id,
            item_id: self.reference.item_identifier,
            display_time_zone: self.reference.display_time_zone,
            interval: self.interval,
            version,
            read_only_reason: self.read_only_reason,
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub(super) enum Request {
    Connect,
    Calendars,
    Events {
        start: String,
        end: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        calendar_ids: Option<Vec<String>>,
    },
    Detail {
        id: String,
        start: String,
    },
    ResolveWallTime {
        day: String,
        time: String,
        time_zone: String,
    },
    Create {
        input: Input,
    },
    Update {
        reference: Reference,
        expected_revision: String,
        patch: Patch,
    },
    Delete {
        reference: Reference,
        expected_revision: String,
    },
}

#[derive(Default, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Reply {
    pub success: bool,
    pub status: Option<Access>,
    pub error: Option<String>,
    pub outcome: Option<String>,
    pub calendars: Option<Vec<Calendar>>,
    pub default_calendar_id: Option<String>,
    pub events: Option<Vec<Event>>,
    pub times: Option<Vec<String>>,
    pub detail: Option<Box<Detail>>,
    pub event: Option<Event>,
    pub deleted: Option<bool>,
}

impl Reply {
    pub fn checked(mut self, request: &Request) -> Result<Self, Failure> {
        if !self.success {
            return Err(Failure {
                message: self
                    .error
                    .take()
                    .unwrap_or_else(|| "Calendar could not complete this request.".into()),
                uncertain: self.outcome.as_deref() != Some("not-written"),
            });
        }
        // The helper cannot supply or override the local connection ID.
        for event in self.events.iter_mut().flatten().chain(&mut self.event) {
            event.provider_id = ID.to_owned();
        }
        if let Some(detail) = &mut self.detail {
            detail.event.provider_id = ID.to_owned();
        }
        let authorized = self.status == Some(Access::Authorized);
        let valid = match request {
            Request::Connect => self.status.is_some(),
            Request::ResolveWallTime { .. } => {
                authorized
                    && self
                        .times
                        .as_ref()
                        .is_some_and(|t| t.len() <= 2 && t.iter().all(|s| canonical(s).is_some()))
            }
            Request::Calendars => self.calendars.as_ref().is_some_and(|c| {
                c.len() <= 500
                    && c.iter().all(Calendar::valid)
                    && self.default_calendar_id.as_deref().is_none_or(id)
            }),
            Request::Events { .. } => self
                .events
                .as_ref()
                .is_some_and(|v| v.len() <= 10_000 && v.iter().all(Event::valid)),
            Request::Detail { id, start } => {
                authorized
                    && self.detail.as_ref().is_some_and(|detail| {
                        detail.valid(id) && canonical(start) == Some(detail.event.start)
                    })
            }
            Request::Create { input } => {
                authorized
                    && self.event.as_ref().is_some_and(|e| {
                        e.valid() && e.calendar_id == input.calendar_id && e.title == input.title
                    })
            }
            Request::Update { .. } => authorized && self.event.as_ref().is_some_and(Event::valid),
            Request::Delete { .. } => authorized && self.deleted == Some(true),
        };
        if !valid || self.status.is_none() {
            return Err(Failure::uncertain(
                "Calendar returned an incomplete result. Check Apple Calendar before trying again.",
            ));
        }
        Ok(self)
    }
}
