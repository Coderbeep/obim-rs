//! Calendar's civil days, exact instants and wall-clock labels are distinct.
//! Use macOS's time-zone data for the event's zone, even on a travelling Mac.
use super::protocol::{Detail, Event, Input, Interval, Request, stamp};
use chrono::{
    DateTime, Datelike, Days, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc,
};
use core_foundation::{
    base::TCFType,
    string::CFString,
    timezone::{CFTimeZone, CFTimeZoneCreateWithName, CFTimeZoneGetSecondsFromGMT},
};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

pub(super) type Rows = BTreeMap<NaiveDate, Vec<Arc<Event>>>;

pub(super) fn system_zone() -> String {
    CFTimeZone::system().name().to_string()
}

pub(super) fn valid_zone(name: &str) -> bool {
    !name.starts_with(['+', '-'])
        && !name.starts_with("GMT+")
        && !name.starts_with("GMT-")
        && Zone::new(name).is_some()
}

struct Zone(CFTimeZone);

impl Zone {
    fn new(name: &str) -> Option<Self> {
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

    fn offset(&self, instant: DateTime<Utc>) -> Duration {
        // CFAbsoluteTime counts seconds from 2001-01-01 UTC.
        let seconds = instant.timestamp_millis() as f64 / 1000. - 978_307_200.;
        // SAFETY: self retains the time zone for this call.
        Duration::seconds(unsafe {
            CFTimeZoneGetSecondsFromGMT(self.0.as_concrete_TypeRef(), seconds)
        } as i64)
    }

    fn wall(&self, instant: DateTime<Utc>) -> NaiveDateTime {
        instant.naive_utc() + self.offset(instant)
    }

    fn choices(&self, wall: NaiveDateTime) -> Vec<DateTime<Utc>> {
        let instant = wall.and_utc();
        let mut choices: Vec<_> = [-1, 0, 1]
            .into_iter()
            .map(|n| instant - self.offset(instant + Duration::days(n)))
            .filter(|t| self.wall(*t) == wall)
            .collect();
        choices.sort();
        choices.dedup();
        choices
    }
}

fn first_instant(day: NaiveDate) -> Option<DateTime<Utc>> {
    // Midnight itself may be skipped. Use the first representable minute,
    // with the earlier instant for repeated midnights.
    let midnight = day.and_hms_opt(0, 0, 0)?;
    (0..1440).find_map(|m| {
        Local
            .from_local_datetime(&(midnight + Duration::minutes(m)))
            .earliest()
            .map(|t| t.to_utc())
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Range {
    pub start: NaiveDate,
    pub end: NaiveDate,
}

impl Range {
    pub fn month(day: NaiveDate) -> Self {
        let first = day.with_day(1).unwrap();
        let start = first - Days::new(first.weekday().num_days_from_monday().into());
        Self {
            start,
            end: start + Days::new(42),
        }
    }

    pub fn query(&self, ids: Option<Vec<String>>) -> Option<Request> {
        let start = stamp(first_instant(self.start)?);
        let end = stamp(first_instant(self.end)?);
        (start.len() == 24 && end.len() == 24).then_some(Request::Events {
            start,
            end,
            calendar_ids: ids,
        })
    }

    pub fn rows(&self, events: Vec<Event>) -> Rows {
        let mut rows = Rows::new();
        let mut seen = HashSet::new();
        for event in events {
            if !event.valid() || !seen.insert(event.id.clone()) {
                continue;
            }
            let (start, end) =
                if let (Some(a), Some(b)) = (event.start_day, event.end_day_exclusive) {
                    (a, b)
                } else {
                    // A zero-length occurrence belongs to the day of its start.
                    // Midnight at the exclusive end never adds another day.
                    let last = if event.end == event.start {
                        event.end
                    } else {
                        event.end - Duration::nanoseconds(1)
                    };
                    (
                        event.start.with_timezone(&Local).date_naive(),
                        last.with_timezone(&Local).date_naive() + Days::new(1),
                    )
                };
            let event = Arc::new(event);
            for day in start
                .max(self.start)
                .iter_days()
                .take_while(|d| *d < end.min(self.end))
            {
                rows.entry(day).or_default().push(event.clone());
            }
        }
        for items in rows.values_mut() {
            items.sort_by(|a, b| {
                (!a.all_day, a.start, a.end, &a.title, &a.id)
                    .cmp(&(!b.all_day, b.start, b.end, &b.title, &b.id))
            });
        }
        rows
    }
}

impl Event {
    /// Event details must show both dates even for a single-day event. Keep
    /// date-only intervals civil and show the inclusive end from the editor.
    pub(super) fn detail_range(&self, zone: Option<&str>) -> (String, String, Option<String>) {
        if let (Some(first), Some(exclusive)) = (self.start_day, self.end_day_exclusive) {
            return (
                first.format("%d-%m-%Y").to_string(),
                (exclusive - Days::new(1)).format("%d-%m-%Y").to_string(),
                None,
            );
        }
        let format = "%d-%m-%Y at %H:%M";
        if let Some(name) = zone
            && let Some(zone) = Zone::new(name)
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

    pub fn label(&self, day: NaiveDate) -> String {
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

pub(super) const TITLE: usize = 0;
pub(super) const START: usize = 1;
pub(super) const START_TIME: usize = 2;
pub(super) const END: usize = 3;
pub(super) const END_TIME: usize = 4;
pub(super) const FIELDS: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Draft {
    pub fields: [String; FIELDS],
    pub all_day: bool,
    pub calendar_id: String,
    pub zone: String,
    pub chosen: [Option<DateTime<Utc>>; 2],
    original: [Option<DateTime<Utc>>; 2],
    duration: Duration,
    end_follows_start: bool,
    span: Duration,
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

fn day(value: &str) -> Option<NaiveDate> {
    let d = value.parse::<NaiveDate>().ok()?;
    (value.len() == 10 && d.year() >= 100 && d.to_string() == value).then_some(d)
}

fn valid_duration(d: Duration) -> bool {
    d > Duration::zero() && d <= Duration::days(366)
}

impl Draft {
    pub fn new(date: NaiveDate, calendar_id: String, now: DateTime<Local>) -> Self {
        let duration = Duration::minutes(30);
        let (start, end, chosen) = if date == now.date_naive() {
            // Round the instant, not an ambiguous local hour during a fold.
            let start = now + Duration::minutes(30 - i64::from(now.minute() % 30))
                - Duration::seconds(now.second().into())
                - Duration::nanoseconds(now.nanosecond().into());
            let end = start + duration;
            (
                start.naive_local(),
                end.naive_local(),
                [Some(start.to_utc()), Some(end.to_utc())],
            )
        } else {
            let start = date.and_hms_opt(9, 0, 0).unwrap();
            (start, start + duration, [None, None])
        };
        Self {
            fields: [
                String::new(),
                start.date().to_string(),
                start.format("%H:%M").to_string(),
                end.date().to_string(),
                end.format("%H:%M").to_string(),
            ],
            all_day: false,
            calendar_id,
            zone: system_zone(),
            chosen,
            original: chosen,
            duration,
            end_follows_start: false,
            span: Duration::zero(),
        }
    }

    pub fn for_event(detail: &Detail, remembered: Option<&Interval>) -> Option<Self> {
        let event = &detail.event;
        let interval = detail.interval.as_ref()?;
        let timed = if interval.all_day {
            remembered
        } else {
            Some(interval)
        };
        let name = timed
            .and_then(|i| i.time_zone.as_ref())
            .unwrap_or(&detail.reference.display_time_zone);
        let zone = Zone::new(name)?;
        let a = timed
            .and_then(|i| i.start.as_ref())
            .and_then(|s| s.parse().ok())
            .unwrap_or(event.start);
        let b = timed
            .and_then(|i| i.end.as_ref())
            .and_then(|s| s.parse().ok())
            .unwrap_or(event.end);
        let start = zone.wall(a);
        let end = zone.wall(b);
        let first = event.start_day.unwrap_or(start.date());
        let last = event
            .end_day_exclusive
            .map(|d| d - Days::new(1))
            .unwrap_or(end.date());
        let times = timed.is_some();
        let chosen = if times {
            [Some(a), Some(b)]
        } else {
            [None, None]
        };
        Some(Self {
            fields: [
                event.title.clone(),
                first.to_string(),
                if times {
                    start.format("%H:%M").to_string()
                } else {
                    "09:00".into()
                },
                last.to_string(),
                if times {
                    end.format("%H:%M").to_string()
                } else {
                    "09:30".into()
                },
            ],
            calendar_id: event.calendar_id.clone(),
            all_day: event.all_day,
            zone: name.clone(),
            chosen,
            original: chosen,
            duration: if times && valid_duration(b - a) {
                b - a
            } else {
                Duration::minutes(30)
            },
            end_follows_start: false,
            span: last - first,
        })
    }

    fn wall(&self, edge: usize) -> Option<NaiveDateTime> {
        let date = day(&self.fields[START + edge * 2])?;
        let text = &self.fields[START_TIME + edge * 2];
        let time = chrono::NaiveTime::parse_from_str(text, "%H:%M").ok()?;
        (time.format("%H:%M").to_string() == *text).then_some(date.and_time(time))
    }

    pub fn valid_endpoint(&self, edge: usize) -> bool {
        if self.all_day {
            day(&self.fields[START + edge * 2]).is_some()
        } else {
            self.wall(edge).is_some()
        }
    }

    pub fn offset_label(&self, instant: DateTime<Utc>) -> String {
        let Some(zone) = Zone::new(&self.zone) else {
            return format!("{} UTC", instant.format("%H:%M"));
        };
        let offset = zone.offset(instant).num_minutes();
        let minutes = offset.unsigned_abs();
        format!(
            "GMT{}{:02}:{:02}",
            if offset < 0 { "−" } else { "+" },
            minutes / 60,
            minutes % 60
        )
    }

    pub fn choices(&self, edge: usize) -> Vec<DateTime<Utc>> {
        self.wall(edge)
            .zip(Zone::new(&self.zone))
            .map_or_else(Vec::new, |(wall, zone)| zone.choices(wall))
    }

    pub fn selected(&self, edge: usize, occurrence: DateTime<Utc>) -> bool {
        self.chosen[edge]
            .is_some_and(|exact| exact >= occurrence && exact < occurrence + Duration::minutes(1))
    }

    fn instant(&self, edge: usize) -> Result<DateTime<Utc>, &'static str> {
        let wall = self
            .wall(edge)
            .ok_or("Enter a date as DD-MM-YYYY and time as HH:MM.")?;
        let zone = Zone::new(&self.zone).ok_or("This time zone is unavailable.")?;
        if let Some(exact) = self.chosen[edge] {
            let known = zone.wall(exact);
            if known.date() == wall.date()
                && known.hour() == wall.hour()
                && known.minute() == wall.minute()
            {
                return Ok(exact);
            }
        }
        match zone.choices(wall).as_slice() {
            [instant] => Ok(*instant),
            [] => Err("That time does not exist because the clocks change."),
            _ => Err("Choose which occurrence of the repeated hour to use."),
        }
    }

    pub fn change(&mut self, field: usize, value: String) {
        if self.fields[field] == value {
            return;
        }
        self.fields[field] = value;
        if field == TITLE {
            return;
        }
        let start = field == START || field == START_TIME;
        let edge = usize::from(!start);
        // A date or time may pass through an incomplete value while typing.
        // Returning to the original minute restores its exact native instant.
        self.chosen[edge] = self.original[edge].filter(|&instant| {
            let Some(zone) = Zone::new(&self.zone) else {
                return false;
            };
            let wall = zone.wall(instant);
            self.wall(edge).is_some_and(|typed| {
                typed.date() == wall.date()
                    && typed.hour() == wall.hour()
                    && typed.minute() == wall.minute()
            })
        });
        self.adjust(start);
    }

    pub fn step(&mut self, edge: usize, later: bool) -> Result<(), &'static str> {
        let field = START + edge * 2;
        let direction = if later { 1 } else { -1 };
        if self.all_day {
            let next = day(&self.fields[field])
                .and_then(|d| d.checked_add_signed(Duration::days(direction)))
                .filter(|d| (100..=9999).contains(&d.year()))
                .ok_or("Enter a date as DD-MM-YYYY.")?;
            self.change(field, next.to_string());
        } else {
            // Step real elapsed time, preserving seconds and the selected
            // occurrence through clock changes, even for an end-only edit.
            let instant = self.instant(edge)? + Duration::minutes(15 * direction);
            let zone = Zone::new(&self.zone).ok_or("This time zone is unavailable.")?;
            let wall = zone.wall(instant);
            if !(100..=9999).contains(&wall.year()) {
                return Err("This date is outside Apple Calendar’s supported range.");
            }
            self.fields[field] = wall.date().to_string();
            self.fields[field + 1] = wall.format("%H:%M").to_string();
            self.chosen[edge] = Some(instant);
            self.adjust(edge == 0);
        }
        Ok(())
    }

    pub fn choose(&mut self, edge: usize, instant: DateTime<Utc>) {
        if self.selected(edge, instant) {
            // Clicking the current offset must not round native seconds.
            return;
        }
        self.chosen[edge] = Some(instant);
        // Resolving an ambiguous start after a manual end edit must leave
        // that end in place. A later start edit carries the new duration.
        self.adjust(edge == 0 && self.end_follows_start);
    }

    fn adjust(&mut self, moved_start: bool) {
        self.end_follows_start = moved_start && !self.all_day;
        if self.all_day {
            if let Some(first) = day(&self.fields[START]) {
                if moved_start {
                    self.fields[END] = (first + self.span).to_string();
                } else if let Some(last) = day(&self.fields[END])
                    && valid_duration(last - first + Duration::days(1))
                {
                    self.span = last - first;
                }
            }
        } else if let Ok(start) = self.instant(0) {
            if moved_start && let Some(zone) = Zone::new(&self.zone) {
                let end = start + self.duration;
                self.fields[END] = zone.wall(end).date().to_string();
                self.fields[END_TIME] = zone.wall(end).format("%H:%M").to_string();
                self.chosen[1] = Some(end);
            } else if let Ok(end) = self.instant(1)
                && valid_duration(end - start)
            {
                self.duration = end - start;
            }
        }
    }

    pub fn toggle_all_day(&mut self) {
        self.all_day = !self.all_day;
        if !self.all_day
            && let (Some(a), Some(b)) = (self.wall(0), self.wall(1))
            && a.date() == b.date()
            && b.time() <= a.time()
            && !matches!((self.instant(0), self.instant(1)), (Ok(x), Ok(y)) if y > x)
        {
            // Restoring an overnight schedule after shortening its all-day
            // span to one date must also restore the following end date.
            self.change(END, (b.date() + Days::new(1)).to_string());
            return;
        }
        self.adjust(false);
    }

    pub fn input(&self) -> Result<Input, &'static str> {
        let title = self.fields[TITLE].trim();
        if title.is_empty() || title.encode_utf16().count() > 16_384 {
            return Err("Enter an event title of up to 16,384 characters.");
        }
        if self.calendar_id.is_empty() {
            return Err("Choose a writable calendar.");
        }
        let interval = if self.all_day {
            let start = day(&self.fields[START]).ok_or("Enter the start date as DD-MM-YYYY.")?;
            let end =
                day(&self.fields[END]).ok_or("Enter the end date as DD-MM-YYYY.")? + Days::new(1);
            if !valid_duration(end - start) || end.year() > 9999 {
                return Err("Check the end date. Events can last up to 366 days.");
            }
            Interval {
                all_day: true,
                start_day: Some(start),
                end_day_exclusive: Some(end),
                start: None,
                end: None,
                time_zone: None,
            }
        } else {
            let a = self.instant(0)?;
            let b = self.instant(1)?;
            if !valid_duration(b - a) {
                return Err("The event must end after it starts, within 366 days.");
            }
            Interval {
                all_day: false,
                start: Some(stamp(a)),
                end: Some(stamp(b)),
                time_zone: Some(self.zone.clone()),
                start_day: None,
                end_day_exclusive: None,
            }
        };
        Ok(Input {
            calendar_id: self.calendar_id.clone(),
            title: title.into(),
            interval,
        })
    }
}
