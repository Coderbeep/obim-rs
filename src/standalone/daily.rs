//! A day is a location in a tab. Until Create or discovery there is no
//! backing file, writable editor, entry in Recent or recovery payload.
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod undo;
mod view;
use super::*;
use chrono::{Datelike, Local, NaiveDate};
use explorer::Folder;
use std::{fs, io, os::unix::fs::MetadataExt, sync::Weak};
pub(super) use undo::Creation;

type Parent = (u64, u64);
type Note = (Document, Session);

#[derive(Default)]
pub(super) struct State {
    creation: Option<Attempt>,
    recheck: Option<Weak<Folder>>,
}

impl State {
    fn take_recheck(&mut self, root: &Arc<Folder>) -> bool {
        self.recheck
            .take()
            .is_some_and(|again| again.ptr_eq(&Arc::downgrade(root)))
    }
}

// Feedback belongs to this visit, not to the date string. A new workspace
// may even have the same location and an identically named day.
struct Attempt {
    root: Weak<Folder>,
    editor: EntityId,
    document: uuid::Uuid,
    path: PathBuf,
    parent: Parent,
    error: Option<String>,
}

pub(super) enum Request {
    Navigate,
    Open { create_if_missing: bool },
    Create(Parent, Option<String>),
}

pub(super) fn date(path: &Path) -> Option<NaiveDate> {
    let name = path.file_name()?.to_str()?.strip_suffix(".md")?;
    if name.len() != 10 {
        return None;
    }
    let day = NaiveDate::parse_from_str(name, "%Y-%m-%d").ok()?;
    (day.year() >= 100 && day.to_string() == name).then_some(day)
}

fn adjacent(date: NaiveDate, next: bool) -> Option<NaiveDate> {
    let day = if next {
        date.succ_opt()?
    } else {
        date.pred_opt()?
    };
    (100..=9999).contains(&day.year()).then_some(day)
}

pub(super) fn valid_location(path: &Path, parent: Parent) -> bool {
    date(path).is_some()
        && path.parent().is_some_and(|p| {
            p.canonicalize().is_ok_and(|c| c == p)
                && p.metadata()
                    .is_ok_and(|m| m.is_dir() && (m.dev(), m.ino()) == parent)
        })
        && match fs::symlink_metadata(path) {
            Ok(m) => m.is_file(),
            Err(e) => e.kind() == io::ErrorKind::NotFound,
        }
}

struct Opened {
    note: Note,
    created: Option<undo::Original>,
    template_skipped: bool,
}

fn read(root: &Folder, relative: &Path, intent: &Request) -> io::Result<Opened> {
    let parent = relative
        .parent()
        .filter(|_| date(relative).is_some())
        .ok_or_else(|| io::Error::other("Invalid daily note date."))?;
    let identity = root.directory_identity(parent)?;
    if let Request::Create(expected, _) = intent
        && identity != *expected
    {
        return Err(io::Error::other(
            "The daily notes folder has changed. Reopen this day.",
        ));
    }
    let mut created = None;
    let mut template_skipped = matches!(intent, Request::Create(_, Some(_)));
    let note = match root.read_note(relative) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            if let Request::Create(expected, template) = intent {
                match root.create_day(relative, *expected, template.as_deref()) {
                    Ok(file) => {
                        created = file.and_then(undo::Original::capture);
                        template_skipped = false;
                    }
                    Err(race) if race.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
                root.read_note(relative)?
            } else {
                Document::day(root.path.join(relative), identity)
            }
        }
        other => other?,
    };
    if note.0.parent_id != Some(identity) || root.directory_identity(parent)? != identity {
        return Err(io::Error::other(
            "The daily notes folder changed while opening the note.",
        ));
    }
    if let Some(original) = &created
        && (note.0.saved.len_bytes() != 0
            || disk::Stamp::current(&root.path.join(relative)) != Some(original.stamp))
    {
        created = None;
    }
    Ok(Opened {
        note,
        created,
        template_skipped,
    })
}

impl AppView {
    fn day_attempt(&self, id: EntityId) -> Option<&Attempt> {
        let attempt = self.day_state.creation.as_ref()?;
        if id != attempt.editor
            || self.tabs.position(id).is_none()
            || !Arc::ptr_eq(&attempt.root.upgrade()?, self.explorer.folder.as_ref()?)
        {
            return None;
        }
        let file = self.tab_file(id);
        (file.id == attempt.document
            && file.parent_id == Some(attempt.parent)
            && file.empty_day.as_ref() == Some(&attempt.path))
        .then_some(attempt)
    }

    pub(super) fn daily_date(&self, id: EntityId) -> Option<NaiveDate> {
        let file = self.tab_file(id);
        if let Some(path) = &file.empty_day {
            return date(path);
        }
        let path = file
            .path
            .as_deref()?
            .strip_prefix(self.explorer.root()?)
            .ok()?;
        (path.parent()? == self.explorer.daily_directory && file.existed).then(|| date(path))?
    }

    // An empty day can remain in a tab after opening another folder. Only
    // use a date in the active daily directory to seed workspace tasks.
    pub(super) fn task_day(&self, id: EntityId) -> Option<NaiveDate> {
        (self.day_key(id)?.parent()? == self.explorer.daily_directory)
            .then(|| self.daily_date(id))?
    }

    pub(super) fn today(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.explorer.folder.is_none() {
            self.pick_path(true, Some(AfterFolder::Today), w, cx);
            return;
        }
        self.open_date(Local::now().date_naive(), w, cx);
    }

    pub(super) fn open_date(&mut self, day: NaiveDate, w: &mut Window, cx: &mut Context<Self>) {
        self.open_day(day, false, w, cx);
    }

    pub(super) fn open_day(
        &mut self,
        day: NaiveDate,
        create_if_missing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx) || self.explorer.opening.is_some() {
            return;
        }
        let Some(root) = self.explorer.root() else {
            return;
        };
        let relative = self.explorer.daily_directory.join(format!("{day}.md"));
        if !relative.components().all(|c| matches!(c, std::path::Component::Normal(name) if !name.as_encoded_bytes().starts_with(b"."))) {
            Self::error("Choose a daily notes folder", "Use File → Daily Notes → Daily Notes Folder to select a folder inside this workspace.",w,cx);
            return;
        }
        let path = root.join(&relative);
        let existing = self.tab_by_path(&path).or_else(|| {
            self.tabs
                .order()
                .find(|&id| self.tab_file(id).empty_day.as_ref() == Some(&path))
        });
        if let Some(id) = existing {
            self.select_tab(id, true, w, cx);
            if create_if_missing && self.file.empty_day.as_ref() == Some(&path) {
                self.create_daily_note(id, w, cx);
            } else {
                self.check_days(&|p| p == path, w, cx);
            }
            return;
        }
        self.explorer.cancel_open();
        self.read_date(relative, Request::Open { create_if_missing }, w, cx);
    }

    pub(super) fn adjacent_day(
        &mut self,
        id: EntityId,
        next: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx)
            || self.tabs.position(id).is_none()
            || self.tabs.navigating.contains_key(&id)
        {
            return;
        }
        let Some(day) = self.daily_date(id).and_then(|date| adjacent(date, next)) else {
            return;
        };
        let Some(relative) = self.day_key(id) else {
            return;
        };
        let destination = relative.with_file_name(format!("{day}.md"));
        if self.activate_column(id, w, cx) {
            self.transition(Next::Day(destination), w, cx);
        }
    }

    fn day_key(&self, id: EntityId) -> Option<&Path> {
        self.tab_file(id)
            .location()?
            .strip_prefix(self.explorer.root()?)
            .ok()
    }

    pub(super) fn create_daily_note(
        &mut self,
        id: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_day_with(id, None, w, cx);
    }

    pub(in crate::standalone) fn create_templated_day(
        &mut self,
        text: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.editor.entity_id();
        if !self.tasks.shown && self.can_create_template_note(cx) && self.task_day(id).is_some() {
            self.create_day_with(id, Some(text), w, cx);
        }
    }

    fn create_day_with(
        &mut self,
        id: EntityId,
        template: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx)
            || self.tabs.position(id).is_none()
            || !self.activate_column(id, w, cx)
            || self.file.empty_day.is_none()
            || self.tabs.navigating.contains_key(&id)
        {
            return;
        }
        let (Some(key), Some(parent)) = (self.day_key(id).map(Path::to_owned), self.file.parent_id)
        else {
            Self::error(
                "Reopen the original workspace",
                "Daily notes can only be created in their own workspace.",
                w,
                cx,
            );
            return;
        };
        self.explorer.cancel_open();
        self.read_date(key, Request::Create(parent, template), w, cx);
    }

    pub(super) fn read_date(
        &mut self,
        relative: PathBuf,
        intent: Request,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.explorer.folder.clone() else {
            return;
        };
        let create = if let Request::Create(parent, _) = intent {
            let Some(path) = self.file.empty_day.as_ref() else {
                return;
            };
            if self.file.parent_id != Some(parent)
                || path.strip_prefix(&root.path).ok() != Some(relative.as_path())
                || self.tabs.navigating.contains_key(&self.editor.entity_id())
            {
                return;
            }
            self.day_state.creation = Some(Attempt {
                root: Arc::downgrade(&root),
                editor: self.editor.entity_id(),
                document: self.file.id,
                path: path.clone(),
                parent,
                error: None,
            });
            Some(parent)
        } else {
            if matches!(intent, Request::Navigate)
                && self.day_attempt(self.editor.entity_id()).is_some()
            {
                self.day_state.creation = None;
            }
            None
        };
        let request = self.begin_tab_read(cx);
        let origin = request.origin;
        let new_tab = matches!(intent, Request::Open { .. });
        let create_in_tab = matches!(
            intent,
            Request::Open {
                create_if_missing: true
            }
        );
        let worker = root.clone();
        let job = cx.background_executor().spawn(async move {
            read(&worker, &relative, &intent).map_err(|error| {
                // Keep the native safety warning if a directory was moved
                // or replaced. Ordinary create errors can be retried in place.
                let changed_folder = create.is_some_and(|parent| {
                    relative
                        .parent()
                        .and_then(|p| worker.directory_identity(p).ok())
                        != Some(parent)
                });
                (error, changed_folder)
            })
        });
        if create.is_some() || create_in_tab {
            self.busy = true;
        }
        cx.notify();
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if create.is_some() || create_in_tab {
                    app.busy = false;
                }
                cx.notify();
                if !app.finish_tab_read(request, cx)
                    || !app
                        .explorer
                        .folder
                        .as_ref()
                        .is_some_and(|f| Arc::ptr_eq(f, &root))
                    || (new_tab && origin != app.editor.entity_id())
                    || (create.is_some() && app.day_attempt(origin).is_none())
                {
                    return;
                }
                let Opened {
                    note,
                    created,
                    template_skipped,
                } = match result {
                    Ok(note) => note,
                    Err((error, changed_folder)) => {
                        let reason = error.to_string();
                        if create.is_some()
                            && let Some(attempt) = &mut app.day_state.creation
                        {
                            if changed_folder {
                                Self::error("Couldn’t create the daily note", &reason, w, cx);
                            }
                            attempt.error = Some(reason);
                        } else {
                            Self::error("Couldn’t open the daily note", &reason, w, cx);
                        }
                        return;
                    }
                };
                let document = note.0.id;
                if new_tab {
                    app.add_tab(note, true, w, cx);
                    // Visit first. This binds Create to the checked directory
                    // and leaves the date open for retry after a failed write.
                    if create_in_tab && app.file.id == document && app.file.empty_day.is_some() {
                        app.create_daily_note(app.editor.entity_id(), w, cx);
                    }
                } else {
                    let live = note
                        .0
                        .location()
                        .and_then(|path| app.live_destination(origin, path, note.0.parent_id, cx));
                    app.replace_tab(origin, live.unwrap_or(note), None, true, w, cx);
                }
                if create.is_some() {
                    app.day_state.creation = None;
                    if template_skipped {
                        Self::error(
                            "This daily note already exists",
                            "The existing note was opened unchanged. You can insert a template from Commands.",
                            w,
                            cx,
                        );
                    }
                    if let Some(original) = created
                        && app.file.id == document
                    {
                        app.offer_day_undo(original, w, cx);
                    }
                    app.rescan(false, w, cx);
                    app.check_days(&|_| true, w, cx);
                }
            });
        })
        .detach();
    }

    // Only check open empty dates. The watcher and explicit refresh share
    // this path. A stale completion cannot follow a tab into another note.
    pub(super) fn check_days(
        &mut self,
        matches: &dyn Fn(&Path) -> bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let Some(root) = self.explorer.folder.clone() else {
            return;
        };
        if self.explorer.checking_days.is_some() {
            // A watcher event can arrive just after the worker tested this
            // date. Coalesce a burst into one more pass for this workspace.
            self.day_state.recheck = Some(Arc::downgrade(&root));
            return;
        }
        self.day_state.recheck = None;
        let days = self
            .tabs
            .order()
            .filter_map(|id| {
                let file = self.tab_file(id);
                let path = file.empty_day.as_ref()?;
                if !matches(path) {
                    return None;
                }
                Some((
                    id,
                    file.id,
                    path.strip_prefix(&root.path).ok()?.to_owned(),
                    file.parent_id?,
                ))
            })
            .collect::<Vec<_>>();
        if days.is_empty() {
            return;
        }
        let worker = root.clone();
        let job = cx.background_executor().spawn(async move {
            let mut budget = 128 * 1024 * 1024;
            days.into_iter()
                .filter_map(|(id, document, key, parent)| {
                    if !worker.contains_file(&key) {
                        return None;
                    }
                    let note = worker.read_bounded_note(&key, None, budget).ok()?;
                    budget = budget.saturating_sub(note.0.saved.len_bytes() as u64);
                    (note.0.parent_id == Some(parent)).then_some((id, document, note))
                })
                .collect::<Vec<_>>()
        });
        self.explorer.checking_days = Some(cx.spawn_in(w, async move |app, cx| {
            let notes = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.explorer.checking_days = None;
                if !app.can_change_tab(cx)
                    || app.chrome.sheet_open()
                    || app.tasks.shown
                    || !app
                        .explorer
                        .folder
                        .as_ref()
                        .is_some_and(|f| Arc::ptr_eq(f, &root))
                {
                    return;
                }
                for (id, document, note) in notes {
                    if app.tabs.position(id).is_none()
                        || app.tabs.navigating.contains_key(&id)
                        || app.tab_file(id).id != document
                        || app.tab_file(id).parent_id != note.0.parent_id
                        || app.tab_file(id).empty_day != note.0.path
                    {
                        continue;
                    }
                    let previous = (id == app.editor.entity_id()
                        && !app.editor.read(cx).has_focus(w))
                    .then(|| w.focused(cx))
                    .flatten();
                    let live = note
                        .0
                        .path
                        .as_deref()
                        .and_then(|path| app.live_destination(id, path, note.0.parent_id, cx));
                    app.replace_tab(id, live.unwrap_or(note), None, false, w, cx);
                    if let Some(focus) = previous {
                        w.focus(&focus, cx)
                    }
                }
                if app.day_state.take_recheck(&root) {
                    app.check_days(&|_| true, w, cx);
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{Folder, Path, Request, fs, io, read};

    #[test]
    fn templated_day_never_replaces_numbers_or_follows_a_changed_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = Folder::open(dir.path()).unwrap();
        let parent = Path::new("Daily");
        let path = parent.join("2024-02-29.md");
        let directory = root.path.join(parent);
        fs::create_dir(&directory).unwrap();
        let identity = root.directory_identity(parent).unwrap();
        let intent = Request::Create(identity, Some("# New".into()));

        fs::write(root.path.join(&path), "Existing").unwrap();
        let error = root.create_day(&path, identity, Some("# New")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        let opened = read(&root, &path, &intent).unwrap();
        assert!(opened.template_skipped && opened.created.is_none());
        assert_eq!(opened.note.1.snapshot().text(), "Existing");
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);

        fs::rename(&directory, root.path.join("Archived")).unwrap();
        fs::create_dir(&directory).unwrap();
        assert!(read(&root, &path, &intent).is_err());
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
    }
}
