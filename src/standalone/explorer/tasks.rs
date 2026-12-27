//! The explorer only needs canonical task identity and lifecycle. Read a
//! bounded header for visible notes. The live buffer takes precedence over
//! saved data.
use super::{AppView, Folder, Kind};
use crate::standalone::tasks::note::{self as task_note, Status as TaskStatus};
use gpui::Context;
use obim_native_editor::Snapshot;
use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    Plain,
    Open,
    Done,
    Cancelled,
}

// A template can contain a complete task header. Its generated notes are
// managed tasks, but a content match in the template must remain a plain hit.
pub(super) fn source_status(path: &Path, text: &str) -> Status {
    if crate::standalone::knap::is_template(path) {
        Status::Plain
    } else {
        status(text)
    }
}

fn status(text: &str) -> Status {
    if text.len() > task_note::MAX_BYTES || !task_note::possible_header(text.as_bytes()) {
        return Status::Plain;
    }
    match task_note::status(text) {
        Some(TaskStatus::Open) => Status::Open,
        Some(TaskStatus::Done) => Status::Done,
        Some(TaskStatus::Cancelled) => Status::Cancelled,
        None => Status::Plain,
    }
}

pub(super) fn live(note: &Snapshot) -> Status {
    let text = note.text();
    let mut chunks = text.chunks().peekable();
    if note.len_bytes() > task_note::MAX_BYTES
        || !chunks
            .peek()
            .is_some_and(|chunk| task_note::possible_header(chunk.as_bytes()))
    {
        return Status::Plain;
    }
    // Scan the rope without flattening the body or an unterminated header.
    // The board splits only at LF, unlike Rope::lines, which also splits at CR.
    let mut start = 0;
    let mut end = 0;
    for part in chunks.flat_map(|chunk| chunk.split_inclusive('\n')) {
        end += part.len();
        if !part.ends_with('\n') && end != note.len_bytes() {
            continue;
        }
        let fence = if part.len() == end - start {
            task_note::fence(part.chars(), start == 0)
        } else {
            task_note::fence(text.byte_slice(start..end).chars(), start == 0)
        };
        if start == 0 && !fence {
            return Status::Plain;
        }
        if start > 0 && fence {
            return status(&text.byte_slice(..end).to_string());
        }
        start = end;
    }
    Status::Plain
}

pub(super) fn saved(folder: &Folder, path: &Path) -> Status {
    let Ok(file) = folder.regular(path) else {
        return Status::Plain;
    };
    if !file
        .metadata()
        .is_ok_and(|m| m.len() <= task_note::MAX_BYTES as u64)
    {
        return Status::Plain;
    }
    let mut reader = BufReader::new(file.take(task_note::MAX_BYTES as u64 + 1));
    if !reader.fill_buf().is_ok_and(task_note::possible_header) {
        return Status::Plain;
    }
    let mut header = String::new();
    if reader.read_line(&mut header).is_err() || !task_note::fence(header.chars(), true) {
        return Status::Plain;
    }
    loop {
        let start = header.len();
        if !reader.read_line(&mut header).is_ok_and(|n| n > 0) {
            return Status::Plain;
        }
        if task_note::fence(header[start..].chars(), false) {
            return source_status(path, &header);
        }
    }
}

impl AppView {
    pub(in crate::standalone) fn update_task(&mut self, cx: &mut Context<Self>) {
        if self.explorer.current.is_some() {
            let note = self.editor.read(cx).input.session.snapshot();
            if self
                .explorer
                .active_task
                .is_some_and(|(r, _)| r == note.revision)
            {
                if self.editor.read(cx).requesting_resources() {
                    self.index_resources(false, cx);
                }
                return;
            }
            let task = live(&note);
            let old = self.explorer.active_task.replace((note.revision, task));
            if old.is_none_or(|(_, status)| status != task) {
                cx.notify();
            }
            self.index_resources(false, cx);
        } else if self.file.draft_in(self.explorer.folder.as_deref()) {
            self.index_resources(false, cx);
        }
    }

    pub(in crate::standalone) fn is_task(&self, path: &Path, cx: &gpui::App) -> bool {
        if crate::standalone::knap::is_template(path) {
            return false;
        }
        if self.explorer.current.as_deref() == Some(path) {
            self.explorer
                .active_task
                .is_some_and(|(_, status)| status != Status::Plain)
        } else if let Some(id) = self.tab_for_note(path) {
            live(&self.tab_editor(id).read(cx).input.session.snapshot()) != Status::Plain
        } else {
            self.explorer
                .tasks
                .get(path)
                .is_some_and(|(_, status)| *status != Status::Plain)
                || (self.tasks.shown && self.tasks.is_task(path))
        }
    }

    pub(super) fn request_headers(&mut self, paths: Vec<Arc<Path>>, cx: &mut Context<Self>) {
        let panel = &mut self.explorer;
        let Some(folder) = panel.folder.clone() else {
            return;
        };
        if panel.refreshing || panel.mutating.is_some() || panel.opening.is_some() {
            return;
        }
        let id = panel.scan_id;
        let paths = paths
            .into_iter()
            .filter(|path| {
                Kind::file(path) == Kind::Note
                    && panel.tasks.get(path).is_none_or(|(last, _)| *last != id)
            })
            .collect::<Vec<_>>();
        if paths.is_empty() {
            return;
        }
        for path in &paths {
            panel.tasks.entry(path.clone()).or_default().0 = id;
        }
        let job = cx.background_executor().spawn(async move {
            paths
                .into_iter()
                .map(|path| {
                    let value = saved(&folder, &path);
                    (path, (id, value))
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |app, cx| {
            let results = job.await;
            let _ = app.update(cx, |app, cx| {
                if app.explorer.scan_id != id {
                    return;
                }
                let changed = results
                    .iter()
                    .any(|(path, value)| app.explorer.tasks.get(path) != Some(value));
                app.explorer.tasks.extend(results);
                if changed {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::standalone::tasks::note::TaskNote;
    use std::time::SystemTime;

    fn board(source: &str) -> Option<TaskNote> {
        task_note::parse(
            Path::new("Fallback.md").into(),
            source,
            SystemTime::UNIX_EPOCH,
        )
    }

    fn board_status(source: &str) -> Option<TaskStatus> {
        board(source).map(|task| task.status)
    }

    fn explorer(board: Option<TaskStatus>) -> Status {
        match board {
            None => Status::Plain,
            Some(TaskStatus::Open) => Status::Open,
            Some(TaskStatus::Done) => Status::Done,
            Some(TaskStatus::Cancelled) => Status::Cancelled,
        }
    }

    #[test]
    fn only_canonical_task_frontmatter_is_recognized() {
        for (text, expected) in [
            (
                "\u{feff}---\r\n\"task-status\": 'done' # yes\r\ntype: \"task\"\r\n---\r\n",
                Status::Done,
            ),
            (
                "---\ntype: task\ntask-status: cancelled\n---\n",
                Status::Cancelled,
            ),
            (
                "---\ntype: 'task' # keep\ntask-status: \"done\" # note\n---\n",
                Status::Done,
            ),
            (
                "---\ntype: task\ntask-status: >-\n  done\n---\n",
                Status::Done,
            ),
            (
                "---\ntype: task\ntask-status: obsolete\n---\n",
                Status::Open,
            ),
            ("---\ntype: task\ntask-status: [done]\n---\n", Status::Open),
            ("---\ntype: task\n---\ntask-status: done", Status::Open),
            (
                "---\ntype: task\ntask-status: cancelled\n...\n",
                Status::Plain,
            ),
            (
                "---\ntype: task\ntask-status: done\nbroken: [\n---\n",
                Status::Open,
            ),
            ("---\ntype: \"task\"\nbroken: [\n---\n", Status::Open),
            ("---\ntype: 'task' # keep\nbroken: [\n---\n", Status::Open),
            (
                "---\nparent:\n  type: task\nbroken: [\n---\n",
                Status::Plain,
            ),
            ("---\ntype: task\nbroken: [\n", Status::Plain),
            ("---\ntype: [task]\n---", Status::Plain),
            ("type: task", Status::Plain),
        ] {
            assert_eq!(status(text), expected, "{text:?}");
        }
    }

    #[test]
    fn explorer_identity_and_status_match_the_board_parser() {
        for source in [
            "---\ntype: task\n---\nBody\n",
            "---\ntype: 'task' # keep\ntask-status: \"done\" # note\n---\nBody\n",
            "---\ntype: task\ntask-status: done\n...\n",
            "---\ntype: task\ntask-status: done\nbroken: [\n---\n",
            "---\ntype: \"task\"\nbroken: [\n---\n",
            "---\ntype: task\ntask-status: >-\n  done\n---\nBody\n",
            "---\ntype: Task\n---\nBody\n",
        ] {
            assert_eq!(status(source), explorer(board_status(source)), "{source:?}");
        }
        let broken = "---\ntype: task\ntask-status: done\nbroken: [\n---\n";
        assert_eq!(status(broken), Status::Open);
        assert_eq!(board_status(broken), Some(TaskStatus::Open));
        assert!(!board(broken).unwrap().issues.is_empty());
        let ellipsis = "---\ntype: task\ntask-status: done\n...\n";
        assert_eq!(status(ellipsis), Status::Plain);
        assert!(board(ellipsis).is_none());
        assert_eq!(board_status(ellipsis), None);
    }

    fn check_sources(source: &str, expected: Status) {
        use obim_native_editor::Session;

        let dir = tempfile::tempdir().unwrap();
        let path = Path::new("Task.md");
        std::fs::write(dir.path().join(path), source).unwrap();
        let folder = Folder::open(dir.path()).unwrap();
        let index = folder.scan_tasks(&Default::default()).unwrap();
        assert_eq!(
            explorer(index.notes.first().map(|note| note.status)),
            expected
        );
        assert_eq!(status(source), expected, "index or content");
        assert_eq!(saved(&folder, path), expected, "disk");
        let draft = Session::new("task".into(), source).snapshot();
        assert_eq!(live(&draft), expected, "draft");
    }

    #[test]
    fn task_status_probe_accepts_partial_markers_and_rejects_prose_early() {
        let start = "\u{feff}---\r\n".as_bytes();
        for end in 1..=start.len() {
            assert!(task_note::possible_header(&start[..end]));
        }
        for start in ["- ordinary list", "----", "---title", "\u{feff}prose"] {
            assert!(!task_note::possible_header(start.as_bytes()));
        }
    }

    #[test]
    fn task_status_reads_complete_headers_across_buffer_boundaries() {
        let start = "\u{feff}--- \r\ntype: task\r\n# ";
        let padding = "x".repeat(16 * 1024 - start.len() - 1);
        let source = format!("{start}{padding}🌗\r\ntask-status: done\r\n--- \t");
        check_sources(&source, Status::Done);
        check_sources(&format!("\u{feff}{source}"), Status::Done);
        check_sources(&format!("{source}\r\nBody"), Status::Done);
        check_sources(&format!("{source}extra\n"), Status::Plain);

        // A prefix ending in "---" is not necessarily a complete closing line.
        let start = "---\ntype: task\ntask-status: done\n# ";
        let padding = "x".repeat(16 * 1024 - start.len() - 4);
        let prefix = format!("{start}{padding}\n---");
        assert_eq!(prefix.len(), 16 * 1024);
        check_sources(&format!("{prefix}-\n"), Status::Plain);
        check_sources(&format!("{prefix}\nBody"), Status::Done);
    }

    #[test]
    fn task_status_matches_the_board_at_the_whole_note_limit() {
        let mut source = String::from("---\ntype: task\ntask-status: done\n---\n");
        source.push_str(&"x".repeat(2 * 1024 * 1024 - source.len()));
        check_sources(&source, Status::Done);
        source.push('x');
        check_sources(&source, Status::Plain);

        let start = "---\ntype: task\n# ";
        let end = "\ntask-status: cancelled\n---";
        let padding = "x".repeat(2 * 1024 * 1024 - start.len() - end.len());
        check_sources(&format!("{start}{padding}{end}"), Status::Cancelled);
    }
}
