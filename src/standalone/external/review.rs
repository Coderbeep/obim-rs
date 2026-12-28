//! Conflict decisions apply to the exact pair the user inspected. This
//! modal owns two read-only views. Neither participates in tab persistence.
mod view;
use super::*;
use obim_native_editor::Selection;
use std::{io, ops::Range};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::standalone) enum Choice {
    Later,
    Copy,
    Disk,
    Keep,
}

struct Span {
    range: Range<usize>,
    hint: Option<String>,
}

impl Span {
    fn new(text: &str, mut range: Range<usize>, words: bool) -> Self {
        // A byte-precise diff can select only the CR of CRLF. Show both
        // halves together and identify changes invisible in plain text.
        let crlf = |at: usize| text[..at].ends_with('\r') && text[at..].starts_with('\n');
        if crlf(range.start) {
            range.start -= 1;
        }
        if crlf(range.end) {
            range.end += 1;
        }
        if words {
            // Highlight full words in replacements such as skies → clouds.
            let part = |c: char| c.is_alphabetic();
            let changed = &text[range.clone()];
            if changed.starts_with(part) {
                range.start = text[..range.start].trim_end_matches(part).len();
            }
            if changed.ends_with(part) {
                range.end = text.len() - text[range.end..].trim_start_matches(part).len();
            }
        }
        let hint = match &text[range.clone()] {
            "" => Some("No text".into()),
            "\r\n" => Some("CRLF".into()),
            "\n" => Some("LF".into()),
            "\r" => Some("CR".into()),
            "\t" => Some("Tab".into()),
            "\u{feff}" => Some("UTF-8 BOM".into()),
            " " => Some("Space".into()),
            s if s.bytes().all(|c| c == b' ') => Some(format!("{} spaces", s.len())),
            s if s.chars().all(char::is_whitespace) => {
                Some(format!("{} whitespace", s.chars().count()))
            }
            _ => None,
        };
        Self { range, hint }
    }
}

struct Comparison {
    disk: Arc<Version>,
    sides: [Session; 2],
    hunks: Vec<[Span; 2]>,
}

fn line_endings(s: &str) -> &'static str {
    let mut flags = 0;
    let mut tail = s;
    while let Some(i) = tail.find(['\r', '\n']) {
        tail = &tail[i..];
        if let Some(after) = tail.strip_prefix("\r\n") {
            flags |= 1;
            tail = after;
        } else {
            flags |= if tail.starts_with('\n') { 2 } else { 4 };
            tail = &tail[1..];
        }
    }
    match flags {
        0 => "No line break",
        1 => "CRLF",
        2 => "LF",
        4 => "CR",
        _ => "Mixed endings",
    }
}

fn differences(source: &str, disk: &str) -> Vec<[Span; 2]> {
    let edits = obim_core::reconcile::edits(source, disk);
    let mut offset = 0isize;
    let mut hunks = Vec::with_capacity(edits.len());
    for edit in edits {
        let from = edit.range.start.0..edit.range.end.0;
        let at = from.start.saturating_add_signed(offset);
        let to = at..at + edit.insert.len();
        offset += to.len() as isize - from.len() as isize;
        let words = !from.is_empty() && !to.is_empty();
        hunks.push([Span::new(source, from, words), Span::new(disk, to, words)]);
    }
    let endings = [line_endings(source), line_endings(disk)];
    if endings[0] != endings[1] {
        for pair in &mut hunks {
            for (index, span) in pair.iter_mut().enumerate() {
                if span
                    .hint
                    .as_deref()
                    .is_none_or(|hint| matches!(hint, "No text" | "CR" | "LF" | "CRLF"))
                {
                    span.hint = Some(endings[index].to_owned());
                }
            }
        }
    }
    hunks
}

impl Comparison {
    fn load(file: Document, local: Session) -> io::Result<Self> {
        let disk = Arc::new(file.disk_version()?);
        let hunks = differences(&local.snapshot().text().to_string(), &disk.text);
        let disk_side = Session::new("review".into(), &disk.text);
        Ok(Self {
            disk,
            sides: [local, disk_side],
            hunks,
        })
    }
}

pub(super) struct Review {
    file: Document,
    before: Snapshot,
    disk: Arc<Version>,
    editors: [Entity<PlainTextEditor>; 2],
    hunks: Vec<[Span; 2]>,
    current: usize,
    focus: FocusHandle,
    selected: Option<Choice>,
    updated: bool,
    waiting: bool,
}

impl Review {
    pub(super) fn zoom_changed(&self, cx: &mut App) {
        for editor in &self.editors {
            editor.update(cx, |_, cx| cx.notify());
        }
    }

    fn show(&mut self, current: usize, cx: &mut App) {
        let Some(pair) = self.hunks.get(current) else {
            return;
        };
        self.current = current;
        for (editor, span) in self.editors.iter().zip(pair) {
            let span = &span.range;
            editor.update(cx, |e, cx| {
                let snapshot = e.input.session.snapshot();
                // Point the head at the start. A large replacement must
                // reveal its first changed line, not the end of the block.
                let _ = e
                    .input
                    .session
                    .select(snapshot.revision, Selection::range(span.end, span.start));
                let line = snapshot.text().byte_to_line(span.start);
                e.restore_scroll_position(line.saturating_sub(2), 0.);
                cx.notify();
            });
        }
    }

    fn current_for(&self, app: &AppView, cx: &App) -> bool {
        let live = app.editor.read(cx).input.session.snapshot();
        self.file.id == app.file.id
            && self.file.path == app.file.path
            && self.file.parent_id == app.file.parent_id
            && self.file.saved.is_instance(&app.file.saved)
            && self.before.revision == live.revision
            && self.before.text().is_instance(live.text())
            && !app.tab_importing(app.editor.entity_id(), cx)
    }
}

impl Observer {
    pub(in crate::standalone) fn zoom_changed(&self, cx: &mut App) {
        if let Some(review) = &self.review {
            review.zoom_changed(cx);
        }
    }

    pub(in crate::standalone) fn reviewing(&self) -> bool {
        self.review.is_some()
    }
}

impl AppView {
    pub(in crate::standalone) fn review_changes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.can_change_tab(cx)
            && matches!(
                self.file.recovery,
                Some(Recovery::Conflict | Recovery::Changed)
            )
            && !self.held_for_changes(self.editor.entity_id(), cx)
        {
            self.explorer.cancel_open();
            self.busy = true;
            self.load_review(false, w, cx);
        }
    }

    fn load_review(&mut self, updated: bool, w: &mut Window, cx: &mut Context<Self>) {
        let file = self.file.clone();
        let request = file.clone();
        let local = self.editor.read(cx).input.session.fork_view();
        let before = local.snapshot();
        let job = cx
            .background_executor()
            .spawn(async move { Comparison::load(request, local) });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let live = app.editor.read(cx).input.session.snapshot();
                if app.file.id != file.id
                    || app.file.path != file.path
                    || !app.file.saved.is_instance(&file.saved)
                    || live.revision != before.revision
                    || !live.text().is_instance(before.text())
                    || app.tab_importing(app.editor.entity_id(), cx)
                {
                    app.close_review(w, cx);
                    return;
                }
                let Ok(Comparison { disk, sides, hunks }) = result else {
                    app.close_review(w, cx);
                    Self::error(
                        "Couldn’t read the file",
                        "Your draft is still open. Check the original file or use Save As.",
                        w,
                        cx,
                    );
                    return;
                };
                if hunks.is_empty() || disk.text.as_str() == file.saved {
                    // A concurrent save already resolved this conflict.
                    app.close_review(w, cx);
                    return;
                }
                let mut review = Review {
                    file,
                    before,
                    disk,
                    hunks,
                    current: 0,
                    editors: sides.map(|session| {
                        cx.new(|cx| PlainTextEditor::comparison(session, app.dark, w, cx))
                    }),
                    focus: cx.focus_handle(),
                    selected: None,
                    updated,
                    waiting: false,
                };
                review.show(0, cx);
                w.focus(&review.focus, cx);
                app.external.review = Some(review);
                cx.notify();
            });
        })
        .detach();
    }

    fn close_review(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.external.review = None;
        self.busy = false;
        self.return_to_editor(w, cx);
        let id = self.file.path.clone();
        self.check_documents(false, |path| Some(path) == id.as_deref(), w, cx);
    }

    pub(in crate::standalone) fn resolve_review(
        &mut self,
        choice: Choice,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.external.review.as_mut().filter(|r| !r.waiting) else {
            return;
        };
        let confirmation = match choice {
            Choice::Later => {
                self.close_review(w, cx);
                return;
            }
            Choice::Copy => None,
            Choice::Disk => Some((
                "Discard your edits to",
                "All panes will use the reviewed disk version. This cannot be undone.",
                "Use Disk",
            )),
            Choice::Keep => Some((
                "Replace the disk version of",
                "Your edits will replace the reviewed file on disk. This cannot be undone.",
                "Keep My Edits",
            )),
        };
        review.waiting = true;
        let file = review.file.clone();
        let disk = review.disk.clone();
        let response = confirmation.map(|(verb, detail, action)| {
            w.prompt(
                PromptLevel::Warning,
                &format!("{verb} “{}”?", file.name()),
                Some(detail),
                &[PromptButton::cancel("Cancel"), PromptButton::new(action)],
                cx,
            )
        });
        cx.spawn_in(w, async move |app, cx| {
            if let Some(response) = response
                && !matches!(response.await, Ok(1))
            {
                let _ = app.update_in(cx, |app, w, cx| {
                    if let Some(review) = &mut app.external.review {
                        review.waiting = false;
                        w.focus(&review.focus, cx);
                        cx.notify();
                    }
                });
                return;
            }
            // Keep rechecks in the atomic writer. Reload and Copy must also
            // recheck external replacements, even those with identical bytes.
            let replacement = if choice != Choice::Keep {
                cx.background_executor()
                    .spawn(async move {
                        file.disk_version()
                            .ok()
                            .filter(|v| v == disk.as_ref())
                            .map(|v| file.reloaded(&v))
                    })
                    .await
            } else {
                None
            };
            let _ = app.update_in(cx, |app, w, cx| {
                app.finish_review(choice, replacement, w, cx);
            });
        })
        .detach();
    }

    fn finish_review(
        &mut self,
        choice: Choice,
        replacement: Option<(Document, Session)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.external.review.as_ref() else {
            return;
        };
        if !review.current_for(self, cx) {
            self.close_review(w, cx);
            Self::error(
                "Your draft changed during review",
                "Check your edits before choosing again.",
                w,
                cx,
            );
            return;
        }
        if choice == Choice::Keep {
            match self
                .file
                .save_reviewed(&review.before, &review.disk, |target| {
                    self.editor.read(cx).save_attachments(target)
                }) {
                Ok(()) => {
                    self.external.review = None;
                    self.busy = false;
                    self.did_save(false, None, w, cx);
                    return;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    self.close_review(w, cx);
                    Self::error("Couldn’t save your edits", &error.to_string(), w, cx);
                    return;
                }
            }
        } else if let Some((file, session)) = replacement
            && file.path.as_deref().and_then(Stamp::current) == Some(review.disk.stamp)
        {
            let copy = if choice == Choice::Copy {
                match self.write_conflict_copy(cx) {
                    Ok(note) => Some(note),
                    Err(error) => {
                        self.close_review(w, cx);
                        Self::error("Couldn’t save a copy", &error.to_string(), w, cx);
                        return;
                    }
                }
            } else {
                None
            };
            self.external.review = None;
            self.busy = false;
            let source = self.editor.read(cx);
            let (top, mode) = (source.scroll_position(), source.mode());
            self.reload_views(file, session, w, cx);
            if let Some(note) = copy {
                self.add_tab(note, true, w, cx);
                self.editor.update(cx, |editor, cx| {
                    editor.set_mode(mode, cx);
                    editor.restore_scroll_position(top.0, top.1);
                    cx.notify();
                });
                self.rescan(false, w, cx);
            }
            self.check_documents(false, |_| true, w, cx);
            return;
        }
        self.load_review(true, w, cx);
    }

    fn write_conflict_copy(&self, cx: &App) -> io::Result<(Document, Session)> {
        let editor = self.editor.read(cx);
        let session = editor.input.session.fork_view();
        let snapshot = session.snapshot();
        let name = self.file.name();
        let path = Path::new(&name);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let ext = &name[stem.len()..];
        for index in 1..=50 {
            let count = if index == 1 {
                String::new()
            } else {
                format!(" {index}")
            };
            let mut file = self
                .file
                .sibling_copy(&format!("{stem} — conflict copy{count}{ext}"));
            let Some(dest) = file.path.as_ref() else {
                break;
            };
            if self.tab_by_path(dest).is_some() || dest.try_exists()? {
                continue;
            }
            match file.save_with(&snapshot, None, |target| editor.save_attachments(target)) {
                Ok(()) => return Ok((file, session)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::other("Choose a different name with Save As."))
    }
}

#[cfg(test)]
mod tests {
    use super::differences;

    #[test]
    fn highlights_complete_words_and_describes_invisible_edits() {
        let a = "東京\nClear skies\nsame\none";
        let b = "東京\nHeavy clouds\nsame\ntwo";
        let spans = differences(a, b);
        assert_eq!(spans.len(), 2);
        for (pair, [left, right]) in spans
            .iter()
            .zip([["Clear skies", "Heavy clouds"], ["one", "two"]])
        {
            assert_eq!(&a[pair[0].range.clone()], left);
            assert_eq!(&b[pair[1].range.clone()], right);
        }
        for (before, after, expected) in [
            ("a\r\n", "a\n", ["CRLF", "LF"]),
            ("a\r\nb\r\n", "a\nb\n", ["CRLF", "LF"]),
            ("a \n", "a\t\n", ["Space", "Tab"]),
            ("note", "\u{feff}note", ["No text", "UTF-8 BOM"]),
        ] {
            let pair = &differences(before, after)[0];
            assert_eq!(pair[0].hint.as_deref(), Some(expected[0]));
            assert_eq!(pair[1].hint.as_deref(), Some(expected[1]));
        }
    }
}
