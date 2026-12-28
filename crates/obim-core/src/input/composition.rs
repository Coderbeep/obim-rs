//! An input method works in live, unescaped text. Encode table cells once,
//! at commit time, against the Markdown index from before composition.
use super::TextInput;
use crate::{
    Commit, EditorError, LifetimeToken, Revision, Selection, SelectionSet, markdown::Markdown,
};
use std::{ops::Range, rc::Rc};

struct Cell {
    before: Rc<Markdown>,
    original: SelectionSet,
    live: Range<usize>,
    owner: LifetimeToken,
    revision: Revision,
}

/// Keep one tracker alongside the Markdown index for each editing view.
/// Plain text fields can use [`TextInput::mark`] directly.
#[derive(Default)]
pub struct TableComposition(Option<Cell>);

impl TableComposition {
    /// Supply the active Markdown index on the first update. Later candidates
    /// may contain literal pipes and newlines that would change the table.
    pub fn mark(
        &mut self,
        input: &mut TextInput,
        doc: Option<Rc<Markdown>>,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) -> Result<Commit, EditorError> {
        let before = input.session.snapshot();
        let bytes = input.replacement_range(range.clone())?;
        let starting = input.marked().is_none();
        let cell = if starting && let Some(doc) = doc {
            if !doc.matches(&before) {
                return Err(EditorError::StaleRevision);
            }
            let original = if bytes == input.range() {
                input.session.selections().clone()
            } else {
                Selection::range(bytes.start, bytes.end).into()
            };
            let in_cell = original.ranges().iter().any(|s| {
                doc.table_at(s.start())
                    .is_some_and(|(t, row, col)| s.end() <= t.cells(row).unwrap()[col].end)
            });
            in_cell.then(|| Cell {
                before: doc,
                original,
                live: bytes.clone(),
                owner: input.session.lifetime_token(),
                revision: before.revision,
            })
        } else {
            None
        };
        let commit = input.mark(range, text, selected)?;
        if starting {
            self.0 = cell;
        }
        if let Some(cell) = self.0.as_mut() {
            if input.session.accepts(&cell.owner)
                && cell.revision == before.revision
                && cell.live.start <= bytes.start
                && bytes.end <= cell.live.end
            {
                let length = cell.live.len() - bytes.len() + text.len();
                // Replacements before the primary shift its native marked range.
                let at = input.marked().unwrap().start - (bytes.start - cell.live.start);
                cell.live = at..at + length;
                cell.revision = commit.after_revision;
            } else {
                // A system replacement outside this cell owns its range.
                self.0 = None;
            }
        }
        Ok(commit)
    }

    /// Finalize a table candidate. None leaves the ordinary unmark or replace
    /// operation to the caller. A supplied replacement uses UTF-16 offsets.
    pub fn finish(
        &mut self,
        input: &mut TextInput,
        replacement: Option<(Option<Range<usize>>, &str)>,
    ) -> Option<Result<Commit, EditorError>> {
        let cell = self.0.take()?;
        let before = input.session.snapshot();
        if input.marked().is_none()
            || !input.session.accepts(&cell.owner)
            || cell.revision != before.revision
        {
            return None;
        }
        let mut value = before.text().byte_slice(cell.live.clone()).to_string();
        if let Some((range, text)) = replacement {
            let r = input.replacement_range(range).ok()?;
            if r.start < cell.live.start || r.end > cell.live.end {
                return None;
            }
            value.replace_range(r.start - cell.live.start..r.end - cell.live.start, text);
        }
        let (edits, after) = if cell.original.is_multiple() {
            cell.before
                .committed_cells(&cell.original, cell.live, &value)
        } else {
            cell.before
                .committed_cell(cell.original.primary().bytes(), cell.live, &value)
                .map(|(edit, after)| (vec![edit], after.into()))
        }?;
        Some(input.commit_cells(edits, after))
    }
}
