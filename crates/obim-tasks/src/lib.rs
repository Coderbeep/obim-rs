//! Portable rules for tasks stored as Markdown notes and a JSON board layout.
//! The caller supplies file contents, modification times and the local date.
//! Changes return new source for the host to verify and save.
#![forbid(unsafe_code)]

pub mod board;
pub mod note;
pub mod undo;
