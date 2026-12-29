//! A buffer can outlive the directory it came from. A relative name and a
//! revision alone cannot distinguish that buffer from a reopened document.
use crate::Source;
use obim_core::{Revision, Snapshot};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Version {
    document: uuid::Uuid,
    revision: Revision,
    parent: Option<(u64, u64)>,
}

pub struct Draft {
    snapshot: Snapshot,
    version: Version,
}

impl Draft {
    pub fn new(document: uuid::Uuid, snapshot: Snapshot, parent: Option<(u64, u64)>) -> Self {
        let version = Version {
            document,
            revision: snapshot.revision,
            parent,
        };
        Self { snapshot, version }
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// Never fall back to a different file when a draft loses its parent.
    pub fn verified(&self, folder: &impl Source, path: &Path) -> Option<&Snapshot> {
        (folder.directory_identity(path.parent()?)? == self.version.parent?)
            .then_some(&self.snapshot)
    }
}
