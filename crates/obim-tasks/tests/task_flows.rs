//! Drive tasks through the public API without a window or a file system.
use obim_core::Session;
use obim_tasks::{
    board::{Dependencies, Layout, LayoutChange, OrderEdit, PendingLayout},
    note::{self, Change, Key, Status, TaskNote},
    undo::TaskUndo,
};
use std::{path::Path, sync::Arc, time::UNIX_EPOCH};

const OPEN: &str = "---\ntype: task\ntask-status: open\ntask-title: Review\n---\nBody\n";

#[test]
fn only_single_field_changes_offer_an_exact_non_chaining_inverse() {
    let before = note::parse(Path::new("Task.md").into(), OPEN, UNIX_EPOCH).unwrap();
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
        let saved = TaskUndo::capture(&before, &change, OPEN, &written, UNIX_EPOCH).unwrap();
        let (after, inverse, _) = saved.into_change();
        let restored = inverse.apply(&after, &written, today).unwrap();
        assert_eq!(restored, OPEN);
        assert!(
            inverse
                .apply(&task("Copy.md", &written), &written, today)
                .is_err()
        );
        let newer = format!("{written}x");
        assert!(
            inverse
                .apply(&task("Task.md", &newer), &newer, today)
                .is_err()
        );
        assert!(TaskUndo::capture(&after, &inverse, &written, &restored, UNIX_EPOCH).is_none());
        assert!(
            inverse
                .apply(&after, &format!("{written}x"), today)
                .is_err()
        );
    }
    fields.project = "Other".into();
    let change = Change::Fields(fields);
    let written = change.apply(&before, OPEN, today).unwrap();
    assert!(TaskUndo::capture(&before, &change, OPEN, &written, UNIX_EPOCH).is_none());
}

fn key(path: &str) -> Key {
    Path::new(path).into()
}

fn task(path: &str, source: &str) -> TaskNote {
    note::parse(key(path), source, UNIX_EPOCH).unwrap()
}

#[test]
fn edits_keep_the_file_and_authored_markdown_across_editor_revisions() {
    let day = note::date("2028-02-29").unwrap();
    let mut fields = note::Fields::new("Studio");
    fields.title = "Résumé.KNAP".into();
    let names = note::filenames(&fields.title).take(2).collect::<Vec<_>>();
    assert_eq!(names, ["Résumé.KNAP task.md", "Résumé.KNAP task 1.md"]);
    let path = &names[1];
    let body = "- [ ] Sign ☕\n\nβήτα\n";
    let original = note::create(&fields, body, day)
        .unwrap()
        .replace("type: task", "type: task\ncustom: '📎' # keep this")
        .replace('\n', "\r\n");
    let mut editor = Session::new("draft".into(), &original);
    let initial = editor.snapshot().revision;
    let before = task(path, &original);
    assert_eq!(before.created, Some(day));
    fields.title = "Résumés 🖋".into();
    let renamed = Change::Fields(fields)
        .apply(&before, &original, day)
        .unwrap();
    let edit = note::source_edit(&original, &renamed);
    assert!(edit.range.end.0 < original.find("- [ ]").unwrap());
    editor.apply_host_edits(initial, vec![edit]).unwrap();
    let snapshot = editor.snapshot();
    assert_eq!(snapshot.text().to_string(), renamed);
    let current = task(path, &renamed);
    assert_eq!(current.path, before.path);
    assert_eq!(current.fields.title, "Résumés 🖋");
    assert!(Change::Toggle(0).apply(&before, &renamed, day).is_err());
    let checked = Change::Toggle(0).apply(&current, &renamed, day).unwrap();
    assert!(
        editor
            .apply_host_edits(initial, vec![note::source_edit(&renamed, &checked)])
            .is_err()
    );
    editor
        .apply_host_edits(
            snapshot.revision,
            vec![note::source_edit(&renamed, &checked)],
        )
        .unwrap();
    assert_eq!(editor.snapshot().text().to_string(), checked);
    assert_eq!(checked, renamed.replace("[ ]", "[x]"));
    assert!(checked.contains("custom: '📎' # keep this\r\n"));
    assert!(checked.ends_with("- [x] Sign ☕\r\n\r\nβήτα\r\n"));
}

#[test]
fn lifecycle_and_merge_validation_use_the_supplied_date() {
    let today = note::date("2030-01-01").unwrap();
    let mut done = OPEN.replace("status: open", "status: done");
    let status = Some("task-status");
    note::sync_lifecycle(OPEN, &mut done, status, status, today).unwrap();
    let after = task("Review.md", &done);
    assert_eq!(after.closed, Some(today));
    assert!(note::valid_merge(
        &after.path,
        OPEN,
        &done.replace("Body", "New body")
    ));
    for bad in [
        done.replace("status: done", "status: open"),
        done.replace("Review", "["),
        "Body only".to_owned(),
    ] {
        assert!(!note::valid_merge(&after.path, OPEN, &bad));
    }
    let mut reopened = done.replace("status: done", "status: open");
    note::sync_lifecycle(&done, &mut reopened, status, status, today).unwrap();
    assert_eq!(reopened, OPEN);
}

#[test]
fn undo_rechecks_an_edge_against_other_notes_even_if_its_source_did_not_change() {
    let a = "203272e3-5da4-4a56-83ca-db059305691a";
    let b = "1411cae1-9e97-4ec1-83f8-c34bf5707631";
    let original = OPEN.replace(
        "type: task",
        &format!("type: task\nobim-task-id: {a}\ntask-depends-on: {b}"),
    );
    let before = task("Review.md", &original);
    let mut fields = before.fields.clone();
    fields.dependencies.clear();
    let change = Change::Fields(fields);
    let written = change
        .apply(&before, &original, note::date("2026-03-01").unwrap())
        .unwrap();
    assert!(TaskUndo::capture(&before, &change, OPEN, &written, UNIX_EPOCH).is_none());
    let saved = TaskUndo::capture(&before, &change, &original, &written, UNIX_EPOCH).unwrap();
    assert!(saved.restores_links());
    let target = OPEN.replace("type: task", &format!("type: task\nobim-task-id: {b}"));
    let b1 = Arc::new(task("Before.md", &target));
    saved
        .check_dependencies(&Dependencies::new(std::slice::from_ref(&b1)))
        .unwrap();
    let b2 = Arc::new(task("Copy.md", &target));
    assert!(
        saved
            .check_dependencies(&Dependencies::new(&[b1, b2]))
            .is_err()
    );
    let cycle = target.replace("type: task", &format!("type: task\ntask-depends-on: {a}"));
    assert!(
        saved
            .check_dependencies(&Dependencies::new(&[Arc::new(task("Before.md", &cycle))]))
            .is_err()
    );
}

#[test]
fn a_recovered_completion_only_unpins_its_own_saved_note() {
    let done = OPEN.replace("status: open", "status: done");
    let after = task("Review.md", &done);
    let unpin = |name| LayoutChange {
        pin: Some((key(name), false)),
        ..Default::default()
    };
    assert!(PendingLayout::capture(&after, unpin("Other.md")).is_none());
    assert!(PendingLayout::capture(&task("Review.md", OPEN), unpin("Review.md")).is_none());
    let pending = PendingLayout::capture(&after, unpin("Review.md")).unwrap();
    let bytes = serde_json::to_vec(&pending).unwrap();
    let pending: PendingLayout = serde_json::from_slice(&bytes).unwrap();
    assert!(pending.valid());
    assert!(!pending.matches(OPEN));
    let change = pending
        .into_change(&done.replace("Body", "Updated"))
        .unwrap();
    let original = Layout::decode(Some(
        br#"{"projects":[],"pinnedTasks":["Other.md","Review.md"]}"#,
    ))
    .unwrap();
    let removed = original.removed_pin(&change).unwrap().unwrap();
    let bytes = original.edited(change).unwrap().unwrap();
    let layout = Layout::decode(Some(&bytes)).unwrap();
    assert!(layout.pins.contains(&key("Other.md")));
    assert!(!layout.pins.contains(&after.path));
    let restored = layout.restore_pin(removed).unwrap().unwrap();
    assert_eq!(Layout::decode(Some(&restored)).unwrap().pins, original.pins);

    let mut unsafe_journal =
        serde_json::to_value(PendingLayout::capture(&after, unpin("Review.md")).unwrap()).unwrap();
    unsafe_journal["path"] = "../Elsewhere.md".into();
    let invalid: PendingLayout = serde_json::from_value(unsafe_journal).unwrap();
    assert!(!invalid.valid());
    assert!(invalid.into_change(&done).is_none());
}

#[test]
fn draft_order_follows_a_move_and_project_rename_but_never_overwrites_a_new_order() {
    let before = task("A.md", OPEN);
    let mut pending = PendingLayout::capture(
        &before,
        LayoutChange {
            order: Some(OrderEdit {
                original: vec![key("A.md"), key("B.md")],
                next: vec![key("B.md"), key("A.md")],
            }),
            ..Default::default()
        },
    )
    .unwrap();
    pending.follow_project(&before, Some("Work"));
    assert!(pending.remap(|path| Some(if *path == before.path {
        key("new/A.md")
    } else {
        path.clone()
    })));
    assert_eq!(pending.path(), &key("new/A.md"));
    assert!(!pending.matches(OPEN));
    let saved = OPEN.replace("type: task", "type: task\ntask-project: Work");
    let change = pending.clone().into_change(&saved).unwrap();
    let order = change.order.as_ref().unwrap();
    assert_eq!(order.original, [key("new/A.md"), key("B.md")]);
    assert_eq!(order.next, [key("B.md"), key("new/A.md")]);
    let other = Layout::decode(Some(
        br#"{"projects":[],"taskOrder":["B.md","new/A.md","C.md"]}"#,
    ))
    .unwrap();
    assert!(other.edited(change).is_err());
    assert!(!pending.remap(|_| None));
}

#[test]
fn live_snapshots_replace_disk_tasks_even_when_the_last_draft_is_plain_or_too_large() {
    let saved = Arc::new(task("Saved.md", OPEN));
    let untouched = Arc::new(task("Untouched.md", OPEN));
    let large = Arc::new(task("Large.md", OPEN));
    let source = OPEN.replace("status: open", "status: done").replace(
        "type: task",
        &format!("type: task\ncustom: {}", "ø".repeat(900)),
    );
    let snapshot = |text: &str| Session::new("draft".into(), text).snapshot();
    let done = snapshot(&source);
    let oversize = snapshot(&format!("{OPEN}{}", "x".repeat(note::MAX_BYTES)));
    assert_eq!(note::snapshot_status(&done), Some(Status::Done));
    assert_eq!(note::snapshot_status(&oversize), None);
    let live = note::with_drafts(
        &[saved.clone(), untouched.clone(), large.clone()],
        [
            (saved.path.clone(), done.clone(), UNIX_EPOCH),
            (key("New.md"), done.clone(), UNIX_EPOCH),
            (key("Recipe.knap.md"), done, UNIX_EPOCH),
            (large.path.clone(), oversize, UNIX_EPOCH),
            (saved.path.clone(), snapshot("Plain note"), UNIX_EPOCH),
        ],
    );
    assert_eq!(live.len(), 2);
    assert_eq!(live[0].path, key("New.md"));
    assert_eq!(live[0].status, Status::Done);
    assert!(Arc::ptr_eq(&live[1], &untouched));
}

#[test]
fn an_invalid_cached_checkbox_offset_cannot_address_an_unrelated_character() {
    let source = format!("{OPEN}- [ ] Done\n");
    let today = note::date("2028-02-29").unwrap();
    let mut before = task("Review.md", &source);
    before.checks[0].checked = true;
    assert!(Change::Toggle(0).apply(&before, &source, today).is_err());
    before.checks[0].at = usize::MAX;
    assert!(Change::Toggle(0).apply(&before, &source, today).is_err());
}
