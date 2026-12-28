use ropey::Rope;
use std::{fmt, ops::Range, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId(pub Arc<str>);
impl From<&str> for DocumentId {
    fn from(value: &str) -> Self {
        Self(value.into())
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision(pub u64);
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ByteOffset(pub usize);
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Utf16Offset(pub usize);
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Affinity {
    Left,
    #[default]
    Right,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextPoint {
    pub offset: ByteOffset,
    pub affinity: Affinity,
}
impl TextPoint {
    pub fn new(offset: usize, affinity: Affinity) -> Self {
        Self {
            offset: ByteOffset(offset),
            affinity,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: TextPoint,
    pub head: TextPoint,
}
impl Selection {
    pub fn caret(offset: usize) -> Self {
        Self {
            anchor: TextPoint::new(offset, Affinity::Right),
            head: TextPoint::new(offset, Affinity::Right),
        }
    }
    pub fn range(anchor: usize, head: usize) -> Self {
        Self {
            anchor: TextPoint::new(anchor, Affinity::Right),
            head: TextPoint::new(head, Affinity::Right),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<ByteOffset>,
    pub insert: String,
}
impl Edit {
    pub fn new(range: Range<usize>, insert: impl Into<String>) -> Self {
        Self {
            range: ByteOffset(range.start)..ByteOffset(range.end),
            insert: insert.into(),
        }
    }

    /// Map a selection set through one proposed replacement. Used when an
    /// insertion must leave the current selection on the same source text.
    pub fn map_selections(
        &self,
        selections: &crate::SelectionSet,
    ) -> Result<crate::SelectionSet, EditorError> {
        self.map_points(selections, |point| point.affinity)
    }

    pub(crate) fn map_points(
        &self,
        selections: &crate::SelectionSet,
        bias: impl Fn(TextPoint) -> Affinity,
    ) -> Result<crate::SelectionSet, EditorError> {
        let start = self.range.start;
        let end = start
            .0
            .checked_add(self.insert.len())
            .ok_or(EditorError::Overflow)?;
        let change = ChangedRange {
            before: self.range.clone(),
            after: start..ByteOffset(end),
        };
        let map = |point: TextPoint| {
            let at = TextPoint {
                affinity: bias(point),
                ..point
            };
            let mapped = ChangeMap::map_batch(at, std::slice::from_ref(&change));
            TextPoint {
                offset: mapped.offset,
                ..point
            }
        };
        selections.map(|s| {
            Ok(Selection {
                anchor: map(s.anchor),
                head: map(s.head),
            })
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorError {
    Disposed,
    ReadOnly,
    StaleRevision,
    InvalidBoundary,
    InvalidRange,
    OverlappingEdits,
    Overflow,
}
impl fmt::Display for EditorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for EditorError {}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub document_id: DocumentId,
    pub revision: Revision,
    pub(crate) rope: Rope,
}
impl Snapshot {
    pub fn text(&self) -> &Rope {
        &self.rope
    }
    pub fn len_bytes(&self) -> usize {
        self.rope.len_bytes()
    }
    pub fn byte_to_utf16(&self, offset: ByteOffset) -> Result<Utf16Offset, EditorError> {
        let index = char_index(&self.rope, offset)?;
        Ok(Utf16Offset(self.rope.char_to_utf16_cu(index)))
    }
    pub fn utf16_to_byte(&self, offset: Utf16Offset) -> Result<ByteOffset, EditorError> {
        if offset.0 > self.rope.len_utf16_cu() {
            return Err(EditorError::InvalidBoundary);
        }
        let index = self.rope.utf16_cu_to_char(offset.0);
        if self.rope.char_to_utf16_cu(index) != offset.0 {
            return Err(EditorError::InvalidBoundary);
        }
        Ok(ByteOffset(self.rope.char_to_byte(index)))
    }
}
pub(crate) fn char_index(rope: &Rope, offset: ByteOffset) -> Result<usize, EditorError> {
    if offset.0 > rope.len_bytes() {
        return Err(EditorError::InvalidBoundary);
    }
    let index = rope.byte_to_char(offset.0);
    if rope.char_to_byte(index) != offset.0 {
        return Err(EditorError::InvalidBoundary);
    }
    Ok(index)
}
pub(crate) fn validate_selection(rope: &Rope, selection: Selection) -> Result<(), EditorError> {
    char_index(rope, selection.anchor.offset)?;
    char_index(rope, selection.head.offset)?;
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedRange {
    pub before: Range<ByteOffset>,
    pub after: Range<ByteOffset>,
}
/// A composition of original-coordinate batches. Adjacent replacement boundaries
/// belong to the preceding replacement end, regardless of affinity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeMap {
    pub(crate) batches: Vec<Vec<ChangedRange>>,
}
impl ChangeMap {
    pub fn map(&self, mut point: TextPoint) -> TextPoint {
        for batch in &self.batches {
            point = Self::map_batch(point, batch);
        }
        point
    }

    /// Keep a deferred edit attached to the original text, excluding insertions
    /// on its edges. A deletion through a caret invalidates that target.
    pub fn map_intact(&self, mut target: Range<usize>) -> Option<Range<usize>> {
        for batch in &self.batches {
            if batch.iter().any(|change| {
                let from = change.before.start.0;
                let to = change.before.end.0;
                if target.is_empty() {
                    from < to && from <= target.start && target.start <= to
                } else {
                    from < target.end && to > target.start
                }
            }) {
                return None;
            }
            let start = Self::map_batch(TextPoint::new(target.start, Affinity::Right), batch)
                .offset
                .0;
            let end = if target.is_empty() {
                start
            } else {
                Self::map_batch(TextPoint::new(target.end, Affinity::Left), batch)
                    .offset
                    .0
            };
            target = start..end;
        }
        Some(target)
    }

    pub(crate) fn map_batch(mut point: TextPoint, batch: &[ChangedRange]) -> TextPoint {
        let mut delta: i128 = 0;
        let original = point.offset.0;
        let mut mapped = None;
        for change in batch {
            let (start, end) = (change.before.start.0, change.before.end.0);
            if original < start {
                break;
            }
            if original <= end {
                mapped = Some(if original == end && start != end {
                    change.after.end
                } else if point.affinity == Affinity::Left {
                    change.after.start
                } else {
                    change.after.end
                });
                break;
            }
            delta = change.after.end.0 as i128 - end as i128;
        }
        point.offset = mapped.unwrap_or(ByteOffset((original as i128 + delta) as usize));
        point
    }
}
pub(crate) struct Prepared {
    pub rope: Rope,
    pub forward: Vec<Edit>,
    pub inverse: Vec<Edit>,
    pub ranges: Vec<ChangedRange>,
}
pub(crate) fn prepare(rope: &Rope, edits: &[Edit]) -> Result<Prepared, EditorError> {
    let mut previous: Option<&Edit> = None;
    let mut len = rope.len_bytes();
    for edit in edits {
        if edit.range.start > edit.range.end {
            return Err(EditorError::InvalidRange);
        }
        char_index(rope, edit.range.start)?;
        char_index(rope, edit.range.end)?;
        if let Some(prev) = previous
            && (edit.range.start < prev.range.end
                || (edit.range.start == prev.range.end
                    && (edit.range.is_empty() || prev.range.is_empty())))
        {
            return Err(EditorError::OverlappingEdits);
        }
        len = len
            .checked_sub(edit.range.end.0 - edit.range.start.0)
            .and_then(|n| n.checked_add(edit.insert.len()))
            .ok_or(EditorError::Overflow)?;
        previous = Some(edit);
    }
    let mut result = Prepared {
        rope: rope.clone(),
        forward: Vec::new(),
        inverse: Vec::new(),
        ranges: Vec::new(),
    };
    let mut delta: i128 = 0;
    for edit in edits {
        let start = char_index(rope, edit.range.start)?;
        let end = char_index(rope, edit.range.end)?;
        if rope.slice(start..end).chars().eq(edit.insert.chars()) {
            continue;
        }
        let after_start = ByteOffset((edit.range.start.0 as i128 + delta) as usize);
        let after_end = ByteOffset(after_start.0 + edit.insert.len());
        result.inverse.push(Edit {
            range: after_start..after_end,
            insert: rope.slice(start..end).to_string(),
        });
        result.ranges.push(ChangedRange {
            before: edit.range.clone(),
            after: after_start..after_end,
        });
        delta += edit.insert.len() as i128 - (edit.range.end.0 - edit.range.start.0) as i128;
        result.forward.push(edit.clone());
    }
    let mut merged: Vec<Edit> = Vec::new();
    for edit in result.inverse {
        if let Some(previous) = merged.last_mut()
            && previous.range.end == edit.range.start
        {
            previous.range.end = edit.range.end;
            previous.insert.push_str(&edit.insert);
            continue;
        }
        merged.push(edit);
    }
    result.inverse = merged;
    for edit in result.forward.iter().rev() {
        let start = char_index(&result.rope, edit.range.start)?;
        let end = char_index(&result.rope, edit.range.end)?;
        result.rope.remove(start..end);
        result.rope.insert(start, &edit.insert);
    }
    Ok(result)
}
