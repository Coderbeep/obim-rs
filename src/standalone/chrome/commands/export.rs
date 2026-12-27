//! Export snapshots without changing the note, save baseline or attachments.
//! Only the native save panel confers permission to overwrite a PDF.
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod controls;
mod destination;
mod graphics;
mod options;
mod render;
#[cfg(test)]
mod tests;
mod text;
mod view;

use super::*;
use destination::Destination;
use obim_native_editor::{Snapshot, surface::PrintResources};
use options::Options;
use std::{
    fs, io,
    time::{Duration, Instant},
};
use uuid::Uuid;

const PREFERENCES: &str = "note-pdf-export-options.json";
const OPEN_LIFETIME: Duration = Duration::from_secs(600);

#[derive(Default)]
pub(in crate::standalone::chrome) struct State {
    dialog: Option<Dialog>,
    notice: Option<Notice>,
}

impl State {
    pub(super) fn open(&self) -> bool {
        self.dialog.is_some()
    }

    pub(super) fn has_notice(&self, now: Instant) -> bool {
        self.notice
            .as_ref()
            .is_some_and(|notice| notice.expires > now)
    }

    fn take_open_url(&mut self, id: Uuid, now: Instant) -> io::Result<url::Url> {
        let invalid = || io::Error::other("This PDF is no longer available. Open it from Finder.");
        let notice = self.notice.take_if(|n| n.id == id).ok_or_else(invalid)?;
        if now >= notice.expires {
            return Err(invalid());
        }
        notice.source.validate()?;
        url::Url::from_file_path(notice.source.path).map_err(|_| invalid())
    }
}

struct Notice {
    id: Uuid,
    source: pdf::Source,
    expires: Instant,
}

struct Dialog {
    id: Uuid,
    workspace: Option<Arc<explorer::Folder>>,
    editor: EntityId,
    document: Uuid,
    path: PathBuf,
    title: String,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    options: Options,
    error: Option<String>,
    preview: Preview,
    controls: controls::Controls,
    _watch: [Subscription; 2],
}

#[derive(Default)]
struct Preview {
    job: Option<Task<()>>,
    image: Option<Arc<RenderImage>>,
    error: Option<String>,
}

impl Preview {
    fn clear(&mut self, w: &mut Window) {
        if let Some(old) = self.image.take() {
            let _ = w.drop_image(old);
        }
    }
}

impl Dialog {
    fn current(&self, app: &AppView, cx: &App) -> bool {
        self.editor == app.editor.entity_id()
            && self.document == app.file.id
            && app.file.path.as_ref() == Some(&self.path)
            && app.can_export_note()
            && !app.external.reviewing()
            && app.editor.read(cx).input.marked().is_none()
            && match (&self.workspace, &app.explorer.folder) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

struct Input {
    snapshot: Snapshot,
    images: PrintResources,
    title: String,
    options: Options,
    dark: bool,
}

impl Input {
    fn capture(app: &AppView, dialog: &Dialog, w: &Window, cx: &App) -> Self {
        let editor = app.editor.read(cx);
        Self {
            snapshot: editor.input.session.snapshot(),
            images: editor.print_resources(),
            title: dialog.title.clone(),
            options: dialog.options,
            dark: Palette::resolve(app.dark, w.appearance()).dark(),
        }
    }

    fn bytes(self, preview: bool) -> io::Result<core_foundation::data::CFData> {
        render::pdf(
            &self.title,
            &self.snapshot.text().to_string(),
            self.options,
            self.dark,
            &self.images,
            preview,
        )
    }
}

impl AppView {
    pub(in crate::standalone) fn export_note_pdf(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_export_note()
            || !self.can_change_tab(cx)
            || self.external.reviewing()
            || self.chrome.sheet.is_some()
        {
            return;
        }
        let path = self.file.path.clone().unwrap();
        let title = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let previous = w.focused(cx);
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        let id = Uuid::new_v4();
        let mut revision = self.editor.read(cx).input.session.snapshot().revision;
        let watch_note = cx.observe_in(&self.editor, w, move |app, editor, w, cx| {
            let next = editor.read(cx).input.session.snapshot().revision;
            if next != revision
                && app
                    .chrome
                    .export
                    .dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.id == id && dialog.current(app, cx))
            {
                revision = next;
                app.refresh_export_preview(true, w, cx);
            }
        });
        let watch_theme = cx.observe_window_appearance(w, move |app, w, cx| {
            if app.dark.is_none()
                && app.chrome.export.dialog.as_ref().is_some_and(|dialog| {
                    dialog.id == id && dialog.options.theme == options::Theme::Current
                })
            {
                app.refresh_export_preview(false, w, cx);
            }
        });
        self.chrome.export.dialog = Some(Dialog {
            id,
            workspace: self.explorer.folder.clone(),
            editor: self.editor.entity_id(),
            document: self.file.id,
            path,
            title,
            focus,
            previous,
            options: Options::read(&self.explorer.store.load(PREFERENCES)),
            error: None,
            preview: Preview::default(),
            controls: controls::Controls::default(),
            _watch: [watch_note, watch_theme],
        });
        self.refresh_export_preview(false, w, cx);
    }

    fn close_export(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(mut dialog) = self.chrome.export.dialog.take() {
            dialog.preview.clear(w);
            if dialog.current(self, cx)
                && let Some(previous) = dialog.previous
            {
                w.focus(&previous, cx);
            } else {
                self.return_to_editor(w, cx);
            }
            cx.notify();
        }
    }

    fn refresh_export_preview(&mut self, debounce: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.chrome.export.dialog else {
            return;
        };
        let id = dialog.id;
        let input = Input::capture(self, dialog, w, cx);
        let job = cx.spawn_in(w, async move |app, cx| {
            if debounce {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            let image = cx
                .background_executor()
                .spawn(async move {
                    objc2::rc::autoreleasepool(|_| pdf::preview_page(&input.bytes(true)?, 720))
                })
                .await;
            let _ = app.update_in(cx, |app, w, cx| {
                let Some(dialog) = app.chrome.export.dialog.as_mut().filter(|d| d.id == id) else {
                    return;
                };
                let preview = &mut dialog.preview;
                preview.clear(w);
                preview.job = None;
                match image {
                    Ok(image) => {
                        preview.image =
                            Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
                    }
                    Err(error) => preview.error = Some(error.to_string()),
                }
                cx.notify();
            });
        });
        // Dropping the previous GPUI task cancels its pending update. A late
        // result can never replace a new dialog or a newer choice of layout.
        let preview = &mut self.chrome.export.dialog.as_mut().unwrap().preview;
        preview.job = Some(job);
        preview.error = None;
        cx.notify();
    }

    fn confirm_export(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.chrome.export.dialog else {
            return;
        };
        if self.busy || !dialog.current(self, cx) {
            return;
        }
        let id = dialog.id;
        let directory = std::env::home_dir()
            .map(|home| home.join("Downloads"))
            .filter(|dir| dir.is_dir())
            .unwrap_or_else(|| dialog.path.parent().unwrap().to_owned());
        let reply = cx.prompt_for_new_path(&directory, Some(&format!("{}.pdf", dialog.title)));
        self.busy = true;
        self.chrome.export.dialog.as_mut().unwrap().error = None;
        cx.notify();
        cx.spawn_in(w, async move |app, cx| {
            let result = async {
                let Some(target) = reply
                    .await
                    .ok()
                    .transpose()
                    .map_err(|e| io::Error::other(e.to_string()))?
                    .flatten()
                else {
                    return Ok::<_, io::Error>(None);
                };
                let stale = || io::Error::other("The active note changed. Export it again.");
                // Take the live draft after accepting the native save panel.
                let (input, open) = app
                    .update_in(cx, |app, w, cx| {
                        let dialog = app
                            .chrome
                            .export
                            .dialog
                            .as_ref()
                            .filter(|d| d.id == id && d.current(app, cx))?;
                        let open: Vec<_> = app
                            .tabs
                            .order()
                            .filter_map(|tab| app.tab_file(tab).resource().map(Path::to_owned))
                            .collect();
                        Some((Input::capture(app, dialog, w, cx), open))
                    })
                    .ok()
                    .flatten()
                    .ok_or_else(stale)?;
                let revision = input.snapshot.revision;
                let (dest, bytes) = cx
                    .background_executor()
                    .spawn(async move {
                        let dest = Destination::new(target, &open)?;
                        let bytes = objc2::rc::autoreleasepool(|_| {
                            input.bytes(false).map(|data| data.to_vec())
                        })?;
                        Ok::<_, io::Error>((dest, bytes))
                    })
                    .await?;
                // Guard ownership again before committing any output. In
                // particular, a cancelled window must not publish a late job.
                let publish = app
                    .update(cx, |app, cx| {
                        app.chrome.export.dialog.as_ref().filter(|d| {
                            d.id == id
                                && d.current(app, cx)
                                && app.editor.read(cx).input.session.snapshot().revision == revision
                        })?;
                        Some(
                            cx.background_executor()
                                .spawn(async move { dest.write(&bytes) }),
                        )
                    })
                    .ok()
                    .flatten()
                    .ok_or_else(stale)?;
                publish.await.map(Some)
            }
            .await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                let Some(dialog) = app.chrome.export.dialog.as_mut().filter(|d| d.id == id) else {
                    return;
                };
                match result {
                    Ok(Some(source)) => {
                        app.close_export(w, cx);
                        app.pdf_exported(source, w, cx);
                    }
                    Ok(None) => w.focus(&dialog.focus, cx),
                    Err(error) => {
                        dialog.error = Some(error.to_string());
                        w.focus(&dialog.focus, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pdf_exported(&mut self, source: pdf::Source, w: &mut Window, cx: &mut Context<Self>) {
        if self
            .explorer
            .root()
            .is_some_and(|root| source.path.starts_with(root))
        {
            self.rescan(false, w, cx);
        }
        let id = Uuid::new_v4();
        self.chrome.export.notice = Some(Notice {
            id,
            source,
            expires: cx.background_executor().now() + OPEN_LIFETIME,
        });
        cx.spawn(async move |app, cx| {
            cx.background_executor().timer(OPEN_LIFETIME).await;
            let _ = app.update(cx, |app, cx| {
                if app.chrome.export.notice.take_if(|n| n.id == id).is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
