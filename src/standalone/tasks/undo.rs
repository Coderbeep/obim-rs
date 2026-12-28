//! An Undo action belongs to the exact post-edit Markdown and folder generation.
//! Reuse the guarded writer so a newer draft, save or external edit wins.
#[cfg(all(test, feature = "markdown-check"))]
mod tests;
use super::*;
use crate::standalone::{explorer::Folder, ui::*};
use std::{
    sync::Weak,
    time::{Duration, Instant},
};
use uuid::Uuid;

const LIFETIME: Duration = Duration::from_secs(8);

use obim_tasks::undo::Action;
pub(super) use obim_tasks::undo::TaskUndo as Saved;

pub(super) struct Notice {
    id: Uuid,
    folder: Weak<Folder>,
    saved: Saved,
    expires: Instant,
}

impl Notice {
    pub(super) fn unchanged_path(&self, map: &impl Fn(&Key) -> Option<Key>) -> bool {
        let path = &self.saved.after().path;
        map(path).as_ref() == Some(path)
    }

    fn detail(&self) -> (&'static str, String) {
        let task = self.saved.after();
        let title = &task.fields.title;
        match self.saved.action() {
            Action::Close if task.status == Status::Done => ("Task completed", title.clone()),
            Action::Close => ("Task cancelled", title.clone()),
            Action::Due => match task.fields.due {
                Some(day) => (
                    "Task rescheduled",
                    format!("{title}, Due {}", day.format("%b %-d, %Y")),
                ),
                None => ("Due date cleared", title.clone()),
            },
            Action::Blocker
                if task.fields.blocked_by.is_none() && task.fields.dependencies.is_empty() =>
            {
                ("Blocker cleared", title.clone())
            }
            Action::Blocker => ("Blocker updated", title.clone()),
        }
    }
}

impl AppView {
    pub(super) fn note_removed_pin(&mut self, path: &Path, source: &str, pin: board::RemovedPin) {
        if let Some(notice) = self.tasks.undo.iter_mut().find(|notice| {
            notice.saved.after().path.as_ref() == path
                && matches!(notice.saved.action(), Action::Close)
                && notice.saved.after().verify(source).is_ok()
        }) {
            notice.saved.removed_pin = Some(pin);
        }
    }

    pub(super) fn offer_task_undo(&mut self, saved: Saved, cx: &mut Context<Self>) {
        let Some(folder) = &self.explorer.folder else {
            return;
        };
        let id = Uuid::new_v4();
        self.tasks
            .undo
            .retain(|n| n.saved.after().path != saved.after().path);
        self.tasks.undo.push(Notice {
            id,
            folder: Arc::downgrade(folder),
            saved,
            expires: cx.background_executor().now() + LIFETIME,
        });
        cx.spawn(async move |app, cx| {
            cx.background_executor().timer(LIFETIME).await;
            let _ = app.update(cx, |app, cx| app.dismiss_task_undo(id, cx));
        })
        .detach();
        cx.notify();
    }

    fn dismiss_task_undo(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if let Some(index) = self.tasks.undo.iter().position(|n| n.id == id) {
            self.tasks.undo.remove(index);
            cx.notify();
        }
    }

    fn current_task_undo(&self, cx: &App) -> Option<&Notice> {
        let notice = self.tasks.undo.last()?;
        if self.explorer.opening.is_some()
            || self.explorer.switching()
            || self.chrome.sheet_open()
            || self.tasks.floating()
            || self.external.reviewing()
            || self.explorer.picker_open()
            || !self.can_change_tab(cx)
            || cx.background_executor().now() >= notice.expires
            || !Arc::ptr_eq(&notice.folder.upgrade()?, self.explorer.folder.as_ref()?)
        {
            return None;
        }
        Some(notice)
    }

    pub(super) fn undo_task_action(
        &mut self,
        id: Option<Uuid>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(notice) = self.current_task_undo(cx) else {
            return false;
        };
        if id.is_some_and(|id| id != notice.id) {
            return false;
        }
        let saved = self.tasks.undo.pop().unwrap().saved;
        if !saved.restores_links() {
            self.restore_task_edit(saved, w, cx);
        } else {
            // An unchanged source version cannot prove the inverse is still
            // acyclic. A different note may now point back to this one.
            self.restore_task_links(saved, w, cx);
        }
        cx.notify();
        true
    }

    fn restore_task_edit(&mut self, saved: Saved, w: &mut Window, cx: &mut Context<Self>) {
        let (after, change, pin) = saved.into_change();
        self.write_task(
            write::Write::Undo(after, change, pin),
            LayoutChange::default(),
            w,
            cx,
        );
    }

    fn restore_task_links(&mut self, saved: Saved, w: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let previous = self.tasks.index.clone();
        self.busy = true;
        let job = cx.background_executor().spawn(async move {
            let index = folder.scan_tasks(&previous);
            (folder, index)
        });
        cx.spawn_in(w, async move |app, cx| {
            let (folder, result) = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if !app
                    .explorer
                    .folder
                    .as_ref()
                    .is_some_and(|root| Arc::ptr_eq(root, &folder))
                {
                    return;
                }
                app.busy = false;
                let result = result.and_then(|index| {
                    let live = app.live_tasks(&index, cx);
                    for notes in [index.notes.as_slice(), live.as_slice()] {
                        let graph = board::Dependencies::new(notes);
                        saved.check_dependencies(&graph)?;
                    }
                    Ok(())
                });
                match result {
                    Ok(()) => app.restore_task_edit(saved, w, cx),
                    Err(error) => app.task_write_error(error, true, w, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn task_undo_notice(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let undo = self.current_task_undo(cx)?;
        let (title, message) = undo.detail();
        let task = undo.saved.after();
        let target = format!(
            "{message}, {}, {}",
            task.fields.project,
            task.path.display()
        );
        let id = undo.id;
        let width = zoom::base(w.viewport_size().width);
        let bottom = if width < 820. && self.undoable_day(cx).is_some() {
            118.
        } else {
            40.
        };
        Some(
            notice("task-undo-notice", format!("{title}. {target}"), p)
                .left(px(16.))
                .bottom(px(bottom))
                .w(px((width - 32.).clamp(150., 382.)))
                .child(notice_message(
                    title,
                    muted(message, p)
                        .id("task-undo-description")
                        .truncate()
                        .tooltip(tip(target.clone(), p)),
                ))
                .child(
                    Button::Outline
                        .control("undo-task-change", format!("Undo {title}, {target}"), p)
                        .child("Undo")
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.undo_task_action(Some(id), w, cx);
                        })),
                )
                .child(
                    icon_button(
                        "dismiss-task-undo",
                        "Dismiss task notification",
                        icons::CLOSE,
                        p,
                    )
                    .on_click(cx.listener(move |app, _, _, cx| app.dismiss_task_undo(id, cx))),
                ),
        )
    }
}
