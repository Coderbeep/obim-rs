//! Navigation belongs to a tab, independently of the current editor entity.
//! Only a completed replacement transfers the stacks to the next editor.
use super::*;

const LIMIT: usize = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::standalone) enum Direction {
    Back,
    Forward,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::standalone) struct History {
    back: Vec<Visit>,
    forward: Vec<Visit>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Visit {
    path: PathBuf,
    parent: (u64, u64),
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    empty_day: bool,
    view: Position,
}

impl Visit {
    fn capture(
        file: &Document,
        editor: &PlainTextEditor,
        details: &properties::Details,
        canvas: Option<canvas::Viewport>,
    ) -> Option<Self> {
        let path = file
            .location()
            .filter(|p| (file.existed || file.empty_day.is_some()) && allowed(p))?;
        Some(Self {
            path: path.to_owned(),
            empty_day: file.empty_day.is_some(),
            parent: file.parent_id?,
            view: Position::capture(editor, file, None, details, canvas),
        })
    }

    fn resolve_path(&mut self, root: Option<&Folder>) -> bool {
        if !allowed(&self.path) || self.view.ranges.len() > POSITION_LIMIT {
            return false;
        }
        if !self.path.is_absolute() {
            let Some(root) = root else { return false };
            if self.empty_day {
                if crate::standalone::daily::date(&self.path).is_none()
                    || self
                        .path
                        .parent()
                        .and_then(|p| root.directory_identity(p).ok())
                        != Some(self.parent)
                {
                    return false;
                }
            } else if !root.contains_file(&self.path) {
                return false;
            }
            self.path = root.path.join(&self.path);
        } else if root.is_some_and(|r| self.path.starts_with(&r.path)) {
            return false;
        }
        if self.empty_day {
            return crate::standalone::daily::valid_location(&self.path, self.parent);
        }
        // Never hydrate note contents just to rebuild a stack.
        self.path.parent().is_some_and(|dir| {
            fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && (m.dev(), m.ino()) == self.parent)
        }) && self.path.canonicalize().is_ok_and(|p| p == self.path)
            && fs::symlink_metadata(&self.path).is_ok_and(|m| m.is_file())
    }
}

impl History {
    pub(super) fn empty(&self) -> bool {
        self.back.is_empty() && self.forward.is_empty()
    }

    fn target(&self, dir: Direction) -> Option<&Visit> {
        match dir {
            Direction::Back => self.back.last(),
            Direction::Forward => self.forward.last(),
        }
    }

    fn commit(&mut self, previous: Option<Visit>, dir: Option<Direction>) -> Option<Position> {
        let (destination, source) = match dir {
            Some(Direction::Back) => (self.back.pop(), &mut self.forward),
            Some(Direction::Forward) => (self.forward.pop(), &mut self.back),
            None => {
                self.forward.clear();
                (None, &mut self.back)
            }
        };
        if let Some(visit) = previous {
            if source.last().is_some_and(|last| last.path == visit.path) {
                source.pop();
            }
            source.push(visit);
            if source.len() > LIMIT {
                source.remove(0);
            }
        }
        destination.map(|v| v.view)
    }

    pub(super) fn for_layout(&self, root: Option<&Path>) -> Self {
        let mut copy = self.clone();
        if let Some(root) = root {
            for visit in copy.back.iter_mut().chain(&mut copy.forward) {
                if let Ok(key) = visit.path.strip_prefix(root) {
                    visit.path = key.to_owned();
                }
            }
        }
        copy
    }

    pub(super) fn restore(&mut self, root: Option<&Folder>, current: Option<&Path>) {
        self.limit(LIMIT);
        for entries in [&mut self.back, &mut self.forward] {
            entries.retain_mut(|v| v.resolve_path(root));
            entries.dedup_by(|a, b| a.path == b.path);
        }
        self.skip_current(current);
    }

    pub(in crate::standalone::tabs) fn skip_current(&mut self, current: Option<&Path>) {
        for entries in [&mut self.back, &mut self.forward] {
            while entries
                .last()
                .is_some_and(|v| Some(v.path.as_path()) == current)
            {
                entries.pop();
            }
        }
    }

    pub(super) fn limit(&mut self, max: usize) {
        for entries in [&mut self.back, &mut self.forward] {
            entries.drain(..entries.len().saturating_sub(max));
        }
    }

    pub(in crate::standalone::tabs) fn remap(
        &mut self,
        root: &Path,
        map: &impl Fn(&Path) -> Option<PathBuf>,
    ) {
        for entries in [&mut self.back, &mut self.forward] {
            entries.retain_mut(|visit| {
                let Ok(key) = visit.path.strip_prefix(root) else {
                    return true;
                };
                let Some(after) = map(key) else { return false };
                if key != after {
                    visit.path = root.join(after);
                    let Some(parent) = visit
                        .path
                        .parent()
                        .and_then(|p| fs::symlink_metadata(p).ok())
                        .filter(|m| m.is_dir())
                    else {
                        return false;
                    };
                    visit.parent = (parent.dev(), parent.ino());
                }
                true
            });
            entries.dedup_by(|a, b| a.path == b.path);
        }
    }
}

impl Tabs {
    // Undo of an empty daily note leaves a valid calendar location in both
    // history branches and in any closed views of the original date.
    pub(in crate::standalone) fn revert_day(&mut self, path: &Path, parent: (u64, u64)) {
        let closed = self.closed.iter_mut().filter_map(|entry| match entry {
            ClosedTab::Document(file, view) => {
                if file.as_path() == path && view.parent == Some(parent) {
                    view.empty_day = true;
                    view.position = Position::default();
                }
                Some(&mut view.history)
            }
            ClosedTab::Board => None,
        });
        for history in self.history.values_mut().chain(closed) {
            for visit in history.back.iter_mut().chain(&mut history.forward) {
                if visit.path == path && visit.parent == parent {
                    visit.empty_day = true;
                    visit.view = Position::default();
                }
            }
        }
    }

    pub(in crate::standalone) fn destination(&self, id: EntityId, dir: Direction) -> Option<&Path> {
        Some(&self.history.get(&id)?.target(dir)?.path)
    }

    pub(in crate::standalone) fn transfer_history(&mut self, old: EntityId, new: EntityId) {
        self.navigating.remove(&old);
        if let Some(history) = self.history.remove(&old) {
            self.history.insert(new, history);
        }
    }
}

impl AppView {
    pub(in crate::standalone) fn navigate(
        &mut self,
        dir: Direction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tasks.shown
            || !self.can_change_tab(cx)
            || self.explorer.opening.is_some()
            || self
                .tabs
                .destination(self.editor.entity_id(), dir)
                .is_none()
        {
            return;
        }
        self.transition(Next::History(dir), w, cx);
    }

    pub(in crate::standalone) fn follow_history(
        &mut self,
        dir: Direction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = self.editor.entity_id();
        let Some(target) = self.tabs.history.get(&origin).and_then(|h| h.target(dir)) else {
            return;
        };
        let path = target.path.clone();
        let parent = target.parent;
        let day_parent = target.empty_day.then_some(parent);
        if self.history_from_open_tab(origin, &path, dir, w, cx) {
            return;
        }
        let request = self.begin_tab_read(cx);
        let folder = self.explorer.folder.clone();
        let job = cx.background_executor().spawn(async move {
            let key = folder
                .as_ref()
                .and_then(|f| path.strip_prefix(&f.path).ok());
            let note = Note {
                path: key.unwrap_or(&path).to_owned(),
                day_parent,
                external_parent: key.is_none().then_some(parent),
                ..Default::default()
            };
            let mut budget = LOAD_BUDGET;
            let doc = note
                .read_file(folder.as_deref(), &mut budget)
                .filter(|(file, _)| file.parent_id == Some(parent));
            (path, doc)
        });
        cx.spawn_in(w, async move |app, cx| {
            let (path, doc) = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if !app.finish_tab_read(request, cx)
                    || app.tabs.destination(origin, dir) != Some(path.as_path())
                {
                    return;
                }
                // A different tab may have reached the same note first.
                if app.history_from_open_tab(origin, &path, dir, w, cx) {
                    return;
                }
                if let Some(doc) = doc {
                    app.replace_tab(origin, doc, Some(OpenAt::History(dir)), true, w, cx);
                } else if app.editor.entity_id() == origin {
                    Self::error(
                        "Couldn’t open the saved location",
                        &format!(
                            "{} is unavailable or has moved. Your current note is still open.",
                            path.display()
                        ),
                        w,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    fn history_from_open_tab(
        &mut self,
        origin: EntityId,
        path: &Path,
        dir: Direction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let parent = self
            .tabs
            .history
            .get(&origin)
            .and_then(|h| h.target(dir))
            .map(|v| v.parent);
        if let Some(doc) = self.live_destination(origin, path, parent, cx) {
            self.replace_tab(origin, doc, Some(OpenAt::History(dir)), true, w, cx);
            return true;
        }
        false
    }

    pub(in crate::standalone) fn remember_location(
        &mut self,
        old: EntityId,
        incoming: &mut Document,
        editor: &Entity<PlainTextEditor>,
        target: &Option<OpenAt>,
        cx: &mut Context<Self>,
    ) -> properties::Details {
        let Some(path) = incoming.location() else {
            // Closing the last tab and replacing it with a blank editor
            // must not leak its history into a new tab.
            self.tabs.history.remove(&old);
            return Default::default();
        };
        if self.tab_file(old).location() == Some(path) {
            return Default::default();
        }
        let dir = match target {
            Some(OpenAt::History(dir)) => Some(*dir),
            _ => None,
        };
        let prior = Visit::capture(
            self.tab_file(old),
            self.tab_editor(old).read(cx),
            self.tab_details(old),
            self.canvases.position(old, cx),
        );
        let history = self.tabs.history.entry(old).or_default();
        let view = history.commit(prior, dir);
        self.canvases
            .restore(editor.entity_id(), view.as_ref().and_then(|v| v.canvas));
        if !incoming.is_text() {
            if let Some(position) = view.and_then(|v| v.pdf)
                && let Some(pdf) = &mut incoming.pdf
            {
                pdf.position = position;
            }
            return Default::default();
        }
        let staged = self
            .tab_by_path(path)
            .filter(|&id| self.tab_file(id).id == incoming.id)
            .map(|id| self.tab_editor(id).read(cx).staged_attachments());
        editor.update(cx, |e, cx| {
            if let Some(staged) = staged {
                e.set_staged_attachments(staged);
            }
            let Some(mut view) = view.filter(|_| incoming.empty_day.is_none()) else {
                return Default::default();
            };
            let details = view.restore_details(incoming, e);
            if let Some(hints) = view.anchors.take() {
                hints.relocate(&mut view, e.input.session.snapshot().text());
            }
            view.apply(e, cx);
            details
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Direction, History, PathBuf, Position, Visit};
    #[test]
    fn keep_the_newest_hundred_visits_and_drop_the_forward_branch_on_open() {
        let mut history = History::default();
        let visit = |i| Visit {
            path: PathBuf::from(format!("{i}.md")),
            parent: (1, 2),
            empty_day: false,
            view: Position::default(),
        };
        for i in 0..117 {
            history.commit(Some(visit(i)), None);
        }
        assert_eq!(history.back.len(), 100);
        assert_eq!(history.back[0].path, visit(17).path);
        for i in (18..118).rev() {
            assert!(
                history
                    .commit(Some(visit(i)), Some(Direction::Back))
                    .is_some()
            );
        }
        assert_eq!(history.forward.len(), 100);
        assert_eq!(
            history.target(Direction::Forward).unwrap().path,
            visit(18).path
        );
        assert!(history.target(Direction::Back).is_none());
        history.commit(Some(visit(17)), None);
        assert!(history.forward.is_empty());
        assert_eq!(history.back.len(), 1);
    }
}
