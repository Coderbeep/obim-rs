//! JSON stays in the ordinary text session. Validation and layout work run
//! on immutable snapshots. Only the exact originating view may apply a plan.
use super::*;
use crate::{
    json::{self, Analysis, Layout, Structure},
    ui::icons,
};
use std::sync::Arc;

mod toolbar;

const MAX_BYTES: usize = 10 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JsonAction {
    Format,
    Minify,
    FoldAll,
    UnfoldAll,
    GoToError,
}

#[derive(Default)]
pub(super) struct Tools {
    source: Option<Snapshot>,
    pub(super) data: Option<Arc<Analysis>>,
    check: Option<Task<()>>,
    command: Option<Task<()>>,
}

impl Tools {
    pub(super) fn structure(&self) -> Option<&Structure> {
        self.data.as_deref()?.as_ref().ok()
    }

    fn current(&self, snapshot: &Snapshot) -> bool {
        self.source.as_ref().is_some_and(|s| {
            s.revision == snapshot.revision
                && s.document_id == snapshot.document_id
                && s.text().is_instance(snapshot.text())
        })
    }
}

pub(super) fn tokens(line: &str, p: Palette) -> highlight::Tokens {
    if line.len() > 8 * 1024 {
        return vec![];
    }
    json::line_tokens(line)
        .map(|(range, role)| {
            (
                range,
                match role {
                    "property" => p.link,
                    "string" => p.success,
                    "number" | "literal" => p.warning,
                    _ => p.ink,
                },
            )
        })
        .collect()
}

impl PlainTextEditor {
    pub fn is_json(&self) -> bool {
        self.markdown.as_ref().is_some_and(|s| s.json.is_some())
    }

    /// The inspector never displays or navigates a stale tree. A missing
    /// result on a JSON editor means the current revision is still checking.
    pub fn json_snapshot(&self) -> Option<Arc<Analysis>> {
        let tools = self.markdown.as_ref()?.json.as_ref()?;
        if !tools.current(&self.input.session.snapshot()) {
            return None;
        }
        tools.data.clone()
    }

    pub(in crate::surface) fn check_json(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let Some(tools) = state.json.as_mut() else {
            return;
        };
        let source = self.input.session.snapshot();
        if tools.current(&source) {
            return;
        }
        // Dropping both tasks cancels delivery after edits, tab replacement
        // or a Save As that changes this editor's filename.
        let delay = tools.source.is_some() && source.len_bytes() >= 64 * 1024;
        *tools = Tools {
            source: Some(source.clone()),
            ..Tools::default()
        };
        if source.len_bytes() > MAX_BYTES {
            tools.data = Some(Arc::new(Err(json::Diagnostic {
                offset: 0,
                line: 0,
                message: "JSON tools support documents up to 10 MiB.",
            })));
            cx.notify();
            return;
        }
        tools.check = Some(cx.spawn(async move |entity, cx| {
            // Coalesce bursts of typing in larger documents before the
            // expensive scan is submitted to the background pool.
            if delay {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
            }
            let (source, data) = cx
                .background_executor()
                .spawn(async move {
                    let data = json::inspect(&source.text().to_string());
                    (source, Arc::new(data))
                })
                .await;
            let _ = entity.update(cx, |editor, cx| {
                let Some(state) = editor.markdown.as_mut() else {
                    return;
                };
                let Some(tools) = state.json.as_mut() else {
                    return;
                };
                if !tools.current(&source) || !tools.current(&editor.input.session.snapshot()) {
                    return;
                }
                tools.data = Some(data);
                if !state.large {
                    state.invalidate(&editor.list);
                }
                cx.notify();
            });
        }));
    }

    pub fn json_action(
        &mut self,
        action: JsonAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_json() || self.input.held() || self.input.marked().is_some() {
            return false;
        }
        match action {
            JsonAction::GoToError => {
                let Some(data) = self.json_snapshot() else {
                    return false;
                };
                let Err(error) = &*data else { return false };
                self.go_to_offset(error.offset, cx);
                self.focus(w, cx);
                true
            }
            JsonAction::FoldAll | JsonAction::UnfoldAll => {
                self.focus(w, cx);
                self.json_folds(None, action == JsonAction::UnfoldAll, cx)
            }
            JsonAction::Format | JsonAction::Minify => {
                if self.input.session.is_read_only() {
                    return false;
                }
                self.check_json(cx);
                let Some(tools) = self.markdown.as_mut().and_then(|s| s.json.as_mut()) else {
                    return false;
                };
                if tools.command.is_some() || tools.data.as_deref().is_some_and(Result::is_err) {
                    return false;
                }
                let mode = if action == JsonAction::Format {
                    Layout::Format
                } else {
                    Layout::Minify
                };
                let source = self.input.session.snapshot();
                let selection = self.input.session.selections().clone();
                let task = cx.background_executor().spawn(async move {
                    let result = json::changes(&source.text().to_string(), mode, &selection);
                    (source, selection, result)
                });
                tools.command = Some(cx.spawn_in(w, async move |entity, cx| {
                    let (source, selection, result) = task.await;
                    let _ = entity.update_in(cx, |editor, w, cx| {
                        let Some(tools) = editor.markdown.as_mut().and_then(|s| s.json.as_mut()) else { return };
                        tools.command = None;
                        cx.notify();
                        if !tools.current(&source) || !tools.current(&editor.input.session.snapshot())
                            || editor.input.session.selections() != &selection
                            || editor.input.held() || editor.input.marked().is_some()
                            || editor.input.session.is_read_only() || !editor.has_focus(w)
                        {
                            return;
                        }
                        let Ok(plan) = result else { return };
                        let Some((edits, selection_after)) = plan else {
                            editor.error = "This JSON needs too many whitespace changes to apply at once. The document is unchanged.".into();
                            return;
                        };
                        if edits.is_empty() {
                            return;
                        }
                        let result = editor.input.session.apply_many(Transaction {
                            expected_revision: source.revision,
                            edits, selection_after,
                            origin: Origin::Command,
                            history_group: HistoryGroup::Isolated,
                        });
                        editor.changed(source, result.map(Some), cx);
                    });
                }));
                self.focus(w, cx);
                cx.notify();
                true
            }
        }
    }

    pub(super) fn json_folds(
        &mut self,
        at: Option<usize>,
        clear: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.input.held() || self.input.marked().is_some() {
            return false;
        }
        let Some(info) = self.json_snapshot() else {
            return false;
        };
        let Ok(data) = info.as_ref() else {
            return false;
        };
        let Some(doc) = self.structure() else {
            return false;
        };
        let state = self.markdown.as_mut().unwrap();
        let folds = Rc::make_mut(&mut state.folds);
        if let Some(line) = at {
            let Some(fold) = data.folds.get(&line) else {
                return false;
            };
            if !folds.remove(&line) {
                folds.retain(|i| *i < line || *i > fold.end);
                folds.insert(line);
            }
        } else {
            folds.clear();
            if !clear {
                let mut next = 0;
                for (&start, fold) in &data.folds {
                    if start >= next {
                        folds.insert(start);
                        next = fold.end + 1;
                    }
                }
            }
        }
        // A collapsed range must not leave the active caret invisible.
        let selections = self.input.session.selections().map(|s| {
            let line = doc.line_at(s.head.offset.0);
            if let Some(&i) = folds.range(..line).next_back()
                && data.folds.get(&i).is_some_and(|fold| line <= fold.end)
            {
                return Ok(Selection::caret(doc.lines[i].range.end));
            }
            Ok(s)
        });
        if let Ok(set) = selections
            && &set != self.input.session.selections()
        {
            let _ = self.input.session.select_many(doc.revision, set);
        }
        state.interaction.clear();
        state.invalidate(&self.list);
        cx.notify();
        true
    }
}
