//! Native text-input adapter over the authoritative editing session.
use crate::{
    ByteOffset, Edit, EditorError, GroupId, HistoryGroup, Origin, Selection, SelectionSet, Session,
    Transaction, Utf16Offset,
};
use std::ops::Range;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

mod clipboard;
mod composition;
pub use clipboard::{CopiedText, Cut, LiteralInput};
pub use composition::TableComposition;

/// Walk Ropey chunks without flattening the document, including contextual emoji/RI boundaries.
pub fn grapheme_boundary(rope: &ropey::Rope, at: usize, right: bool) -> Result<usize, EditorError> {
    crate::document::char_index(rope, ByteOffset(at))?;
    if (right && at == rope.len_bytes()) || (!right && at == 0) {
        return Ok(at);
    }
    let mut cursor = GraphemeCursor::new(at, rope.len_bytes(), true);
    let (mut chunk, mut start, _, _) = rope.chunk_at_byte(if right { at } else { at - 1 });
    loop {
        let result = if right {
            cursor.next_boundary(chunk, start)
        } else {
            cursor.prev_boundary(chunk, start)
        };
        match result {
            Ok(boundary) => {
                return Ok(boundary.unwrap_or(if right { rope.len_bytes() } else { 0 }));
            }
            Err(GraphemeIncomplete::NextChunk) => {
                (chunk, start, _, _) = rope.chunk_at_byte(start + chunk.len());
            }
            Err(GraphemeIncomplete::PrevChunk) => {
                (chunk, start, _, _) = rope.chunk_at_byte(start - 1);
            }
            Err(GraphemeIncomplete::PreContext(end)) => {
                let (context, offset, _, _) = rope.chunk_at_byte(end - 1);
                cursor.provide_context(&context[..end - offset], offset);
            }
            Err(GraphemeIncomplete::InvalidOffset) => return Err(EditorError::InvalidBoundary),
        }
    }
}

/// A field formatter receives the proposed text and caret byte offset.
pub type FieldAssist = dyn Fn(&str, usize) -> (String, usize);

pub struct TextInput {
    pub session: Session,
    marked: Option<Range<usize>>,
    composing: bool,
    changed_composition: bool,
    original_selection: SelectionSet,
    group: u64,
    typed_at: Option<std::time::Instant>,
    pub dragging: bool,
}
impl TextInput {
    pub fn new(session: Session) -> Self {
        Self {
            original_selection: session.selections().clone(),
            session,
            marked: None,
            composing: false,
            changed_composition: false,
            group: 0,
            typed_at: None,
            dragging: false,
        }
    }
    /// Diagnostic convenience only; native rendering uses rope lines and requested slices.
    pub fn text(&self) -> String {
        self.session.snapshot().text().to_string()
    }
    pub fn held(&self) -> bool {
        self.composing || self.dragging
    }
    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }
    pub fn range(&self) -> Range<usize> {
        self.session.selection().bytes()
    }
    pub fn from_utf16(&self, range: Range<usize>) -> Result<Range<usize>, EditorError> {
        if range.start > range.end {
            return Err(EditorError::InvalidRange);
        }
        let s = self.session.snapshot();
        Ok(
            s.utf16_to_byte(Utf16Offset(range.start))?.0
                ..s.utf16_to_byte(Utf16Offset(range.end))?.0,
        )
    }
    pub fn to_utf16(&self, range: Range<usize>) -> Result<Range<usize>, EditorError> {
        let s = self.session.snapshot();
        Ok(s.byte_to_utf16(ByteOffset(range.start))?.0..s.byte_to_utf16(ByteOffset(range.end))?.0)
    }
    pub fn select(&mut self, offset: usize, extend: bool) -> Result<(), EditorError> {
        self.select_point(
            crate::TextPoint::new(offset, crate::Affinity::Right),
            extend,
        )
    }
    pub fn select_point(
        &mut self,
        head: crate::TextPoint,
        extend: bool,
    ) -> Result<(), EditorError> {
        self.commit_composition();
        let anchor = if extend {
            self.session.selection().anchor
        } else {
            head
        };
        self.session
            .select(self.session.snapshot().revision, Selection { anchor, head })
    }
    pub fn move_horizontal(&mut self, right: bool, extend: bool) -> Result<(), EditorError> {
        let snapshot = self.session.snapshot();
        let move_one = |s: Selection| {
            let target = if !extend && !s.is_empty() {
                if right { s.end() } else { s.start() }
            } else {
                grapheme_boundary(snapshot.text(), s.head.offset.0, right)?
            };
            Ok(s.moved(
                crate::TextPoint::new(target, crate::Affinity::Right),
                extend,
            ))
        };
        let ranges = self.session.selections().map(move_one)?;
        self.commit_composition();
        self.session.select_many(snapshot.revision, ranges)
    }
    pub fn delete(&mut self, right: bool) -> Result<crate::Commit, EditorError> {
        if self.session.is_read_only() {
            return Err(EditorError::ReadOnly);
        }
        if self.session.selections().is_multiple() && !self.composing {
            let before = self.session.snapshot();
            let targets = self.session.selections().map(|s| {
                if !s.is_empty() {
                    return Ok(s);
                }
                let at = s.start();
                Ok(Selection::range(
                    at,
                    grapheme_boundary(before.text(), at, right)?,
                ))
            })?;
            return self.delete_ranges(&targets);
        }
        let selection = self.range();
        if !selection.is_empty() || self.composing {
            return self.replace(None, "");
        }
        // Deleting a grapheme is a single edit. Selecting it first would
        // record a temporary selection as the gesture's undo destination.
        let at = selection.start;
        let other = grapheme_boundary(self.session.snapshot().text(), at, right)?;
        let start = at.min(other);
        let commit = self.apply(
            start..at.max(other),
            "",
            Selection::caret(start),
            HistoryGroup::Isolated,
        )?;
        self.commit_composition();
        Ok(commit)
    }
    /// Delete ranges determined by the host's visual layout in one transaction.
    pub fn delete_ranges(&mut self, targets: &SelectionSet) -> Result<crate::Commit, EditorError> {
        let commit = self.replace_each(targets, "", Selection::caret(0), HistoryGroup::Isolated)?;
        self.commit_composition();
        Ok(commit)
    }

    fn apply(
        &mut self,
        range: Range<usize>,
        text: &str,
        selection: Selection,
        group: HistoryGroup,
    ) -> Result<crate::Commit, EditorError> {
        if self.session.selections().is_multiple() {
            // Native input addresses only the primary selection. Mirror ordinary
            // input and in-progress IME candidates at every caret. An
            // explicit replacement outside the current input still owns
            // its exact UTF-16 range and must never be broadcast.
            let main = self.range();
            let targets = if self
                .marked
                .as_ref()
                .is_some_and(|m| m.start <= range.start && range.end <= m.end)
            {
                let target = Selection::range(range.start, range.end);
                Some(
                    self.session
                        .selections()
                        .map(|s| target.shifted(s.start() as isize - main.start as isize))?,
                )
            } else if range == main {
                Some(self.session.selections().clone())
            } else {
                None
            };
            if let Some(targets) = targets {
                return self.replace_each(
                    &targets,
                    text,
                    selection.shifted(-(range.start as isize))?,
                    group,
                );
            }
        }
        self.session.apply(Transaction {
            expected_revision: self.session.snapshot().revision,
            edits: vec![Edit::new(range, text)],
            selection_after: selection,
            origin: Origin::Input,
            history_group: group,
        })
    }
    fn replace_each(
        &mut self,
        targets: &SelectionSet,
        text: &str,
        relative: Selection,
        group: HistoryGroup,
    ) -> Result<crate::Commit, EditorError> {
        if targets.is_multiple()
            && text.len().saturating_mul(targets.ranges().len()) > 64 * 1024 * 1024
        {
            return Err(EditorError::Overflow);
        }
        let mut edits = Vec::with_capacity(targets.ranges().len());
        let mut delta = 0isize;
        let after = targets.map(|target| {
            let range = target.bytes();
            let at = range
                .start
                .checked_add_signed(delta)
                .ok_or(EditorError::Overflow)?;
            let diff = text.len() as isize - range.len() as isize;
            delta = delta.checked_add(diff).ok_or(EditorError::Overflow)?;
            if !range.is_empty() || !text.is_empty() {
                edits.push(Edit::new(range, text));
            }
            relative.shifted(at as isize)
        })?;
        self.session.apply_many(Transaction {
            expected_revision: self.session.snapshot().revision,
            edits,
            selection_after: after,
            origin: Origin::Input,
            history_group: group,
        })
    }
    /// Consecutive keyboard input is one gesture. Explicit replacements,
    /// pointer movement, structural commands and IME updates isolate history.
    pub fn type_text(
        &mut self,
        text: &str,
        now: std::time::Instant,
    ) -> Result<crate::Commit, EditorError> {
        if self.composing || text.is_empty() || text.contains(['\n', '\r']) {
            return self.replace(None, text);
        }
        let range = self.range();
        let group = self.typing_group(now)?;
        let caret = range.start + text.len();
        let commit = self.apply(
            range,
            text,
            Selection::caret(caret),
            HistoryGroup::Continue(group),
        )?;
        self.group = group.0;
        self.typed_at = Some(now);
        Ok(commit)
    }
    fn typing_group(&self, now: std::time::Instant) -> Result<GroupId, EditorError> {
        let new_group = !self.session.selections().all_empty()
            || self.typed_at.is_none_or(|last| {
                now.saturating_duration_since(last) > std::time::Duration::from_millis(650)
            });
        Ok(GroupId(if new_group {
            self.group.checked_add(1).ok_or(EditorError::Overflow)?
        } else {
            self.group
        }))
    }
    /// Apply a structural keystroke with the same undo grouping as plain text.
    pub fn type_markdown(
        &mut self,
        doc: &crate::markdown::Markdown,
        command: crate::markdown::Command,
        now: std::time::Instant,
    ) -> Result<Option<crate::Commit>, EditorError> {
        let group = self.typing_group(now)?;
        let commit = crate::markdown::execute_grouped(
            &mut self.session,
            doc,
            command,
            HistoryGroup::Continue(group),
        )?;
        self.group = group.0;
        self.typed_at = Some(now);
        Ok(commit)
    }
    fn replacement_range(&self, utf16: Option<Range<usize>>) -> Result<Range<usize>, EditorError> {
        match utf16 {
            Some(r) => self.from_utf16(r),
            None => Ok(self.marked().unwrap_or_else(|| self.range())),
        }
    }

    pub fn replace(
        &mut self,
        utf16: Option<Range<usize>>,
        text: &str,
    ) -> Result<crate::Commit, EditorError> {
        self.replace_assisted(utf16, text, None)
    }

    /// A single-line host can format an insertion and reposition the caret
    /// in the same commit, so Undo never visits a partly formatted value.
    pub fn replace_assisted(
        &mut self,
        utf16: Option<Range<usize>>,
        text: &str,
        assist: Option<&FieldAssist>,
    ) -> Result<crate::Commit, EditorError> {
        let range = self.replacement_range(utf16)?;
        let group = if self.composing {
            HistoryGroup::Continue(GroupId(self.group))
        } else {
            HistoryGroup::Isolated
        };
        let end = range.start + text.len();
        let commit = if let Some(assist) = assist
            && !text.is_empty()
            && !self.session.selections().is_multiple()
        {
            let mut value = self.text();
            let len = value.len();
            value.replace_range(range, text);
            let (formatted, caret) = assist(&value, end);
            self.apply(0..len, &formatted, Selection::caret(caret), group)?
        } else {
            self.apply(range, text, Selection::caret(end), group)?
        };
        self.commit_composition();
        Ok(commit)
    }
    pub fn mark(
        &mut self,
        utf16: Option<Range<usize>>,
        text: &str,
        selected_utf16: Option<Range<usize>>,
    ) -> Result<crate::Commit, EditorError> {
        let range = self.replacement_range(utf16)?;
        // Validate the IME-relative selection before touching the authoritative session.
        let relative = |units: usize| -> Result<usize, EditorError> {
            let (mut count, mut bytes) = (0, 0);
            for ch in text.chars() {
                if count == units {
                    return Ok(bytes);
                }
                count += ch.len_utf16();
                bytes += ch.len_utf8();
                if count > units {
                    return Err(EditorError::InvalidBoundary);
                }
            }
            if count == units {
                Ok(bytes)
            } else {
                Err(EditorError::InvalidBoundary)
            }
        };
        let selected = match selected_utf16 {
            Some(r) if r.start <= r.end => Selection::range(
                range.start + relative(r.start)?,
                range.start + relative(r.end)?,
            ),
            Some(_) => return Err(EditorError::InvalidRange),
            None => Selection::caret(range.start + text.len()),
        };
        let original = self.session.selections().clone();
        let revision = self.session.snapshot().revision;
        let group = if self.composing {
            self.group
        } else {
            self.group.checked_add(1).ok_or(EditorError::Overflow)?
        };
        let offset = selected.start() - range.start;
        let commit = self.apply(
            range.clone(),
            text,
            selected,
            HistoryGroup::Continue(GroupId(group)),
        )?;
        if !self.composing {
            self.original_selection = original;
            self.group = group;
            self.changed_composition = false;
        }
        self.changed_composition |= self.session.snapshot().revision != revision;
        self.composing = true;
        let start = commit.selection.start() - offset;
        self.marked = Some(start..start + text.len());
        Ok(commit)
    }
    fn commit_cells(
        &mut self,
        edits: Vec<Edit>,
        selection_after: SelectionSet,
    ) -> Result<crate::Commit, EditorError> {
        if !self.composing {
            return Err(EditorError::InvalidRange);
        }
        let result = self.session.apply_many(Transaction {
            expected_revision: self.session.snapshot().revision,
            edits,
            selection_after,
            origin: Origin::Input,
            history_group: HistoryGroup::Continue(GroupId(self.group)),
        })?;
        self.commit_composition();
        Ok(result)
    }
    pub fn commit_composition(&mut self) {
        self.marked = None;
        self.composing = false;
        self.typed_at = None;
        self.changed_composition = false;
        self.session.close_history_group();
    }
    pub fn cancel_composition(&mut self) -> Result<Option<crate::Commit>, EditorError> {
        if !self.composing {
            return Ok(None);
        }
        let commit = if self.changed_composition {
            Some(
                self.session
                    .cancel_history_group(GroupId(self.group))?
                    .ok_or(EditorError::InvalidRange)?,
            )
        } else {
            None
        };
        self.session.select_many(
            self.session.snapshot().revision,
            self.original_selection.clone(),
        )?;
        self.commit_composition();
        Ok(commit)
    }
}
