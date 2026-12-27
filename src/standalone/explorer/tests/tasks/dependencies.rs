//! Interact through GPUI key routes and read the actual Markdown back.
use super::*;
use crate::standalone::tasks::note;
use std::time::SystemTime;

const SOURCE: &str =
    "---\ntype: task\ntask-title: Release\ncustom: {lead: Léa} # keep\n---\n\nDo not change.\n";
const OTHER: &str = "---\r\ntype: task\r\ntask-project: Mobile\r\ntask-title: Review\r\nx: 'keep' # comment\r\n---\r\n\r\n- [ ] Verify\r\n";

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn task(path: &Path) -> note::TaskNote {
    note::parse(path.into(), &read(path), SystemTime::UNIX_EPOCH).unwrap()
}

fn fixture(root: &Path) -> Host {
    put(root, "A.md", SOURCE);
    put(root, "Mobile/Review.md", OTHER);
    put(root, "Other/Review.md", &OTHER.replace("Mobile", "Other"));
    let mut h = Host::new();
    let store = crate::standalone::explorer::Store::at(&root.join(".test-settings"));
    h.update(|app, _, _| {
        app.explorer.configure(store.clone(), &store.layout());
        app.explorer.live = false;
    });
    h.choose(root);
    h
}

fn select_mobile(h: &mut Host) {
    h.keys("home e tab tab tab tab space");
    h.keys("tab space");
    h.keys("m o b i l e enter");
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
}

#[test]
fn dependency_picker_cancellation_is_side_effect_free_and_undo_preserves_target_identity() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut h = fixture(root);
    let source = root.join("A.md");
    let target = root.join("Mobile/Review.md");
    h.keys("cmd-alt-t");
    select_mobile(&mut h);
    h.keys("escape");
    assert_eq!(read(&source), SOURCE);
    assert_eq!(read(&target), OTHER);

    select_mobile(&mut h);
    h.keys("cmd-enter");
    h.update(|app, _, _| assert!(!app.tasks.editing()));
    let linked = task(&target).id.expect("new target identity");
    assert_eq!(task(&source).fields.dependencies, [linked]);
    assert_eq!(task(&source).id, None);
    assert!(task(&root.join("Other/Review.md")).id.is_none());
    let annotated = read(&target);
    assert!(annotated.contains("x: 'keep' # comment\r\n"));
    assert!(annotated.ends_with("---\r\n\r\n- [ ] Verify\r\n"));
    h.keys("u");
    assert_eq!(read(&source), SOURCE);
    assert_eq!(read(&target), annotated);

    select_mobile(&mut h);
    h.keys("cmd-enter");
    assert_eq!(task(&source).fields.dependencies, [linked]);
    let saved = read(&source);
    h.keys("home e tab tab tab tab tab tab space cmd-enter");
    assert!(!read(&source).contains("task-depends-on"));
    h.keys("u");
    assert_eq!(read(&source), saved);
    assert_eq!(read(&target), annotated);
}

#[test]
fn dependency_completion_reopening_and_chained_visits_keep_the_original_board() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut h = fixture(root);
    h.keys("cmd-alt-t");
    select_mobile(&mut h);
    h.keys("cmd-enter");
    let saved = read(&root.join("A.md"));
    // The default project is implicit until the first project selection.
    // Exercise a real saved origin rather than the empty initial preference.
    h.keys("] [");
    let original_project = h.update(|app, _, _| app.explorer.task_preferences().project);
    assert_eq!(original_project, "Inbox");
    h.keys("home shift-f10");
    h.update(|app, _, _| assert!(app.tasks.menu_row("Blocked by").is_some()));
    h.keys("down down down down down right enter");
    h.update(|app, _, _| {
        assert_eq!(
            app.tasks.cursor.as_deref(),
            Some(Path::new("Mobile/Review.md"))
        );
        assert_eq!(app.explorer.task_preferences().project, original_project);
    });
    h.keys("shift-f10");
    h.update(|app, _, _| assert!(app.tasks.menu_row("Blocks").is_some()));
    h.keys("down down down down down right enter");
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("A.md"))));
    h.keys("escape shift-a b");
    h.update(|app, _, _| assert_eq!(app.tasks.insight_file_count(), 1));
    h.keys("home enter shift-f10 down down down down down right enter");
    h.keys("cmd-enter");
    assert_eq!(
        task(&root.join("Mobile/Review.md")).status,
        note::Status::Done
    );
    h.update(|app, _, _| assert_eq!(app.tasks.insight_file_count(), 0));
    h.keys("cmd-enter");
    h.update(|app, _, _| assert_eq!(app.tasks.insight_file_count(), 1));
    assert_eq!(read(&root.join("A.md")), saved);
    h.keys("escape");
    h.update(|app, w, _| {
        assert!(app.tasks.focus.is_focused(w));
        assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("A.md")));
    });
}

#[test]
fn dependency_creation_from_actions_in_a_note_restores_the_live_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let plan = put(root, "Plan.md", "Wait for QA");
    let mut h = fixture(root);
    h.open("Plan.md");
    h.keys("cmd-end space o k cmd-a");
    h.keys("cmd-shift-p n e w space t a s k enter");
    // Include the selection. Walk through Notes, Tags, Due, Priority
    // and Project before opening More options, then Stage and Add blocker.
    h.keys("s h i p tab space tab tab tab tab tab tab space");
    h.keys("tab tab space tab space m o b i l e enter cmd-enter");
    let created = root.join("Tasks/ship.md");
    let prerequisite = task(&root.join("Mobile/Review.md")).id.unwrap();
    assert_eq!(task(&created).fields.dependencies, [prerequisite]);
    let text = read(&created);
    assert!(
        text.contains("Wait for QA ok") && text.contains("Plan.md"),
        "{text}"
    );
    assert_eq!(read(&plan), "Wait for QA");
    assert_eq!(h.text(), "Wait for QA ok");
    h.update(|app, w, cx| {
        assert!(!app.tasks.shown && !app.tasks.editing());
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(
            editor.input.session.selection().bytes(),
            0.."Wait for QA ok".len()
        );
    });
}

#[test]
fn dependency_picker_rechecks_the_current_search_after_a_folder_scan() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut h = fixture(root);
    h.keys("cmd-alt-t");
    h.keys("home e tab tab tab tab space tab space d e s i g n");
    let added = put(root, "Fresh.md", &OTHER.replace("Mobile", "Design"));
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.keys("enter cmd-enter");
    assert_eq!(
        task(&root.join("A.md")).fields.dependencies,
        [task(&added).id.expect("newly scanned task selected")]
    );
    assert_eq!(read(&root.join("Mobile/Review.md")), OTHER);
}

#[test]
fn dependency_visits_follow_a_rename_and_open_cancelled_work_in_its_note() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut h = fixture(root);
    h.keys("cmd-alt-t");
    select_mobile(&mut h);
    h.keys("cmd-enter");
    let original = read(&root.join("A.md"));
    let new = root.join("Renamed.md");
    fs::rename(root.join("Mobile/Review.md"), &new).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.keys("home shift-f10 down down down down down right enter");
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Renamed.md"))));
    h.keys("escape");
    let cancelled = read(&new).replace("type: task", "type: task\r\ntask-status: cancelled");
    fs::write(&new, &cancelled).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.keys("home shift-f10 down down down down down right enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("Renamed.md")));
    assert_eq!(read(&root.join("A.md")), original);
    assert_eq!(read(&new), cancelled);
}

#[test]
fn dependency_save_failure_with_hidden_links_keeps_the_form_keyboard_accessible() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut h = fixture(root);
    h.keys("cmd-alt-t");
    select_mobile(&mut h);
    h.keys("tab tab space");
    let target = root.join("Mobile/Review.md");
    let external = format!("{OTHER}Changed externally\r\n");
    fs::write(&target, &external).unwrap();
    h.keys("cmd-enter");
    h.update(|app, _, _| assert!(app.tasks.editing() && !app.busy));
    h.keys("escape");
    h.update(|app, w, _| assert!(!app.tasks.editing() && app.tasks.focus.is_focused(w)));
    assert_eq!(read(&root.join("A.md")), SOURCE);
    assert_eq!(read(&target), external);
}

#[test]
fn dependency_save_preflights_every_target_and_the_source_before_adding_ids() {
    for changed in ["A.md", "Other/Review.md"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut h = fixture(root);
        h.keys("cmd-alt-t");
        select_mobile(&mut h);
        h.keys("space o t h e r enter");
        let external = format!("{}Third party update\n", read(&root.join(changed)));
        fs::write(root.join(changed), &external).unwrap();
        h.keys("cmd-enter");
        h.update(|app, _, _| assert!(app.tasks.editing() && !app.busy));
        assert_eq!(read(&root.join("Mobile/Review.md")), OTHER);
        assert_eq!(read(&root.join(changed)), external);
        assert!(!read(&root.join("A.md")).contains("task-depends-on"));
    }
}

#[test]
fn dependency_undo_cannot_reintroduce_a_cycle_after_an_external_edit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = uuid::Uuid::new_v4();
    let b = uuid::Uuid::new_v4();
    let source = put(
        root,
        "A.md",
        &SOURCE.replace(
            "type: task",
            &format!("type: task\nobim-task-id: {a}\ntask-depends-on: [{b}]"),
        ),
    );
    let prerequisite = OTHER.replace("type: task", &format!("type: task\r\nobim-task-id: {b}"));
    let target = put(root, "B.md", &prerequisite);
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.live = false);
    h.choose(root);
    h.keys("cmd-alt-t");
    h.keys("home e tab tab tab tab tab tab space cmd-enter");
    let unlinked = read(&source);
    assert!(task(&source).fields.dependencies.is_empty());
    let external = prerequisite.replace(
        "type: task",
        &format!("type: task\r\ntask-depends-on: [{a}]"),
    );
    fs::write(&target, &external).unwrap();
    h.keys("u");
    h.update(|app, _, _| assert!(!app.busy));
    assert_eq!(read(&source), unlinked);
    assert_eq!(read(&target), external);
}

#[test]
fn dependency_cycle_is_refused_and_the_reason_survives() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = uuid::Uuid::new_v4();
    let before = SOURCE.replace("type: task", &format!("type: task\nobim-task-id: {id}"));
    let blocked = OTHER.replace(
        "type: task",
        &format!("type: task\r\ntask-depends-on: [{id}]"),
    );
    let source = put(root, "A.md", &before);
    let target = put(root, "Review.md", &blocked);
    let mut h = Host::new();
    h.choose(root);
    h.keys("cmd-alt-t");
    h.keys("home e tab tab tab tab space");
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    h.keys("p r tab space");
    h.keys("m o b i l e enter");
    h.keys("cmd-enter");
    assert_eq!(read(&target), blocked);
    assert_eq!(task(&source).fields.blocked_by.as_deref(), Some("pr"));
    assert!(task(&source).fields.dependencies.is_empty());
}

#[test]
fn dependency_open_note_uses_the_host_edit_and_never_publishes_an_unsaved_target() {
    for dirty in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut h = fixture(root);
        let file = root.join("Mobile/Review.md");
        h.open("Mobile/Review.md");
        if dirty {
            h.keys("cmd-end x");
        }
        let before = h.text();
        h.keys("cmd-alt-t");
        select_mobile(&mut h);
        h.keys("cmd-enter");
        if dirty {
            h.update(|app, _, _| assert!(app.tasks.editing()));
            assert_eq!(read(&file), OTHER);
            assert_eq!(h.text(), before);
            assert_eq!(read(&root.join("A.md")), SOURCE);
        } else {
            h.update(|app, _, _| assert!(!app.tasks.editing()));
            assert!(task(&file).id.is_some());
            assert_eq!(h.text(), read(&file));
            h.keys("escape cmd-z");
            assert_eq!(h.text(), before);
        }
    }
}
