//! Take snapshots from the current tabs. Keep editor entities on the Mac.
use super::{AppView, draft};
use gpui::App;
use obim_search::{NoteKey, ReferenceTarget, Sources};
use std::{path::Path, sync::Arc};

// A pathless PDF citation belongs to its live draft, even if a real
// Untitled.md exists. Backlinks only navigate to saved workspace notes.
fn reference_notes<'a>(
    app: &'a AppView,
    target: Option<&'a Arc<Path>>,
) -> impl Iterator<Item = (NoteKey, gpui::EntityId)> + 'a {
    let root = app.explorer.root();
    app.document_tabs().filter_map(move |id| {
        let file = app.tab_file(id);
        let root = root?;
        let key = if target.is_none() && file.draft_in(app.explorer.folder.as_deref()) {
            NoteKey::Draft(file.id)
        } else {
            let path = AppView::note_key(file, root)?;
            if Some(&path) == target {
                return None;
            }
            NoteKey::File(path)
        };
        Some((key, id))
    })
}

pub(in crate::standalone) struct ReferenceVersion(obim_search::ReferenceVersion);

impl ReferenceVersion {
    pub fn current(&self, app: &AppView, cx: &App) -> bool {
        let target = self.0.target().note();
        if !self.same_catalog() || target.is_some() && target != app.explorer.current.as_ref() {
            return false;
        }
        let current = reference_notes(app, target)
            .map(|(path, id)| (path, draft::from_tab(app, id, cx).version()))
            .collect();
        self.0.matches(&current)
    }

    pub fn published(&mut self, complete: bool) {
        self.0.published(complete);
    }

    pub fn same_catalog(&self) -> bool {
        self.0.same_catalog()
    }

    pub(super) fn begin<T>(
        app: &AppView,
        target: ReferenceTarget,
        previous: Option<(&Self, &Arc<[T]>)>,
        cx: &App,
    ) -> (Self, Sources<T>) {
        let drafts = reference_notes(app, target.note())
            .map(|(path, id)| (path, draft::from_tab(app, id, cx)))
            .collect();
        let (version, sources) = obim_search::ReferenceVersion::begin(
            app.explorer.library.generation(),
            target,
            drafts,
            previous.map(|(old, rows)| (&old.0, rows)),
        );
        (Self(version), sources)
    }
}
