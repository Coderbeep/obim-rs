//! Unsaved changes can turn a plain note into a task or remove it from
//! the board. Only the host knows which drafts belong to this workspace.
use super::{Key, MAX_BYTES, Status, TaskNote, fence, parse, possible_header, status};
use obim_core::Snapshot;
use std::{collections::HashSet, sync::Arc, time::SystemTime};

/// Read just the header of a live editor snapshot. Callers with a path
/// should also exclude templates before displaying a task badge.
pub fn snapshot_status(note: &Snapshot) -> Option<Status> {
    let text = note.text();
    let mut chunks = text.chunks().peekable();
    if note.len_bytes() > MAX_BYTES
        || !chunks
            .peek()
            .is_some_and(|chunk| possible_header(chunk.as_bytes()))
    {
        return None;
    }
    // Scan the rope without flattening the body or an unterminated header.
    // The board splits only at LF, unlike Rope::lines, which also splits at CR.
    let mut start = 0;
    let mut end = 0;
    for part in chunks.flat_map(|chunk| chunk.split_inclusive('\n')) {
        end += part.len();
        if !part.ends_with('\n') && end != note.len_bytes() {
            continue;
        }
        let fence = if part.len() == end - start {
            fence(part.chars(), start == 0)
        } else {
            fence(text.byte_slice(start..end).chars(), start == 0)
        };
        if start == 0 && !fence {
            return None;
        }
        if start > 0 && fence {
            return status(&text.byte_slice(..end).to_string());
        }
        start = end;
    }
    None
}

/// Overlay unsaved editor snapshots on the last indexed notes. Each tuple
/// supplies a workspace-relative path, current snapshot and edit time.
/// The last draft wins, even if it is no longer a task. Keep untouched
/// notes in index order and share their existing parsed data.
pub fn with_drafts(
    indexed: &[Arc<TaskNote>],
    drafts: impl IntoIterator<Item = (Key, Snapshot, SystemTime)>,
) -> Vec<Arc<TaskNote>> {
    let drafts: Vec<_> = drafts.into_iter().collect();
    if drafts.is_empty() {
        return indexed.to_vec();
    }
    let mut seen = HashSet::with_capacity(drafts.len());
    let mut notes = Vec::with_capacity(indexed.len() + drafts.len());
    for (path, snapshot, modified) in drafts.into_iter().rev() {
        if seen.insert(path.clone())
            && snapshot.len_bytes() <= MAX_BYTES
            && let Some(task) = parse(path, &snapshot.text().to_string(), modified)
        {
            notes.push(Arc::new(task));
        }
    }
    notes.extend(
        indexed
            .iter()
            .filter(|task| !seen.contains(&task.path))
            .cloned(),
    );
    notes
}
