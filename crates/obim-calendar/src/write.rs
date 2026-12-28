//! Plan one user action from the original occurrence and a current catalog.
//! No operation silently retries. Only a verified response counts as saved.
use crate::{
    Capabilities, Detail, Draft, Event, Failure, Input, Interval, Patch, Preferences, Provider,
    Snapshot, Zone, model::id, time::TITLE,
};

/// A host must durably reserve a create attempt before dispatch. Reject
/// duplicate claims, including unresolved matching inputs after a restart.
/// An uncertain result deliberately leaves the claim pending for review.
pub trait CreateJournal {
    fn claim(&mut self, provider_id: &str, input: &Input) -> Result<String, Failure>;
    fn confirm(&mut self, event: &Event) -> Result<(), Failure>;
    fn reject(&mut self) -> Result<(), Failure>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Save,
    Delete,
}

enum Change {
    Create(Input),
    Update {
        original: Box<Detail>,
        patch: Patch,
        expected: Input,
    },
    Delete(Box<Detail>),
}

/// A single-use plan. The provider must also enforce current permission
/// and the locator and revision atomically at the write boundary.
pub struct WritePlan {
    provider_id: String,
    change: Change,
}

fn unavailable() -> Failure {
    Failure::before("Calendar editing is unavailable. Reopen the event or check its calendar.")
}

impl Snapshot {
    /// Resolve the destination against the latest visible, writable calendars.
    /// Moving an event to a different account is never implicit.
    pub fn plan<Z: Zone>(
        &self,
        prefs: &Preferences,
        draft: &Draft<Z>,
        detail: Option<&Detail>,
        action: Action,
    ) -> Result<WritePlan, Failure> {
        let source = detail.map(|d| d.source_id.as_str());
        let writable = |calendar: &str| self.writable(prefs, source).any(|c| c.id == calendar);
        if !id(&self.provider_id) {
            return Err(unavailable());
        }
        if let Some(detail) = detail
            && (!self.capabilities.details
                || !detail.can_edit()
                || detail.event.provider_id != self.provider_id
                || !writable(&detail.event.calendar_id))
        {
            return Err(unavailable());
        }
        let change = match (action, detail) {
            (Action::Delete, Some(detail)) if self.capabilities.delete => {
                Change::Delete(Box::new(detail.clone()))
            }
            (Action::Delete, _) => return Err(unavailable()),
            (Action::Save, _) if draft.calendar_id.is_empty() => {
                return Err(Failure::before(
                    "Choose a visible, writable calendar for this event.",
                ));
            }
            (Action::Save, _) if !writable(&draft.calendar_id) => return Err(unavailable()),
            (Action::Save, None) if self.capabilities.create => {
                Change::Create(draft.input().map_err(Failure::before)?)
            }
            (Action::Save, Some(detail)) if self.capabilities.update => {
                let mut expected = draft.input().map_err(Failure::before)?;
                let event = &detail.event;
                if draft.fields[TITLE] == event.title {
                    expected.title.clone_from(&event.title);
                }
                let patch = Patch {
                    title: (expected.title != event.title).then(|| expected.title.clone()),
                    calendar_id: (expected.calendar_id != event.calendar_id)
                        .then(|| expected.calendar_id.clone()),
                    interval: (Some(&expected.interval) != detail.interval.as_ref())
                        .then(|| expected.interval.clone()),
                };
                if patch.title.is_none() && patch.calendar_id.is_none() && patch.interval.is_none()
                {
                    return Err(Failure::before("There are no changes to save."));
                }
                Change::Update {
                    original: Box::new(detail.clone()),
                    patch,
                    expected,
                }
            }
            _ => return Err(unavailable()),
        };
        Ok(WritePlan {
            provider_id: self.provider_id.clone(),
            change,
        })
    }
}

impl WritePlan {
    /// For an existing event, preserve timed history only when the update
    /// leaves an all-day event. A deletion has no resulting input.
    pub fn updated_input(&self) -> Option<&Input> {
        match &self.change {
            Change::Update { expected, .. } => Some(expected),
            _ => None,
        }
    }

    fn supported(&self, caps: Capabilities) -> bool {
        match self.change {
            Change::Create(_) => caps.create,
            Change::Update { .. } => caps.details && caps.update,
            Change::Delete(_) => caps.details && caps.delete,
        }
    }

    fn changed_interval(&self) -> Option<&Interval> {
        match &self.change {
            Change::Create(input) => Some(&input.interval),
            Change::Update { patch, .. } => patch.interval.as_ref(),
            Change::Delete(_) => None,
        }
    }

    /// Run off the UI thread. Recheck the host's document or account owner
    /// after preflight and before any external write. A journal is required
    /// only for creation. A provider can legitimately change an occurrence
    /// ID on a move, so verify all returned event fields that were saved.
    pub fn execute(
        self,
        provider: &dyn Provider,
        revalidate: impl Fn() -> Result<(), Failure>,
        journal: Option<&mut dyn CreateJournal>,
    ) -> Result<(), Failure> {
        let check = || {
            if self.provider_id != provider.id() || !self.supported(provider.capabilities()) {
                return Err(unavailable());
            }
            revalidate()
        };
        check()?;
        if let Some(interval) = self.changed_interval() {
            provider
                .verify_interval(interval)
                .map_err(|error| Failure::before(error.message))?;
            check()?;
        }
        let verify = |event: &Event, expected: &Input| {
            if provider.id() != self.provider_id
                || event.provider_id != self.provider_id
                || !event.valid()
                || event.title != expected.title
                || event.calendar_id != expected.calendar_id
                || !expected.interval.matches(event)
            {
                return Err(Failure::uncertain(
                    "The saved event could not be verified. Check your calendar before trying again.",
                ));
            }
            Ok(())
        };
        match &self.change {
            Change::Create(input) => {
                let journal = journal.ok_or_else(|| {
                    Failure::before("A local store is needed to verify new events.")
                })?;
                let attempt = journal.claim(&self.provider_id, input)?;
                if !id(&attempt) {
                    journal
                        .reject()
                        .map_err(|e| Failure::uncertain(e.message))?;
                    return Err(Failure::before("Invalid calendar creation attempt."));
                }
                let result = check().and_then(|_| provider.create(input, &attempt));
                match result {
                    Ok(event) => {
                        verify(&event, input)?;
                        journal
                            .confirm(&event)
                            .map_err(|e| Failure::uncertain(e.message))
                    }
                    Err(error) => {
                        if !error.uncertain {
                            journal
                                .reject()
                                .map_err(|e| Failure::uncertain(e.message))?;
                        }
                        Err(error)
                    }
                }
            }
            Change::Update {
                original,
                patch,
                expected,
            } => {
                let event = provider.update(original, patch)?;
                // A move or reschedule may change the occurrence ID. A title
                // edit alone must still acknowledge the original occurrence.
                if patch.calendar_id.is_none()
                    && patch.interval.is_none()
                    && !event.same_occurrence(&original.event)
                {
                    return Err(Failure::uncertain(
                        "The reply identified a different event. Check your calendar before trying again.",
                    ));
                }
                verify(&event, expected)
            }
            Change::Delete(original) => {
                provider.delete(original)?;
                if provider.id() != self.provider_id {
                    return Err(Failure::uncertain(
                        "The calendar connection changed during deletion. Check your calendar.",
                    ));
                }
                Ok(())
            }
        }
    }
}
