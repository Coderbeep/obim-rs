use crate::document::{prepare, validate_selection};
use crate::*;
use ropey::Rope;
use std::sync::Arc;
#[cfg(feature = "markdown-editor")]
mod views;
#[cfg(feature = "markdown-editor")]
pub use views::ViewChange;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryGroup {
    Isolated,
    /// Also retains the initial selection across source-no-op IME updates.
    Continue(GroupId),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Input,
    Command,
    Host,
}
#[derive(Clone, Debug)]
pub struct Transaction<S = Selection> {
    pub expected_revision: Revision,
    pub edits: Vec<Edit>,
    pub selection_after: S,
    pub origin: Origin,
    pub history_group: HistoryGroup,
}
#[derive(Clone, Debug)]
pub struct Commit {
    pub before_revision: Revision,
    pub after_revision: Revision,
    /// Ranges for each sequential batch, in that batch's coordinates.
    pub changed_ranges: Vec<Vec<ChangedRange>>,
    pub selection: Selection,
    pub selections: SelectionSet,
    pub change_map: ChangeMap,
    pub origin: Origin,
}
#[derive(Clone, Debug)]
pub struct LifetimeToken {
    owner: Arc<()>,
    generation: u64,
}
struct Batch {
    forward: Vec<Edit>,
    inverse: Vec<Edit>,
}
struct HistoryEntry {
    #[cfg(feature = "markdown-editor")]
    remote: ChangeMap,
    batches: Vec<Batch>,
    before: SelectionSet,
    after: SelectionSet,
    origin: Origin,
}
pub struct Session {
    snapshot: Snapshot,
    selection: SelectionSet,
    #[cfg(feature = "markdown-editor")]
    sharing: Option<views::Outgoing>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    open_group: Option<GroupId>,
    pending_group: Option<(GroupId, SelectionSet)>,
    protected_prefix: usize,
    read_only: bool,
    disposed: bool,
    owner: Arc<()>,
    generation: u64,
}
impl Session {
    pub fn new(id: DocumentId, text: &str) -> Self {
        Self {
            snapshot: Snapshot {
                document_id: id,
                revision: Revision(0),
                rope: Rope::from_str(text),
            },
            selection: SelectionSet::default(),
            #[cfg(feature = "markdown-editor")]
            sharing: None,
            undo: Vec::new(),
            redo: Vec::new(),
            open_group: None,
            pending_group: None,
            protected_prefix: 0,
            read_only: false,
            disposed: false,
            owner: Arc::new(()),
            generation: 0,
        }
    }
    /// Start a separate view at this revision. The rope is copy-on-write.
    /// Input state, pending callbacks and undo groups belong to the new view.
    #[cfg(feature = "markdown-editor")]
    pub fn fork_view(&self) -> Self {
        Self {
            snapshot: self.snapshot(),
            selection: self.selection.clone(),
            read_only: self.read_only,
            ..Self::new(self.snapshot.document_id.clone(), "")
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.clone()
    }
    pub fn selection(&self) -> Selection {
        self.selection.primary()
    }
    pub fn selections(&self) -> &SelectionSet {
        &self.selection
    }
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }
    /// Bytes at the start of the document that user input must never edit or
    /// select. The editor derives this from hidden managed frontmatter.
    pub fn protected_prefix(&self) -> usize {
        self.protected_prefix
    }
    #[cfg(any(test, feature = "markdown-editor"))]
    pub(crate) fn set_protected_prefix(&mut self, prefix: usize) {
        debug_assert!(
            prefix <= self.snapshot.rope.len_bytes()
                && self
                    .snapshot
                    .rope
                    .try_byte_to_char(prefix)
                    .is_ok_and(|i| { self.snapshot.rope.char_to_byte(i) == prefix })
        );
        self.protected_prefix = prefix.min(self.snapshot.rope.len_bytes());
    }
    pub fn can_undo(&self) -> bool {
        !self.read_only && !self.disposed && !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.read_only && !self.disposed && !self.redo.is_empty()
    }
    pub fn is_disposed(&self) -> bool {
        self.disposed
    }
    pub fn lifetime_token(&self) -> LifetimeToken {
        LifetimeToken {
            owner: self.owner.clone(),
            generation: self.generation,
        }
    }
    pub fn accepts(&self, token: &LifetimeToken) -> bool {
        !self.disposed
            && Arc::ptr_eq(&self.owner, &token.owner)
            && self.generation == token.generation
    }
    fn live(&self) -> Result<(), EditorError> {
        if self.disposed {
            Err(EditorError::Disposed)
        } else {
            Ok(())
        }
    }
    fn writable(&self) -> Result<(), EditorError> {
        self.live()?;
        if self.read_only {
            Err(EditorError::ReadOnly)
        } else {
            Ok(())
        }
    }
    fn expected(&self, revision: Revision) -> Result<(), EditorError> {
        if self.snapshot.revision == revision {
            Ok(())
        } else {
            Err(EditorError::StaleRevision)
        }
    }
    fn next_revision(&self) -> Result<Revision, EditorError> {
        self.snapshot
            .revision
            .0
            .checked_add(1)
            .map(Revision)
            .ok_or(EditorError::Overflow)
    }
    pub fn close_history_group(&mut self) {
        self.open_group = None;
        self.pending_group = None;
    }
    pub fn select(&mut self, expected: Revision, selection: Selection) -> Result<(), EditorError> {
        self.select_many(expected, selection.into())
    }
    pub fn select_many(
        &mut self,
        expected: Revision,
        selection: SelectionSet,
    ) -> Result<(), EditorError> {
        self.live()?;
        self.expected(expected)?;
        validate_all(&self.snapshot.rope, &selection)?;
        let selection = self.clamp_selection(selection)?;
        self.selection = selection;
        self.close_history_group();
        Ok(())
    }
    pub fn apply(&mut self, tx: Transaction) -> Result<Commit, EditorError> {
        self.apply_many(Transaction {
            expected_revision: tx.expected_revision,
            edits: tx.edits,
            selection_after: tx.selection_after.into(),
            origin: tx.origin,
            history_group: tx.history_group,
        })
    }
    pub fn apply_many(&mut self, tx: Transaction<SelectionSet>) -> Result<Commit, EditorError> {
        self.writable()?;
        self.expected(tx.expected_revision)?;
        let prepared = prepare(&self.snapshot.rope, &tx.edits)?;
        let body_from = self.protected_prefix;
        if body_from == 0 || tx.origin == Origin::Host {
            return self.commit_prepared(tx, prepared);
        }
        let doc_len = self.snapshot.rope.len_bytes();
        let needs_eof_separator =
            body_from == doc_len && !matches!(self.snapshot.rope.chars().last(), Some('\n' | '\r'));
        let mut accepted: Vec<Edit> = Vec::with_capacity(prepared.forward.len());
        let mut corrections: Vec<ChangedRange> = Vec::new();
        let mut proposed_delta: i128 = 0;
        let mut correction_delta: i128 = 0;
        let mut needs_separator = needs_eof_separator;
        for edit in &prepared.forward {
            let from = edit.range.start.0;
            let to = edit.range.end.0;
            let new_from = (from as i128 + proposed_delta) as usize;
            let new_to = new_from + edit.insert.len();
            proposed_delta += edit.insert.len() as i128 - (to - from) as i128;
            let mut from = from;
            let mut insert = edit.insert.clone();
            let mut prefix = String::new();
            if from < body_from {
                let hidden_end = to.min(body_from);
                prefix = self.snapshot.rope.byte_slice(from..hidden_end).to_string();
                if to < body_from {
                    let after_start = (new_from as i128 + correction_delta) as usize;
                    let after_end = after_start + prefix.len();
                    corrections.push(ChangedRange {
                        before: ByteOffset(new_from)..ByteOffset(new_to),
                        after: ByteOffset(after_start)..ByteOffset(after_end),
                    });
                    correction_delta += prefix.len() as i128 - (new_to - new_from) as i128;
                    continue;
                }
                from = body_from;
            }
            if needs_separator && from == body_from && !insert.is_empty() {
                needs_separator = false;
                if !insert.starts_with(['\n', '\r']) {
                    insert.insert(0, '\n');
                    prefix.push('\n');
                }
            }
            if !prefix.is_empty() {
                let after_start = (new_from as i128 + correction_delta) as usize;
                let after_end = after_start + prefix.len();
                corrections.push(ChangedRange {
                    before: ByteOffset(new_from)..ByteOffset(new_from),
                    after: ByteOffset(after_start)..ByteOffset(after_end),
                });
                correction_delta += prefix.len() as i128;
            }
            if from < to || !insert.is_empty() {
                accepted.push(Edit::new(from..to, insert));
            }
        }
        if corrections.is_empty() {
            let selection_after = clamp_selection(tx.selection_after, body_from)?;
            return self.commit_prepared(
                Transaction {
                    selection_after,
                    ..tx
                },
                prepared,
            );
        }
        if accepted.is_empty() {
            let selection = self.selection.clone();
            return Ok(Commit {
                before_revision: self.snapshot.revision,
                after_revision: self.snapshot.revision,
                changed_ranges: Vec::new(),
                selection: selection.primary(),
                selections: selection,
                change_map: ChangeMap::default(),
                origin: tx.origin,
            });
        }
        let selection_after = tx.selection_after.map(|s| {
            let map = |point: TextPoint| {
                ChangeMap::map_batch(
                    TextPoint::new(point.offset.0, Affinity::Right),
                    &corrections,
                )
                .offset
                .0
                .max(body_from)
            };
            Ok(Selection::range(map(s.anchor), map(s.head)))
        })?;
        let prepared = prepare(&self.snapshot.rope, &accepted)?;
        self.commit_prepared(
            Transaction {
                expected_revision: tx.expected_revision,
                edits: accepted,
                selection_after,
                origin: tx.origin,
                history_group: tx.history_group,
            },
            prepared,
        )
    }
    fn clamp_selection(&self, selection: SelectionSet) -> Result<SelectionSet, EditorError> {
        clamp_selection(selection, self.protected_prefix)
    }

    /// Host-maintained references share editor history. Map all selection
    /// endpoints, including the primary range and backwards selections.
    #[cfg(feature = "markdown-editor")]
    pub(crate) fn apply_host_edits(
        &mut self,
        expected: Revision,
        edits: Vec<Edit>,
    ) -> Result<Commit, EditorError> {
        self.apply_host_group(expected, edits, HistoryGroup::Isolated)
    }

    #[cfg(feature = "markdown-editor")]
    pub(crate) fn apply_host_group(
        &mut self,
        expected: Revision,
        edits: Vec<Edit>,
        history_group: HistoryGroup,
    ) -> Result<Commit, EditorError> {
        self.writable()?;
        self.expected(expected)?;
        let prepared = prepare(&self.snapshot.rope, &edits)?;
        let selection_after = self.selection.map(|s| {
            Ok(Selection {
                anchor: ChangeMap::map_batch(s.anchor, &prepared.ranges),
                head: ChangeMap::map_batch(s.head, &prepared.ranges),
            })
        })?;
        self.commit_prepared(
            Transaction {
                expected_revision: expected,
                edits,
                selection_after,
                origin: Origin::Host,
                history_group,
            },
            prepared,
        )
    }

    fn commit_prepared(
        &mut self,
        tx: Transaction<SelectionSet>,
        prepared: crate::document::Prepared,
    ) -> Result<Commit, EditorError> {
        validate_all(&prepared.rope, &tx.selection_after)?;
        let changed = !prepared.forward.is_empty();
        let next = if changed {
            self.next_revision()?
        } else {
            self.snapshot.revision
        };
        let before_revision = self.snapshot.revision;
        let ranges = if changed {
            vec![prepared.ranges]
        } else {
            Vec::new()
        };
        if changed {
            let batch = Batch {
                forward: prepared.forward,
                inverse: prepared.inverse,
            };
            let group = match tx.history_group {
                HistoryGroup::Continue(id) => Some(id),
                HistoryGroup::Isolated => None,
            };
            if group.is_some() && group == self.open_group {
                let entry = self.undo.last_mut().expect("open group owns an undo entry");
                entry.batches.push(batch);
                entry.after = tx.selection_after.clone();
            } else {
                self.undo.push(HistoryEntry {
                    #[cfg(feature = "markdown-editor")]
                    remote: ChangeMap::default(),
                    batches: vec![batch],
                    before: self
                        .pending_group
                        .as_ref()
                        .filter(|(id, _)| Some(*id) == group)
                        .map_or_else(
                            || self.selection.clone(),
                            |(_, selection)| selection.clone(),
                        ),
                    after: tx.selection_after.clone(),
                    origin: tx.origin,
                });
            }
            self.open_group = group;
            self.pending_group = None;
            self.redo.clear();
            #[cfg(feature = "markdown-editor")]
            self.publish(&ranges);
            self.snapshot.rope = prepared.rope;
            self.snapshot.revision = next;
        } else if let HistoryGroup::Continue(id) = tx.history_group {
            if self.open_group == Some(id) {
                self.undo
                    .last_mut()
                    .expect("open group owns an undo entry")
                    .after = tx.selection_after.clone();
            } else if !matches!(self.pending_group, Some((pending, _)) if pending == id) {
                // IME may move selection before its first source-changing update.
                self.close_history_group();
                self.pending_group = Some((id, self.selection.clone()));
            }
        } else if self.selection != tx.selection_after {
            self.close_history_group();
        }
        self.selection = tx.selection_after;
        Ok(Commit {
            before_revision,
            after_revision: next,
            changed_ranges: ranges.clone(),
            selection: self.selection(),
            selections: self.selection.clone(),
            change_map: ChangeMap { batches: ranges },
            origin: tx.origin,
        })
    }
    /// Roll back only the matching currently open group, without adding redo.
    /// Pending source-no-op groups are closed and return `None`; their selection
    /// is left to the caller. Redo cleared on the first text edit is not restored.
    pub fn cancel_history_group(&mut self, group: GroupId) -> Result<Option<Commit>, EditorError> {
        self.writable()?;
        if self.open_group != Some(group) {
            if matches!(self.pending_group, Some((pending, _)) if pending == group) {
                self.close_history_group();
            }
            return Ok(None);
        }
        let commit = self.history(false)?;
        if commit.is_some() {
            self.redo.pop();
        }
        Ok(commit)
    }
    pub fn undo(&mut self) -> Result<Option<Commit>, EditorError> {
        self.history(false)
    }
    pub fn redo(&mut self) -> Result<Option<Commit>, EditorError> {
        self.history(true)
    }
    fn history(&mut self, redo: bool) -> Result<Option<Commit>, EditorError> {
        self.writable()?;
        #[cfg(feature = "markdown-editor")]
        self.rebase_top(redo);
        let stack = if redo { &self.redo } else { &self.undo };
        let Some(entry) = stack.last() else {
            self.close_history_group();
            return Ok(None);
        };
        let next = self.next_revision()?;
        let mut rope = self.snapshot.rope.clone();
        let mut ranges = Vec::new();
        for index in 0..entry.batches.len() {
            let batch = &entry.batches[if redo {
                index
            } else {
                entry.batches.len() - 1 - index
            }];
            let prepared = prepare(&rope, if redo { &batch.forward } else { &batch.inverse })?;
            rope = prepared.rope;
            ranges.push(prepared.ranges);
        }
        let selection = if redo { &entry.after } else { &entry.before }.clone();
        validate_all(&rope, &selection)?;
        let commit = Commit {
            before_revision: self.snapshot.revision,
            after_revision: next,
            changed_ranges: ranges.clone(),
            change_map: ChangeMap { batches: ranges },
            selection: selection.primary(),
            selections: selection.clone(),
            origin: entry.origin,
        };
        let entry = if redo {
            self.redo.pop().unwrap()
        } else {
            self.undo.pop().unwrap()
        };
        if redo {
            self.undo.push(entry);
        } else {
            self.redo.push(entry);
        }
        #[cfg(feature = "markdown-editor")]
        self.publish(&commit.changed_ranges);
        self.snapshot.rope = rope;
        self.snapshot.revision = next;
        self.selection = selection;
        self.close_history_group();
        Ok(Some(commit))
    }
    pub fn set_read_only(&mut self, read_only: bool) -> Result<(), EditorError> {
        self.live()?;
        self.read_only = read_only;
        self.close_history_group();
        Ok(())
    }
    /// Explicit host replacement resets local history, even for the same identity.
    /// Sibling views use `receive_view_change` to preserve local history.
    pub fn replace_document(&mut self, id: DocumentId, text: &str) -> Result<(), EditorError> {
        self.live()?;
        let revision = self.next_revision()?;
        let generation = self
            .generation
            .checked_add(1)
            .ok_or(EditorError::Overflow)?;
        let rope = Rope::from_str(text);
        self.snapshot = Snapshot {
            document_id: id,
            revision,
            rope,
        };
        self.generation = generation;
        #[cfg(feature = "markdown-editor")]
        {
            self.sharing = None;
        }
        self.selection = SelectionSet::default();
        self.protected_prefix = 0;
        self.undo.clear();
        self.redo.clear();
        self.close_history_group();
        Ok(())
    }
    pub fn dispose(&mut self) {
        self.disposed = true;
        self.close_history_group();
        self.undo.clear();
        self.redo.clear();
    }
}

fn validate_all(rope: &Rope, selections: &SelectionSet) -> Result<(), EditorError> {
    for &range in selections.ranges() {
        validate_selection(rope, range)?;
    }
    Ok(())
}

fn clamp_selection(
    selection: SelectionSet,
    protected_prefix: usize,
) -> Result<SelectionSet, EditorError> {
    if protected_prefix == 0
        || selection
            .ranges()
            .iter()
            .all(|s| s.anchor.offset.0 >= protected_prefix && s.head.offset.0 >= protected_prefix)
    {
        return Ok(selection);
    }
    selection.map(|s| {
        Ok(Selection {
            anchor: TextPoint::new(s.anchor.offset.0.max(protected_prefix), s.anchor.affinity),
            head: TextPoint::new(s.head.offset.0.max(protected_prefix), s.head.affinity),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const HEADER: &str = "---\ntitle: Note\n---";

    fn protected(body: &str) -> Session {
        let text = HEADER.to_owned() + if body.is_empty() { "" } else { "\n" } + body;
        let mut session = Session::new("note".into(), &text);
        session.set_protected_prefix(HEADER.len() + usize::from(!body.is_empty()));
        session
            .select(
                Revision(0),
                Selection::caret(HEADER.len() + usize::from(!body.is_empty())),
            )
            .unwrap();
        session
    }
    fn insert(session: &mut Session, at: usize, text: &str) -> Result<Commit, EditorError> {
        let length = text.len();
        session.apply(Transaction {
            expected_revision: session.snapshot().revision,
            edits: vec![Edit::new(at..at, text)],
            selection_after: Selection::caret(at + length),
            origin: Origin::Input,
            history_group: HistoryGroup::Isolated,
        })
    }

    #[test]
    fn revision_and_generation_overflow_are_atomic() {
        let mut session = Session::new("one".into(), "abc");
        session.snapshot.revision = Revision(u64::MAX);
        let transaction = Transaction {
            expected_revision: Revision(u64::MAX),
            edits: vec![Edit::new(0..1, "x")],
            selection_after: Selection::caret(1),
            origin: Origin::Input,
            history_group: HistoryGroup::Isolated,
        };
        assert_eq!(
            session.apply(transaction).unwrap_err(),
            EditorError::Overflow
        );
        assert_eq!(session.snapshot.rope.to_string(), "abc");
        assert!(session.undo.is_empty());
        assert_eq!(
            session.replace_document("two".into(), "new"),
            Err(EditorError::Overflow)
        );
        session.snapshot.revision = Revision(1);
        session.generation = u64::MAX;
        assert_eq!(
            session.replace_document("two".into(), "new"),
            Err(EditorError::Overflow)
        );
        assert_eq!(session.snapshot.document_id, DocumentId::from("one"));
        assert_eq!(session.snapshot.revision, Revision(1));
        assert_eq!(session.snapshot.rope.to_string(), "abc");
    }

    #[test]
    fn hidden_only_edits_are_rejected_without_history_or_selection() {
        for body in ["", "Body"] {
            let mut session = protected(body);
            let body_from = session.protected_prefix();
            let original = session.snapshot().rope.to_string();
            for edit in [
                Edit::new(body_from - 1..body_from, ""),
                Edit::new(6..8, "value"),
                Edit::new(2..2, "x"),
            ] {
                let commit = session
                    .apply(Transaction {
                        expected_revision: session.snapshot().revision,
                        edits: vec![edit],
                        selection_after: Selection::caret(body_from),
                        origin: Origin::Input,
                        history_group: HistoryGroup::Isolated,
                    })
                    .unwrap();
                assert_eq!(commit.before_revision, commit.after_revision);
                assert!(commit.changed_ranges.is_empty());
                assert_eq!(session.snapshot().rope.to_string(), original);
                assert_eq!(session.snapshot().revision, Revision(0));
                assert!(!session.can_undo());
                assert_eq!(session.selection().head.offset.0, body_from);
            }
        }
    }

    #[test]
    fn crossing_replacement_keeps_hidden_bytes_and_maps_direction() {
        for body in ["", "Body"] {
            let mut session = protected(body);
            let body_from = session.protected_prefix();
            let hidden = session.snapshot().rope.to_string()[..body_from].to_owned();
            let separator = if body.is_empty() { "\n" } else { "" };
            let commit = session
                .apply_many(Transaction {
                    expected_revision: session.snapshot().revision,
                    edits: vec![Edit::new(0..session.snapshot().len_bytes(), "1234567")],
                    selection_after: Selection::range(6, 2).into(),
                    origin: Origin::Input,
                    history_group: HistoryGroup::Isolated,
                })
                .unwrap();
            assert_eq!(commit.after_revision, Revision(1));
            assert_eq!(
                session.snapshot().rope.to_string(),
                format!("{hidden}{separator}1234567")
            );
            let visible = body_from + usize::from(body.is_empty());
            let primary = session.selection();
            assert_eq!(primary.anchor.offset.0, visible + 6);
            assert_eq!(primary.head.offset.0, visible + 2);
            for range in &commit.changed_ranges {
                for change in range {
                    assert!(change.before.start.0 >= body_from);
                    assert!(change.before.end.0 >= body_from);
                }
            }
            assert!(session.undo().unwrap().is_some());
            assert_eq!(
                session.snapshot().rope.to_string(),
                format!("{hidden}{body}")
            );
            assert_eq!(session.snapshot().revision, Revision(2));
            assert!(session.redo().unwrap().is_some());
            assert_eq!(
                session.snapshot().rope.to_string(),
                format!("{hidden}{separator}1234567")
            );
        }
    }

    #[test]
    fn hidden_and_visible_edits_in_one_batch_preserve_body_offset_and_direction() {
        let mut session = protected("abcdef");
        let body_from = session.protected_prefix();
        let hidden = session.snapshot().rope.to_string()[..body_from].to_owned();
        let commit = session
            .apply_many(Transaction {
                expected_revision: Revision(0),
                edits: vec![
                    Edit::new(4..9, "!"),
                    Edit::new(body_from + 1..body_from + 3, "new"),
                ],
                selection_after: Selection::range(body_from, body_from - 3).into(),
                origin: Origin::Input,
                history_group: HistoryGroup::Isolated,
            })
            .unwrap();
        assert_eq!(commit.after_revision, Revision(1));
        assert_eq!(
            session.snapshot().rope.to_string(),
            format!("{hidden}anewdef")
        );
        let primary = session.selection();
        assert_eq!(primary.anchor.offset.0, body_from + 4);
        assert_eq!(primary.head.offset.0, body_from + 1);
        assert!(session.undo().unwrap().is_some());
        assert_eq!(
            session.snapshot().rope.to_string(),
            format!("{hidden}abcdef")
        );
    }

    #[test]
    fn yaml_only_eof_insert_creates_one_separator_and_undo_round_trips() {
        let original = HEADER.to_owned();
        let mut session = Session::new("note".into(), &original);
        session.set_protected_prefix(original.len());
        session
            .select(Revision(0), Selection::caret(original.len()))
            .unwrap();
        for (text, expected) in [("B", "B"), ("o", "Bo"), ("dy", "Body")] {
            let at = session.snapshot().len_bytes();
            insert(&mut session, at, text).unwrap();
            assert_eq!(
                session.snapshot().rope.to_string(),
                format!("{original}\n{expected}")
            );
            assert_eq!(
                session.selection().head.offset.0,
                original.len() + 1 + expected.len()
            );
        }
        assert!(session.undo().unwrap().is_some());
        assert_eq!(
            session.snapshot().rope.to_string(),
            format!("{original}\nBo")
        );
        assert!(session.undo().unwrap().is_some());
        assert_eq!(
            session.snapshot().rope.to_string(),
            format!("{original}\nB")
        );
        assert!(session.undo().unwrap().is_some());
        assert_eq!(session.snapshot().rope.to_string(), original);
        assert_eq!(session.selection().head.offset.0, original.len());
        assert!(session.undo().unwrap().is_none());
        assert!(session.redo().unwrap().is_some());
        assert_eq!(
            session.snapshot().rope.to_string(),
            format!("{original}\nB")
        );
    }

    #[test]
    fn selections_clamp_out_of_hidden_prefix_preserving_direction() {
        let session_text = HEADER.to_owned() + "\nabcdef";
        let mut session = Session::new("note".into(), &session_text);
        let body_from = HEADER.len() + 1;
        session.set_protected_prefix(body_from);
        session
            .select_many(
                Revision(0),
                SelectionSet::new(
                    vec![
                        Selection::range(2, 8),
                        Selection::range(body_from + 1, body_from + 3),
                        Selection::range(body_from + 5, body_from + 4),
                    ],
                    1,
                )
                .unwrap(),
            )
            .unwrap();
        let ranges = session.selections().ranges();
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges[0].bytes(), body_from..body_from);
        assert_eq!(ranges[1].bytes(), body_from + 1..body_from + 3);
        assert_eq!(ranges[2].bytes(), body_from + 4..body_from + 5);
        assert_eq!(
            session.selections().primary().bytes(),
            body_from + 1..body_from + 3
        );
    }

    #[test]
    fn host_edits_can_rebuild_hidden_prefix_and_selection_is_clamped_later() {
        let mut session = protected("Body");
        let body_from = session.protected_prefix();
        let before = session.snapshot();
        let commit = session
            .apply(Transaction {
                expected_revision: Revision(0),
                edits: vec![Edit::new(0..body_from, "---\ntags: [demo]\n---\n")],
                selection_after: Selection::range(1, 5),
                origin: Origin::Host,
                history_group: HistoryGroup::Isolated,
            })
            .unwrap();
        assert_eq!(commit.after_revision, Revision(1));
        assert_eq!(
            session.snapshot().rope.to_string(),
            "---\ntags: [demo]\n---\nBody"
        );
        session.set_protected_prefix(21);
        session
            .select_many(session.snapshot().revision, session.selections().clone())
            .unwrap();
        assert_eq!(session.selection().bytes(), 21..21);
        assert!(before.revision < commit.after_revision);
    }
}
