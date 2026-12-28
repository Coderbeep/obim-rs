//! Core Foundation supplies the host's zone database. Keep formatted labels
//! and text-field assistance here with the desktop UI.
use chrono::{DateTime, Days, FixedOffset, Local, NaiveDate, Utc};
use core_foundation::{
    base::TCFType,
    string::CFString,
    timezone::{CFTimeZone, CFTimeZoneCreateWithName, CFTimeZoneGetSecondsFromGMT},
};
pub(super) use obim_calendar::time::{END, END_TIME, FIELDS, START, START_TIME, TITLE};
use obim_calendar::{Event, Zone};

pub(super) type Draft = obim_calendar::Draft<MacZone>;

pub(super) fn system_zone() -> String {
    CFTimeZone::system().name().to_string()
}

// The helper accepts named event zones. A fixed GMT offset would lose
// future daylight-saving transitions.
pub(super) fn editable_zone(name: &str) -> Option<MacZone> {
    if name.starts_with(['+', '-']) || name.starts_with("GMT+") || name.starts_with("GMT-") {
        return None;
    }
    MacZone::named(name)
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct MacZone(CFTimeZone);

impl Zone for MacZone {
    fn named(name: &str) -> Option<Self> {
        if name.is_empty() || name.len() > 256 || name.contains('\0') {
            return None;
        }
        let name = CFString::new(name);
        // SAFETY: name lives through the call. Create transfers ownership of
        // a nonnull time zone, released once by the Core Foundation wrapper.
        unsafe {
            let zone = CFTimeZoneCreateWithName(std::ptr::null(), name.as_concrete_TypeRef(), 0);
            (!zone.is_null()).then(|| Self(CFTimeZone::wrap_under_create_rule(zone)))
        }
    }

    fn offset(&self, instant: DateTime<Utc>) -> FixedOffset {
        // CFAbsoluteTime counts seconds from 2001-01-01 UTC.
        let seconds = instant.timestamp_millis() as f64 / 1000. - 978_307_200.;
        // SAFETY: self retains the time zone for this call.
        FixedOffset::east_opt(unsafe {
            CFTimeZoneGetSecondsFromGMT(self.0.as_concrete_TypeRef(), seconds)
        } as i32)
        .expect("Core Foundation zone offset is less than a day")
    }
}

pub(super) trait EventDisplay {
    fn detail_range(&self, zone: Option<&str>) -> (String, String, Option<String>);
    fn label(&self, day: NaiveDate) -> String;
    fn menu_detail(&self, day: NaiveDate) -> String;
}

impl EventDisplay for Event {
    fn menu_detail(&self, day: NaiveDate) -> String {
        format!("{} on {}", self.label(day), self.calendar_name)
    }

    /// Event details must show both dates even for a single-day event. Keep
    /// date-only intervals civil and show the inclusive end from the editor.
    fn detail_range(&self, zone: Option<&str>) -> (String, String, Option<String>) {
        if let (Some(first), Some(exclusive)) = (self.start_day, self.end_day_exclusive) {
            return (
                first.format("%d-%m-%Y").to_string(),
                (exclusive - Days::new(1)).format("%d-%m-%Y").to_string(),
                None,
            );
        }
        let format = "%d-%m-%Y at %H:%M";
        if let Some(name) = zone
            && let Some(zone) = MacZone::named(name)
        {
            return (
                zone.wall(self.start).format(format).to_string(),
                zone.wall(self.end).format(format).to_string(),
                (name != system_zone()).then(|| name.to_owned()),
            );
        }
        (
            self.start.with_timezone(&Local).format(format).to_string(),
            self.end.with_timezone(&Local).format(format).to_string(),
            None,
        )
    }

    fn label(&self, day: NaiveDate) -> String {
        if let (Some(a), Some(b)) = (self.start_day, self.end_day_exclusive) {
            let last = b - Days::new(1);
            return if a == last {
                "All day".into()
            } else {
                format!(
                    "All day from {} to {}",
                    a.format("%b %-d"),
                    last.format("%b %-d")
                )
            };
        }
        let a = self.start.with_timezone(&Local);
        let b = self.end.with_timezone(&Local);
        let pattern = if a.date_naive() == day && b.date_naive() == day {
            "%H:%M"
        } else {
            "%b %-d %H:%M"
        };
        format!("{}–{}", a.format(pattern), b.format(pattern))
    }
}

/// Match the desktop clock field. Assist complete digits without rounding,
/// erasing invalid text or moving the caret on edits before a separator.
pub(super) fn assist_time(value: &str, caret: usize) -> (String, usize) {
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if let Some((hours, minutes)) = value.split_once("::")
        && (1..=2).contains(&hours.len())
        && minutes.len() <= 2
        && digits(hours)
        && digits(minutes)
    {
        return (
            format!("{hours}:{minutes}"),
            caret - usize::from(caret > hours.len() + 1),
        );
    }
    if let Some((hour, minutes)) = value.split_once(':')
        && hour.len() == 1
        && minutes.len() == 2
        && caret > 2
        && digits(hour)
        && digits(minutes)
    {
        return (format!("0{value}"), caret + 1);
    }
    if (2..=4).contains(&value.len()) && digits(value) {
        let (hours, minutes) = value.split_at(2);
        return (
            format!("{hours}:{minutes}"),
            caret + usize::from(caret >= 2),
        );
    }
    (value.to_owned(), caret)
}
