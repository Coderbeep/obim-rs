//! Storage and locale boundary. Implement these operations on the worker.
use crate::{Item, Status, ranking, tasks};
use std::{cmp::Ordering, io, path::Path};

/// Equality must include everything that can change the bytes, including
/// replacement at the same path. This can be a database revision or a
/// host-specific file stamp. It is never used as permission to open a file.
pub trait NoteVersion: Copy + Eq {
    fn size(&self) -> u64;
}

/// A single authorized workspace. Paths are relative to its root.
///
/// Retire a catalog on changes to the workspace. Return false from
/// [Source::is_current] if the root is no longer authorized. Implementations
/// must reject unsafe paths on each read and bound reads before allocation.
pub trait Source {
    type Version: NoteVersion;

    /// A stable pair of opaque host identifiers for this workspace.
    fn root_identity(&self) -> (u64, u64);
    fn is_current(&self) -> bool;

    /// Used when checking the original parent of a live draft.
    fn directory_identity(&self, directory: &Path) -> Option<(u64, u64)>;
    fn file_id(&self, path: &Path) -> Option<u64>;

    /// Stop at the first false callback. Report partial walks as errors.
    /// A missing version makes a note eligible for exact reads only.
    fn walk_for_search(
        &self,
        visit: impl FnMut(Item, Option<Self::Version>) -> bool,
    ) -> io::Result<()>;

    /// Hosts with cheap directory listings can skip per-note metadata here.
    fn walk_names(&self, mut visit: impl FnMut(Item) -> bool) -> io::Result<()> {
        self.walk_for_search(|item, _| visit(item))
    }

    /// Return complete UTF-8 text up to [crate::MAX_NOTE] bytes. If supplied,
    /// verify the expected file identity on the opened document.
    fn read_note(&self, path: &Path, expected: Option<u64>) -> Option<String>;

    /// Read and recheck this exact version before returning its text.
    /// For an oversized version return only a bounded header preview or None.
    fn read_version(&self, path: &Path, version: Self::Version) -> Option<String>;

    /// Hosts can read just the bounded task header for filename results.
    fn saved_status(&self, path: &Path) -> Status {
        self.read_note(path, None)
            .map_or(Status::Plain, |text| tasks::source_status(path, &text))
    }

    fn filename_lowercase(&self, text: &str) -> String {
        text.to_lowercase()
    }

    fn compare_paths(&self, a: &Path, b: &Path) -> Ordering {
        ranking::compare_paths(a, b)
    }
}
