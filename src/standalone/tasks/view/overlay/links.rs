//! Both directions lead to a temporary board visit, so a prerequisite in a
//! different project doesn't replace the user's filters or selected card.
use super::*;
use uuid::Uuid;

impl board::Dependencies {
    pub(in crate::standalone::tasks::view) fn missing_label(&self, id: Uuid) -> String {
        let label = if self.ambiguous(id) {
            "Duplicate task ID"
        } else {
            "Missing task"
        };
        format!("{label} ({:.8})", id.to_string())
    }

    pub(in crate::standalone::tasks::view) fn blocker_summary(
        &self,
        task: &TaskNote,
    ) -> Option<String> {
        let mut parts = Vec::new();
        for &id in &task.fields.dependencies {
            if self.satisfied(id) {
                continue;
            }
            parts.push(match self.get(id) {
                None => self.missing_label(id),
                Some(t) if !t.issues.is_empty() => format!("{} (check metadata)", t.fields.title),
                Some(t) if t.status == Status::Cancelled => {
                    format!("{} (cancelled)", t.fields.title)
                }
                Some(t) => t.fields.title.clone(),
            });
        }
        match (parts.is_empty(), task.fields.blocked_by.as_deref()) {
            (true, None) => None,
            (true, Some(reason)) => Some(format!("Blocked. {reason}")),
            (false, None) => Some(format!("Blocked by {}", parts.join(", "))),
            (false, Some(reason)) => Some(format!("Blocked by {}. {reason}", parts.join(", "))),
        }
    }
}

fn visit_option(task: &Arc<TaskNote>, board: bool) -> Item {
    let status = match task.status {
        Status::Done => "Done",
        Status::Cancelled => "Cancelled",
        Status::Open => task.fields.stage.label(),
    };
    Item::action(
        task.fields.title.clone(),
        Choice::Task(CardAction::Visit(task.clone())),
    )
    .icon(if !board {
        icons::FILE_TEXT
    } else if task.status == Status::Done {
        icons::CHECK
    } else {
        icons::TASK
    })
    .detail(format!(
        "{}{}, {status}, {}",
        if board { "" } else { "Open note, " },
        task.fields.project,
        task.path.display()
    ))
}

impl Tasks {
    pub(super) fn related_task_options(&self, task: &TaskNote, rows: &mut Vec<Item>) {
        let links = &self.view.dependencies;
        let today = note::today();
        let option =
            |task: &Arc<TaskNote>| visit_option(task, self.prefs.status_visible(task, today));
        if !task.fields.dependencies.is_empty() {
            let items = task
                .fields
                .dependencies
                .iter()
                .map(|&id| match links.get(id) {
                    Some(target) => option(target),
                    None => Item::action(links.missing_label(id), Choice::Task(CardAction::Edit))
                        .detail("Edit task to remove this link")
                        .icon(icons::BAN)
                        .disabled(!task.issues.is_empty()),
                })
                .collect();
            let label = if task
                .fields
                .dependencies
                .iter()
                .all(|&id| links.satisfied(id))
            {
                "Prerequisites"
            } else {
                "Blocked by"
            };
            rows.push(Item::submenu(label, items).icon(icons::LINK));
        }
        let children = links.dependents(task);
        if !children.is_empty() {
            let label = if task.status == Status::Done {
                "Dependent tasks"
            } else {
                "Blocks"
            };
            rows.push(
                Item::submenu(label, children.iter().map(option).collect())
                    .icon(icons::ARROW_RIGHT),
            );
        }
    }
}

impl AppView {
    pub(in crate::standalone::tasks::view) fn visit_linked_task(
        &mut self,
        from: &TaskNote,
        to: &Arc<TaskNote>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.tasks.shown || !self.tasks.loaded {
            return;
        }
        let view = &self.tasks.view;
        let current = |task: &TaskNote| {
            view.ordered
                .iter()
                .any(|t| t.path == task.path && t.version == task.version)
        };
        let points_to = |a: &TaskNote, b: &TaskNote| {
            b.id.is_some_and(|id| {
                a.fields.dependencies.contains(&id)
                    && view.dependencies.get(id).is_some_and(|t| t.path == b.path)
            })
        };
        if !current(from) || !current(to) || !(points_to(from, to) || points_to(to, from)) {
            self.tasks.error = Some("That task link changed. Check the card again.".into());
            cx.notify();
            return;
        }
        if self.park_board_draft(w, cx) && self.can_change_tab(cx) {
            if self.tasks.prefs.status_visible(to, note::today()) {
                self.reveal_task_card(to, w, cx);
            } else {
                // A cancelled or archived task has no lane to reveal.
                // Leave the return point and original cursor untouched.
                self.open_task_editor(to.path.clone(), None, w, cx);
            }
        }
    }
}
