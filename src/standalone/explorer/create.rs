//! Notes open as numbered Markdown files after the save guard, with the
//! title selected for renaming. Escape keeps the new note. Folder creation
//! and renames still wait for a confirmed name before changing the disk.
use super::{
    AppView, Explorer, Item, Kind, NewKind, Next,
    directory::{Destination, Target},
    listing,
};
use crate::standalone::PlainTextEditor;
use gpui::{prelude::*, *};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) struct Creation {
    pub target: Arc<Target>,
    pub rename: Option<Item>,
    /// A pane can host the same naming control without expanding Files.
    pub header: Option<EntityId>,
    /// Markdown uses the document heading. Other files use breadcrumbs.
    pub inline: bool,
    pub kind: NewKind,
    pub field: Entity<PlainTextEditor>,
    pub error: Option<String>,
    _field_events: Subscription,
}

#[derive(Clone)]
pub(in crate::standalone) struct Plan {
    target: Arc<Target>,
    kind: NewKind,
    name: String,
    // New notes have no preceding Files name field. Bind the request to
    // the same admitted workspace through a possible save prompt.
    note_workspace: Option<Arc<super::Folder>>,
}

enum Naming {
    New,
    Rename(Item),
    Title(Item, Option<usize>),
    AddNote(Item),
}

impl Explorer {
    pub(in crate::standalone) fn name_field(&self) -> Option<&Entity<PlainTextEditor>> {
        self.creation
            .as_ref()
            .map(|edit| &edit.field)
            .or_else(|| self.picker.as_ref().map(|p| &p.field))
    }

    pub(in crate::standalone) fn zoom_changed(&self, cx: &mut App) {
        for field in [
            self.creation.as_ref().map(|edit| &edit.field),
            self.picker.as_ref().map(|p| &p.field),
        ]
        .into_iter()
        .flatten()
        {
            field.update(cx, |_, cx| cx.notify());
        }
    }

    pub(in crate::standalone) fn destination(&self, w: &Window) -> PathBuf {
        if self.tree_has_focus(w)
            && let Some(item) = self.tree.selected_item()
        {
            if item.kind.branch() {
                return item.path.to_path_buf();
            }
            if let Some(parent) = item.path.parent() {
                return parent.to_owned();
            }
        }
        PathBuf::new()
    }
}

impl AppView {
    pub(in crate::standalone) fn new_item(
        &mut self,
        kind: NewKind,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.explorer.folder.is_none() {
            if kind == NewKind::Note {
                self.transition(Next::Blank, w, cx);
            } else {
                self.pick_path(true, Some(super::AfterFolder::Create(kind)), w, cx);
            }
            return;
        }
        if kind == NewKind::Note
            && self.explorer.tree_has_focus(w)
            && let Some(item) = self.explorer.tree.selected_item()
            && matches!(item.kind, Kind::Pdf | Kind::PdfNotes)
        {
            self.start_pdf_note(item.clone(), w, cx);
            return;
        }
        let parent = self.explorer.destination(w);
        self.start_create(kind, &parent, w, cx);
    }

    pub(in crate::standalone) fn start_create(
        &mut self,
        kind: NewKind,
        parent: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_naming(kind, parent, Naming::New, w, cx);
    }

    pub(super) fn start_pdf_note(&mut self, item: Item, w: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = item.path.parent().map(Path::to_owned) else {
            return;
        };
        self.start_naming(NewKind::Note, &parent, Naming::AddNote(item), w, cx);
    }

    pub(super) fn start_rename(&mut self, item: Item, w: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = item.path.parent().map(Path::to_owned) else {
            return;
        };
        let kind = if item.kind == Kind::Note {
            NewKind::Note
        } else {
            NewKind::Folder
        };
        self.start_naming(kind, &parent, Naming::Rename(item), w, cx);
    }

    pub(super) fn rename_title(&mut self, item: Item, w: &mut Window, cx: &mut Context<Self>) {
        self.rename_title_at(item, None, w, cx);
    }

    pub(super) fn rename_title_at(
        &mut self,
        item: Item,
        offset: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(parent) = item.path.parent().map(Path::to_owned) {
            self.start_naming(NewKind::Note, &parent, Naming::Title(item, offset), w, cx);
        }
    }

    fn start_naming(
        &mut self,
        kind: NewKind,
        parent: &Path,
        action: Naming,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tasks.editing() || self.explorer.opening.is_some() {
            return;
        }
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let owner = self.editor.entity_id();
        let (header, caret) = match &action {
            Naming::Title(_, caret) => (Some(owner), *caret),
            _ => (None, None),
        };
        let inline = header.is_some_and(|id| self.has_note_heading(id, cx));
        let note_workspace = (kind != NewKind::Folder
            && matches!(action, Naming::New | Naming::AddNote(_)))
        .then(|| folder.clone());
        if header.is_some() {
            if !inline {
                self.chrome.clear_focus();
            } else if self.editor.read(cx).input.session.is_read_only() {
                return;
            }
            self.return_to_editor(w, cx);
            self.tabs.navigating.remove(&self.editor.entity_id());
        } else if note_workspace.is_some() {
            self.cancel_creation(w, cx);
        } else {
            self.focus_files(w, cx);
        }
        let panel = &mut self.explorer;
        panel.clear_control();
        panel.cancel_open();
        if header.is_none() {
            panel.reveal = None;
        }
        let id = panel.note_id;
        let parent = parent.to_owned();
        let job = cx.background_executor().spawn(async move {
            let mut parents = Vec::new();
            let (mut item, rename) = match action {
                Naming::New => {
                    return Ok::<_, std::io::Error>((
                        folder.prepare(&parent, kind)?,
                        None,
                        parents,
                    ));
                }
                Naming::Rename(item) | Naming::Title(item, _) => (item, true),
                Naming::AddNote(item) => (item, false),
            };
            // A shortcut can point into a collapsed directory or represent
            // a PDF whose tree row is keyed by its companion directory.
            for dir in parent.ancestors() {
                let entries = folder.scan(dir)?;
                if dir == parent {
                    item = entries
                        .iter()
                        .find(|row| {
                            row.physical() == item.physical()
                                && (item.inode.is_none() || item.inode == row.inode)
                                && (item.notes_inode.is_none()
                                    || item.notes_inode == row.notes_inode)
                        })
                        .cloned()
                        .ok_or_else(|| {
                            std::io::Error::other("The selected item changed on disk.")
                        })?;
                }
                if header.is_some() || !rename {
                    break;
                }
                parents.push((dir.to_owned(), listing(Ok(entries))));
            }
            if rename {
                Ok((folder.prepare_rename(&item)?, Some(item), parents))
            } else {
                Ok((folder.prepare_pdf_note(item)?, None, parents))
            }
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if inline
                    && (header != Some(app.editor.entity_id())
                        || !app.has_note_heading(app.editor.entity_id(), cx)
                        || app.editor.read(cx).input.session.is_read_only())
                {
                    return;
                }
                let panel = &mut app.explorer;
                let active = match header {
                    Some(owner) => {
                        app.editor.entity_id() == owner && app.editor.read(cx).has_focus(w)
                    }
                    None if note_workspace.is_some() => owner == app.editor.entity_id(),
                    None => panel.focus.is_focused(w),
                };
                if app.busy || panel.note_id != id || !active {
                    return;
                }
                let ((target, suggestion), rename, parents) = match result {
                    Ok(target) => target,
                    Err(error) => {
                        Self::error("Couldn’t open the destination", &error.to_string(), w, cx);
                        app.rescan(false, w, cx);
                        return;
                    }
                };
                if note_workspace.is_some() {
                    app.transition(
                        Next::Create(Plan {
                            target: Arc::new(target),
                            name: suggestion,
                            kind,
                            note_workspace,
                        }),
                        w,
                        cx,
                    );
                    return;
                }
                if header.is_none() {
                    panel.tree.dirs.extend(parents);
                    if !target.parent.as_os_str().is_empty() {
                        panel.tree.expand_parents(&target.parent);
                        panel.tree.expanded.insert(target.parent.clone());
                    }
                    panel.expand_files();
                }
                let field = cx.new(|cx| {
                    if inline {
                        let mut field =
                            PlainTextEditor::note_title_field(&suggestion, app.dark, w, cx);
                        if let Some(offset) =
                            caret.filter(|&offset| suggestion.is_char_boundary(offset))
                        {
                            let _ = field.input.select(offset, false);
                        }
                        field
                    } else {
                        PlainTextEditor::name_field(&suggestion, app.dark, w, cx)
                    }
                });
                // A pointer click already landed on a visible title. Only
                // keyboard/menu rename needs to reveal an offscreen title.
                if inline && caret.is_none() {
                    app.editor
                        .update(cx, |editor, cx| editor.reveal_header(None, cx));
                }
                field.update(cx, |e, cx| e.focus(w, cx));
                panel.keyboard = false;
                // A virtual row may leave the viewport before focus changes.
                // Keep blur handling on the field as well as click-away on the row.
                let mut revision = field.read(cx).input.session.snapshot().revision;
                let events = cx.observe_in(&field, w, move |app, owner, w, cx| {
                    let Some(edit) = &mut app.explorer.creation else {
                        return;
                    };
                    if edit.field != owner {
                        return;
                    }
                    if !owner.read(cx).has_focus(w) && !app.busy {
                        if edit.inline {
                            if !owner.read(cx).context_menu_open(cx) {
                                app.name_key("blur", w, cx);
                            }
                        } else {
                            app.cancel_creation(w, cx);
                        }
                        return;
                    }
                    let next = owner.read(cx).input.session.snapshot().revision;
                    if next != revision && edit.error.take().is_some() {
                        cx.notify();
                    }
                    revision = next;
                });
                panel.creation = Some(Creation {
                    target: Arc::new(target),
                    rename,
                    header,
                    inline,
                    kind,
                    field,
                    error: None,
                    _field_events: events,
                });
                if header.is_some() {
                    cx.notify();
                    return;
                }
                app.project(cx);
                if app.explorer.tree.name_row.is_none() {
                    app.cancel_creation(w, cx);
                    app.rescan(false, w, cx);
                }
            });
        })
        .detach();
    }

    pub(in crate::standalone) fn cancel_creation(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.close_picker(w, cx);
        if let Some(edit) = self.explorer.creation.take() {
            if edit.header.is_some() {
                if edit.field.read(cx).has_focus(w) {
                    self.return_to_editor(w, cx);
                }
                cx.notify();
            } else {
                if edit.field.read(cx).has_focus(w) {
                    w.focus(&self.explorer.focus, cx);
                }
                self.project(cx);
            }
        }
    }

    pub(super) fn name_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(edit) = &mut self.explorer.creation else {
            return;
        };
        let input = &edit.field.read(cx).input;
        if input.marked().is_some() {
            return;
        }
        if key == "escape" || (key == "tab" && !edit.inline) {
            self.cancel_creation(w, cx);
            return;
        }
        let inline = edit.inline;
        if inline
            && (edit.header != Some(self.editor.entity_id())
                || self.editor.read(cx).input.session.is_read_only()
                || self.tasks.shown)
        {
            self.cancel_creation(w, cx);
            return;
        }
        let name = input.text();
        if let Some(item) = &edit.rename {
            let name = name.trim().to_owned();
            if edit.header.is_some() && item.edit_name().ok() == Some(&name) {
                self.cancel_creation(w, cx);
                if inline && key == "enter" {
                    self.focus_note_body(w, cx);
                }
                return;
            }
            if let Err(error) = item.renamed(&name) {
                edit.error = Some(error.to_string());
                if inline && !edit.field.read(cx).has_focus(w) {
                    edit.field.update(cx, |field, cx| field.focus(w, cx));
                }
                cx.notify();
                return;
            }
            edit.error = None;
            let item = item.clone();
            self.relocate(vec![item], Destination::Rename(name), w, cx);
            if inline && key == "enter" && self.busy {
                self.focus_note_body(w, cx);
            }
            return;
        }
        if let Err(error) = edit.kind.filename(&name) {
            edit.error = Some(error.to_string());
            cx.notify();
            return;
        }
        let plan = Plan {
            target: edit.target.clone(),
            kind: edit.kind,
            name,
            note_workspace: None,
        };
        edit.error = None;
        debug_assert_eq!(plan.kind, NewKind::Folder);
        self.create_item(plan, w, cx);
    }

    pub(in crate::standalone) fn create_item(
        &mut self,
        plan: Plan,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let open_note = plan.note_workspace.is_some();
        let current = match &plan.note_workspace {
            Some(original) => Arc::ptr_eq(original, &folder),
            None => self
                .explorer
                .creation
                .as_ref()
                .is_some_and(|edit| Arc::ptr_eq(&edit.target, &plan.target)),
        };
        if !current {
            return;
        }
        let owner = self.editor.entity_id();
        self.busy = true;
        let revision = self.editor.read(cx).input.session.snapshot().revision;
        let job = cx.background_executor().spawn(async move {
            let path = folder.create(&plan.target, plan.kind, &plan.name)?;
            let note = (plan.kind != NewKind::Folder).then(|| folder.read_resource(&path, None));
            Ok::<_, std::io::Error>((path, note))
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                let (path, note) = match result {
                    Ok(created) => created,
                    Err(error) => {
                        if open_note {
                            Self::error("Couldn’t create the note", &error.to_string(), w, cx);
                        } else if let Some(edit) = &mut app.explorer.creation {
                            edit.error = Some(error.to_string());
                            edit.field.update(cx, |e, cx| e.focus(w, cx));
                        }
                        app.rescan(false, w, cx);
                        cx.notify();
                        return;
                    }
                };
                app.cancel_creation(w, cx);
                if let Some(note) = note {
                    let editor = app.editor.read(cx);
                    match note {
                        Ok(note)
                            if owner == app.editor.entity_id()
                                && revision == editor.input.session.snapshot().revision
                                && !editor.importing_files() =>
                        {
                            app.refresh_picker(w, cx);
                            // A discarded draft is the one case where the
                            // save prompt explicitly allows replacement.
                            let preserve = app.file.pdf.is_some()
                                || (open_note && (!app.changed(cx) || app.shared_tab(owner)));
                            let target = preserve.then_some(super::OpenAt::NewTab(None));
                            app.present(note, target, true, w, cx);
                            if open_note
                                && app.explorer.current.as_deref() == Some(path.as_path())
                                && let Some(target) = app.note_target(app.editor.entity_id())
                            {
                                app.run_note_action(target, super::NoteAction::Rename, w, cx);
                            }
                            return;
                        }
                        Ok(_) => (), // A later edit wins over navigation.
                        Err(error) => Self::error(
                            "Created the note but couldn’t open it",
                            &error.to_string(),
                            w,
                            cx,
                        ),
                    }
                } else {
                    w.focus(&app.explorer.focus, cx);
                    app.explorer.keyboard = true;
                }
                app.explorer.reveal = Some(path.into());
                app.explorer.remember_session();
                app.rescan(false, w, cx);
            });
        })
        .detach();
        cx.notify();
    }
}
