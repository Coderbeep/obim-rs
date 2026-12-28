//! A provider owns one stable connection and handles its own transport,
//! credentials and concurrency checks. Calls may block. Run them off the UI
//! thread. A passive operation must never initiate an authorization prompt.
use crate::{Access, Calendar, Detail, Event, Failure, Input, Interval, Patch};
use chrono::{DateTime, Utc};
use std::sync::Arc;

/// Default to an agenda feed. Opt in separately to every additional operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub details: bool,
    pub create: bool,
    pub update: bool,
    pub delete: bool,
    pub watch: bool,
}

impl Capabilities {
    pub fn writable(self) -> bool {
        self.create || (self.details && (self.update || self.delete))
    }
}

pub struct Catalog {
    pub status: Access,
    pub calendars: Vec<Calendar>,
    pub default_calendar_id: Option<String>,
}

/// The window is half open. Return every overlapping occurrence, including
/// those that began before the window. None selects all calendars.
#[derive(Clone, Debug)]
pub struct Query {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub calendar_ids: Option<Vec<String>>,
}

/// Repeat access status on every page, including empty responses. A change
/// during pagination invalidates the entire result.
pub struct Page {
    pub status: Access,
    pub events: Vec<Event>,
    pub next: Option<String>,
}

/// Notify the host to refresh. Never send event data through a subscription.
/// Dropping the returned subscription stops it.
pub type Notify = Arc<dyn Fn(Result<(), String>) + Send + Sync>;
pub type Subscription = Box<dyn Send>;

fn unsupported() -> Failure {
    Failure::before("This operation is unavailable on this calendar connection.")
}

pub trait Provider: Send + Sync {
    /// A locally assigned, non-secret connection ID. Keep it stable across
    /// restarts and distinct across accounts, even for the same service.
    fn id(&self) -> &str;

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    /// The only operation allowed to request authorization interactively.
    fn connect(&self) -> Result<Access, Failure> {
        Err(unsupported())
    }

    fn catalog(&self) -> Result<Catalog, Failure>;

    fn events(&self, query: &Query, cursor: Option<&str>) -> Result<Page, Failure>;

    fn detail(&self, _event: &Event) -> Result<Detail, Failure> {
        Err(unsupported())
    }

    /// Optional provider-side validation of a changed schedule before any
    /// mutation or durable create claim. This operation must be read-only.
    fn verify_interval(&self, _interval: &Interval) -> Result<(), Failure> {
        Ok(())
    }

    /// Use the same attempt as the durable journal for provider idempotency
    /// when supported. A lost acknowledgement must be reported as uncertain.
    fn create(&self, _input: &Input, _attempt: &str) -> Result<Event, Failure> {
        Err(unsupported())
    }

    /// Atomically enforce the locator and revision from the opened detail.
    /// Providers unable to enforce a precondition should disable edits.
    fn update(&self, _original: &Detail, _patch: &Patch) -> Result<Event, Failure> {
        Err(unsupported())
    }

    /// Confirm only after the exact version has been deleted.
    fn delete(&self, _original: &Detail) -> Result<(), Failure> {
        Err(unsupported())
    }

    fn watch(&self, _notify: Notify) -> Result<Subscription, Failure> {
        Err(unsupported())
    }
}
