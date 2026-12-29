//! Suggestions follow the active Markdown selection. Ranking never mutates
//! the note. Each button revalidates the target before using a native command.
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod list;
mod marker;
mod preview;
mod rewrite;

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
    prepared: rewrite::Prepared,
    preview: Option<Action>,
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
    dark: bool,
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
            && !editor.input.session.selections().is_multiple()
            && editor.input.marked().is_none()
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

    fn clear_selection_actions(&mut self, w: &mut Window) {
        if let Some(old) = self.selection_actions.take() {
            for picture in old.prepared.rewrites.into_iter().filter_map(|r| r.picture) {
                let _ = w.drop_image(picture.image);
            }
        }
    }

    pub(super) fn prepare_selection_actions(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.selection_ready(w, cx) {
            self.clear_selection_actions(w);
            return;
        }
        let dark = ui::Palette::resolve(self.dark, w.appearance()).dark();
        if self
            .selection_actions
            .as_ref()
            .is_some_and(|offer| offer.target.current(self, cx) && offer.target.dark == dark)
        {
            return;
        }
        self.clear_selection_actions(w);
        let session = &self.editor.read(cx).input.session;
        let target = Rc::new(Target {
            editor: self.editor.entity_id(),
            document: self.file.id,
            workspace: self.explorer.folder.clone(),
            revision: session.snapshot().revision,
            selection: session.selection(),
            kev: self.decisions.kev,
            dark,
        });
        let request = target.clone();
        let job = cx.spawn_in(w, async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let Ok(Some((session, task, extract))) = app.update_in(cx, |app, w, cx| {
                if !app.active_target(&request, w, cx) {
                    return None;
                }
                Some((
                    app.editor.read(cx).input.session.fork_view(),
                    app.explorer
                        .folder
                        .as_ref()
                        .is_some_and(|folder| app.file.accepts_workspace_links(folder)),
                    app.can_offer_extraction(w, cx),
                ))
            }) else {
                return;
            };
            let kev = request.kev;
            let prepared = cx
                .background_executor()
                .spawn_with_priority(Priority::Low, async move {
                    rewrite::prepare(&session, task, extract, kev, dark)
                })
                .await;
            let _ = app.update_in(cx, |app, w, cx| {
                if app.active_target(&request, w, cx) && !prepared.actions.is_empty() {
                    app.selection_actions.as_mut().unwrap().prepared = prepared;
                    cx.notify();
                }
            });
        });
        self.selection_actions = Some(Offer {
            target,
            prepared: Default::default(),
            preview: None,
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
                .is_some_and(|offer| offer.prepared.actions.contains(&action))
        {
            return;
        }
        match action {
            Action::NewTask => self.capture_selection_task(w, cx),
            Action::Extract => self.extract_selection(w, cx),
            _ => {
                self.selection_actions.as_mut().unwrap().preview = Some(action);
                cx.notify();
            }
        }
    }

    fn confirm_rewrite(
        &mut self,
        target: &Rc<Target>,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.active_target(target, w, cx) {
            return;
        }
        let Some(plan) = self
            .selection_actions
            .as_ref()
            .filter(|o| o.preview == Some(action))
            .and_then(|o| o.prepared.get(action))
        else {
            return;
        };
        let tx = plan.transaction.clone();
        self.clear_selection_actions(w);
        self.editor.update(cx, |ed, cx| {
            ed.apply_markdown_preview(tx, action == Action::Link, cx)
        });
        cx.notify();
    }
}

// Keep the command's actual edit extent in mind. In particular, prefix
// commands edit entire lines and Link can remove an existing destination.
pub(super) fn candidates(
    doc: &Markdown,
    range: Range<usize>,
    task: bool,
    mut extract: bool,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let text = doc.source[range.clone()].trim();
    if text.is_empty() || doc.intersects_literal_syntax(&range) {
        return actions;
    }
    let first = doc.line_at(range.start);
    let last = doc.line_at(range.end - 1);
    let lines = &doc.lines[first..=last];
    // A BOM hides the opening YAML fence from the ordinary Markdown index.
    if doc.source.starts_with('\u{feff}')
        && doc.text(0).trim_start_matches('\u{feff}').trim_end() == "---"
        && !(1..first).any(|i| doc.text(i).trim_end() == "---")
    {
        return actions;
    }
    let mut includes_prefix = false;
    for line in lines {
        if line.block != Block::Text {
            return actions;
        }
        // CommonMark consumes reference definitions without emitting a span.
        let source = doc.source[line.range.clone()].trim_start();
        if source.starts_with('[') && source.contains("]:") {
            return actions;
        }
        let prefix = [
            line.item.as_ref().map(|item| item.content),
            line.quote.as_ref().map(|marker| marker.end),
            line.callout.as_ref().map(|marker| marker.end),
        ];
        if prefix.into_iter().flatten().any(|end| range.start < end) {
            // Moving a marker without its full row changes the rest of the list.
            if range.start > line.range.start || range.end < line.range.end {
                return actions;
            }
            includes_prefix = true;
        }
    }
    let line = &doc.lines[first];
    let mut link = !includes_prefix
        && first == last
        && range.end <= line.range.end
        && !doc.source[..range.start].ends_with(['!', '\\']);
    let mut equation = !text.contains('$');
    let mut crosses_rows = false;
    for &id in lines.iter().flat_map(|l| &l.spans) {
        let span = &doc.spans[id];
        if span.range.end <= range.start || span.range.start >= range.end {
            continue;
        }
        let whole = range.start <= span.range.start && span.range.end <= range.end;
        // A marker on each line would split a single inline object in two.
        crosses_rows |= first != last && doc.source[span.range.clone()].contains('\n');
        match &span.kind {
            Kind::Bold | Kind::Italic | Kind::Strike => {
                // Styling may surround a selection, but never split a delimiter.
                if !whole && (range.start < span.content.start || range.end > span.content.end) {
                    return actions;
                }
                equation &= whole && text.contains('\\') && !matches!(span.kind, Kind::Strike);
            }
            Kind::Escape if whole => link = false,
            _ => {
                // Complete inline objects can travel with surrounding prose.
                // A selected fragment (or just the object) has no useful edit.
                if !whole || text == &doc.source[span.range.clone()] {
                    return actions;
                }
                if let Kind::Link {
                    target,
                    destination,
                    ..
                } = &span.kind
                {
                    if !target.closed {
                        return actions;
                    }
                    // A text-only selection cannot take a local heading with it.
                    extract &= !destination.starts_with('#');
                }
                link = false;
                equation = false;
            }
        }
    }

    if task
        && !text.contains(char::is_control)
        && text.chars().count() <= 160
        && !includes_prefix
        && line.item.as_ref().is_none_or(|item| item.task.is_none())
    {
        actions.push(Action::NewTask);
    }
    if extract {
        actions.push(Action::Extract);
    }
    if link {
        actions.push(Action::Link);
    }
    let end = doc.lines[last].range.end;
    if doc.source[line.range.start..range.start].trim().is_empty()
        && (range.end >= end || doc.source[range.end..end].trim().is_empty())
        && lines.iter().all(|l| l.item.is_none() && l.quote.is_none())
    {
        // Even after a blank line Markdown may pull indented code, prose or
        // another list into the new final item. Keep that content independent.
        let indented_after = (last + 1..doc.lines.len())
            .map(|i| doc.text(i))
            .find(|row| !row.trim().is_empty())
            .is_some_and(|row| {
                row.starts_with("  ") || row.trim_start_matches(' ').starts_with('\t')
            });
        if !crosses_rows
            && !indented_after
            && lines
                .iter()
                .all(|l| !doc.source[l.range.clone()].trim().is_empty())
        {
            actions.push(Action::Checklist);
            if first != last {
                actions.push(Action::NumberedList);
                actions.push(Action::BulletList);
            }
        }
        actions.push(Action::Quote);
        if equation {
            actions.push(Action::Equation);
        }
    } else if equation
        && decisions::math::looks_like_math(text)
        && first == last
        && !includes_prefix
        && range.end <= line.range.end
        && !doc.source[..range.start].ends_with(['$', '\\'])
        && !doc.source[range.end..].starts_with('$')
    {
        actions.push(Action::InlineMath);
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::{Action, Markdown, Session, candidates};

    fn options(source: &str, text: &str, workspace: bool) -> Vec<Action> {
        let doc = Markdown::parse(&Session::new("selection".into(), source).snapshot());
        let at = source.find(text).unwrap();
        candidates(&doc, at..at + text.len(), workspace, workspace)
    }

    fn for_text(source: &str, text: &str) -> Vec<Action> {
        options(source, text, false)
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

    #[test]
    fn protected_syntax_never_becomes_a_workspace_suggestion() {
        for (source, selection) in [
            ("---\nsecret: value\n---\nBody", "value"),
            ("\u{feff}---\nsecret: value\n---\nBody", "value"),
            ("Read [the paper](./Paper.pdf)", "the paper"),
            ("Read [the paper](./Paper.pdf)", "Read [the paper"),
            ("See [[draft|Title]]", "draft"),
            ("See [[unfinished", "See [[unfinished"),
            ("Use ![Map](./Map.png)", "Map.png"),
            ("Check `x=y`", "x=y"),
            ("Before $x=y$ after", "x=y"),
            ("$x=y$", "$x=y$"),
            ("Check **bold** text", "Check **bo"),
            ("<!-- private -->", "private"),
            ("Visit <https://example.org>", "example.org"),
            ("Read [the paper][id]\n\n[id]: ./Paper.pdf", "the paper"),
            ("Read [the paper][id]\n\n[id]: ./Paper.pdf", "Paper.pdf"),
            ("- [x] Send report", "[x] Send report"),
            ("- First\n- Second", "- First\n- Sec"),
        ] {
            assert!(options(source, selection, true).is_empty(), "{source}");
        }
    }

    #[test]
    fn preserve_existing_formatting_and_allow_complete_prose() {
        let text = "Send **notes** and [figures](./Diagram.md)";
        let actions = options(text, text, true);
        assert!(actions.contains(&Action::Extract));
        assert!(actions.contains(&Action::NewTask));
        assert!(!actions.contains(&Action::Equation));
        assert!(!actions.contains(&Action::Link));
        assert_eq!(for_text(text, "notes"), [Action::Link]);
        assert_eq!(
            for_text("See <!-- private -->Label", "Label"),
            [Action::Link]
        );
        assert!(!options("- [x] Send report", "Send report", true).contains(&Action::NewTask));
        assert!(!for_text("> Quoted text", "> Quoted text").contains(&Action::Link));
        let list = "- First\n- Second";
        assert!(options(list, list, true).contains(&Action::Extract));
        let local = "See [Methods](#methods)";
        assert!(!options(local, local, true).contains(&Action::Extract));
        let separated = "Check battery\n\nPack camera";
        assert!(!for_text(separated, separated).contains(&Action::Checklist));
    }
}
