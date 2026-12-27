//! Extract a selection into a linked note. The modal name field owns
//! text input and Undo until confirmation.
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod extract;
mod view;

use super::*;
use crate::standalone::{explorer::Folder, knap};
use std::{sync::Weak, time::Duration};
use uuid::Uuid;

pub(in crate::standalone::chrome) struct Notice {
    id: Uuid,
    workspace: Weak<Folder>,
    note: explorer::Published,
}

impl Notice {
    fn current(&self, app: &AppView) -> bool {
        app.explorer
            .folder
            .as_ref()
            .is_some_and(|folder| self.workspace.ptr_eq(&Arc::downgrade(folder)))
    }
}

impl Sheet {
    fn accepts_compose(&self, app: &AppView, cx: &App) -> bool {
        self.kind == Kind::Extract
            && self.current(app)
            && !app.busy
            && !self.field.read(cx).input.held()
            && !self.field.read(cx).context_menu_open(cx)
    }

    fn note_name_error(value: &str) -> Option<String> {
        if value.contains(['\0', '\n', '\r']) {
            return Some("Enter a single line of text.".into());
        }
        if !value.is_empty() {
            let name = match NewKind::Note.filename(value) {
                Ok(name) => name,
                Err(err) => return Some(err.to_string()),
            };
            if knap::is_template(Path::new(&name)) {
                return Some("Choose a note name without the .knap.md template suffix.".into());
            }
        }
        None
    }
}

impl AppView {
    fn compose_error(&mut self, message: impl ToString, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = self.chrome.sheet.as_mut() {
            sheet.workspace_notice = Some(message.to_string());
            sheet.field.update(cx, |ed, cx| ed.focus(w, cx));
            cx.notify();
        }
    }

    fn compose_current(&self, owner: EntityId) -> bool {
        self.chrome
            .sheet
            .as_ref()
            .is_some_and(|s| s.field.entity_id() == owner && s.current(self))
    }

    fn compose_submit(
        &mut self,
        owner: EntityId,
        visit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = self.chrome.sheet.as_ref() else {
            return;
        };
        if sheet.field.entity_id() != owner || !sheet.accepts_compose(self, cx) {
            return;
        }
        let value = sheet.field.read(cx).input.text();
        if value.trim().is_empty() {
            return;
        }
        if let Some(message) = Sheet::note_name_error(&value) {
            self.compose_error(message, w, cx);
            return;
        }
        self.publish_selection(owner, value.trim().to_owned(), visit, w, cx);
    }

    fn composed(
        &mut self,
        note: explorer::Published,
        visit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = &self.explorer.folder else {
            return;
        };
        let id = Uuid::new_v4();
        self.chrome.composed = Some(Notice {
            id,
            workspace: Arc::downgrade(folder),
            note,
        });
        if visit {
            self.visit_composed(id, w, cx);
            if self.chrome.composed.is_none() {
                return;
            }
        }
        let delay = cx.background_executor().timer(Duration::from_secs(8));
        cx.spawn(async move |app, cx| {
            delay.await;
            let _ = app.update(cx, |app, cx| {
                if app.chrome.composed.take_if(|n| n.id == id).is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn visit_composed(&mut self, id: Uuid, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx) || self.chrome.sheet_open() || self.explorer.opening.is_some() {
            return;
        }
        let Some(notice) = self.chrome.composed.take_if(|n| n.id == id) else {
            return;
        };
        cx.notify();
        if notice.current(self) {
            let note = notice.note;
            self.open_extracted(note.path.into(), note.inode, note.text, note.body, w, cx);
        }
    }
}
