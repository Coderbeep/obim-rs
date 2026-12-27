//! An article dialog owns each request. Folder changes and replacement
//! dialogs cannot adopt a late result, even if they point at the same path.
mod http;
mod import;
mod reference;
#[cfg(test)]
mod tests;
mod view;

use super::*;
use crate::standalone::public_http::Transfer;
use explorer::Folder;
use import::Batch;
use reference::Reference;
use std::{
    io,
    time::{Duration, Instant},
};
use url::Url;
use uuid::Uuid;

const METADATA_LIMIT: usize = 5 * 1024 * 1024;
const PDF_LIMIT: usize = 100 * 1024 * 1024;
const INVALID: &str = "Enter a valid DOI or arXiv link, such as https://arxiv.org/abs/1706.03762.";
const NO_PDF: &str = "No readable public PDF was available for this article.";
const LOCAL: &str = "Choose PDF files to import.";

#[derive(Debug)]
struct Failure {
    error: String,
    landing: Option<Url>,
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self {
            error: error.to_string(),
            landing: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    Download,
    Choose,
    Page,
    Downloaded,
    Imported,
}

pub(super) fn entries() -> Vec<Entry> {
    [
        ("Import article", Choice::Download),
        ("Choose PDF files", Choice::Choose),
        ("Open article page", Choice::Page),
        ("Choose downloaded PDF", Choice::Downloaded),
        ("Open PDF", Choice::Imported),
    ]
    .into_iter()
    .map(|(label, action)| {
        Entry::new(
            label,
            "Files",
            "",
            "",
            String::new(),
            action != Choice::Download,
            Run::Import(action),
        )
    })
    .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Picking,
    Copying,
    Downloading,
    Saving,
    Opening,
}

struct Active {
    operation: Operation,
    transfer: Arc<Transfer>,
}

impl Drop for Active {
    fn drop(&mut self) {
        self.transfer.cancel();
    }
}

#[derive(Default)]
pub(super) struct Dialog {
    running: Option<Active>,
    landing: Option<Url>,
    error: Option<String>,
    partial: Option<Uuid>,
    report: Option<(&'static str, String)>,
    scroll: ScrollHandle,
}

impl Dialog {
    fn download(&self) -> Option<&Arc<Transfer>> {
        self.running
            .as_ref()
            .filter(|active| active.operation == Operation::Downloading)
            .map(|active| &active.transfer)
    }
}

impl Sheet {
    fn end_article(&mut self, cx: &mut Context<AppView>) {
        self.article.running = None;
        self.field.update(cx, |field, cx| {
            let _ = field.input.session.set_read_only(false);
            cx.notify();
        });
        cx.notify();
    }

    fn article_failure(&mut self, failure: Failure) {
        self.article.error = Some(failure.error);
        if failure.landing.is_some() {
            self.article.landing = failure.landing;
        }
        self.hits = self.article_choices();
        self.article.scroll.scroll_to_item(3);
    }

    pub(super) fn filter_article(&mut self, text: &str) -> Vec<usize> {
        self.article.error = None;
        self.article.landing = None;
        self.article.partial = None;
        self.article.report = None;
        self.entries[Choice::Download as usize].enabled = !text.trim().is_empty();
        self.reveal_article(Choice::Download);
        self.article_choices()
    }

    // The card's direct children are the heading, picker, reference, then
    // (when present) errors, recovery and a partial import result.
    pub(super) fn reveal_article(&self, choice: Choice) {
        let recovery = 3 + usize::from(self.article.error.is_some());
        let index = match choice {
            Choice::Choose => 1,
            Choice::Download => 2,
            Choice::Page | Choice::Downloaded => recovery,
            Choice::Imported => recovery + usize::from(self.article.landing.is_some()),
        };
        self.article.scroll.scroll_to_item(index);
    }

    fn article_choices(&self) -> Vec<usize> {
        let mut choices = vec![Choice::Download as usize, Choice::Choose as usize];
        if self.article.landing.is_some() {
            choices.extend([Choice::Page as usize, Choice::Downloaded as usize]);
        }
        if self.article.partial.is_some() {
            choices.push(Choice::Imported as usize);
        }
        choices
    }
}

struct Request {
    owner: EntityId,
    generation: u64,
    folder: Arc<Folder>,
    transfer: Arc<Transfer>,
}

pub(in crate::standalone::chrome) struct Notice {
    id: Uuid,
    title: &'static str,
    message: String,
    source: Option<pdf::Source>,
}

impl Notice {
    // The same single-file receipt supplies the pointer and keyboard action.
    // A dismissed or superseded receipt can no longer open anything.
    pub(super) fn open_entry(&self) -> Option<Entry> {
        let name = self.source.as_ref()?.path.file_name()?.to_str()?;
        Some(Entry::new(
            "Open imported PDF",
            "Files",
            name,
            "downloaded|article|research|paper",
            String::new(),
            true,
            Run::OpenImported(self.id),
        ))
    }
}

impl AppView {
    pub(in crate::standalone) fn importing_article(&self) -> bool {
        self.chrome
            .sheet
            .as_ref()
            .is_some_and(|sheet| sheet.article.running.is_some() && sheet.current(self))
    }

    pub(super) fn run_article(&mut self, choice: Choice, w: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.chrome.sheet.as_ref() else {
            return;
        };
        match choice {
            Choice::Download => {
                let query = sheet.field.read(cx).input.text();
                let Some(reference) = Reference::parse(&query) else {
                    let article = &mut self.chrome.sheet.as_mut().unwrap().article;
                    article.error = Some(INVALID.into());
                    article.scroll.scroll_to_item(3);
                    cx.notify();
                    return;
                };
                self.download_article(
                    reference,
                    |reference, transfer| {
                        let deadline = Instant::now() + Duration::from_secs(45);
                        reference.download(|url, kind| http::get(url, kind, deadline, transfer))
                    },
                    w,
                    cx,
                );
            }
            Choice::Choose | Choice::Downloaded => self.choose_article_pdfs(w, cx),
            Choice::Page => self.open_article_page(http::open_page, w, cx),
            Choice::Imported => {
                if let Some(id) = sheet.article.partial {
                    self.open_imported_pdf(id, w, cx);
                }
            }
        }
    }

    fn begin_article(&mut self, operation: Operation, cx: &mut Context<Self>) -> Option<Request> {
        let sheet = self.chrome.sheet.as_ref()?;
        if sheet.kind != Kind::Article
            || !sheet.current(self)
            || sheet.article.running.is_some()
            || sheet.field.read(cx).input.marked().is_some()
            || self.explorer.opening.is_some()
            || self.explorer.switching()
        {
            return None;
        }
        let request = Request {
            owner: sheet.field.entity_id(),
            generation: self.explorer.note_id,
            folder: sheet.workspace.clone()?,
            transfer: Arc::new(Transfer::default()),
        };
        let sheet = self.chrome.sheet.as_mut().unwrap();
        sheet.field.update(cx, |field, cx| {
            field.input.session.set_read_only(true).ok()?;
            cx.notify();
            Some(())
        })?;
        sheet.article.running = Some(Active {
            operation,
            transfer: request.transfer.clone(),
        });
        if operation != Operation::Picking {
            sheet.article.error = None;
        }
        if matches!(operation, Operation::Copying | Operation::Downloading) {
            sheet.article.partial = None;
            sheet.article.report = None;
            sheet.hits = sheet.article_choices();
            if sheet.cursor >= sheet.hits.len() {
                sheet.select(0);
            }
        }
        cx.notify();
        Some(request)
    }

    fn cancel_article_download(
        &mut self,
        transfer: &Arc<Transfer>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = self.chrome.sheet.as_mut().filter(|sheet| {
            sheet
                .article
                .download()
                .is_some_and(|job| Arc::ptr_eq(job, transfer))
        }) else {
            return;
        };
        sheet.end_article(cx);
        sheet.select(0);
        sheet.field.update(cx, |field, cx| field.focus(w, cx));
    }

    fn finish_article(&mut self, request: &Request, cx: &mut Context<Self>) -> bool {
        // A cancelled request and its retry can have the same field and
        // workspace. Only the exact active operation may release that field.
        let Some(sheet) = self.chrome.sheet.as_mut().filter(|sheet| {
            sheet.field.entity_id() == request.owner
                && sheet
                    .article
                    .running
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(&active.transfer, &request.transfer))
        }) else {
            return false;
        };
        sheet.end_article(cx);
        self.explorer.note_id == request.generation
            && self.explorer.opening.is_none()
            && !self.explorer.switching()
            && self.chrome.sheet.as_ref().is_some_and(|s| s.current(self))
    }

    fn choose_article_pdfs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self.begin_article(Operation::Picking, cx) else {
            return;
        };
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose PDF files".into()),
        });
        cx.spawn_in(w, async move |app, cx| {
            let response = response.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if !app.finish_article(&request, cx) {
                    return;
                }
                let paths = match response {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => paths,
                    Ok(Err(error)) => {
                        app.chrome.sheet.as_mut().unwrap().article.error = Some(error.to_string());
                        return;
                    }
                    _ => return, // A cancelled picker keeps the full recovery state.
                };
                if !paths
                    .iter()
                    .all(|path| path.is_absolute() && pdf::is_pdf(path))
                {
                    let article = &mut app.chrome.sheet.as_mut().unwrap().article;
                    article.error = Some(LOCAL.into());
                    article.scroll.scroll_to_item(3);
                    return;
                }
                app.import_article_pdfs(
                    Operation::Copying,
                    move |folder, transfer| Ok(Batch::copy(folder, paths, transfer)),
                    w,
                    cx,
                );
            });
        })
        .detach();
    }

    fn open_article_page(
        &mut self,
        open: impl FnOnce(&Url) -> io::Result<()> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(url) = self
            .chrome
            .sheet
            .as_ref()
            .and_then(|s| s.article.landing.clone())
        else {
            return;
        };
        let Some(request) = self.begin_article(Operation::Opening, cx) else {
            return;
        };
        let job = cx.background_executor().spawn(async move { open(&url) });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, _, cx| {
                if app.finish_article(&request, cx)
                    && let Err(error) = result
                {
                    app.chrome.sheet.as_mut().unwrap().article.error = Some(error.to_string());
                }
            });
        })
        .detach();
    }

    fn download_article(
        &mut self,
        reference: Reference,
        download: impl FnOnce(&Reference, &Transfer) -> Result<Vec<u8>, Failure> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.begin_article(Operation::Downloading, cx) else {
            return;
        };
        let transfer = request.transfer.clone();
        let job = cx.background_executor().spawn(async move {
            transfer.check()?;
            download(&reference, &transfer).map(|bytes| (reference, bytes))
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                // A download can finish long after the tab, workspace or
                // dialog changed. Admit bytes to Files only after this check.
                if !app.finish_article(&request, cx) {
                    return;
                }
                match result {
                    Ok((reference, bytes)) => app.import_article_pdfs(
                        Operation::Saving,
                        move |folder, transfer| {
                            Ok(Batch::download(folder, &reference, bytes, transfer)?)
                        },
                        w,
                        cx,
                    ),
                    Err(failure) => app.chrome.sheet.as_mut().unwrap().article_failure(failure),
                }
            });
        })
        .detach();
    }

    fn import_article_pdfs(
        &mut self,
        operation: Operation,
        import: impl FnOnce(&Folder, &Transfer) -> Result<Batch, Failure> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.begin_article(operation, cx) else {
            return;
        };
        let folder = request.folder.clone();
        let transfer = request.transfer.clone();
        let job = cx
            .background_executor()
            .spawn(async move { import(&folder, &transfer) });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if !app.finish_article(&request, cx) {
                    return;
                }
                let sheet = app.chrome.sheet.as_mut().unwrap();
                match result {
                    Err(failure) => sheet.article_failure(failure),
                    Ok(batch) => {
                        sheet.article.error = batch.error;
                        let partial = sheet.article.error.is_some();
                        if partial {
                            sheet.article.scroll.scroll_to_item(3);
                        }
                        if let Some(notice) = batch.notice {
                            if partial {
                                sheet.article.report = Some((notice.title, notice.message.clone()));
                                sheet.article.partial = notice.source.as_ref().map(|_| notice.id);
                                sheet.hits = sheet.article_choices();
                                sheet.article.scroll.scroll_to_bottom();
                            }
                            app.push_article_notice(notice, cx);
                        }
                        if !partial {
                            app.dismiss_commands(w, cx);
                        }
                    }
                }
                // Files may still be showing an older directory snapshot.
                // Make both named matches available even on an ambiguous
                // result and without waiting for a filesystem notification.
                app.rescan(false, w, cx);
            });
        })
        .detach();
    }

    fn push_article_notice(&mut self, notice: Notice, cx: &mut Context<Self>) {
        if let Some(source) = &notice.source {
            self.chrome
                .articles
                .retain(|other| other.source.as_ref() != Some(source));
        } else {
            let id = notice.id;
            cx.spawn(async move |app, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let _ = app.update(cx, |app, cx| {
                    app.chrome.articles.retain(|n| n.id != id);
                    cx.notify();
                });
            })
            .detach();
        }
        self.chrome.articles.push(notice);
    }

    pub(super) fn open_imported_pdf(&mut self, id: Uuid, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx)
            || self.explorer.picker_open()
            || self.explorer.switching()
            || self.external.reviewing()
            || self.explorer.opening.is_some()
            || self.tabs.dragging()
            || self.chrome.sheet.as_ref().is_some_and(|s| {
                s.article.partial != Some(id) || s.article.running.is_some() || !s.current(self)
            })
        {
            return;
        }
        let Some(source) = self
            .chrome
            .articles
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.source.clone())
        else {
            return;
        };
        self.chrome.articles.retain(|n| n.id != id);
        if let Some(sheet) = &mut self.chrome.sheet {
            sheet.article.partial = None;
            sheet.hits = sheet.article_choices();
            sheet.select(0);
        }
        cx.notify();
        if !self.explorer.folder.as_ref().is_some_and(|f| {
            source.path.parent() == Some(&f.path) && source.parent == (f.device(), f.inode())
        }) {
            Self::error(
                "PDF belongs to another workspace",
                "Switch back to the workspace where you imported this PDF to open it.",
                w,
                cx,
            );
            return;
        }
        if let Some(name) = source.path.file_name() {
            self.dismiss_commands(w, cx);
            self.request_chosen_note(
                Path::new(name).into(),
                true,
                Some(source.stamp.inode()),
                Some(crate::standalone::OpenAt::ImportedPdf(source)),
                w,
                cx,
            );
        }
    }
}

#[cfg(feature = "markdown-check")]
pub(super) fn check_download(h: &mut crate::standalone::explorer::check::Check, name: &str) {
    // Hold an in-flight request without contacting a remote endpoint.
    let (query, request) = h.update(|app, _, cx| {
        let query = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .field
            .read(cx)
            .input
            .text();
        let request = app.begin_article(Operation::Downloading, cx).unwrap();
        (query, request)
    });
    h.capture(name);
    h.key("escape");
    h.update(|app, w, cx| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert!(request.transfer.cancelled());
        assert!(!app.importing_article());
        assert_eq!(sheet.field.read(cx).input.text(), query);
        assert!(sheet.field.read(cx).has_focus(w));
    });
}

#[cfg(feature = "markdown-check")]
impl AppView {
    // Only the remote response is simulated. Route the dialog, publication,
    // retry and receipt through the same operations as the reader uses.
    pub(in crate::standalone) fn check_article_fixture(
        h: &mut crate::standalone::explorer::check::Check,
        query: &str,
        pdf: &[u8],
        expected_receipt: Option<&str>,
    ) {
        use super::check::filter;
        h.key("cmd-shift-p");
        filter(h, "import article");
        h.key("enter");
        filter(h, query);
        let pdf = pdf.to_vec();
        h.update(|app, w, cx| {
            let sheet = app.chrome.sheet.as_ref().unwrap();
            assert!(sheet.kind == Kind::Article);
            let input = sheet.field.read(cx).input.text();
            assert_eq!(input, query);
            app.download_article(
                Reference::parse(&input).unwrap(),
                move |id, transfer| {
                    id.download(|url, kind| {
                        transfer.check()?;
                        assert_eq!(kind, http::Content::Pdf);
                        assert_eq!(url, "https://arxiv.org/pdf/2501.12345v2");
                        Ok(pdf.clone())
                    })
                },
                w,
                cx,
            );
        });
        h.advance(160);
        h.update(|app, w, cx| {
            assert!(!app.importing_article());
            if let Some(title) = expected_receipt {
                assert!(!app.chrome.sheet_open());
                assert_eq!(app.chrome.articles.len(), 1);
                assert_eq!(app.chrome.articles[0].title, title);
            } else {
                let sheet = app.chrome.sheet.as_ref().unwrap();
                assert!(
                    sheet
                        .article
                        .error
                        .as_deref()
                        .is_some_and(|s| s.contains("Identical PDFs"))
                );
                assert!(sheet.field.read(cx).has_focus(w));
                assert_eq!(sheet.field.read(cx).input.text(), query);
                assert!(app.chrome.articles.is_empty());
            }
        });
    }
}
