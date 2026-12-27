//! Resolve links against the entire workspace, independent of board filters.
use super::{Arc, HashMap, Status, TaskNote};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Default)]
pub struct Dependencies {
    // A duplicated ID is ambiguous even if one of the copies is closed.
    targets: HashMap<Uuid, Option<Arc<TaskNote>>>,
    incoming: HashMap<Uuid, Vec<Arc<TaskNote>>>,
}

impl Dependencies {
    pub fn new(notes: &[Arc<TaskNote>]) -> Self {
        let mut index = Self::default();
        for task in notes {
            if let Some(id) = task.id {
                index
                    .targets
                    .entry(id)
                    .and_modify(|entry| *entry = None)
                    .or_insert_with(|| Some(task.clone()));
            }
            for &id in &task.fields.dependencies {
                index.incoming.entry(id).or_default().push(task.clone());
            }
        }
        index
    }

    pub fn get(&self, id: Uuid) -> Option<&Arc<TaskNote>> {
        self.targets.get(&id)?.as_ref()
    }

    pub fn ambiguous(&self, id: Uuid) -> bool {
        matches!(self.targets.get(&id), Some(None))
    }

    pub fn dependents(&self, task: &TaskNote) -> &[Arc<TaskNote>] {
        let Some(id) = task.id else {
            return &[];
        };
        if self.get(id).is_none_or(|target| target.path != task.path) {
            return &[];
        }
        self.incoming.get(&id).map_or(&[], Vec::as_slice)
    }

    pub fn satisfied(&self, id: Uuid) -> bool {
        self.get(id)
            .is_some_and(|target| target.status == Status::Done && target.issues.is_empty())
    }

    pub fn blocked(&self, task: &TaskNote) -> bool {
        task.fields.blocked_by.is_some()
            || task
                .fields
                .dependencies
                .iter()
                .any(|&id| !self.satisfied(id))
    }

    pub fn ready(&self, task: &TaskNote) -> bool {
        task.issues.is_empty() && !self.blocked(task)
    }

    /// Only a path back to the source creates a new cycle. Existing cycles
    /// elsewhere in hand-edited Markdown should neither hang nor prevent a link.
    pub fn would_cycle(&self, source: &TaskNote, target: &TaskNote) -> bool {
        if source.path == target.path {
            return true;
        }
        let Some(source_id) = source.id else {
            return false;
        };
        if target.id == Some(source_id) {
            return true;
        }
        let mut seen = HashSet::new();
        let mut pending = target.fields.dependencies.clone();
        while let Some(id) = pending.pop() {
            if id == source_id {
                return true;
            }
            if seen.insert(id)
                && let Some(task) = self.get(id)
            {
                pending.extend(task.fields.dependencies.iter().copied());
            }
        }
        false
    }
}
