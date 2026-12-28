//! An occurrence ID changes when a timed event becomes all-day. Persist its
//! previous time by account and item and only reuse it for matching days.
use super::{explorer::Store, storage_key};
use chrono::NaiveDate;
use obim_calendar::{Detail, Input, Interval};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Backup {
    calendar_id: String,
    start: NaiveDate,
    exclusive: NaiveDate,
    interval: Interval,
}

fn name(detail: &Detail) -> String {
    let source = &detail.source_id;
    let item = &detail.item_id;
    let key = Sha256::digest(format!("{source:?}/{item:?}"));
    format!(
        "{}-time-{key:x}.json",
        storage_key(&detail.event.provider_id)
    )
}

pub(super) fn previous(store: &Store, detail: &Detail) -> Option<Interval> {
    let event = &detail.event;
    if !detail.can_edit() || !event.all_day {
        return None;
    }
    let record = store.load::<Option<Backup>>(&name(detail))?;
    (record.calendar_id == event.calendar_id
        && Some(record.start) == event.start_day
        && Some(record.exclusive) == event.end_day_exclusive
        && !record.interval.all_day
        && record.interval.valid())
    .then_some(record.interval)
}

pub(super) struct History {
    name: String,
    old: Option<Backup>,
    next: Option<Backup>,
}

impl History {
    pub fn prepare(
        store: &Store,
        detail: &Detail,
        change: Option<&Input>,
    ) -> io::Result<Option<Self>> {
        let name = name(detail);
        let old = store.load::<Option<Backup>>(&name);
        let timed = detail
            .interval
            .clone()
            .filter(|i| !i.all_day)
            .or_else(|| previous(store, detail));
        let next = change
            .filter(|input| input.interval.all_day)
            .and_then(|input| {
                Some(Backup {
                    calendar_id: input.calendar_id.clone(),
                    start: input.interval.start_day?,
                    exclusive: input.interval.end_day_exclusive?,
                    interval: timed?,
                })
            });
        if next.is_none() && old.is_none() {
            return Ok(None);
        }
        if next.is_some() {
            store.save(&name, &next)?;
        }
        Ok(Some(Self { name, old, next }))
    }

    pub fn finish(self, store: &Store, saved: bool) -> io::Result<()> {
        if saved && self.next.is_none() {
            store.save(&self.name, &self.next)?;
        }
        if !saved && self.next.is_some() {
            store.save(&self.name, &self.old)?;
        }
        Ok(())
    }
}
