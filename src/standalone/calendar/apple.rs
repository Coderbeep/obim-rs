//! Translate between the portable calendar contract and the signed helper.
//! EventKit owns authorization, exact-target checks and commit verification.
use super::{
    bridge::Transport,
    protocol::{Reference, Reply, Request},
    time::editable_zone,
};
use obim_calendar::{
    Access, Capabilities, Catalog, Detail, Event, Failure, Input, Interval, Notify, Page, Patch,
    Provider, Query, Subscription, Zone, stamp,
};
use std::sync::Arc;

pub(super) const ID: &str = "apple-calendar";

pub(super) struct Apple(pub Arc<dyn Transport>);

impl Apple {
    fn perform(&self, request: Request) -> Result<Reply, Failure> {
        self.0.perform(&request)?.checked(&request)
    }

    fn save(&self, request: Request) -> Result<Event, Failure> {
        self.perform(request)?.event.ok_or_else(|| {
            Failure::uncertain(
                "The save was not confirmed. Check Apple Calendar before trying again.",
            )
        })
    }
}

impl Provider for Apple {
    fn id(&self) -> &str {
        ID
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            details: true,
            create: true,
            update: true,
            delete: true,
            watch: true,
        }
    }

    fn connect(&self) -> Result<Access, Failure> {
        Ok(self.perform(Request::Connect)?.status.unwrap_or_default())
    }

    fn catalog(&self) -> Result<Catalog, Failure> {
        let reply = self.perform(Request::Calendars)?;
        Ok(Catalog {
            status: reply.status.unwrap_or_default(),
            calendars: reply.calendars.unwrap_or_default(),
            default_calendar_id: reply.default_calendar_id,
        })
    }

    fn events(&self, query: &Query, cursor: Option<&str>) -> Result<Page, Failure> {
        if cursor.is_some() {
            return Err(Failure::before("Unexpected page for Apple Calendar."));
        }
        let reply = self.perform(Request::Events {
            start: stamp(query.start),
            end: stamp(query.end),
            calendar_ids: query.calendar_ids.clone(),
        })?;
        Ok(Page {
            status: reply.status.unwrap_or_default(),
            events: reply.events.unwrap_or_default(),
            next: None,
        })
    }

    fn detail(&self, event: &Event) -> Result<Detail, Failure> {
        if event.provider_id != ID {
            return Err(Failure::before("This event belongs to another connection."));
        }
        self.perform(Request::Detail {
            id: event.id.clone(),
            start: stamp(event.start),
        })?
        .detail
        .ok_or_else(|| Failure::before("Missing event details."))?
        .into_detail()
    }

    fn verify_interval(&self, interval: &Interval) -> Result<(), Failure> {
        if interval.all_day {
            return Ok(());
        }
        let name = interval.time_zone.as_deref().unwrap_or_default();
        let zone =
            editable_zone(name).ok_or_else(|| Failure::before("This time zone is unavailable."))?;
        // Cross-check each selected local minute against Foundation. A title
        // change must never round seconds off an existing occurrence.
        for value in [&interval.start, &interval.end] {
            let instant = value
                .as_deref()
                .ok_or_else(|| Failure::before("Missing event time."))?;
            let wall = zone.wall(instant.parse().map_err(Failure::before)?);
            let result = self.perform(Request::ResolveWallTime {
                day: wall.date().to_string(),
                time: wall.format("%H:%M").to_string(),
                time_zone: name.to_owned(),
            })?;
            if !result
                .times
                .is_some_and(|times| times.iter().any(|time| time.get(..16) == instant.get(..16)))
            {
                return Err(Failure::before(
                    "This time is unavailable in the event’s time zone. Review the start and end.",
                ));
            }
        }
        Ok(())
    }

    fn create(&self, input: &Input, _attempt: &str) -> Result<Event, Failure> {
        // EventKit has no idempotency key. The host retains its durable claim.
        self.save(Request::Create {
            input: input.clone(),
        })
    }

    fn update(&self, original: &Detail, patch: &Patch) -> Result<Event, Failure> {
        let (reference, expected_revision) = Reference::from_detail(original)?;
        self.save(Request::Update {
            reference,
            expected_revision,
            patch: patch.clone(),
        })
    }

    fn delete(&self, original: &Detail) -> Result<(), Failure> {
        let (reference, expected_revision) = Reference::from_detail(original)?;
        self.perform(Request::Delete {
            reference,
            expected_revision,
        })?;
        Ok(())
    }

    fn watch(&self, notify: Notify) -> Result<Subscription, Failure> {
        self.0.watch(notify).map_err(Failure::before)
    }
}
