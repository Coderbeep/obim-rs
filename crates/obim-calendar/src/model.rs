//! Calendar values and the portable edit format. Timed intervals use
//! canonical UTC milliseconds. All-day intervals use exclusive civil dates.
use chrono::{DateTime, Datelike, Duration, NaiveDate, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

pub fn stamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub(crate) fn canonical(value: &str) -> Option<DateTime<Utc>> {
    let instant = value.parse().ok()?;
    (value.len() == 24 && stamp(instant) == value).then_some(instant)
}

fn timestamp<'de, D: serde::Deserializer<'de>>(input: D) -> Result<DateTime<Utc>, D::Error> {
    canonical(&String::deserialize(input)?)
        .ok_or_else(|| serde::de::Error::custom("Expected a UTC timestamp with milliseconds"))
}

pub(crate) fn id(value: &str) -> bool {
    !value.is_empty() && !value.contains(char::is_control) && value.encode_utf16().count() <= 4096
}

fn color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value.bytes().skip(1).all(|c| c.is_ascii_hexdigit())
}

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    #[default]
    Unchecked,
    NotDetermined,
    WriteOnly,
    Authorized,
    Restricted,
    Denied,
}

impl Access {
    pub fn can_connect(self) -> bool {
        matches!(self, Self::NotDetermined | Self::WriteOnly)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub id: String,
    pub title: String,
    pub source_id: String,
    pub source_title: String,
    pub read_only: bool,
    pub color: String,
}

impl Calendar {
    pub fn valid(&self) -> bool {
        id(&self.id)
            && id(&self.source_id)
            && color(&self.color)
            && self.title.encode_utf16().count() <= 4096
            && self.source_title.encode_utf16().count() <= 4096
    }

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
pub struct Event {
    /// Stable connection key, assigned by the adapter. A remote payload
    /// cannot choose which connection is allowed to edit this event.
    #[serde(skip)]
    pub provider_id: String,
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
        self.provider_id == other.provider_id
            && self.id == other.id
            && self.calendar_id == other.calendar_id
            && self.start == other.start
    }

    pub fn valid(&self) -> bool {
        id(&self.provider_id)
            && id(&self.id)
            && id(&self.calendar_id)
            && color(&self.color)
            && self.title.encode_utf16().count() <= 16_384
            && self.location.encode_utf16().count() <= 16_384
            && self.calendar_name.encode_utf16().count() <= 4096
            && self.end >= self.start
            && (0..=9999).contains(&self.start.date_naive().year())
            && (0..=9999).contains(&self.end.date_naive().year())
            && if self.all_day {
                self.start_day
                    .zip(self.end_day_exclusive)
                    .is_some_and(|(a, b)| a < b && a.year() >= 0 && b.year() <= 9999)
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

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Interval {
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

/// A backend-specific locator and an opaque concurrency token. Only the
/// originating adapter interprets them. Neither belongs in a task note.
#[derive(Clone, PartialEq, Eq)]
pub struct Version {
    pub locator: Vec<u8>,
    pub revision: String,
}

impl Version {
    fn valid(&self) -> bool {
        !self.locator.is_empty()
            && self.locator.len() <= 64 * 1024
            && !self.revision.is_empty()
            && self.revision.len() <= 4096
    }
}

/// Authoritative occurrence read for editing. A read-only occurrence may
/// omit the version and editable interval.
#[derive(Clone)]
pub struct Detail {
    pub event: Event,
    pub source_id: String,
    /// Stable across schedule changes, for recovering timed events.
    pub item_id: String,
    pub display_time_zone: String,
    pub interval: Option<Interval>,
    pub version: Option<Version>,
    pub read_only_reason: Option<String>,
}

impl Detail {
    pub fn valid(&self) -> bool {
        self.event.valid()
            && id(&self.source_id)
            && id(&self.item_id)
            && valid_zone_name(&self.display_time_zone)
            && self
                .read_only_reason
                .as_ref()
                .is_none_or(|reason| reason.encode_utf16().count() <= 16_384)
            && self
                .interval
                .as_ref()
                .is_none_or(|i| i.matches(&self.event))
            && self.version.as_ref().is_none_or(|v| {
                v.valid()
                    && !self.event.read_only
                    && self.interval.is_some()
                    && self.read_only_reason.is_none()
            })
    }

    pub fn can_edit(&self) -> bool {
        self.version.is_some() && self.valid()
    }
}

pub(crate) fn valid_zone_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 256 && !name.contains(char::is_control)
}

impl Interval {
    /// Start and end are either both civil dates or both exact instants.
    pub fn valid(&self) -> bool {
        if self.all_day {
            self.start.is_none()
                && self.end.is_none()
                && self.time_zone.is_none()
                && self
                    .start_day
                    .zip(self.end_day_exclusive)
                    .is_some_and(|(a, b)| {
                        a.year() >= 100 && b.year() <= 9999 && b > a && b - a <= Duration::days(366)
                    })
        } else {
            self.start_day.is_none()
                && self.end_day_exclusive.is_none()
                && self.time_zone.as_deref().is_some_and(valid_zone_name)
                && self
                    .start
                    .as_deref()
                    .and_then(canonical)
                    .zip(self.end.as_deref().and_then(canonical))
                    .is_some_and(|(a, b)| b > a && b - a <= Duration::days(366))
        }
    }

    /// Reject mismatched bases and acknowledgements even for a title-only edit.
    pub fn matches(&self, event: &Event) -> bool {
        self.valid()
            && self.all_day == event.all_day
            && if self.all_day {
                self.start_day == event.start_day
                    && self.end_day_exclusive == event.end_day_exclusive
            } else {
                self.start.as_deref().and_then(canonical) == Some(event.start)
                    && self.end.as_deref().and_then(canonical) == Some(event.end)
            }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub calendar_id: String,
    pub title: String,
    pub interval: Interval,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub enabled: bool,
    pub allow_editing: bool,
    pub visible_calendar_ids: Option<Vec<String>>,
    pub default_calendar_id: Option<String>,
    pub show_month_dots: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_editing: false,
            visible_calendar_ids: None,
            default_calendar_id: None,
            show_month_dots: true,
        }
    }
}

impl Preferences {
    pub fn visible(&self, id: &str) -> bool {
        self.visible_calendar_ids
            .as_ref()
            .is_none_or(|ids| ids.iter().any(|key| key == id))
    }
}

/// A definite rejection can be corrected and resubmitted. An uncertain
/// outcome may already have changed the provider and needs reconciliation.
#[derive(Debug)]
pub struct Failure {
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

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Failure {}
