//! Resolve links against the entire workspace, independent of board filters.
use super::{Arc, HashMap, Status, TaskNote};
use std::{collections::HashSet, io};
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

/// A selected target and its existing or proposed ID. Recheck it against
/// both live and persisted tasks before assigning any IDs.
pub struct Prerequisite {
    pub id: Uuid,
    pub task: Arc<TaskNote>,
}

impl Prerequisite {
    pub fn changed(&self) -> io::Error {
        io::Error::other(format!(
            "“{}” changed or can’t be identified. Remove the link and choose the task again.",
            self.task.fields.title
        ))
    }

    pub fn check(
        &self,
        graph: &Dependencies,
        notes: &[Arc<TaskNote>],
        source: Option<&TaskNote>,
    ) -> io::Result<()> {
        let current = notes
            .iter()
            .find(|t| t.path == self.task.path)
            .ok_or_else(|| self.changed())?;
        // A retry can find the ID already assigned by this very draft.
        let assigned = self.task.id.is_none() && current.id == Some(self.id);
        if self.id.is_nil()
            || current.status != Status::Open
            || !current.issues.is_empty()
            || (self.task.version != current.version && !assigned)
            || graph.ambiguous(self.id)
            || graph
                .get(self.id)
                .is_some_and(|target| target.path != self.task.path)
            || current.id.is_some_and(|id| id != self.id)
        {
            return Err(self.changed());
        }
        if source.is_some_and(|source| graph.would_cycle(source, current)) {
            return Err(io::Error::other(
                "This link would create a dependency loop. Choose a different task.",
            ));
        }
        Ok(())
    }
}
