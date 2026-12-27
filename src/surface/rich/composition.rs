//! AppKit sends UTF-16 ranges relative to live, unescaped marked text.
//! Serialize a table candidate exactly once, when the input method commits it.
use super::*;

pub(super) struct Cell {
    before: Rc<Markdown>,
    original: SelectionSet,
    live: Range<usize>,
    revision: Revision,
}

impl PlainTextEditor {
    fn replacement_range(&self, utf16: Option<Range<usize>>) -> Option<Range<usize>> {
        match utf16 {
            Some(r) => self.input.from_utf16(r).ok(),
            None => Some(self.input.marked().unwrap_or_else(|| self.input.range())),
        }
    }

    pub(in crate::surface) fn mark_text(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        let before = self.input.session.snapshot();
        let bytes = self.replacement_range(range.clone());
        let starting = self.input.marked().is_none();
        let cell = if starting
            && !self.is_source_mode()
            && let Some(r) = &bytes
            && let Some(doc) = self.structure()
        {
            let original = if *r == self.input.range() {
                self.input.session.selections().clone()
            } else {
                Selection::range(r.start, r.end).into()
            };
            let in_cell = original.ranges().iter().any(|s| {
                doc.table_at(s.start())
                    .is_some_and(|(t, row, col)| s.end() <= t.cells(row).unwrap()[col].end)
            });
            in_cell.then(|| Cell {
                before: doc,
                original,
                live: r.clone(),
                revision: before.revision,
            })
        } else {
            None
        };
        let result = self.input.mark(range, text, selected).map(Some);
        if result.is_ok()
            && let Some(state) = self.markdown.as_mut()
            && let Some(bytes) = bytes
        {
            if starting {
                state.composition = cell;
            }
            if let Some(cell) = state.composition.as_mut() {
                if cell.revision == before.revision
                    && cell.live.start <= bytes.start
                    && bytes.end <= cell.live.end
                {
                    let length = cell.live.len() - bytes.len() + text.len();
                    // Replacement lengths before the primary shift the
                    // native marked range, including between candidates.
                    let at = self.input.marked().unwrap().start - (bytes.start - cell.live.start);
                    cell.live = at..at + length;
                    cell.revision = self.input.session.snapshot().revision;
                } else {
                    // An explicit system replacement outside this cell owns its range.
                    state.composition = None;
                }
            }
        }
        self.changed(before, result, cx);
    }

    pub(in crate::surface) fn finish_cell_ime(
        &mut self,
        replacement: Option<(Option<Range<usize>>, &str)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(cell) = self.markdown.as_mut().and_then(|s| s.composition.take()) else {
            return false;
        };
        let before = self.input.session.snapshot();
        if self.input.marked().is_none() || cell.revision != before.revision {
            return false;
        }
        let mut value = before.text().byte_slice(cell.live.clone()).to_string();
        if let Some((range, text)) = replacement {
            let Some(r) = self.replacement_range(range) else {
                return false;
            };
            if r.start < cell.live.start || r.end > cell.live.end {
                return false;
            }
            value.replace_range(r.start - cell.live.start..r.end - cell.live.start, text);
        }
        let plan = if cell.original.is_multiple() {
            cell.before
                .committed_cells(&cell.original, cell.live, &value)
        } else {
            cell.before
                .committed_cell(cell.original.primary().bytes(), cell.live, &value)
                .map(|(edit, after)| (vec![edit], after.into()))
        };
        let Some((edits, after)) = plan else {
            return false;
        };
        let result = self.input.commit_cells(edits, after).map(Some);
        self.changed(before, result, cx);
        true
    }
}
