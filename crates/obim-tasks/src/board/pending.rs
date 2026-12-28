//! A draft can carry a deferred board change through recovery.
//! The host verifies the workspace and document identity before replay.
use super::{Key, LayoutChange, OrderEdit, Stage, Status, TaskNote};
use crate::note;
use std::time::UNIX_EPOCH;

/// The journal may replay only the owning note's unpin and guarded order,
/// never an arbitrary pin target or a project edit.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingLayout {
    path: Key,
    status: Status,
    stage: Stage,
    project: String,
    unpin: bool,
    order: Option<OrderEdit>,
}

impl PendingLayout {
    /// Capture the post-edit fields. A draft can only remove its own pin.
    pub fn capture(task: &TaskNote, change: LayoutChange) -> Option<Self> {
        if change.project.is_some() || !task.issues.is_empty() {
            return None;
        }
        let unpin = match change.pin {
            Some((path, false)) if path == task.path && task.status != Status::Open => true,
            Some(_) => return None,
            None => false,
        };
        let pending = Self {
            path: task.path.clone(),
            status: task.status,
            stage: task.fields.stage,
            project: task.fields.project.clone(),
            unpin,
            order: change.order,
        };
        pending.valid().then_some(pending)
    }

    pub fn path(&self) -> &Key {
        &self.path
    }

    /// Check journal data before keeping it, including each path in a move.
    pub fn valid(&self) -> bool {
        (self.unpin || self.order.is_some())
            && (!self.unpin || self.status != Status::Open)
            && self.path.to_str().is_some_and(super::layout::valid_path)
            && self
                .order
                .as_ref()
                .is_none_or(|order| order.valid_for(&self.path))
    }

    fn same_task(&self, task: &TaskNote) -> bool {
        task.path == self.path
            && task.issues.is_empty()
            && task.status == self.status
            && task.fields.stage == self.stage
            && task.fields.project == self.project
    }

    /// A body edit can coexist with the deferred change. Undoing the task
    /// action or changing its destination invalidates that change.
    pub fn matches(&self, source: &str) -> bool {
        self.valid()
            && note::parse(self.path.clone(), source, UNIX_EPOCH)
                .is_some_and(|task| self.same_task(&task))
    }

    /// Resolve against the source actually saved. Layout::edited also checks
    /// the original order at publication time.
    pub fn into_change(self, saved: &str) -> Option<LayoutChange> {
        self.matches(saved).then_some(LayoutChange {
            pin: self.unpin.then_some((self.path, false)),
            order: self.order,
            project: None,
        })
    }

    /// Return false if the owning file vanished or the order became invalid.
    #[must_use]
    pub fn remap(&mut self, map: impl Fn(&Key) -> Option<Key>) -> bool {
        let Some(path) = map(&self.path) else {
            return false;
        };
        self.path = path;
        if let Some(order) = &mut self.order {
            order.original = order.original.iter().filter_map(&map).collect();
            order.next = order.next.iter().filter_map(&map).collect();
        }
        self.valid()
    }

    /// A project rename or removal may also edit this unsaved task.
    pub fn follow_project(&mut self, before: &TaskNote, to: Option<&str>) {
        if self.same_task(before) {
            self.project = to.unwrap_or("Inbox").to_owned();
        }
    }
}
