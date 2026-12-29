//! Project canonical task headers into the status used by search results.
use obim_core::Snapshot;
use obim_tasks::note::{self as task_note, Status as TaskStatus};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Plain,
    Open,
    Done,
    Cancelled,
}

// A template can contain a complete task header. Its generated notes are
// managed tasks, but a content match in the template must remain a plain hit.
pub fn source_status(path: &Path, text: &str) -> Status {
    if obim_core::file_type::is_template(path) {
        Status::Plain
    } else {
        status(text)
    }
}

pub fn status(text: &str) -> Status {
    if text.len() > task_note::MAX_BYTES || !task_note::possible_header(text.as_bytes()) {
        return Status::Plain;
    }
    explorer_status(task_note::status(text))
}

fn explorer_status(status: Option<TaskStatus>) -> Status {
    match status {
        Some(TaskStatus::Open) => Status::Open,
        Some(TaskStatus::Done) => Status::Done,
        Some(TaskStatus::Cancelled) => Status::Cancelled,
        None => Status::Plain,
    }
}

pub fn live(note: &Snapshot) -> Status {
    explorer_status(task_note::snapshot_status(note))
}
