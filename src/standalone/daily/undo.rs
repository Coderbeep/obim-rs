//! A short-lived receipt for a file created here. Browsing, discovering an
//! existing note, reopening a tab and restarting never confer Undo ownership.
use super::*;
use obim_native_editor::Revision;
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(8);

pub(in crate::standalone) struct Original {
    pub file: fs::File,
    pub stamp: disk::Stamp,
}

impl Original {
    pub(super) fn capture(file: fs::File) -> Option<Self> {
        let meta = file.metadata().ok()?;
        (meta.is_file() && meta.len() == 0 && meta.nlink() == 1).then(|| Self {
            file,
            stamp: disk::Stamp::of(&meta),
        })
    }
}

pub(in crate::standalone) struct Creation {
    pub path: PathBuf,
    pub parent: Parent,
    pub original: Original,
    pub document: uuid::Uuid,
    expires: Instant,
}

impl AppView {
    pub(super) fn offer_day_undo(
        &mut self,
        original: Original,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(path), Some(parent)) = (self.file.path.clone(), self.file.parent_id) else {
            return;
        };
        let document = self.file.id;
        self.explorer.created_day = Some(Creation {
            path,
            parent,
            original,
            document,
            expires: cx.background_executor().now() + LIFETIME,
        });
        cx.spawn_in(w, async move |app, cx| {
            cx.background_executor().timer(LIFETIME).await;
            let _ = app.update(cx, |app, cx| app.dismiss_day_undo(document, cx));
        })
        .detach();
    }

    pub(super) fn dismiss_day_undo(&mut self, document: uuid::Uuid, cx: &mut Context<Self>) {
        if self
            .explorer
            .created_day
            .as_ref()
            .is_some_and(|day| day.document == document)
        {
            self.explorer.created_day = None;
            cx.notify();
        }
    }

    /// Also reject a reverted edit. Its Redo history still belongs to the user.
    fn untouched_day_view(&self, id: EntityId, day: &Creation, cx: &App) -> bool {
        let file = self.tab_file(id);
        let editor = self.tab_editor(id).read(cx);
        file.id == day.document
            && file.parent_id == Some(day.parent)
            && file.recovery.is_none()
            && file.saved.len_bytes() == 0
            && editor.input.session.snapshot().revision == Revision(0)
            && !editor.input.session.can_redo()
            && editor.input.marked().is_none()
            && !editor.input.session.is_read_only()
            && !self.tab_changed(id, cx)
            && !self.tab_details(id).has_pending_input()
            && !self.tabs.navigating.contains_key(&id)
    }

    pub(in crate::standalone) fn undoable_day(&self, cx: &App) -> Option<&Creation> {
        let day = self.explorer.created_day.as_ref()?;
        if self.busy
            || self.tasks.shown
            || self.explorer.opening.is_some()
            || self.file.path.as_ref() != Some(&day.path)
            || self.file.id != day.document
            || cx.background_executor().now() >= day.expires
            || !self.tabs.order().all(|id| {
                self.tab_file(id).path.as_ref() != Some(&day.path)
                    || self.untouched_day_view(id, day, cx)
            })
        {
            return None;
        }
        Some(day)
    }

    pub(in crate::standalone) fn restore_empty_day(
        &mut self,
        day: &Creation,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.tabs.revert_day(&day.path, day.parent);
        let views: Vec<_> = self
            .tabs
            .order()
            .filter(|&id| self.tab_file(id).path.as_ref() == Some(&day.path))
            .collect();
        // Never dispose of a late edit, even if the worker has already
        // completed. The normal missing-file review keeps the draft intact.
        if !views.iter().all(|&id| self.untouched_day_view(id, day, cx)) {
            return false;
        }
        for id in views {
            self.replace_tab(
                id,
                Document::day(day.path.clone(), day.parent),
                None,
                false,
                w,
                cx,
            );
        }
        true
    }
}
