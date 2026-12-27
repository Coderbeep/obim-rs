//! A replacement owns the tab that issued it. Focus can move independently.
//! New tabs and splits have no existing destination, so they still require
//! the original workspace placement to be current.
use super::*;

pub(in crate::standalone) struct TabRead {
    pub(in crate::standalone) origin: EntityId,
    serial: u64,
    outgoing: Document,
    revision: Revision,
    shared: bool,
    board: bool,
}

impl AppView {
    // Virtual dates and externally opened files have no ordinary Files
    // request. Pin the original directory before touching either location.
    pub(super) fn read_closed_location(
        &mut self,
        path: PathBuf,
        view: ClosedView,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_creation(w, cx);
        self.explorer.cancel_open();
        let request = self.begin_tab_read(cx);
        let root = self.explorer.folder.clone();
        let day = view.empty_day;
        let parent = view.parent;
        let read = cx
            .background_executor()
            .spawn(async move { read_location(root.as_deref(), &path, parent, day) });
        cx.spawn_in(w, async move |app, cx| {
            let result = read.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let current = request.origin == app.editor.entity_id()
                    && request.serial == app.explorer.note_id;
                if !app.finish_tab_read(request, cx) || !current {
                    return;
                }
                match result {
                    Ok(note) => app.add_tab_with_view(note, Some(view), true, w, cx),
                    Err(error) => Self::error("Couldn’t reopen the tab", &error.to_string(), w, cx),
                }
            });
        })
        .detach();
    }

    // All callers have already invalidated the previous Files request.
    pub(in crate::standalone) fn begin_tab_read(&mut self, cx: &App) -> TabRead {
        let origin = self.editor.entity_id();
        let serial = self.explorer.note_id;
        self.tabs.navigating.insert(origin, serial);
        TabRead {
            origin,
            serial,
            outgoing: self.file.clone(),
            revision: self.editor.read(cx).input.session.snapshot().revision,
            shared: self.shared_tab(origin),
            board: self.tasks.shown,
        }
    }

    pub(in crate::standalone) fn finish_tab_read(&mut self, read: TabRead, cx: &App) -> bool {
        let id = read.origin;
        if self.tabs.navigating.get(&id) != Some(&read.serial) {
            return false;
        }
        self.tabs.navigating.remove(&id);
        if self.tabs.position(id).is_none()
            || !self.can_change_tab(cx)
            || self.tabs.dragging()
            || self.tasks.shown != read.board
            || (read.board && self.explorer.note_id != read.serial)
        {
            return false;
        }
        let current = self.tab_file(id);
        let editor = self.tab_editor(id).read(cx);
        current.id == read.outgoing.id
            && current.location() == read.outgoing.location()
            && current.recovery == read.outgoing.recovery
            && current.saved.is_instance(&read.outgoing.saved)
            && editor.input.session.snapshot().revision == read.revision
            && editor.input.marked().is_none()
            && !editor.importing_files()
            // A sibling may have closed while we were reading. Never
            // discard the final dirty view without a new decision.
            && !(read.shared && !self.shared_tab(id) && self.tab_changed(id, cx))
    }

    // A competing request can have opened and edited our destination while
    // this read was in flight. Join its live document and leave its view alone.
    pub(in crate::standalone) fn live_destination(
        &self,
        origin: EntityId,
        path: &Path,
        parent: Option<(u64, u64)>,
        cx: &mut App,
    ) -> Option<(Document, Session)> {
        let other = self.tab_by_path(path)?;
        // A replaced workspace can have the same path as an old draft.
        if other == origin || parent.is_none() || self.tab_file(other).parent_id != parent {
            return None;
        }
        Some(self.fork_live_view(other, cx))
    }

    pub(super) fn fork_live_view(&self, other: EntityId, cx: &mut App) -> (Document, Session) {
        let session = self.tab_editor(other).update(cx, |editor, _| {
            editor.input.session.share_view(true);
            let mut view = editor.input.session.fork_view();
            view.share_view(true);
            view
        });
        (self.tab_file(other).clone(), session)
    }
}

fn read_location(
    root: Option<&explorer::Folder>,
    path: &Path,
    parent: Option<(u64, u64)>,
    day: bool,
) -> std::io::Result<(Document, Session)> {
    let unavailable =
        || std::io::Error::other("The original folder is unavailable or has changed.");
    let expected = parent.ok_or_else(unavailable)?;
    let external;
    let (folder, relative) = match root {
        Some(root) if path.starts_with(&root.path) => (
            root,
            path.strip_prefix(&root.path).map_err(|_| unavailable())?,
        ),
        _ => {
            let directory = path.parent().ok_or_else(unavailable)?;
            external = explorer::Folder::open(directory)?;
            if external.path != directory {
                return Err(unavailable());
            }
            (
                &external,
                Path::new(path.file_name().ok_or_else(unavailable)?),
            )
        }
    };
    let directory = relative.parent().ok_or_else(unavailable)?;
    if folder.directory_identity(directory)? != expected {
        return Err(unavailable());
    }
    let document = match folder.read_resource(relative, None) {
        Err(error)
            if day
                && error.kind() == std::io::ErrorKind::NotFound
                && daily::date(relative).is_some() =>
        {
            Document::day(path.to_owned(), expected)
        }
        result => result?,
    };
    if document.0.parent_id != Some(expected) || folder.directory_identity(directory)? != expected {
        return Err(unavailable());
    }
    Ok(document)
}
