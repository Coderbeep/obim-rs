//! Build the same rectangular representation as the CodeMirror widget only
//! on a real edit. Moving between cells never serializes a note.
use super::*;
use icu_collator::{
    Collator, CollatorPreferences,
    options::{CollatorOptions, Strength},
    preferences::CollationNumericOrdering,
};
use std::borrow::Cow;
use table::{MAX_CELLS, MAX_UNITS, Table};

type Cell<'a> = Cow<'a, str>;

struct Grid<'a> {
    doc: &'a Markdown,
    table: &'a Table,
    rows: Vec<Vec<Cell<'a>>>,
    align: Vec<Alignment>,
    row: usize,
    col: usize,
}

impl<'a> Grid<'a> {
    fn new(doc: &'a Markdown, table: &'a Table, line: usize, col: usize) -> Self {
        let align = table.alignments.clone();
        let rows = table
            .lines
            .clone()
            .filter(|&i| i != table.delimiter())
            .map(|i| {
                (0..align.len())
                    .map(|c| Cow::Borrowed(&doc.source[table.content(doc, i, c)]))
                    .collect()
            })
            .collect();
        Self {
            doc,
            table,
            rows,
            align,
            row: line - table.lines.start - usize::from(line > table.delimiter()),
            col,
        }
    }

    fn width(&self) -> usize {
        self.align.len()
    }

    // CodeMirror measures serialized UTF-16 units, independent of display
    // font width or the number of bytes occupied by a single scalar.
    fn layout(&self, anchor: usize, head: usize) -> Option<(String, Selection)> {
        let n = self.width();
        if self.rows.len() * n > MAX_CELLS {
            return None;
        }
        let mut widths: Vec<_> = self
            .align
            .iter()
            .map(|alignment| match alignment {
                Alignment::None => 1,
                Alignment::Center => 3,
                _ => 2,
            })
            .collect();
        for row in &self.rows {
            for (w, text) in widths.iter_mut().zip(row) {
                if text.contains(['\r', '\n']) {
                    return None;
                }
                *w = (*w).max(text.encode_utf16().count());
            }
        }
        let padded = widths.iter().map(|n| (*n).max(3) + 3).sum::<usize>() + 2;
        if padded * (self.rows.len() + 1) > MAX_UNITS {
            return None;
        }
        let first = self.table.lines.start;
        let last = self.table.lines.end - 1;
        let start = self.doc.lines[first].range.start;
        let mut result = String::with_capacity(padded * (self.rows.len() + 1));
        let mut cell_start = None;
        for line in 0..=self.rows.len() {
            if line != 0 {
                result.push_str(self.doc.newline((first + line - 1).min(last)));
            }
            result.push('|');
            let row = line.saturating_sub(1);
            for (col, &width) in widths.iter().enumerate() {
                result.push(' ');
                if line == 1 {
                    let left = matches!(self.align[col], Alignment::Left | Alignment::Center);
                    let right = matches!(self.align[col], Alignment::Right | Alignment::Center);
                    if left {
                        result.push(':');
                    }
                    result.extend(std::iter::repeat_n(
                        '-',
                        width - usize::from(left) - usize::from(right),
                    ));
                    if right {
                        result.push(':');
                    }
                } else {
                    let value = &self.rows[row][col];
                    if (row, col) == (self.row, self.col) {
                        if !value.is_char_boundary(anchor) || !value.is_char_boundary(head) {
                            return None;
                        }
                        cell_start = Some(start + result.len());
                    }
                    result.push_str(value);
                    result.extend(std::iter::repeat_n(
                        ' ',
                        width - value.encode_utf16().count(),
                    ));
                }
                result.push_str(" |");
            }
        }
        let caret = cell_start?;
        let selection = Selection::range(caret + anchor, caret + head);
        Some((result, selection))
    }

    fn finish(self, anchor: usize, head: usize) -> Option<Plan> {
        let (result, selection) = self.layout(anchor, head)?;
        let start = self.doc.lines[self.table.lines.start].range.start;
        let end = self.doc.lines[self.table.lines.end - 1].range.end;
        let original = &self.doc.source[start..end];
        // Unchanged rows and padding need not be stored in undo history.
        if original == result {
            return Some(Plan::select(selection));
        }
        let mut a = original
            .bytes()
            .zip(result.bytes())
            .take_while(|(l, r)| l == r)
            .count();
        a = original.floor_char_boundary(a);
        let mut b = original[a..]
            .bytes()
            .rev()
            .zip(result[a..].bytes().rev())
            .take_while(|(l, r)| l == r)
            .count();
        while !original.is_char_boundary(original.len() - b)
            || !result.is_char_boundary(result.len() - b)
        {
            b -= 1;
        }
        Some(Plan::replace(
            start + a..end - b,
            &result[a..result.len() - b],
            selection,
        ))
    }

    fn change(mut self, cmd: Command) -> Option<Plan> {
        use Command::*;
        let (r, c) = (self.row, self.col);
        let width = self.width();
        match cmd {
            Align(align) => self.align[c] = align,
            NextCell | NextRow | AddRow | AddRowAbove | DuplicateRow => {
                self.row = r + usize::from(cmd != AddRowAbove);
                if cmd == NextCell {
                    self.col = 0;
                }
                let row = if cmd == DuplicateRow {
                    self.rows[r].clone()
                } else {
                    vec![Cow::Borrowed(""); width]
                };
                self.rows.insert(self.row, row);
            }
            DeleteRow if self.rows.len() > 1 => {
                self.rows.remove(r);
                self.row = r.min(self.rows.len() - 1);
            }
            ClearRow => self.rows[r].fill(Cow::Borrowed("")),
            MoveRowUp | MoveRowDown => {
                self.row = if cmd == MoveRowUp {
                    r.checked_sub(1)?
                } else {
                    r + 1
                };
                if self.row >= self.rows.len() {
                    return None;
                }
                self.rows.swap(r, self.row);
            }
            AddColumn | AddColumnBefore | DuplicateColumn => {
                self.col = c + usize::from(cmd != AddColumnBefore);
                let duplicate = cmd == DuplicateColumn;
                self.align.insert(
                    self.col,
                    if duplicate {
                        self.align[c]
                    } else {
                        Alignment::None
                    },
                );
                for row in &mut self.rows {
                    row.insert(
                        self.col,
                        if duplicate {
                            row[c].clone()
                        } else {
                            Cow::Borrowed("")
                        },
                    );
                }
            }
            DeleteColumn if width > 1 => {
                self.align.remove(c);
                for row in &mut self.rows {
                    row.remove(c);
                }
                self.col = c.min(width - 2);
            }
            ClearColumn => {
                for row in &mut self.rows {
                    row[c] = Cow::Borrowed("");
                }
            }
            MoveColumnLeft | MoveColumnRight => {
                self.col = if cmd == MoveColumnLeft {
                    c.checked_sub(1)?
                } else {
                    c + 1
                };
                if self.col >= width {
                    return None;
                }
                self.align.swap(c, self.col);
                for row in &mut self.rows {
                    row.swap(c, self.col);
                }
            }
            SortAscending | SortDescending | SortLocalized { .. } => {
                let mut options = CollatorOptions::default();
                options.strength = Some(Strength::Primary);
                let (descending, mut prefs) = match cmd {
                    SortLocalized { descending, locale } => (
                        descending,
                        locale
                            .parse::<icu_locale_core::Locale>()
                            .map(CollatorPreferences::from)
                            .unwrap_or_default(),
                    ),
                    _ => (cmd == SortDescending, CollatorPreferences::default()),
                };
                prefs.numeric_ordering = Some(CollationNumericOrdering::True);
                let collator = Collator::try_new(prefs, options).ok()?;
                self.rows[1..].sort_by(|a, b| {
                    let order = collator.compare(&a[c], &b[c]);
                    if descending { order.reverse() } else { order }
                });
            }
            _ => return None,
        }
        self.finish(0, 0)
    }
}

impl Context<'_> {
    pub(super) fn move_cells(&self, cells: table::Cells, row: bool) -> Option<Plan> {
        let (table, from_line, from_col) = self.doc.table_at(cells.anchor)?;
        let (other, to_line, to_col) = self.doc.table_at(cells.head)?;
        if table.lines != other.lines
            || (if row {
                from_line == to_line
            } else {
                from_col == to_col
            })
        {
            return None;
        }
        let mut grid = Grid::new(self.doc, table, from_line, from_col);
        if row {
            let to = to_line - table.lines.start - usize::from(to_line > table.delimiter());
            let moved = grid.rows.remove(grid.row);
            grid.rows.insert(to, moved);
            grid.row = to;
            grid.col = grid.width() - 1;
        } else {
            let moved = grid.align.remove(from_col);
            grid.align.insert(to_col, moved);
            for values in &mut grid.rows {
                let moved = values.remove(from_col);
                values.insert(to_col, moved);
            }
            grid.row = grid.rows.len() - 1;
            grid.col = to_col;
        }
        grid.finish(0, 0)
    }

    pub(super) fn edge(&self, below: bool, text: &str) -> Option<Plan> {
        let at = if below { self.doc.source.len() } else { 0 };
        if self.range != (at..at) || !matches!(self.doc.lines[self.first].block, Block::Table(_)) {
            return None;
        }
        let eol = self.doc.newline(self.first);
        let gap = eol.repeat(2);
        let text = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\n', eol);
        let value = if below {
            format!("{gap}{text}")
        } else {
            format!("{text}{gap}")
        };
        let caret = at + text.len() + if below { gap.len() } else { 0 };
        Some(Plan::replace(at..at, value, Selection::caret(caret)))
    }

    pub(super) fn cell(&self) -> Option<(&Table, usize, usize)> {
        let (table, line, col) = self.doc.table_at(self.range.start)?;
        (self.range.end <= table.cells(line)?[col].end).then_some((table, line, col))
    }
    pub(super) fn active_cell(&self, table: &Table, line: usize, col: usize) -> Range<usize> {
        let range = table.content(self.doc, line, col);
        range.start.min(self.range.start)..range.end.max(self.range.end)
    }
    pub(super) fn merge_table(&self, text: &str) -> Option<Plan> {
        self.cell()?;
        let cells = table::Cells {
            anchor: self.range.start,
            head: self.range.start,
        };
        let incoming = read_grid(text)?;
        self.merge(cells, &incoming)
    }
    fn remove_table(&self, table: &Table) -> Plan {
        let from = self.doc.lines[table.lines.start].range.start;
        let to = self.doc.lines[table.lines.end - 1].range.end;
        Plan::type_at(from..to, "")
    }

    pub(super) fn section(
        &self,
        cells: table::Cells,
        text: Option<&str>,
        smart: bool,
    ) -> Option<Plan> {
        if let Some(text) = text {
            if text.is_empty() || text.encode_utf16().count() > MAX_UNITS {
                return None;
            }
            if smart && let Some(pasted) = read_grid(text) {
                return self.merge(cells, &pasted);
            }
            let encoded = table::encode(text);
            let doc = Markdown::parse(
                &Session::new("cell".into(), &format!("| {encoded} |\n| - |")).snapshot(),
            );
            return self.merge(cells, &doc);
        }
        let (mut grid, height, width) = section_grid(self.doc, cells)?;
        let rows = grid.row..grid.row + height;
        let cols = grid.col..grid.col + width;
        let empty = grid.rows[rows.clone()]
            .iter()
            .all(|r| r[cols.clone()].iter().all(|v| v.is_empty()));
        if empty && height == grid.rows.len() && width == grid.width() {
            return Some(self.remove_table(grid.table));
        } else if empty && width == grid.width() {
            grid.rows.drain(rows);
            grid.row = grid.row.min(grid.rows.len() - 1);
        } else if empty && height == grid.rows.len() {
            grid.align.drain(cols.clone());
            for row in &mut grid.rows {
                row.drain(cols.clone());
            }
            grid.col = grid.col.min(grid.width() - 1);
        } else {
            for row in &mut grid.rows[rows] {
                row[cols.clone()].fill(Cow::Borrowed(""));
            }
        }
        grid.finish(0, 0)
    }
    fn merge(&self, cells: table::Cells, source: &Markdown) -> Option<Plan> {
        let (mut grid, height, width) = section_grid(self.doc, cells)?;
        let other = source.tables.first()?;
        let incoming = Grid::new(source, other, 0, 0);
        let row_repeat = (height / incoming.rows.len()).max(1);
        let col_repeat = (width / incoming.width()).max(1);
        let end_row = grid.row + row_repeat * incoming.rows.len();
        let end_col = grid.col + col_repeat * incoming.width();
        let rows = grid.rows.len().max(end_row);
        let cols = grid.width().max(end_col);
        if rows * cols > MAX_CELLS
            || source.source.encode_utf16().count() * row_repeat * col_repeat > MAX_UNITS
        {
            return None;
        }
        grid.align.resize(cols, Alignment::None);
        if grid.row == 0 {
            for (dest, value) in grid.align[grid.col..end_col]
                .iter_mut()
                .zip(incoming.align.iter().cycle())
            {
                *dest = *value;
            }
        }
        grid.rows.resize_with(rows, Vec::new);
        for row in &mut grid.rows {
            row.resize(cols, Cow::Borrowed(""));
        }
        for (row, values) in grid.rows[grid.row..end_row]
            .iter_mut()
            .zip(incoming.rows.iter().cycle())
        {
            for (dest, value) in row[grid.col..end_col].iter_mut().zip(values.iter().cycle()) {
                *dest = Cow::Owned(value.to_string());
            }
        }
        grid.row = end_row - 1;
        grid.col = end_col - 1;
        grid.finish(0, 0)
    }
    pub(super) fn reflow_cell(&self, plan: &Plan) -> Option<Plan> {
        let (table, line, col) = self.cell()?;
        let cell = self.active_cell(table, line, col);
        let mut value = self.doc.source[cell.clone()].to_owned();
        for edit in plan.edits.iter().rev() {
            if edit.range.start.0 < cell.start || edit.range.end.0 > cell.end {
                return None;
            }
            value.replace_range(
                edit.range.start.0 - cell.start..edit.range.end.0 - cell.start,
                &edit.insert,
            );
        }
        // A replacement may only collapse the selection. Formatting the
        // grid in that case would create an unrelated source/undo entry.
        if value == self.doc.source[cell.clone()] {
            return Some(Plan::select(plan.selection));
        }
        let mut grid = Grid::new(self.doc, table, line, col);
        grid.rows[grid.row][col] = Cow::Owned(value);
        let anchor = plan.selection.anchor.offset.0.checked_sub(cell.start)?;
        let head = plan.selection.head.offset.0.checked_sub(cell.start)?;
        grid.finish(anchor, head)
    }
    pub(super) fn grid(&self, cmd: Command) -> Option<Plan> {
        let (table, line, col) = self.cell()?;
        let width = table.alignments.len();
        let select = |row, idx: usize| {
            let r = table.content(self.doc, row, idx);
            Some(Plan::select(Selection::caret(r.end)))
        };
        match cmd {
            Command::DeleteTable => Some(self.remove_table(table)),
            Command::NextCell if col + 1 < width => select(line, col + 1),
            Command::PreviousCell if col > 0 => select(line, col - 1),
            Command::NextCell | Command::NextRow if table.next_row(line, false).is_some() => {
                select(
                    table.next_row(line, false)?,
                    if cmd == Command::NextRow { col } else { 0 },
                )
            }
            Command::PreviousCell | Command::PreviousRow => {
                if let Some(prev) = table.next_row(line, true) {
                    select(
                        prev,
                        if cmd == Command::PreviousRow {
                            col
                        } else {
                            width - 1
                        },
                    )
                } else if self.single {
                    let at = self.doc.lines[table.lines.start].range.start;
                    Some(Plan::select(Selection::caret(at)))
                } else {
                    None
                }
            }
            // Moving several cell cursors must not grow the table or
            // replace coordinates belonging to another cursor.
            Command::NextCell | Command::NextRow if !self.single => None,
            _ => Grid::new(self.doc, table, line, col).change(cmd),
        }
    }
}

/// Convert the last IME candidate with the same codec and grid layout as
/// keyboard input. Earlier candidates were verbatim text at 'live'. Translate
/// the single planned edit from the pre-composition snapshot to that range.
#[cfg(feature = "markdown-editor")]
impl Markdown {
    pub(crate) fn committed_cell(
        &self,
        original: Range<usize>,
        live: Range<usize>,
        text: &str,
    ) -> Option<(Edit, Selection)> {
        if original.start != live.start {
            return None;
        }
        let first = self.line_at(original.start);
        let context = Context {
            doc: self,
            single: true,
            selection: Selection::range(original.start, original.end),
            reversed: false,
            first,
            last: first,
            range: original.clone(),
        };
        let value = context.cell_replace(text)?;
        let plan = context.reflow_cell(&value).unwrap_or(value);
        let Some(edit) = plan.edits.first() else {
            return Some((Edit::new(live, &self.source[original]), plan.selection));
        };
        let left = edit.range.start.0.min(original.start);
        let right = edit.range.end.0.max(original.end);
        let mut insert = self.source[left..edit.range.start.0].to_owned();
        insert.push_str(&edit.insert);
        insert.push_str(&self.source[edit.range.end.0..right]);
        Some((
            Edit::new(left..live.end + (right - original.end), insert),
            plan.selection,
        ))
    }
}

fn read_grid(text: &str) -> Option<Markdown> {
    if !text.contains('|')
        || !text.contains('-')
        || !text.contains('\n')
        || text.len() > MAX_UNITS * 3
    {
        return None;
    }
    let text = text.trim();
    if text.lines().count() > MAX_CELLS + 1 || text.encode_utf16().count() > MAX_UNITS {
        return None;
    }
    let pasted = Markdown::parse(&Session::new("clipboard".into(), text).snapshot());
    let [other] = pasted.tables.as_slice() else {
        return None;
    };
    (other.lines == (0..pasted.lines.len())).then_some(pasted)
}

fn section_grid(doc: &Markdown, cells: table::Cells) -> Option<(Grid<'_>, usize, usize)> {
    let area = cells.rectangle(doc)?;
    let (table, _, _) = doc.table_at(cells.anchor)?;
    let height = area.bottom - area.top + 1
        - usize::from(area.top < table.delimiter() && area.bottom > table.delimiter());
    Some((
        Grid::new(doc, table, area.top, area.left),
        height,
        area.right - area.left + 1,
    ))
}

impl Markdown {
    pub fn copy_cells(&self, cells: table::Cells) -> Option<String> {
        let (mut grid, height, width) = section_grid(self, cells)?;
        let cols = grid.col..grid.col + width;
        grid.align = grid.align[cols.clone()].to_vec();
        grid.rows = grid
            .rows
            .drain(grid.row..grid.row + height)
            .map(|row| row[cols.clone()].to_vec())
            .collect();
        grid.row = 0;
        grid.col = 0;
        grid.layout(0, 0)
            .map(|(value, _)| value.replace("\r\n", "\n"))
    }
}
