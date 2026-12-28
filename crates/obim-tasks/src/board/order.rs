//! Manual order uses the full workspace sequence and the saved layout.
//! A drop that leaves the visible lane unchanged must preserve hidden slots.
use super::{Key, Layout, OrderEdit, Projection, Stage, Status, TaskNote};
use std::{path::Path, sync::Arc};

/// Menus place a task at the top. Drops can also target an existing row
/// or the end of the lane.
#[derive(Clone, Copy)]
pub enum Insertion<'a> {
    First,
    Before(&'a Path),
    Last,
}

/// Capture the current sequence before the host chooses a collision-free
/// filename. The final path is only known after exclusive file creation.
pub struct NewTaskPlacement {
    ordered: Vec<Arc<TaskNote>>,
    original: Vec<Key>,
}

impl NewTaskPlacement {
    pub fn first(self, created: &TaskNote) -> Option<OrderEdit> {
        order_after(
            &self.ordered,
            self.original,
            created,
            &created.fields.project,
            created.column(),
            Insertion::First,
        )
    }
}

impl Projection {
    /// An empty workspace needs no layout file for its first task.
    pub fn new_task_placement(&self, layout: &Layout) -> Option<NewTaskPlacement> {
        (!self.ordered.is_empty()).then(|| NewTaskPlacement {
            ordered: self.ordered.clone(),
            original: layout.order.clone(),
        })
    }

    /// Reject stale drags, drops on the same row and no-op moves within a
    /// filtered lane. Hosts can still change stages when manual order is off.
    pub fn can_move(&self, task: &TaskNote, stage: Stage, insertion: Insertion<'_>) -> bool {
        if !self
            .ordered
            .iter()
            .any(|entry| entry.path == task.path && entry.version == task.version)
        {
            return false;
        }
        if task.column() != stage {
            return true;
        }
        let Some(group) = self.groups.get(stage as usize) else {
            return false;
        };
        let lane = &group.tasks;
        let Some(position) = lane.iter().position(|t| t.path == task.path) else {
            return false;
        };
        let destination = match insertion {
            Insertion::First => 0,
            Insertion::Last => lane.len() - 1,
            Insertion::Before(path) if path == task.path.as_ref() => return false,
            Insertion::Before(path) => lane
                .iter()
                .filter(|t| t.path != task.path)
                .take_while(|t| t.path.as_ref() != path)
                .count(),
        };
        position != destination
    }

    /// Prepare a guarded order change. The supplied layout is the one used
    /// to build this projection. Recheck it against storage when publishing.
    pub fn order_edit(
        &self,
        layout: &Layout,
        task: &TaskNote,
        project: &str,
        stage: Stage,
        insertion: Insertion<'_>,
    ) -> Option<OrderEdit> {
        order_after(
            &self.ordered,
            layout.order.clone(),
            task,
            project,
            stage,
            insertion,
        )
    }
}

/// Resolve the destination against the complete sequence, then fill only
/// active slots. Cancelled notes retain their position for reopening.
fn order_after(
    ordered: &[Arc<TaskNote>],
    original: Vec<Key>,
    task: &TaskNote,
    project: &str,
    stage: Stage,
    insertion: Insertion<'_>,
) -> Option<OrderEdit> {
    let remaining: Vec<_> = ordered
        .iter()
        .filter(|t| t.path != task.path && t.status != Status::Cancelled)
        .collect();
    let project = project.to_lowercase();
    let belongs = |n: &&Arc<TaskNote>| {
        n.fields.project.to_lowercase() == project
            && n.status != Status::Cancelled
            && n.column() == stage
    };
    let anchor = match insertion {
        Insertion::First => Some(0),
        Insertion::Before(path) => ordered.iter().position(|n| n.path.as_ref() == path),
        Insertion::Last => None,
    }
    .and_then(|i| {
        ordered[i..]
            .iter()
            .find(|t| t.path != task.path && belongs(t))
    });
    let index = anchor
        .and_then(|a| remaining.iter().position(|t| t.path == a.path))
        .or_else(|| remaining.iter().rposition(belongs).map(|i| i + 1))
        .unwrap_or_default();
    let mut paths: Vec<_> = remaining.iter().map(|t| t.path.clone()).collect();
    paths.insert(index, task.path.clone());
    let mut result = Vec::with_capacity(paths.len());
    let mut next = paths.into_iter();
    if !ordered.iter().any(|t| t.path == task.path) {
        // A newly created file adds one active slot before the saved
        // sequence. Only active paths move through the remaining slots.
        result.push(next.next()?);
    }
    for entry in ordered {
        result.push(if entry.status == Status::Cancelled {
            entry.path.clone()
        } else {
            next.next()?
        });
    }
    let edit = OrderEdit {
        original,
        next: result,
    };
    (next.next().is_none() && edit.valid_for(&task.path)).then_some(edit)
}
