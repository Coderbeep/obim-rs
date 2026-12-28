//! Plan project-wide changes and retries separately from performing writes.
use super::{Assignment, Key, Layout, LayoutChange, Projection, TaskNote};
use std::{
    collections::{BTreeSet, HashSet},
    io,
    path::Path,
    sync::Arc,
};

/// An assignment starts with the entire project, including hidden and
/// completed tasks. Failed writes stay pending until a subsequent attempt.
pub struct ProjectPlan {
    assignment: Assignment,
    pending: BTreeSet<Key>,
    original: HashSet<Key>,
}

impl Projection {
    /// Start a rename or removal from a board built with this layout.
    /// The host must also verify the latest manifest before writing notes.
    pub fn plan_project(
        &self,
        layout: &Layout,
        from: String,
        to: Option<String>,
    ) -> io::Result<ProjectPlan> {
        let project = self
            .projects
            .iter()
            .find(|project| project.name == from)
            .ok_or_else(|| {
                io::Error::other("The project changed. Refresh the board and try again.")
            })?;
        let assignment = Assignment {
            from,
            to,
            configured: project.configured,
        };
        layout.edited(assignment.layout())?;
        let key = assignment.from.to_lowercase();
        if let Some(to) = assignment.to.as_ref().map(|name| name.to_lowercase())
            && key != to
            && self
                .projects
                .iter()
                .any(|project| project.name.to_lowercase() == to)
        {
            return Err(io::Error::other("A project with this name already exists."));
        }
        let pending: BTreeSet<_> = self
            .ordered
            .iter()
            .filter(|t| !assignment.reset_inbox() && t.fields.project.to_lowercase() == key)
            .map(|t| t.path.clone())
            .collect();
        Ok(ProjectPlan {
            assignment,
            original: pending.iter().cloned().collect(),
            pending,
        })
    }
}

impl ProjectPlan {
    pub fn assignment(&self) -> &Assignment {
        &self.assignment
    }

    pub fn pending(&self) -> &BTreeSet<Key> {
        &self.pending
    }

    pub fn remap(&mut self, map: impl Fn(&Key) -> Option<Key>) {
        self.pending = self.pending.iter().filter_map(&map).collect();
        self.original = self.original.iter().filter_map(&map).collect();
    }

    /// Check a fresh workspace snapshot on every attempt. Keep the previous
    /// retry set on error. An unreadable file and a note that has left the
    /// project require different handling, so the host supplies readability.
    pub fn prepare(
        &mut self,
        notes: Vec<Arc<TaskNote>>,
        readable: impl Fn(&Path) -> bool,
    ) -> io::Result<Vec<Arc<TaskNote>>> {
        if self.assignment.reset_inbox() {
            return Ok(vec![]);
        }
        let from = self.assignment.from.to_lowercase();
        let to = self.assignment.to.as_ref().map(|name| name.to_lowercase());
        let mut tasks = vec![];
        for task in notes {
            let project = task.fields.project.to_lowercase();
            if project == from {
                if self.pending.contains(&task.path) {
                    tasks.push(task);
                } else if !self.original.contains(&task.path)
                    || self.assignment.to.as_ref() != Some(&task.fields.project)
                {
                    return Err(io::Error::other(
                        "Project membership changed. Review the board before starting again.",
                    ));
                }
            } else if Some(&project) == to.as_ref() && !self.original.contains(&task.path) {
                return Err(io::Error::other("A project with this name already exists."));
            }
        }
        if let Some(path) = self.pending.iter().find(|p| !readable(p)) {
            return Err(io::Error::other(format!(
                "Couldn’t read {}. Review the board before retrying.",
                path.display()
            )));
        }
        self.pending = tasks.iter().map(|t| t.path.clone()).collect();
        Ok(tasks)
    }

    /// Call after the host has successfully applied the change to a note.
    pub fn applied(&mut self, task: &TaskNote) {
        self.pending.remove(&task.path);
    }

    /// The manifest is always published last. A failed manifest write can
    /// be retried without editing any of the completed notes again.
    pub fn layout_change(&self) -> Option<LayoutChange> {
        self.pending.is_empty().then(|| self.assignment.layout())
    }
}
