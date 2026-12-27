use super::*;
use crate::markdown::Item;

fn next(n: u32) -> u32 {
    (n + 1).min(999_999_999)
}

impl Context<'_> {
    pub(super) fn toggle_task(&self, line: usize) -> Option<Plan> {
        let row = self.doc.lines.get(line)?;
        if let Some(item) = &row.item {
            if let Some((task, checked)) = &item.task {
                return Some(Plan::replace(
                    task.start + 1..task.end - 1,
                    if *checked { " " } else { "x" },
                    self.selection,
                ));
            }
            return Some(Plan::replace(
                item.content..item.content,
                "[ ] ",
                Selection::caret(item.content + 4),
            ));
        }
        None
    }

    fn item_indent(&self, index: usize, item: &Item) -> usize {
        item.marker.start.saturating_sub(self.base(index))
    }
    fn base(&self, index: usize) -> usize {
        let line = &self.doc.lines[index];
        if line.quote.is_none() {
            return line.range.start;
        }
        let prefix = &self.doc.source[line.range.start
            ..line
                .item
                .as_ref()
                .map_or(line.range.end, |m| m.marker.start)];
        let Some(last) = prefix.rfind('>') else {
            return line.range.start;
        };
        line.range.start + last + 1 + usize::from(prefix[last + 1..].starts_with([' ', '\t']))
    }
    pub(super) fn owner(&self) -> Option<(usize, &Item)> {
        for i in (0..=self.first).rev() {
            let line = &self.doc.lines[i];
            if !matches!(line.block, Block::Text) {
                return None;
            }
            if let Some(item) = line.item.as_ref() {
                return Some((i, item));
            }
            let text = self.doc.text(i);
            if text.trim().is_empty() || !text.starts_with([' ', '\t', '>']) {
                return None;
            }
        }
        None
    }
    fn sibling(&self, index: usize, child: bool) -> Option<(usize, &Item)> {
        let here = self.doc.lines[index].item.as_ref()?;
        let i = if child {
            here.parent?
        } else {
            *self.doc.lists[here.list].get(here.ordinal.checked_sub(1)?)?
        };
        Some((i, self.doc.lines[i].item.as_ref()?))
    }

    fn marker_text(&self, item: &Item, next: Option<u32>) -> String {
        let marker = &self.doc.source[item.marker.clone()];
        let setup = if let Some(n) = next {
            format!("{n}{}", &marker[marker.len() - 1..])
        } else {
            marker.into()
        };
        let spaces = |s: &str| {
            if s.is_empty() {
                " ".to_owned()
            } else {
                s.to_owned()
            }
        };
        if let Some((task, _)) = &item.task {
            let outer = spaces(&self.doc.source[item.marker.end..task.start]);
            let inner = spaces(&self.doc.source[task.end..item.content]);
            format!("{setup}{outer}[ ]{inner}")
        } else {
            let gap = spaces(&self.doc.source[item.marker.end..item.content]);
            format!("{setup}{gap}")
        }
    }

    fn renumber(&self, index: usize, mut n: u32, plan: &mut Plan) {
        let Some(item) = self.doc.lines[index].item.as_ref() else {
            return;
        };
        for &i in &self.doc.lists[item.list][item.ordinal + 1..] {
            let Some(sibling) = self.doc.lines[i].item.as_ref() else {
                break;
            };
            if sibling.marker.start < self.range.end {
                continue;
            }
            let Some(old) = sibling.number else { break };
            if n != old {
                plan.edits.push(Edit::new(
                    sibling.marker.start..sibling.marker.end - 1,
                    n.to_string(),
                ));
            }
            n = next(n);
        }
    }

    pub(super) fn renumber_input(&self, text: &str, plan: &mut Plan) {
        let Some(item) = self.doc.lines[self.first].item.as_ref() else {
            return;
        };
        let Some(original) = item.number else { return };
        if self.range.start <= item.marker.start && self.range.end >= item.marker.end {
            // Restart surviving siblings only when their original marker was
            // removed. An explicit delimiter replacement starts another list.
            if !text.ends_with(['.', ')'])
                && (self.range.end == item.marker.end
                    || self.range.end
                        == self.doc.lines[self.doc.line_at(self.range.end)].range.start)
            {
                self.renumber(self.first, original, plan)
            }
            return;
        }
        if self.range.start < item.marker.start
            || self.range.end >= item.marker.end
            || !text.bytes().all(|c| c.is_ascii_digit())
        {
            return;
        }
        let mut digits = self.doc.source[item.marker.start..item.marker.end - 1].to_owned();
        digits.replace_range(
            self.range.start - item.marker.start..self.range.end - item.marker.start,
            text,
        );
        if digits.len() <= 9
            && let Ok(n) = digits.parse::<u32>()
        {
            self.renumber(self.first, next(n), plan)
        }
    }

    /// Backspace on a marker removes one structural level. A later sibling
    /// becomes a continuation of its predecessor, retaining its text column.
    pub(super) fn backspace_markup(&self) -> Option<Plan> {
        let at = self.selection.head.offset.0;
        let line = &self.doc.lines[self.first];
        if at <= line.range.start || at > line.range.end || !matches!(line.block, Block::Text) {
            return None;
        }
        if let Some(item) = &line.item {
            let mark_end = item.task.as_ref().map_or(item.marker.end, |(r, _)| r.end);
            let stop = (mark_end + 1).min(item.content);
            if at > stop && at <= item.content {
                return Some(Plan::type_at(stop..at, ""));
            }
            if at == stop && at > item.marker.start {
                let base = self.base(self.first);
                let mut start = base;
                if let Some(parent) = item.parent
                    && let Some(parent_item) = &self.doc.lines[parent].item
                {
                    let prefix = parent_item.marker.end + 1 - self.base(parent);
                    start = (base + prefix).min(item.marker.start);
                }
                if item.ordinal == 0 {
                    return Some(Plan::type_at(start..at, ""));
                }
                let mut plan = Plan::type_at(start..item.content, " ".repeat(item.content - start));
                if let Some(number) = item.number {
                    self.renumber(self.first, number, &mut plan);
                }
                return Some(plan);
            }
        }
        let q = line.quote.as_ref()?;
        let pos = self.doc.source[q.clone()].rfind('>')? + q.start;
        let stop = pos + 1 + usize::from(self.doc.source[pos + 1..q.end].starts_with(' '));
        if at >= stop && at <= q.end {
            return Some(Plan::type_at(
                if at > stop { stop..at } else { pos..at },
                "",
            ));
        }
        None
    }

    pub(super) fn enter(&self, soft: bool) -> Option<Plan> {
        if let Some((table, line, col)) = self.cell() {
            if soft {
                let content = table.content(self.doc, line, col);
                let whole = content.end > content.start
                    && self.range.start <= content.start
                    && self.range.end >= content.end;
                return self.cell_replace(if whole { "" } else { "\n" });
            }
            return self.grid(Command::NextRow);
        }
        let line = &self.doc.lines[self.first];
        let eol = self.doc.newline(self.first);
        let text = self.doc.text(self.first);
        let prefix = &text[..text.len() - text.trim_start_matches([' ', '\t']).len()];
        let quote = line.quote.as_ref().map(|r| &self.doc.source[r.clone()]);
        let after = self.range.start - line.range.start;
        // Explicit UTF-16 ranges can land between the CR and LF. There
        // is no editable line prefix at that position.
        let before = text.get(..after)?;
        let trim = || line.range.start + before.trim_end_matches([' ', '\t']).len();
        if self.range.is_empty()
            && let Some((row, item)) = self.owner()
            && self.range.start >= item.content
        {
            let parent = &self.doc.lines[row];
            let setup = &self.doc.source[parent.range.start..item.marker.start];
            if soft {
                let align = item.content - item.marker.start;
                return Some(Plan::type_at(
                    self.range.clone(),
                    format!("{eol}{setup}{}", " ".repeat(align)),
                ));
            }
            if !self.single && row != self.first {
                let align = item.content - item.marker.start;
                return Some(Plan::type_at(
                    trim()..self.range.start,
                    format!("{eol}{setup}{}", " ".repeat(align)),
                ));
            }
            if self.range.start == line.range.end
                && row == self.first
                && self.doc.source[item.content..line.range.end]
                    .trim()
                    .is_empty()
            {
                if !self.single
                    && item.ordinal == 1
                    && row > 0
                    && !self.doc.text(row - 1).trim().is_empty()
                {
                    let at = line.range.start;
                    return Some(Plan::replace(
                        at..at,
                        eol,
                        Selection::caret(self.range.start + eol.len()),
                    ));
                }
                let value = if let Some((i, outer)) = self.sibling(row, true) {
                    let root = &self.doc.source[self.doc.lines[i].range.start..outer.marker.start];
                    format!("{root}{}", self.marker_text(outer, outer.number.map(next)))
                } else {
                    quote.unwrap_or("").to_string()
                };
                let mut plan = Plan::type_at(line.range.clone(), value);
                if let Some(n) = item.number {
                    self.renumber(row, n, &mut plan);
                }
                return Some(plan);
            }
            // A split in a continuation line keeps that line's indentation.
            if row == self.first || self.range.start == line.range.end {
                let new_number = item.number.map(next);
                let setup = quote_prefix(setup, true);
                let mut plan = Plan::type_at(
                    trim()..self.range.start,
                    format!("{eol}{setup}{}", self.marker_text(item, new_number)),
                );
                if self.single
                    && let Some(n) = new_number
                {
                    if row == self.first && self.range.start == line.range.end && quote.is_none() {
                        let digits = item.marker.start..item.marker.end - 1;
                        let canonical = item.number.unwrap().to_string();
                        if canonical.len() < digits.len() {
                            let caret =
                                plan.selection.head.offset.0 - (digits.len() - canonical.len());
                            plan.selection = Selection::caret(caret);
                            plan.edits.insert(0, Edit::new(digits, canonical));
                        }
                    }
                    self.renumber(row, next(n), &mut plan)
                }
                return Some(plan);
            }
        }
        if soft && self.range.is_empty() {
            return Some(Plan::type_at(self.range.clone(), format!("{eol}{prefix}")));
        }
        if let Some(q) = quote
            && self.range.is_empty()
            && after >= q.trim_end().len()
            && !matches!(line.block, Block::Code(_))
        {
            if self.first > 0 && text.trim_end() == q.trim_end() {
                let previous = &self.doc.lines[self.first - 1];
                let prev = self.doc.text(self.first - 1).trim_end();
                if let Some(i) = q.rfind('>')
                    && prev.ends_with('>')
                    && prev.len() == i + 1
                {
                    return Some(Plan {
                        edits: vec![
                            Edit::new(previous.range.start + i..previous.range.end, ""),
                            Edit::new(line.range.start + i..line.range.end, ""),
                        ],
                        selection: Selection::caret(
                            previous.range.start + i + self.doc.ending(self.first - 1).len() + i,
                        ),
                    });
                }
            }
            return Some(Plan::type_at(
                trim()..self.range.start,
                format!("{eol}{}", quote_prefix(q, false)),
            ));
        }
        self.ordinary_newline()
    }

    pub(super) fn ordinary_newline(&self) -> Option<Plan> {
        let line = &self.doc.lines[self.first];
        let text = self.doc.text(self.first);
        let prefix = &text[..text.len() - text.trim_start_matches([' ', '\t']).len()];
        let after = self.range.start - line.range.start;
        let before = text.get(..after)?;
        let eol = self.doc.newline(self.first);
        // CodeMirror's ordinary newline removes whitespace immediately
        // after the split, and opens an empty row between matching brackets.
        let mut range = self.range.clone();
        let indent = prefix.replace('\t', "    ");
        let mut value = format!("{eol}{indent}");
        let brackets = matches!(
            (before.chars().next_back(), text[after..].chars().next()),
            (Some('('), Some(')')) | (Some('['), Some(']')) | (Some('{'), Some('}'))
        );
        if range.is_empty() && brackets {
            let at = range.start + value.len();
            value.push_str(eol);
            value.push_str(&indent);
            return Some(Plan::replace(range, value, Selection::caret(at)));
        }
        if range.end <= line.range.end {
            let tail = &self.doc.source[range.end..line.range.end];
            range.end += tail.len() - tail.trim_start().len();
        }
        // CodeMirror tests the line prefix up to the absolute UTF-16
        // position. On later lines this can include text after the caret.
        if before.len() < 100
            && before.trim().is_empty()
            && (text.trim().is_empty()
                || self.doc.source[..line.range.start]
                    .encode_utf16()
                    .take(prefix.len() + 1)
                    .count()
                    + before.len()
                    <= prefix.len())
        {
            range.start = line.range.start;
        }
        Some(Plan::type_at(range, value))
    }

    pub(super) fn indent(&self, out: bool) -> Option<Plan> {
        if self.cell().is_some() {
            return self.grid(if out {
                Command::PreviousCell
            } else {
                Command::NextCell
            });
        }
        self.indent_lines(self.first..=self.last, out)
    }

    pub(super) fn indent_lines(
        &self,
        rows: impl Iterator<Item = usize> + Clone,
        out: bool,
    ) -> Option<Plan> {
        let list = rows.clone().any(|i| self.doc.lines[i].item.is_some());
        let mut edits = Vec::new();
        let mut moved = Vec::new();
        let mut a = self.range.start;
        let mut b = self.range.end;
        let mut shift = 0isize;
        for i in rows {
            let row = &self.doc.lines[i];
            if list && row.item.is_none() {
                continue;
            }
            let old_base = if list { self.base(i) } else { row.range.start };
            let mut base = old_base;
            let compact = row.quote.is_some() && self.doc.source[..base].ends_with('>');
            let text = &self.doc.source[base..row.range.end];
            let width = text.len() - text.trim_start_matches([' ', '\t']).len();
            let step = if let Some(item) = &row.item {
                if out {
                    if let Some((idx, parent)) = self.sibling(i, true) {
                        if row.quote.is_some()
                            && !compact
                            && self.doc.source[..self.base(idx)].ends_with('>')
                        {
                            base -= 1;
                        }
                        self.item_indent(i, item)
                            .saturating_sub(self.item_indent(idx, parent))
                    } else {
                        width
                    }
                } else {
                    let Some((prev, parent)) = self.sibling(i, false) else {
                        continue;
                    };
                    let old = (prev + 1..i).find_map(|j| {
                        self.doc.lines[j]
                            .item
                            .as_ref()
                            .map(|s| self.item_indent(j, s))
                    });
                    old.and_then(|n| n.checked_sub(width))
                        .filter(|n| *n > 0)
                        .unwrap_or_else(|| {
                            if parent.number.is_some() {
                                parent.marker.len() + 1
                            } else {
                                4
                            }
                        })
                }
            } else {
                4
            };
            let remove = if out {
                step.min(width) + old_base - base
            } else {
                0
            };
            let value = if out {
                String::new()
            } else {
                " ".repeat(step + usize::from(compact))
            };
            if remove == 0 && value.is_empty() {
                continue;
            }
            let from = base.checked_add_signed(shift)?;
            let map = |pos: usize| {
                if pos < from || (pos == from && compact) {
                    pos
                } else {
                    from + value.len() + pos.saturating_sub(from + remove)
                }
            };
            a = map(a);
            b = map(b);
            shift += value.len() as isize - remove as isize;
            edits.push(Edit::new(base..base + remove, value));
            if row.item.as_ref().is_some_and(|item| item.number.is_some()) {
                moved.push(i);
            }
        }
        let plan = Plan {
            edits,
            selection: self.directed(a, b),
        };
        if moved.is_empty() {
            return Some(plan);
        }
        self.renumber_indent(plan, &moved, out)
    }
}

impl Context<'_> {
    /// Indenting can split an ordered list, join an existing child list or
    /// return a child to the outer list. Resolve that from the proposed text
    /// before committing. The unchanged line numbers identify moved markers.
    fn renumber_indent(&self, mut plan: Plan, moved: &[usize], out: bool) -> Option<Plan> {
        use std::collections::BTreeMap;
        let mut prepared = crate::document::prepare(&self.doc.origin, &plan.edits).ok()?;
        // CommonMark only allows an ordered item starting at 1 to
        // interrupt a paragraph. Seed the prospective child list at 1
        // without changing byte positions or committing this trial text.
        if !out {
            for &row in moved {
                let marker = &self.doc.lines[row].item.as_ref()?.marker;
                let pos = prepared
                    .ranges
                    .partition_point(|r| r.before.end.0 <= marker.start);
                let change = &prepared.ranges[pos.checked_sub(1)?];
                let start = change.after.end.0 + (marker.start - change.before.end.0);
                let char_index = prepared.rope.byte_to_char(start);
                let digits = marker.len() - 1;
                prepared.rope.remove(char_index..char_index + digits);
                prepared.rope.insert(char_index, &format!("{:0digits$}", 1));
            }
        }
        let after = Markdown::parse(&crate::Snapshot {
            document_id: self.doc.document_id.clone(),
            revision: self.doc.revision,
            rope: prepared.rope,
        });
        // Only the destination group and former immediate neighbors can
        // change. Preserve a deliberate restart just before the moved items.
        let mut affected = BTreeMap::<usize, usize>::new();
        let mut remember = |row: usize| {
            if let Some(item) = &after.lines[row].item
                && item.number.is_some()
            {
                let first = affected.entry(item.list).or_insert(row);
                *first = (*first).min(row);
            }
        };
        for &row in moved {
            remember(row);
            let item = self.doc.lines[row].item.as_ref()?;
            let group = &self.doc.lists[item.list];
            if item.ordinal > 0 {
                remember(group[item.ordinal - 1]);
            }
            if let Some(&next_row) = group.get(item.ordinal + 1) {
                remember(next_row);
            }
        }
        let mut numbers = BTreeMap::new();
        for (id, row) in affected {
            let item = after.lines[row].item.as_ref()?;
            let group = &after.lists[id];
            let mut n = item.number?;
            let changed = moved.binary_search(&row).is_ok();
            if item.ordinal == 0 {
                if changed && !out {
                    n = 1
                }
            } else {
                let previous = after.lines[group[item.ordinal - 1]].item.as_ref()?.number?;
                if changed || previous == n {
                    n = next(previous)
                }
            }
            for &i in &group[item.ordinal..] {
                if self.doc.lines[i].item.as_ref()?.number? != n {
                    numbers.insert(i, n);
                }
                n = next(n);
            }
        }
        // Fold a number adjacent to the indentation into the same edit.
        // Selection offsets above were measured after the whitespace edits.
        let mut delta = 0isize;
        for (row, n) in numbers {
            let old = &self.doc.lines[row].item.as_ref()?.marker;
            let new = &after.lines[row].item.as_ref()?.marker;
            let value = n.to_string();
            let start = new.start.checked_add_signed(delta)?;
            let end = start + new.len() - 1;
            for point in [&mut plan.selection.anchor, &mut plan.selection.head] {
                if point.offset.0 > start {
                    point.offset.0 = start + value.len() + point.offset.0.saturating_sub(end)
                }
            }
            delta += value.len() as isize - (new.len() - 1) as isize;
            let index = plan
                .edits
                .partition_point(|edit| edit.range.start.0 <= old.start);
            if let Some(previous) = index.checked_sub(1).map(|p| &mut plan.edits[p])
                && previous.range.end.0 == old.start
            {
                previous.range.end.0 = old.end - 1;
                previous.insert.push_str(&value);
            } else {
                plan.edits
                    .insert(index, Edit::new(old.start..old.end - 1, value));
            }
        }
        Some(plan)
    }
}

fn quote_prefix(raw: &str, before_item: bool) -> String {
    let Some(open) = raw.find('>') else {
        return raw.to_owned();
    };
    if open == 0 {
        return raw.to_owned();
    }
    if before_item || raw[open + 1..].contains('>') {
        format!(">{}{}", " ".repeat(open), &raw[open + 1..])
    } else {
        raw[open..].to_owned()
    }
}

/// Several Return keys in one ordered list affect the same following
/// siblings. Walk each group once, allocating one number per old or new
/// item, including splits that cross a digit boundary.
pub(super) fn renumber_splits(doc: &Markdown, ranges: &[Selection], plans: &mut [Plan]) {
    use std::collections::BTreeMap;
    let mut groups = BTreeMap::<usize, Vec<(usize, usize)>>::new();
    for (i, s) in ranges.iter().enumerate() {
        let line = doc.line_at(s.start());
        let Some(item) = &doc.lines[line].item else {
            continue;
        };
        if item.number.is_none() || s.start() < item.content {
            continue;
        }
        let [edit] = plans[i].edits.as_slice() else {
            continue;
        };
        if edit.range.end.0 == s.start() && edit.insert.starts_with(doc.newline(line)) {
            groups.entry(item.list).or_default().push((item.ordinal, i));
        }
    }
    for (list, splits) in groups {
        let (first, lead) = splits[0];
        let context = Context::new(doc, ranges[lead], ranges[lead].bytes(), false);
        let mut pending = splits.into_iter().peekable();
        let mut n = None;
        for &row in &doc.lists[list][first..] {
            let Some(item) = &doc.lines[row].item else {
                break;
            };
            let Some(old) = item.number else { break };
            let current = n.unwrap_or(old);
            if current != old {
                // All shared edits follow the first split, so its caret
                // offset stays local to the same plan.
                plans[lead].edits.push(Edit::new(
                    item.marker.start..item.marker.end - 1,
                    current.to_string(),
                ));
            }
            n = Some(next(current));
            while let Some((_, i)) = pending.next_if(|(ordinal, _)| *ordinal == item.ordinal) {
                let edit = &mut plans[i].edits[0];
                let prior = context.marker_text(item, Some(next(old)));
                if let Some(prefix) = edit.insert.strip_suffix(&prior) {
                    edit.insert = format!("{prefix}{}", context.marker_text(item, n));
                    plans[i].selection = Selection::caret(edit.range.start.0 + edit.insert.len());
                    n = n.map(next);
                }
            }
        }
    }
}
