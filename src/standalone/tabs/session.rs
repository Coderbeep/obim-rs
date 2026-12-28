//! Workspace preferences describe each view. Only the recovery journal stores
//! unsaved note text and PDF comments. It never writes to the originals.
mod anchors;
mod history;
pub(in crate::standalone) use history::{Direction, History};
mod journal;
mod persist;
mod rescue;
use super::*;
use crate::standalone::explorer::Folder;
use crate::standalone::tasks::PendingLayout;
use anchors::Anchors;
use obim_native_editor::{Selection, SelectionSet};
use obim_workspace::attachments::StagedAttachments;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, os::unix::fs::MetadataExt, path::Component, time::Duration};
use uuid::Uuid;

const VERSION: u32 = 1;
const TAB_LIMIT: usize = 512;
const POSITION_LIMIT: usize = 64;
const LOAD_BUDGET: u64 = 128 * 1024 * 1024;

#[derive(Default)]
pub(in crate::standalone) struct Persistence {
    pub standalone: bool,
    saving: Option<Task<()>>,
    restoring: Option<Task<()>>,
    writer: Arc<std::sync::Mutex<persist::Writer>>,
    serial: u64,
    reschedule: bool,
}

#[derive(Clone)]
pub(in crate::standalone) struct Focus {
    selected: Vec<EntityId>,
    foreground: EntityId,
    board: bool,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Workspace {
    version: u32,
    panes: Vec<Column>,
    active: usize,
    board: bool,
    showing_board: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task_cursor: Option<Arc<Path>>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Column {
    tabs: Vec<Note>,
    active: usize,
    share: f32,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
struct Note {
    #[serde(default, skip_serializing_if = "History::empty")]
    history: History,
    path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    day_parent: Option<(u64, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    draft: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mirror: bool,
    // Tabs opened from a different folder survive a folder change in Obim
    // Editor. Pin the parent for those paths and for standalone files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    external_parent: Option<(u64, u64)>,
    #[serde(default)]
    view: Position,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pdf_comment: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(super) struct Position {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) canvas: Option<canvas::Viewport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) pdf: Option<pdf::Position>,
    ranges: Vec<(usize, usize)>,
    primary: usize,
    top: (usize, f32),
    mode: Mode,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    frontmatter_source: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    details_expanded: bool,
    read_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    untitled: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    anchors: Option<Anchors>,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Mode {
    #[default]
    Markdown,
    Source,
    Plain,
}

impl Position {
    pub(super) fn capture(
        editor: &PlainTextEditor,
        file: &Document,
        untitled: Option<usize>,
        details: &properties::Details,
        canvas: Option<canvas::Viewport>,
    ) -> Self {
        if !file.is_text() {
            return Self {
                pdf: file.pdf.as_ref().map(|pdf| pdf.position),
                ..Default::default()
            };
        }
        let selections = editor.input.session.selections();
        let ranges = selections.ranges();
        let (ranges, primary) = if ranges.len() <= POSITION_LIMIT {
            (ranges, selections.primary_index())
        } else {
            (
                &ranges[selections.primary_index()..=selections.primary_index()],
                0,
            )
        };
        let mut view = Self {
            ranges: ranges
                .iter()
                .map(|s| (s.anchor.offset.0, s.head.offset.0))
                .collect(),
            primary,
            top: editor.scroll_position(),
            anchors: None,
            canvas,
            pdf: None,
            untitled,
            read_only: editor.input.session.is_read_only(),
            frontmatter_source: editor.frontmatter_source(),
            details_expanded: file.existed
                && details.expanded()
                && properties::Details::can_restore(editor),
            mode: match editor.mode() {
                EditorMode::Markdown => Mode::Markdown,
                EditorMode::Source => Mode::Source,
                EditorMode::PlainText => Mode::Plain,
            },
        };
        let snapshot = editor.input.session.snapshot();
        if !file.dirty(&snapshot) {
            view.anchors = Anchors::capture(&view, snapshot.text());
        }
        view
    }

    pub(super) fn restore_details(
        &self,
        file: &Document,
        editor: &PlainTextEditor,
    ) -> properties::Details {
        properties::Details::restored(
            self.details_expanded
                && file.existed
                && file.is_text()
                && properties::Details::can_restore(editor),
        )
    }

    pub(super) fn relocate(&mut self, session: &Session) {
        if let Some(hints) = self.anchors.take() {
            hints.relocate(self, session.snapshot().text());
        }
    }

    pub(super) fn apply(self, editor: &mut PlainTextEditor, cx: &mut Context<PlainTextEditor>) {
        // Reveal a managed header before restoring selections inside it.
        let mode = match self.mode {
            Mode::Markdown => EditorMode::Markdown,
            Mode::Source => EditorMode::Source,
            Mode::Plain => EditorMode::PlainText,
        };
        editor.set_mode(mode, cx);
        if self.frontmatter_source && editor.properties().is_some() {
            editor.set_frontmatter_source(true, cx);
        }
        let session = &mut editor.input.session;
        let snapshot = session.snapshot();
        let rope = snapshot.text();
        let safe = |byte: usize| {
            let at = rope.char_to_byte(rope.byte_to_char(byte.min(rope.len_bytes())));
            if at > 0
                && at < rope.len_bytes()
                && rope.byte(at) == b'\n'
                && rope.byte(at - 1) == b'\r'
            {
                at - 1
            } else {
                at
            }
        };
        let ranges = self
            .ranges
            .into_iter()
            .take(POSITION_LIMIT)
            .map(|(a, b)| Selection::range(safe(a), safe(b)))
            .collect::<Vec<_>>();
        let primary = self.primary.min(ranges.len().saturating_sub(1));
        if let Ok(set) = SelectionSet::new(ranges, primary) {
            let _ = session.select_many(snapshot.revision, set);
        }
        let _ = session.set_read_only(self.read_only);
        editor.restore_scroll_position(self.top.0, self.top.1);
    }
}

struct Reopened {
    task_layout: Option<(String, Arc<PendingLayout>)>,
    history: History,
    file: Document,
    session: Session,
    view: Position,
    attachments: StagedAttachments,
    pdf_comment: Option<Box<pdf::RecoveredComment>>,
}

impl Reopened {
    fn clean(mut file: Document, session: Session, mut view: Position) -> Self {
        if let Some(pdf) = &mut file.pdf {
            pdf.position = view.pdf.unwrap_or_default();
        }
        view.relocate(&session);
        Self {
            task_layout: None,
            file,
            session,
            view,
            attachments: StagedAttachments::default(),
            history: History::default(),
            pdf_comment: None,
        }
    }

    fn fork(&self, mut view: Position) -> Self {
        let mut file = self.file.clone();
        if let Some(pdf) = &mut file.pdf {
            pdf.position = view.pdf.unwrap_or_default();
        }
        view.relocate(&self.session);
        Self {
            // Only the first view owns the recovered document's board edit.
            task_layout: None,
            file,
            session: self.session.fork_view(),
            view,
            attachments: self.attachments.clone(),
            history: History::default(),
            pdf_comment: None,
        }
    }
}

pub(in crate::standalone) struct PreparedWorkspace {
    name: String,
    restored: Option<Restored>,
}

impl PreparedWorkspace {
    pub(in crate::standalone) fn has_tabs(root: &Folder, store: &explorer::Store) -> bool {
        store
            .load::<Option<Workspace>>(&explorer::Store::workspace_name(Some(root)))
            .is_some_and(|state| state.board || !state.panes.is_empty())
    }

    pub(in crate::standalone) fn read(root: Option<&Folder>, store: &explorer::Store) -> Self {
        let name = explorer::Store::workspace_name(root);
        let restored = store
            .load::<Option<Workspace>>(&name)
            .and_then(|state| state.reopen(root, store, &name));
        Self { name, restored }
    }
}
struct Restored {
    panes: Vec<(Vec<Reopened>, usize, f32)>,
    active: usize,
    board: bool,
    showing_board: bool,
    task_cursor: Option<Arc<Path>>,
    recovered: HashSet<Uuid>,
    skipped: usize,
    detached_comments: bool,
}

fn allowed(path: &Path) -> bool {
    path.to_str().is_some()
        && path
            .file_name()
            .is_some_and(|name| !name.as_encoded_bytes().starts_with(b"."))
}

impl Note {
    fn read_file(&self, root: Option<&Folder>, budget: &mut u64) -> Option<(Document, Session)> {
        if !allowed(&self.path) {
            return None;
        }
        let external;
        let (base, relative) = if let Some(parent_id) = self.external_parent {
            if !self.path.is_absolute() || root.is_some_and(|r| self.path.starts_with(&r.path)) {
                return None;
            }
            let parent = self.path.parent()?;
            external = Folder::open(parent).ok()?;
            let metadata = fs::symlink_metadata(parent).ok()?;
            if external.path != parent
                || !metadata.is_dir()
                || parent_id != (metadata.dev(), metadata.ino())
            {
                return None;
            }
            (&external, Path::new(self.path.file_name()?))
        } else {
            (root?, self.path.as_path())
        };
        if !relative
            .components()
            .all(|c| matches!(c, Component::Normal(n) if !n.as_encoded_bytes().starts_with(b".")))
        {
            return None;
        }
        let path = base.path.join(relative);
        if let Some(expected) = self.day_parent {
            if self.draft.is_some()
                || crate::standalone::daily::date(relative).is_none()
                || base.directory_identity(relative.parent()?).ok()? != expected
            {
                return None;
            }
            if fs::symlink_metadata(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
            {
                return Some(Document::day(path, expected));
            }
        }
        let handle = base.regular(relative).ok()?;
        let meta = handle.metadata().ok()?;
        if pdf::is_pdf(relative) {
            if self.draft.is_some() || self.day_parent.is_some() {
                return None;
            }
        } else {
            let cost = media::restore_cost(relative, meta.len());
            *budget = budget.checked_sub(cost)?;
        }
        let (file, session) = Document::read(path.clone(), handle).ok()?;
        let after = fs::symlink_metadata(&path).ok()?;
        if !after.is_file()
            || meta.dev() != after.dev()
            || meta.ino() != after.ino()
            || path.canonicalize().ok()? != path
            || base.check().is_err()
        {
            return None;
        }
        Some((file, session))
    }
}

impl Workspace {
    fn reopen(
        self,
        folder: Option<&Folder>,
        store: &explorer::Store,
        name: &str,
    ) -> Option<Restored> {
        if self.version != VERSION {
            return None;
        }
        let mut budget = LOAD_BUDGET;
        let mut remaining = journal::READ_BUDGET;
        let mut seen: HashMap<_, (usize, usize)> = HashMap::new();
        let mut paths = HashSet::new();
        let mut drafts = HashSet::new();
        let mut recovered = HashSet::new();
        let mut skipped = 0;
        let mut detached_comments = false;
        let mut count = 0;
        let mut panes: Vec<(Vec<Reopened>, usize, f32)> = Vec::new();
        let mut active = 0;
        for (i, pane) in self.panes.into_iter().take(TAB_LIMIT).enumerate() {
            let mut tabs = Vec::new();
            let mut selected = 0;
            for (j, tab) in pane.tabs.into_iter().take(TAB_LIMIT).enumerate() {
                if count == TAB_LIMIT {
                    break;
                }
                let pdf = pdf::is_pdf(&tab.path);
                if pdf && (tab.draft.is_some() || tab.day_parent.is_some()) {
                    continue;
                }
                let draft = tab.draft.as_deref().and_then(|id| id.parse::<Uuid>().ok());
                // A PDF's file identity is shared. Its comment identity is per view.
                let key = (tab.path.clone(), tab.external_parent, draft);
                let reference = if pdf {
                    tab.pdf_comment
                        .as_deref()
                        .and_then(|id| id.parse::<Uuid>().ok())
                } else {
                    draft
                };
                let mut saved = reference.filter(|id| drafts.insert(*id)).and_then(|id| {
                    match journal::Saved::read(store, id, Some(name), &mut remaining) {
                        Ok(draft) if draft.pdf_comment.is_some() == pdf => {
                            recovered.insert(id);
                            Some(draft)
                        }
                        // A different layout may have saved, discarded or detached this record.
                        Ok(_) => None,
                        Err(error) => {
                            if error.kind() != std::io::ErrorKind::NotFound {
                                skipped += 1;
                            }
                            None
                        }
                    }
                });
                let mut reopened = if let Some(&(column, slot)) = seen.get(&key) {
                    if !tab.mirror {
                        continue;
                    }
                    // Back can reach a document also visible in another tab
                    // in the same pane. Only explicit mirrors may share it.
                    let origin: &Reopened = if column == panes.len() {
                        &tabs[slot]
                    } else {
                        &panes[column].0[slot]
                    };
                    origin.fork(tab.view)
                } else {
                    let disk = tab.read_file(folder, &mut budget);
                    let note = if pdf && let Some((file, session)) = disk {
                        Reopened::clean(file, session, tab.view)
                    } else if let Some(saved) = saved.take() {
                        // Missing or unsafe PDFs recover as independent, untitled text.
                        detached_comments |= pdf;
                        saved.reconcile(disk, tab.view)
                    } else if let Some((file, session)) = disk {
                        Reopened::clean(file, session, tab.view)
                    } else {
                        continue;
                    };
                    if let Some(path) = note.file.location()
                        && !paths.insert(path.to_owned())
                    {
                        continue;
                    }
                    if !pdf || note.file.pdf.is_some() {
                        seen.insert(key, (panes.len(), tabs.len()));
                    }
                    note
                };
                if let Some(saved) = saved
                    && let Some(target) = saved.pdf_comment
                {
                    reopened.pdf_comment = Some(Box::new(pdf::RecoveredComment {
                        id: saved.file.id,
                        target,
                        saved: saved.file.saved,
                        session: saved.session,
                    }));
                }
                if j == pane.active {
                    selected = tabs.len()
                }
                reopened.history = tab.history;
                reopened.history.restore(folder, reopened.file.location());
                tabs.push(reopened);
                count += 1;
            }
            if !tabs.is_empty() {
                if i == self.active {
                    active = panes.len()
                }
                let share = if pane.share.is_finite() && pane.share > 0. {
                    pane.share.clamp(0.01, 100.)
                } else {
                    1.
                };
                panes.push((tabs, selected, share));
            }
        }
        let board = self.board && folder.is_some();
        Some(Restored {
            panes,
            active,
            board,
            showing_board: self.showing_board && board,
            // A hint only. The board resolves it against visible tasks after
            // discovery. Never request a file from this stored path.
            task_cursor: self.task_cursor.filter(|path| {
                board && allowed(path) && explorer::property::is_markdown_path(path) && path.components().all(|c| {
                    matches!(c, Component::Normal(n) if !n.as_encoded_bytes().starts_with(b"."))
                })
            }),
            recovered,
            skipped,
            detached_comments,
        })
    }
}

#[derive(PartialEq, Eq)]
pub(in crate::standalone) struct Launch {
    editor: EntityId,
    revision: Revision,
    request: u64,
}

impl AppView {
    pub(in crate::standalone) fn workspace_focus(&self) -> Focus {
        Focus {
            foreground: self.tasks.task_background(self.editor.entity_id()),
            selected: self
                .tabs
                .panes
                .iter()
                .map(|p| self.tasks.task_background(p.active))
                .collect(),
            board: self.tasks.board_visible(),
        }
    }

    fn workspace_snapshot(&self, focus: &Focus, discard: &HashSet<Uuid>, cx: &App) -> Workspace {
        let mut seen = HashSet::new();
        let mut seen_days = HashSet::new();
        let root = self.explorer.root();
        let mut active = 0;
        let mut panes = Vec::new();
        for (i, pane) in self.tabs.panes.iter().enumerate() {
            let mut tabs = Vec::new();
            let mut selected = 0;
            for &id in &pane.tabs {
                let file = self.tab_file(id);
                let editor = self.tab_editor(id).read(cx);
                let dirty =
                    file.dirty(&editor.input.session.snapshot()) && !discard.contains(&file.id);
                // Temporary overlays are not tabs. Keep the sole view of an
                // unsaved task so recovery can still attach its draft.
                if self.tasks.temporary_view(id) && (!dirty || self.shared_tab(id)) {
                    continue;
                }
                let (path, external_parent) = match file
                    .location()
                    .filter(|p| (file.existed || file.empty_day.is_some()) && allowed(p))
                {
                    Some(path) => match root.and_then(|r| path.strip_prefix(r).ok()) {
                        Some(key) => (key.to_owned(), None),
                        None if file.parent_id.is_some() => (path.to_owned(), file.parent_id),
                        _ if dirty => (PathBuf::new(), None),
                        _ => continue,
                    },
                    None if dirty => (PathBuf::new(), None),
                    None => continue,
                };
                if focus.selected.get(i) == Some(&id) {
                    selected = tabs.len();
                }
                let view = Position::capture(
                    editor,
                    file,
                    self.tabs.untitled.get(&id).copied(),
                    self.tab_details(id),
                    self.canvases.position(id, cx),
                );
                tabs.push(Note {
                    history: self
                        .tabs
                        .history
                        .get(&id)
                        .map(|h| h.for_layout(root))
                        .unwrap_or_default(),
                    path,
                    external_parent,
                    day_parent: file.empty_day.as_ref().and(file.parent_id),
                    draft: dirty.then(|| file.id.to_string()),
                    mirror: match &file.empty_day {
                        Some(path) => !seen_days.insert(path),
                        None => !seen.insert(file.id),
                    },
                    view,
                    pdf_comment: self
                        .pdf
                        .draft(id, cx)
                        .filter(|draft| !discard.contains(&draft.id))
                        .map(|draft| draft.id.to_string()),
                });
            }
            if !tabs.is_empty() {
                if pane.tabs.contains(&focus.foreground) {
                    active = panes.len()
                }
                panes.push(Column {
                    tabs,
                    active: selected,
                    share: pane.share,
                });
            }
        }
        Workspace {
            version: VERSION,
            panes,
            active,
            board: self.tabs.board || focus.board,
            showing_board: focus.board,
            task_cursor: self.tasks.saved_cursor().filter(|path| {
                (self.tabs.board || focus.board) && root.is_some() && path.to_str().is_some()
            }),
        }
    }

    // Only the original blank or sample is replaceable. Navigation, a new tab,
    // a prompt, or even editing and undoing while disk I/O runs wins the race.
    pub(in crate::standalone) fn launch_token(&self, cx: &App) -> Option<Launch> {
        if !self.explorer.store.enabled()
            || self.busy
            || self.file.location().is_some()
            || !self.tabs.parked.is_empty()
            || self.tasks.shown
            || self.tabs.board
            || self.changed(cx)
            || self.explorer.is_mutating()
            || self.explorer.menu_open()
            || self.explorer.name_field().is_some()
            || self.editor.read(cx).input.marked().is_some()
        {
            return None;
        }
        Some(Launch {
            editor: self.editor.entity_id(),
            revision: self.editor.read(cx).input.session.snapshot().revision,
            request: self.explorer.note_id,
        })
    }

    pub(in crate::standalone) fn restore_workspace(
        &mut self,
        launch: Launch,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.launch_token(cx).as_ref() != Some(&launch) {
            return;
        }
        let root = self.explorer.folder.clone();
        let store = self.explorer.store.clone();
        let job = cx
            .background_executor()
            .spawn(async move { PreparedWorkspace::read(root.as_deref(), &store) });
        self.tabs.persistence.restoring = Some(cx.spawn_in(w, async move |app, cx| {
            let prepared = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.tabs.persistence.restoring = None;
                if app.launch_token(cx).as_ref() == Some(&launch)
                    && app.explorer.opening.is_none()
                    && prepared.name
                        == explorer::Store::workspace_name(app.explorer.folder.as_deref())
                {
                    app.apply_workspace(prepared, w, cx);
                }
                cx.notify();
            });
        }));
    }

    pub(in crate::standalone) fn apply_workspace(
        &mut self,
        prepared: PreparedWorkspace,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(restored) = prepared.restored {
            let detached_comments = restored.detached_comments;
            self.install_workspace(restored, w, cx);
            if detached_comments {
                // The next checkpoint turns their journal entries into detached
                // text drafts. Publish the matching layout at the same time.
                self.tabs.persistence.writer.lock().unwrap().last = None;
                self.schedule_workspace(cx);
                return;
            }
        }
        // Launching and quitting without changes shouldn't overwrite
        // a newer session format or forget temporarily missing files.
        let state = self.workspace_snapshot(&self.workspace_focus(), &HashSet::new(), cx);
        self.tabs.persistence.writer.lock().unwrap().last = Some((prepared.name, state));
    }

    fn install_workspace(&mut self, restored: Restored, w: &mut Window, cx: &mut Context<Self>) {
        if restored.skipped != 0 {
            let item = if restored.skipped == 1 {
                "draft"
            } else {
                "drafts"
            };
            self.explorer.workspace_warning = Some(format!(
                "Couldn’t open {} {item}. Recovery files remain in local storage.",
                restored.skipped
            ));
        }
        if !restored.panes.is_empty() {
            let old = self.editor.entity_id();
            self.tabs.untitled.remove(&old);
            let mut numbers = HashMap::new();
            let mut panes = Vec::new();
            for (notes, selected, share) in restored.panes {
                let mut ids = Vec::with_capacity(notes.len());
                for note in notes {
                    self.restore_task_layout(&note.file, note.task_layout);
                    let number = note.view.untitled;
                    let editor = Self::editor(&note.file, note.session, w, cx);
                    self.canvases.restore(editor.entity_id(), note.view.canvas);
                    let details = editor.update(cx, |editor, cx| {
                        let details = note.view.restore_details(&note.file, editor);
                        editor.set_staged_attachments(note.attachments);
                        if note.file.is_text() {
                            note.view.apply(editor, cx);
                        }
                        editor.set_dark_mode(self.dark, cx);
                        details
                    });
                    let watcher = Self::watch(&editor, w, cx);
                    let id = editor.entity_id();
                    if let Some(comment) = note.pdf_comment
                        && let Some(pdf) = note.file.pdf.as_deref()
                    {
                        self.own_draft(comment.id);
                        self.restore_pdf_comment(id, &pdf.source, *comment, w, cx);
                    }
                    if !note.history.empty() {
                        self.tabs.history.insert(id, note.history);
                    }
                    let dirty = note.file.dirty(&editor.read(cx).input.session.snapshot());
                    if restored.recovered.contains(&note.file.id) {
                        self.own_draft(note.file.id)
                    }
                    if note.file.location().is_none() && !note.file.sample {
                        let suggested = number.filter(|n| {
                            (1..=TAB_LIMIT).contains(n)
                                && !self.tabs.untitled.values().any(|v| v == n)
                        });
                        if let Some(n) = numbers.get(&note.file.id).copied().or(suggested) {
                            self.tabs.untitled.insert(id, n);
                        }
                        self.tabs.assign_untitled(id);
                        numbers.insert(note.file.id, self.tabs.untitled[&id]);
                    }
                    self.tabs.parked.insert(
                        id,
                        Draft {
                            file: note.file,
                            editor,
                            details,
                            watcher,
                            dirty,
                        },
                    );
                    ids.push(id);
                }
                let mut pane = Pane::new(ids[selected]);
                pane.tabs = ids;
                pane.share = share;
                panes.push(pane);
            }
            let active = panes[restored.active].active;
            self.tabs.panes = panes;
            self.tabs.normalize();
            self.swap_tab(active);
            self.tabs.parked.remove(&old);
            self.restore_sharing(cx);
            self.select_tab(active, true, w, cx);
        }
        self.tabs.board = restored.board;
        self.tasks.cursor = restored.task_cursor;
        if restored.showing_board {
            self.toggle_tasks(w, cx);
        }
    }
}
