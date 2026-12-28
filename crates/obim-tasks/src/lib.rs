//! Portable rules for tasks stored as Markdown notes and a JSON board layout.
//! The caller supplies file contents, modification times and the local date.
//! Changes return new source for the host to verify and save.
//!
//! This host creates a task, finds it on a given day and completes it.
//! It needs no local clock, file access or system calendar.
//! ```
//! use obim_tasks::{
//!     board::{Layout, Projection},
//!     note::{self, Change, Fields, Status},
//! };
//! use std::{path::Path, sync::Arc, time::UNIX_EPOCH};
//!
//! let today = note::date("2028-02-29").unwrap();
//! let mut fields = Fields::new("Studio");
//! fields.title = "Review sketch".into();
//! fields.due = Some(today);
//! let source = note::create(&fields, "- [ ] Check proportions\n", today)?;
//! let task = note::parse(Path::new("Review.md").into(), &source, UNIX_EPOCH).unwrap();
//! let board = Projection::workspace(vec![Arc::new(task)], &Layout::default());
//! let due = board.due_on(today);
//! let done = Change::Status(Status::Done).apply(due[0], &source, today)?;
//! assert_eq!(note::status(&done), Some(Status::Done));
//! assert!(done.ends_with("- [ ] Check proportions\n"));
//! # Ok::<(), std::io::Error>(())
//! ```
#![forbid(unsafe_code)]

pub mod board;
pub mod note;
pub mod undo;
