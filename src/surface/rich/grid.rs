//! GPUI presentation and navigation for rectangular cell selections. A
//! rectangle is editor state, never a contiguous source selection: deleting
//! across cells must not remove pipe separators, alignment or other columns.
use super::*;
use crate::markdown::table::{Cells, Table};

impl RichRow {
    // Click counts belong to the projected cell under the pointer. Neither
    // padding nor a neighboring cell's pipes are part of its editable text.
    pub(super) fn cell_click(&self, hit: TextPoint, count: usize) -> Option<Range<usize>> {
        if !self.grid() {
            return None;
        }
        let view = &self.part(hit)?.view;
        if view.text.is_empty() {
            return Some(view.source.clone());
        }
        let at = view.to_display(hit.offset.0, hit.affinity);
        if count == 2 {
            let (start, word) = view
                .text
                .split_word_bound_indices()
                .find(|(i, s)| i + s.len() > at.min(view.text.len() - 1))?;
            return Some(
                view.to_source(start, Affinity::Right)
                    ..view.to_source(start + word.len(), Affinity::Left),
            );
        }
        let start = view.text[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = view.text[at..]
            .find('\n')
            .map_or(view.text.len(), |i| at + i);
        Some(view.to_source(start, Affinity::Left)..view.to_source(end, Affinity::Right))
    }
}

impl PlainTextEditor {
    // Both the native menu and the column popover follow the first
    // preferred language, as Intl.Collator does in the web editor.
    pub fn table_sort(descending: bool) -> Command {
        #[cfg(target_os = "macos")]
        if let Some(tag) = objc2_foundation::NSLocale::preferredLanguages().firstObject() {
            return Command::SortLocalized {
                descending,
                locale: tag.to_string(),
            };
        }
        if descending {
            Command::SortDescending
        } else {
            Command::SortAscending
        }
    }

    /// Current rendered cell targeted by a native row or column command.
    /// Ignore stale frames, virtual table margins and multi-cell selections.
    pub fn active_table_cell(&self) -> Option<(&Table, usize, usize)> {
        let state = self.markdown.as_ref()?;
        if self.is_source_mode()
            || state.edge.is_some()
            || state.cells.is_some()
            || self.input.session.selections().is_multiple()
        {
            return None;
        }
        let doc = state.doc.as_ref()?;
        if !doc.matches(&self.input.session.snapshot()) {
            return None;
        }
        let range = self.input.range();
        let (table, line, col) = doc.table_at(range.start)?;
        (range.end <= table.cells(line)?[col].end).then_some((table, line, col))
    }

    pub(super) fn selected_cells_at(&self, at: usize) -> bool {
        let Some(state) = &self.markdown else {
            return false;
        };
        let Some(doc) = &state.doc else {
            return false;
        };
        let Some(area) = state.cells.and_then(|c| c.rectangle(doc)) else {
            return false;
        };
        doc.table_at(at).is_some_and(|(_, r, c)| {
            (area.top..=area.bottom).contains(&r) && (area.left..=area.right).contains(&c)
        })
    }

    pub(super) fn copy_cells(
        &mut self,
        doc: &Markdown,
        cells: Cells,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(value) = doc.copy_cells(cells) {
            self.markdown.as_mut().unwrap().copied_line = None;
            cx.write_to_clipboard(ClipboardItem::new_string(value));
            return true;
        }
        false
    }

    // Outside the first or last table, the page margin represents a virtual
    // paragraph. Merely navigating here never inserts blank lines.
    pub(super) fn table_margin(&self, p: Point<Pixels>) -> Option<bool> {
        let state = self.markdown.as_ref()?;
        if self.is_source_mode() || !state.search.ranges.is_empty() {
            return None;
        }
        let doc = state.doc.as_ref()?;
        let view = self.viewport.borrow();
        let bounds = |i| {
            let row = view.rows.get(&i)?;
            let Content::Rich(r) = &row.content else {
                return None;
            };
            r.grid_bounds(row.bounds.origin)
        };
        if doc.tables.first()?.lines.start == 0
            && bounds(0).is_some_and(|b| p.y < b.top() - px(16.))
        {
            return Some(false);
        }
        let last = doc.tables.last()?;
        (last.lines.end == doc.lines.len()
            && bounds(last.last_row()).is_some_and(|b| p.y >= b.bottom()))
        .then_some(true)
    }

    fn select_cells(&mut self, cells: Cells, dragging: bool, cx: &mut Context<Self>) {
        let r = self.input.select(cells.head, false);
        self.finish(r, cx);
        self.reveal = !dragging;
        self.preferred_x = None;
        self.markdown.as_mut().unwrap().cells = Some(cells);
    }
    pub(in crate::surface) fn drag_cells(
        &mut self,
        hit: TextPoint,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = self.markdown.as_ref() else {
            return false;
        };
        let Some(doc) = state.doc.as_ref() else {
            return false;
        };
        if state.mode != EditorMode::Markdown || !doc.matches(&self.input.session.snapshot()) {
            return false;
        }
        let anchor = state
            .cells
            .map_or(self.input.session.selection().anchor.offset.0, |s| s.anchor);
        let cells = Cells {
            anchor,
            head: hit.offset.0,
        };
        if let Some(area) = cells.rectangle(doc)
            && (area.left != area.right || area.top != area.bottom)
        {
            self.select_cells(cells, true, cx);
            return true;
        }
        // Retracting into the anchor cell or dragging beyond the table
        // recovers the original pointer-down position.
        if state.cells.is_some() {
            let _ = self.input.select(anchor, false);
        }
        false
    }

    fn extend_cells(
        &mut self,
        doc: &Markdown,
        cells: Cells,
        key: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((table, row, col)) = doc.table_at(cells.head) else {
            return false;
        };
        let next = match key {
            "left" => col.checked_sub(1).map(|c| (row, c)),
            "right" => (col + 1 < table.alignments.len()).then_some((row, col + 1)),
            "up" | "down" => table.next_row(row, key == "up").map(|r| (r, col)),
            _ => return false,
        };
        if let Some((r, c)) = next {
            let head = table.content(doc, r, c).end;
            let cells = Cells { head, ..cells };
            if cells
                .rectangle(doc)
                .is_some_and(|s| s.left == s.right && s.top == s.bottom)
            {
                let r = self.input.select(cells.anchor, false);
                self.finish(r, cx);
            } else {
                self.select_cells(cells, false, cx);
            }
        }
        true
    }

    // The widget keeps an outline after a paste or a clear. Byte offsets
    // from the previous revision cannot be reused after column padding.
    pub(super) fn edit_rectangle(
        &mut self,
        before: &Markdown,
        cells: Cells,
        command: Command,
        cx: &mut Context<Self>,
    ) {
        let Some((old, a, x)) = before.table_at(cells.anchor) else {
            return;
        };
        let Some((_, b, y)) = before.table_at(cells.head) else {
            return;
        };
        let paste = !matches!(command, Command::ClearCells(_));
        self.markdown_command(command, cx);
        let Some(doc) = self.structure() else { return };
        if doc.revision == before.revision && self.input.range().start == cells.head {
            self.markdown.as_mut().unwrap().cells = Some(cells);
            return;
        }
        let Some((table, row, col)) = doc.table_at(self.input.range().start) else {
            return;
        };
        if table.lines.start != old.lines.start {
            return;
        }
        let (top, bottom, left, right) = if paste {
            (a.min(b), row, x.min(y), col)
        } else if table.lines.len() < old.lines.len() {
            (row, row, 0, table.alignments.len() - 1)
        } else if table.alignments.len() < old.alignments.len() {
            (table.lines.start, table.last_row(), col, col)
        } else {
            (a.min(b), a.max(b), x.min(y), x.max(y))
        };
        if top > bottom
            || left > right
            || table.cells(bottom).is_none()
            || right >= table.alignments.len()
        {
            return;
        }
        let (i, j) = if a <= b { (top, bottom) } else { (bottom, top) };
        let (k, l) = if x <= y { (left, right) } else { (right, left) };
        self.select_cells(
            Cells {
                anchor: table.content(&doc, i, k).start,
                head: table.content(&doc, j, l).start,
            },
            false,
            cx,
        );
    }

    pub(in crate::surface) fn grid_key(
        &mut self,
        e: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        if self.is_source_mode()
            || self.input.held()
            || self.input.session.selections().is_multiple()
            || m.alt
            || m.control
        {
            return false;
        }
        let selected = self.markdown.as_ref().and_then(|s| s.cells);
        let shift_arrow = m.shift && matches!(key, "left" | "right" | "up" | "down") && !m.platform;
        let arrow = !m.platform && matches!(key, "left" | "right" | "up" | "down");
        let before = m.shift && key == "tab" && !m.platform;
        if selected.is_none() && !arrow && !before {
            return false;
        }
        let Some(doc) = self.structure() else {
            return false;
        };
        let at = self.input.session.selection().head.offset.0;
        let Some((table, row, col)) = doc.table_at(at) else {
            return false;
        };
        if self.markdown.as_ref().is_some_and(|s| s.edge.is_some()) {
            return false;
        }
        let cell = table.content(&doc, row, col);
        if let Some(cells) = selected.filter(|s| s.head == at && s.rectangle(&doc).is_some()) {
            if shift_arrow {
                return self.extend_cells(&doc, cells, key, cx);
            }
            if m.platform && matches!(key, "c" | "x") {
                if self.copy_cells(&doc, cells, cx)
                    && key == "x"
                    && !self.input.session.is_read_only()
                {
                    self.edit_rectangle(&doc, cells, Command::ClearCells(cells), cx);
                }
                return true;
            }
            if matches!(key, "backspace" | "delete") && !m.platform {
                if !self.input.session.is_read_only() {
                    self.edit_rectangle(&doc, cells, Command::ClearCells(cells), cx);
                }
                return true;
            }
            self.markdown.as_mut().unwrap().cells = None;
            cx.notify();
            if key == "escape" {
                let r = self.input.select(cells.anchor, false);
                self.finish(r, cx);
                return true;
            }
            // An outline has no text insertion point. When typing resumes,
            // the active cell opens at its end, even after a reverse drag.
            if !m.platform && (e.keystroke.key_char.is_some() || key == "space") && !arrow {
                let r = self.input.select(cell.end, false);
                self.finish(r, cx);
                return false;
            }
        }
        if before && row == table.lines.start && col == 0 {
            self.exit_grid(&doc, table, false, cx);
            return true;
        }
        if !arrow || !self.input.range().is_empty() {
            return false;
        }
        let horizontal = matches!(key, "left" | "right");
        let edge = if selected.is_some() {
            true
        } else if horizontal {
            if key == "left" {
                at <= cell.start
            } else {
                at >= cell.end
            }
        } else {
            let view = self.viewport.borrow();
            let Some(visible) = view.rows.get(&row) else {
                return false;
            };
            let Content::Rich(line) = &visible.content else {
                return false;
            };
            let head = self.input.session.selection().head;
            if !line.grid() {
                return false;
            }
            line.adjacent(head, px(0.), key == "down").is_none()
        };
        if !edge {
            return false;
        }
        if shift_arrow {
            return self.extend_cells(
                &doc,
                Cells {
                    anchor: at,
                    head: at,
                },
                key,
                cx,
            );
        }
        if horizontal {
            return self.step_cell(key == "right", selected.is_some(), cx);
        }
        if let Some(next) = table.next_row(row, key == "up") {
            let r = self.input.select(table.content(&doc, next, col).end, false);
            self.finish(r, cx);
            self.preferred_x = None;
        } else {
            self.exit_grid(&doc, table, key == "down", cx);
        }
        true
    }

    fn exit_grid(&mut self, doc: &Markdown, table: &Table, below: bool, cx: &mut Context<Self>) {
        let neighbor = if below {
            doc.lines.get(table.lines.end).map(|l| l.range.start)
        } else {
            table
                .lines
                .start
                .checked_sub(1)
                .map(|i| doc.lines[i].range.end)
        };
        let target = neighbor.unwrap_or(if below { doc.source.len() } else { 0 });
        let r = self.input.select(target, false);
        self.preferred_x = None;
        self.finish(r, cx);
        if neighbor.is_none()
            && let Some(s) = self.markdown.as_mut()
        {
            s.set_edge(Some(below), &self.list);
        }
    }

    pub(super) fn cross_cell(&mut self, right: bool, cx: &mut Context<Self>) -> bool {
        self.step_cell(right, false, cx)
    }
    fn step_cell(&mut self, right: bool, outlined: bool, cx: &mut Context<Self>) -> bool {
        let Some(doc) = self.structure() else {
            return false;
        };
        let at = self.input.range().start;
        let Some((table, row, col)) = doc.table_at(at) else {
            return false;
        };
        let current = table.content(&doc, row, col);
        let n = table.alignments.len();
        let target = if right && (outlined || at >= current.end) {
            if col + 1 < n {
                Some(table.content(&doc, row, col + 1).start)
            } else {
                table
                    .next_row(row, false)
                    .map(|r| table.content(&doc, r, 0).start)
            }
        } else if !right && (outlined || at <= current.start) {
            if col > 0 {
                Some(table.content(&doc, row, col - 1).end)
            } else {
                table
                    .next_row(row, true)
                    .map(|r| table.content(&doc, r, n - 1).end)
            }
        } else {
            return false;
        };
        if let Some(next) = target {
            let r = self.input.select(next, false);
            self.preferred_x = None;
            self.finish(r, cx);
        } else {
            self.exit_grid(&doc, table, right, cx);
        }
        true
    }
}
