use super::*;
use serde_json::{Value, json};

const START: &str = "---\ntype: task\ntask-title: Check optics\ntask-stage: doing\n---\n\nBody";
const PINNED: &str = r#"{"projects":[],"pinnedTasks":["A.md"]}"#;

fn layout(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join(".todo/taskboard.json")).unwrap()).unwrap()
}

fn complete(h: &mut Host) {
    h.keys("cmd-end x cmd-alt-t");
    h.keys("home cmd-enter escape");
    assert!(h.text().contains("task-status: done"));
}

#[test]
fn recovered_completion_removes_its_pin_only_on_save_in_the_original_workspace() {
    let (dir, root, prefs, store) = script();
    let path = put(&root, "A.md", START);
    put(&root, ".todo/taskboard.json", PINNED);
    let other = dir.path().join("other");
    put(&other, "A.md", START);
    put(&other, ".todo/taskboard.json", PINNED);
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.mirror();
    complete(&mut h);
    let changed = h.text();
    h.persist();
    drop(h);

    let mut h = Host::restart(&root, &store);
    h.same_note(&changed, true);
    h.switch_to(Some(&other));
    h.answer("Keep Drafts and Switch");
    h.open("A.md");
    h.keys("cmd-end y cmd-s");
    assert_eq!(layout(&other)["pinnedTasks"], json!(["A.md"]));
    h.switch_to(Some(&root));
    h.same_note(&changed, true);
    assert_eq!(fs::read_to_string(&path).unwrap(), START);
    assert_eq!(layout(&root)["pinnedTasks"], json!(["A.md"]));
    assert_eq!(drafts(&prefs).len(), 1);
    h.keys("ctrl-tab cmd-s");
    h.same_note(&changed, false);
    assert_eq!(fs::read_to_string(path).unwrap(), changed);
    assert_eq!(layout(&root)["pinnedTasks"], json!([]));
    assert!(drafts(&prefs).is_empty());
}

#[test]
fn recovered_stage_move_keeps_manual_order_and_checks_the_original_sequence() {
    for changed in [false, true] {
        let (_dir, root, _prefs, store) = script();
        let path = put(&root, "A.md", START);
        put(&root, "B.md", &START.replace("doing", "review"));
        // A valid order can exceed the journal's normal 256 KiB header budget.
        let mut order = vec!["B.md".to_string(), "A.md".to_string()];
        order.extend((0..10000).map(|i| format!("Unlisted/Observation {i:05}.md")));
        let before = json!({"projects": [], "taskOrder": order}).to_string();
        assert!(before.len() > 256 * 1024);
        let config = put(&root, ".todo/taskboard.json", &before);
        let mut h = Host::restart(&root, &store);
        h.open("A.md");
        h.keys("cmd-end x cmd-alt-t");
        h.keys("home shift-f10 end up enter down down enter");
        h.keys("escape");
        assert!(h.text().contains("task-stage: review"));
        h.persist();
        drop(h);
        if changed {
            order.insert(1, "C.md".to_string());
        }
        fs::write(
            &config,
            json!({"projects": [], "taskOrder": order, "other": 42}).to_string(),
        )
        .unwrap();
        let mut h = Host::restart(&root, &store);
        assert!(h.text().contains("task-stage: review"));
        assert!(layout(&root)["taskOrder"] == json!(order));
        assert_eq!(fs::read_to_string(&path).unwrap(), START);
        h.keys("cmd-s");
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("task-stage: review")
        );
        if changed {
            h.answer("OK");
        } else {
            order.swap(0, 1);
        }
        assert!(layout(&root)["taskOrder"] == json!(order));
        assert_eq!(layout(&root)["other"], 42);
    }
}

#[test]
fn recovered_unpin_never_follows_undo_discard_conflict_or_save_as() {
    for action in ["undo", "discard", "conflict", "save as"] {
        let (_dir, root, prefs, store) = script();
        let path = put(&root, "A.md", START);
        put(&root, ".todo/taskboard.json", PINNED);
        let mut h = Host::restart(&root, &store);
        h.open("A.md");
        complete(&mut h);
        let changed = h.text();
        if action == "undo" {
            h.keys("cmd-z");
        }
        h.persist();
        drop(h);
        if action == "conflict" {
            fs::write(&path, "outside change").unwrap();
        }
        let mut h = Host::restart(&root, &store);
        match action {
            "undo" => {
                assert!(!h.text().contains("task-status: done"));
                h.keys("cmd-s");
                assert_eq!(fs::read_to_string(path).unwrap(), format!("{START}x"));
            }
            "discard" => {
                h.keys("cmd-w");
                h.answer("Discard");
                h.open("A.md");
                assert_eq!(h.text(), START);
            }
            "conflict" => {
                h.keys("cmd-s");
                h.update(|app, w, cx| {
                    app.resolve_review(crate::standalone::external::Choice::Keep, w, cx)
                });
                h.draw();
                h.answer("Keep My Edits");
                assert_eq!(fs::read_to_string(path).unwrap(), changed);
            }
            _ => {
                let copy = root.join("Copy.md");
                h.keys("cmd-shift-s");
                h.cx.simulate_new_path_selection(|_| Some(copy.clone()));
                h.draw();
                assert_eq!(fs::read_to_string(copy).unwrap(), changed);
                assert_eq!(fs::read_to_string(path).unwrap(), START);
            }
        }
        assert_eq!(layout(&root)["pinnedTasks"], json!(["A.md"]), "{action}");
        assert!(drafts(&prefs).is_empty());
    }
}

#[test]
fn reopening_a_recovered_task_from_a_parked_form_cancels_the_pending_unpin() {
    let (_dir, root, prefs, store) = script();
    let task = put(&root, "A.md", START);
    put(&root, ".todo/taskboard.json", PINNED);
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    complete(&mut h);
    h.persist();
    drop(h);

    let mut h = Host::restart(&root, &store);
    h.another("B.md");
    h.keys("ctrl-shift-tab");
    assert!(h.text().contains("task-closed:"));
    h.update(|app, w, cx| app.edit_property(Some("task-status"), w, cx));
    h.draw();
    h.keys("o p e n ctrl-tab");
    assert_eq!(h.text(), "next");
    h.keys("ctrl-shift-tab");
    assert!(h.text().contains("task-closed:"));
    h.keys("enter cmd-s");
    let saved = fs::read_to_string(task).unwrap();
    assert!(saved.ends_with("Bodyx") && !saved.contains("task-closed"));
    assert_eq!(layout(&root)["pinnedTasks"], json!(["A.md"]));
    assert!(drafts(&prefs).is_empty());
}

#[test]
fn saving_a_recovered_task_keeps_the_pdf_comment_in_the_same_checkpoint() {
    let (_dir, root, prefs, store) = script();
    let task = put(&root, "A.md", START);
    put(&root, ".todo/taskboard.json", PINNED);
    let pdf = root.join("Paper.pdf");
    let original = crate::standalone::pdf::fixture::document("Article", 2, false);
    fs::write(&pdf, &original).unwrap();
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    complete(&mut h);
    h.another("Paper.pdf");
    h.update(|app, w, cx| {
        app.stage_comment("private observation", w, cx);
    });
    h.persist();
    drop(h);
    assert_eq!(fs::read_to_string(&task).unwrap(), START);
    let session = fs::read_to_string(session_file(&prefs, &root)).unwrap();
    assert!(!session.contains("private observation") && !session.contains("Bodyx"));

    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    assert!(h.text().contains("task-status: done") && h.text().ends_with("Bodyx"));
    h.keys("cmd-s");
    h.persist();
    drop(h);
    let saved = fs::read_to_string(task).unwrap();
    assert!(saved.contains("task-status: done") && saved.ends_with("Bodyx"));
    assert_eq!(layout(&root)["pinnedTasks"], json!([]));

    let mut h = Host::restart(&root, &store);
    h.open("Paper.pdf");
    h.update(|app, _, cx| {
        assert!(app.pdf.draft(app.editor.entity_id(), cx).is_some());
    });
    assert_eq!(fs::read(&pdf).unwrap(), original);
    h.keys("cmd-w");
    h.answer("Discard Comment");
    h.persist();
    drop(h);
    assert!(drafts(&prefs).is_empty());
}

#[test]
fn quick_open_uses_the_recovered_task_for_filtering_and_yaml_navigation() {
    let (_dir, root, prefs, store) = script();
    let initial = format!(
        "---\ntype: task\n# {}\ntask-status: open\ntask-title: Vermilion\n---\nBody",
        "x".repeat(17_000)
    );
    let path = put(&root, "A.md", &initial);
    put(&root, ".todo/taskboard.json", PINNED);
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    complete(&mut h);
    let completed = h.text();
    h.persist();
    drop(h);

    let mut h = Host::restart(&root, &store);
    h.another("B.md");
    h.keys("cmd-p v e r m i l i o n");
    h.search_delay();
    assert_eq!(h.matches(), ["A.md"]);
    let toggle = |h: &mut Host| {
        h.update(|app, w, cx| app.filter_search(None, w, cx));
        h.draw();
        h.search_delay();
    };
    toggle(&mut h);
    assert!(
        h.matches().is_empty(),
        "the recovered completion overrides the open task on disk"
    );
    toggle(&mut h);
    assert_eq!(h.matches(), ["A.md"]);
    h.keys("enter");
    assert_eq!(h.text(), completed);
    h.keys("cmd-f cmd-a v e r m i l i o n enter");
    let range = h.update(|app, _, cx| app.editor.read(cx).input.range());
    assert_eq!(&completed[range], "Vermilion");
    assert_eq!(fs::read_to_string(&path).unwrap(), initial);
    assert_eq!(layout(&root)["pinnedTasks"], json!(["A.md"]));
    h.keys("escape cmd-s");
    assert_eq!(fs::read_to_string(path).unwrap(), completed);
    assert_eq!(layout(&root)["pinnedTasks"], json!([]));
    assert!(drafts(&prefs).is_empty());
}
