//! Ephemeral menus and local image view. Both keep focus in the document,
//! so closing them never inserts a character or moves a selection.
use super::*;
use crate::{
    markdown::{Kind, table::Cells},
    ui::{
        context_menu::{ContextMenu, MenuHost, MenuItem},
        icons,
    },
};

mod items;

#[derive(Clone)]
enum Action {
    Activate(Control),
    Select(usize),
    EditTarget(usize),
    Reload(usize),
    Copy(usize),
    CopyImage(usize),
    CopyCells(Cells),
    Grid(usize, Command),
    Edit(Command),
    Extract(Selection),
    Shortcut(&'static str),
}

type Item = MenuItem<Action>;

fn suggestion_row(
    item: resources::Suggestion,
    target: &crate::markdown::ResourceTarget<'_>,
) -> Item {
    use resources::{FileKind, SuggestionKind};

    // Display the readable filename, with its folder on a second line. Keep
    // the resolver's validated spelling intact for insertion and Undo.
    let action = Action::Edit(Command::CompleteResource {
        range: target.range.clone(),
        value: item.value,
    });
    match item.kind {
        SuggestionKind::File(file) => {
            let (folder, filename) = match item.label.rsplit_once('/') {
                Some(("Workspace root", name)) => ("./Workspace root", name),
                Some(parts) => parts,
                None => ("Workspace root", item.label.as_str()),
            };
            let (title, extension) = filename
                .rsplit_once('.')
                .filter(|(stem, _)| !stem.is_empty())
                .unwrap_or((filename, "File"));
            let (icon, kind) = match file {
                FileKind::Image => (icons::IMAGE, "Image"),
                FileKind::Note => (icons::FILE_TEXT, "Note"),
                FileKind::Pdf => (icons::FILE_TEXT, "PDF"),
                FileKind::Text => (icons::TEXT, "Text"),
            };
            Item::action(title.to_owned(), action)
                .icon(icon)
                .detail(folder.to_owned())
                .suggestion(extension.to_owned(), Some(kind))
        }
        SuggestionKind::Section { note, level, line } => {
            let title = if target.destination.is_empty() {
                item.label.strip_prefix("# ").unwrap_or(&item.label)
            } else {
                &item.label
            };
            Item::action(title.to_owned(), action)
                .icon(icons::HASH)
                .detail(format!("{note}, line {line}"))
                .suggestion(format!("H{level}"), None)
        }
    }
}

pub(in crate::surface) struct Menu {
    revision: Revision,
    pub(super) trigger: Option<Control>,
    picker: Option<Selection>,
    panel: ContextMenu<Action>,
}

impl Menu {
    fn new(revision: Revision, position: Point<Pixels>, rows: Vec<Item>) -> Self {
        Self {
            revision,
            trigger: None,
            picker: None,
            panel: ContextMenu::new("Editor options", position, rows),
        }
    }
}

impl PlainTextEditor {
    fn current_menu(&self) -> Option<&Menu> {
        self.text_menu
            .as_ref()
            .or_else(|| self.markdown.as_ref()?.interaction.menu.as_ref())
    }

    pub(in crate::surface) fn own_context_menu_open(&self) -> bool {
        self.current_menu().is_some_and(|m| m.picker.is_none())
    }

    /// The shell uses this to avoid routing application shortcuts through an
    /// open context menu. Completion pickers still allow typing.
    pub fn context_menu_open(&self, cx: &App) -> bool {
        self.own_context_menu_open()
            || (self.find_open
                && self
                    .query
                    .as_ref()
                    .is_some_and(|q| q.read(cx).current_menu().is_some()))
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::surface) fn menu_visible(&self) -> bool {
        self.current_menu().is_some()
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::surface) fn menu_scroll(&self) -> ScrollHandle {
        self.current_menu().unwrap().panel.scroll_handle()
    }

    #[cfg(feature = "markdown-check")]
    pub fn menu_row(&self, label: &str) -> Option<Bounds<Pixels>> {
        self.current_menu()?.panel.item_bounds(label)
    }

    fn text_options(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let mut rows = items::text(self);
        if self.field.is_none() && !self.is_source_field() {
            rows.extend([Item::separator(), items::find(cx)]);
        }
        self.text_menu = Some(Menu::new(self.input.session.snapshot().revision, p, rows));
        cx.notify();
    }

    pub(in crate::surface) fn context_click(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.input.held() {
            return;
        }
        self.stop_drag();
        self.focus(window, cx);
        let at = self.viewport.borrow().hit(e.position).offset.0;
        let hit = self.viewport.borrow().control_at(e.position);
        if self.is_source_mode() {
            if !self.input.range().contains(&at) {
                self.select_source(at..at, cx);
            }
            self.text_options(e.position, cx);
        } else if self.selected_cells_at(at) {
            self.options_at(at, e.position, cx);
        } else if let Some(hit) = hit {
            self.show_options(hit, e.position, cx);
        } else {
            if !self.input.range().contains(&at) {
                self.select_source(at..at, cx);
            }
            self.options_at(at, e.position, cx);
        }
        self.reveal = false;
    }

    pub(super) fn options_at(&mut self, at: usize, p: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(doc) = self.structure() else { return };
        let line = doc.line_at(at);
        let edit = !self.input.session.is_read_only();
        if self.selected_cells_at(at) {
            self.markdown.as_mut().unwrap().interaction.menu =
                Some(Menu::new(doc.revision, p, items::cells(edit)));
            cx.notify();
            return;
        }
        for &id in &doc.lines[line].spans {
            let span = &doc.spans[id];
            if span.range.contains(&at)
                && let Kind::Link { image, .. } = span.kind
            {
                self.show_options(
                    if image {
                        Control::Image(id)
                    } else {
                        Control::Link(id)
                    },
                    p,
                    cx,
                );
                return;
            }
        }
        let mut rows = items::text(self);
        if matches!(doc.lines[line].block, Block::Code(_)) {
            rows.push(
                Item::action("Copy code", Action::Activate(Control::Copy(line)))
                    .icon(icons::CODE)
                    .shortcut("⌥⌘C"),
            );
        }
        if edit {
            rows.extend([Item::separator(), items::formatting(cx)]);
        }
        if let Some((table, row, col)) = doc.table_at(at) {
            rows.push(Item::separator());
            rows.push(
                Item::action(
                    "Copy table",
                    Action::CopyCells(Cells {
                        anchor: table.content(&doc, table.lines.start, 0).start,
                        head: table
                            .content(&doc, table.last_row(), table.alignments.len() - 1)
                            .start,
                    }),
                )
                .icon(icons::COPY),
            );
            if edit {
                rows.push(
                    Item::action("Delete table", Action::Edit(Command::DeleteTable))
                        .icon(icons::TRASH)
                        .danger(),
                );
                rows.push(
                    Item::submenu("Row options", items::grid(&doc, row, None))
                        .icon(icons::TABLE_ROW_ADD),
                );
                rows.push(
                    Item::submenu("Column options", items::grid(&doc, row, Some(col)))
                        .icon(icons::TABLE_COLUMN_ADD),
                );
            }
        }
        rows.extend([Item::separator(), items::find(cx)]);
        self.markdown.as_mut().unwrap().interaction.menu = Some(Menu::new(doc.revision, p, rows));
        cx.notify();
    }

    pub(super) fn show_options(
        &mut self,
        control: Control,
        p: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let Some(doc) = &state.doc else { return };
        if !doc.matches(&self.input.session.snapshot()) || self.input.held() {
            return;
        }
        let edit = !self.input.session.is_read_only();
        let mut rows = vec![];
        use Control::*;
        match control {
            Row(line) if edit => rows = items::grid(doc, line, None),
            Column(line, col) if edit => rows = items::grid(doc, line, Some(col)),
            Row(_) | Column(..) => return,
            Image(id) => {
                let loaded = state.cache.borrow_mut().assets.resolve(doc, id).is_some();
                if loaded {
                    rows.push(
                        Item::action("View image", Action::Activate(control)).icon(icons::EYE),
                    );
                }
                rows.push(
                    Item::action("Edit image source", Action::Select(id)).icon(icons::PENCIL),
                );
                rows.push(Item::action("Copy image path", Action::Copy(id)).icon(icons::COPY));
                if loaded {
                    rows.push(Item::action("Copy image", Action::CopyImage(id)).icon(icons::IMAGE));
                }
                if loader::image_path(doc, id, &state.cache.borrow().assets.directory).is_ok() {
                    rows.push(
                        Item::action("Reload image", Action::Reload(id)).icon(icons::REFRESH),
                    );
                }
                if edit {
                    rows.push(Item::separator());
                    rows.push(
                        Item::action("Change image path", Action::EditTarget(id))
                            .icon(icons::FOLDER_OPEN),
                    );
                    rows.push(
                        Item::action("Remove image", Action::Edit(Command::RemoveImage(id)))
                            .icon(icons::TRASH)
                            .danger(),
                    );
                }
            }
            Link(id) | RawLink(id) => {
                let label = match doc.resource_target(id, &[]) {
                    Some(t) => match state
                        .cache
                        .borrow()
                        .assets
                        .link_style(t.destination, t.wiki)
                    {
                        Some(crate::markdown::Style::Ambiguous) => "Ambiguous link",
                        Some(crate::markdown::Style::Unresolved) => "Unresolved link",
                        _ => "Follow link",
                    },
                    None => "Follow link",
                };
                rows.push(Item::action(label, Action::Activate(control)).icon(icons::ARROW_RIGHT));
                rows.push(Item::action("Edit link source", Action::Select(id)).icon(icons::PENCIL));
                rows.push(Item::action("Copy destination", Action::Copy(id)).icon(icons::COPY));
                if edit {
                    rows.push(
                        Item::action("Change destination", Action::EditTarget(id))
                            .icon(icons::LINK),
                    );
                }
            }
            Task(_) if !edit => return,
            _ => {
                let (label, icon) = match control {
                    Task(_) => ("Toggle task", icons::CHECKBOX),
                    Fold(_) => ("Toggle section", icons::CHEVRON),
                    Copy(_) => ("Copy code", icons::COPY),
                    Math(_) => ("Show equation source", icons::CODE),
                    Callout(_) => ("Show callout source", icons::CODE),
                    _ => ("Show source", icons::CODE),
                };
                rows.push(Item::action(label, Action::Activate(control)).icon(icon));
            }
        }
        if rows.is_empty() {
            return;
        }
        let name = control
            .grip_name(doc)
            .unwrap_or_else(|| "Editor options".to_owned());
        state.interaction.menu = Some(Menu {
            trigger: control.is_grip().then_some(control),
            revision: doc.revision,
            picker: None,
            panel: ContextMenu::new(name, p, rows),
        });
        cx.notify();
    }
}

impl MenuHost<Action> for PlainTextEditor {
    fn active_menu(&mut self) -> Option<&mut ContextMenu<Action>> {
        let menu = self
            .text_menu
            .as_mut()
            .or_else(|| self.markdown.as_mut()?.interaction.menu.as_mut())?;
        Some(&mut menu.panel)
    }

    fn finish_menu(&mut self, action: Option<Action>, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.text_menu.take().or_else(|| {
            let interaction = &mut self.markdown.as_mut()?.interaction;
            interaction.query = None;
            interaction.menu.take()
        });
        let (Some(menu), Some(action)) = (menu, action) else {
            return;
        };
        let snapshot = self.input.session.snapshot();
        if self.input.held()
            || menu.revision != snapshot.revision
            || menu.picker.is_some_and(|s| {
                s != self.input.session.selection() || self.input.session.selections().is_multiple()
            })
        {
            return;
        }
        if let Some(state) = self.markdown.as_mut() {
            state.interaction.clear();
        }
        if let Action::Shortcut(key) = action {
            return self.menu_key(key, window, cx);
        }
        if let Action::Extract(selection) = action {
            if self.can_extract_text() && self.input.session.selection() == selection {
                cx.emit(crate::surface::ExtractRequested {
                    revision: snapshot.revision,
                    selection,
                });
            }
            return;
        }
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let Some(doc) = state.doc.clone().filter(|d| d.matches(&snapshot)) else {
            return;
        };
        match action {
            Action::Activate(control) => self.activate_control(control, menu.panel.position(), cx),
            Action::Select(id) => self.select_source(doc.spans[id].range.clone(), cx),
            Action::Reload(id) => {
                let path = loader::image_path(&doc, id, &state.cache.borrow().assets.directory);
                if let Ok(path) = path {
                    state.cache.borrow_mut().assets.forget_image(&path);
                    state.invalidate(&self.list);
                    self.refresh_resources(Default::default(), cx);
                }
            }
            Action::EditTarget(id) if !self.input.session.is_read_only() => {
                if let Some(target) = doc.resource_target(id, &[]) {
                    self.select_source(target.range, cx);
                    self.suggest_resources(true, cx);
                }
            }
            Action::CopyImage(id) => self.copy_image(id, cx),
            Action::Copy(id) => {
                if let Kind::Link { destination, .. } = &doc.spans[id].kind {
                    state.copied_line = None;
                    cx.write_to_clipboard(ClipboardItem::new_string(destination.clone()));
                }
            }
            Action::CopyCells(cells) => {
                self.copy_cells(&doc, cells, cx);
            }
            Action::Grid(at, command) if !self.input.session.is_read_only() => {
                let result =
                    crate::markdown::execute_table_at(&mut self.input.session, &doc, at, command);
                self.changed(snapshot, result, cx);
            }
            Action::Edit(command) if !self.input.session.is_read_only() => {
                self.markdown_command(command, cx);
            }
            _ => {}
        }
    }
}

impl PlainTextEditor {
    pub(in crate::surface) fn overlay_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.input.held() {
            return false;
        }
        if let Some(state) = &mut self.markdown {
            if state.interaction.viewer.is_some() {
                return self.viewer_key(&e.keystroke, cx);
            }
            if e.keystroke.key == "escape" && state.interaction.pending_viewer.take().is_some() {
                return true;
            }
            if state.interaction.menu.is_none()
                && state.interaction.query.take().is_some()
                && e.keystroke.key == "escape"
            {
                return true;
            }
        }
        if ContextMenu::key(self, e, window, cx) {
            return true;
        }
        if self.is_source_mode() && e.keystroke.key == "f10" && e.keystroke.modifiers.shift {
            let head = self.input.session.selection().head;
            let position = self.viewport.borrow().position(head).unwrap_or_default();
            self.text_options(position + point(px(0.), px(24.)), cx);
            return true;
        }
        false
    }

    pub(in crate::surface) fn overlays(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(menu) = &self.text_menu {
            let dark = match &self.field {
                Some(LineField::Name { dark, .. }) => *dark,
                Some(LineField::Find(owner)) => owner
                    .upgrade()
                    .and_then(|e| e.read(cx).markdown.as_ref().map(|s| s.palette.dark)),
                None => self.markdown.as_ref().map(|s| s.palette.dark),
            };
            let palette = ui::Palette::resolve(dark, window.appearance());
            return Some(
                menu.panel
                    .render_with_palette(palette, &self.focus, window, cx),
            );
        }
        let state = self.markdown.as_ref()?;
        if let Some(viewer) = &state.interaction.viewer {
            let pane = self
                .viewport
                .borrow()
                .bounds
                .map_or(window.viewport_size(), |b| b.size);
            return Some(viewer.element(pane, state.palette, cx));
        }
        if let Some(menu) = state.interaction.menu.as_ref() {
            return Some(
                menu.panel
                    .render(state.palette.dark, &self.focus, window, cx),
            );
        }
        state.link_hint(self.viewport.borrow().bounds?)
    }

    pub(super) fn dismiss(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.markdown.as_mut() {
            state.interaction.query = None;
            state.interaction.menu = None;
            state.interaction.viewer = None;
            state.interaction.pending_viewer = None;
            state.interaction.copy_image = None;
            cx.notify();
        }
    }

    pub(super) fn edit_viewer_source(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let Some(viewer) = state.interaction.viewer.take() else {
            return;
        };
        if let Some(doc) = &state.doc
            && doc.matches(&self.input.session.snapshot())
        {
            let range = doc.spans[viewer.id].range.clone();
            self.select_source(range, cx);
        }
        cx.notify();
    }

    pub(super) fn suggest_resources(&mut self, explicit: bool, cx: &mut Context<Self>) -> bool {
        if self.is_source_mode()
            || self.input.held()
            || self.find_open
            || self.input.session.is_read_only()
            || self.input.session.selections().is_multiple()
        {
            return false;
        }
        let Some(doc) = self.structure() else {
            return false;
        };
        let selection = self.input.session.selection();
        let Some(target) = doc.resource_at(selection).filter(|r| r.inside) else {
            return false;
        };
        if !explicit && target.image && !target.wiki && target.destination.is_empty() {
            return false;
        }
        if !explicit && target.destination.contains(':') {
            return false;
        }
        let state = self.markdown.as_mut().unwrap();
        let scoped = state.cache.borrow().assets.directory.scope.is_some();
        let scan = resources::Scan::for_target(&target, scoped);
        state.interaction.clear();
        state.interaction.query = Some((doc.revision, selection, explicit));
        if explicit
            || !state
                .resource_scan
                .as_ref()
                .is_some_and(|(current, _)| current == &scan)
        {
            self.refresh_resources(scan, cx);
        }
        self.update_suggestions(cx);
        true
    }

    pub(super) fn update_suggestions(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let Some((revision, selection, explicit)) = state.interaction.query else {
            return;
        };
        let Some(doc) = &state.doc else {
            return;
        };
        if selection != self.input.session.selection()
            || self.input.session.selections().is_multiple()
            || revision != doc.revision
            || !doc.matches(&self.input.session.snapshot())
            || self.input.held()
            || self.input.session.is_read_only()
            || self.find_open
        {
            return;
        }
        let Some(target) = doc.resource_at(selection).filter(|r| r.inside) else {
            return;
        };
        let cache = state.cache.borrow();
        let results = resources::suggestions(doc, &target, &cache.assets);
        // The first redraw after typing still has the preceding viewport.
        // At end of line the new caret may be one character beyond it.
        let viewport = self.viewport.borrow();
        let anchor = viewport
            .position(selection.head)
            .or_else(|| viewport.position(TextPoint::new(target.range.start, Affinity::Right)))
            .or_else(|| viewport.position(TextPoint::new(target.syntax.start, Affinity::Right)))
            .unwrap_or_default();
        let mut rows: Vec<_> = results
            .into_iter()
            .map(|item| suggestion_row(item, &target))
            .collect();
        let fragment = target.destination.split_once('#').map(|(_, part)| part);
        let blocked = !target.image
            && target.destination.split_once('#').is_some_and(|(path, _)| {
                if path.is_empty() {
                    cache
                        .assets
                        .note_name
                        .as_deref()
                        .is_some_and(|p| !resources::allowed_sections(p))
                } else {
                    resources::relative(path, false)
                        .is_some_and(|p| !resources::allowed_sections(&p))
                }
            });
        // A typed workspace wiki link keeps the panel open when the last
        // match disappears, so the user can refine it without reopening it.
        let typed_wiki =
            target.wiki && cache.assets.directory.scope.is_some() && !target.destination.is_empty();
        if rows.is_empty() && (explicit || blocked || typed_wiki) {
            let (title, detail) = if blocked {
                (
                    "Section links unavailable",
                    "Rename the note to remove invalid filename characters.",
                )
            } else if fragment.is_some() && cache.assets.directory.loading_workspace {
                (
                    "Finding sections…",
                    "Looking up headings in matching notes.",
                )
            } else if fragment.is_some() {
                (
                    "No matches found",
                    "Type a heading after #, or try another note.",
                )
            } else if target.image {
                ("No matches found", "Try a different image name or path.")
            } else {
                ("No matches found", "Try a different note name or path.")
            };
            rows.push(Item::message(title).icon(icons::SEARCH).detail(detail));
        }
        state.interaction.menu = if rows.is_empty() {
            None
        } else {
            let query = if target.wiki && fragment.is_none() {
                target.destination.to_owned()
            } else {
                percent_encoding::percent_decode_str(fragment.unwrap_or(target.destination))
                    .decode_utf8_lossy()
                    .into_owned()
            };
            let hint = (!target.image && fragment.is_none()).then_some("Type # to find a section");
            let mut panel = ContextMenu::new(
                "Link and image suggestions",
                anchor + point(px(0.), px(28.)),
                rows,
            )
            .picker()
            .picker_query(query, hint);
            if let Some(old) = state
                .interaction
                .menu
                .as_ref()
                .filter(|m| m.picker.is_some())
            {
                panel.retain_selection(&old.panel);
            }
            Some(Menu {
                panel,
                revision,
                picker: Some(selection),
                trigger: None,
            })
        };
        cx.notify();
    }
}

impl State {
    pub(in crate::surface) fn validate_picker(
        &mut self,
        input: &TextInput,
        focused: bool,
        viewport: &Viewport,
    ) {
        let Some((revision, selection, _)) = self.interaction.query else {
            return;
        };
        if !focused
            || input.held()
            || input.session.is_read_only()
            || input.session.selections().is_multiple()
            || input.session.snapshot().revision != revision
            || input.session.selection() != selection
        {
            self.interaction.clear();
        } else if let Some(menu) = &mut self.interaction.menu
            && let Some(at) = viewport.position(selection.head)
        {
            menu.panel.reposition(at + point(px(0.), px(28.)));
        }
    }
}
