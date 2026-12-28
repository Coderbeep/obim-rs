//! Deadlines, pins and the agenda always use the complete workspace.
//! The board's project selection, collapsed columns and filters are independent.
use super::{Date, DueBucket, Layout, Projection, Stage, Status, TaskNote, sort};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    #[default]
    All,
    Ready,
    Undated,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AgendaBucket {
    Due(DueBucket),
    Undated,
    Blocked,
    Pinned,
}

/// Rows borrow existing tasks. Hosts choose how many to show or expand.
pub struct AgendaGroup<'a> {
    pub bucket: AgendaBucket,
    pub tasks: Vec<&'a Arc<TaskNote>>,
}

impl Projection {
    fn open_tasks(&self) -> impl Iterator<Item = &Arc<TaskNote>> {
        self.ordered
            .iter()
            .filter(|task| task.status == Status::Open)
    }

    /// The daily calendar and the agenda use the same order within a day.
    pub fn due_on(&self, day: Date) -> Vec<&Arc<TaskNote>> {
        let mut due: Vec<_> = self
            .open_tasks()
            .filter(|task| task.fields.due == Some(day))
            .collect();
        due.sort_by(|a, b| sort::agenda(a, b));
        due
    }

    /// Closed tasks are excluded even when their old pin remains on disk.
    pub fn pinned(&self, layout: &Layout) -> Vec<&Arc<TaskNote>> {
        self.open_tasks()
            .filter(|task| layout.pins.contains(&task.path))
            .collect()
    }

    /// Group open work by deadline. A dated blocker stays with its deadline.
    /// Undated work keeps manual order when priority and stage are tied.
    pub fn agenda(&self, today: Date, review: Review) -> Vec<AgendaGroup<'_>> {
        let mut groups = BTreeMap::<AgendaBucket, Vec<_>>::new();
        for task in self.open_tasks() {
            let due = task.fields.due;
            let include = match review {
                Review::All => true,
                Review::Ready => self.dependencies.ready(task),
                Review::Undated => due.is_none(),
                Review::Blocked => self.dependencies.blocked(task),
            };
            if !include {
                continue;
            }
            let bucket = match due {
                Some(day) => AgendaBucket::Due(DueBucket::for_day(day, today)),
                None if self.dependencies.blocked(task) => AgendaBucket::Blocked,
                None => AgendaBucket::Undated,
            };
            groups.entry(bucket).or_default().push(task);
        }
        groups
            .into_iter()
            .map(|(bucket, mut tasks)| {
                if matches!(bucket, AgendaBucket::Due(_)) {
                    tasks.sort_by(|a, b| sort::agenda(a, b));
                } else {
                    tasks.sort_by_key(|task| {
                        let f = &task.fields;
                        let stage = match f.stage {
                            Stage::Doing => 0,
                            Stage::Review => 1,
                            _ => 2,
                        };
                        (f.priority.is_none(), f.priority, stage)
                    });
                }
                AgendaGroup { bucket, tasks }
            })
            .collect()
    }
}
