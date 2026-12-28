//! Calendar events, civil time and scheduling independent of UI and storage.
//! Hosts supply a connection, time zone rules and an explicit current instant.
//!
//! A read-only connection can begin with just a catalog and a range query.
//! In this example a single event spans midnight in UTC.
//!
//! ```
//! use chrono::Utc;
//! use obim_calendar::{Access, Calendar, Catalog, Event, Failure, Page, Provider,
//!     Query, Range, Read, read};
//!
//! struct Feed;
//!
//! impl Provider for Feed {
//!     fn id(&self) -> &str { "observatory-feed" }
//!
//!     fn catalog(&self) -> Result<Catalog, Failure> {
//!         Ok(Catalog {
//!             status: Access::Authorized,
//!             calendars: vec![Calendar {
//!                 id: "sky".into(), title: "Night sky".into(),
//!                 source_id: "club".into(), source_title: "Astronomy club".into(),
//!                 read_only: true, color: "#395D91".into(),
//!             }],
//!             default_calendar_id: None,
//!         })
//!     }
//!
//!     fn events(&self, query: &Query, cursor: Option<&str>) -> Result<Page, Failure> {
//!         assert!(cursor.is_none());
//!         let event = Event {
//!             provider_id: self.id().into(), id: "eclipse".into(),
//!             calendar_id: "sky".into(), calendar_name: "Night sky".into(),
//!             title: "Telescope session".into(), location: "Dome".into(),
//!             start: "2028-02-29T23:30:00Z".parse().unwrap(),
//!             end: "2028-03-01T00:15:00Z".parse().unwrap(),
//!             all_day: false, start_day: None, end_day_exclusive: None,
//!             read_only: true, color: "#395D91".into(),
//!         };
//!         let overlaps = event.start < query.end && event.end > query.start;
//!         let events = overlaps.then_some(event).into_iter().collect();
//!         Ok(Page {status: Access::Authorized, events, next: None})
//!     }
//! }
//!
//! let day = "2028-02-29".parse().unwrap();
//! let request = Read {range: Some(Range::month(day)), ..Read::default()};
//! let agenda = read(&Feed, request, &Utc, || true).unwrap();
//! assert_eq!(agenda.rows.len(), 2);
//! assert_eq!(agenda.rows[&day][0].title, "Telescope session");
//! assert!(!agenda.capabilities.writable());
//! ```
#![forbid(unsafe_code)]

mod model;
mod provider;
mod read;
pub mod time;
mod write;

pub use model::{
    Access, Calendar, Detail, Event, Failure, Input, Interval, Patch, Preferences, Version, stamp,
};
pub use provider::{Capabilities, Catalog, Notify, Page, Provider, Query, Subscription};
pub use read::{Read, Snapshot, read};
pub use time::{Draft, Range, Rows, Zone};
pub use write::{Action, CreateJournal, WritePlan};
