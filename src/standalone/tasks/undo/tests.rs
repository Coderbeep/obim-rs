//! Exercise guarded Undo with neither Board nor Calendar mounted.
use crate::standalone::{
    AppView, Document,
    explorer::{Folder, Store},
    menus,
    tasks::note::{self, Change, Status},
};
use gpui::{TestAppContext, TestDispatcher, WindowHandle, px, size};
use obim_native_editor::Edit;
use std::{fs, path::Path, sync::Arc, time::SystemTime};

const OPEN: &str = "---\ntype: task\ntask-status: open\ntask-title: Review\n---\nBody\n";

fn with_completed_task(test: impl FnOnce(&mut TestAppContext, WindowHandle<AppView>, &Path)) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    fs::create_dir(&root).unwrap();
    let path = root.join("Task.md");
    fs::write(&path, OPEN).unwrap();
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(73),
        None,
        Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    cx.update(menus::install);
    let window = cx.open_window(size(px(1080.), px(720.)), |w, cx| {
        AppView::new(Document::blank(), w, cx)
    });
    window
        .update(&mut cx, |app, w, cx| {
            app.explorer.store = Store::at(&dir.path().join("prefs"));
            app.choose_folder(root, w, cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(&mut cx, |app, w, cx| {
            let task = note::parse(Path::new("Task.md").into(), OPEN, SystemTime::now()).unwrap();
            app.change_task(Arc::new(task), Change::Status(Status::Done), w, cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(&mut cx, |app, _, cx| {
            assert!(app.current_task_undo(cx).is_some());
            assert!(!app.tasks.shown && !app.calendar_visible());
        })
        .unwrap();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("task-status: done")
    );
    test(&mut cx, window, &path);
    cx.quit();
}

#[test]
fn only_single_field_changes_offer_an_exact_non_chaining_inverse() {
    let before = note::parse(Path::new("Task.md").into(), OPEN, SystemTime::now()).unwrap();
    let today = note::date("2026-12-28").unwrap();
    let mut fields = before.fields.clone();
    fields.blocked_by = Some("Review β".into());
    let mut dated = before.fields.clone();
    dated.due = Some(today);
    for change in [
        Change::Fields(fields.clone()),
        Change::Fields(dated),
        Change::Due(Some(today)),
        Change::Status(Status::Done),
        Change::Move(note::Stage::Done),
    ] {
        let written = change.apply(&before, OPEN, today).unwrap();
        let saved = super::Saved::capture(&before, &change, OPEN, &written).unwrap();
        let inverse = Change::Undo(saved.inverse);
        let restored = inverse.apply(&saved.after, &written, today).unwrap();
        assert_eq!(restored, OPEN);
        assert!(super::Saved::capture(&saved.after, &inverse, &written, &restored).is_none());
        assert!(
            inverse
                .apply(&saved.after, &format!("{written}x"), today)
                .is_err()
        );
    }
    fields.project = "Other".into();
    let change = Change::Fields(fields);
    let written = change.apply(&before, OPEN, today).unwrap();
    assert!(super::Saved::capture(&before, &change, OPEN, &written).is_none());
}

#[test]
fn editor_reports_a_closed_task_undo_blocked_by_external_changes() {
    with_completed_task(|cx, window, path| {
        let changed = format!("{}Updated elsewhere\n", fs::read_to_string(path).unwrap());
        fs::write(path, &changed).unwrap();
        window
            .update(cx, |app, w, cx| assert!(app.undo_task_action(None, w, cx)))
            .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.pending_prompt().unwrap().0, "Undo failed");
        cx.simulate_prompt_answer("OK");
        assert_eq!(fs::read_to_string(path).unwrap(), changed);
        window
            .update(cx, |app, _, _| {
                assert!(!app.busy && app.tasks.undo.is_empty());
                assert!(app.tasks.error.is_none());
            })
            .unwrap();
    });
}

#[test]
fn editor_reports_a_blocked_undo_without_replacing_a_later_draft() {
    with_completed_task(|cx, window, path| {
        let saved = fs::read_to_string(path).unwrap();
        window
            .update(cx, |app, w, cx| {
                app.request_note(Arc::from(Path::new("Task.md")), true, w, cx)
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |app, w, cx| {
                assert_eq!(app.file.name(), "Task.md");
                app.editor.update(cx, |editor, cx| {
                    let before = editor.input.session.snapshot();
                    let at = before.len_bytes();
                    editor
                        .apply_host_edit(before.revision, Edit::new(at..at, "Draft"), cx)
                        .unwrap();
                });
                assert!(app.undo_task_action(None, w, cx));
                assert_eq!(app.editor.read(cx).input.text(), format!("{saved}Draft"));
                assert!(app.changed(cx));
            })
            .unwrap();
        assert_eq!(cx.pending_prompt().unwrap().0, "Undo failed");
        cx.simulate_prompt_answer("OK");
        assert_eq!(fs::read_to_string(path).unwrap(), saved);
    });
}

#[test]
fn old_undo_error_cannot_prompt_or_unlock_a_new_workspace() {
    with_completed_task(|cx, window, path| {
        let other = tempfile::tempdir().unwrap();
        let other_task = other.path().join("Task.md");
        let done = fs::read_to_string(path).unwrap();
        fs::write(&other_task, &done).unwrap();
        fs::write(path, "Replaced").unwrap();
        window
            .update(cx, |app, w, cx| {
                assert!(app.undo_task_action(None, w, cx));
                assert!(app.busy);
                // Install another generation before the worker can publish.
                app.explorer.folder = Some(Arc::new(Folder::open(other.path()).unwrap()));
                app.tasks_for_folder(false, w, cx);
                app.tasks.error = Some("New workspace warning".into());
                app.busy = true;
            })
            .unwrap();
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt());
        window
            .update(cx, |app, _, _| {
                assert!(app.busy);
                assert_eq!(app.tasks.error.as_deref(), Some("New workspace warning"));
                app.busy = false;
            })
            .unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "Replaced");
        assert_eq!(fs::read_to_string(other_task).unwrap(), done);
    });
}
