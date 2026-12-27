//! A buffer can outlive the directory it came from. A relative name and a
//! revision alone cannot distinguish that buffer from a reopened document.
use super::AppView;
use crate::standalone::explorer::Folder;
use gpui::{App, EntityId};
use obim_native_editor::{Revision, Snapshot};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Version {
    document: uuid::Uuid,
    revision: Revision,
    parent: Option<(u64, u64)>,
}

pub(super) struct Draft {
    pub snapshot: Snapshot,
    pub version: Version,
}

impl Draft {
    pub fn from_tab(app: &AppView, id: EntityId, cx: &App) -> Self {
        let file = app.tab_file(id);
        let snapshot = app.tab_editor(id).read(cx).input.session.snapshot();
        let version = Version {
            document: file.id,
            revision: snapshot.revision,
            parent: file.parent_id,
        };
        Self { snapshot, version }
    }

    /// Worker only. Suppress stale overlays without reading through to a
    /// different file or discarding the user's unavailable draft.
    pub fn verified(&self, folder: &Folder, path: &Path) -> Option<&Snapshot> {
        (folder.directory_identity(path.parent()?).ok()? == self.version.parent?)
            .then_some(&self.snapshot)
    }

    #[cfg(test)]
    pub fn fixture(snapshot: Snapshot, folder: &Folder) -> Self {
        let version = Version {
            document: uuid::Uuid::new_v4(),
            revision: snapshot.revision,
            parent: Some(folder.directory_identity(Path::new("")).unwrap()),
        };
        Self { snapshot, version }
    }
}
