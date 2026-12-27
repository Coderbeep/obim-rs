//! Exercise the task board and the ordinary editor in the same window.
use super::*;

mod dependencies;
mod inline;

const START: &str =
    "---\ntype: task\ntask-title: Check optics\ntask-stage: doing\n---\n\n- [ ] Align mirror\n";

#[test]
fn task_status_in_details_updates_the_closing_date_in_one_undo_step() {
    use crate::standalone::tasks::note;
    let dir = tempfile::tempdir().unwrap();
    let src =
        "---\ntype: task\ntask-status: done\ntask-closed: 2026-11-09\ntask-stage: doing\n---\nBody";
    let path = put(dir.path(), "A.md", src);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    let edit = |h: &mut Host, keys: &str| {
        h.update(|app, w, cx| app.edit_property(Some("task-status"), w, cx));
        h.draw();
        h.keys(keys);
    };
    edit(&mut h, "o p e n enter");
    assert!(!h.text().contains("task-closed"));
    assert_eq!(fs::read_to_string(&path).unwrap(), src);
    h.keys("cmd-z");
    assert_eq!(h.text(), src);
    edit(&mut h, "o p e n enter cmd-s");
    let task = || {
        let saved = fs::read_to_string(&path).unwrap();
        let note = note::parse(
            Path::new("A.md").into(),
            &saved,
            std::time::SystemTime::UNIX_EPOCH,
        )
        .unwrap();
        assert!(note.issues.is_empty());
        assert_eq!(note.fields.stage, note::Stage::Doing);
        assert!(saved.ends_with("---\nBody"));
        note
    };
    assert_eq!(task().status, note::Status::Open);
    assert_eq!(task().closed, None);
    edit(&mut h, "c a n c e l l e d enter cmd-s");
    assert_eq!(task().status, note::Status::Cancelled);
    assert_eq!(task().closed, Some(note::today()));
}

#[test]
fn details_rejects_bad_task_status_and_protects_authored_closing_date_comments() {
    let dir = tempfile::tempdir().unwrap();
    let original =
        "---\ntype: task\ntask-status: done\ntask-closed: 2026-11-09 # reviewed\n---\nBody";
    let path = put(dir.path(), "A.md", original);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    for keys in ["w a i t i n g enter", "o p e n enter"] {
        h.update(|app, w, cx| app.edit_property(Some("task-status"), w, cx));
        h.draw();
        h.keys(keys);
        assert_eq!(h.text(), original);
        h.keys("escape cmd-s");
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
}

#[test]
fn task_open_adds_a_tab_and_preserves_dirty_drafts_without_a_save_prompt() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let original = put(dir, "Draft.md", "body");
    put(dir, "Subfolder/A.md", START);
    let mut host = Host::new();
    host.choose(dir);
    host.open("Draft.md");
    host.keys("x");
    host.keys("cmd-alt-t");
    host.keys("home enter");
    assert!(!host.cx.has_pending_prompt());
    assert_eq!(host.text(), START);
    assert_eq!(fs::read_to_string(&original).unwrap(), "body");
    host.update(|app, w, cx| {
        assert!(!app.tasks.shown && !app.tasks.floating());
        assert_eq!(app.tabs.order().count(), 2);
        assert!(app.editor.read(cx).has_focus(w));
    });
    host.keys("cmd-w");
    assert_eq!(host.text(), "xbody");
    host.open("Subfolder/A.md");
    host.answer("Cancel");
    assert_eq!(host.text(), "xbody");
    host.open("Subfolder/A.md");
    host.answer("Save");
    assert_eq!(fs::read_to_string(original).unwrap(), "xbody");
    assert_eq!(host.text(), START);
}

#[test]
fn task_window_saves_its_own_edits_and_retires_only_a_temporary_view() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let original = put(dir, "Draft.md", "body");
    let task = put(dir, "Subfolder/A.md", START);
    let mut host = Host::new();
    host.choose(dir);
    host.open("Draft.md");
    host.keys("x");
    host.update(|app, w, cx| app.configure_task_behavior(true, 7, w, cx));
    host.keys("cmd-alt-t");
    host.keys("home enter");
    host.update(|app, w, cx| {
        assert!(app.tasks.floating() && app.tasks.board_visible());
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.tasks.hide_days(), 7);
    });
    host.keys("cmd-end z");
    host.keys("cmd-f");
    assert!(host.update(|app, w, cx| app.editor.read(cx).find_has_focus(w, cx)));
    host.keys("escape");
    assert!(host.update(|app, _, _| app.tasks.floating()));
    host.keys("escape");
    assert_eq!(fs::read_to_string(&task).unwrap(), format!("{START}z"));
    assert_eq!(fs::read_to_string(&original).unwrap(), "body");
    assert_eq!(host.text(), "xbody");
    host.update(|app, _, _| {
        assert!(app.tasks.shown && !app.tasks.floating());
        assert_eq!(app.tabs.order().count(), 1);
    });
    host.keys("home enter");
    host.update(|app, w, cx| app.finish_task_window(true, w, cx));
    host.draw();
    host.update(|app, _, _| assert!(!app.tasks.board_visible()));
    host.keys("cmd-end y");
    host.keys("cmd-alt-t");
    host.keys("home enter");
    assert_eq!(host.text(), format!("{START}zy"));
    host.keys("cmd-w");
    host.update(|app, _, _| {
        assert!(app.tasks.shown && !app.tasks.floating());
        assert_eq!(app.tabs.order().count(), 2);
    });
    assert_eq!(fs::read_to_string(task).unwrap(), format!("{START}zy"));
    assert_eq!(fs::read_to_string(original).unwrap(), "body");
}

#[test]
fn a_task_window_stays_open_if_the_note_changed_on_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let task = put(tmp.path(), "A.md", START);
    let mut h = Host::new();
    h.choose(tmp.path());
    h.update(|app, w, cx| app.configure_task_behavior(true, 0, w, cx));
    h.keys("cmd-alt-t");
    h.keys("home enter");
    h.keys("cmd-end x");
    fs::write(&task, "new disk content").unwrap();
    h.keys("cmd-w");
    h.answer("OK");
    assert_eq!(h.text(), format!("{START}x"));
    assert!(h.update(|app, _, cx| app.tasks.floating() && app.changed(cx)));
    assert_eq!(fs::read_to_string(task).unwrap(), "new disk content");
}

#[test]
fn clean_active_note_saves_then_undo_restores_exact_text_and_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let note = put(tmp.path(), "A.md", START);
    let mut host = Host::new();
    host.choose(tmp.path());
    host.open("A.md");
    let at = START.find("mirror").unwrap();
    host.update(|app, _, cx| {
        app.editor
            .update(cx, |editor, cx| editor.go_to_offset(at, cx))
    });
    host.draw();
    host.keys("cmd-alt-t");
    host.keys("home cmd-enter");
    let saved = fs::read_to_string(&note).unwrap();
    assert!(saved.contains("task-status: done\n"));
    assert_eq!(host.text(), saved);
    host.update(|app, _, cx| {
        assert!(!app.changed(cx));
        assert_eq!(
            app.editor.read(cx).input.range().start,
            saved.find("mirror").unwrap()
        );
    });
    host.keys("escape");
    host.keys("cmd-z");
    assert_eq!(host.text(), START);
    host.update(|app, _, cx| {
        assert!(app.changed(cx));
        assert_eq!(app.editor.read(cx).input.range().start, at);
    });
    assert_eq!(fs::read_to_string(&note).unwrap(), saved);
}

#[test]
fn dirty_active_task_changes_are_undoable_without_publishing_other_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let note = put(tmp.path(), "A.md", START);
    let mut host = Host::new();
    host.choose(tmp.path());
    host.open("A.md");
    host.keys("cmd-end z");
    let draft = host.text();
    assert!(draft.ends_with('z'));
    host.keys("cmd-alt-t");
    host.keys("home cmd-enter");
    let changed = host.text();
    assert!(changed.contains("task-status: done"));
    assert!(changed.ends_with('z'));
    assert_eq!(fs::read_to_string(&note).unwrap(), START);
    host.keys("escape");
    host.keys("cmd-z");
    assert_eq!(host.text(), draft);
    host.keys("cmd-z");
    assert_eq!(host.text(), START);
}

#[test]
fn task_due_picker_browses_without_writing_and_applies_one_undoable_field_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let original = START.replace(
        "task-stage: doing",
        "task-stage: doing\ntask-due: 2024-01-31",
    );
    let path = put(tmp.path(), "A.md", &original);
    let mut host = Host::new();
    host.choose(tmp.path());
    host.keys("cmd-alt-t");
    host.keys("home e");
    host.keys("tab tab alt-down pagedown enter");
    assert!(host.update(|app, _, _| app.tasks.editing()));
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    // Undo must restore Jan 31 so the next month still lands on leap day.
    host.keys("cmd-z alt-down pagedown space");
    host.keys("alt-down right escape");
    assert!(host.update(|app, _, _| app.tasks.editing()));
    host.keys("enter");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original.replace("2024-01-31", "2024-02-29")
    );
}

#[test]
fn closing_undo_restores_only_the_pin_it_removed_and_keeps_newer_layout_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let config = put(
        dir.path(),
        ".todo/taskboard.json",
        r#"{"projects":[],"pinnedTasks":["First.md","A.md","Next.md"],"taskOrder":["Next.md","A.md"]}"#,
    );
    let read = || serde_json::from_slice::<serde_json::Value>(&fs::read(&config).unwrap()).unwrap();
    let original = read();
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-alt-t");
    h.keys("home cmd-enter");
    let mut closed = read();
    assert_eq!(
        closed["pinnedTasks"],
        serde_json::json!(["First.md", "Next.md"])
    );
    closed["other"] = serde_json::json!("kept");
    fs::write(&config, closed.to_string()).unwrap();
    h.keys("u");
    let restored = read();
    assert_eq!(restored["other"], "kept");
    assert_eq!(restored["taskOrder"], original["taskOrder"]);
    assert_eq!(restored["pinnedTasks"], original["pinnedTasks"]);
    assert_eq!(fs::read_to_string(&path).unwrap(), START);
    h.keys("home cmd-enter");
    let mut changed = read();
    changed["pinnedTasks"] = serde_json::json!(["Another.md"]);
    fs::write(&config, changed.to_string()).unwrap();
    h.keys("u");
    assert_eq!(read(), changed);
    assert_eq!(fs::read_to_string(path).unwrap(), START);
}

#[test]
fn board_date_and_blocker_undo_restore_exact_yaml_from_calendar_or_board() {
    let dir = tempfile::tempdir().unwrap();
    let original = START
        .replace(
            "type: task",
            "type: task\ntask-due: '2024-01-31'\ntask-blocked-by: 'API β'\ncustom: {team: lab} # retain",
        )
        .replace('\n', "\r\n");
    let path = put(dir.path(), "A.md", &original);
    let config = r#"{"pinnedTasks":["A.md"],"taskOrder":["A.md"],"other":"retain"}"#;
    let layout = put(dir.path(), ".todo/taskboard.json", config);
    let saved = || fs::read_to_string(&path).unwrap();
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-alt-t");
    h.keys("home d pagedown enter");
    assert!(saved().contains("task-due: 2024-02-29"));
    h.keys("c");
    h.keys("u");
    assert_eq!(saved(), original);
    h.keys("escape");
    h.keys("home d backspace");
    assert!(!saved().contains("task-due"));
    h.keys("u");
    assert_eq!(saved(), original);
    h.keys("home f2 tab tab tab tab cmd-a backspace enter");
    assert!(!saved().contains("task-blocked-by"));
    h.keys("u");
    assert_eq!(saved(), original);
    h.keys("home f2 tab tab tab tab cmd-a p r enter");
    assert!(saved().contains("task-blocked-by: \"pr\""));
    let external = format!("{}Updated by peer\r\n", saved());
    fs::write(&path, &external).unwrap();
    h.keys("u");
    assert_eq!(saved(), external);
    assert_eq!(fs::read_to_string(layout).unwrap(), config);
}

#[test]
fn task_due_picker_preserves_invalid_input_and_does_not_create_until_submit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut host = Host::new();
    host.choose(tmp.path());
    host.keys("ctrl-cmd-t");
    host.keys("t e s t tab tab cmd-a 2 0 2 5 - 0 2 - 2 9");
    host.keys("alt-down right escape enter");
    assert!(host.update(|app, _, _| app.tasks.editing()));
    assert!(!tmp.path().join("Tasks").exists());
    host.keys("cmd-a 2 0 2 5 - 1 2 - 3 1 alt-down right enter");
    assert!(host.update(|app, _, _| app.tasks.editing()));
    assert!(!tmp.path().join("Tasks").exists());
    host.keys("alt-down down shift-tab enter");
    host.keys("t a g enter escape cmd-enter");
    let created = fs::read_to_string(tmp.path().join("Tasks/test.md")).unwrap();
    assert!(created.contains("task-due: 2026-01-01"), "{created}");
    assert!(created.contains(r#"tags: ["tag"]"#), "{created}");
}

#[test]
fn task_form_uses_its_own_undo_and_rejects_an_external_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let note = put(tmp.path(), "A.md", START);
    let mut host = Host::new();
    host.choose(tmp.path());
    host.keys("cmd-alt-t");
    host.keys("home e");
    host.keys("a b c cmd-z");
    host.keys("cmd-a x");
    assert_eq!(host.text(), "");
    fs::write(&note, START.replace("optics", "alignment")).unwrap();
    host.keys("enter");
    assert!(host.update(|app, _, _| app.tasks.editing()));
    assert_eq!(
        fs::read_to_string(&note).unwrap(),
        START.replace("optics", "alignment")
    );
    host.keys("escape");
    host.keys("home e");
    host.keys("cmd-a x y z enter");
    assert!(
        fs::read_to_string(&note)
            .unwrap()
            .contains("task-title: \"xyz\"")
    );
    assert!(!tmp.path().join("xyz.md").exists());
    assert_eq!(host.text(), "");
}

#[test]
fn task_commands_do_not_change_the_hidden_editor_or_leave_cancelled_files() {
    let tmp = tempfile::tempdir().unwrap();
    put(
        tmp.path(),
        ".todo/taskboard.json",
        r#"{"projects":[{"name":"home","colorId":"blue"}]}"#,
    );
    let mut host = Host::new();
    host.keys("d r a f t");
    host.choose(tmp.path());
    host.keys("ctrl-cmd-t");
    host.keys("a b c");
    host.keys("escape");
    assert!(!tmp.path().join("Tasks").exists());
    host.update(|app, _, _| assert!(!app.tasks.shown && !app.tasks.editing()));
    host.keys("cmd-alt-t");
    host.keys("cmd-b cmd-z cmd-a cmd-shift-9");
    assert_eq!(host.text(), "draft");
    // Choose a project, then use the optional Notes field.
    host.keys("ctrl-cmd-t");
    host.keys("t e s t tab tab tab tab space");
    host.keys("h o m e enter");
    host.keys("tab enter tab n o t e enter");
    let path = tmp.path().join("Tasks/test.md");
    let created = fs::read_to_string(&path).unwrap();
    assert!(created.contains("task-project: \"home\""));
    assert!(created.ends_with("---\n\nnote"));
    assert_eq!(host.text(), "draft");
    host.keys("home cmd-enter");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("task-status: done")
    );
    host.keys("cmd-enter");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("task-status: open")
    );
    host.keys("escape");
    host.keys("cmd-z");
    assert_eq!(host.text(), "");
}

#[test]
fn task_board_does_not_mutate_a_stale_or_read_only_open_note() {
    let tmp = tempfile::tempdir().unwrap();
    let path = put(tmp.path(), "A.md", START);
    let mut host = Host::new();
    host.choose(tmp.path());
    host.open("A.md");
    host.keys("ctrl-cmd-r");
    host.keys("cmd-alt-t");
    host.keys("home cmd-enter");
    assert_eq!(host.text(), START);
    assert_eq!(fs::read_to_string(&path).unwrap(), START);
    host.keys("escape");
    host.keys("ctrl-cmd-r");
    host.keys("cmd-alt-t");
    fs::write(&path, "replaced").unwrap();
    host.keys("home cmd-enter");
    assert_eq!(host.text(), START);
    assert_eq!(fs::read_to_string(&path).unwrap(), "replaced");
}

#[test]
fn keyboard_can_reach_unmeasured_rows_and_search_across_a_large_project() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for index in 0..1_000 {
        put(
            dir,
            &format!("Tasks/Observation {index:04}.md"),
            &format!("---\ntype: task\n---\n- [ ] Frame {index:04}\n"),
        );
    }
    let mut host = Host::new();
    host.choose(dir);
    host.keys("cmd-alt-t");
    host.keys("end enter");
    assert_eq!(
        host.current().unwrap(),
        Path::new("Tasks/Observation 0999.md")
    );
    host.keys("cmd-alt-t");
    host.keys("home enter");
    assert_eq!(
        host.current().unwrap(),
        Path::new("Tasks/Observation 0000.md")
    );
    host.keys("cmd-alt-t");
    host.keys("cmd-f");
    host.keys("f r a m e space 0 5 0 2 enter enter");
    assert_eq!(
        host.current().unwrap(),
        Path::new("Tasks/Observation 0502.md")
    );
}

#[test]
fn first_new_task_continues_after_choosing_a_folder_and_cancel_is_clean() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::new();
    host.keys("d r a f t");
    host.keys("ctrl-cmd-t");
    host.cx.simulate_path_prompt_response(|_| None);
    host.draw();
    host.update(|app, w, cx| {
        assert!(!app.tasks.shown && !app.tasks.editing());
        assert!(app.editor.read(cx).has_focus(w));
    });
    assert_eq!(host.text(), "draft");
    host.keys("ctrl-cmd-t");
    host.cx
        .simulate_path_prompt_response(|_| Some(vec![dir.path().to_owned()]));
    host.draw();
    assert!(host.update(|app, _, _| app.tasks.editing() && !app.tasks.shown));
    host.keys("a b c enter");
    host.update(|app, w, cx| {
        assert!(!app.tasks.shown && !app.tasks.editing());
        assert!(app.editor.read(cx).has_focus(w));
    });
    assert_eq!(host.text(), "draft");
    assert!(dir.path().join("Tasks/abc.md").is_file());
    assert!(!dir.path().join(".todo").exists());
}

#[test]
fn cancelling_a_jump_never_reuses_it_when_opening_the_file_later() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", START);
    put(dir.path(), "Draft.md", "");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("Draft.md");
    host.keys("d r a f t");
    host.update(|app, w, cx| {
        let target = crate::standalone::tasks::note::checklist(START).remove(0);
        app.request_note_at(Path::new("A.md").into(), true, Some(target), w, cx);
    });
    host.draw();
    host.answer("Cancel");
    host.open("A.md");
    host.answer("Discard");
    // A normal open starts immediately after the hidden metadata, not on the checklist.
    let first_body_line = START.find("---\n\n").unwrap() + 4;
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.range().start, first_body_line));
}

#[test]
fn trash_confirmation_allows_cancel_and_blocks_a_dirty_current_note() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-alt-t");
    host.keys("home shift-f10 up enter");
    host.answer("Cancel");
    assert_eq!(fs::read_to_string(&path).unwrap(), START);
    host.keys("enter");
    host.keys("cmd-end x");
    assert!(host.update(|app, _, cx| app.changed(cx)));
    host.keys("cmd-alt-t");
    host.keys("home shift-f10 up enter");
    assert!(!host.cx.has_pending_prompt());
    assert_eq!(fs::read_to_string(&path).unwrap(), START);
}

#[test]
fn repair_action_only_publishes_a_complete_valid_result() {
    let dir = tempfile::tempdir().unwrap();
    let source = START.replace("task-stage: doing", "task-stage: [doing]");
    let path = put(dir.path(), "A.md", &source);
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-alt-t");
    host.keys("home shift-f10 down enter");
    assert_eq!(fs::read_to_string(&path).unwrap(), START);
}

#[test]
fn dirty_completion_only_removes_the_pin_if_the_saved_note_is_still_done() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let config = put(
        dir.path(),
        ".todo/taskboard.json",
        r#"{"projects":[],"pinnedTasks":["A.md"]}"#,
    );
    let pinned = || {
        serde_json::from_slice::<serde_json::Value>(&fs::read(&config).unwrap()).unwrap()["pinnedTasks"].clone()
    };
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    for undo in [true, false] {
        host.keys("cmd-end x");
        host.keys("cmd-alt-t");
        host.keys("home cmd-enter");
        assert_eq!(pinned(), serde_json::json!(["A.md"]));
        host.keys("escape");
        if undo {
            host.keys("cmd-z");
        }
        host.keys("cmd-s");
        assert_eq!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("task-status: done"),
            !undo
        );
        assert_eq!(
            pinned(),
            if undo {
                serde_json::json!(["A.md"])
            } else {
                serde_json::json!([])
            }
        );
    }
}

#[test]
fn date_range_and_saved_filters_survive_reopening_only_their_own_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    let store = super::super::Store::at(&dir.path().join("state"));
    put(
        &root,
        "A.md",
        "---\ntype: task\ntask-due: 2026-01-03\n---\n",
    );
    put(
        &root,
        "B.md",
        "---\ntype: task\ntask-due: 2026-01-09\n---\n",
    );
    let open = |folder: &Path| {
        let mut host = Host::new();
        host.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
        host.choose(folder);
        host.keys("cmd-alt-t");
        host
    };
    let mut host = open(&root);
    host.keys("f down down down down down down enter");
    assert!(host.update(|app, _, _| app.tasks.editing()));
    host.keys("2 0 2 6 - 0 1 - 0 7 tab 2 0 2 6 - 0 1 - 0 3 enter");
    assert!(host.update(|app, _, _| app.tasks.editing()));
    host.keys("cmd-a 2 0 2 6 - 0 1 - 0 9 enter");
    assert!(!host.update(|app, _, _| app.tasks.editing()));
    host.keys("f up enter");
    host.keys("w e e k enter");
    let prefs = host.update(|app, _, _| app.explorer.task_preferences());
    assert_eq!(prefs.saved.len(), 1);
    assert_eq!(prefs.saved[0].name, "week");
    host.keys("f enter");
    host.keys("home enter");
    assert_eq!(host.current().unwrap(), Path::new("A.md"));
    drop(host);
    let mut reopened = open(&root);
    reopened.keys("f up right enter");
    reopened.keys("home enter");
    assert_eq!(reopened.current().unwrap(), Path::new("B.md"));
    assert!(!root.join(".todo").exists());
    let mut second = open(&other);
    assert!(second.update(|app, _, _| app.explorer.task_preferences().saved.is_empty()));
}

#[test]
fn former_view_keys_stay_in_the_project_and_cancelled_notes_reopen_in_details() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", START);
    put(
        dir.path(),
        "B.md",
        "---\ntype: task\ntask-project: Observations\n---\n",
    );
    let cancelled = put(
        dir.path(),
        "C.md",
        "---\ntype: task\ntask-status: cancelled\ntask-stage: review\ntask-closed: 2025-01-02\n---\n",
    );
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-alt-t");
    host.keys("] home enter");
    assert_eq!(host.current().unwrap(), Path::new("B.md"));
    host.keys("cmd-alt-t a end enter");
    assert_eq!(host.current().unwrap(), Path::new("B.md"));
    host.open("C.md");
    host.update(|app, w, cx| app.edit_property(Some("task-status"), w, cx));
    host.draw();
    host.keys("o p e n enter cmd-s");
    let text = fs::read_to_string(&cancelled).unwrap();
    use crate::standalone::tasks::note;
    let task = note::parse(
        Path::new("C.md").into(),
        &text,
        std::time::SystemTime::UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(task.status, note::Status::Open, "{text}");
    assert_eq!(task.fields.stage, note::Stage::Review);
    assert_eq!(task.closed, None);
    assert!(!text.contains("task-closed:"));
}

#[test]
fn card_menus_cover_stage_project_and_lifecycle_on_the_original_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let config = put(
        dir.path(),
        ".todo/taskboard.json",
        r#"{"projects":[{"name":"Inbox","colorId":"teal"},{"name":"Reading","colorId":"amber"}],"pinnedTasks":["A.md"]}"#,
    );
    let text = || fs::read_to_string(&path).unwrap();
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-alt-t");
    host.keys("home shift-f10");
    assert!(host.update(|app, _, _| app.tasks.menu_row("Unpin task").is_some()));
    host.keys("end up right end enter");
    assert!(text().contains("task-status: done"));
    assert!(text().contains("task-closed:"));
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    assert_eq!(json["pinnedTasks"], serde_json::json!([]));
    // Disabled Pin is skipped for closed tasks.
    host.keys("home shift-f10 down enter");
    assert!(text().contains("task-status: open"));
    assert!(!text().contains("task-closed:"));
    host.keys("home shift-f10 end up enter down down enter");
    assert!(text().contains("task-stage: review"));
    host.keys("home shift-f10 end up up right down enter");
    assert!(text().contains("task-project: \"Reading\""));
    assert!(text().contains("task-stage: review"));
    host.keys("home shift-f10 down down down enter");
    assert!(text().contains("task-status: cancelled"));
    host.keys("a home shift-f10");
    host.update(|app, _, _| assert!(!app.tasks.popup_open() && app.tasks.cursor.is_none()));
    host.keys("u");
    assert!(text().contains("task-status: open"));
    assert!(text().ends_with("- [ ] Align mirror\n"));
}

#[test]
fn context_menus_keep_shortcuts_and_nested_dismissal_local() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-alt-t");
    host.keys("home shift-f10 end up right");
    assert!(host.update(|app, _, _| app.tasks.menu_row("Review").is_some()));
    host.keys("cmd-n cmd-alt-t ctrl-cmd-t cmd-enter cmd-f p");
    host.update(|app, w, _| {
        assert!(app.tasks.popup_open() && app.tasks.shown && !app.tasks.editing());
        assert!(app.explorer.name_field().is_none());
        assert!(app.tasks.focus.is_focused(w));
    });
    host.keys("escape");
    assert!(host.update(|app, _, _| app.tasks.popup_open()));
    host.keys("escape");
    assert!(!host.update(|app, _, _| app.tasks.popup_open()));
    host.keys("shift-f10 down down down down enter");
    assert!(host.update(|app, _, _| app.tasks.editing()));
    host.keys("cmd-a shift-f10");
    assert!(host.update(|app, _, cx| app.tasks.field_menu_open(cx)));
    host.keys("ctrl-cmd-t cmd-enter escape");
    assert!(host.update(|app, _, cx| app.tasks.editing() && !app.tasks.field_menu_open(cx)));
    host.keys("escape");
    assert_eq!(fs::read_to_string(&path).unwrap(), START);
    assert!(!dir.path().join(".todo").exists());
    assert_eq!(host.text(), "");
}

#[test]
fn saved_filter_commands_can_open_a_third_level_and_remove_just_one_filter() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    put(&vault, "A.md", START);
    let store = super::super::Store::at(&dir.path().join("state"));
    let mut host = Host::new();
    host.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    host.choose(&vault);
    host.keys("cmd-alt-t");
    host.keys("f down down enter");
    host.keys("f end enter");
    host.keys("a enter");
    host.keys("f end up enter");
    host.keys("b enter");
    assert_eq!(
        host.update(|app, _, _| app.explorer.task_preferences().saved.len()),
        2
    );
    host.keys("f end right end right down enter");
    let prefs = host.update(|app, _, _| app.explorer.task_preferences());
    assert_eq!(prefs.saved.len(), 1);
    assert_eq!(prefs.saved[0].name, "a");
}

#[test]
fn menu_moves_prepend_to_the_destination_without_reordering_missing_and_cancelled_slots() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", START);
    put(dir.path(), "B.md", &START.replace("doing", "review"));
    put(
        dir.path(),
        "C.md",
        &START.replace(
            "task-stage: doing",
            "task-stage: review\ntask-project: Research",
        ),
    );
    put(
        dir.path(),
        "D.md",
        &START.replace("task-stage: doing", "task-status: cancelled"),
    );
    let config = put(
        dir.path(),
        ".todo/taskboard.json",
        r#"{
        "projects":[{"name":"Inbox","colorId":"teal"},{"name":"Research","colorId":"indigo"}],
        "taskOrder":["C.md","Missing.md","B.md","D.md","A.md"]
    }"#,
    );
    let order = || {
        serde_json::from_slice::<serde_json::Value>(&fs::read(&config).unwrap()).unwrap()["taskOrder"].clone()
    };
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-alt-t");
    host.keys("home shift-f10 end up right down down enter");
    assert_eq!(
        order(),
        serde_json::json!(["C.md", "Missing.md", "A.md", "D.md", "B.md"])
    );
    host.keys("home shift-f10 end up up right down enter");
    assert_eq!(
        order(),
        serde_json::json!(["A.md", "Missing.md", "C.md", "D.md", "B.md"])
    );
}

#[test]
fn a_restored_agenda_session_reveals_its_project_in_an_overflowing_board_toolbar() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let settings = dir.path().join("settings");
    let store = super::super::Store::at(&settings);
    let projects: Vec<_> = (0..20)
        .map(|n| serde_json::json!({"name": format!("Project {n:02}"), "colorId": "amber"}))
        .collect();
    put(
        &root,
        ".todo/taskboard.json",
        &serde_json::json!({"projects": projects}).to_string(),
    );
    put(
        &root,
        "Last.md",
        "---\ntype: task\ntask-project: Project 19\ntask-stage: review\n---\n",
    );
    put(
        &root,
        "First.md",
        "---\ntype: task\ntask-project: Project 00\n---\n",
    );
    let mut setup = Host::restart(&root, &store);
    setup.update(|app, _, _| {
        app.explorer
            .save_task_preferences(&Default::default())
            .unwrap()
    });
    drop(setup);
    let path = fs::read_dir(&settings)
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().starts_with("tasks-"))
        .unwrap()
        .path();
    fs::write(
        &path,
        r#"{"view":"Agenda","project":"Project 19","filters":{"search":"Last"}}"#,
    )
    .unwrap();

    let mut host = Host::restart(&root, &store);
    host.keys("cmd-alt-t");
    host.draw();
    host.update(|app, _, _| {
        let tab = app.tasks.project_tab_bounds(19);
        assert!(tab.left() > app.tasks.project_menu_button().x);
        assert!(tab.right() < app.tasks.task_sort_button().x);
    });
    host.keys("a home");
    host.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Last.md"))));
    host.keys("]");
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(saved["project"], "Project 00");
    assert_eq!(saved["filters"]["search"], "Last");
    assert!(saved.get("view").is_none());
}

#[test]
fn project_menus_scroll_the_selection_and_anchor_the_child_to_the_visible_row() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", START);
    let projects: Vec<_> = (0..52)
        .map(|n| serde_json::json!({"name": format!("Project {n:02}"), "colorId": "amber"}))
        .collect();
    let config = put(
        dir.path(),
        ".todo/taskboard.json",
        &serde_json::json!({"projects": projects}).to_string(),
    );
    let before = fs::read(&config).unwrap();
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-alt-t");
    host.keys("g");
    host.keys("end");
    let last = host.update(|app, w, _| {
        let row = app.tasks.menu_row("Project 51").unwrap();
        assert!(row.top() > px(0.) && row.bottom() < w.viewport_size().height);
        row
    });
    host.keys("right");
    host.update(|app, w, _| {
        let child = app.tasks.menu_row("Hide Project 51").unwrap();
        assert!(child.left() > last.right() && child.right() < w.viewport_size().width);
        assert!(child.top() <= last.top() && child.top() > px(0.));
        assert!(app.tasks.menu_row("Blush").unwrap().bottom() < w.viewport_size().height);
        assert!(app.tasks.focus.is_focused(w));
    });
    host.keys("left home");
    host.update(|app, _, _| {
        assert!(app.tasks.menu_row("Hide Project 51").is_none());
        assert!(app.tasks.menu_row("New project…").unwrap().top() >= px(8.));
    });
    host.keys("escape");
    assert_eq!(fs::read(config).unwrap(), before);
}

#[test]
fn dirty_completion_follows_a_files_rename_and_quick_open_sees_the_draft() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", START);
    let config = put(
        dir.path(),
        ".todo/taskboard.json",
        r#"{"projects":[],"pinnedTasks":["A.md"],"taskOrder":["A.md"]}"#,
    );
    let layout =
        || serde_json::from_slice::<serde_json::Value>(&fs::read(&config).unwrap()).unwrap();
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("cmd-end n e b u l a");
    host.keys("cmd-alt-t");
    host.keys("home cmd-enter");
    assert!(host.text().contains("task-status: done"));
    host.keys("escape ctrl-cmd-e f2");
    host.keys("l e n s enter");
    assert_eq!(host.current().unwrap(), Path::new("lens.md"));
    assert_eq!(
        fs::read_to_string(dir.path().join("lens.md")).unwrap(),
        START
    );
    assert_eq!(layout()["pinnedTasks"], serde_json::json!(["lens.md"]));
    assert_eq!(layout()["taskOrder"], serde_json::json!(["lens.md"]));
    host.keys("cmd-alt-t");
    host.keys("cmd-p n e b u l a");
    host.search_delay();
    assert_eq!(host.matches(), ["lens.md"]);
    host.keys("escape");
    host.update(|app, w, _| assert!(app.tasks.shown && app.tasks.focus.is_focused(w)));
    host.keys("escape cmd-s");
    assert_eq!(layout()["pinnedTasks"], serde_json::json!([]));
    let disk = fs::read_to_string(dir.path().join("lens.md")).unwrap();
    assert!(disk.contains("task-status: done") && disk.contains("nebula"));
    assert_eq!(host.text(), disk);
}

#[test]
fn quick_open_respects_the_task_form_and_board_focus() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Reports/Lens.md", START);
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-alt-t");
    host.keys("n a b c cmd-p");
    host.update(|app, _, _| assert!(app.tasks.editing() && app.explorer.picker.is_none()));
    host.keys("escape cmd-p l e n s");
    host.search_delay();
    assert_eq!(host.matches(), ["Reports/Lens.md"]);
    host.keys("enter");
    assert_eq!(host.current().unwrap(), Path::new("Reports/Lens.md"));
    host.update(|app, w, cx| assert!(!app.tasks.shown && app.editor.read(cx).has_focus(w)));
    assert_eq!(host.text(), START);
    assert!(!dir.path().join("Tasks").exists());
}

#[test]
fn task_board_tracks_files_changes_without_waiting_for_the_watcher() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", START);
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-alt-t");
    host.keys("ctrl-cmd-e home f2");
    host.keys("b enter");
    host.update(|app, _, _| {
        assert!(app.tasks.shown);
        assert!(app.tasks.is_task(Path::new("b.md")));
        assert!(!app.tasks.is_task(Path::new("A.md")));
    });
    host.keys("cmd-p a l i g n");
    host.search_delay();
    assert_eq!(host.matches(), ["b.md"]);
    host.keys("enter");
    host.update(|app, _, _| assert!(!app.tasks.shown));
    assert_eq!(host.current().unwrap(), Path::new("b.md"));
    assert!(!dir.path().join(".todo").exists());
}

#[test]
fn configured_projects_follow_the_folder_even_when_the_board_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let config = put(
        root,
        ".todo/taskboard.json",
        r#"{"projects":[{"name":"Research","colorId":"indigo"}]}"#,
    );
    put(
        root,
        "A.md",
        "---\ntype: task\ntask-project: Inbox\n---\nbody",
    );
    let mut host = Host::new();
    let suggestions = |host: &mut Host| {
        host.update(|app, _, cx| {
            app.explorer
                .property_values("task-project", &app.property_buffers(cx))
        })
    };
    host.choose(root);
    host.open("A.md");
    assert_eq!(suggestions(&mut host), ["Research", "Inbox"]);
    host.keys("cmd-alt-t");
    host.keys("escape");
    host.update(|app, w, cx| app.edit_property(Some("task-project"), w, cx));
    host.draw();
    let form = |host: &mut Host| host.update(|app, _, _| app.property_suggestions());
    assert_eq!(form(&mut host), ["Research", "Inbox"]);
    host.keys("cmd-t");
    fs::write(
        &config,
        r#"{"projects":[{"name":"Hardware","colorId":"amber"}]}"#,
    )
    .unwrap();
    host.keys("cmd-r");
    host.keys("ctrl-shift-tab");
    assert_eq!(form(&mut host), ["Hardware", "Inbox"]);
    fs::write(&config, "broken").unwrap();
    host.update(|app, w, cx| app.refresh_files(w, cx));
    host.draw();
    assert_eq!(form(&mut host), ["Inbox"]);
    host.keys("escape");
    assert_eq!(fs::read_to_string(&config).unwrap(), "broken");

    let other = tempfile::tempdir().unwrap();
    put(other.path(), "B.md", "body");
    host.choose(other.path());
    host.open("B.md");
    assert!(suggestions(&mut host).is_empty());
    assert!(!other.path().join(".todo").exists());
}

#[test]
fn quick_open_hide_done_and_file_icons_follow_long_task_headers_and_drafts() {
    use crate::standalone::tasks::note;
    let dir = tempfile::tempdir().unwrap();
    let source = format!(
        "---\ntype: task\n# {}\ntask-status: done\n---\nnebula",
        "x".repeat(17_000)
    );
    let path = put(dir.path(), "Task A.md", &source);
    put(dir.path(), "Task B.md", &source);
    let mut host = Host::new();
    host.choose(dir.path());
    host.update(|app, _, cx| assert!(app.is_task(Path::new("Task A.md"), cx)));
    host.open("Task A.md");
    host.keys("cmd-alt-t");
    host.update(|app, _, _| assert!(app.tasks.is_task(Path::new("Task A.md"))));
    host.keys("escape cmd-p t a s k");
    host.search_delay();
    assert_eq!(host.matches(), ["Task A.md", "Task B.md"]);
    host.update(|app, w, cx| app.filter_search(None, w, cx));
    host.draw();
    host.search_delay();
    assert!(host.matches().is_empty());
    host.keys("cmd-a n e b u l a");
    host.search_delay();
    assert!(host.matches().is_empty());

    // The dirty draft supersedes the saved completion in title and content hits.
    host.keys("escape");
    host.update(|app, w, cx| app.edit_property(Some("task-status"), w, cx));
    host.draw();
    host.keys("o p e n enter");
    assert_eq!(note::status(&host.text()), Some(note::Status::Open));
    host.update(|app, _, cx| assert!(app.is_task(Path::new("Task A.md"), cx)));
    host.keys("cmd-p t a s k");
    host.search_delay();
    assert_eq!(host.matches(), ["Task A.md"]);
    host.keys("cmd-a n e b u l a");
    host.search_delay();
    assert_eq!(host.matches(), ["Task A.md"]);
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn quick_open_still_searches_note_content_beyond_the_board_size_limit() {
    let dir = tempfile::tempdir().unwrap();
    let source = format!(
        "---\ntype: task\ntask-status: done\n---\n{}\nquasar",
        "x".repeat(2 * 1024 * 1024)
    );
    put(dir.path(), "Large.md", &source);
    let mut host = Host::new();
    host.choose(dir.path());
    host.update(|app, _, cx| assert!(!app.is_task(Path::new("Large.md"), cx)));
    host.keys("cmd-p q u a s a r");
    host.search_delay();
    host.update(|app, w, cx| app.filter_search(None, w, cx));
    host.draw();
    host.search_delay();
    assert_eq!(host.matches(), ["Large.md"]);
}

#[test]
fn reopening_the_same_folder_keeps_the_pending_unpin_until_save() {
    let dir = tempfile::tempdir().unwrap();
    let note = put(dir.path(), "A.md", START);
    let config = put(
        dir.path(),
        ".todo/taskboard.json",
        r#"{"projects":[],"pinnedTasks":["A.md"]}"#,
    );
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-end x cmd-alt-t");
    h.keys("home cmd-enter escape");
    let completed = h.text();
    assert!(completed.contains("task-status: done") && completed.ends_with('x'));
    h.choose(dir.path()); // File > Open Folder, same canonical folder
    assert_eq!(h.text(), completed);
    assert_eq!(fs::read_to_string(&note).unwrap(), START);
    let pins = || {
        serde_json::from_slice::<serde_json::Value>(&fs::read(&config).unwrap()).unwrap()["pinnedTasks"].clone()
    };
    assert_eq!(pins(), serde_json::json!(["A.md"]));
    h.keys("escape cmd-s");
    assert_eq!(fs::read_to_string(note).unwrap(), completed);
    assert_eq!(pins(), serde_json::json!([]));
}

#[test]
fn cancelling_a_refused_task_edit_preserves_the_open_note_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-end x cmd-z");
    let before = h.update(|app, _, cx| {
        let session = &app.editor.read(cx).input.session;
        assert!(session.can_redo() && !app.changed(cx));
        (session.snapshot().revision, session.selections().clone())
    });
    h.keys("cmd-alt-t");
    h.keys("home e");
    h.keys("cmd-a r e j e c t e d");
    let original = fs::metadata(&path).unwrap().permissions();
    let mut protected = original.clone();
    protected.set_readonly(true);
    fs::set_permissions(&path, protected).unwrap();
    h.keys("enter");
    assert!(h.update(|app, _, _| app.tasks.editing()));
    assert_eq!(fs::read_to_string(&path).unwrap(), START);
    h.keys("escape escape");
    assert_eq!(h.text(), START);
    h.update(|app, _, cx| {
        let session = &app.editor.read(cx).input.session;
        assert!(!app.tasks.shown && !app.tasks.editing() && !app.changed(cx));
        assert_eq!(session.snapshot().revision, before.0);
        assert_eq!(session.selections(), &before.1);
        assert!(session.can_redo());
    });
    fs::set_permissions(&path, original).unwrap();
    h.keys("cmd-shift-z cmd-s");
    assert_eq!(fs::read_to_string(path).unwrap(), format!("{START}x"));
}

#[test]
fn completion_cannot_push_open_or_closed_notes_beyond_the_board_size_limit() {
    use crate::standalone::tasks::note::MAX_BYTES;
    let dir = tempfile::tempdir().unwrap();
    let header = "---\ntype: task\ntask-title: Check optics\n---\n";
    let mut source = format!(
        "{header}{}",
        format!("{}\n", "x".repeat(511)).repeat(MAX_BYTES / 512)
    );
    source.truncate(MAX_BYTES - 1);
    let path = put(dir.path(), "A.md", &source);
    let pins = r#"{"projects":[],"pinnedTasks":["A.md"]}"#;
    let config = put(dir.path(), ".todo/taskboard.json", pins);
    for open in [false, true] {
        let mut h = Host::new();
        h.choose(dir.path());
        if open {
            h.open("A.md");
        }
        h.keys("cmd-alt-t");
        assert!(h.update(|app, _, _| app.tasks.is_task(Path::new("A.md"))));
        h.keys("home cmd-enter");
        assert!(fs::read_to_string(&path).unwrap() == source);
        assert_eq!(fs::read_to_string(&config).unwrap(), pins);
        assert!(h.update(|app, _, cx| app.tasks.is_task(Path::new("A.md")) && !app.changed(cx)));
        if open {
            assert!(h.text() == source);
        }
    }
}

mod projects;

#[test]
fn sort_rules_are_keyboard_editable_and_persist_without_writing_to_the_workspace() {
    use crate::standalone::tasks::board::{Direction, Sort};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::Store::at(&dir.path().join("state"));
    let task = put(&root, "A.md", START);
    let open = |folder: &Path| {
        let mut host = Host::new();
        host.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
        host.choose(folder);
        host.keys("cmd-alt-t");
        host
    };
    let prefs = |host: &mut Host| host.update(|app, _, _| app.explorer.task_preferences());
    let mut h = open(&root);
    h.keys("o x y z cmd-a d u e enter");
    assert_eq!(prefs(&mut h).sorting.rules(), &[Sort::Due.rule()]);
    h.keys("right enter down enter");
    let mut due = Sort::Due.rule();
    due.direction = Direction::Descending;
    assert_eq!(prefs(&mut h).sorting.rules(), &[due]);
    h.keys("down enter t a g enter alt-up");
    assert_eq!(prefs(&mut h).sorting.rules(), &[Sort::Tag.rule(), due]);
    h.keys("enter c r e a t e d enter escape");
    assert!(!h.update(|app, _, _| app.tasks.popup_open()));
    assert_eq!(prefs(&mut h).sorting.rules(), &[Sort::Created.rule(), due]);
    h.keys("a o");
    assert!(h.update(|app, _, _| app.tasks.popup_open()));
    h.keys("escape");
    drop(h);
    let mut reopened = open(&root);
    assert_eq!(
        prefs(&mut reopened).sorting.rules(),
        &[Sort::Created.rule(), due]
    );
    assert!(!prefs(&mut reopened).manual());
    reopened.keys("o end enter");
    assert!(prefs(&mut reopened).manual());
    reopened.keys("f down down enter");
    assert!(!prefs(&mut reopened).manual());
    reopened.keys("f end up right enter");
    assert!(prefs(&mut reopened).manual());
    assert_eq!(fs::read_to_string(task).unwrap(), START);
    assert!(!root.join(".todo").exists());
}

#[test]
fn sorting_and_filtering_block_manual_moves_but_allow_stage_changes() {
    let dir = tempfile::tempdir().unwrap();
    let a = put(dir.path(), "A.md", &START.replace("Check optics", "A"));
    let b = put(dir.path(), "B.md", &START.replace("Check optics", "B"));
    let original = r#"{"taskOrder":["B.md","A.md"],"other":"untouched"}"#;
    let order = put(dir.path(), ".todo/taskboard.json", original);
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-alt-t");
    host.keys("o enter escape home alt-down");
    assert_eq!(fs::read_to_string(&order).unwrap(), original);
    host.keys("home shift-f10 end up right down down enter");
    assert!(
        fs::read_to_string(a)
            .unwrap()
            .contains("task-stage: review")
    );
    assert!(
        fs::read_to_string(&b)
            .unwrap()
            .contains("task-stage: doing")
    );
    assert_eq!(fs::read_to_string(&order).unwrap(), original);
    host.keys("o end enter");
    host.keys("/ m i r r o r enter");
    host.keys("home shift-f10 end up right down down enter");
    assert!(
        fs::read_to_string(b)
            .unwrap()
            .contains("task-stage: review")
    );
    host.keys("home alt-down");
    assert_eq!(fs::read_to_string(&order).unwrap(), original);
}

#[test]
fn card_open_shortcuts_are_separate_from_completion_and_editing() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-alt-t");
    h.keys("home shift-e shift-p");
    assert!(!h.update(|app, _, _| app.tasks.editing() || app.tasks.is_pinned(Path::new("A.md"))));
    h.keys("f2");
    assert!(h.update(|app, _, _| app.tasks.editing()));
    h.keys("escape home space");
    assert_eq!(h.current().unwrap(), Path::new("A.md"));
    assert_eq!(fs::read_to_string(&path).unwrap(), START);
    h.keys("cmd-alt-t");
    h.keys("home cmd-enter");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("task-status: done\n")
    );
    h.keys("home cmd-shift-enter");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("task-status: open\n")
    );
    h.keys("home enter");
    assert!(!h.update(|app, _, _| app.tasks.shown));
    assert_eq!(h.current().unwrap(), Path::new("A.md"));
}

#[test]
fn all_card_tags_can_filter_and_expanded_subtasks_persist_by_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::Store::at(&dir.path().join("state"));
    let original = START.replace(
        "type: task",
        "type: task\ntags: [Sky, blue, noon, twilight, night]",
    );
    let path = put(&root, "A.md", &original);
    let open = || {
        let mut h = Host::new();
        h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
        h.choose(&root);
        h.keys("cmd-alt-t");
        h
    };
    let prefs = |h: &mut Host| h.update(|app, _, _| app.explorer.task_preferences());
    let mut h = open();
    h.keys("home shift-s t end enter");
    assert_eq!(prefs(&mut h).filters.tags, ["night"]);
    assert!(prefs(&mut h).expanded.contains(Path::new("A.md")));
    drop(h);
    let mut h = open();
    assert!(prefs(&mut h).expanded.contains(Path::new("A.md")));
    h.keys("home shift-s t enter");
    assert_eq!(prefs(&mut h).filters.tags, ["night", "Sky"]);
    assert!(prefs(&mut h).expanded.is_empty());
    assert_eq!(fs::read_to_string(path).unwrap(), original);
    assert!(!root.join(".todo").exists());
}

#[test]
fn inspector_agenda_reveals_a_filtered_hidden_card_without_changing_project_visibility() {
    use crate::standalone::tasks::{
        board::{Preferences, Sort, TaskPanel},
        note::Stage,
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::Store::at(&dir.path().join("state"));
    let layout = r#"{"projects":[{"name":"Inbox","colorId":"teal"},{"name":"Private","colorId":"amber","hidden":true}],"pinnedTasks":["B.md"]}"#;
    let config = put(&root, ".todo/taskboard.json", layout);
    let task = START.replace(
        "type: task",
        "type: task\ntask-due: 2001-02-03\ntask-project: private",
    );
    let a = put(&root, "A.md", &task);
    let b = put(&root, "B.md", START);
    let open = || {
        let mut h = Host::new();
        h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
        h.choose(&root);
        h
    };
    let mut setup = open();
    setup.update(|app, _, _| {
        let mut prefs = Preferences {
            project: "Inbox".to_owned(),
            ..Default::default()
        };
        prefs.filters.search = "unrelated".to_owned();
        prefs.save_filter("Monday").unwrap();
        prefs.sorting.select(0, Sort::Title);
        prefs.collapsed.extend([Stage::Doing, Stage::Review]);
        app.explorer.save_task_preferences(&prefs).unwrap();
    });
    drop(setup);
    let mut h = open();
    h.keys("cmd-alt-t");
    h.keys("c a home enter");
    h.update(|app, w, _| {
        let prefs = app.explorer.task_preferences();
        assert_eq!(prefs.task_panel, TaskPanel::Agenda);
        assert!(app.tasks.focus.is_focused(w) && app.tasks.shown);
        assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("A.md")));
        assert!(app.tasks.agenda_highlighted(Path::new("A.md")));
        assert_eq!(prefs.project, "Inbox");
        assert_eq!(prefs.filters.search, "unrelated");
        assert_eq!(prefs.active_filter.as_deref(), Some("Monday"));
        assert_eq!(prefs.sorting.rules(), &[Sort::Title.rule()]);
        assert!(prefs.collapsed.contains(&Stage::Review));
        assert!(prefs.collapsed.contains(&Stage::Doing));
        assert!(prefs.revealed_project.is_none());
    });
    h.cx.dispatcher
        .advance_clock(std::time::Duration::from_secs(3));
    h.draw();
    h.update(|app, w, _| {
        assert!(!app.tasks.agenda_highlighted(Path::new("A.md")));
        assert!(app.tasks.focus.is_focused(w));
        assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("A.md")));
    });
    // Esc returns to the saved filter even after the highlight has expired.
    h.keys("escape home");
    h.update(|app, w, _| {
        assert!(app.tasks.focus.is_focused(w) && app.tasks.shown);
        assert!(app.tasks.cursor.is_none());
        assert_eq!(
            app.explorer.task_preferences().active_filter.as_deref(),
            Some("Monday")
        );
    });
    // Deliberately keep a new visible project and filter choice.
    h.keys("c a home enter ] k home");
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("B.md"))));
    h.keys("c p home space");
    assert_eq!(h.current().unwrap(), Path::new("B.md"));
    assert_eq!(fs::read_to_string(a).unwrap(), task);
    assert_eq!(fs::read_to_string(b).unwrap(), START);
    assert_eq!(fs::read_to_string(config).unwrap(), layout);
    // Expiring the transient highlight also runs the session writer. Persist
    // the later note selection before reopening through the restore path.
    h.persist();
    drop(h);
    let mut restored = Host::restart(&root, &store);
    assert_eq!(restored.current().as_deref(), Some(Path::new("B.md")));
    restored.keys("cmd-alt-t");
    restored.update(|app, _, _| {
        assert_eq!(
            app.explorer.task_preferences().task_panel,
            TaskPanel::Pinned
        )
    });
}

#[test]
fn kept_hidden_project_survives_a_second_review_and_note_switch_until_tab_close() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let layout = r#"{"projects":[{"name":"Inbox","colorId":"teal"},{"name":"Lab","hidden":true,"colorId":"amber"}],"pinnedTasks":["Other.md"]}"#;
    let config = put(root, ".todo/taskboard.json", layout);
    put(
        root,
        "Hidden.md",
        "---\ntype: task\ntask-project: Lab\ntask-due: 2000-02-02\n---\n",
    );
    put(root, "Other.md", START);
    let mut h = Host::new();
    h.choose(root);
    h.keys("cmd-alt-t");
    h.keys("shift-a home enter k");
    let hidden = |h: &mut Host| {
        h.update(|app, _, _| {
            assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Hidden.md")));
        })
    };
    hidden(&mut h);
    h.keys("shift-a p home enter");
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Other.md"))));
    h.keys("escape");
    hidden(&mut h);
    h.keys("enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("Hidden.md")));
    h.keys("cmd-alt-t");
    hidden(&mut h);
    h.keys("cmd-w cmd-alt-t");
    h.keys("home");
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Other.md"))));
    assert_eq!(fs::read_to_string(config).unwrap(), layout);
}

#[test]
fn nested_review_restores_scroll_search_and_the_original_card_across_restart() {
    use crate::standalone::tasks::board::Preferences;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::Store::at(&dir.path().join("state"));
    for i in 0..28 {
        put(
            &root,
            &format!("Work {i:02}.md"),
            &format!("---\ntype: task\ntask-title: Ship {i:02}\n---\n"),
        );
    }
    let layout = r#"{"projects":[{"name":"Inbox","colorId":"teal"},{"name":"Lab","hidden":true,"colorId":"amber"}],"pinnedTasks":["Other.md"]}"#;
    let config = put(&root, ".todo/taskboard.json", layout);
    let target = put(
        &root,
        "Target.md",
        "---\ntype: task\ntask-title: Check optics\ntask-project: Lab\ntask-due: 2000-02-02\n---\n",
    );
    put(
        &root,
        "Other.md",
        "---\ntype: task\ntask-title: Check optics\ntask-project: Lab\n---\n",
    );
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(&root);
    h.update(|app, _, _| {
        let mut prefs = Preferences::default();
        prefs.filters.search = "ship".into();
        prefs.save_filter("Release").unwrap();
        app.explorer.save_task_preferences(&prefs).unwrap();
    });
    drop(h);
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(&root);
    h.keys("cmd-alt-t");
    h.keys("/ enter end");
    h.draw();
    let (selected, top) = h.update(|app, _, _| {
        (
            app.tasks.cursor.clone().unwrap(),
            app.tasks
                .stacked_bounds(28)
                .expect("last visible card")
                .top()
                - app.tasks.stacked_viewport().top(),
        )
    });
    h.keys("c a home enter");
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Target.md"))));
    h.keys("cmd-enter");
    assert!(
        fs::read_to_string(&target)
            .unwrap()
            .contains("task-status: done")
    );
    h.keys("c p home enter");
    h.update(|app, _, _| {
        assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Other.md")));
        assert_eq!(app.tasks.saved_cursor().as_ref(), Some(&selected));
    });
    h.keys("escape");
    h.draw();
    h.update(|app, w, _| {
        assert!(app.tasks.shown && app.tasks.focus.is_focused(w));
        assert_eq!(app.tasks.cursor.as_ref(), Some(&selected));
        assert_eq!(
            app.tasks.stacked_bounds(28).unwrap().top() - app.tasks.stacked_viewport().top(),
            top
        );
        let prefs = app.explorer.task_preferences();
        assert_eq!(prefs.active_filter.as_deref(), Some("Release"));
        assert_eq!(prefs.filters.search, "ship");
    });
    h.keys("c p home enter");
    h.persist();
    drop(h);
    let mut restored = Host::restart(&root, &store);
    restored.update(|app, _, _| {
        assert!(app.tasks.shown);
        assert_eq!(app.tasks.cursor.as_ref(), Some(&selected));
        assert_eq!(
            app.explorer.task_preferences().active_filter.as_deref(),
            Some("Release")
        );
    });
    assert!(
        fs::read_to_string(target)
            .unwrap()
            .contains("task-status: done")
    );
    assert_eq!(fs::read_to_string(config).unwrap(), layout);
}

#[test]
fn inspector_agenda_keeps_today_reachable_and_expands_overdue_without_clearing_matching_filters() {
    use crate::standalone::tasks::note::today;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::Store::at(&dir.path().join("state"));
    for n in 1..=15 {
        put(
            &root,
            &format!("Day {n:02}.md"),
            &START.replace(
                "type: task",
                &format!("type: task\ntask-due: 2001-01-{n:02}"),
            ),
        );
    }
    put(
        &root,
        "Now.md",
        &START.replace("type: task", &format!("type: task\ntask-due: {}", today())),
    );
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(&root);
    h.keys("cmd-alt-t");
    h.keys("/ m i r r o r enter c a home down down down down enter");
    h.update(|app, _, _| {
        assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Now.md")));
        assert_eq!(app.explorer.task_preferences().filters.search, "mirror");
    });
    h.keys("c a home down down down enter enter");
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Day 04.md"))));
    assert!(!root.join(".todo").exists());
}

#[test]
fn filtered_creation_retains_the_view_and_opens_the_exact_collision_numbered_note() {
    use crate::standalone::tasks::board::Due;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::Store::at(&dir.path().join("state"));
    let first = put(&root, "Tasks/plan.md", START);
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(&root);
    h.keys("cmd-alt-t");
    h.keys("f down down enter f end enter");
    h.keys("p a s t enter n");
    h.keys("p l a n enter");
    assert_eq!(fs::read_to_string(&first).unwrap(), START);
    assert!(root.join("Tasks/plan 1.md").exists());
    h.update(|app, _, _| {
        let prefs = app.explorer.task_preferences();
        assert_eq!(prefs.filters.due, Due::Overdue);
        assert_eq!(prefs.active_filter.as_deref(), Some("past"));
        assert!(app.tasks.shown && !app.tasks.editing());
    });
    h.keys("j");
    assert_eq!(h.current().unwrap(), Path::new("Tasks/plan 1.md"));
    assert_eq!(fs::read_to_string(first).unwrap(), START);
}

#[test]
fn all_hidden_projects_keep_their_visibility_when_capturing_a_task() {
    let dir = tempfile::tempdir().unwrap();
    let config = r#"{"projects":[{"name":"Inbox","colorId":"amber","hidden":true}]}"#;
    let file = put(dir.path(), ".todo/taskboard.json", config);
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-alt-t");
    h.keys("n s k y enter");
    assert!(dir.path().join("Tasks/sky.md").exists());
    h.keys("j");
    assert_eq!(h.current().unwrap(), Path::new("Tasks/sky.md"));
    assert_eq!(fs::read_to_string(file).unwrap(), config);
}

#[test]
fn card_metadata_edits_preserve_unrelated_source_and_can_be_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let original = START.replace("type: task", "type: task\ntask-due: 2024-01-31\ntask-priority: high\nowner: Sky # keep me\ntags: [field, sky]");
    let path = put(dir.path(), "A.md", &original);
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-alt-t");
    h.keys("home d pagedown escape");
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    h.keys("d pagedown enter");
    let updated = original.replace("2024-01-31", "2024-02-29");
    assert_eq!(fs::read_to_string(&path).unwrap(), updated);
    h.keys("home shift-f10 end up up up right down enter");
    let updated = updated.replace("task-priority: high", "task-priority: medium");
    assert_eq!(fs::read_to_string(&path).unwrap(), updated);
    h.keys("home d backspace");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        updated.replace("task-due: 2024-02-29\n", "")
    );
    assert!(h.update(|app, _, _| app.tasks.shown && !app.tasks.popup_open()));
    assert!(!dir.path().join(".todo").exists());
}

#[test]
fn card_date_changes_edit_unsaved_drafts_and_reject_stale_disk_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let original = START.replace("type: task", "type: task\ntask-due: 2024-02-28");
    let path = put(dir.path(), "A.md", &original);
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-alt-t");
    h.keys("home d right");
    fs::write(&path, format!("{original}external")).unwrap();
    h.keys("enter");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{original}external")
    );
    h.keys("escape");
    h.open("A.md");
    h.keys("cmd-end x cmd-alt-t");
    h.keys("home d right enter");
    assert_eq!(
        h.text(),
        format!("{}externalx", original.replace("2024-02-28", "2024-02-29"))
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{original}external")
    );
    h.keys("escape cmd-z");
    assert_eq!(h.text(), format!("{original}externalx"));
}

#[test]
fn filter_builder_replaces_only_after_commit_and_combines_alternatives() {
    use crate::standalone::tasks::{board::Due, note::Priority};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::Store::at(&dir.path().join("state"));
    let original = START.replace(
        "type: task",
        "type: task\ntags: [Sky, blue]\ntask-priority: high\nowner: ",
    );
    let file = put(&root, "A.md", &original);
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(&root);
    h.keys("cmd-alt-t");
    let prefs = |h: &mut Host| h.update(|app, _, _| app.explorer.task_preferences());
    h.keys("shift-f enter p r i enter enter");
    assert_eq!(prefs(&mut h).filters.priority, [Some(Priority::High)]);
    // Selecting a value restores focus on its rule for the next choice.
    h.keys("enter down enter");
    assert_eq!(
        prefs(&mut h).filters.priority,
        [Some(Priority::High), Some(Priority::Medium)]
    );
    h.keys("down enter t a g enter b l u enter");
    assert_eq!(prefs(&mut h).filters.tags, ["blue"]);
    h.keys("enter s k y enter");
    let before = prefs(&mut h).filters;
    assert_eq!(before.tags, ["blue", "Sky"]);
    h.keys("home enter y a m l enter o w n e r escape");
    assert_eq!(prefs(&mut h).filters, before);
    h.keys("home enter y a m l enter o w n e r enter");
    let applied = prefs(&mut h).filters;
    assert_eq!(applied.property, Some(("owner".to_owned(), true)));
    assert!(applied.priority.is_empty());
    assert_eq!(applied.tags, before.tags);
    // Flip YAML presence in place, then use an exact custom key.
    h.keys("left enter");
    assert_eq!(
        prefs(&mut h).filters.property,
        Some(("owner".to_owned(), false))
    );
    h.keys("right enter t r a c k e r tab enter");
    assert_eq!(
        prefs(&mut h).filters.property,
        Some(("tracker".to_owned(), true))
    );
    h.keys("home right enter");
    assert_eq!(prefs(&mut h).filters.tags, [""]);
    h.keys("home down down enter d u e enter down enter");
    assert_eq!(prefs(&mut h).filters.due, Due::Today);
    h.keys("right enter escape");
    assert_eq!(prefs(&mut h).filters.due, Due::All);
    assert_eq!(fs::read_to_string(file).unwrap(), original);
    assert!(!root.join(".todo").exists());
}

#[test]
fn range_picker_keeps_both_dates_local_until_apply_and_preserves_a_cancelled_replacement() {
    use crate::standalone::tasks::{board::Due, note::date};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::Store::at(&dir.path().join("state"));
    put(&root, "A.md", START);
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(&root);
    h.keys("cmd-alt-t");
    let prefs = |h: &mut Host| h.update(|app, _, _| app.explorer.task_preferences());
    h.keys("shift-f enter p r i enter enter");
    let before = prefs(&mut h).filters;
    h.keys("home enter d u e enter end enter");
    assert!(h.update(|app, _, _| app.tasks.editing()));
    h.keys("alt-down right enter tab alt-down right escape escape");
    assert_eq!(prefs(&mut h).filters, before);
    h.keys("shift-f home enter d u e enter end enter");
    h.keys("cmd-a 2 0 2 4 - 0 2 - 2 8 alt-down right enter");
    h.keys("tab alt-down left enter enter");
    assert!(h.update(|app, _, _| app.tasks.editing()));
    assert_eq!(prefs(&mut h).filters, before);
    h.keys("alt-down right right enter");
    assert_eq!(prefs(&mut h).filters, before);
    h.keys("enter");
    let filters = prefs(&mut h).filters;
    assert!(filters.priority.is_empty());
    assert_eq!(
        filters.due,
        Due::Range(date("2024-02-29").unwrap(), date("2024-03-01").unwrap())
    );
    assert!(!root.join(".todo").exists());
}

#[test]
fn selecting_the_active_saved_filter_clears_it_and_reapplying_restores_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::Store::at(&dir.path().join("state"));
    put(&root, "A.md", START);
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(&root);
    h.keys("cmd-alt-t");
    let prefs = |h: &mut Host| h.update(|app, _, _| app.explorer.task_preferences());
    h.keys("shift-f enter d u e enter enter end up up enter p a s t enter");
    let original = prefs(&mut h);
    assert_eq!(original.active_filter.as_deref(), Some("past"));
    h.keys("shift-f end up up enter");
    assert!(!prefs(&mut h).filters.active());
    assert!(prefs(&mut h).active_filter.is_none());
    h.keys("shift-f end up enter");
    assert_eq!(prefs(&mut h).filters, original.filters);
    h.keys("shift-f end up up right enter escape");
    assert!(prefs(&mut h).saved.is_empty());
    assert!(prefs(&mut h).active_filter.is_none());
    assert_eq!(prefs(&mut h).filters, original.filters);
}

#[test]
fn filter_tag_choices_include_workspace_notes_and_preserve_their_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::Store::at(&dir.path().join("state"));
    put(&root, "Task.md", START);
    let note = "---\ntags: [morning]\n---\nA regular note";
    let path = put(&root, "Notes.md", note);
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(&root);
    h.open("Notes.md");
    h.update(|app, w, cx| app.edit_property(Some("tags"), w, cx));
    h.draw();
    h.keys("s u n r i s e enter escape");
    let draft = h.text();
    assert!(draft.contains("sunrise"), "{draft}");
    h.keys("cmd-alt-t");
    h.update(|app, _, cx| {
        assert!(app.tasks.shown);
        assert!(
            app.explorer
                .property_values("tags", &app.property_buffers(cx))
                .contains(&"sunrise".to_owned())
        );
    });
    h.keys("shift-f enter t a g enter s u n");
    h.update(|app, _, _| assert!(app.tasks.menu_row("sunrise").is_some()));
    h.keys("enter");
    h.update(|app, _, _| assert_eq!(app.explorer.task_preferences().filters.tags, ["sunrise"]));
    h.keys("escape cmd-alt-t");
    assert_eq!(h.text(), draft);
    assert_eq!(fs::read_to_string(path).unwrap(), note);
}
