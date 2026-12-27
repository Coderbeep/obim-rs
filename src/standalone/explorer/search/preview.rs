//! Let users open a filename while the worker is still ranking note contents.
use super::{AppView, Hit, Listing, Match, Picker};
use gpui::{Context, Task, Window};
use regex::Regex;
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

#[derive(Default, PartialEq, Eq)]
pub(super) enum Progress {
    #[default]
    Waiting,
    Scanning,
    Names,
}

impl Picker {
    pub(in crate::standalone::explorer) fn rows_ready(&self) -> bool {
        self.pending
            .as_ref()
            .is_none_or(|p| p.progress == Progress::Names)
    }

    pub(in crate::standalone::explorer) fn retain_selection(&mut self) {
        if let Some(pending) = &mut self.pending {
            pending.keep_selection = true;
        }
    }

    fn show_names(&mut self, request: &Arc<AtomicBool>, hits: Vec<Hit>, pattern: Regex) -> bool {
        let Some(pending) = self
            .pending
            .as_mut()
            .filter(|p| Arc::ptr_eq(&p.cancel, request))
        else {
            return false;
        };
        // A filename miss says nothing about body matches. Leave the last
        // page intact and inert until the worker has a complete answer.
        // Queued input also belongs to the final ranking, never this preview.
        if hits.is_empty()
            || pending.keep_selection
            || pending.accept.is_some()
            || !pending.navigation.is_empty()
        {
            return false;
        }
        // A names-only page drops every excerpt. If the user is still
        // typing a visible passage, keep the full page until the merge.
        // Inspect only the bounded snippets already shown, never files.
        if self.results.iter().any(|h| match &h.matched {
            Match::Content(s) | Match::Both(s) | Match::Yaml(s) => pattern.is_match(s),
            _ => false,
        }) {
            return false;
        }
        pending.progress = Progress::Names;
        self.shown = Listing::Results(self.query.trim().to_owned());
        self.results = hits;
        self.highlight = Some(pattern);
        self.warning = None;
        self.reset_cursor();
        true
    }
}

impl AppView {
    // When retaining a page, let a normal debounce and scan finish without
    // flipping its count to “Searching contents” and back on every keystroke.
    pub(super) fn slow_search_status(
        request: Arc<AtomicBool>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let timer = cx.background_executor().timer(Duration::from_millis(150));
        cx.spawn_in(w, async move |app, cx| {
            timer.await;
            let _ = app.update_in(cx, |app, _, cx| {
                if let Some(pending) = app
                    .explorer
                    .picker
                    .as_mut()
                    .and_then(|p| p.pending.as_mut())
                    && Arc::ptr_eq(&pending.cancel, &request)
                    && pending.progress == Progress::Waiting
                {
                    pending.progress = Progress::Scanning;
                    cx.notify();
                }
            });
        })
    }

    pub(super) fn search_progress(
        request: Arc<AtomicBool>,
        names: async_channel::Receiver<(Vec<Hit>, Regex)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(w, async move |app, cx| {
            if let Ok((hits, pattern)) = names.recv().await {
                let _ = app.update_in(cx, |app, _, cx| {
                    if let Some(picker) = &mut app.explorer.picker
                        && picker.show_names(&request, hits, pattern)
                    {
                        cx.notify();
                    }
                });
            }
        })
    }
}

#[cfg(feature = "markdown-check")]
impl super::Library {
    /// Hold a completed page until the fixture has interacted with its filenames.
    pub(in crate::standalone::explorer) fn hold_next_content(
        &mut self,
    ) -> async_channel::Sender<()> {
        let (sender, gate) = async_channel::bounded(1);
        self.content_gate = Some(gate);
        sender
    }
}
