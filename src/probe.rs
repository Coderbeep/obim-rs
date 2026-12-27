//! Synthetic G0 helpers; the reusable native input adapter lives in `input`.
use crate::EditorError;
pub use crate::input::TextInput as Probe;
use std::ops::Range;

pub const FIXTURE: &str = "Synthetic G0 fixture — e\u{301} 👩‍👩‍👧‍👦 日本語\nWrap this paragraph by narrowing the window. Select across lines in both directions.\nBefore [[inline source]] after.\n[[block source\nsecond line]]\nEnd of synthetic fixture.\n";

/// AccessKit positions count scalar entries, independently of UTF-16 input offsets.
pub fn scalar_index_to_byte(text: &str, index: usize) -> Result<usize, EditorError> {
    text.char_indices()
        .map(|(byte, _)| byte)
        .chain(std::iter::once(text.len()))
        .nth(index)
        .ok_or(EditorError::InvalidBoundary)
}

pub fn byte_to_scalar_index(text: &str, byte: usize) -> Result<usize, EditorError> {
    text.get(..byte)
        .map(|prefix| prefix.chars().count())
        .ok_or(EditorError::InvalidBoundary)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntheticObjectKind {
    Inline,
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntheticObject {
    pub source: Range<usize>,
    pub kind: SyntheticObjectKind,
}

/// Only closed fixture markers become objects; malformed source remains visible.
pub fn synthetic_objects(text: &str) -> Vec<SyntheticObject> {
    let mut objects = Vec::new();
    let mut cursor = 0;
    while let Some(relative) = text[cursor..].find("[[") {
        let start = cursor + relative;
        cursor = start + 2;
        let tail = &text[cursor..];
        let kind = if tail.starts_with("inline ") {
            SyntheticObjectKind::Inline
        } else if tail.starts_with("block ") {
            SyntheticObjectKind::Block
        } else {
            continue;
        };
        let Some(close) = tail.find("]]") else {
            continue;
        };
        if tail[..close].contains("[[") {
            continue;
        }
        cursor += close + 2;
        objects.push(SyntheticObject {
            source: start..cursor,
            kind,
        });
    }
    objects
}

/// Fixed many-to-one object boundary policy, independent of native geometry.
#[derive(Clone, Debug)]
pub struct ObjectSpan {
    pub source: Range<usize>,
}
impl ObjectSpan {
    pub fn source_boundary(&self, point: crate::TextPoint) -> usize {
        if point.offset.0 <= self.source.start {
            self.source.start
        } else if point.offset.0 >= self.source.end || point.affinity == crate::Affinity::Right {
            self.source.end
        } else {
            self.source.start
        }
    }
    pub fn hit(&self, right_half: bool) -> usize {
        if right_half {
            self.source.end
        } else {
            self.source.start
        }
    }
}

/// A wrapped boundary belongs to either the previous row end or following row start.
pub fn downstream_wrap_row(
    index: usize,
    affinity: crate::Affinity,
    boundaries: &[usize],
) -> Option<usize> {
    if affinity == crate::Affinity::Left {
        return None;
    }
    boundaries
        .iter()
        .position(|boundary| *boundary == index)
        .map(|row| row + 1)
}
