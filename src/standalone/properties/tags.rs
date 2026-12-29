//! Rank existing tag options in the two Add tag fields. Opening either field
//! immediately shows the full workspace list, even if a model is unavailable.
use super::*;
use std::time::Duration;

// Do not use the enclosing folders, the file extension or an unsaved
// document's placeholder name as evidence for a topic.
fn saved_title(file: &Document) -> &str {
    file.path
        .as_deref()
        .filter(|_| file.existed)
        .and_then(Path::file_stem)
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
}

// A BOM or leading whitespace can hide a YAML fence from the normal parser.
// In that case leave the picker unranked, even for an unterminated header.
fn unparsed_header(body: &str) -> bool {
    body.trim_start_matches(|c: char| c == '\u{feff}' || c.is_whitespace())
        .split(['\r', '\n'])
        .next()
        .is_some_and(|line| line.trim_end() == "---")
}

#[derive(Default)]
pub(super) struct Suggestions {
    // Only indices into Draft::options can reach the picker. Replacing those
    // options drops this state, which also cancels the outstanding request.
    pub(super) ranked: Vec<usize>,
    pub(super) keep_order: bool,
    provider: Option<(bool, PathBuf, String)>,
    job: Option<Task<()>>,
}

impl Suggestions {
    pub(super) fn watch_pointer(&self) -> bool {
        !self.keep_order && self.job.as_ref().is_some_and(|job| !job.is_ready())
    }
}

impl Draft {
    fn idle_tag_picker(&self, cx: &App) -> bool {
        let input = &self.field.read(cx).input;
        !self.dismissed
            && self.selected.is_none()
            && !input.held()
            && input.session.snapshot().len_bytes() == 0
            && self.scroll.0.borrow().base_handle.offset().y == px(0.)
    }

    pub(super) fn finish_tag_suggestions(&mut self, result: Vec<String>, cx: &App) {
        self.tags.job = None;
        for tag in result {
            if let Some(i) = self.options.iter().position(|o| o.key == tag)
                && !self.tags.ranked.contains(&i)
            {
                self.tags.ranked.push(i);
            }
        }
        // A slow response may still mark relevant rows. Keep the order,
        // selection and scroll in place once the user starts choosing.
        if !self.tags.ranked.is_empty() && !self.tags.keep_order && self.idle_tag_picker(cx) {
            self.filter(cx);
        }
    }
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
            // A rename can keep both the document identity and revision.
            .map(|root| {
                (
                    self.decisions.kev,
                    root.to_owned(),
                    saved_title(&self.file).to_owned(),
                )
            });
        if d.tags.provider == provider
            && (d.tags.job.as_ref().is_none_or(|job| !job.is_ready()) || !d.idle_tag_picker(cx))
        {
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
        let Some((kev, workspace, title)) = provider else {
            return;
        };
        let id = d.field.entity_id();
        let target = d.target;
        let model_title = title.clone();
        let current = move |app: &AppView, cx: &App| {
            app.decisions.tags
                && app.decisions.kev == kev
                && app.explorer.root() == Some(workspace.as_path())
                && saved_title(&app.file) == title
                && app.check_field(target, cx).is_ok()
                && app
                    .details
                    .draft
                    .as_ref()
                    .is_some_and(|d| d.field.entity_id() == id)
        };
        d.tags.job = Some(cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let Ok(Some((snapshot, start, options))) = app.update(cx, |app, cx| {
                if !current(app, cx) {
                    return None;
                }
                let d = app
                    .details
                    .draft
                    .as_ref()
                    .filter(|d| d.idle_tag_picker(cx))?;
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
                    if unparsed_header(&body) {
                        return Vec::new();
                    }
                    decisions::rank_note_tags(&model_title, &body, &options, kev)
                })
                .await;
            let _ = app.update(cx, |app, cx| {
                if !current(app, cx) {
                    return;
                }
                let d = app.details.draft.as_mut().unwrap();
                d.finish_tag_suggestions(result, cx);
                if !d.tags.ranked.is_empty() && !d.dismissed {
                    cx.notify();
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{Document, saved_title, unparsed_header};

    #[test]
    fn only_a_saved_stem_contributes_to_tag_suggestions() {
        let (mut file, _) = Document::blank();
        assert_eq!(saved_title(&file), "");
        file.path = Some("Private folder/Chapter 2.1.markdown".into());
        assert_eq!(saved_title(&file), "");
        file.existed = true;
        assert_eq!(saved_title(&file), "Chapter 2.1");
    }

    #[test]
    fn unrecognized_yaml_stays_out_of_tag_suggestions() {
        for sample in [
            "\u{feff}---\nprivate: value\n---\nBody",
            " \n\u{feff}---\t\r\nprivate: value\r\n---",
            "\u{feff}---\rprivate: unfinished",
        ] {
            assert!(unparsed_header(sample));
        }
        assert!(!unparsed_header("\u{feff}# Marine biology\n\n---\nNotes"));
        assert!(!unparsed_header("---ordinary prose"));
    }
}
