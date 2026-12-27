//! Wire data shared with Obim's EventKit helper. Only Connect can ask macOS
//! for permission. An unsuccessful mutation with no known outcome is uncertain.
use chrono::{DateTime, Duration, NaiveDate, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

pub(super) fn stamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn canonical(value: &str) -> Option<DateTime<Utc>> {
    let instant = value.parse().ok()?;
    (value.len() == 24 && stamp(instant) == value).then_some(instant)
}

fn timestamp<'de, D: serde::Deserializer<'de>>(input: D) -> Result<DateTime<Utc>, D::Error> {
    canonical(&String::deserialize(input)?)
        .ok_or_else(|| serde::de::Error::custom("Expected a UTC timestamp with milliseconds"))
}

fn id(value: &str) -> bool {
    !value.is_empty() && value.encode_utf16().count() <= 4096
}

fn color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value.bytes().skip(1).all(|c| c.is_ascii_hexdigit())
}

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Access {
    #[default]
    Unchecked,
    NotDetermined,
    WriteOnly,
    Authorized,
    Restricted,
    Denied,
}

impl Access {
    /// Only show a separate explanation when macOS reports a restriction.
    pub fn restriction(self) -> Option<&'static str> {
        match self {
            Self::Denied => Some("Enable Calendar access for Obim Editor in System Settings."),
            Self::Restricted => Some("Calendar access is restricted on this Mac."),
            Self::WriteOnly => Some("Full Calendar access is needed to show events."),
            Self::Unchecked | Self::NotDetermined | Self::Authorized => None,
        }
    }

    pub fn can_connect(self) -> bool {
        matches!(self, Self::NotDetermined | Self::WriteOnly)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Calendar {
    pub id: String,
    pub title: String,
    pub source_id: String,
    pub source_title: String,
    pub read_only: bool,
    pub color: String,
}

impl Calendar {
    pub fn display_name(&self) -> String {
        if self.source_title.is_empty() || self.source_title == self.title {
            self.title.clone()
        } else {
            format!("{} in {}", self.title, self.source_title)
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Event {
    pub id: String,
    pub calendar_id: String,
    pub calendar_name: String,
    pub color: String,
    pub title: String,
    pub location: String,
    #[serde(deserialize_with = "timestamp")]
    pub start: DateTime<Utc>,
    #[serde(deserialize_with = "timestamp")]
    pub end: DateTime<Utc>,
    pub all_day: bool,
    pub start_day: Option<NaiveDate>,
    pub end_day_exclusive: Option<NaiveDate>,
    pub read_only: bool,
}

impl Event {
    pub fn same_occurrence(&self, other: &Self) -> bool {
        self.id == other.id && self.calendar_id == other.calendar_id && self.start == other.start
    }

    pub fn valid(&self) -> bool {
        id(&self.id)
            && id(&self.calendar_id)
            && color(&self.color)
            && self.title.encode_utf16().count() <= 16_384
            && self.location.encode_utf16().count() <= 16_384
            && self.calendar_name.encode_utf16().count() <= 4096
            && self.end >= self.start
            && if self.all_day {
                self.start_day
                    .zip(self.end_day_exclusive)
                    .is_some_and(|(a, b)| a < b)
            } else {
                self.start_day.is_none() && self.end_day_exclusive.is_none()
            }
    }

    pub fn name(&self) -> &str {
        if self.title.trim().is_empty() {
            "Untitled event"
        } else {
            &self.title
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

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Interval {
    pub all_day: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_day: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_day_exclusive: Option<NaiveDate>,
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
        let reference = &self.reference;
        event.valid()
            && event.id == requested
            && reference.id == requested
            && event.calendar_id == reference.calendar_id
            && id(&reference.source_id)
            && id(&reference.event_identifier)
            && id(&reference.item_identifier)
            && !reference.original.is_empty()
            && reference.original.len() <= 128
            && !reference.display_time_zone.is_empty()
            && reference.display_time_zone.len() <= 256
            && canonical(&reference.lookup_start).is_some()
            && self.revision.as_ref().is_none_or(|value| {
                value.len() == 64
                    && value
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            })
            && self
                .interval
                .as_ref()
                .is_none_or(|interval| interval.matches(event))
            && (!self.can_edit
                || (!event.read_only
                    && self.revision.is_some()
                    && self.interval.is_some()
                    && self.read_only_reason.is_none()))
    }
}

impl Interval {
    /// An editable base must describe the occurrence on screen. Accepting a
    /// mismatched interval would turn a title-only edit into a schedule change.
    fn matches(&self, event: &Event) -> bool {
        if self.all_day != event.all_day {
            return false;
        }
        if self.all_day {
            self.start.is_none()
                && self.end.is_none()
                && self.time_zone.is_none()
                && self.start_day == event.start_day
                && self.end_day_exclusive == event.end_day_exclusive
                && self
                    .start_day
                    .zip(self.end_day_exclusive)
                    .is_some_and(|(a, b)| b > a && b - a <= Duration::days(366))
        } else {
            self.start_day.is_none()
                && self.end_day_exclusive.is_none()
                && self.start.as_deref().and_then(canonical) == Some(event.start)
                && self.end.as_deref().and_then(canonical) == Some(event.end)
                && self
                    .time_zone
                    .as_deref()
                    .is_some_and(super::time::valid_zone)
                && event.end > event.start
                && event.end - event.start <= Duration::days(366)
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Input {
    pub calendar_id: String,
    pub title: String,
    pub interval: Interval,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Patch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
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

#[derive(Debug)]
pub(super) struct Failure {
    pub message: String,
    pub uncertain: bool,
}

impl Failure {
    pub fn before(error: impl ToString) -> Self {
        Self {
            message: error.to_string(),
            uncertain: false,
        }
    }

    pub fn uncertain(error: impl ToString) -> Self {
        Self {
            message: error.to_string(),
            uncertain: true,
        }
    }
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
                    && c.iter().all(|v| {
                        id(&v.id)
                            && id(&v.source_id)
                            && color(&v.color)
                            && v.title.encode_utf16().count() <= 4096
                            && v.source_title.encode_utf16().count() <= 4096
                    })
                    && self.default_calendar_id.as_deref().is_none_or(id)
            }),
            Request::Events { .. } => self
                .events
                .as_ref()
                .is_some_and(|v| v.len() <= 10_000 && v.iter().all(Event::valid)),
            Request::Detail { id, .. } => {
                authorized && self.detail.as_ref().is_some_and(|detail| detail.valid(id))
            }
            Request::Create { input } => {
                authorized
                    && self.event.as_ref().is_some_and(|e| {
                        e.valid() && e.calendar_id == input.calendar_id && e.title == input.title
                    })
            }
            Request::Update { .. } => authorized && self.event.as_ref().is_some_and(Event::valid),
            Request::Delete { .. } => self.deleted == Some(true),
        };
        if !valid || self.status.is_none() {
            return Err(Failure::uncertain(
                "Calendar returned an incomplete result. Check Apple Calendar before trying again.",
            ));
        }
        Ok(self)
    }
}
