//! A selected prerequisite is a draft until Save. In particular, opening
//! the picker or cancelling a form must never edit a second note.
use super::*;
use uuid::Uuid;

pub(in crate::standalone::tasks) struct Link {
    pub id: Uuid,
    pub remove: FocusHandle,
    // Keep the exact choice, including the version before any ID assignment.
    pub selected: Option<Arc<TaskNote>>,
}

pub(in crate::standalone::tasks) struct Blockers {
    pub expanded: bool,
    pub toggle: FocusHandle,
    pub pick: FocusHandle,
    pub links: Vec<Link>,
}

impl Blockers {
    pub(super) fn new(fields: Option<&Fields>, cx: &App) -> Self {
        Self {
            expanded: fields.is_some_and(|f| f.blocked_by.is_some() || !f.dependencies.is_empty()),
            toggle: cx.focus_handle(),
            pick: cx.focus_handle(),
            links: fields
                .into_iter()
                .flat_map(|f| &f.dependencies)
                .map(|&id| Link {
                    id,
                    remove: cx.focus_handle(),
                    selected: None,
                })
                .collect(),
        }
    }

    pub(super) fn ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.links.iter().map(|link| link.id)
    }

    pub(in crate::standalone::tasks) fn pending(
        &self,
    ) -> impl Iterator<Item = (Uuid, &Arc<TaskNote>)> {
        self.links
            .iter()
            .filter_map(|link| Some((link.id, link.selected.as_ref()?)))
    }

    pub(super) fn changed(&self, task: Option<&TaskNote>) -> bool {
        self.ids().ne(task
            .into_iter()
            .flat_map(|t| t.fields.dependencies.iter().copied()))
    }

    pub(super) fn focused(&self, w: &Window) -> Option<&FocusHandle> {
        [&self.toggle, &self.pick]
            .into_iter()
            .chain(self.links.iter().map(|link| &link.remove))
            .find(|focus| focus.is_focused(w))
    }
}

impl Form {
    pub(in crate::standalone::tasks) fn blocker_count(&self, cx: &App) -> usize {
        self.blockers.links.len() + usize::from(!self.text(Field::BlockedBy, cx).is_empty())
    }

    pub(super) fn candidates(&self, view: &Projection) -> Vec<Arc<TaskNote>> {
        let linked: HashSet<_> = self.blockers.ids().collect();
        let pending: HashSet<_> = self.blockers.pending().map(|(_, t)| &t.path).collect();
        view.ordered
            .iter()
            .filter(|task| {
                task.status == Status::Open
                    && task.issues.is_empty()
                    && self.task.as_ref().is_none_or(|t| t.path != task.path)
                    && !pending.contains(&task.path)
                    && task
                        .id
                        .is_none_or(|id| !linked.contains(&id) && !view.dependencies.ambiguous(id))
            })
            .cloned()
            .collect()
    }
}

impl AppView {
    fn can_edit_blockers(&self, owner: EntityId, cx: &App) -> bool {
        !self.busy
            && self.tasks.form.as_ref().is_some_and(|form| {
                form.kind() == Field::Title
                    && !form.stale(self)
                    && (!form.modal_editor() || form.controls.expanded)
                    && form.items[0].1.entity_id() == owner
                    && form.choices.is_none()
                    && !form.items.iter().any(|(_, field)| {
                        let editor = field.read(cx);
                        editor.input.held()
                            || editor.input.marked().is_some()
                            || editor.context_menu_open(cx)
                    })
            })
    }

    pub(in crate::standalone::tasks) fn toggle_blockers(
        &mut self,
        owner: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_edit_blockers(owner, cx) {
            return;
        }
        let form = self.tasks.form.as_mut().unwrap();
        form.due_picker = None;
        form.blockers.expanded = !form.blockers.expanded;
        form.controls.reveal.set(true);
        if form.blockers.expanded {
            if form.modal_editor() && form.blockers.links.is_empty() {
                form.controls.scroll.scroll_to_bottom();
            }
            let (_, field) = form
                .items
                .iter()
                .find(|(k, _)| *k == Field::BlockedBy)
                .unwrap();
            field.update(cx, |editor, cx| editor.focus(w, cx));
        } else {
            w.focus(&form.blockers.toggle, cx);
        }
        cx.notify();
    }

    pub(in crate::standalone::tasks) fn remove_prerequisite(
        &mut self,
        owner: EntityId,
        id: Uuid,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_edit_blockers(owner, cx) {
            return;
        }
        let form = self.tasks.form.as_mut().unwrap();
        if !form.blockers.expanded {
            return;
        }
        form.blockers.links.retain(|link| link.id != id);
        self.tasks.error = None;
        form.controls.reveal.set(true);
        w.focus(&form.blockers.pick, cx);
        cx.notify();
    }

    pub(super) fn select_prerequisite(
        &mut self,
        task: Arc<TaskNote>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_task_choices(w, cx);
        let Some(form) = self.tasks.form.as_mut() else {
            return;
        };
        let view = &self.tasks.view;
        self.tasks.error = if !view
            .ordered
            .iter()
            .any(|current| current.path == task.path && current.version == task.version)
            || task.id.is_some_and(|id| view.dependencies.ambiguous(id))
        {
            Some("This task changed. Choose it again.".into())
        } else if form
            .task
            .as_ref()
            .is_some_and(|source| view.dependencies.would_cycle(source, &task))
        {
            Some("That task already depends on this one. Choose a different task.".into())
        } else {
            let id = task.id.unwrap_or_else(Uuid::new_v4);
            form.blockers.links.push(Link {
                id,
                remove: cx.focus_handle(),
                // Removing and re-adding the same saved link is a no-op.
                selected: (!form
                    .task
                    .as_ref()
                    .is_some_and(|source| source.fields.dependencies.contains(&id)))
                .then_some(task),
            });
            // Confirm the selection in place even in a short, zoomed dialog.
            if form.modal_editor() {
                form.controls.scroll.scroll_to_bottom();
            }
            None
        };
        cx.notify();
    }
}
