//! Optional folder lookup supplied by a host. Resolving a label during paint
//! must be an in-memory operation. File reads are revalidated on the worker.
use super::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, PartialEq, Eq)]
pub enum FolderMatch<'a> {
    Found(&'a str),
    Ambiguous(usize),
    Missing,
}

pub trait FolderResources: Send + Sync {
    fn root(&self) -> &Path;
    /// Return the exact path relative to the selected root, or no match.
    fn lookup(&self, source: &Path, name: &str, wiki: bool, image: bool) -> FolderMatch<'_>;
    fn open_image(&self, path: &Path) -> std::io::Result<std::fs::File>;

    /// Root-relative catalog for a background completion request. A path
    /// here is never authority to read a file. Older hosts stay note-local.
    fn paths(&self) -> Option<Box<dyn Iterator<Item = &str> + '_>> {
        None
    }
    fn open_note(&self, _path: &Path) -> std::io::Result<std::fs::File> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[derive(Clone)]
pub(super) struct Scope {
    pub index: Arc<dyn FolderResources>,
    pub source: PathBuf,
}

impl std::fmt::Debug for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scope")
            .field("root", &self.index.root())
            .field("source", &self.source)
            .finish()
    }
}

impl Scope {
    pub fn lookup(&self, name: &str, wiki: bool, image: bool) -> FolderMatch<'_> {
        // An untitled note can follow root PDF references. It has no
        // directory of its own for attachments or relative note lookup.
        if self.source.as_os_str().is_empty() {
            if wiki || image || crate::markdown::PdfReference::workspace_path(name).is_none() {
                return FolderMatch::Missing;
            }
            return self
                .index
                .lookup(Path::new("Untitled.md"), name, false, false);
        }
        self.index.lookup(&self.source, name, wiki, image)
    }
}

impl PlainTextEditor {
    /// Hold weak references only, so closing a tab also releases its unsaved text.
    /// Snapshot the latest buffers when a heading lookup starts.
    pub fn set_folder_open_notes(
        &mut self,
        notes: &[(Arc<Path>, gpui::WeakEntity<PlainTextEditor>)],
    ) {
        if let Some(state) = self.markdown.as_mut() {
            state.folder_notes = notes.to_vec();
        }
    }

    pub fn requesting_resources(&self) -> bool {
        self.markdown
            .as_ref()
            .is_some_and(|s| s.interaction.query.is_some())
    }

    /// A host can defer building the file index until a note contains a link.
    pub fn has_resource_links(&mut self) -> bool {
        self.requesting_resources() || self.structure().is_some_and(|doc| {
            doc.spans.iter().any(|span| matches!(&span.kind,
                crate::markdown::Kind::Link { destination, .. }
                if !destination.starts_with('#') && !destination.contains(':') && !destination.starts_with("//")))
        })
    }

    /// Keep the attachment base and the host's read-only folder index separate.
    /// Pending imports still belong to the directory containing the note.
    pub fn set_folder_resources(
        &mut self,
        resources: Option<Arc<dyn FolderResources>>,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        {
            let mut cache = state.cache.borrow_mut();
            let assets = &mut cache.assets;
            let scope = resources.and_then(|index| {
                if assets.note_name.is_none()
                    && assets
                        .base
                        .as_deref()
                        .is_none_or(|base| base == index.root())
                {
                    return Some(Scope {
                        index,
                        source: PathBuf::new(),
                    });
                }
                let file = assets.base.as_ref()?.join(assets.note_name.as_ref()?);
                let source = file.strip_prefix(index.root()).ok()?.to_path_buf();
                Some(Scope { index, source })
            });
            match (&assets.directory.scope, &scope) {
                (None, None) => return,
                (Some(a), Some(b)) if a.source == b.source && Arc::ptr_eq(&a.index, &b.index) => {
                    return;
                }
                _ => (),
            }
            let same_location = matches!((&assets.directory.scope,&scope), (Some(a),Some(b))
                if a.source==b.source && a.index.root()==b.index.root());
            assets.directory.scope = scope;
            assets.directory.clear_workspace();
            if !same_location {
                assets.clear_folder_images();
            }
        }
        state.invalidate(&self.list);
        // An index can arrive after the picker opened or be replaced while
        // text is unchanged. Cancel the previous job and repeat that query.
        if let Some((_, _, explicit)) = state.interaction.query {
            state.resource_scan = None;
            self.suggest_resources(explicit, cx);
        }
        cx.notify();
    }
}
