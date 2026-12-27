use super::*;
use serde_json::json;
use std::path::Path;

const TASK: &str = "da89dcad-556b-4ce2-a8f2-527c93d2ccef";

fn row(id: &str, title: &str) -> Value {
    json!({
        "id": id, "externalId": format!("external-{id}"), "revision": "1",
        "title": title, "createdAt": "2026-03-15T12:15:10.000Z",
        "calendarId": "list", "sectionId": "new", "completed": false,
        "tags": [], "notes": "edited in Apple"
    })
}

fn decode(list: &model::List, rows: Vec<Value>) -> Snapshot {
    Snapshot::decode(
        &json!({"sectionSnapshot": {
            "list": list, "metadataRevision": "A",
            "sections": [{"id": "new", "title": "Research"}],
            "reminders": rows
        }}),
        list,
    )
    .unwrap()
}

fn fixture() -> (Connection, Snapshot) {
    let list = model::List {
        id: "list".into(),
        title: "Work".into(),
        source_id: "account".into(),
        source_title: "Personal".into(),
        writable: true,
    };
    let snapshot = decode(&list, vec![row("native-id", "Check optics")]);
    let mut state = Connection::new(list);
    state.enabled = true;
    (state, snapshot)
}

fn path() -> Key {
    Path::new("Check optics.md").into()
}

fn interrupted(row: &Value, notes: &str) -> Pending {
    Pending::Export {
        uuid: TASK.into(),
        path: path(),
        common: Shared::remote(row, false).unwrap(),
        notes_hash: Some(model::hash(notes)),
        approval: None,
    }
}

fn locals() -> BTreeMap<String, LocalTask> {
    BTreeMap::from([(
        TASK.to_owned(),
        LocalTask {
            path: path(),
            source_hash: model::hash("Original task"),
            current: Some(Shared::remote(&row("current", "Local task"), true).unwrap()),
        },
    )])
}

#[test]
fn choices_prioritize_matching_titles_and_never_guess_between_identical_reminders() {
    let (mut state, original) = fixture();
    let mut reminders = original.reminders;
    state.pending = Some(interrupted(&reminders[0], "Different notes"));
    reminders.push(row("other", "Archive"));
    let paired = row("paired", "Already linked");
    let pair = Pair::from_row(
        Path::new("Already linked.md").into(),
        &paired,
        Shared::remote(&paired, true).unwrap(),
    )
    .unwrap();
    state
        .pairs
        .insert("92d0975e-9527-47cb-b1ec-256b9d9239f5".into(), pair);
    let mut rotated = paired;
    rotated["id"] = json!("changed-id");
    reminders.push(rotated);
    let snapshot = decode(&state.list, reminders.clone());
    let choices = creation_choices(&state, &snapshot, &locals()).unwrap();
    assert_eq!(choices.len(), 3);
    assert!(matches!(choices[0].1, CreationReview::Link(_)));
    assert!(choices[0].0.contains("Check optics") && choices[0].0.contains("2026"));
    assert!(!choices[0].0.contains("native-id"));
    assert!(matches!(choices[2].1, CreationReview::CreateSeparate(_)));
    reminders.push(row("second", "Check optics"));
    let snapshot = decode(&state.list, reminders);
    let choices = creation_choices(&state, &snapshot, &locals()).unwrap();
    assert_eq!(choices.len(), 3);
    assert!(matches!(choices[0].1, CreationReview::Ambiguous));
}

#[test]
fn a_separate_reminder_needs_a_distinct_item_and_the_reviewed_list_and_note() {
    let (mut state, mut snapshot) = fixture();
    let mut locals = locals();
    state.pending = Some(interrupted(&snapshot.reminders[0], "edited in Apple"));
    let choices = creation_choices(&state, &snapshot, &locals).unwrap();
    assert_eq!(choices.len(), 1);
    assert!(matches!(choices[0].1, CreationReview::Link(_)));
    assert!(state.pairs.is_empty());

    // Sharing notes is off. A difference in the private body cannot
    // distinguish the two items. A different due date can.
    state.notes = false;
    snapshot.reminders[0]["notes"] = json!("Another note");
    assert_eq!(
        creation_choices(&state, &snapshot, &locals).unwrap().len(),
        1
    );
    snapshot.reminders[0]["dueDate"] = json!("2028-04-04");
    let choices = creation_choices(&state, &snapshot, &locals).unwrap();
    let CreationReview::CreateSeparate(approval) = &choices[1].1 else {
        panic!("same title with a different due date must be recoverable");
    };
    let approve = |state: &mut Connection, snapshot: &Snapshot, locals: &_| {
        approve_separate_export(state, snapshot, approval.clone(), locals)
    };
    snapshot.metadata_revision = "B".into();
    assert!(approve(&mut state, &snapshot, &locals).is_err());
    snapshot.metadata_revision = "A".into();
    assert!(approve(&mut state, &snapshot, &BTreeMap::new()).is_err());
    locals.get_mut(TASK).unwrap().source_hash = model::hash("Edited task");
    assert!(approve(&mut state, &snapshot, &locals).is_err());
    assert!(matches!(
        state.pending,
        Some(Pending::Export { approval: None, .. })
    ));
    locals.get_mut(TASK).unwrap().source_hash = model::hash("Original task");
    approve(&mut state, &snapshot, &locals).unwrap();
    assert!(matches!(
        state.pending,
        Some(Pending::Export {
            approval: Some(_),
            ..
        })
    ));
    assert!(state.pairs.is_empty());
}

#[test]
fn matching_either_edited_copy_or_partial_result_prevents_a_second_export() {
    let (mut state, mut snapshot) = fixture();
    state.pending = Some(interrupted(&snapshot.reminders[0], "Old body"));
    let mut locals = locals();
    let current = row("native-id", "Check optics v2");
    locals.get_mut(TASK).unwrap().current = Some(Shared::remote(&current, true).unwrap());
    let choices = creation_choices(&state, &snapshot, &locals).unwrap();
    let CreationReview::CreateSeparate(approval) = &choices[1].1 else {
        panic!("different fields permit review");
    };
    for section in [json!("new"), Value::Null] {
        snapshot.reminders[0] = current.clone();
        snapshot.reminders[0]["sectionId"] = section;
        let choices = creation_choices(&state, &snapshot, &locals).unwrap();
        assert_eq!(choices.len(), 1);
        assert!(matches!(choices[0].1, CreationReview::Link(_)));
        assert!(approve_separate_export(&mut state, &snapshot, approval.clone(), &locals).is_err());
    }
    snapshot.sections.clear();
    snapshot.reminders.clear();
    assert_eq!(
        creation_choices(&state, &snapshot, &locals)
            .err()
            .as_deref(),
        Some(PROJECT_UNAVAILABLE)
    );
}

#[test]
fn interrupted_between_public_save_and_metadata_never_duplicates_or_erases_project_and_tags() {
    let (mut state, mut snapshot) = fixture();
    let mut wanted = snapshot.reminders[0].clone();
    wanted["tags"] = json!(["release"]);
    state.pending = Some(interrupted(&wanted, "edited in Apple"));
    snapshot.reminders[0]["sectionId"] = Value::Null;
    let mut locals = locals();
    let choices = creation_choices(&state, &snapshot, &locals).unwrap();
    assert_eq!(choices.len(), 1);
    assert!(choices[0].0.contains("keep Obim project and tags"));
    let CreationReview::Link(candidate) = &choices[0].1 else {
        panic!("link the public item without creating another");
    };
    snapshot.metadata_revision = "B".into();
    assert!(recover_export(&mut state, &snapshot, candidate, &locals).is_err());
    snapshot.metadata_revision = "A".into();
    locals.get_mut(TASK).unwrap().source_hash = model::hash("Changed");
    assert!(recover_export(&mut state, &snapshot, candidate, &locals).is_err());
    assert!(state.pending.is_some() && state.pairs.is_empty());
    locals.get_mut(TASK).unwrap().source_hash = model::hash("Original task");
    recover_export(&mut state, &snapshot, candidate, &locals).unwrap();
    let pair = &state.pairs[TASK];
    let local = Shared::remote(&wanted, true).unwrap();
    let remote = Shared::remote(&snapshot.reminders[0], true).unwrap();
    assert_eq!(
        pair.common
            .merge(pair.notes_hash.as_deref(), &local, &remote)
            .unwrap(),
        local
    );
    assert!(state.pending.is_none());
    assert_eq!(state.pairs.len(), 1);
}

#[test]
fn export_checks_both_identities_and_preserves_the_original_merge_base() {
    let (mut state, mut snapshot) = fixture();
    state.pending = Some(interrupted(&row("id", "Original title"), "Original notes"));
    let mut locals = locals();
    let choices = creation_choices(&state, &snapshot, &locals).unwrap();
    let CreationReview::Link(candidate) = &choices[0].1 else {
        panic!("missing candidate");
    };
    assert!(recover_export(&mut state, &snapshot, candidate, &BTreeMap::new()).is_err());
    snapshot.reminders[0]["revision"] = json!("2");
    assert!(recover_export(&mut state, &snapshot, candidate, &locals).is_err());
    snapshot.reminders[0]["revision"] = json!("1");
    snapshot.list.source_id = "different account".into();
    assert!(recover_export(&mut state, &snapshot, candidate, &locals).is_err());
    assert!(state.pending.is_some() && state.pairs.is_empty());
    snapshot.list.source_id = "account".into();
    let moved: Key = Path::new("Project/Optics.md").into();
    assert!(state.remap_files(|old| (old == &path()).then(|| moved.clone())));
    assert!(recover_export(&mut state, &snapshot, candidate, &locals).is_err());
    locals.get_mut(TASK).unwrap().path = moved.clone();
    recover_export(&mut state, &snapshot, candidate, &locals).unwrap();
    assert!(state.pending.is_none());
    let pair = &state.pairs[TASK];
    assert_eq!(pair.path, moved);
    assert_eq!(pair.native, "native-id");
    assert_eq!(pair.common.title, "Original title");
    assert_eq!(pair.notes_hash, Some(model::hash("Original notes")));
    assert!(pair.common.body.is_none());
}

#[test]
fn restoring_a_section_never_reassigns_an_unrelated_reminder_or_deletes_a_project() {
    let (mut state, mut snapshot) = fixture();
    let reminder = &snapshot.reminders[0];
    let mut original = Shared::remote(reminder, true).unwrap();
    original.section = Some("old".into());
    state.pairs.insert(
        TASK.into(),
        Pair::from_row(path(), reminder, original).unwrap(),
    );
    state.sections.insert("old".into(), "Research".into());
    let choices = section_choices(&state, &snapshot).unwrap();
    assert_eq!(choices.len(), 1);
    assert!(matches!(choices[0].1, SectionReview::Reconnect { .. }));
    let locals = BTreeMap::from([(TASK, "Research")]);
    let reconnect = |state: &mut Connection, snapshot: &Snapshot| {
        reconnect_section(state, snapshot, "old", "new", &locals)
    };
    state
        .sections
        .insert("new".into(), "Another project".into());
    assert!(section_choices(&state, &snapshot).is_err());
    assert!(reconnect(&mut state, &snapshot).is_err());
    state.sections.remove("new");
    let empty = decode(&state.list, vec![]);
    assert!(reconnect(&mut state, &empty).is_err());
    let occupied = decode(
        &state.list,
        vec![reminder.clone(), row("other", "Unrelated task")],
    );
    assert!(reconnect(&mut state, &occupied).is_err());
    assert_eq!(state.pairs[TASK].common.section.as_deref(), Some("old"));
    reconnect(&mut state, &snapshot).unwrap();
    assert_eq!(state.sections["new"], "Research");
    assert!(!state.sections.contains_key("old"));
    assert_eq!(state.pairs[TASK].common.section.as_deref(), Some("new"));
    assert_eq!(state.pairs[TASK].native, "native-id");
    assert!(state.removal.is_none() && state.trash.is_empty());
    assert!(section_choices(&state, &snapshot).unwrap().is_empty());
    snapshot = empty;
    snapshot.sections.clear();
    let choices = section_choices(&state, &snapshot).unwrap();
    assert!(matches!(choices[0].1, SectionReview::Deletion(_)));
}
