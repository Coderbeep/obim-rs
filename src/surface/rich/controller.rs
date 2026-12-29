use super::*;
use std::path::PathBuf;

impl PlainTextEditor {
    /// Handle a native menu command through the active text field.
    pub fn menu_key(
        &mut self,
        shortcut: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = KeyDownEvent {
            keystroke: Keystroke::parse(shortcut).expect("editor menu shortcut"),
            is_held: false,
            prefer_character_input: false,
        };
        if self.find_open
            && let Some(query) = &self.query
            && query.read(cx).focus.is_focused(window)
        {
            query.update(cx, |q, cx| q.key(&key, window, cx));
        } else {
            self.key(&key, window, cx)
        }
    }
    /// Mount the Markdown presentation over one ordinary source session.
    pub fn markdown(
        session: Session,
        base: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut editor = Self::new(session, window, cx);
        let handle = cx.weak_entity();
        let subscription = window.observe_window_appearance(move |_, cx| {
            let _ = handle.update(cx, |_, cx| cx.notify());
        });
        cx.on_release_in(window, |editor, window, _| {
            if let Some(state) = &editor.markdown {
                let mut cache = state.cache.borrow_mut();
                cache.assets.viewer_image(None);
                cache.assets.reset();
                cache.assets.finish_frame(window);
            }
        })
        .detach();
        // Keep the editor font when large documents fall back to plain layout.
        editor.cache.borrow_mut().family = Some(paragraph::editor_font());
        editor.markdown = Some(State::new(base, subscription));
        editor.sync_frontmatter();
        editor.refresh_resources(Default::default(), cx);
        editor
    }
    /// Logical gutter for host controls that line up with the Markdown body.
    pub fn markdown_page_inset(width: f32) -> f32 {
        pan::page_inset(width)
    }

    /// The end inset includes the stable scrollbar gutter.
    pub fn markdown_end_inset(width: f32) -> f32 {
        pan::page_inset(width) + pan::scrollbar_gutter(width)
    }

    /// Keep adjacent note controls on the same paper as the editor.
    pub fn markdown_paper(dark: bool) -> u32 {
        if dark { DARK.paper } else { LIGHT.paper }
    }

    /// None follows the platform. This never changes the source revision.
    pub fn set_dark_mode(&mut self, dark: Option<bool>, cx: &mut Context<Self>) {
        if let Some(LineField::Name { dark: theme, .. }) = &mut self.field {
            *theme = dark;
            cx.notify();
        }
        if let Some(state) = &mut self.markdown {
            state.appearance = dark;
            cx.notify()
        }
    }
    /// The standalone host can supply the filename as well as the root.
    /// An explicit link to this file gets headings from its current buffer.
    pub fn set_note_path(&mut self, path: Option<&std::path::Path>, cx: &mut Context<Self>) {
        let base = path
            .and_then(|p| p.parent())
            .and_then(|p| p.canonicalize().ok());
        let name = path
            .and_then(|p| p.file_name()?.to_str())
            .map(str::to_owned);
        if let Some(state) = &self.markdown {
            let same = {
                let cache = state.cache.borrow();
                cache.assets.base == base && cache.assets.note_name == name
            };
            if same {
                // A normal Save should not evict loaded images and diagrams.
                self.refresh_resources(Default::default(), cx);
                return;
            }
        }
        self.set_resource_base(base, cx);
        let json = path.is_some_and(|path| {
            crate::file_type::FileType::of(path) == crate::file_type::FileType::Json
        });
        if let Some(state) = &mut self.markdown {
            state.cache.borrow_mut().assets.note_name = name;
            if state.json.is_some() || json {
                state.json = json.then(json_tools::Tools::default);
                state.folds = Rc::default();
            }
        }
        if json {
            self.set_mode(EditorMode::PlainText, cx);
        }
    }

    pub fn set_resource_base(&mut self, base: Option<PathBuf>, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.markdown {
            {
                let mut cache = state.cache.borrow_mut();
                cache.assets.reset();
                cache.assets.base = base.and_then(|p| p.canonicalize().ok());
                cache.assets.note_name = None;
                cache.assets.directory = Default::default();
            }
            state.invalidate(&self.list);
            state.interaction.clear();
            // Cancel the previous path now. Restoring a workspace can create
            // many editors at once. Only scan siblings when a tab is shown.
            state.resource_scan = None;
            cx.notify();
        }
    }

    pub(in crate::surface) fn ensure_resource_scan(&mut self, cx: &mut Context<Self>) {
        if self.markdown.as_ref().is_some_and(|state| {
            state.resource_scan.is_none() && state.cache.borrow().assets.base.is_some()
        }) {
            self.refresh_resources(Default::default(), cx);
        }
    }

    pub fn is_source_mode(&self) -> bool {
        self.markdown
            .as_ref()
            .is_none_or(|s| s.mode != EditorMode::Markdown || s.large)
    }
    pub fn mode(&self) -> EditorMode {
        self.markdown
            .as_ref()
            .map_or(EditorMode::PlainText, |s| s.mode)
    }
    pub fn set_mode(&mut self, mode: EditorMode, cx: &mut Context<Self>) {
        if self.mode() == mode
            || self.input.held()
            || self.markdown.is_none()
            || mode != EditorMode::PlainText && self.is_json()
        {
            return;
        }
        self.stop_drag();
        self.input.session.close_history_group();
        if let Some(state) = &mut self.markdown {
            // Preview and source share the same Markdown offsets. Switching
            // presentation must not discard an already submitted file drop.
            if mode == EditorMode::PlainText {
                state.imports = imports::Queue::default();
            }
            state.file_hover = None;
            state.edge = None;
            state.cells = None;
            state.held = None;
            state.copied = None;
            if mode == EditorMode::PlainText || state.mode == EditorMode::PlainText {
                state.doc = None;
                state.folds = Rc::default();
                state.cache.borrow_mut().assets.reset();
            }
            state.mode = mode;
            state.invalidate(&self.list);
            self.reveal = true;
            self.preferred_x = None;
            self.sync_frontmatter();
            cx.notify();
        }
    }
    pub fn toggle_source(&mut self, cx: &mut Context<Self>) {
        match self.mode() {
            EditorMode::Markdown => self.set_mode(EditorMode::Source, cx),
            EditorMode::Source => self.set_mode(EditorMode::Markdown, cx),
            EditorMode::PlainText => {}
        }
    }
    /// Share the mounted editor's revision-specific parse with host views.
    /// Plain text and the large-document fallback have no Markdown widgets.
    pub fn markdown_snapshot(&mut self) -> Option<Rc<Markdown>> {
        if self.mode() == EditorMode::PlainText {
            return None;
        }
        self.structure()
    }

    pub(super) fn structure(&mut self) -> Option<Rc<Markdown>> {
        let state = self.markdown.as_mut()?;
        state.synchronize(&self.input.session.snapshot(), &self.list)
    }
    /// Apply the exact transaction that was previewed in a fork of this revision.
    pub fn apply_markdown_preview(&mut self, tx: Transaction, link: bool, cx: &mut Context<Self>) {
        if self.input.held()
            || self.input.marked().is_some()
            || self.input.session.selections().is_multiple()
        {
            return;
        }
        let before = self.input.session.snapshot();
        let result = self.input.session.apply(tx).map(Some);
        let suggest = link && result.is_ok();
        self.changed(before, result, cx);
        if suggest {
            self.suggest_resources(false, cx);
        }
    }

    pub fn markdown_command(&mut self, command: Command, cx: &mut Context<Self>) -> bool {
        if self.input.held() {
            return false;
        }
        if matches!(command, Command::Enter | Command::SoftBreak) && self.details_input("\n", cx) {
            return true;
        }
        let Some(doc) = self.structure() else {
            return false;
        };
        let before = self.input.session.snapshot();
        self.input.commit_composition();
        let grid_paste = matches!(
            command,
            Command::PasteCells(..) | Command::PastePlainCells(..)
        );
        let suggest = matches!(
            command,
            Command::Delete { .. } | Command::Link | Command::Image
        );
        let result = crate::markdown::execute(&mut self.input.session, &doc, command);
        if grid_paste && matches!(result, Err(EditorError::Overflow)) {
            self.error =
                "Too much text for the selected cells. Paste into one cell or outside the table."
                    .into();
            cx.notify();
            return true;
        }
        self.changed(before, result, cx);
        if suggest {
            self.suggest_resources(false, cx);
        }
        true
    }
    /// Called only on ordinary, unmarked commits. Native IME replacements and
    /// accessibility SetValue continue to carry their explicit UTF-16 ranges.
    pub(in crate::surface) fn markdown_input(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.markdown.is_none() || self.input.held() {
            return false;
        }
        if self.details_input(text, cx) {
            return true;
        }
        if !self.is_source_mode() {
            let range = self.input.range();
            if !self.input.session.selections().all_empty() && matches!(text, "*" | "\x60") {
                return self.markdown_command(
                    if text == "*" {
                        Command::Italic
                    } else {
                        Command::InlineCode
                    },
                    cx,
                );
            }
            if let Some(doc) = self.structure() {
                let item = &doc.lines[doc.line_at(range.start)].item;
                let number = item.as_ref().is_some_and(|item| {
                    item.number.is_some() && item.marker.contains(&range.start)
                });
                let edge = self.markdown.as_ref().and_then(|state| state.edge);
                if self.input.session.selections().is_multiple()
                    || number
                    || edge.is_some()
                    || doc.table_at(range.start).is_some()
                {
                    let before = self.input.session.snapshot();
                    let command = if let Some(below) = edge {
                        Command::ParagraphAtEdge {
                            below,
                            text: text.into(),
                        }
                    } else {
                        Command::Type(text.into())
                    };
                    let result = self
                        .input
                        .type_markdown(&doc, command, std::time::Instant::now());
                    self.changed(before, result, cx);
                    self.suggest_resources(false, cx);
                    return true;
                }
            }
        }
        let before = self.input.session.snapshot();
        let result = self
            .input
            .type_text(text, std::time::Instant::now())
            .map(Some);
        self.changed(before, result, cx);
        self.suggest_resources(false, cx);
        true
    }

    pub(in crate::surface) fn markdown_key(
        &mut self,
        e: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.markdown.is_none() || self.input.held() {
            return false;
        }
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        if m.platform && key == "/" {
            self.toggle_source(cx);
            return true;
        }
        let source = self.is_source_mode();
        if self.mode() == EditorMode::PlainText {
            let cmd = match (key, m.platform, m.control, m.alt) {
                ("c" | "x", true, false, false) => return self.copy_selection(key == "x", cx),
                ("enter", false, false, false) => Command::Enter,
                ("tab", false, false, false) => {
                    if m.shift {
                        Command::Outdent
                    } else {
                        Command::Indent
                    }
                }
                ("]", true, false, false) => Command::Indent,
                ("[", true, false, false) => Command::Outdent,
                ("backspace" | "delete", false, false, false) => Command::Delete {
                    right: key == "delete",
                },
                _ => return false,
            };
            return self.markdown_command(cmd, cx);
        }
        if m.platform && m.alt && matches!(key, "up" | "down") {
            let Some(doc) = self.structure() else {
                return false;
            };
            let line = doc.line_at(self.input.session.selection().head.offset.0);
            let target = if key == "up" {
                doc.outline().rev().find(|h| h.lines.end <= line)
            } else {
                doc.outline().find(|h| h.lines.start > line)
            };
            if let Some(heading) = target {
                self.go_to_offset(heading.label.start, cx);
            }
            return true;
        }
        if !source
            && m.platform
            && key == "a"
            && !self.input.session.selections().is_multiple()
            && let Some(doc) = self.structure()
            && let Some((table, row, col)) = doc.table_at(self.input.range().start)
        {
            let cell = table.content(&doc, row, col);
            if self.input.range().end <= cell.end
                && self.markdown.as_ref().is_none_or(|s| s.edge.is_none())
            {
                let r = self
                    .input
                    .session
                    .select(doc.revision, Selection::range(cell.start, cell.end));
                self.finish(r, cx);
                return true;
            }
        }
        if !source
            && let Some(below) = self.markdown.as_ref().and_then(|state| state.edge)
            && !m.platform
            && matches!(
                key,
                "left" | "right" | "up" | "down" | "backspace" | "delete" | "enter"
            )
        {
            if key == "enter" {
                return self.markdown_command(
                    Command::ParagraphAtEdge {
                        below,
                        text: String::new(),
                    },
                    cx,
                );
            }
            if matches!(key, "backspace" | "delete") || matches!(key, "down" | "right") == below {
                return true;
            }
            if let Some(doc) = self.structure() {
                let at = if below { doc.source.len() } else { 0 };
                let line = doc.line_at(at);
                if let Block::Table(id) = doc.lines[line].block {
                    let table = &doc.tables[id];
                    let line = if line == table.delimiter() {
                        table.lines.start
                    } else {
                        line
                    };
                    let target = if below {
                        table.content(&doc, line, table.alignments.len() - 1).end
                    } else {
                        table.content(&doc, line, 0).start
                    };
                    let result = self.input.select(target, m.shift);
                    self.finish(result, cx);
                    return true;
                }
            }
        }
        let cmd = if m.platform {
            match (key, m.shift, m.alt) {
                ("c", false, true) => {
                    if let Some(doc) = self.structure() {
                        let at = doc.line_at(self.input.session.selection().head.offset.0);
                        self.copy_code(at, cx);
                    }
                    return true;
                }
                ("b", false, false) => Command::Bold,
                ("i", false, false) => Command::Italic,
                ("e", false, false) => Command::InlineCode,
                ("k", false, false) => Command::Link,
                ("1" | "2" | "3" | "4" | "5" | "6", false, false) => {
                    Command::Heading(key.as_bytes()[0] - b'0')
                }
                ("7", true, _) | ("&", _, _) => Command::Numbered,
                ("8", true, _) | ("*", _, _) => Command::Bullet,
                ("9", true, _) | ("(", _, _) => Command::Task,
                ("e", true, _) => Command::CodeBlock,
                ("t", true, _) => Command::Table,
                ("m", true, _) => Command::Math,
                ("i", true, _) => Command::Image,
                ("q", false, true) => Command::Quote,
                ("-", true, _) | ("_", _, _) => Command::Divider,
                ("enter", true, false) => Command::ToggleSelectedTasks,
                ("]", _, _) => Command::Indent,
                ("[", _, _) => Command::Outdent,
                ("c" | "x", _, _) => return self.copy_selection(key == "x", cx),
                _ => return false,
            }
        } else if !m.control && !m.alt {
            match key {
                "enter" if !source => {
                    if m.shift {
                        Command::SoftBreak
                    } else {
                        Command::Enter
                    }
                }
                "enter" => {
                    self.insert_literal(crate::input::LiteralInput::LineBreak, cx);
                    return true;
                }
                "tab" if source => {
                    if !m.shift {
                        self.replace(None, "    ", cx)
                    }
                    return true;
                }
                "tab" => {
                    if m.shift {
                        Command::Outdent
                    } else {
                        Command::Indent
                    }
                }
                "left" | "right" if !source && (m.shift || self.input.range().is_empty()) => {
                    let right = key == "right";
                    let at = self.input.session.selection().head.offset.0;
                    if let Some(unit) = self.structure().and_then(|doc| doc.cell_unit(at, right)) {
                        let result = self
                            .input
                            .select(if right { unit.end } else { unit.start }, m.shift);
                        self.finish(result, cx);
                        return true;
                    }
                    return !m.shift && self.cross_cell(right, cx);
                }
                "backspace" | "delete" if !source => Command::Delete {
                    right: key == "delete",
                },
                _ => return false,
            }
        } else {
            return false;
        };

        self.markdown_command(cmd, cx)
    }
    /// Resolve clicks on release so ordinary drags across a collapsed
    /// equation keep the source anchor and direction.
    pub(in crate::surface) fn edit_block_preview(
        &mut self,
        p: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.markdown.as_ref().and_then(|state| state.doc.as_ref()) else {
            return;
        };
        if !doc.matches(&self.input.session.snapshot()) {
            return;
        }
        let Some(Control::Block(index)) = self.viewport.borrow().control_at(p) else {
            return;
        };
        self.reveal_block(&doc.clone(), index, cx);
    }

    pub(super) fn reveal_block(&mut self, doc: &Markdown, index: usize, cx: &mut Context<Self>) {
        if doc.lines[index].block == Block::Rule {
            self.go_to_offset(doc.lines[index].range.start, cx);
            return;
        }
        if let Block::Code(id) = doc.lines[index].block {
            if let Some(diagram) = doc.diagram(id) {
                let result = self.input.select(diagram.caret, false);
                self.finish(result, cx);
            }
            return;
        }
        let Block::Equation(id) = doc.lines[index].block else {
            return;
        };
        let Some(equation) = doc.equation(id) else {
            return;
        };
        let Range { start, end } = equation.selection;
        let result = self
            .input
            .session
            .select(doc.revision, Selection::range(start, end));
        self.finish(result, cx);
    }

    pub(super) fn copy_code(&mut self, line: usize, cx: &mut Context<Self>) {
        let Some(doc) = self.structure() else { return };
        let Some(Block::Code(id)) = doc.lines.get(line).map(|row| row.block) else {
            return;
        };
        let code = &doc.code[id];
        cx.write_to_clipboard(ClipboardItem::new_string(code.body.clone()));
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        state.copied_line = None;
        let task = cx.spawn(async move |handle, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = handle.update(cx, |editor, cx| {
                if let Some(state) = editor.markdown.as_mut() {
                    state.copied = None;
                    cx.notify();
                }
            });
        });
        state.copied = Some((doc.lines[code.lines.start].range.start, task));
        cx.notify();
    }

    pub(in crate::surface) fn markdown_click(
        &mut self,
        e: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.markdown.is_none() || e.modifiers.shift || self.input.held() {
            return false;
        }
        if self.press_control(e, cx) {
            return true;
        }
        if !e.modifiers.platform
            && let Some(below) = self.table_margin(e.position)
        {
            let at = if below {
                self.input.session.snapshot().len_bytes()
            } else {
                0
            };
            self.select_source(at..at, cx);
            self.markdown
                .as_mut()
                .unwrap()
                .set_edge(Some(below), &self.list);
            return true;
        }
        if e.click_count >= 2 {
            let hit = self.viewport.borrow().hit(e.position);
            let at = hit.offset.0;
            let Some(doc) = self.structure() else {
                return false;
            };
            let line = doc.line_at(at);
            let cell = self
                .viewport
                .borrow()
                .rows
                .get(&line)
                .and_then(|row| match &row.content {
                    Content::Rich(row) => row.cell_click(hit, e.click_count),
                    _ => None,
                });
            let mut range = doc.lines[line].range.clone();
            if let Some(cell) = cell {
                range = cell;
            } else if e.click_count == 2 {
                let start = range.start;
                let Some((pos, word)) = doc
                    .text(line)
                    .split_word_bound_indices()
                    .find(|(pos, w)| start + pos + w.len() > at)
                else {
                    return false;
                };
                range = start + pos..start + pos + word.len()
            }
            let selected = Selection::range(range.start, range.end);
            let set = if e.modifiers.platform {
                self.input.session.selections().add(selected, true)
            } else {
                selected.into()
            };
            let r = self.input.session.select_many(doc.revision, set);
            self.finish(r, cx);
            return true;
        }
        false
    }
    pub(in crate::surface) fn rich_vertical(
        &mut self,
        down: bool,
        extend: bool,
        plain_arrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = &mut self.markdown else {
            return false;
        };
        let Some(frame) = state.frame(&self.input, &self.list, window) else {
            return false;
        };
        let actual_width = self
            .viewport
            .borrow()
            .bounds
            .map_or(px(800.), |b| b.size.width);
        let width = zoom::base_px(actual_width);
        let head = frame.head;
        let index = frame.doc.line_at(head.offset.0);
        let row = frame.row(index, width);
        let Some(p) = row.position(head) else {
            return false;
        };
        let x = *self.preferred_x.get_or_insert(p.x);
        let target = frame.adjacent(head, x, down, width);
        if plain_arrow
            && !down
            && !extend
            && target.is_none()
            && frame.doc.table_at(head.offset.0).is_none()
            && self.can_enter_details()
        {
            self.preferred_x = None;
            cx.emit(EnterDetails);
            return true;
        }
        let edge = target.is_none()
            && !extend
            && frame.mode == EditorMode::Markdown
            && frame.doc.table_at(head.offset.0).is_some();
        let target = target.unwrap_or_else(|| {
            TextPoint::new(
                if down { frame.doc.source.len() } else { 0 },
                Affinity::Right,
            )
        });
        let result = self.input.select_point(target, extend);
        self.finish(result, cx);
        if edge && let Some(state) = &mut self.markdown {
            state.set_edge(Some(down), &self.list);
        }
        true
    }
    pub(in crate::surface) fn rich_edge(&self, head: TextPoint, end: bool) -> Option<TextPoint> {
        let view = self.viewport.borrow();
        view.rows
            .values()
            .find_map(|visible| match &visible.content {
                Content::Rich(row) => row.edge(head, end),
                _ => None,
            })
    }
}
