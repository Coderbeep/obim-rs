//! Exercise the real key routes and on-disk results through the desktop host.
use super::*;
use gpui::ClipboardItem;

fn board(root: &Path) -> Host {
    let mut host = Host::new();
    host.update(|app, _, _| app.explorer.live = false);
    host.choose(root);
    host.keys("cmd-alt-t");
    host
}

#[test]
fn action_menu_new_task_restores_the_original_focus_and_selection() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Release candidate");
    put(dir.path(), "B.md", START);
    let mut h = Host::new();
    let store = crate::standalone::explorer::Store::at(&dir.path().join(".test-settings"));
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(dir.path());
    h.open("A.md");
    let capture = |h: &mut Host| {
        let focus = h.update(|_, w, cx| w.focused(cx).unwrap());
        h.keys("cmd-shift-p n e w space t a s k enter");
        h.update(|app, _, _| {
            assert!(app.tasks.editing() && !app.tasks.inline_form());
            assert!(!app.chrome.sheet_open() && !app.explorer.picker_open());
        });
        h.keys("t e s t escape");
        h.update(|app, w, _| {
            assert!(!app.tasks.editing());
            assert!(focus.is_focused(w));
        });
    };
    h.keys("cmd-a");
    capture(&mut h);
    h.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.session.selection().bytes(),
            0.."Release candidate".len()
        )
    });
    h.keys("f7");
    capture(&mut h);
    h.update(|app, w, _| {
        assert_eq!(
            app.chrome.keyboard(w),
            Some(crate::standalone::chrome::KeyTarget::Tabs)
        )
    });
    h.keys("escape cmd-alt-t");
    h.keys("/ o p");
    capture(&mut h);
    h.keys("t enter");
    h.update(|app, _, _| assert_eq!(app.explorer.task_preferences().filters.search, "opt"));
    h.keys("shift-a");
    capture(&mut h);
    h.update(|app, w, _| assert!(app.inspector.focus.is_focused(w)));
    assert!(!dir.path().join("Tasks").exists());
}

#[test]
fn new_task_dismisses_quick_open_before_it_captures_the_keyboard() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Release");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-p a");
    h.update(|app, _, _| assert!(app.explorer.picker_open()));
    h.keys("ctrl-cmd-t");
    h.update(|app, _, _| assert!(!app.explorer.picker_open() && app.tasks.editing()));
    h.keys("p l a n enter");
    assert!(dir.path().join("Tasks/plan.md").is_file());
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    assert_eq!(h.text(), "Release");
}

#[test]
fn inline_creation_preserves_the_note_and_prepends_the_numbered_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let prior = put(
        root,
        "Tasks/plan.md",
        "---\ntype: task\n---\nEarlier plan\n",
    );
    put(root, "A.md", "---\ntype: task\n---\n");
    put(
        root,
        "Closed.md",
        "---\ntype: task\ntask-status: cancelled\n---\n",
    );
    let config = put(
        root,
        ".todo/taskboard.json",
        r#"{"projects":[],"taskOrder":["A.md","Missing.md","Closed.md","Tasks/plan.md"],"custom":7}"#,
    );
    let mut h = board(root);
    h.keys("n");
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    h.keys("p l a n tab s k y tab 2 9 0 2 2 0 2 4");
    assert!(!root.join("Tasks/plan 1.md").exists());
    h.keys("enter");
    let new = fs::read_to_string(root.join("Tasks/plan 1.md")).unwrap();
    assert!(new.contains("task-due: 2024-02-29"), "{new}");
    assert!(new.contains(r#"tags: ["sky"]"#), "{new}");
    assert_eq!(
        fs::read_to_string(prior).unwrap(),
        "---\ntype: task\n---\nEarlier plan\n"
    );
    let layout: serde_json::Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    assert_eq!(layout["custom"], 7);
    assert_eq!(
        layout["taskOrder"],
        serde_json::json!([
            "Tasks/plan 1.md",
            "A.md",
            "Missing.md",
            "Closed.md",
            "Tasks/plan.md"
        ])
    );
    h.update(|app, w, _| {
        assert!(app.tasks.shown && !app.tasks.editing() && app.tasks.focus.is_focused(w));
        assert_eq!(
            app.tasks.cursor.as_deref(),
            Some(Path::new("Tasks/plan 1.md"))
        );
    });
    let mut reopened = board(root);
    reopened.keys("home enter");
    assert_eq!(reopened.current(), Some(PathBuf::from("Tasks/plan 1.md")));
}

#[test]
fn a_racing_order_edit_keeps_the_new_task_once_and_leaves_the_newer_layout_alone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for path in ["A.md", "B.md"] {
        put(root, path, "---\ntype: task\n---\n");
    }
    let file = put(
        root,
        ".todo/taskboard.json",
        r#"{"projects":[],"taskOrder":["A.md","B.md"]}"#,
    );
    let mut h = board(root);
    h.keys("n");
    h.keys("s k y");
    let updated = r#"{"projects":[],"taskOrder":["B.md","A.md"],"independent":true}"#;
    fs::write(&file, updated).unwrap();
    h.keys("enter");
    h.update(|app, _, _| assert!(app.tasks.shown && !app.tasks.editing()));
    assert_eq!(fs::read_to_string(file).unwrap(), updated);
    assert!(root.join("Tasks/sky.md").is_file());
    assert_eq!(fs::read_dir(root.join("Tasks")).unwrap().count(), 1);
}

#[test]
fn former_view_keys_keep_card_and_subtask_edits_inline_without_writing_on_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let note = put(dir.path(), "A.md", START);
    let mut h = board(dir.path());
    for key in ["b", "a"] {
        h.keys(key);
        h.keys("home f2");
        h.update(|app, _, _| assert!(app.tasks.inline_form()));
        h.keys("cmd-a x escape");
        assert_eq!(fs::read_to_string(&note).unwrap(), START);
        h.keys("home s");
        h.update(|app, _, _| assert!(app.tasks.inline_form()));
        h.keys("d r a f t escape");
        assert_eq!(fs::read_to_string(&note).unwrap(), START);
        h.update(|app, w, _| assert!(!app.tasks.editing() && app.tasks.focus.is_focused(w)));
    }
    h.keys("home s");
    h.keys("c a l i b r a t e enter");
    assert!(
        fs::read_to_string(note)
            .unwrap()
            .contains("- [ ] calibrate")
    );
}

#[test]
fn global_capture_returns_focus_to_the_same_unsaved_note_without_opening_the_board() {
    let dir = tempfile::tempdir().unwrap();
    let file = put(dir.path(), "Journal.md", "Private");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Journal.md");
    h.keys("cmd-end space x");
    for action in ["escape", "enter"] {
        h.keys("ctrl-cmd-t");
        h.update(|app, _, _| {
            assert!(app.tasks.editing() && !app.tasks.inline_form() && !app.tasks.shown);
        });
        h.keys("p h o t o");
        h.keys(action);
        h.update(|app, w, cx| {
            assert!(!app.tasks.editing() && !app.tasks.shown);
            assert!(app.editor.read(cx).has_focus(w));
        });
        assert_eq!(h.text(), "Private x");
        assert_eq!(fs::read_to_string(&file).unwrap(), "Private");
        assert_eq!(
            dir.path().join("Tasks/photo.md").exists(),
            action == "enter"
        );
    }
}

#[test]
fn explicit_capture_keeps_live_selection_and_links_the_exact_source_after_a_files_move() {
    let dir = tempfile::tempdir().unwrap();
    let original = "# Design\n\nUnselected private context\n\n## Retry policy\n\nUse one request";
    let file = put(dir.path(), "Plans/Decision.md", original);
    put(dir.path(), "Decision.md", "Lookalike");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Plans/Decision.md");
    h.keys("cmd-end space i d");
    let text = h.text();
    let start = text.find("Use one").unwrap();
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            editor.input.select(start, false).unwrap();
            editor.input.select(text.len(), true).unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.keys("ctrl-cmd-t p l a i n enter");
    let plain = fs::read_to_string(dir.path().join("Tasks/plain.md")).unwrap();
    assert!(!plain.contains("Decision") && !plain.contains("Use one"));
    h.keys("ctrl-cmd-t s k i p tab space escape");
    assert!(!dir.path().join("Tasks/skip.md").exists());
    h.keys("ctrl-cmd-t r e t r y tab space tab");
    h.update(|_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(
            "https://example.test/pr/42#diff".into(),
        ))
    });
    h.keys("cmd-v enter");
    let path = dir.path().join("Tasks/retry.md");
    let task = fs::read_to_string(&path).unwrap();
    assert!(
        task.contains("[Decision](Plans/Decision.md#retry-policy)"),
        "{task}"
    );
    assert!(
        task.contains("](https://example.test/pr/42#diff)"),
        "{task}"
    );
    assert!(task.contains("Use one request id") && !task.contains("Unselected"));
    assert!(!task.contains(dir.path().to_str().unwrap()));
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    assert_eq!(h.text(), text);
    h.update(|app, w, cx| {
        let e = app.editor.read(cx);
        assert!(e.has_focus(w));
        assert_eq!(e.input.session.selection().bytes(), start..text.len());
    });
    h.keys("ctrl-cmd-e f2");
    h.keys("d e s i g n enter");
    assert_eq!(h.current().unwrap(), Path::new("Plans/design.md"));
    let moved = fs::read_to_string(&path).unwrap();
    assert!(moved.contains("Plans/design.md#retry-policy"), "{moved}");
    assert!(moved.contains("Use one request id"));
    assert_eq!(
        fs::read_to_string(dir.path().join("Plans/design.md")).unwrap(),
        original
    );
    assert_eq!(h.text(), text);
    // Board opens the task in its own tab without replacing the dirty note.
    h.keys("cmd-alt-t");
    h.keys("/ r e t r y enter home enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("Tasks/retry.md")));
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            let doc = editor.markdown_snapshot().unwrap();
            let i = doc
                .spans
                .iter()
                .position(|span| {
                    matches!(&span.kind,
                        obim_native_editor::markdown::Kind::Link { destination, .. }
                            if destination.contains("design.md#retry-policy")
                    )
                })
                .unwrap();
            assert!(editor.open_markdown_link(&doc, i, cx));
        });
    });
    h.draw();
    assert_eq!(h.current().unwrap(), Path::new("Plans/design.md"));
    assert_eq!(h.text(), text);
    h.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.session.selection().head.offset.0,
            original.find("Retry policy").unwrap()
        )
    });
}

#[test]
fn capture_rechecks_the_disk_source_and_ambiguous_link_before_any_write() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let original = put(root, "Design#1.md", "Use one request");
    let shadow = put(root, "Tasks/Design%231.md", "Different note");
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.live = false);
    h.choose(root);
    h.open("Design#1.md");
    h.keys("cmd-end space i d cmd-a ctrl-cmd-t r e t r y tab space cmd-enter");
    let task = root.join("Tasks/retry.md");
    assert!(!task.exists());
    h.update(|app, _, _| assert!(app.tasks.editing()));
    fs::remove_file(shadow).unwrap();
    fs::write(&original, "Changed externally").unwrap();
    h.keys("cmd-enter");
    assert!(!task.exists());
    h.update(|app, _, _| assert!(app.tasks.editing()));
    assert_eq!(fs::read_to_string(&original).unwrap(), "Changed externally");
    fs::write(&original, "Use one request").unwrap();
    h.keys("cmd-enter");
    let result = fs::read_to_string(task).unwrap();
    assert!(
        result.contains("[Design#1](Design%231.md)") && result.contains("Use one request id"),
        "{result}"
    );
    assert_eq!(h.text(), "Use one request id");
    assert_eq!(fs::read_dir(root.join("Tasks")).unwrap().count(), 1);
}

#[test]
fn a_captured_task_name_cannot_shadow_its_own_source_link() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Design#1.md", "Prior decision");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Design#1.md");
    h.keys("cmd-a ctrl-cmd-t");
    h.update(|_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string("Design%231".into())));
    h.keys("cmd-v tab space cmd-enter");
    let tasks = dir.path().join("Tasks");
    assert!(!tasks.join("Design%231.md").exists());
    let task = fs::read_to_string(tasks.join("Design%231 1.md")).unwrap();
    assert!(task.contains("[Design#1](Design%231.md)") && task.contains("Prior decision"));
    assert_eq!(fs::read_dir(tasks).unwrap().count(), 1);
}

#[test]
fn a_changed_live_selection_requires_a_fresh_capture_or_an_explicit_opt_out() {
    let dir = tempfile::tempdir().unwrap();
    let file = put(dir.path(), "Design.md", "Prior decision");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Design.md");
    h.keys("cmd-a ctrl-cmd-t s h i p tab space");
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            let before = editor.input.session.snapshot();
            let edit = obim_native_editor::Edit::new(0..before.len_bytes(), "Updated decision");
            editor.apply_host_edit(before.revision, edit, cx).unwrap();
        });
    });
    h.draw();
    let task = dir.path().join("Tasks/ship.md");
    h.keys("cmd-enter");
    assert!(!task.exists());
    h.update(|app, _, _| assert!(app.tasks.editing()));
    h.keys("space cmd-enter");
    let result = fs::read_to_string(task).unwrap();
    assert!(!result.contains("decision") && !result.contains("Design.md"));
    assert_eq!(h.text(), "Updated decision");
    assert_eq!(fs::read_to_string(file).unwrap(), "Prior decision");
    h.keys("cmd-z");
    assert_eq!(h.text(), "Prior decision");
}

#[test]
fn capture_can_link_to_the_note_without_copying_any_of_its_text() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Design.md", "Private context");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Design.md");
    h.keys("ctrl-cmd-t s h i p tab tab tab tab tab space tab space cmd-enter");
    let result = fs::read_to_string(dir.path().join("Tasks/ship.md")).unwrap();
    assert!(
        result.contains("[Design](Design.md)") && !result.contains("Private"),
        "{result}"
    );
    assert_eq!(h.text(), "Private context");
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
}

#[test]
fn a_large_selection_is_never_silently_truncated_or_copied_to_the_task() {
    let dir = tempfile::tempdir().unwrap();
    let original = "中".repeat(12_000);
    put(dir.path(), "Long.md", &original);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Long.md");
    h.keys("cmd-a ctrl-cmd-t r e a d");
    h.keys("tab space cmd-enter");
    let task = fs::read_to_string(dir.path().join("Tasks/read.md")).unwrap();
    assert!(task.contains("[Long](Long.md)") && !task.contains('中'));
    assert_eq!(h.text(), original);
}

#[test]
fn deliberate_capture_from_an_untitled_draft_never_invents_a_link_or_another_checklist() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Host::new();
    h.choose(dir.path());
    h.update(|app, w, cx| app.return_to_editor(w, cx));
    h.update(|_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("- [ ] Confirm scope".into()))
    });
    h.keys("cmd-v cmd-a");
    h.keys("ctrl-cmd-t p l a n tab space cmd-enter");
    let task = fs::read_to_string(dir.path().join("Tasks/plan.md")).unwrap();
    assert!(task.contains("- [ ] Confirm scope") && !task.contains("Source:"));
    assert!(crate::standalone::tasks::note::checklist(&task).is_empty());
    assert_eq!(h.text(), "- [ ] Confirm scope");
    h.keys("cmd-z");
    assert_eq!(h.text(), "");
}

#[test]
fn global_capture_restores_the_same_inline_tag_field_on_cancel_and_save() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(
        root,
        "A.md",
        "---\ntype: task\ntask-project: Research\n---\n",
    );
    let mut h = board(root);
    h.keys("n");
    h.keys("p l a n tab s");
    for (finish, tag) in [("escape", "k"), ("enter", "y")] {
        h.keys("ctrl-cmd-t");
        h.update(|app, _, _| {
            assert!(app.tasks.shown && app.tasks.editing() && !app.tasks.inline_form());
        });
        h.keys("t r a c k");
        h.keys(finish);
        h.update(|app, _, _| assert!(app.tasks.inline_form()));
        assert_eq!(root.join("Tasks/track.md").exists(), finish == "enter");
        assert!(!root.join("Tasks/plan.md").exists());
        h.keys(tag);
    }
    h.keys("enter");
    let captured = fs::read_to_string(root.join("Tasks/track.md")).unwrap();
    assert!(captured.contains(r#"task-project: "Inbox""#), "{captured}");
    assert!(!captured.contains("task-due:") && !captured.contains("task-stage:"));
    let plan = fs::read_to_string(root.join("Tasks/plan.md")).unwrap();
    assert!(plan.contains(r#"task-project: "Research""#), "{plan}");
    assert!(plan.contains(r#"tags: ["sky"]"#), "{plan}");
}

#[test]
fn global_editor_follows_the_visible_picker_order_and_collapsed_options_keep_their_values() {
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        ".todo/taskboard.json",
        r#"{"projects":[{"name":"Research","colorId":"blue"}]}"#,
    );
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("ctrl-cmd-t");
    h.keys("o r b i t tab enter");
    h.keys("d e e p space s k y enter escape");
    h.keys("tab 0 2 0 1 2 0 2 8 tab right");
    h.keys("tab space");
    h.keys("r e s enter");
    h.keys("tab enter tab n o t e tab right");
    h.keys("shift-tab shift-tab space");
    assert!(!dir.path().join("Tasks").exists());
    // Notes and Stage are now out of the focus loop. Tab visits Cancel
    // and Add task. Return on Add task must submit the accumulated draft.
    h.keys("tab tab enter");
    let created = fs::read_to_string(dir.path().join("Tasks/orbit.md")).unwrap();
    for expected in [
        r#"task-project: "Research""#,
        r#"tags: ["deep sky"]"#,
        "task-due: 2028-01-02",
        "task-priority: high",
        "task-stage: doing",
    ] {
        assert!(created.contains(expected), "{expected} in {created}");
    }
    assert!(created.ends_with("---\n\nnote"), "{created}");
    h.update(|app, _, _| assert!(!app.tasks.shown && !app.tasks.editing()));
}

#[test]
fn task_layout_reload_preserves_capture_and_restores_focus_after_repair() {
    let dir = tempfile::tempdir().unwrap();
    let config = put(dir.path(), ".todo/taskboard.json", "{");
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.live = false);
    h.choose(dir.path());
    // The configuration warning is inserted by the initial workspace scan.
    // Wait for that frame before navigating to the warning controls.
    h.keys("ctrl-cmd-t");
    h.keys("m a p shift-tab shift-tab");
    h.update(|app, w, _| assert_eq!(app.tasks.layout_help_focus(w), Some("Reveal")));
    assert_eq!(fs::read_to_string(&config).unwrap(), "{");
    // Reach Reload after Reveal without invoking Finder. A failed reload
    // must not submit or discard the draft.
    h.keys("tab");
    h.update(|app, w, _| assert_eq!(app.tasks.layout_help_focus(w), Some("Reload")));
    h.keys("enter");
    assert!(!dir.path().join("Tasks/map.md").exists());
    h.update(|app, w, _| assert_eq!(app.tasks.layout_help_focus(w), Some("Reload")));
    fs::write(&config, r#"{"projects":[]}"#).unwrap();
    h.keys("enter");
    h.keys("s enter");
    assert!(dir.path().join("Tasks/maps.md").is_file());
    assert!(!dir.path().join("Tasks/map.md").exists());
}

#[test]
fn new_task_refreshes_project_spelling_and_drops_deleted_picker_targets() {
    for replacement in [Some("RESEARCH"), None] {
        let dir = tempfile::tempdir().unwrap();
        let layout = put(
            dir.path(),
            ".todo/taskboard.json",
            r#"{"projects":[{"name":"Research","colorId":"blue"}]}"#,
        );
        let mut h = Host::new();
        h.update(|app, _, _| app.explorer.live = false);
        h.choose(dir.path());
        h.keys("ctrl-cmd-t");
        h.keys("m a p tab tab tab tab down");
        h.keys("r e s enter");
        // Keep the project menu open while the watcher refreshes it.
        h.keys("enter");
        let changed = replacement.map_or_else(
            || r#"{"projects":[]}"#.to_owned(),
            |name| format!(r#"{{"projects":[{{"name":"{name}","colorId":"blue"}}]}}"#),
        );
        fs::write(&layout, &changed).unwrap();
        h.update(|app, w, cx| app.refresh_tasks(w, cx));
        h.draw();
        h.keys("enter cmd-enter");
        let created = fs::read_to_string(dir.path().join("Tasks/map.md")).unwrap();
        let project = replacement.unwrap_or("Inbox");
        assert!(
            created.contains(&format!(r#"task-project: "{project}""#)),
            "{created}"
        );
        assert_eq!(fs::read_to_string(&layout).unwrap(), changed);
    }
}

#[test]
fn modal_task_cancel_is_keyboard_accessible_and_an_open_picker_owns_escape() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("ctrl-cmd-t");
    h.keys("x tab space");
    h.keys("escape");
    h.update(|app, _, _| assert!(app.tasks.editing() && !app.tasks.shown));
    h.keys("shift-tab shift-tab shift-tab enter");
    h.update(|app, _, _| assert!(!app.tasks.editing() && !app.tasks.shown));
    assert!(!dir.path().join("Tasks").exists());
}

#[test]
fn former_agenda_key_keeps_creation_inline_in_the_active_project() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::super::super::Store::at(&dir.path().join("state"));
    put(
        &root,
        "A.md",
        "---\ntype: task\ntask-project: Research\n---\n",
    );
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    put(&root, "B.md", START);
    h.choose(&root);
    h.keys("cmd-alt-t");
    h.keys("] a n");
    h.update(|app, _, _| assert!(app.tasks.editing() && app.tasks.inline_form()));
    h.keys("m a p enter");
    let created = fs::read_to_string(root.join("Tasks/map.md")).unwrap();
    assert!(created.contains(r#"task-project: "Research""#), "{created}");
    assert!(!created.contains("task-due:") && !created.contains("task-stage:"));
    h.update(|app, w, _| {
        let prefs = app.explorer.task_preferences();
        assert_eq!(prefs.project, "Research");
        assert!(app.tasks.shown && !app.tasks.editing() && app.tasks.focus.is_focused(w));
    });
}

#[test]
fn calendar_creation_uses_the_selected_day_without_inheriting_the_board_project() {
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        "A.md",
        "---\ntype: task\ntask-project: Research\ntask-due: 2028-02-28\n---\n",
    );
    let mut h = board(dir.path());
    h.keys("home c");
    h.keys("right n");
    h.update(|app, _, _| assert!(app.tasks.editing() && !app.tasks.inline_form()));
    h.keys("m a p enter");
    let created = fs::read_to_string(dir.path().join("Tasks/map.md")).unwrap();
    assert!(created.contains(r#"task-project: "Inbox""#), "{created}");
    assert!(created.contains("task-due: 2028-02-29"), "{created}");
}

#[test]
fn add_subtask_stays_on_the_parent_and_rejects_an_intervening_edit() {
    for open in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = put(dir.path(), "A.md", START);
        let mut h = Host::new();
        h.update(|app, _, _| app.explorer.live = false);
        h.choose(dir.path());
        if open {
            h.open("A.md");
        }
        h.keys("cmd-alt-t");
        h.keys("home s");
        for label in ["o n e", "t w o"] {
            h.keys(label);
            h.keys("enter");
            h.update(|app, _, _| assert!(app.tasks.inline_form()));
        }
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("- [ ] one\n- [ ] two"), "{saved}");
        assert_eq!(saved.matches("- [ ]").count(), 3);
        let external = format!("{saved}\nAnother writer\n");
        fs::write(&path, &external).unwrap();
        h.keys("t h r e e enter");
        h.update(|app, _, _| assert!(app.tasks.editing()));
        assert_eq!(fs::read_to_string(&path).unwrap(), external);
        h.keys("escape");
        h.update(|app, _, _| assert!(!app.tasks.editing()));
    }
}

#[test]
fn repeated_subtasks_in_a_dirty_note_are_separate_undoable_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-end z");
    let draft = h.text();
    h.keys("cmd-alt-t");
    h.keys("home s");
    h.keys("o n e enter");
    let first = h.text();
    assert!(first.contains("- [ ] one"), "{first}");
    h.keys("t w o enter");
    assert!(h.text().contains("- [ ] one\n- [ ] two"));
    h.keys("escape escape");
    h.keys("cmd-z");
    assert_eq!(h.text(), first);
    h.keys("cmd-z");
    assert_eq!(h.text(), draft);
    assert_eq!(fs::read_to_string(path).unwrap(), START);
}

#[test]
fn search_reveals_subtasks_and_respects_collapse_until_the_query_changes() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", START);
    let mut h = board(dir.path());
    let expanded =
        |h: &mut Host| h.update(|app, _, _| app.tasks.subtasks_expanded(Path::new("A.md")));
    assert!(!expanded(&mut h));
    h.keys("cmd-f m i r");
    assert!(expanded(&mut h));
    h.keys("enter shift-s");
    assert!(!expanded(&mut h));
    h.keys("cmd-f cmd-a m i r r");
    assert!(expanded(&mut h));
    h.keys("escape");
    assert!(!expanded(&mut h));
    h.keys("home shift-s");
    h.keys("cmd-f m i r escape");
    assert!(expanded(&mut h));
}

#[test]
fn inline_priority_is_one_keyboard_stop_and_commits_the_selected_value() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = board(dir.path());
    h.keys("n");
    h.keys("s u r v e y tab tab tab");
    h.keys("right right");
    assert!(!dir.path().join("Tasks").exists());
    h.keys("enter");
    let source = fs::read_to_string(dir.path().join("Tasks/survey.md")).unwrap();
    assert!(source.contains("task-priority: medium"), "{source}");
    h.keys("n");
    // Step past Save, Cancel and the optional Add blocker disclosure.
    h.keys("r e a d shift-tab shift-tab shift-tab shift-tab home tab tab tab tab x enter");
    let source = fs::read_to_string(dir.path().join("Tasks/readx.md")).unwrap();
    assert!(source.contains("task-priority: high"), "{source}");
}

#[test]
fn folding_a_column_pauses_typing_and_restores_the_same_field_after_leaving_the_board() {
    use crate::standalone::tasks::note::Stage;
    let dir = tempfile::tempdir().unwrap();
    let mut h = board(dir.path());
    h.keys("n");
    h.keys("p l a n tab s");
    let toggle = |h: &mut Host| {
        h.update(|app, w, cx| app.toggle_task_column(Stage::Backlog, w, cx));
        h.draw();
    };
    toggle(&mut h);
    h.update(|app, w, _| assert!(!app.tasks.editing() && app.tasks.focus.is_focused(w)));
    h.keys("x escape");
    h.update(|app, _, _| assert!(!app.tasks.shown));
    assert!(!dir.path().join("Tasks").exists());
    h.keys("cmd-alt-t");
    toggle(&mut h);
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    h.keys("k y enter");
    let saved = fs::read_to_string(dir.path().join("Tasks/plan.md")).unwrap();
    assert!(saved.contains(r#"tags: ["sky"]"#), "{saved}");
}

#[test]
fn unfolding_beside_an_active_editor_keeps_focus_and_a_replaced_parent_cannot_take_a_subtask() {
    use crate::standalone::tasks::note::Stage;
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let mut h = board(dir.path());
    let toggle = |h: &mut Host| {
        h.update(|app, w, cx| app.toggle_task_column(Stage::Doing, w, cx));
        h.draw();
    };
    h.keys("home s");
    h.keys("s k y");
    toggle(&mut h);
    h.keys("n");
    h.keys("m a");
    toggle(&mut h);
    h.keys("p enter");
    assert!(dir.path().join("Tasks/map.md").is_file());
    assert_eq!(fs::read_to_string(&path).unwrap(), START);
    // The subtask is still parked on its parent. Fold and replace that file.
    h.keys("end s");
    toggle(&mut h);
    let replacement = START.replace("Check optics", "Visit hill");
    fs::write(&path, &replacement).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    toggle(&mut h);
    h.update(|app, _, _| assert!(app.tasks.inline_recovery()));
    h.keys("enter tab enter");
    h.update(|_, _, cx| {
        let copied = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(copied.contains("Subtask: sky"), "{copied}");
    });
    h.keys("escape");
    assert_eq!(fs::read_to_string(path).unwrap(), replacement);
}

#[test]
fn keyboard_actions_skip_disabled_add_and_keep_repeated_subtasks_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let mut h = board(dir.path());
    // Both empty editors wrap straight to Cancel without offering Add.
    for editor in ["n", "home s"] {
        h.keys(editor);
        h.keys("shift-tab space");
        h.update(|app, w, _| assert!(!app.tasks.editing() && app.tasks.focus.is_focused(w)));
    }
    // Title, tags, due date, priority and Add blocker precede Cancel and Save.
    h.keys("home e");
    h.keys("cmd-a m a p tab tab tab tab tab tab space");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains(r#"task-title: "map""#)
    );
    h.keys("home s");
    h.keys("o n e tab tab space");
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    h.keys("t w o shift-tab enter");
    h.keys("tab enter");
    h.update(|app, w, _| assert!(!app.tasks.editing() && app.tasks.focus.is_focused(w)));
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("- [ ] one\n- [ ] two"), "{saved}");
    assert!(!dir.path().join("Tasks").exists());
}

#[test]
fn the_drafts_menu_resumes_a_collapsed_column_and_reveals_its_project() {
    use crate::standalone::tasks::note::Stage;
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", START);
    put(
        dir.path(),
        "B.md",
        "---\ntype: task\ntask-project: Research\n---\n",
    );
    let mut h = board(dir.path());
    h.keys("n");
    h.keys("p l a n tab n i g h t");
    h.update(|app, w, cx| app.toggle_task_column(Stage::Backlog, w, cx));
    h.draw();
    h.keys("] shift-n");
    h.update(|app, _, _| {
        assert!(
            app.tasks
                .menu_row("plan, New task, Inbox, Backlog")
                .is_some()
        )
    });
    h.keys("escape");
    h.update(|app, _, _| assert!(!app.tasks.editing()));
    h.keys("shift-n enter");
    h.update(|app, _, _| {
        assert!(app.tasks.inline_form() && !app.tasks.inline_recovery());
    });
    // Returning through Drafts resumes Tags as well as a direct unfold.
    h.keys("end s shift-tab end s enter");
    let saved = fs::read_to_string(dir.path().join("Tasks/plans.md")).unwrap();
    assert!(saved.contains(r#"tags: ["nights"]"#), "{saved}");
    assert!(saved.contains(r#"task-project: "Inbox""#), "{saved}");
    assert_eq!(fs::read_to_string(dir.path().join("A.md")).unwrap(), START);
}

#[test]
fn resuming_an_edit_uses_the_configured_project_spelling_and_keeps_the_caret() {
    use crate::standalone::tasks::note::Stage;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let store = crate::standalone::explorer::Store::at(&dir.path().join("state"));
    put(
        &root,
        ".todo/taskboard.json",
        r#"{"projects":[{"name":"App","colorId":"indigo"},{"name":"App API","colorId":"amber"}]}"#,
    );
    let original = START.replace("type: task", "type: task\ntask-project: app");
    let path = put(&root, "A.md", &original);
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(&root);
    h.keys("cmd-alt-t");
    let project = |h: &mut Host| h.update(|app, _, _| app.explorer.task_preferences().project);
    for _ in 0..3 {
        if project(&mut h) == "App" {
            break;
        }
        h.keys("]");
    }
    assert_eq!(project(&mut h), "App");
    h.keys("home e tab tab tab tab space a p i left");
    h.update(|app, w, cx| app.toggle_task_column(Stage::Doing, w, cx));
    h.draw();
    h.keys("]");
    assert_ne!(project(&mut h), "App");
    h.keys("shift-n enter");
    assert_eq!(project(&mut h), "App");
    h.update(|app, _, _| assert!(app.tasks.inline_form() && !app.tasks.inline_recovery()));
    h.keys("x enter");
    let saved = fs::read_to_string(path).unwrap();
    assert!(saved.contains("task-blocked-by: \"apxi\""), "{saved}");
    assert!(saved.contains("task-title: Check optics\n"));
    assert!(saved.contains("task-project: app\n"));
}

#[test]
fn board_trash_releases_the_card_but_keeps_its_parked_draft_copy_only() {
    use crate::standalone::tasks::note::Stage;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let trash = dir.path().join("discarded");
    fs::create_dir(&trash).unwrap();
    let original = put(&root, "A.md", START);
    let mut h = board(&root);
    h.update(|app, _, _| {
        app.explorer
            .folder
            .as_ref()
            .unwrap()
            .task_trash
            .set(trash.clone())
            .unwrap();
    });
    h.keys("home s a p i");
    let toggle = |h: &mut Host| {
        h.update(|app, w, cx| app.toggle_task_column(Stage::Doing, w, cx));
        h.draw();
    };
    toggle(&mut h);
    h.keys("n");
    toggle(&mut h);
    h.keys("escape home shift-f10 up enter");
    h.answer("Move to Trash");
    assert!(!original.exists());
    assert_eq!(fs::read_to_string(trash.join("A.md")).unwrap(), START);
    fs::write(&original, START).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.keys("shift-n enter");
    h.update(|app, _, _| assert!(app.tasks.inline_recovery()));
    h.keys("cmd-enter tab enter");
    h.update(|_, _, cx| {
        let copied = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(copied.contains("Subtask: api"), "{copied}");
    });
    assert_eq!(fs::read_to_string(original).unwrap(), START);
}

#[test]
fn a_trashed_parent_does_not_give_its_subtask_draft_to_an_identical_replacement() {
    use crate::standalone::tasks::note::Stage;
    let dir = tempfile::tempdir().unwrap();
    let original = put(dir.path(), "A.md", START);
    let mut h = board(dir.path());
    h.keys("home s a p i");
    h.update(|app, w, cx| app.toggle_task_column(Stage::Doing, w, cx));
    h.draw();
    // Simulate the Files removal notification followed by immediate reuse
    // of the name before the next projection. Never touch system Trash.
    h.update(|app, w, cx| {
        app.tasks.remap_files(|_| None);
        app.refresh_tasks(w, cx);
    });
    h.draw();
    h.update(|app, w, cx| app.toggle_task_column(Stage::Doing, w, cx));
    h.draw();
    h.update(|app, _, _| assert!(app.tasks.inline_recovery()));
    h.keys("cmd-enter");
    assert_eq!(fs::read_to_string(original).unwrap(), START);
}

#[test]
fn a_parked_edit_follows_a_checked_files_rename_without_adopting_later_edits() {
    use crate::standalone::tasks::note::Stage;
    for changed in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let original = put(dir.path(), "A.md", START);
        let mut h = Host::new();
        h.choose(dir.path());
        h.open("A.md");
        h.keys("cmd-alt-t");
        h.keys("home e tab tab tab tab space a p i");
        h.update(|app, _, _| assert!(app.tasks.inline_form()));
        h.update(|app, w, cx| app.toggle_task_column(Stage::Doing, w, cx));
        h.draw();
        h.keys("escape ctrl-cmd-e f2");
        h.keys("l e n s enter");
        assert_eq!(h.current().unwrap(), Path::new("lens.md"));
        h.keys("escape");
        let moved = dir.path().join("lens.md");
        assert!(!original.exists());
        // Even a new copy at the old name is unrelated.
        fs::write(&original, START).unwrap();
        if changed {
            fs::write(&moved, format!("{START}External\n")).unwrap();
        }
        h.keys("cmd-alt-t");
        h.update(|app, w, cx| app.refresh_tasks(w, cx));
        h.draw();
        h.keys("shift-n enter");
        h.update(|app, _, _| {
            assert!(app.tasks.inline_form());
            assert_eq!(app.tasks.inline_recovery(), changed);
        });
        h.keys("cmd-enter");
        let saved = fs::read_to_string(moved).unwrap();
        assert_eq!(
            saved.contains("task-blocked-by: \"api\""),
            !changed,
            "{saved}"
        );
        assert_eq!(saved.contains("External"), changed);
        assert_eq!(fs::read_to_string(original).unwrap(), START);
    }
}

#[test]
fn the_drafts_menu_can_recover_an_edit_even_when_its_card_no_longer_exists() {
    use crate::standalone::tasks::note::Stage;
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    let mut h = board(dir.path());
    h.keys("home e");
    h.keys("cmd-a m a p");
    h.update(|app, w, cx| app.toggle_task_column(Stage::Doing, w, cx));
    h.draw();
    fs::remove_file(&path).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.keys("shift-n enter");
    h.update(|app, _, _| assert!(app.tasks.inline_form() && app.tasks.inline_recovery()));
    h.keys("cmd-enter tab enter");
    h.update(|app, _, cx| {
        assert!(app.tasks.inline_recovery());
        let copied = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(copied.contains(r#"task-title: "map""#), "{copied}");
    });
    assert!(!path.exists());
    h.keys("escape");
    h.update(|app, _, _| assert!(!app.tasks.editing()));
}

#[test]
fn disappearing_project_recovers_inline_and_only_reattaches_the_original_note() {
    let dir = tempfile::tempdir().unwrap();
    let original = START.replace("type: task", "type: task\ntask-project: Observatory");
    let path = put(dir.path(), "A.md", &original);
    let mut h = board(dir.path());
    h.keys("home e");
    // The watcher removes the only task in this project while Save is focused.
    h.keys("cmd-a m a p shift-tab");
    fs::remove_file(&path).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.update(|app, _, _| assert!(app.tasks.inline_form() && app.tasks.inline_recovery()));
    h.keys("enter cmd-enter tab enter");
    h.update(|app, _, cx| {
        let copied = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(copied.contains(r#"task-title: "map""#), "{copied}");
        assert!(app.tasks.inline_recovery());
    });
    assert!(!path.exists());
    let replacement = original.replace("Check optics", "Visit hill");
    fs::write(&path, &replacement).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.update(|app, _, _| assert!(app.tasks.inline_recovery()));
    h.keys("cmd-enter");
    assert_eq!(fs::read_to_string(&path).unwrap(), replacement);
    fs::write(&path, &original).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.update(|app, _, _| assert!(app.tasks.inline_form() && !app.tasks.inline_recovery()));
    h.keys("s enter");
    let saved = fs::read_to_string(path).unwrap();
    assert!(saved.contains(r#"task-title: "maps""#), "{saved}");
}

#[test]
fn disappearing_column_during_global_capture_never_redirects_the_board_draft() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(
        dir.path(),
        "A.md",
        "---\ntype: task\ntask-project: Observatory\n---\n",
    );
    let mut h = board(dir.path());
    h.keys("n");
    h.keys("p l a n tab s k y ctrl-cmd-t");
    h.update(|app, _, _| assert!(app.tasks.editing() && !app.tasks.inline_form()));
    let other = "---\ntype: task\ntask-project: Research\n---\n";
    fs::write(&path, other).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.keys("escape");
    h.update(|app, _, _| assert!(app.tasks.inline_form() && app.tasks.inline_recovery()));
    h.keys("enter cmd-enter tab space");
    h.update(|_, _, cx| {
        let copied = cx.read_from_clipboard().unwrap().text().unwrap();
        for field in [
            r#"task-title: "plan""#,
            r#"task-project: "Observatory""#,
            r#"tags: ["sky"]"#,
        ] {
            assert!(copied.contains(field), "{copied}");
        }
    });
    h.keys("tab enter");
    h.update(|app, w, _| assert!(!app.tasks.editing() && app.tasks.focus.is_focused(w)));
    assert_eq!(fs::read_to_string(&path).unwrap(), other);
    assert!(!dir.path().join("Tasks").exists());
}

#[test]
fn inline_write_failure_keeps_the_draft_until_retry() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let blocking_file = put(root, "Tasks", "blocking file");
    let mut h = board(root);
    h.keys("n");
    h.keys("s k y enter");
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    assert_eq!(fs::read_to_string(&blocking_file).unwrap(), "blocking file");
    fs::rename(blocking_file, root.join("Hold")).unwrap();
    h.keys("enter");
    h.update(|app, _, _| assert!(!app.tasks.editing()));
    assert!(root.join("Tasks/sky.md").is_file());
    assert_eq!(fs::read_dir(root.join("Tasks")).unwrap().count(), 1);
}

#[test]
fn watcher_moved_card_keeps_the_draft_and_original_snapshot_guard() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", START);
    // Keep Inbox selected when the edited note moves to another project.
    put(
        dir.path(),
        "Z.md",
        "---\ntype: task\ntask-stage: review\n---\nLater",
    );
    let mut h = board(dir.path());
    h.keys("home e");
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    // The disappearing picker must return focus to this draft.
    h.keys("cmd-a x tab alt-down");
    let changed = START.replace(
        "task-stage: doing",
        "task-stage: doing\ntask-project: Outside",
    );
    fs::write(&path, &changed).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    h.keys("enter");
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    h.keys("tab enter");
    h.update(|app, _, cx| {
        assert!(app.tasks.inline_form());
        let copied = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(copied.contains(r#"task-title: "x""#), "{copied}");
    });
    h.keys("escape");
    assert_eq!(fs::read_to_string(path).unwrap(), changed);
}

#[test]
fn a_deleted_parent_can_reappear_without_losing_or_redirecting_the_inline_subtask() {
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        ".todo/taskboard.json",
        r#"{"projects":[],"taskOrder":["A.md","B.md"]}"#,
    );
    let path = put(dir.path(), "A.md", START);
    let neighbor = put(
        dir.path(),
        "B.md",
        &START.replace("Check optics", "Visit hill"),
    );
    let mut h = board(dir.path());
    h.keys("home s");
    h.keys("f o c u s");
    fs::remove_file(&path).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.keys("enter tab enter");
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    assert!(!path.exists());
    assert!(
        !fs::read_to_string(&neighbor)
            .unwrap()
            .contains("- [ ] focus")
    );
    fs::write(&path, START).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.keys("enter");
    assert!(fs::read_to_string(&path).unwrap().contains("- [ ] focus"));
    assert!(
        !fs::read_to_string(neighbor)
            .unwrap()
            .contains("- [ ] focus")
    );
}

#[test]
fn an_early_board_request_waits_for_the_project_and_cannot_reopen_a_dismissed_board() {
    for cancel in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        put(
            dir.path(),
            "A.md",
            "---\ntype: task\ntask-project: Observatory\n---\n",
        );
        let mut h = Host::new();
        h.update(|app, _, _| app.explorer.live = false);
        h.choose(dir.path());
        h.update(|app, w, cx| {
            app.toggle_tasks(w, cx);
            app.new_board_task(w, cx);
            assert!(!app.tasks.editing());
            if cancel {
                app.toggle_tasks(w, cx);
            }
        });
        h.draw();
        h.update(|app, _, _| {
            assert_eq!(app.tasks.shown, !cancel);
            assert_eq!(app.tasks.inline_form(), !cancel);
        });
        if !cancel {
            h.keys("s k y enter");
            let note = fs::read_to_string(dir.path().join("Tasks/sky.md")).unwrap();
            assert!(note.contains("Observatory"), "{note}");
        }
    }
}

#[test]
fn global_capture_keeps_a_racing_layout_and_reports_partial_success_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "A.md", "---\ntype: task\n---\n");
    put(root, "B.md", "---\ntype: task\n---\n");
    let config = put(
        root,
        ".todo/taskboard.json",
        r#"{"projects":[],"taskOrder":["A.md","B.md"]}"#,
    );
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.live = false);
    h.choose(root);
    h.keys("ctrl-cmd-t");
    h.keys("t r a c k");
    let updated = r#"{"projects":[],"taskOrder":["B.md","A.md"]}"#;
    fs::write(&config, updated).unwrap();
    h.keys("enter");
    h.answer("OK");
    h.update(|app, _, _| assert!(!app.tasks.editing() && !app.tasks.shown));
    assert_eq!(fs::read_to_string(config).unwrap(), updated);
    assert!(root.join("Tasks/track.md").is_file());
    assert_eq!(fs::read_dir(root.join("Tasks")).unwrap().count(), 1);
}

#[test]
fn first_board_shortcut_continues_inline_after_selecting_a_workspace() {
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        "A.md",
        "---\ntype: task\ntask-project: Research\n---\n",
    );
    let mut h = Host::new();
    h.keys("cmd-alt-t");
    h.keys("n");
    h.cx.simulate_path_prompt_response(|_| None);
    h.draw();
    h.update(|app, w, _| {
        assert!(app.tasks.shown && !app.tasks.editing() && app.tasks.focus.is_focused(w));
    });
    h.keys("n");
    h.cx.simulate_path_prompt_response(|_| Some(vec![dir.path().to_owned()]));
    h.draw();
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    h.keys("m a p enter");
    let created = fs::read_to_string(dir.path().join("Tasks/map.md")).unwrap();
    assert!(created.contains(r#"task-project: "Research""#), "{created}");
    h.update(|app, w, _| {
        assert!(app.tasks.shown && !app.tasks.editing() && app.tasks.focus.is_focused(w));
    });
}

#[test]
fn global_capture_keeps_the_selected_board_project() {
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        "A.md",
        "---\ntype: task\ntask-project: Research\n---\n",
    );
    let mut h = board(dir.path());
    h.keys("home ctrl-cmd-t");
    h.keys("m a p enter");
    let created = fs::read_to_string(dir.path().join("Tasks/map.md")).unwrap();
    assert!(created.contains(r#"task-project: "Inbox""#), "{created}");
    h.update(|app, w, _| {
        assert!(app.tasks.shown && !app.tasks.editing() && app.tasks.focus.is_focused(w));
    });
    h.keys("home enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("A.md")));
}
