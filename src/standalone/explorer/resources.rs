//! Resolve filenames for Markdown documents and incoming references against
//! the same complete Quick Open catalog.
use super::{AppView, Explorer, Kind};
use gpui::Context;
use obim_native_editor::surface::FolderResources;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(super) struct Resources {
    index: Option<Arc<dyn FolderResources>>,
    pending: Option<Arc<AtomicBool>>,
}

impl Drop for Resources {
    fn drop(&mut self) {
        if let Some(cancel) = &self.pending {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Explorer {
    pub(in crate::standalone) fn linked_note(&self, path: &Path) -> Option<Arc<Path>> {
        let relative = path.strip_prefix(self.root()?).ok()?;
        Kind::file(relative).opens().then(|| relative.into())
    }
}

impl AppView {
    /// Bind an untitled draft at its first Markdown edit. Carrying tabs
    /// into a different workspace must not retarget a relative reference or
    /// let a Files rename there modify a draft from the previous workspace.
    pub(in crate::standalone) fn bind_draft_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.explorer.folder.as_ref() else {
            return;
        };
        if self.file.draft_root.is_some() {
            return;
        }
        let root = Some((folder.device(), folder.inode()));
        self.file.draft_root = root;
        for slot in self
            .tabs
            .parked
            .values_mut()
            .filter(|d| d.file.id == self.file.id)
        {
            slot.file.draft_root = root;
        }
        self.bind_resources(cx);
    }

    /// Each visible note resolves links against its own source path. A
    /// background tab can become visible without taking keyboard focus.
    fn apply_resource_index(&self, cx: &mut Context<Self>) {
        let root = self.explorer.root();
        let notes: Vec<_> = self
            .workspace_notes()
            .map(|(path, id)| (path, self.tab_editor(id).downgrade()))
            .collect();
        for pane in &self.tabs.panes {
            let id = pane.active;
            let belongs = if id == self.editor.entity_id() {
                self.explorer.current.is_some()
            } else {
                root.is_some_and(|r| Self::note_key(self.tab_file(id), r).is_some())
            };
            let index = if belongs || self.tab_file(id).draft_in(self.explorer.folder.as_deref()) {
                self.explorer.resources.index.clone()
            } else {
                None
            };
            let extract = belongs
                && self.tab_file(id).path.as_deref().is_some_and(|p| {
                    !crate::standalone::knap::is_template(p)
                        && super::Kind::file(p) == super::Kind::Note
                });
            self.tab_editor(id).update(cx, |editor, cx| {
                editor.set_host_extracts_selection(extract);
                editor.set_folder_open_notes(if belongs { &notes } else { &[] });
                editor.set_folder_resources(index, cx);
            });
        }
    }

    pub(in crate::standalone) fn bind_resources(&mut self, cx: &mut Context<Self>) {
        self.apply_resource_index(cx);
        self.index_resources(false, cx);
    }

    pub(super) fn index_resources(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if refresh {
            self.explorer.resources = Resources::default();
        }
        let panel = &self.explorer;
        if panel.opening.is_some()
            || panel.is_mutating()
            || panel.resources.index.is_some()
            || panel.resources.pending.is_some()
        {
            return;
        }
        let Some(folder) = panel.folder.clone() else {
            return;
        };
        let needs_index = self.tabs.panes.iter().any(|pane| {
            let id = pane.active;
            let belongs = if id == self.editor.entity_id() {
                panel.current.is_some()
            } else {
                Self::note_key(self.tab_file(id), &folder.path).is_some()
            };
            (belongs || self.tab_file(id).draft_in(self.explorer.folder.as_deref()))
                && self
                    .tab_editor(id)
                    .update(cx, |editor, _| editor.has_resource_links())
        });
        if !needs_index {
            if refresh {
                self.apply_resource_index(cx)
            }
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.explorer.resources.pending = Some(cancel.clone());
        let lookup = self.explorer.library.resource_index(folder.clone());
        let job = cx.background_executor().spawn(async move {
            let result = lookup.await.or_else(|| {
                // A failed catalog can recover on a later standalone walk.
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                folder
                    .resource_index(|| cancel.load(Ordering::Relaxed))
                    .ok()
            });
            (cancel, result)
        });
        cx.spawn(async move |app, cx| {
            let (cancel, result) = job.await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let resources = &mut app.explorer.resources;
                if !resources
                    .pending
                    .as_ref()
                    .is_some_and(|p| Arc::ptr_eq(p, &cancel))
                {
                    return;
                }
                resources.pending = None;
                resources.index = result;
                app.apply_resource_index(cx);
            });
        })
        .detach();
    }
}
