//! Calendar events, civil time and scheduling independent of UI and storage.
//! Hosts supply a connection, time zone rules and an explicit current instant.
#![forbid(unsafe_code)]

mod model;
pub mod time;

pub use model::{
    Access, Calendar, Detail, Event, Failure, Input, Interval, Patch, Preferences, Version, stamp,
};
pub use time::{Draft, Range, Rows, Zone};
