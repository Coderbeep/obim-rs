//! Supply an admitted folder and verified disk contents to the workspace
//! link planner. Keep physical identity checks and publication in the host.
use super::{Active, ActiveUpdate, Changes, Folder, Kind, NoteKey, replace::Replacement};
use obim_native_editor::surface::{FolderMatch, FolderResources};
use obim_workspace::links::{Index, OpenNote, plan_repair};
use std::{collections::HashMap, io, os::unix::fs::MetadataExt, path::Path, sync::Arc};

pub(super) struct Batch {
    pub notes: Vec<Replacement>,
    pub active: HashMap<NoteKey, ActiveUpdate>,
}

pub(super) fn prepare(
    root: &Folder,
    changes: &Changes,
    active: impl IntoIterator<Item = Active>,
) -> io::Result<Batch> {
    let active: HashMap<_, _> = active.into_iter().map(|a| (a.key.clone(), a)).collect();
    let mut names = Index::default();
    let mut complete = true;
    root.walk(|item| {
        complete = item.kind == Kind::Folder || names.insert(item.path);
        complete
    })?;
    if !complete {
        return Err(super::invalid());
    }
    let catalog = names.plan_moves(changes)?;
    let mut notes: Vec<_> = catalog
        .destinations()
        .iter()
        .filter(|(path, _)| matches!(Kind::file(path), Kind::Note | Kind::Canvas))
        .collect();
    notes.sort_unstable();
    let mut batch = Batch {
        notes: Vec::new(),
        active: HashMap::new(),
    };
    for (path, destination) in notes {
        let file = root.regular(path)?;
        if Kind::file(path) == Kind::Canvas
            && file.metadata()?.len() > crate::standalone::media::TEXT_LIMIT
        {
            continue;
        }
        let inode = file.metadata()?.ino();
        let data = io::read_to_string(file);
        let previous = match data {
            Ok(text) if !text.contains('\0') => text,
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => continue,
            Err(e) => return Err(e),
        };
        let key = NoteKey::File(path.clone());
        let open = active.get(&key).map(|note| OpenNote {
            saved: &note.saved,
            snapshot: &note.snapshot,
            read_only: note.read_only,
        });
        let repair = plan_repair(&previous, open, |text| {
            if Kind::file(path) == Kind::Canvas {
                crate::standalone::canvas::repair(text, catalog.destinations())
            } else {
                catalog.markdown_edits(path, text)
            }
        })?;
        if let Some(update) = repair.live {
            batch.active.insert(key, update);
        }
        if let Some(content) = repair.stored {
            batch.notes.push(Replacement {
                from: path.to_path_buf(),
                to: destination.to_path_buf(),
                inode,
                content,
                previous,
            });
        }
    }
    // A draft has only a workspace root. Use no real filename as its
    // location, and limit repairs to resources that resolve in this scope.
    for (key, draft) in active {
        if matches!(key, NoteKey::Draft(_)) && !draft.read_only {
            let text = draft.snapshot.text().to_string();
            let edits = catalog.draft_edits(&text);
            if !edits.is_empty() {
                batch.active.insert(
                    key,
                    ActiveUpdate {
                        revision: draft.snapshot.revision,
                        saved: draft.saved,
                        edits,
                    },
                );
            }
        }
    }
    for note in &batch.notes {
        note.check(root)?;
    }
    Ok(batch)
}

struct FolderIndex {
    root: Arc<Folder>,
    names: Index,
}

impl Folder {
    pub(in crate::standalone::explorer) fn resources_from_paths(
        self: &Arc<Self>,
        paths: impl IntoIterator<Item = Arc<Path>>,
    ) -> Arc<dyn FolderResources> {
        let mut names = Index::default();
        for path in paths {
            if path.to_str().is_some() {
                names.insert(path);
            }
        }
        Arc::new(FolderIndex {
            root: self.clone(),
            names,
        })
    }

    pub fn resource_index(
        self: &Arc<Self>,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<Arc<dyn FolderResources>> {
        let mut names = Index::default();
        self.walk(|item| {
            // Files can insert a reference to any regular file. Record its
            // name for link status without extending which formats can open.
            if item.kind != Kind::Folder && item.path.to_str().is_some() {
                names.insert(item.path);
            }
            !cancelled()
        })?;
        if cancelled() {
            return Err(super::invalid());
        }
        Ok(Arc::new(FolderIndex {
            root: self.clone(),
            names,
        }))
    }
}

impl FolderResources for FolderIndex {
    fn root(&self) -> &Path {
        &self.root.path
    }

    fn lookup(&self, source: &Path, name: &str, wiki: bool, image: bool) -> FolderMatch<'_> {
        self.names.lookup(source, name, wiki, image)
    }

    fn paths(&self) -> Option<Box<dyn Iterator<Item = &str> + '_>> {
        Some(Box::new(self.names.paths()))
    }

    fn open_note(&self, path: &Path) -> io::Result<std::fs::File> {
        if Kind::file(path) != Kind::Note || !self.names.contains(path) {
            return Err(super::invalid());
        }
        self.root.regular(path)
    }

    fn open_image(&self, path: &Path) -> io::Result<std::fs::File> {
        if !obim_native_editor::file_type::is_image_attachment(path) || !self.names.contains(path) {
            return Err(super::invalid());
        }
        self.root.regular(path)
    }
}
