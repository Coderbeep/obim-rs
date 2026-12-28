//! A date in the calendar, a wall-clock label and an instant are distinct.
//! Use the same zone for both the query window and grouping its results.
use crate::{Detail, Event, Input, Interval, stamp};
use chrono::{
    DateTime, Datelike, Days, Duration, FixedOffset, NaiveDate, NaiveDateTime, Timelike, Utc,
};
use std::{
    collections::{BTreeMap, HashSet},
    marker::PhantomData,
    sync::Arc,
};

pub type Rows = BTreeMap<NaiveDate, Vec<Arc<Event>>>;

/// A named zone supplied by the host. A database with a direct wall-time
/// lookup can override choices. Return instants in chronological order.
pub trait Zone: Sized {
    fn named(name: &str) -> Option<Self>;
    fn offset(&self, instant: DateTime<Utc>) -> FixedOffset;

    fn wall(&self, instant: DateTime<Utc>) -> NaiveDateTime {
        instant.with_timezone(&self.offset(instant)).naive_local()
    }

    /// Probe offsets on either side of a transition, then round-trip each
    /// candidate. A skipped minute has none, a repeated minute has two.
    fn choices(&self, wall: NaiveDateTime) -> Vec<DateTime<Utc>> {
        let instant = wall.and_utc();
        let mut choices: Vec<_> = [-1, 0, 1]
            .into_iter()
            .filter_map(|n| instant.checked_add_signed(Duration::days(n)))
            .filter_map(|sample| wall.checked_sub_offset(self.offset(sample)))
            .map(|utc| utc.and_utc())
            .filter(|t| self.wall(*t) == wall)
            .collect();
        choices.sort();
        choices.dedup();
        choices
    }

    /// Use the earliest representable minute on days with skipped or
    /// repeated midnight. A completely skipped civil date has no instant.
    fn first_instant(&self, day: NaiveDate) -> Option<DateTime<Utc>> {
        let midnight = day.and_hms_opt(0, 0, 0)?;
        (0..1440).find_map(|m| {
            self.choices(midnight + Duration::minutes(m))
                .into_iter()
                .min()
        })
    }
}

/// A host that only needs UTC does not need a time zone database.
impl Zone for Utc {
    fn named(name: &str) -> Option<Self> {
        matches!(name, "UTC" | "Etc/UTC" | "GMT").then_some(Utc)
    }

    fn offset(&self, _: DateTime<Utc>) -> FixedOffset {
        FixedOffset::east_opt(0).unwrap()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Range {
    pub start: NaiveDate,
    pub end: NaiveDate,
}

impl Range {
    pub fn month(day: NaiveDate) -> Self {
        let first = day.with_day(1).unwrap();
        let start = first
            .checked_sub_days(Days::new(first.weekday().num_days_from_monday().into()))
            .unwrap_or(first);
        Self {
            start,
            end: start
                .checked_add_days(Days::new(42))
                .unwrap_or(NaiveDate::MAX),
        }
    }

    fn valid(&self) -> bool {
        self.start < self.end
            && self.end - self.start <= Duration::days(62)
            && self.start.year() >= 0
            && self.end.year() <= 9999
    }

    pub fn bounds(&self, zone: &impl Zone) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
        if !self.valid() {
            return None;
        }
        let start = zone.first_instant(self.start)?;
        let end = zone.first_instant(self.end)?;
        (start < end && stamp(start).len() == 24 && stamp(end).len() == 24).then_some((start, end))
    }

    /// Each row is an occurrence, even if a series reuses its event ID.
    pub fn rows(&self, zone: &impl Zone, events: Vec<Event>) -> Rows {
        if !self.valid() {
            return Rows::new();
        }
        let mut rows = Rows::new();
        let mut seen = HashSet::new();
        for event in events {
            if !event.valid()
                || !seen.insert((
                    event.provider_id.clone(),
                    event.calendar_id.clone(),
                    event.id.clone(),
                    event.start,
                ))
            {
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
                        zone.wall(event.start).date(),
                        zone.wall(last).date() + Days::new(1),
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
                (
                    !a.all_day,
                    a.start,
                    a.end,
                    &a.title,
                    &a.provider_id,
                    &a.calendar_id,
                    &a.id,
                )
                    .cmp(&(
                        !b.all_day,
                        b.start,
                        b.end,
                        &b.title,
                        &b.provider_id,
                        &b.calendar_id,
                        &b.id,
                    ))
            });
        }
        rows
    }
}

pub const TITLE: usize = 0;
pub const START: usize = 1;
pub const START_TIME: usize = 2;
pub const END: usize = 3;
pub const END_TIME: usize = 4;
pub const FIELDS: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct Draft<Z> {
    zones: PhantomData<fn() -> Z>,
    pub fields: [String; FIELDS],
    pub all_day: bool,
    pub calendar_id: String,
    pub zone: String,
    chosen: [Option<DateTime<Utc>>; 2],
    original: [Option<DateTime<Utc>>; 2],
    duration: Duration,
    end_follows_start: bool,
    span: Duration,
}

fn day(value: &str) -> Option<NaiveDate> {
    let d = value.parse::<NaiveDate>().ok()?;
    (value.len() == 10 && d.year() >= 100 && d.to_string() == value).then_some(d)
}

fn valid_duration(d: Duration) -> bool {
    d > Duration::zero() && d <= Duration::days(366)
}

impl<Z: Zone> Draft<Z> {
    /// Start at the next half hour today, otherwise at 09:00 on the given
    /// date. Round an instant so a repeated local hour stays unambiguous.
    pub fn new(
        date: NaiveDate,
        calendar_id: String,
        now: DateTime<Utc>,
        zone: String,
    ) -> Result<Self, &'static str> {
        if !crate::model::valid_zone_name(&zone) {
            return Err("This time zone is unavailable.");
        }
        let rules = Z::named(&zone).ok_or("This time zone is unavailable.")?;
        if !(100..=9999).contains(&date.year()) || !(0..=9999).contains(&now.year()) {
            return Err("This date is outside the supported range.");
        }
        let local = rules.wall(now);
        let duration = Duration::minutes(30);
        let (start, end, chosen) = if date == local.date() {
            let start = now + Duration::minutes(30 - i64::from(local.minute() % 30))
                - Duration::seconds(local.second().into())
                - Duration::nanoseconds(local.nanosecond().into());
            let end = start + duration;
            (rules.wall(start), rules.wall(end), [Some(start), Some(end)])
        } else {
            let start = date.and_hms_opt(9, 0, 0).unwrap();
            (start, start + duration, [None, None])
        };
        Ok(Self {
            zones: PhantomData,
            fields: [
                String::new(),
                start.date().to_string(),
                start.format("%H:%M").to_string(),
                end.date().to_string(),
                end.format("%H:%M").to_string(),
            ],
            all_day: false,
            calendar_id,
            zone,
            chosen,
            original: chosen,
            duration,
            end_follows_start: false,
            span: Duration::zero(),
        })
    }

    pub fn for_event(detail: &Detail, remembered: Option<&Interval>) -> Option<Self> {
        if !detail.valid() {
            return None;
        }
        let event = &detail.event;
        let interval = detail.interval.as_ref()?;
        let timed = if interval.all_day {
            remembered.filter(|i| !i.all_day && i.valid())
        } else {
            Some(interval)
        };
        let name = timed
            .and_then(|i| i.time_zone.as_ref())
            .unwrap_or(&detail.display_time_zone);
        let zone = Z::named(name)?;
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
            zones: PhantomData,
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
        if edge >= 2 {
            return None;
        }
        let date = day(&self.fields[START + edge * 2])?;
        let text = &self.fields[START_TIME + edge * 2];
        let time = chrono::NaiveTime::parse_from_str(text, "%H:%M").ok()?;
        (time.format("%H:%M").to_string() == *text).then_some(date.and_time(time))
    }

    /// Compare user choices independently of internal typing and duration
    /// history. A repeated minute can have two different selected instants.
    pub fn changed_since(&self, original: &Self) -> bool {
        self.fields != original.fields
            || self.all_day != original.all_day
            || self.calendar_id != original.calendar_id
            || self.zone != original.zone
            || self.chosen != original.chosen
    }

    pub fn valid_endpoint(&self, edge: usize) -> bool {
        if edge >= 2 {
            return false;
        }
        if self.all_day {
            day(&self.fields[START + edge * 2]).is_some()
        } else {
            self.wall(edge).is_some()
        }
    }

    pub fn offset_label(&self, instant: DateTime<Utc>) -> String {
        let Some(zone) = Z::named(&self.zone) else {
            return format!("{} UTC", instant.format("%H:%M"));
        };
        let offset = zone.offset(instant).local_minus_utc() / 60;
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
            .zip(Z::named(&self.zone))
            .map_or_else(Vec::new, |(wall, zone)| zone.choices(wall))
    }

    pub fn selected(&self, edge: usize, occurrence: DateTime<Utc>) -> bool {
        if edge >= 2 {
            return false;
        }
        self.chosen[edge]
            .is_some_and(|exact| exact >= occurrence && exact - occurrence < Duration::minutes(1))
    }

    fn instant(&self, edge: usize) -> Result<DateTime<Utc>, &'static str> {
        let wall = self
            .wall(edge)
            .ok_or("Enter a date as DD-MM-YYYY and time as HH:MM.")?;
        let zone = Z::named(&self.zone).ok_or("This time zone is unavailable.")?;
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
        if field >= FIELDS || self.fields[field] == value {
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
            let Some(zone) = Z::named(&self.zone) else {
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
        if edge >= 2 {
            return Err("Choose an event start or end.");
        }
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
            let zone = Z::named(&self.zone).ok_or("This time zone is unavailable.")?;
            let wall = zone.wall(instant);
            if !(100..=9999).contains(&wall.year()) {
                return Err("This date is outside the supported range.");
            }
            self.fields[field] = wall.date().to_string();
            self.fields[field + 1] = wall.format("%H:%M").to_string();
            self.chosen[edge] = Some(instant);
            self.adjust(edge == 0);
        }
        Ok(())
    }

    pub fn choose(&mut self, edge: usize, instant: DateTime<Utc>) {
        if self.selected(edge, instant) || !self.choices(edge).contains(&instant) {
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
            if moved_start && let Some(zone) = Z::named(&self.zone) {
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
        if !crate::model::id(&self.calendar_id) {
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
        if !interval.valid() {
            return Err("Check the event dates and time zone.");
        }
        Ok(Input {
            calendar_id: self.calendar_id.clone(),
            title: title.into(),
            interval,
        })
    }
}
