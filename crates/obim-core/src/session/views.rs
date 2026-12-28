//! A second view owns its selection and history. Send exact transaction maps
//! and a copy-on-write snapshot to it, never a whole-document replacement.
use super::*;

#[derive(Default)]
pub(super) struct Outgoing {
    before: Option<Snapshot>,
    batches: Vec<Vec<ChangedRange>>,
}

pub struct ViewChange {
    before: Snapshot,
    after: Snapshot,
    changes: ChangeMap,
}

impl ViewChange {
    pub fn snapshot(&self) -> &Snapshot {
        &self.after
    }

    /// Prepare a single external revision off the UI thread. Each recipient
    /// maps its own selection and local history through the same ranges.
    pub fn from_external(before: Snapshot, edits: &[Edit]) -> Result<Self, EditorError> {
        let prepared = prepare(before.text(), edits)?;
        let mut after = before.clone();
        after.revision = Revision(
            before
                .revision
                .0
                .checked_add(1)
                .ok_or(EditorError::Overflow)?,
        );
        after.rope = prepared.rope;
        Ok(Self {
            before,
            after,
            changes: ChangeMap {
                batches: vec![prepared.ranges],
            },
        })
    }
}

impl Session {
    /// Enable delivery for editors with peers. Ordinary editors incur no
    /// change-log allocations and do not retain their previous snapshots.
    pub fn share_view(&mut self, shared: bool) {
        if shared {
            self.sharing.get_or_insert_with(Default::default);
        } else {
            self.sharing = None;
        }
    }

    pub(super) fn publish(&mut self, batches: &[Vec<ChangedRange>]) {
        if let Some(out) = &mut self.sharing {
            out.before.get_or_insert_with(|| self.snapshot.clone());
            out.batches.extend_from_slice(batches);
        }
    }

    pub fn has_view_change(&self) -> bool {
        self.sharing.as_ref().is_some_and(|s| s.before.is_some())
    }

    /// Coalesced host notifications can cover multiple commits (e.g. IME).
    pub fn take_view_change(&mut self) -> Option<ViewChange> {
        let out = self.sharing.as_mut()?;
        Some(ViewChange {
            before: out.before.take()?,
            after: self.snapshot.clone(),
            changes: ChangeMap {
                batches: std::mem::take(&mut out.batches),
            },
        })
    }

    /// Validate every recipient before delivering a host revision to
    /// multiple views. A rejected view must never leave the others ahead.
    pub fn can_receive_view_change(&self, change: &ViewChange) -> bool {
        self.incoming_selections(change).is_ok()
    }

    fn incoming_selections(&self, change: &ViewChange) -> Result<SelectionSet, EditorError> {
        self.live()?;
        self.expected(change.before.revision)?;
        if self.has_view_change()
            || self.snapshot.document_id != change.before.document_id
            || !self.snapshot.text().is_instance(change.before.text())
        {
            return Err(EditorError::StaleRevision);
        }
        let selections = map_selection(&self.selection, &change.changes);
        validate_all(change.after.text(), &selections)?;
        Ok(selections)
    }

    /// Accept a peer's revision without recording it as a local undo step.
    pub fn receive_view_change(&mut self, change: &ViewChange) -> Result<Commit, EditorError> {
        let selections = self.incoming_selections(change)?;
        self.close_history_group();
        for entry in [self.undo.last_mut(), self.redo.last_mut()]
            .into_iter()
            .flatten()
        {
            entry.defer(&change.changes);
        }
        self.selection = selections;
        self.snapshot = change.after.clone();
        Ok(Commit {
            before_revision: change.before.revision,
            after_revision: change.after.revision,
            origin: Origin::Host,
            selection: self.selection(),
            selections: self.selection.clone(),
            changed_ranges: change.changes.batches.clone(),
            change_map: change.changes.clone(),
        })
    }

    // Rebase only when this view uses Undo or Redo. Typing in the other
    // pane never walks this view's entire history. A newer edit may have
    // replaced a local change completely, in which case skip that change.
    pub(super) fn rebase_top(&mut self, redo: bool) {
        let stack = if redo { &mut self.redo } else { &mut self.undo };
        while stack
            .last()
            .is_some_and(|entry| !entry.remote.batches.is_empty())
        {
            let mut entry = stack.pop().unwrap();
            let remote = entry.rebase(redo, self.snapshot.text());
            if let Some(older) = stack.last_mut() {
                older.defer(&remote);
            }
            if !entry.batches.is_empty() {
                stack.push(entry);
                break;
            }
        }
    }
}

fn map_selection(set: &SelectionSet, map: &ChangeMap) -> SelectionSet {
    set.map(|s| {
        let mut mapped = s;
        // Don't extend a selection when another view types at its far edge.
        let end = s.end();
        for point in [&mut mapped.anchor, &mut mapped.head] {
            let mut p = *point;
            if !s.is_empty() && p.offset.0 == end {
                p.affinity = Affinity::Left;
            }
            point.offset = map.map(p).offset;
        }
        Ok(mapped)
    })
    .expect("mapping retains a primary selection")
}

impl HistoryEntry {
    fn defer(&mut self, changes: &ChangeMap) {
        for batch in &changes.batches {
            if batch.is_empty() {
                continue;
            }
            // Common case: an entire run of typing in the other view is one
            // insertion from this history entry's point of view.
            if let Some([last]) = self.remote.batches.last_mut().map(Vec::as_mut_slice)
                && let [new] = batch.as_slice()
                && last.before.is_empty()
                && new.before.is_empty()
                && (last.after.start..=last.after.end).contains(&new.before.start)
            {
                last.after.end.0 += new.after.end.0 - new.after.start.0;
                continue;
            }
            self.remote.batches.push(batch.clone());
        }
    }

    fn rebase(&mut self, redo: bool, text: &Rope) -> ChangeMap {
        let mut remote = std::mem::take(&mut self.remote);
        let (start, end) = if redo {
            (&mut self.before, &mut self.after)
        } else {
            (&mut self.after, &mut self.before)
        };
        *start = map_selection(start, &remote);
        let mut rope = text.clone();
        let mut pending = std::mem::take(&mut self.batches);
        if redo {
            pending.reverse()
        }
        for batch in pending.into_iter().rev() {
            let (edits, opposite) = if redo {
                (batch.forward, batch.inverse)
            } else {
                (batch.inverse, batch.forward)
            };
            if let Some((prepared, next)) = rebase_batch(&rope, edits, &opposite, &remote) {
                remote = next;
                rope = prepared.rope;
                if !prepared.forward.is_empty() {
                    let (forward, inverse) = if redo {
                        (prepared.forward, prepared.inverse)
                    } else {
                        (prepared.inverse, prepared.forward)
                    };
                    self.batches.push(Batch { forward, inverse });
                }
            } else {
                // A peer replaced these bytes. Retain the peer's text. Older
                // local operations still map through the skipped batch.
                remote.batches.insert(0, ranges(&opposite));
            }
        }
        if !redo {
            self.batches.reverse()
        }
        *end = map_selection(end, &remote);
        remote
    }
}

fn ranges(edits: &[Edit]) -> Vec<ChangedRange> {
    let mut shift = 0isize;
    edits
        .iter()
        .map(|edit| {
            let start = edit.range.start.0.checked_add_signed(shift).unwrap();
            let end = start + edit.insert.len();
            shift = end as isize - edit.range.end.0 as isize;
            ChangedRange {
                before: edit.range.clone(),
                after: ByteOffset(start)..ByteOffset(end),
            }
        })
        .collect()
}

// Commute two disjoint batches in their common input coordinates. Order
// simultaneous insertions consistently. Crossing a replacement's interior
// is ambiguous: never let local Undo remove characters entered by a peer.
fn translate(
    batch: &[ChangedRange],
    over: &[ChangedRange],
    after_ties: bool,
) -> Option<Vec<ChangedRange>> {
    let mut passed = 0;
    let mut shift = 0isize;
    let mut mapped = Vec::with_capacity(batch.len());
    for edit in batch {
        while let Some(other) = over.get(passed) {
            let tie = other.before.is_empty()
                && edit.before.is_empty()
                && other.before.start == edit.before.start;
            if other.before.end > edit.before.start || tie && !after_ties {
                break;
            }
            shift = other.after.end.0 as isize - other.before.end.0 as isize;
            passed += 1;
        }
        if let Some(other) = over.get(passed)
            && other.before.start < edit.before.end
        {
            return None;
        }
        let at = |point: ByteOffset| point.0.checked_add_signed(shift).map(ByteOffset);
        mapped.push(ChangedRange {
            before: at(edit.before.start)?..at(edit.before.end)?,
            after: at(edit.after.start)?..at(edit.after.end)?,
        });
    }
    Some(mapped)
}

fn commute(edits: &[Edit], remote: &ChangeMap) -> Option<(Vec<ChangedRange>, ChangeMap)> {
    let mut local = ranges(edits);
    let mut next = ChangeMap::default();
    for peer in &remote.batches {
        next.batches.push(translate(peer, &local, false)?);
        local = translate(&local, peer, true)?;
    }
    Some((local, next))
}

// For overlapping edits keep only surviving spans of the original operation.
// Split a deletion around another pane's inserted text. A fully overwritten
// edit has no surviving target and must not restore stale text over its peer.
fn surviving(edits: Vec<Edit>, peer: &[ChangedRange]) -> Vec<Edit> {
    let mut output: Vec<Edit> = Vec::new();
    let mut push = |span: std::ops::Range<usize>, insert: &mut String| {
        if let Some(last) = output.last_mut()
            && last.range.end.0 == span.start
        {
            last.range.end = ByteOffset(span.end);
            last.insert.push_str(insert);
            insert.clear();
        } else {
            output.push(Edit::new(span, std::mem::take(insert)));
        }
    };
    for edit in edits {
        let start = edit.range.start.0;
        let end = edit.range.end.0;
        let mut insert = edit.insert;
        let mut cursor = start;
        let first = peer.partition_point(|change| change.before.end.0 <= start);
        let mut shift = if first == 0 {
            0
        } else {
            peer[first - 1].after.end.0 as isize - peer[first - 1].before.end.0 as isize
        };
        for change in &peer[first..] {
            if change.before.start.0 >= end {
                break;
            }
            if change.before.start.0 > cursor {
                push(
                    cursor.checked_add_signed(shift).unwrap()..change.after.start.0,
                    &mut insert,
                );
            }
            cursor = change.before.end.0;
            shift = change.after.end.0 as isize - change.before.end.0 as isize;
        }
        if cursor < end || (cursor == end && start == end) {
            push(
                cursor.checked_add_signed(shift).unwrap()..end.checked_add_signed(shift).unwrap(),
                &mut insert,
            );
        }
    }
    output
}

fn rebase_batch(
    rope: &Rope,
    mut edits: Vec<Edit>,
    opposite: &[Edit],
    remote: &ChangeMap,
) -> Option<(crate::document::Prepared, ChangeMap)> {
    if let Some((local, next)) = commute(&edits, remote) {
        for (edit, change) in edits.iter_mut().zip(local) {
            edit.range = change.before;
        }
        return Some((prepare(rope, &edits).ok()?, next));
    }
    for peer in &remote.batches {
        edits = surviving(edits, peer);
        if edits.is_empty() {
            return None;
        }
    }
    let prepared = prepare(rope, &edits).ok()?;
    // The path through the original operation, peer changes, then the
    // projected reverse operation also maps the next history entry.
    let mut next = ChangeMap::default();
    next.batches.push(ranges(opposite));
    next.batches.extend_from_slice(&remote.batches);
    next.batches.push(prepared.ranges.clone());
    Some((prepared, next))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn views(text: &str) -> (Session, Session) {
        let mut a = Session::new("one".into(), text);
        a.share_view(true);
        let mut b = a.fork_view();
        b.share_view(true);
        (a, b)
    }
    fn edit(s: &mut Session, range: std::ops::Range<usize>, text: &str) {
        s.apply_host_edits(s.snapshot().revision, vec![Edit::new(range, text)])
            .unwrap();
    }
    fn send(from: &mut Session, to: &mut Session, expected: &str) {
        let change = from.take_view_change().unwrap();
        to.receive_view_change(&change).unwrap();
        assert_eq!(to.snapshot().text(), expected);
        assert!(to.snapshot().text().is_instance(from.snapshot().text()));
        assert!(!to.has_view_change());
        assert_eq!(to.snapshot().revision, from.snapshot().revision);
    }
    #[test]
    fn external_replacement_moves_the_selection_and_local_undo_redo_preserve_the_peer() {
        let (mut a, mut b) = views("title\nbody\n");
        a.select(Revision(0), Selection::caret(8)).unwrap();
        edit(&mut a, 6..10, "my draft");
        send(&mut a, &mut b, "title\nmy draft\n");
        assert!(!b.can_undo());
        edit(&mut b, 0..0, "remote ");
        send(&mut b, &mut a, "remote title\nmy draft\n");
        assert_eq!(a.selection(), Selection::caret(21));
        a.undo().unwrap().unwrap();
        send(&mut a, &mut b, "remote title\nbody\n");
        assert_eq!(a.selection(), Selection::caret(15));
        a.redo().unwrap().unwrap();
        send(&mut a, &mut b, "remote title\nmy draft\n");
        b.undo().unwrap().unwrap();
        send(&mut b, &mut a, "title\nmy draft\n");
        a.undo().unwrap().unwrap();
        send(&mut a, &mut b, "title\nbody\n");
        b.redo().unwrap().unwrap();
        send(&mut b, &mut a, "remote title\nbody\n");
        a.redo().unwrap().unwrap();
        send(&mut a, &mut b, "remote title\nmy draft\n");
    }
    #[test]
    fn read_only_peer_maps_direction_primary_and_multiple_exact_ranges() {
        let (mut a, mut b) = views("ab🌟cd🌟ef");
        let select = |s, e, t| {
            SelectionSet::new(vec![Selection::range(e, s), Selection::caret(t)], 1).unwrap()
        };
        b.select_many(Revision(0), select(6, 8, 13)).unwrap();
        b.set_read_only(true).unwrap();
        a.apply_host_edits(
            Revision(0),
            vec![Edit::new(0..0, "xx"), Edit::new(8..8, "***")],
        )
        .unwrap();
        edit(&mut a, 0..1, "😀");
        send(&mut a, &mut b, "😀xab🌟cd***🌟ef");
        assert_eq!(b.selections(), &select(11, 13, 21));
        assert!(b.is_read_only());
        a.undo().unwrap().unwrap();
        a.undo().unwrap().unwrap();
        send(&mut a, &mut b, "ab🌟cd🌟ef");
        assert_eq!(b.selections(), &select(6, 8, 13));
        assert_eq!(b.undo().unwrap_err(), EditorError::ReadOnly);
    }
    #[test]
    fn simultaneous_insertions_and_a_remote_edit_during_redo_preserve_both_histories() {
        let (mut a, mut b) = views("end");
        edit(&mut a, 0..0, "A");
        send(&mut a, &mut b, "Aend");
        edit(&mut b, 0..0, "B");
        send(&mut b, &mut a, "BAend");
        a.undo().unwrap();
        send(&mut a, &mut b, "Bend");
        edit(&mut b, 1..1, "C");
        send(&mut b, &mut a, "BCend");
        a.redo().unwrap();
        send(&mut a, &mut b, "BCAend");
        b.undo().unwrap();
        send(&mut b, &mut a, "BAend");
        b.undo().unwrap();
        send(&mut b, &mut a, "Aend");
    }
    #[test]
    fn overlapping_overwrite_does_not_remove_peer_text_and_earlier_disjoint_undo_survives() {
        let (mut a, mut b) = views("0123");
        edit(&mut a, 0..0, "first ");
        edit(&mut a, 7..9, "mine");
        send(&mut a, &mut b, "first 0mine3");
        edit(&mut b, 7..11, "theirs");
        send(&mut b, &mut a, "first 0theirs3");
        a.undo().unwrap().unwrap();
        send(&mut a, &mut b, "0theirs3");
        assert!(!a.can_undo());
        a.redo().unwrap();
        send(&mut a, &mut b, "first 0theirs3");
        b.undo().unwrap();
        send(&mut b, &mut a, "first 0mine3");
    }
    #[test]
    fn undo_of_a_paste_preserves_an_insertion_inside_it_and_redo_rebuilds_both_sides() {
        let (mut a, mut b) = views("[]");
        edit(&mut a, 1..1, "a⭐z");
        send(&mut a, &mut b, "[a⭐z]");
        edit(&mut b, 2..2, "👋");
        send(&mut b, &mut a, "[a👋⭐z]");
        a.undo().unwrap().unwrap();
        send(&mut a, &mut b, "[👋]");
        a.redo().unwrap().unwrap();
        send(&mut a, &mut b, "[a👋⭐z]");
        b.undo().unwrap().unwrap();
        send(&mut b, &mut a, "[a⭐z]");
    }

    #[test]
    fn mixed_unicode_changes_preserve_every_other_panes_inserted_character() {
        // Reference model: each writer inserts its own unique codepoints.
        // Undo removes only the last codepoint belonging to that writer.
        for seed in 1..=16u32 {
            let (mut a, mut b) = views("🪐");
            let mut rng = seed;
            let mut expected = vec!['🪐'];
            let mut local: [Vec<char>; 2] = Default::default();
            for step in 1..=360u32 {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let writer = (rng >> 31) as usize;
                let (from, to) = if writer == 0 {
                    (&mut a, &mut b)
                } else {
                    (&mut b, &mut a)
                };
                if !local[writer].is_empty() && rng % 10 < 4 {
                    let last = local[writer].pop().unwrap();
                    from.undo().unwrap().unwrap();
                    expected.retain(|c| *c != last);
                } else {
                    let at = ((rng >> 8) as usize) % (expected.len() + 1);
                    let c = char::from_u32(0x3900 + step).unwrap();
                    let byte = expected[..at].iter().map(|c| c.len_utf8()).sum();
                    edit(from, byte..byte, &c.to_string());
                    expected.insert(at, c);
                    local[writer].push(c);
                }
                send(from, to, &expected.iter().collect::<String>());
            }
        }
    }

    #[test]
    fn three_views_keep_peer_text_through_overlapping_unicode_replacements_undo_and_redo() {
        // Each pane inserts its own alphabet. Undo can restore text that this
        // pane deleted, but it may never remove the other panes' live text.
        let alphabets = ['é', '海', '🪐'];
        for seed in 1..=32u32 {
            let (a, b) = views("start");
            let mut c = a.fork_view();
            c.share_view(true);
            let mut panes = [a, b, c];
            let mut rng = seed;
            let mut next = |limit: usize| {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                (rng >> 8) as usize % limit
            };
            for step in 0..320 {
                let writer = next(panes.len());
                let view = &mut panes[writer];
                let snapshot = view.snapshot();
                let text = snapshot.text();
                match next(10) {
                    0..=2 => {
                        view.undo().unwrap();
                        let result = view.snapshot();
                        let mut after = result.text().chars();
                        for ch in text.chars().filter(|ch| *ch != alphabets[writer]) {
                            assert!(
                                after.any(|item| item == ch),
                                "lost {ch} in seed {seed}, step {step}, pane {writer}: {text} -> {}",
                                result.text()
                            );
                        }
                    }
                    3 => {
                        view.redo().unwrap();
                    }
                    _ => {
                        let start = next(text.len_chars() + 1);
                        let end = (start + next(5)).min(text.len_chars());
                        let a = text.char_to_byte(start);
                        let b = text.char_to_byte(end);
                        let replacement = alphabets[writer].to_string().repeat(next(5));
                        view.select(snapshot.revision, Selection::range(b, a))
                            .unwrap();
                        edit(view, a..b, &replacement);
                    }
                }
                if let Some(change) = view.take_view_change() {
                    for (id, other) in panes.iter_mut().enumerate() {
                        if id != writer {
                            other.receive_view_change(&change).unwrap();
                            assert!(other.snapshot().text().is_instance(change.after.text()));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_stale_delivery_cannot_overwrite_a_different_live_edit() {
        let (mut a, mut b) = views("text");
        edit(&mut a, 0..0, "A");
        edit(&mut b, 0..0, "B");
        assert_eq!(
            b.receive_view_change(&a.take_view_change().unwrap())
                .unwrap_err(),
            EditorError::StaleRevision
        );
        assert_eq!(b.snapshot().text(), "Btext");
    }
}
