//! Snapshot paths in visible order. Delayed actions must never reinterpret a
//! row number after a directory refresh, sort, or selection change.
use super::*;
use crate::standalone::explorer::clipboard::CopyMode;
use obim_native_editor::ui::context_menu::{ContextMenu, MenuHost, MenuItem};

#[derive(Clone)]
pub(in crate::standalone::explorer) enum FileAction {
    SelectWorkspace(RecentRoot),
    ForgetWorkspace(RecentRoot),
    OpenWorkspace,
    BrowseFolder,
    New(NewKind, Arc<Path>),
    Open(Item, bool),
    OpenNewTab(Item, bool),
    OpenNewPane(Item),
    AddNote(Item),
    Rename(Item),
    Move(Arc<[Item]>),
    Duplicate(Arc<[Item]>),
    Paste(Item),
    Trash(Arc<[Item]>),
    SortType(bool),
    Descending(bool),
    Expand(bool),
    Bookmarks(Arc<[Arc<Path>]>, bool),
    Copy(Arc<[Item]>, CopyMode),
    Reveal(Item),
}

pub(in crate::standalone::explorer) type FileMenu = ContextMenu<FileAction>;

impl Explorer {
    pub(in crate::standalone) fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    fn file_menu(
        &self,
        target: &Item,
        in_files: bool,
        at: Point<Pixels>,
        can_split: bool,
        new_note: String,
    ) -> FileMenu {
        let selection: Arc<[Item]> = if in_files {
            self.tree.group(target).into()
        } else {
            Arc::from([target.clone()])
        };
        let group = selection.len() > 1;
        let scope = file_menu::Selection::new(target.kind, selection.len());
        let root = target.path.as_os_str().is_empty();
        let mut open = Vec::new();
        if !group && target.kind.opens() {
            open.push(
                MenuItem::action("Open", FileAction::Open(target.clone(), in_files))
                    .icon(icons::FILE_TEXT)
                    .shortcut("↵"),
            );
            open.push(
                MenuItem::action(
                    "Open in new tab",
                    FileAction::OpenNewTab(target.clone(), in_files),
                )
                .icon(icons::PLUS)
                .shortcut("⌥↵"),
            );
            open.push(
                MenuItem::action("Open in new pane", FileAction::OpenNewPane(target.clone()))
                    .icon(icons::NEW_PANE)
                    .disabled(!can_split),
            );
        }
        if !group && matches!(target.kind, Kind::Pdf | Kind::PdfNotes) {
            open.push(
                MenuItem::action("Add note", FileAction::AddNote(target.clone()))
                    .icon(icons::FILE_PLUS),
            );
        } else if !group && target.kind.branch() {
            open.push(
                MenuItem::action(
                    "New note",
                    FileAction::New(NewKind::Note, target.path.clone()),
                )
                .icon(icons::FILE_PLUS)
                .shortcut(new_note),
            );
            open.push(
                MenuItem::action(
                    "New folder",
                    FileAction::New(NewKind::Folder, target.path.clone()),
                )
                .icon(icons::FOLDER_PLUS)
                .shortcut("⇧⌘N"),
            );
            open.push(
                MenuItem::action(
                    "New canvas",
                    FileAction::New(NewKind::Canvas, target.path.clone()),
                )
                .icon(icons::CANVAS),
            );
        }
        let copy = |mode| FileAction::Copy(selection.clone(), mode);
        let mut clipboard = vec![if root {
            MenuItem::action("Copy folder path", copy(CopyMode::Absolute)).icon(icons::COPY)
        } else {
            scope.copy(
                copy(CopyMode::Files),
                copy(CopyMode::Absolute),
                copy(CopyMode::Relative),
                in_files,
            )
        }];
        if !group && (target.kind.branch() || target.kind == Kind::Pdf) {
            clipboard.push(
                MenuItem::action("Paste", FileAction::Paste(target.clone()))
                    .icon(icons::PASTE)
                    .shortcut("⌘V"),
            );
        }
        let mut organize = Vec::new();
        if !root {
            if !group {
                clipboard.push(
                    file_menu::duplicate(FileAction::Duplicate(selection.clone())).shortcut("⌘D"),
                );
                organize.push(scope.rename(FileAction::Rename(target.clone())));
            }
            organize.push(scope.move_to(FileAction::Move(selection.clone())));
        }

        // Offer only changes this selection can make. In a mixed selection
        // count the files that will actually change, leaving folders alone.
        let mut locations = Vec::new();
        let (remove, add): (Vec<_>, Vec<_>) = selection
            .iter()
            .filter(|item| item.kind != Kind::Folder)
            .map(Item::physical)
            .partition(|path| self.bookmarks.contains(path));
        for (paths, add) in [(add, true), (remove, false)] {
            if !paths.is_empty() {
                let count = paths.len();
                locations.push(self.bookmark_item(
                    FileAction::Bookmarks(paths.into(), add),
                    add,
                    count,
                ));
            }
        }
        if !group {
            locations.push(file_menu::finder(FileAction::Reveal(target.clone())));
        }
        if group {
            // A batch only has Copy and Move, so keep them together.
            clipboard.append(&mut organize);
        }
        let trash = if root {
            Vec::new()
        } else {
            vec![scope.trash(FileAction::Trash(selection)).shortcut("⌘⌫")]
        };
        let rows = file_menu::groups([open, clipboard, organize, locations, trash]);
        ContextMenu::new(
            if group {
                "Selection options"
            } else if target.kind == Kind::Folder {
                "Folder options"
            } else {
                "File options"
            },
            at,
            rows,
        )
        .min_width(file_menu::MIN_WIDTH)
    }
}

impl AppView {
    pub(in crate::standalone::explorer) fn workspace_menu(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() || self.tasks.editing() {
            return;
        }
        if self.explorer.folder.is_none() {
            self.open(true, w, cx);
            return;
        }
        self.cancel_creation(w, cx);
        self.tasks.close_popup();
        let panel = &mut self.explorer;
        panel.cancel_open();
        w.focus(&panel.focus, cx);
        panel.keyboard = false;
        panel.new_actions = false;
        let mut rows = vec![MenuItem::message("Workspaces")];
        let mut forget = Vec::new();
        for entry in &panel.roots {
            let current = panel.root() == Some(&entry.path);
            let name = entry.name();
            let label = if panel
                .roots
                .iter()
                .any(|other| other.path != entry.path && other.name() == name)
            {
                format!(
                    "{}, {}",
                    name,
                    entry.path.parent().unwrap_or(&entry.path).display()
                )
            } else {
                name
            };
            if !current {
                forget.push(MenuItem::action(
                    label.clone(),
                    FileAction::ForgetWorkspace(entry.clone()),
                ));
            }
            rows.push(
                MenuItem::action(label, FileAction::SelectWorkspace(entry.clone()))
                    .radio(current)
                    .disabled(current),
            );
        }
        rows.push(MenuItem::separator());
        rows.push(
            MenuItem::action("Switch workspace…", FileAction::OpenWorkspace)
                .shortcut("⌥⌘O")
                .icon(icons::FOLDER_OPEN),
        );
        rows.push(
            MenuItem::action("Open folder with current tabs…", FileAction::BrowseFolder)
                .shortcut("⇧⌘O"),
        );
        if !forget.is_empty() {
            rows.push(MenuItem::submenu("Remove from recent workspaces", forget));
        }
        let left = px(RAIL + FRAME + INSET);
        let x = if panel.right {
            w.viewport_size().width - left
        } else {
            left
        };
        let menu = FileMenu::new("Switch workspace", point(x, px(49.)), rows);
        panel.menu = Some(if panel.right { menu.align_end() } else { menu });
        cx.notify();
    }
    pub(in crate::standalone::explorer) fn sort_menu(
        &mut self,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() || self.tasks.editing() {
            return;
        }
        self.cancel_creation(w, cx);
        self.tasks.close_popup();
        let panel = &mut self.explorer;
        panel.cancel_open();
        w.focus(&panel.focus, cx);
        panel.keyboard = false;
        let tree = &panel.tree;
        let expand = !tree.all_expanded();
        let rows = vec![
            MenuItem::action("Name", FileAction::SortType(false)).radio(!tree.by_type),
            MenuItem::action("Type, then name", FileAction::SortType(true)).radio(tree.by_type),
            MenuItem::separator(),
            MenuItem::action("A to Z", FileAction::Descending(false)).radio(!tree.descending),
            MenuItem::action("Z to A", FileAction::Descending(true)).radio(tree.descending),
            MenuItem::separator(),
            MenuItem::action(
                if expand {
                    "Expand all folders"
                } else {
                    "Collapse all folders"
                },
                FileAction::Expand(expand),
            )
            .icon(if expand {
                icons::EXPAND_ALL
            } else {
                icons::CHEVRONS_CLOSE
            }),
        ];
        panel.menu = Some(
            FileMenu::new("Sort files", point(position.x, px(49.)), rows)
                .initial_selection(usize::from(tree.by_type))
                .align_end(),
        );
        cx.notify();
    }

    pub(in crate::standalone::explorer) fn show_context(
        &mut self,
        target: Item,
        in_files: bool,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.explorer.opening.is_some() || self.tasks.editing() {
            return;
        }
        self.cancel_creation(w, cx);
        self.tasks.close_popup();
        let panel = &mut self.explorer;
        if in_files && !panel.tree.context_target(&target) {
            return;
        }
        panel.cancel_open();
        w.focus(&panel.focus, cx);
        panel.new_actions = false;
        panel.keyboard = false;
        panel.menu = Some(panel.file_menu(
            &target,
            in_files,
            position,
            !self.tasks.shown && self.tabs.can_split(),
            self.chrome.bindings.label(&menus::NewNote),
        ));
        cx.notify();
    }

    pub(in crate::standalone) fn file_options(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let panel = &self.explorer;
        if panel.folder.is_none() || !panel.tree_has_focus(w) {
            return;
        }
        let target = panel
            .tree
            .selected_item()
            .cloned()
            .unwrap_or_else(actions::root_item);
        let row = panel.tree.position(&target.path).unwrap_or_default();
        let scroll = panel.scroll.0.borrow().base_handle.clone();
        let y = scroll.bounds().top() + scroll.offset().y + px(ROW * (row + 1) as f32);
        self.show_context(
            target,
            true,
            point(scroll.bounds().left() + px(26.), y),
            w,
            cx,
        );
    }

    pub(in crate::standalone::explorer) fn context_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        FileMenu::key(self, e, w, cx)
    }
}

impl MenuHost<FileAction> for AppView {
    fn active_menu(&mut self) -> Option<&mut FileMenu> {
        self.explorer.menu.as_mut()
    }

    fn finish_menu(&mut self, choice: Option<FileAction>, w: &mut Window, cx: &mut Context<Self>) {
        self.explorer.menu = None;
        let Some(choice) = choice else { return };
        match choice {
            FileAction::SelectWorkspace(root) => {
                self.request_switch(root.path.clone(), Some(root), w, cx)
            }
            FileAction::ForgetWorkspace(root) => self.explorer.forget_root(&root),
            FileAction::OpenWorkspace => self.choose_workspace(w, cx),
            FileAction::BrowseFolder => self.open(true, w, cx),
            FileAction::SortType(by_type) => {
                self.explorer.tree.by_type = by_type;
                self.explorer.remember_layout();
                self.project(cx);
            }
            FileAction::Descending(descending) => {
                self.explorer.tree.descending = descending;
                self.explorer.remember_layout();
                self.project(cx);
            }
            FileAction::Expand(expand) => self.expand_all(expand, w, cx),
            FileAction::New(kind, folder) => self.start_create(kind, &folder, w, cx),
            FileAction::AddNote(item) => self.start_pdf_note(item, w, cx),
            FileAction::OpenNewPane(item) => {
                self.open_note_in_pane(&item, self.next_pane_index(), w, cx)
            }
            FileAction::OpenNewTab(item, reveal) => {
                self.open_another_tab(item.physical(), reveal, item.inode, w, cx)
            }
            FileAction::Open(item, reveal) => {
                self.request_chosen_note(item.physical(), reveal, item.inode, None, w, cx)
            }
            FileAction::Bookmarks(paths, add) => self.change_bookmarks(paths.to_vec(), add, w, cx),
            FileAction::Rename(item) => self.start_rename(item, w, cx),
            FileAction::Move(items) => self.pick_item(items.to_vec(), w, cx),
            FileAction::Copy(items, mode) => self.copy_selection(items.to_vec(), mode, cx),
            FileAction::Paste(item) => self.paste_files(Some(&item), w, cx),
            FileAction::Duplicate(items) => self.duplicate(items.to_vec(), w, cx),
            FileAction::Reveal(item) => self.show_in_finder(&item, cx),
            FileAction::Trash(items) => self.confirm_trash(items.to_vec(), w, cx),
        }
        cx.notify();
    }
}
