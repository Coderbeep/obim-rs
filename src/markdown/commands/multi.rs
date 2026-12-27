//! Plan every range against the same immutable Markdown revision. A plan may
//! touch text well beyond its caret (list renumbering, for instance), so a
//! running shift per caret is insufficient. Resolve both ends against the
//! combined edits before submitting one history transaction.
use super::*;
use crate::{SelectionSet, TextPoint};

pub(super) fn execute(
    session: &mut Session,
    doc: &Markdown,
    mut command: Command,
    history_group: HistoryGroup,
) -> Result<Option<Commit>, EditorError> {
    use Command::*;
    let set = session.selections();
    let main = set.primary_index();
    let ranges = set.ranges();
    // Rectangular operations already have their own selection model.
    if matches!(
        command,
        ClearCells(..)
            | CompleteResource { .. }
            | PasteCells(..)
            | PastePlainCells(..)
            | DeleteTable
            | NextCell
            | PreviousCell
            | NextRow
            | PreviousRow
            | AddRow
            | AddRowAbove
            | ClearRow
            | DuplicateRow
            | MoveRowUp
            | MoveRowDown
            | DeleteRow
            | AddColumn
            | AddColumnBefore
            | ClearColumn
            | DuplicateColumn
            | MoveColumnLeft
            | MoveColumnRight
            | SortAscending
            | SortDescending
            | SortLocalized { .. }
            | DeleteColumn
            | Align(_)
            | ParagraphAtEdge { .. }
            | DeleteTo(_)
    ) {
        return Ok(None);
    }
    if matches!(command, ToggleTask(_) | RemoveImage(_)) {
        let Some(plan) = plan_for(doc, set.primary(), command, false)? else {
            return Ok(None);
        };
        let (edits, selection_after) = shared_edits(set, plan.edits)?;
        return commit(session, doc, edits, selection_after, history_group);
    }
    let in_grid = ranges
        .iter()
        .any(|s| doc.table_at(s.head.offset.0).is_some());
    if matches!(command, Indent | Outdent) && !in_grid {
        let mut rows = Vec::new();
        for &s in ranges {
            let first = doc.line_at(s.start());
            let last = doc.line_at(s.end() - usize::from(!s.is_empty()));
            for i in first..=last {
                if rows.last() != Some(&i) {
                    rows.push(i);
                }
            }
        }
        let context = Context::new(doc, set.primary(), set.primary().bytes(), false);
        // A single trial parse resolves all moved siblings and parents.
        let Some(plan) = context.indent_lines(rows.into_iter(), command == Outdent) else {
            return Ok(None);
        };
        let (edits, selection_after) = shared_edits(set, plan.edits)?;
        return commit(session, doc, edits, selection_after, history_group);
    }
    // CodeMirror's Markdown keymap only handles a multi-range gesture if
    // every range participates. Otherwise the ordinary editor handles it.
    if command == (Delete { right: false }) && set.all_empty() && !in_grid {
        let markup = ranges
            .iter()
            .map(|&s| Context::new(doc, s, s.bytes(), false).backspace_markup())
            .collect::<Option<Vec<_>>>();
        if let Some(plans) = markup
            && let Some((edits, after)) = combine(plans, main, true)?
        {
            return commit(session, doc, edits, after, history_group);
        }
    }
    let ordinary = matches!(command, Enter | SoftBreak)
        && (!set.all_empty()
            || command == Enter
                && ranges.iter().any(|&s| {
                    let ctx = Context::new(doc, s, s.bytes(), false);
                    ctx.cell().is_none()
                        && ctx
                            .owner()
                            .is_none_or(|(_, item)| s.start() < item.marker.end)
                        && doc.lines[ctx.first].quote.is_none()
                }));
    let mut verbatim = false;
    if let PasteClipboard(data) = &command {
        let literal = ranges
            .iter()
            .any(|&s| Context::new(doc, s, s.bytes(), false).literal());
        command = if !literal && let Some(value) = data.markdown_table() {
            verbatim = true;
            PastePlain(value)
        } else if data.text.is_empty() {
            verbatim = true;
            PastePlain(data.fallback().to_owned())
        } else {
            Paste(data.text.clone())
        };
    }
    // CodeMirror distributes exactly one pasted line per range. Normal
    // typing never splits, even if an input method commits several lines.
    // Both the smart URL handler and the tab expansion handler consume the
    // event before CodeMirror's line-per-range distribution can run.
    let smart =
        matches!(&command, Paste(text) if !set.all_empty() && paste::web_url(text).is_some());
    let split = match &command {
        Paste(text) | PastePlain(text) if !verbatim && !smart && !text.contains('\t') => {
            let value = text.replace("\r\n", "\n").replace('\r', "\n");
            (value.split('\n').count() == ranges.len())
                .then(|| value.split('\n').map(str::to_owned).collect::<Vec<_>>())
        }
        _ => None,
    };
    if let Paste(text) | PastePlain(text) | Type(text) = &command
        && split.is_none()
        && text.len().saturating_mul(ranges.len()) > 64 * 1024 * 1024
    {
        return Err(EditorError::Overflow);
    }
    if matches!(command, MoveLine { .. } | DeleteLine | SelectLine) && !in_grid {
        let (edits, selection_after) = line_blocks(doc, set, command)?;
        return commit(session, doc, edits, selection_after, history_group);
    }
    let structural = !matches!(command, Bold | Italic | InlineCode | BlankLine);
    let plans = {
        let mut plans = Vec::with_capacity(ranges.len());
        for (i, &selection) in ranges.iter().enumerate() {
            let action = if let Some(lines) = &split {
                if lines[i].is_empty() {
                    Type(String::new())
                } else {
                    PastePlain(lines[i].clone())
                }
            } else {
                command.clone()
            };
            let mut plan = if verbatim && let PastePlain(text) = &command {
                Context::new(doc, selection, selection.bytes(), false).verbatim(text)
            } else if ordinary && doc.table_at(selection.start()).is_none() {
                Context::new(doc, selection, selection.bytes(), false).ordinary_newline()
            } else {
                plan_for(doc, selection, action, false)?
            }
            .unwrap_or_else(|| Plan::select(selection));
            if doc.table_at(selection.start()).is_some() && plan.edits.len() == 1 {
                trim_cell(doc, selection, &mut plan.edits[0]);
            }
            plans.push(plan);
        }
        if command == Enter && !ordinary {
            lists::renumber_splits(doc, ranges, &mut plans);
        }
        plans
    };
    let Some((edits, selection_after)) = combine(plans, main, structural)? else {
        return Ok(None);
    };
    commit(session, doc, edits, selection_after, history_group)
}

fn shared_edits(
    set: &SelectionSet,
    edits: Vec<Edit>,
) -> Result<(Vec<Edit>, SelectionSet), EditorError> {
    let mut map = Changes {
        edits: Vec::new(),
        ends: Vec::new(),
        starts: vec![0; edits.len()],
    };
    for (id, edit) in edits.into_iter().enumerate() {
        if !map.append(id, edit, true) {
            return Err(EditorError::OverlappingEdits);
        }
    }
    let after = set.map(|s| {
        let resolve = |p: TextPoint| Position::Source(p.offset.0).resolve(p, &map);
        Ok(Selection {
            anchor: resolve(s.anchor),
            head: resolve(s.head),
        })
    })?;
    Ok((map.edits, after))
}

fn commit(
    session: &mut Session,
    doc: &Markdown,
    edits: Vec<Edit>,
    selection_after: SelectionSet,
    history_group: HistoryGroup,
) -> Result<Option<Commit>, EditorError> {
    if edits.is_empty() {
        session.select_many(doc.revision, selection_after)?;
        return Ok(None);
    }
    session
        .apply_many(Transaction {
            expected_revision: doc.revision,
            edits,
            selection_after,
            origin: Origin::Command,
            history_group,
        })
        .map(Some)
}

// Cell encoding may replace the whole value. Keep unchanged bytes outside
// the range in the document so two independent edits in one cell can coexist.
fn trim_cell(doc: &Markdown, s: Selection, edit: &mut Edit) {
    let (a, b) = (edit.range.start.0, edit.range.end.0);
    if a > s.start() || b < s.end() {
        return;
    }
    let original = &doc.source[a..b];
    let left = original[..s.start() - a]
        .chars()
        .zip(edit.insert.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let right = original[s.end() - a..]
        .chars()
        .rev()
        .zip(edit.insert[left..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    edit.insert.truncate(edit.insert.len() - right);
    edit.insert.drain(..left);
    edit.range.start.0 += left;
    edit.range.end.0 -= right;
}

// Adjacent lines form one block for move/copy/delete/select. Reuse the
// existing single-block movement and preserve every caret's original column.
fn line_blocks(
    doc: &Markdown,
    set: &SelectionSet,
    command: Command,
) -> Result<(Vec<Edit>, SelectionSet), EditorError> {
    let ranges = set.ranges();
    let mut edits = vec![];
    let mut after = vec![];
    let mut next = 0;
    let mut delta = 0isize;
    while next < ranges.len() {
        let start = next;
        let first = doc.line_at(ranges[start].start());
        let mut last = first;
        while next < ranges.len() && doc.line_at(ranges[next].start()) <= last + 1 {
            let s = ranges[next];
            last = last.max(doc.line_at(s.end() - usize::from(!s.is_empty())));
            next += 1;
        }
        let block = &ranges[start..next];
        match command {
            Command::MoveLine { down, copy } => {
                let movement = lines::LineMove::plan(doc, first, last, down, copy);
                for &s in block {
                    after.push(movement.as_ref().map_or(s, |m| m.map(s)).shifted(delta)?);
                }
                if let Some(m) = movement {
                    if copy {
                        delta += m.edit.insert.len() as isize;
                    }
                    edits.push(m.edit);
                }
            }
            Command::SelectLine => after.push(Selection::range(
                doc.lines[first].range.start,
                doc.lines[last].range.end + doc.ending(last).len(),
            )),
            Command::DeleteLine => {
                let mut edit = None;
                for &s in block {
                    let mut context = Context::new(doc, s, s.bytes(), false);
                    context.first = first;
                    context.last = last;
                    let mut plan = context
                        .lines(Command::DeleteLine)
                        .unwrap_or_else(|| Plan::select(s));
                    after.push(plan.selection.shifted(delta)?);
                    edit = plan.edits.pop();
                }
                if let Some(e) = edit {
                    delta -= (e.range.end.0 - e.range.start.0) as isize;
                    edits.push(e);
                }
            }
            _ => unreachable!(),
        }
    }
    let main = if command == Command::SelectLine {
        0
    } else {
        set.primary_index()
    };
    Ok((edits, SelectionSet::new(after, main)?))
}

#[derive(Clone, Copy)]
enum Position {
    Source(usize),
    Inserted { edit: usize, relative: usize },
}

impl Position {
    // Recover an original byte offset, or a position inside a replacement
    // (e.g. the caret between two newly inserted Markdown delimiters).
    fn locate(at: usize, edits: &[Edit], base: usize) -> Self {
        let mut shift = 0isize;
        for (i, edit) in edits.iter().enumerate() {
            let a = edit.range.start.0.checked_add_signed(shift).unwrap();
            if at < a {
                break;
            }
            if at <= a + edit.insert.len() {
                return Self::Inserted {
                    edit: base + i,
                    relative: at - a,
                };
            }
            shift += edit.insert.len() as isize - (edit.range.end.0 - edit.range.start.0) as isize;
        }
        Self::Source(at.checked_add_signed(-shift).unwrap())
    }

    fn resolve(self, mut point: TextPoint, map: &Changes) -> TextPoint {
        point.offset.0 = match self {
            Self::Inserted { edit, relative } => map.starts[edit] + relative,
            Self::Source(at) => {
                let i = map.edits.partition_point(|e| e.range.start.0 <= at);
                if i == 0 {
                    at
                } else {
                    map.ends[i - 1] + at.saturating_sub(map.edits[i - 1].range.end.0)
                }
            }
        };
        point
    }
}

struct Changes {
    edits: Vec<Edit>,
    // Post-edit start per original edit ID and end per merged edit.
    starts: Vec<usize>,
    ends: Vec<usize>,
}
impl Changes {
    fn append(&mut self, id: usize, edit: Edit, deduplicate: bool) -> bool {
        let mut start = edit.range.start.0;
        if let Some(last) = self.edits.last_mut() {
            let end = self.ends.last_mut().unwrap();
            if (*last == edit) && (deduplicate || !edit.range.is_empty()) {
                self.starts[id] = *end - edit.insert.len();
                return true;
            }
            if edit.range.start < last.range.end {
                // Overlapping deletions have one unambiguous union. Never
                // apply a partial command for competing replacements.
                if !edit.insert.is_empty() || !last.insert.is_empty() {
                    return false;
                }
                last.range.end = last.range.end.max(edit.range.end);
                self.starts[id] = *end;
                return true;
            }
            start = *end + (edit.range.start.0 - last.range.end.0);
            if edit.range.start == last.range.end
                && (last.range.is_empty() || edit.range.is_empty())
            {
                self.starts[id] = start;
                *end += edit.insert.len();
                last.insert.push_str(&edit.insert);
                last.range.end = edit.range.end;
                return true;
            }
        }
        self.starts[id] = start;
        self.ends.push(start + edit.insert.len());
        self.edits.push(edit);
        true
    }
}

fn combine(
    plans: Vec<Plan>,
    primary: usize,
    deduplicate: bool,
) -> Result<Option<(Vec<Edit>, SelectionSet)>, EditorError> {
    let mut indexed = Vec::new();
    let mut points = Vec::with_capacity(plans.len());
    for mut plan in plans {
        plan.edits.sort_by_key(|e| (e.range.start, e.range.end));
        let s = plan.selection;
        let base = indexed.len();
        let locate = |p: TextPoint| Position::locate(p.offset.0, &plan.edits, base);
        points.push((s, locate(s.anchor), locate(s.head)));
        indexed.extend(
            plan.edits
                .into_iter()
                .enumerate()
                .map(|(i, e)| (base + i, e)),
        );
    }
    indexed.sort_by_key(|(_, e)| (e.range.start, e.range.end));
    let mut map = Changes {
        edits: vec![],
        starts: vec![0; indexed.len()],
        ends: vec![],
    };
    for (id, edit) in indexed {
        if !map.append(id, edit, deduplicate) {
            return Ok(None);
        }
    }
    let ranges = points
        .into_iter()
        .map(|(s, a, h)| Selection {
            anchor: a.resolve(s.anchor, &map),
            head: h.resolve(s.head, &map),
        })
        .collect();
    Ok(Some((map.edits, SelectionSet::new(ranges, primary)?)))
}

/// Convert verbatim IME candidates using each original cell's codec. The
/// earlier candidates may contain real pipes or newlines, so parse only the
/// pre-composition revision. Ranges in the transaction refer to the current
/// live candidates, which are the same byte length at each caret.
#[cfg(feature = "markdown-editor")]
impl Markdown {
    pub(crate) fn committed_cells(
        &self,
        original: &SelectionSet,
        live: Range<usize>,
        text: &str,
    ) -> Option<(Vec<Edit>, SelectionSet)> {
        let mut delta = 0isize;
        let mut plans = Vec::with_capacity(original.ranges().len());
        for (i, &s) in original.ranges().iter().enumerate() {
            let ctx = Context::new(self, s, s.bytes(), false);
            let mut plan = ctx
                .cell_replace(text)
                .unwrap_or_else(|| Plan::type_at(s.bytes(), text));
            let edit = plan.edits.first_mut()?;
            trim_cell(self, s, edit);
            if i == original.primary_index() && s.start().checked_add_signed(delta)? != live.start {
                return None;
            }
            edit.range.start.0 = edit.range.start.0.checked_add_signed(delta)?;
            plan.selection = plan.selection.shifted(delta).ok()?;
            delta += live.len() as isize - s.bytes().len() as isize;
            edit.range.end.0 = edit.range.end.0.checked_add_signed(delta)?;
            plans.push(plan);
        }
        combine(plans, original.primary_index(), true).ok()?
    }
}
