//! List indices are transient. Task identity, drag insertion and the keyboard
//! cursor always use the original projection without an editor in it.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Editor {
    #[default]
    None,
    Insert(usize),
    Replace(usize),
}

#[derive(Clone, Copy)]
pub(in crate::standalone::tasks) struct Rows {
    cards: usize,
    draft: bool,
    editor: Editor,
    collapsed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Card(usize),
    Draft,
    Editor,
    Empty,
}

impl Tasks {
    pub(in crate::standalone::tasks) fn lane_rows(&self, group: &Group) -> Rows {
        let collapsed = self.prefs.collapsed.contains(&group.stage);
        let editor = if collapsed {
            Editor::None
        } else if let Some(vacated) = self.form.as_ref().and_then(|form| form.vacated) {
            if let edit::Vacated::Row(stage, index) = vacated
                && group.stage == stage
            {
                Editor::Insert(index.min(group.tasks.len()))
            } else {
                Editor::None
            }
        } else if let Some(stage) = self.inline_stage() {
            if group.stage == stage {
                Editor::Insert(0)
            } else {
                Editor::None
            }
        } else if let Some(path) = self.inline_path()
            && let Some(i) = group
                .tasks
                .iter()
                .position(|task| task.path.as_ref() == path)
        {
            if self.form.as_ref().is_some_and(Form::subtask) {
                Editor::Insert(i + 1)
            } else {
                Editor::Replace(i)
            }
        } else {
            Editor::None
        };
        Rows {
            cards: group.tasks.len(),
            draft: !collapsed && self.column_draft(group.stage).is_some(),
            editor,
            collapsed,
        }
    }
}

impl Rows {
    pub(in crate::standalone::tasks) fn count(self) -> usize {
        self.cards + usize::from(self.draft) + usize::from(matches!(self.editor, Editor::Insert(_)))
    }

    pub(in crate::standalone::tasks) fn stacked_count(self) -> usize {
        // A collapsed group has only its header. An empty expanded group
        // uses the same slot for the empty state and the first draft.
        1 + if self.collapsed {
            0
        } else {
            self.count().max(1)
        }
    }

    pub(in crate::standalone::tasks) fn inline_row(self) -> Option<usize> {
        self.inline_position()
            .map(|pos| pos + usize::from(self.draft))
    }

    // Recovery positions are relative to real tasks, independent of previews.
    pub(in crate::standalone::tasks) fn inline_position(self) -> Option<usize> {
        match self.editor {
            Editor::Insert(i) | Editor::Replace(i) => Some(i),
            Editor::None => None,
        }
    }

    pub(in crate::standalone::tasks) fn card_row(self, i: usize) -> usize {
        i + usize::from(self.draft)
            + usize::from(matches!(self.editor, Editor::Insert(at) if i >= at))
    }

    pub(super) fn at(self, row: usize) -> Row {
        if self.inline_row() == Some(row) {
            return Row::Editor;
        }
        let Some(row) = row.checked_sub(usize::from(self.draft)) else {
            return Row::Draft;
        };
        let index = row - usize::from(matches!(self.editor, Editor::Insert(at) if row > at));
        if index < self.cards {
            Row::Card(index)
        } else {
            Row::Empty
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Editor, Row, Rows};

    fn layout(cards: usize, editor: Editor) -> Rows {
        Rows {
            cards,
            draft: false,
            editor,
            collapsed: false,
        }
    }

    #[test]
    fn inline_creation_occupies_the_first_slot_without_inflating_the_empty_group() {
        let empty = layout(0, Editor::None);
        assert_eq!(empty.stacked_count(), 2);
        assert_eq!(empty.at(0), Row::Empty);
        let first = layout(0, Editor::Insert(0));
        assert_eq!(first.count(), 1);
        assert_eq!(first.stacked_count(), 2);
        assert_eq!(first.at(0), Row::Editor);
        let populated = layout(2, Editor::Insert(0));
        assert_eq!(populated.stacked_count(), 4);
        assert_eq!(populated.at(0), Row::Editor);
        for i in 0..2 {
            assert_eq!(populated.card_row(i), i + 1);
            assert_eq!(populated.at(i + 1), Row::Card(i));
        }
    }

    #[test]
    fn parked_creation_offsets_cards_and_the_active_edit_without_changing_projection_indices() {
        for editor in [Editor::None, Editor::Replace(1), Editor::Insert(2)] {
            let original = layout(3, editor);
            let rows = Rows {
                draft: true,
                ..original
            };
            assert_eq!(rows.at(0), Row::Draft);
            assert_eq!(rows.count(), original.count() + 1);
            assert_eq!(rows.inline_position(), original.inline_row());
            for i in 0..original.count() {
                assert_eq!(rows.at(i + 1), original.at(i));
            }
            for i in 0..3 {
                assert_eq!(rows.card_row(i), original.card_row(i) + 1);
            }
        }
        let empty = Rows {
            draft: true,
            ..layout(0, Editor::None)
        };
        assert_eq!(empty.stacked_count(), 2);
        assert_eq!(empty.at(0), Row::Draft);
    }

    #[test]
    fn inline_edit_replaces_one_card_and_subtask_follows_its_parent() {
        let edit = layout(3, Editor::Replace(1));
        assert_eq!(edit.count(), 3);
        assert_eq!(edit.stacked_count(), 4);
        assert_eq!(edit.at(0), Row::Card(0));
        assert_eq!(edit.at(1), Row::Editor);
        assert_eq!(edit.at(2), Row::Card(2));
        for parent in 0..3 {
            let add = layout(3, Editor::Insert(parent + 1));
            assert_eq!(add.stacked_count(), 5);
            assert_eq!(add.at(parent), Row::Card(parent));
            assert_eq!(add.at(parent + 1), Row::Editor);
            for i in 0..3 {
                assert_eq!(add.at(add.card_row(i)), Row::Card(i));
            }
        }
        let folded = Rows {
            collapsed: true,
            ..layout(3, Editor::None)
        };
        assert_eq!(folded.stacked_count(), 1);
    }
}
