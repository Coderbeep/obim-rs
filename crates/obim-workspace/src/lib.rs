//! Decisions about a collection of Obim documents. Hosts supply a snapshot of
//! the available paths and file contents. A match never grants access to a file.
//!
//! Plan a rename against the original directory listing. The host can preview
//! the result in a session before it publishes anything.
//! ```
//! use obim_core::Session;
//! use obim_workspace::{Changes, links::Index};
//! use std::path::Path;
//!
//! let mut files = Index::default();
//! assert!(files.insert(Path::new("Note.md").into()));
//! assert!(files.insert(Path::new("Old.md").into()));
//! let mut changes = Changes::default();
//! changes.record_move("Old.md".into(), "New.md".into());
//! let plan = files.plan_moves(&changes).unwrap();
//!
//! let mut note = Session::new("Note".into(), "See [[Old|the sketch]].");
//! let before = note.snapshot();
//! let edits = plan.markdown_edits(Path::new("Note.md"), &before.text().to_string());
//! note.apply_host_edits(before.revision, edits).unwrap();
//! assert_eq!(note.snapshot().text(), "See [[New|the sketch]].");
//! ```
#![forbid(unsafe_code)]

pub mod attachments;
pub mod bookmarks;
pub mod external;
mod item;
pub use item::{Item, NoteKey};
pub mod links;
pub mod paths;
pub use paths::{Changes, Kind, NewKind};
