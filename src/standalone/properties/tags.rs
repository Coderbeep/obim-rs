//! Rank existing tag options in the two Add tag fields. Opening either field
//! immediately shows the full workspace list, even if a model is unavailable.
use super::*;
use std::time::Duration;

#[derive(Default)]
pub(super) struct Suggestions {
    // Only indices into Draft::options can reach the picker. Replacing those
    // options drops this state, which also cancels the outstanding request.
    pub(super) ranked: Vec<usize>,
    provider: Option<(bool, PathBuf)>,
    job: Option<Task<()>>,
}

impl AppView {
    pub(in crate::standalone) fn refresh_tag_suggestions(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.details.draft.as_mut() else {
            return;
        };
        if !matches!(&d.control, Control::Value {
            key, ty: FieldType::List, index: None, ..
        } if key == "tags")
        {
            return;
        }
        let provider = self
            .explorer
            .root()
            .filter(|_| self.decisions.tags && !d.options.is_empty())
            .map(|root| (self.decisions.kev, root.to_owned()));
        if d.tags.provider == provider && d.tags.job.as_ref().is_none_or(|job| !job.is_ready()) {
            return;
        }
        // A job that completed while this tab was parked is retried when
        // the picker is active again. Never apply an answer to another tab.
        let chosen = d.suggestion().map(str::to_owned);
        let reset = !d.tags.ranked.is_empty();
        d.tags = Suggestions {
            provider: provider.clone(),
            ..Default::default()
        };
        if reset {
            d.refilter(chosen, cx);
            cx.notify();
        }
        let Some((kev, workspace)) = provider else {
            return;
        };
        let id = d.field.entity_id();
        let target = d.target;
        let current = move |app: &AppView, cx: &App| {
            app.decisions.tags
                && app.decisions.kev == kev
                && app.explorer.root() == Some(workspace.as_path())
                && app.check_field(target, cx).is_ok()
                && app.details.draft.as_ref().is_some_and(|d| {
                    d.field.entity_id() == id
                        && !d.dismissed
                        && d.selected.is_none()
                        && d.scroll.0.borrow().base_handle.offset().y == px(0.)
                        && d.field.read(cx).input.session.snapshot().len_bytes() == 0
                })
        };
        d.tags.job = Some(cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let Ok(Some((snapshot, start, options))) = app.update(cx, |app, cx| {
                if !current(app, cx) {
                    return None;
                }
                let d = app.details.draft.as_ref()?;
                let editor = app.editor.read(cx);
                let start = editor
                    .properties()?
                    .status
                    .envelope()
                    .map_or(0, |e| e.range.end);
                let options: Vec<_> = d.options.iter().map(|o| o.key.clone()).collect();
                Some((editor.input.session.snapshot(), start, options))
            }) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    let body: String = snapshot
                        .text()
                        .byte_slice(start..)
                        .chars()
                        .take(12_000)
                        .collect();
                    decisions::rank_tags(&body, &options, kev)
                })
                .await;
            let _ = app.update(cx, |app, cx| {
                if !current(app, cx) {
                    return;
                }
                let d = app.details.draft.as_mut().unwrap();
                d.tags.job = None;
                for tag in result {
                    if let Some(i) = d.options.iter().position(|o| o.key == tag)
                        && !d.tags.ranked.contains(&i)
                    {
                        d.tags.ranked.push(i);
                    }
                }
                if !d.tags.ranked.is_empty() {
                    d.filter(cx);
                    cx.notify();
                }
            });
        }));
    }
}
