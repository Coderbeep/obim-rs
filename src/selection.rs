//! Document-ordered, directional selections. A single range stays inline on
//! the common path. History and render frames share immutable larger sets.
use crate::{EditorError, Selection, TextPoint};
use std::{ops::Range, sync::Arc};

impl Selection {
    pub fn start(self) -> usize {
        self.anchor.offset.0.min(self.head.offset.0)
    }
    pub fn end(self) -> usize {
        self.anchor.offset.0.max(self.head.offset.0)
    }
    pub fn bytes(self) -> Range<usize> {
        self.start()..self.end()
    }
    pub fn is_empty(self) -> bool {
        self.anchor.offset == self.head.offset
    }
    pub fn moved(self, head: TextPoint, extend: bool) -> Self {
        Self {
            anchor: if extend { self.anchor } else { head },
            head,
        }
    }
    pub(crate) fn shifted(mut self, delta: isize) -> Result<Self, EditorError> {
        for p in [&mut self.anchor, &mut self.head] {
            p.offset.0 = p
                .offset
                .0
                .checked_add_signed(delta)
                .ok_or(EditorError::Overflow)?;
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Storage {
    One(Selection),
    Many(Arc<[Selection]>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionSet {
    storage: Storage,
    primary: usize,
}

impl From<Selection> for SelectionSet {
    fn from(s: Selection) -> Self {
        Self {
            storage: Storage::One(s),
            primary: 0,
        }
    }
}
impl Default for SelectionSet {
    fn default() -> Self {
        Selection::default().into()
    }
}
impl SelectionSet {
    /// Merge intersecting ranges, keeping adjacent nonempty ranges independent.
    /// A cursor sitting on a selected boundary would otherwise insert twice.
    pub fn new(ranges: Vec<Selection>, primary: usize) -> Result<Self, EditorError> {
        if primary >= ranges.len() {
            return Err(EditorError::InvalidRange);
        }
        if ranges.len() == 1 {
            return Ok(ranges[0].into());
        }
        let mut indexed = ranges.into_iter().enumerate().collect::<Vec<_>>();
        indexed.sort_by_key(|(_, s)| s.start());
        let mut result: Vec<Selection> = Vec::with_capacity(indexed.len());
        let mut main = 0;
        for (index, current) in indexed {
            if let Some(last) = result.last_mut()
                && (current.start() < last.end()
                    || current.start() == last.end() && (current.is_empty() || last.is_empty()))
            {
                if last.is_empty() && current.is_empty() {
                    if index == primary {
                        *last = current;
                    }
                } else if !current.is_empty() {
                    let from = last.start();
                    let to = current.end().max(last.end());
                    *last = if current.head.offset < current.anchor.offset {
                        Selection::range(to, from)
                    } else {
                        Selection::range(from, to)
                    };
                }
            } else {
                result.push(current);
            }
            if index == primary {
                main = result.len() - 1;
            }
        }
        if result.len() == 1 {
            return Ok(result[0].into());
        }
        Ok(Self {
            storage: Storage::Many(result.into()),
            primary: main,
        })
    }
    pub fn ranges(&self) -> &[Selection] {
        match &self.storage {
            Storage::One(s) => std::slice::from_ref(s),
            Storage::Many(all) => all,
        }
    }
    pub fn is_multiple(&self) -> bool {
        matches!(self.storage, Storage::Many(_))
    }
    pub fn map(
        &self,
        mut f: impl FnMut(Selection) -> Result<Selection, EditorError>,
    ) -> Result<Self, EditorError> {
        if !self.is_multiple() {
            return f(self.primary()).map(Self::from);
        }
        let ranges = self
            .ranges()
            .iter()
            .copied()
            .map(f)
            .collect::<Result<Vec<_>, _>>()?;
        Self::new(ranges, self.primary)
    }
    pub fn primary_index(&self) -> usize {
        self.primary
    }
    pub fn primary(&self) -> Selection {
        self.ranges()[self.primary]
    }
    pub fn all_empty(&self) -> bool {
        self.ranges().iter().all(|s| s.is_empty())
    }
    pub fn add(&self, range: Selection, make_primary: bool) -> Self {
        let mut values = self.ranges().to_vec();
        let main = if make_primary {
            values.len()
        } else {
            self.primary
        };
        values.push(range);
        Self::new(values, main).unwrap()
    }
    pub fn replace_primary(&self, range: Selection) -> Self {
        if !self.is_multiple() {
            return range.into();
        }
        let mut ranges = self.ranges().to_vec();
        ranges[self.primary] = range;
        Self::new(ranges, self.primary).unwrap()
    }
    /// Click on a range to remove it. The editor always has a caret.
    pub fn toggle(&self, at: TextPoint) -> Self {
        let ranges = self.ranges();
        if self.is_multiple()
            && let Some(i) = ranges
                .iter()
                .position(|s| s.start() <= at.offset.0 && at.offset.0 <= s.end())
        {
            let mut values = ranges.to_vec();
            values.remove(i);
            let main = if i == self.primary {
                0
            } else {
                self.primary - usize::from(i < self.primary)
            };
            return Self::new(values, main).unwrap();
        }
        self.add(
            Selection {
                anchor: at,
                head: at,
            },
            true,
        )
    }

    /// The reference editor reveals syntax even when an endpoint just
    /// touches its delimiter. Slice by binary search for visible rows only.
    pub fn touching(&self, range: &Range<usize>) -> &[Selection] {
        let ranges = self.ranges();
        let first = ranges.partition_point(|s| s.end() < range.start);
        let last = ranges.partition_point(|s| s.start() <= range.end);
        &ranges[first..last]
    }
    pub fn touches(&self, range: &Range<usize>) -> bool {
        !self.touching(range).is_empty()
    }
}
