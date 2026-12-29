//! Suggestions follow the active Markdown selection. Ranking never mutates
//! the note. Each button revalidates the target before using a native command.
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod marker;

use super::*;
use decisions::Action;
use obim_native_editor::{
    Revision, Selection,
    markdown::{Block, Kind, Markdown},
};
use std::{ops::Range, rc::Rc, time::Duration};

pub(super) type State = Option<Offer>;

pub(super) struct Offer {
    target: Rc<Target>,
    actions: Vec<Action>,
    // Dropping the offer cancels a pending delay or delivery.
    _job: Task<()>,
}

struct Target {
    editor: EntityId,
    document: uuid::Uuid,
    workspace: Option<Arc<explorer::Folder>>,
    revision: Revision,
    selection: Selection,
    kev: bool,
}

impl Target {
    fn current(&self, app: &AppView, cx: &App) -> bool {
        let session = &app.editor.read(cx).input.session;
        self.editor == app.editor.entity_id()
            && self.document == app.file.id
            && self.revision == session.snapshot().revision
            && self.selection == session.selection()
            && self.kev == app.decisions.kev
            && match (&self.workspace, &app.explorer.folder) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

impl AppView {
    fn selection_ready(&self, w: &Window, cx: &App) -> bool {
        let editor = self.editor.read(cx);
        self.decisions.selection
            && !editor.input.dragging
            && !editor.is_source_mode()
            && !editor.frontmatter_source()
            && editor.has_focus(w)
            && !editor.find_has_focus(w, cx)
            && !self.chrome.sheet_open()
            && !self.explorer.picker_open()
            && !self.tabs.dragging()
            && editor.can_extract_text()
            && editor.input.range().len() <= 32 * 1024
            && self.can_insert_template(cx)
    }

    fn active_target(&self, target: &Rc<Target>, w: &Window, cx: &App) -> bool {
        self.selection_actions
            .as_ref()
            .is_some_and(|offer| Rc::ptr_eq(target, &offer.target))
            && target.current(self, cx)
            && self.selection_ready(w, cx)
    }

    pub(super) fn prepare_selection_actions(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.selection_ready(w, cx) {
            self.selection_actions = None;
            return;
        }
        if self
            .selection_actions
            .as_ref()
            .is_some_and(|offer| offer.target.current(self, cx))
        {
            return;
        }
        let session = &self.editor.read(cx).input.session;
        let target = Rc::new(Target {
            editor: self.editor.entity_id(),
            document: self.file.id,
            workspace: self.explorer.folder.clone(),
            revision: session.snapshot().revision,
            selection: session.selection(),
            kev: self.decisions.kev,
        });
        let request = target.clone();
        let job = cx.spawn_in(w, async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let Ok(Some((text, choices))) = app.update_in(cx, |app, w, cx| {
                if !app.active_target(&request, w, cx) {
                    return None;
                }
                let doc = app.editor.update(cx, |ed, _| ed.markdown_snapshot())?;
                let range = request.selection.bytes();
                let choices = candidates(
                    &doc,
                    range.clone(),
                    app.explorer
                        .folder
                        .as_ref()
                        .is_some_and(|folder| app.file.accepts_workspace_links(folder)),
                    app.can_offer_extraction(w, cx),
                );
                (!choices.is_empty()).then(|| (doc.source[range].to_owned(), choices))
            }) else {
                return;
            };
            let kev = request.kev;
            let actions = cx
                .background_executor()
                .spawn_with_priority(Priority::Low, async move {
                    decisions::rank_actions(&text, &choices, kev)
                })
                .await;
            let _ = app.update_in(cx, |app, w, cx| {
                if app.active_target(&request, w, cx) && !actions.is_empty() {
                    app.selection_actions.as_mut().unwrap().actions = actions;
                    cx.notify();
                }
            });
        });
        self.selection_actions = Some(Offer {
            target,
            actions: vec![],
            _job: job,
        });
    }

    fn apply_selection_action(
        &mut self,
        target: &Rc<Target>,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.active_target(target, w, cx)
            || !self
                .selection_actions
                .as_ref()
                .is_some_and(|offer| offer.actions.contains(&action))
        {
            return;
        }
        let command = match action {
            Action::NewTask => return self.capture_selection_task(w, cx),
            Action::Extract => return self.extract_selection(w, cx),
            Action::Checklist => Command::Task,
            Action::NumberedList => Command::Numbered,
            Action::Quote => Command::Quote,
            Action::Link => Command::Link,
            Action::Equation => Command::Math,
        };
        self.editor
            .update(cx, |ed, cx| ed.markdown_command(command, cx));
    }
}

// Block commands change entire source lines. Only offer them when the user
// selected those lines, and never add a second prefix to an existing list.
fn candidates(doc: &Markdown, range: Range<usize>, task: bool, extract: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    if doc.source[range.clone()].trim().is_empty() {
        return actions;
    }
    let first = doc.line_at(range.start);
    let last = doc.line_at(range.end - 1);
    let lines = &doc.lines[first..=last];
    if lines.iter().any(|line| line.block != Block::Text) {
        return actions;
    }
    if task {
        actions.push(Action::NewTask);
    }
    if extract {
        actions.push(Action::Extract);
    }
    if first == last
        && range.end <= doc.lines[first].range.end
        && !doc.lines[first].spans.iter().any(|&i| {
            let span = &doc.spans[i];
            span.range.start < range.end
                && span.range.end > range.start
                && matches!(
                    span.kind,
                    Kind::Code | Kind::Link { .. } | Kind::Math { .. }
                )
        })
    {
        actions.push(Action::Link);
    }
    let start = doc.lines[first].range.start;
    let end = doc.lines[last].range.end;
    if doc.source[start..range.start].trim().is_empty()
        && (range.end >= end || doc.source[range.end..end].trim().is_empty())
        && lines.iter().all(|l| l.item.is_none() && l.quote.is_none())
    {
        actions.extend([
            Action::Checklist,
            Action::NumberedList,
            Action::Quote,
            Action::Equation,
        ]);
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::{Action, Markdown, Session, candidates};

    fn for_text(source: &str, text: &str) -> Vec<Action> {
        let doc = Markdown::parse(&Session::new("selection".into(), source).snapshot());
        let at = source.find(text).unwrap();
        candidates(&doc, at..at + text.len(), false, false)
    }

    #[test]
    fn line_commands_require_complete_unstructured_lines() {
        let text = "Send the report\nCheck the results";
        let actions = for_text(text, text);
        assert!(actions.contains(&Action::Checklist));
        assert!(actions.contains(&Action::NumberedList));
        assert!(!actions.contains(&Action::NewTask));
        assert!(!actions.contains(&Action::Extract));
        assert_eq!(for_text(text, "the report"), [Action::Link]);
        for eol in ["\n", "\r\n"] {
            let line = format!("Atlas{eol}");
            assert!(!for_text(&format!("{line}Next"), &line).contains(&Action::Link));
        }
        assert!(!for_text("- [ ] Pack", "Pack").contains(&Action::Checklist));
        assert!(for_text("[site](https://example.org)", "site").is_empty());
        assert!(for_text("```rs\nlet a = 1;\n```", "let a = 1;").is_empty());
    }
}
