//! Daily notes and new tasks have independent, workspace-relative destinations.
use super::*;

/// Keep a real folder named “Workspace root” distinct from the root itself.
pub(in crate::standalone) fn folder_caption(path: &std::path::Path) -> String {
    if path.as_os_str().is_empty() {
        "Workspace root".into()
    } else if path == std::path::Path::new("Workspace root") {
        "./Workspace root".into()
    } else {
        path.display().to_string()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::standalone) enum CreationFolder {
    Daily,
    Task,
}

impl CreationFolder {
    pub(super) fn config_key(self) -> &'static str {
        match self {
            Self::Daily => "dailyNoteCreationDirectory",
            Self::Task => "taskCreationDirectory",
        }
    }

    pub(super) fn default_path(self) -> PathBuf {
        match self {
            Self::Daily => PathBuf::new(),
            Self::Task => PathBuf::from("Tasks"),
        }
    }

    pub(in crate::standalone) fn current(self, panel: &Explorer) -> &Path {
        match self {
            Self::Daily => &panel.daily_directory,
            Self::Task => &panel.task_directory,
        }
    }

    fn location(self, panel: &mut Explorer) -> &mut PathBuf {
        match self {
            Self::Daily => &mut panel.daily_directory,
            Self::Task => &mut panel.task_directory,
        }
    }
}

pub(super) fn normalize_directory(value: &str) -> Option<PathBuf> {
    let portable = value.trim().replace('\\', "/");
    if portable.starts_with('/') {
        return None;
    }
    let mut relative = PathBuf::new();
    if portable.is_empty() {
        return Some(relative);
    }
    for component in portable.trim_end_matches('/').split('/') {
        if NewKind::Folder.filename(component).ok()? != component {
            return None;
        }
        relative.push(component);
    }
    Some(relative)
}

/// Settings shows the physical workspace path, even below grouped PDFs.
/// Keep the directory entry identity until the user actually chooses it.
pub(in crate::standalone) struct CreationChoice {
    pub path: Arc<Path>,
    pub label: String,
    pub hint: Option<String>,
    pub search: String,
    inode: u64,
}

impl CreationChoice {
    pub fn available(&self, root: &Folder) -> bool {
        root.directory_identity(&self.path)
            .is_ok_and(|(_, inode)| self.inode == inode)
    }
}

fn pdf_owner(path: &Path) -> impl Iterator<Item = &Path> {
    path.ancestors().filter(|ancestor| {
        ancestor.extension().is_some_and(|ext| ext == "notes")
            && Kind::file(&ancestor.with_extension("")) == Kind::Pdf
    })
}

impl Folder {
    /// Enumerate only on demand. A closed or replaced menu cancels the walk,
    /// including when two workspaces contain identical relative paths.
    pub(in crate::standalone) fn creation_choices(
        &self,
        keep: impl Fn() -> bool,
    ) -> (Vec<CreationChoice>, bool) {
        let mut directories = Vec::new();
        let mut companions = HashSet::new();
        let complete = self
            .walk(|item| {
                if !keep() {
                    return false;
                }
                match item.kind {
                    Kind::Pdf => {
                        companions.insert(directory::companion(&item.path));
                    }
                    Kind::Folder => {
                        if let Some(inode) = item.inode
                            && item.path.to_str().and_then(normalize_directory).as_deref()
                                == Some(&*item.path)
                        {
                            directories.push((item.path, inode));
                        }
                    }
                    _ => {}
                }
                true
            })
            .is_ok();
        if !keep() {
            return (Vec::new(), false);
        }
        let mut choices = Vec::with_capacity(directories.len() + 1);
        choices.push(CreationChoice {
            path: Path::new("").into(),
            label: "Workspace root".into(),
            hint: None,
            search: "workspace root top level".into(),
            inode: self.inode(),
        });
        directories.sort_by_cached_key(|(path, _)| path.to_string_lossy().to_lowercase());
        for (path, inode) in directories {
            let pdf = pdf_owner(&path)
                .find(|dir| companions.contains(*dir))
                .and_then(Path::file_stem);
            let hint = if let Some(name) = pdf {
                Some(format!("PDF notes for {}", name.to_string_lossy()))
            } else {
                path.parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(|p| p.display().to_string())
            };
            let mut search = path.to_string_lossy().to_lowercase();
            if pdf.is_some() {
                search.push_str(" pdf notes");
            }
            let label = if *path == *Path::new("Workspace root") {
                "./Workspace root".into()
            } else {
                path.file_name().unwrap().to_string_lossy().into_owned()
            };
            choices.push(CreationChoice {
                path,
                inode,
                label,
                hint,
                search,
            });
        }
        (choices, complete)
    }

    pub(in crate::standalone) fn creation_caption(&self, path: &Path) -> String {
        let mut caption = folder_caption(path);
        if !path.as_os_str().is_empty() {
            if self.directory_identity(path).is_err() {
                caption.push_str(" (folder unavailable)");
            } else if pdf_owner(path).any(|p| self.contains_file(&p.with_extension(""))) {
                caption.push_str(" (PDF notes)");
            }
        }
        caption
    }
}

impl Explorer {
    pub(in crate::standalone) fn save_creation_directory(
        &mut self,
        kind: CreationFolder,
        relative: &Path,
    ) -> Result<(), String> {
        if relative.to_str().and_then(normalize_directory).as_deref() != Some(relative) {
            return Err("Choose a portable folder name inside this workspace.".into());
        }
        let old = std::mem::replace(kind.location(self), relative.to_owned());
        self.remember_session();
        if let Some(error) = self.storage_error.clone() {
            *kind.location(self) = old;
            return Err(error);
        }
        Ok(())
    }
}

impl AppView {
    pub(in crate::standalone) fn choose_creation_directory(
        &mut self,
        kind: CreationFolder,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx) || self.explorer.opening.is_some() {
            return;
        }
        let Some(root) = self.explorer.folder.clone() else {
            Self::error(
                "Open a workspace first",
                "Choose a workspace before setting its folders.",
                w,
                cx,
            );
            return;
        };
        let prompt = match kind {
            CreationFolder::Daily => "Use for Daily Notes",
            CreationFolder::Task => "Use for New Tasks",
        };
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        self.busy = true;
        cx.spawn_in(w, async move |app, cx| {
            let response = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                cx.notify();
                if !app.explorer.folder.as_ref().is_some_and(|current| Arc::ptr_eq(current, &root)) {
                    return;
                }
                let path = match response {
                    Ok(Ok(Some(paths))) => paths.into_iter().next(),
                    Ok(Err(err)) => {
                        Self::error("Couldn’t choose the folder", &err.to_string(), w, cx);
                        return;
                    }
                    _ => None,
                };
                let Some(path) = path else { return };
                let Some(relative) = root.picked_directory(&path) else {
                    Self::error("Choose a folder in this workspace", "Select the workspace itself or a visible subfolder without symbolic links.", w, cx);
                    return;
                };
                if let Err(error) = app.explorer.save_creation_directory(kind, relative) {
                    Self::error("Couldn’t save the folder", &error, w, cx);
                } else {
                    app.refresh_provider_settings(cx);
                }
            });
        }).detach();
    }
}
