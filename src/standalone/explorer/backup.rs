//! Backups include the working tree after guarded saves, never a private
//! session journal or an unrelated file open from another folder.
use super::*;
use crate::standalone::disk::Recovery;
use std::io;

impl AppView {
    pub(in crate::standalone) fn backup_workspace(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_action_allowed(cx) {
            return;
        }
        let Some(folder) = self.explorer.folder.clone() else {
            Self::error(
                "Open a workspace first",
                "Choose the folder you want to back up.",
                w,
                cx,
            );
            return;
        };
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Save Changes and Back Up Here".into()),
        });
        self.busy = true;
        cx.spawn_in(w, async move |app, cx| {
            let response = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                cx.notify();
                if !app
                    .explorer
                    .folder
                    .as_ref()
                    .is_some_and(|f| Arc::ptr_eq(f, &folder))
                    || !app.workspace_action_allowed(cx)
                {
                    return;
                }
                match response {
                    Ok(Ok(Some(paths))) if paths.len() == 1 => {
                        if let Err(error) = app.start_backup(&folder, &paths[0], w, cx) {
                            Self::error("Couldn’t create backup", &error.to_string(), w, cx);
                        }
                    }
                    Ok(Err(error)) => {
                        Self::error("Couldn’t choose a folder", &error.to_string(), w, cx)
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }

    fn backup_drafts(&self, root: &Path, cx: &App) -> io::Result<Vec<EntityId>> {
        let mut drafts = Vec::new();
        for id in self.document_tabs() {
            let file = self.tab_file(id);
            if file.resource().is_some_and(|p| !p.starts_with(root)) {
                continue;
            }
            if self.held_for_changes(id, cx)
                || self
                    .doc_views(id)
                    .any(|view| self.pdf.draft(view, cx).is_some())
            {
                return Err(io::Error::other(
                    "Finish editing notes and PDF comments before creating a backup.",
                ));
            }
            if !file.dirty(&self.tab_editor(id).read(cx).input.session.snapshot()) {
                continue;
            }
            let view = self
                .doc_views(id)
                .find(|&view| !self.tab_editor(view).read(cx).input.session.is_read_only());
            if !file.is_text()
                || file.sample
                || !matches!(file.recovery, None | Some(Recovery::Draft))
                || Self::resource_key(file, root).is_none()
                || view.is_none()
            {
                return Err(io::Error::other(format!(
                    "Save or review “{}” before creating a workspace backup.",
                    file.name()
                )));
            }
            drafts.push(view.unwrap());
        }
        Ok(drafts)
    }

    fn start_backup(
        &mut self,
        folder: &Folder,
        path: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        // Check the destination before saving anything. The worker repeats
        // the containment and identity checks immediately before publication.
        let destination = folder.backup_destination(path)?;
        let drafts = self.backup_drafts(&folder.path, cx)?;
        let Some(source) = self.begin_operation("Creating workspace backup…", w, cx) else {
            return Ok(());
        };
        for id in drafts {
            let key = Self::note_key(self.tab_file(id), &source.path);
            if let Err(error) = self.save_workspace_draft(id, key, w, cx) {
                self.finish_backup(Err(error), w, cx);
                return Ok(());
            }
        }
        let job = cx
            .background_executor()
            .spawn(async move { source.backup(&destination, chrono::Local::now().naive_local()) });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| app.finish_backup(result, w, cx));
        })
        .detach();
        Ok(())
    }

    fn finish_backup(
        &mut self,
        result: io::Result<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        self.explorer.mutating = None;
        self.return_to_editor(w, cx);
        self.rescan(false, w, cx);
        cx.notify();
        match result {
            Err(error) => Self::error("Couldn’t create backup", &error.to_string(), w, cx),
            Ok(path) => {
                let response = w.prompt(
                    PromptLevel::Info,
                    "Workspace backup created",
                    Some(&path.display().to_string()),
                    &["Done", "Show in Finder"],
                    cx,
                );
                cx.spawn(async move |_, cx| {
                    if matches!(response.await, Ok(1)) {
                        cx.update(|cx| cx.reveal_path(&path));
                    }
                })
                .detach();
            }
        }
    }
}
