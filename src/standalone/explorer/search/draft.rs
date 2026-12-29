//! Take one immutable editor snapshot per request on the UI thread.
use super::AppView;
use gpui::{App, EntityId};
use obim_search::Draft;

pub(super) fn from_tab(app: &AppView, id: EntityId, cx: &App) -> Draft {
    let file = app.tab_file(id);
    let snapshot = app.tab_editor(id).read(cx).input.session.snapshot();
    Draft::new(file.id, snapshot, file.parent_id)
}

#[cfg(all(test, feature = "markdown-check"))]
pub(super) fn fixture(
    snapshot: obim_core::Snapshot,
    folder: &crate::standalone::explorer::Folder,
) -> Draft {
    Draft::new(
        uuid::Uuid::new_v4(),
        snapshot,
        Some(folder.directory_identity(std::path::Path::new("")).unwrap()),
    )
}
