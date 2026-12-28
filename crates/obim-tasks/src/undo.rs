//! Exact, single-action undo. The host manages expiry and folder identity.
//! Applying the inverse goes through the same version check as any edit.
use crate::{
    board::{Dependencies, RemovedPin},
    note::{self, Change, Key, TaskNote},
};
use obim_core::Edit;
use std::{collections::HashSet, io, sync::Arc, time::SystemTime};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Close,
    Due,
    Blocker,
}

/// The inverse is tied to both the task's path and its exact post-edit
/// contents. A fresh snapshot of a different task cannot authorize it.
pub struct Inverse {
    path: Key,
    version: [u8; 32],
    edit: Edit,
}

impl Inverse {
    pub(crate) fn apply(&self, task: &TaskNote, source: &mut String) -> io::Result<()> {
        let range = self.edit.range.start.0..self.edit.range.end.0;
        if self.path != task.path
            || self.version != task.version
            || source.get(range.clone()).is_none()
        {
            return Err(io::Error::other(
                "This task change can no longer be undone.",
            ));
        }
        source.replace_range(range, &self.edit.insert);
        Ok(())
    }
}

pub struct TaskUndo {
    after: Arc<TaskNote>,
    inverse: Edit,
    restored_links: Vec<Uuid>,
    action: Action,
    /// Filled by the host only after the corresponding layout change succeeds.
    pub removed_pin: Option<RemovedPin>,
}

impl TaskUndo {
    /// Capture the exact result of applying `change` to `original`.
    /// Drafts may use the host's edit time for `modified`.
    pub fn capture(
        before: &TaskNote,
        change: &Change,
        original: &str,
        source: &str,
        modified: SystemTime,
    ) -> Option<Self> {
        let action = match change {
            _ if change.closes_on_board(before) => Action::Close,
            Change::NextDay | Change::Due(_) => Action::Due,
            // A full form can also change the project and its manual order.
            // Offer a single-field reversal only when that is all it changed.
            Change::Fields(fields) => {
                let mut expected = before.fields.clone();
                let action = if expected.due != fields.due {
                    expected.due = fields.due;
                    Action::Due
                } else if expected.blocked_by != fields.blocked_by
                    || expected.dependencies != fields.dependencies
                {
                    expected.blocked_by.clone_from(&fields.blocked_by);
                    expected.dependencies.clone_from(&fields.dependencies);
                    Action::Blocker
                } else {
                    return None;
                };
                if expected != *fields {
                    return None;
                }
                action
            }
            // In particular, applying an Undo cannot create a new notice.
            _ => return None,
        };
        if original == source || before.verify(original).is_err() {
            return None;
        }
        let after = note::parse(before.path.clone(), source, modified)?;
        if !after.issues.is_empty() {
            return None;
        }
        // These commands edit YAML only. Keep the inverse in that header
        // and avoid walking potentially large Markdown bodies character by
        // character when preparing the inverse.
        let body = note::body(original)?;
        let header = &original[..original.len() - body.len()];
        let inverse = note::source_edit(source.strip_suffix(body)?, header);
        let restored_links = if matches!(action, Action::Blocker) && before.id.is_some() {
            let retained: HashSet<_> = after.fields.dependencies.iter().collect();
            before
                .fields
                .dependencies
                .iter()
                .filter(|id| !retained.contains(id))
                .copied()
                .collect()
        } else {
            vec![]
        };
        Some(Self {
            after: Arc::new(after),
            inverse,
            restored_links,
            action,
            removed_pin: None,
        })
    }

    pub fn after(&self) -> &TaskNote {
        &self.after
    }

    pub fn action(&self) -> Action {
        self.action
    }

    /// Check freshly scanned and live tasks before restoring any removed link.
    pub fn restores_links(&self) -> bool {
        !self.restored_links.is_empty()
    }

    pub fn check_dependencies(&self, graph: &Dependencies) -> io::Result<()> {
        if self.restored_links.iter().any(|&id| {
            graph.ambiguous(id)
                || graph
                    .get(id)
                    .is_some_and(|target| graph.would_cycle(&self.after, target))
        }) {
            return Err(io::Error::other(
                "Can’t restore this dependency. The link is ambiguous or would create a loop.",
            ));
        }
        Ok(())
    }

    /// Apply this change to the returned snapshot. Restore a removed pin
    /// only after the note write succeeds, with the layout's own guard.
    pub fn into_change(self) -> (Arc<TaskNote>, Change, Option<RemovedPin>) {
        let inverse = Inverse {
            path: self.after.path.clone(),
            version: self.after.version,
            edit: self.inverse,
        };
        (self.after, Change::Undo(inverse), self.removed_pin)
    }
}
