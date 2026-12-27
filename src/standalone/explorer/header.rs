//! Breadcrumbs and tab menus target one note. Never use a previous multi-
//! selection from Files, or infer the target from the focused pane later.
mod title;
use super::{clipboard::CopyMode, *};
use crate::standalone::{disk::Recovery, ui::*};
use accesskit::Role;
use obim_native_editor::ui::context_menu::ContextMenuExt;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::standalone) enum NoteAction {
    AddPdfNote,
    CopyImage,
    CopyFile,
    Rename,
    RenameAt(usize),
    Move,
    Bookmark(bool),
    Reveal,
    Finder,
    Duplicate,
    Relative,
    Absolute,
    Trash,
}

#[derive(Clone)]
pub(in crate::standalone) struct NoteTarget {
    editor: EntityId,
    document: uuid::Uuid,
    item: Item,
    folder: Arc<Folder>,
    pub bookmarked: bool,
    pub pdf: bool,
    pub image: bool,
}

impl NoteTarget {
    pub(in crate::standalone) fn selection(&self) -> file_menu::Selection {
        file_menu::Selection::new(self.item.kind, 1)
    }
}

impl AppView {
    pub(in crate::standalone) fn can_rename_target(&self, target: &NoteTarget, cx: &App) -> bool {
        self.tabs.position(target.editor).is_some()
            && (target.item.kind != Kind::Note
                || (self.tab_file(target.editor).existed
                    && !self
                        .tab_editor(target.editor)
                        .read(cx)
                        .input
                        .session
                        .is_read_only()))
    }

    pub(in crate::standalone) fn note_target(&self, id: EntityId) -> Option<NoteTarget> {
        self.tabs.position(id)?;
        let folder = self.explorer.folder.clone()?;
        let file = self.tab_file(id);
        if file.recovery == Some(Recovery::Unavailable) || self.explorer.opening.is_some() {
            return None;
        }
        let path = Self::resource_key(file, &folder.path)?;
        if id == self.editor.entity_id() && self.explorer.current.as_ref() != Some(&path) {
            return None;
        }
        let item = if let Some(pdf) = &file.pdf {
            // A grouped row is keyed by its companion directory. All file
            // commands still address the physical PDF and validate both IDs.
            let tree = &self.explorer.tree;
            let row = tree
                .dirs
                .get(path.parent()?)
                .and_then(|list| list.as_ref().ok())
                .and_then(|items| items.iter().find(|it| it.physical() == path));
            match row {
                Some(it)
                    if it.inode == Some(pdf.source.stamp.inode())
                        && matches!(it.kind, Kind::Pdf | Kind::PdfNotes) =>
                {
                    it.clone()
                }
                Some(_) => return None,
                None => Item {
                    path: path.clone(),
                    kind: Kind::Pdf,
                    inode: Some(pdf.source.stamp.inode()),
                    notes_inode: None,
                },
            }
        } else {
            let mut item = self.breadcrumb_item(path.clone(), Kind::file(&path))?;
            if let Some(source) = &file.preview {
                if item.inode.is_some_and(|ino| ino != source.stamp.inode()) {
                    return None;
                }
                item.inode = Some(source.stamp.inode());
            }
            item
        };
        Some(NoteTarget {
            pdf: file.pdf.is_some(),
            image: item.kind == Kind::Image,
            editor: id,
            document: file.id,
            folder,
            item,
            bookmarked: self.explorer.bookmarks.contains(&path),
        })
    }

    fn breadcrumb_item(&self, path: Arc<Path>, expected: Kind) -> Option<Item> {
        // A collapsed branch might have no listing. File operations resolve
        // its identity again through the retained directory before acting.
        let tree = &self.explorer.tree;
        let item = tree
            .position(&path)
            .and_then(|index| tree.rows[index].item())
            .or_else(|| {
                let list = tree.dirs.get(path.parent()?)?.as_ref().ok()?;
                list.iter().find(|it| it.path == path)
            });
        if let Some(item) = item {
            return (item.kind == expected || (expected == Kind::Folder && item.kind.branch()))
                .then(|| item.clone());
        }
        Some(Item {
            path,
            kind: expected,
            inode: None,
            notes_inode: None,
        })
    }

    pub(super) fn reveal_in_tree(
        &mut self,
        path: Arc<Path>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_files(w, cx);
        self.explorer.tree.expand_parents(&path);
        self.explorer.remember_session();
        self.explorer.reveal = Some(path);
        self.project(cx);
    }

    pub(in crate::standalone) fn run_note_action(
        &mut self,
        target: NoteTarget,
        action: NoteAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(now) = self.note_target(target.editor) else {
            return;
        };
        if !self.can_change_tab(cx)
            || target.document != now.document
            || !Arc::ptr_eq(&target.folder, &now.folder)
            || now.item.path != target.item.path
            || matches!((target.item.inode, now.item.inode), (Some(a), Some(b)) if a != b)
        {
            return;
        }
        let item = target.item;
        match action {
            NoteAction::AddPdfNote => {
                if target.pdf && self.activate_column(target.editor, w, cx) {
                    self.start_pdf_note(item, w, cx);
                }
            }
            NoteAction::CopyFile => self.copy_selection(vec![item], CopyMode::Files, cx),
            NoteAction::CopyImage => self.copy_preview(target.editor, cx),
            NoteAction::Rename | NoteAction::RenameAt(_) => {
                if !self.can_rename_target(&now, cx) {
                    return;
                }
                if self.activate_column(target.editor, w, cx) {
                    if let NoteAction::RenameAt(offset) = action {
                        if self.has_note_heading(target.editor, cx) {
                            self.rename_title_at(item, Some(offset), w, cx);
                        }
                    } else {
                        self.rename_title(item, w, cx)
                    }
                }
            }
            NoteAction::Reveal => self.reveal_in_tree(item.physical(), w, cx),
            NoteAction::Bookmark(add) => self.change_bookmarks(vec![item.physical()], add, w, cx),
            NoteAction::Move => self.pick_item(vec![item], w, cx),
            NoteAction::Duplicate => self.duplicate(vec![item], w, cx),
            NoteAction::Trash => self.confirm_trash(vec![item], w, cx),
            NoteAction::Finder => self.show_in_finder(&item, cx),
            NoteAction::Relative => self.copy_selection(vec![item], CopyMode::Relative, cx),
            NoteAction::Absolute => self.copy_selection(vec![item], CopyMode::Absolute, cx),
        }
        cx.notify();
    }

    pub(in crate::standalone) fn title_field(
        &self,
        id: EntityId,
        p: Palette,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let edit = self
            .explorer
            .creation
            .as_ref()
            .filter(|e| !e.inline && e.header == Some(id))?;
        let mut field = labeled_field(
            "pane-title-rename",
            "Rename current file",
            true,
            edit.error.is_some(),
            p,
        )
        .w_full()
        .max_w(px(420.))
        .h(px(metrics::CONTROL))
        .flex_shrink(1.)
        .px(px(5.))
        .bg(rgb(p.panel))
        .child(field_content(edit.field.clone()).h_full())
        .on_key_down(cx.listener(Self::explorer_key))
        .on_mouse_down_out(cx.listener(|app, _, w, cx| {
            if !app
                .explorer
                .name_field()
                .is_some_and(|field| field.read(cx).context_menu_open(cx))
            {
                app.cancel_creation(w, cx);
            }
        }));
        if let Some(error) = &edit.error {
            field = field
                .aria_description(error.clone())
                .tooltip(tip(error.clone(), p))
                .child(
                    div()
                        .text_size(px(metrics::DETAIL))
                        .text_color(rgb(p.error))
                        .child("!"),
                );
        }
        Some(field.into_any_element())
    }

    pub(in crate::standalone) fn breadcrumbs(
        &self,
        target: NoteTarget,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let path = target.item.physical();
        let name = target.item.label();
        let mut row = row()
            .overflow_hidden()
            .font_weight(FontWeight::MEDIUM)
            .gap(px(2.));
        // Retain the nearest ancestors first and reserve space for the title.
        let limit = ((width - 205. - (name.chars().count() as f32 * 7.).min(200.)) / 68.)
            .ceil()
            .clamp(0., 6.) as usize;
        let mut parents = path
            .ancestors()
            .skip(1)
            .filter(|p| p.file_name().is_some())
            .take(limit + 1)
            .collect::<Vec<_>>();
        let clipped = parents.len() > limit;
        parents.truncate(limit);
        if clipped && limit > 0 {
            row = row.child(div().flex_shrink_0().text_color(rgb(p.muted)).child("… /"));
        }
        for (index, parent) in parents.into_iter().rev().enumerate() {
            let at: Arc<Path> = parent.into();
            let reveal = at.clone();
            let label = parent.file_name().unwrap().to_string_lossy().to_string();
            row = row
                .child(
                    div()
                        .id(("breadcrumb-parent", index))
                        .role(Role::Button)
                        .aria_label(format!("Reveal {label} in Files"))
                        .tooltip(tip(parent.display().to_string(), p))
                        .min_w_0()
                        .max_w(px(176.))
                        .truncate()
                        .px(px(5.))
                        .rounded(px(metrics::SMALL_RADIUS))
                        .cursor_pointer()
                        .text_color(rgb(p.muted))
                        .hover(move |s| s.bg(rgb(p.hover)).text_color(rgb(p.text)))
                        .child(label)
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.reveal_in_tree(reveal.clone(), w, cx)
                        }))
                        .on_context_menu(cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                            if let Some(item) = app.breadcrumb_item(at.clone(), Kind::Folder) {
                                app.show_context(item, false, e.position, w, cx);
                            }
                        })),
                )
                .child(div().flex_shrink_0().text_color(rgb(p.muted)).child("/"));
        }
        let id = target.editor;
        let editable = self.can_rename_target(&target, cx);
        row.child(
            div()
                .id(("breadcrumb-title", id.as_u64()))
                .px(px(5.))
                .rounded(px(metrics::SMALL_RADIUS))
                .min_w_0()
                .truncate()
                .when(!editable, |el| {
                    el.tooltip(tip(path.display().to_string(), p))
                })
                .when(editable, |el| {
                    el.role(Role::Button)
                        .aria_label(format!("Rename {name}"))
                        .tooltip(tip(format!("{}\nRename  F2", path.display()), p))
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgb(p.hover)))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.run_note_action(target.clone(), NoteAction::Rename, w, cx)
                        }))
                })
                .child(name)
                .on_context_menu(cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                    app.show_note_menu(id, Some(e.position), w, cx)
                })),
        )
        .into_any_element()
    }
}
