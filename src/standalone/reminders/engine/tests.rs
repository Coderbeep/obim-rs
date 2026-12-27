//! Interruption, identity and field reconciliation exercise the same durable
//! receipts and checked workspace paths as a real sync, using a local provider.
use super::*;
use state::Pending;

#[path = "tests/deletion.rs"]
mod deletion;

const IMPORT: &str = "Planning/Actions/Observe.md";

fn incoming() -> Workspace {
    let mut snapshot = fixture();
    snapshot["reminders"] = json!([reminder("a", "Observe")]);
    Workspace::new(snapshot)
}

#[test]
fn interrupted_before_publication_reuses_the_uuid_and_path_with_current_apple_fields() {
    let v = incoming();
    v.write(IMPORT, "Unrelated note");
    let mut engine = v.engine();
    assert!(matches!(
        engine.next(&BTreeSet::new()).unwrap(),
        Effect::Local(_)
    ));
    drop(engine);
    let Some(Pending::Import {
        uuid,
        pair,
        planned: true,
    }) = v.state().pending
    else {
        panic!()
    };
    let path = "Planning/Actions/Observe 1.md";
    assert_eq!(pair.path.as_ref(), Path::new(path));
    assert!(!v.folder.path.join(path).exists());
    v.provider.edit(|snapshot| {
        let row = &mut snapshot["reminders"][0];
        row["id"] = json!("rotated");
        row["title"] = json!("[Review] Edited");
        row["notes"] = json!("Current body\n");
        row["completed"] = json!(true);
        row["revision"] = json!("2");
    });
    let mut engine = v.engine();
    engine.directory = "New location".into();
    let Effect::Local(action) = engine.next(&BTreeSet::new()).unwrap() else {
        panic!()
    };
    engine.local(action, |_, _| panic!()).unwrap();
    // Even a second lost receipt must retain the actual imported baseline.
    drop(engine);
    v.provider.edit(|snapshot| {
        let row = &mut snapshot["reminders"][0];
        row["notes"] = json!("Final body\n");
        row["revision"] = json!("3");
    });
    v.run(&[]).unwrap();
    let state = v.state();
    assert!(state.pending.is_none());
    assert_eq!(state.pairs.len(), 1);
    assert_eq!(state.pairs[&uuid].native, "rotated");
    assert_eq!(state.pairs[&uuid].path, pair.path);
    assert_eq!(v.text(IMPORT), "Unrelated note");
    let source = v.text(path);
    assert!(source.contains(&uuid) && source.contains("Edited"));
    assert!(source.contains("task-stage: review") && source.contains("task-status: done"));
    assert!(source.ends_with("Final body\n"));
    assert!(!v.folder.path.join("New location").exists());
    assert!(
        v.provider
            .calls
            .lock()
            .unwrap()
            .iter()
            .all(|call| call["type"] == "section-snapshot")
    );
}

#[test]
fn interrupted_import_never_replaces_a_new_note_or_creates_a_numbered_duplicate() {
    let v = incoming();
    let mut engine = v.engine();
    let Effect::Local(action) = engine.next(&BTreeSet::new()).unwrap() else {
        panic!()
    };
    assert!(!v.folder.path.join("Planning").exists());
    let saved = v.state();
    v.write(IMPORT, "A new note");
    assert!(engine.local(action, |_, _| panic!()).is_err());
    assert!(v.run(&[]).err().unwrap().contains("Another note"));
    assert_eq!(v.state(), saved);
    assert_eq!(v.text(IMPORT), "A new note");
    assert!(!v.folder.path.join("Planning/Actions/Observe 1.md").exists());
}

#[test]
fn import_leaves_the_missing_task_path_available_for_restoration() {
    let v = incoming();
    v.run(&[]).unwrap();
    fs::remove_file(v.folder.path.join(IMPORT)).unwrap();
    v.provider.edit(|snapshot| {
        snapshot["reminders"]
            .as_array_mut()
            .unwrap()
            .push(reminder("b", "Observe"));
    });
    assert!(v.run(&[]).unwrap().detail().contains("Restore"));
    assert!(!v.folder.path.join(IMPORT).exists());
    assert!(v.folder.path.join("Planning/Actions/Observe 1.md").exists());
    assert_eq!(v.state().pairs.len(), 2);
}

#[test]
fn a_replaced_parent_cannot_redirect_a_planned_import() {
    let v = incoming();
    let mut engine = v.engine();
    let Effect::Local(action) = engine.next(&BTreeSet::new()).unwrap() else {
        panic!()
    };
    let outside = v._temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, v.folder.path.join("Planning")).unwrap();
    assert!(engine.local(action, |_, _| panic!()).is_err());
    assert!(v.run(&[]).is_err());
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    assert!(matches!(v.state().pending, Some(Pending::Import { .. })));
}

#[test]
fn pending_creation_waits_for_drafts_missing_reminders_and_legacy_receipts() {
    let v = incoming();
    assert!(v.run(&[IMPORT]).unwrap().waiting);
    assert!(v.state().pending.is_none());
    assert!(matches!(
        v.engine().next(&BTreeSet::new()).unwrap(),
        Effect::Local(_)
    ));
    let before = v.state();
    assert!(v.run(&[IMPORT]).err().unwrap().contains("draft"));
    v.provider
        .edit(|snapshot| snapshot["reminders"] = json!([]));
    assert!(v.run(&[]).err().unwrap().contains("missing"));
    assert_eq!(v.state(), before);

    let mut legacy = serde_json::to_value(before).unwrap();
    let receipt = &mut legacy["pending"]["Import"];
    receipt.as_object_mut().unwrap().remove("planned");
    receipt["pair"]["path"] = json!("Task.md");
    let mut legacy: Connection = serde_json::from_value(legacy).unwrap();
    v.storage.save(&mut legacy).unwrap();
    v.provider
        .edit(|snapshot| snapshot["reminders"] = json!([reminder("a", "Observe")]));
    assert!(v.run(&[]).err().unwrap().contains("interrupted"));
    assert_eq!(v.state(), legacy);
    assert!(!v.folder.path.join("Task.md").exists());
    assert!(!v.folder.path.join("Planning").exists());
}

#[test]
fn one_conflict_reports_all_divergent_fields_and_preserves_both_copies() {
    let v = Workspace::new(fixture());
    v.write("A.md", SOURCE);
    v.run(&[]).unwrap();
    let before = v.state();
    let local = v
        .text("A.md")
        .replace("Study", "Local")
        .replace("Observe", "Local notes")
        .replace(
            "task-stage: doing",
            "task-stage: review\ntask-priority: high\ntask-due: 2027-01-02",
        );
    v.write("A.md", &local);
    v.provider.edit(|snapshot| {
        let row = &mut snapshot["reminders"][0];
        row["title"] = json!("Remote");
        row["notes"] = json!("Remote notes");
        row["priority"] = json!("low");
        row["dueDate"] = json!("2027-01-03");
    });
    let remote = v.provider.data();
    let result = v.run(&[]).unwrap();
    assert_eq!(result.warnings.len(), 1);
    let detail = result.detail();
    for field in ["title", "stage", "notes", "priority", "due date"] {
        assert!(detail.contains(field), "{detail}");
    }
    assert_eq!(v.text("A.md"), local);
    assert_eq!(v.provider.data(), remote);
    assert_eq!(v.state(), before);
}

#[test]
fn unchanged_sync_updates_visible_time_without_rotating_the_checkpoint() {
    let v = incoming();
    v.run(&[]).unwrap();
    let mut before = v.state();
    before.last_sync = Some("2000-01-01 11:35".into());
    v.storage.save(&mut before).unwrap();
    let engine = v.run(&[]).unwrap();
    assert_ne!(engine.state.last_sync, before.last_sync);
    assert_eq!(v.state(), before);
    let mut engine = Engine::start(
        engine.state,
        v.storage.clone(),
        v.folder.clone(),
        "Planning/Actions".into(),
        &v.provider,
    )
    .unwrap();
    assert!(matches!(
        engine.next(&BTreeSet::new()).unwrap(),
        Effect::Done
    ));
    assert_eq!(v.state(), before);
    v.provider
        .edit(|snapshot| snapshot["reminders"][0]["revision"] = json!("21"));
    v.run(&[]).unwrap();
    assert!(v.state().revision > before.revision);
    assert_eq!(v.state().pairs.values().next().unwrap().revision, "21");
}

#[test]
fn a_rotated_identity_cannot_claim_a_second_tasks_direct_match() {
    let mut snapshot = fixture();
    let mut first = reminder("a", "One");
    first.as_object_mut().unwrap().remove("externalId");
    snapshot["reminders"] = json!([first, reminder("b", "Two")]);
    let v = Workspace::new(snapshot);
    v.run(&[]).unwrap();
    let before = v.state();
    let first = v.text("Planning/Actions/One.md");
    let second = v.text("Planning/Actions/Two.md");
    v.provider.edit(|snapshot| {
        let mut row = reminder("a", "Conflicting identity");
        row["externalId"] = json!("external-b");
        snapshot["reminders"] = json!([row]);
    });
    assert!(v.run(&[]).err().unwrap().contains("same Apple reminder"));
    assert_eq!(v.state(), before);
    assert_eq!(v.text("Planning/Actions/One.md"), first);
    assert_eq!(v.text("Planning/Actions/Two.md"), second);
}

#[test]
fn an_identical_payload_does_not_confirm_a_write_to_a_different_reminder() {
    struct WrongReceipt<'a>(&'a Fake, &'a str);
    impl Provider for WrongReceipt<'_> {
        fn request(&self, input: Value) -> Result<Value> {
            let mut reply = self.0.request(input)?;
            reply["sectionSnapshot"]["reminders"][0][self.1] = json!("unrelated");
            reply["reminder"][self.1] = json!("unrelated");
            Ok(reply)
        }
    }

    for field in ["id", "externalId"] {
        let v = incoming();
        v.run(&[]).unwrap();
        let before = v.state();
        v.write(IMPORT, &v.text(IMPORT).replace("Observe", "Edited"));
        let mut engine = v.engine();
        let Effect::Apple(input) = engine.next(&BTreeSet::new()).unwrap() else {
            panic!()
        };
        assert!(
            engine
                .remote(input, &WrongReceipt(&v.provider, field))
                .unwrap_err()
                .contains("different reminder")
        );
        assert_eq!(v.state(), before);
    }
}

#[test]
fn invalid_external_ids_cannot_be_treated_as_missing() {
    for invalid in [json!(""), json!(42), json!("\n"), json!("🙌".repeat(513))] {
        let mut snapshot = fixture();
        let mut row = reminder("a", "Observe");
        row["externalId"] = invalid;
        snapshot["reminders"] = json!([row]);
        assert!(Snapshot::decode(&json!({"sectionSnapshot":snapshot}), &list()).is_err());
    }
}

#[test]
fn saved_snapshot_rebuilds_both_indexes_after_the_provider_reorders_rows() {
    struct Reordered<'a>(&'a Fake);
    impl Provider for Reordered<'_> {
        fn request(&self, input: Value) -> Result<Value> {
            let mut reply = self.0.request(input)?;
            reply["sectionSnapshot"]["reminders"]
                .as_array_mut()
                .unwrap()
                .reverse();
            Ok(reply)
        }
    }

    let mut data = fixture();
    data["reminders"] = json!([reminder("a", "Observe"), reminder("b", "Other")]);
    let v = Workspace::new(data);
    v.run(&[]).unwrap();
    v.write(IMPORT, &v.text(IMPORT).replace("Observe", "Edited"));
    let mut engine = v.engine();
    let Effect::Apple(input) = engine.next(&BTreeSet::new()).unwrap() else {
        panic!()
    };
    engine.remote(input, &Reordered(&v.provider)).unwrap();
    assert_eq!(
        v.state()
            .pairs
            .values()
            .find(|pair| pair.native == "a")
            .unwrap()
            .source_hash,
        Some(hash(&v.text(IMPORT)))
    );
    let snapshot = &engine.snapshot;
    assert_eq!(snapshot.reminders[0]["id"], "b");
    assert_eq!(
        snapshot.find("a", None).unwrap().unwrap()["title"],
        "Edited"
    );
    assert_eq!(
        snapshot.find("old", Some("external-b")).unwrap().unwrap()["title"],
        "Other"
    );
    assert!(snapshot.find("a", Some("external-b")).is_err());
    assert!(matches!(
        engine.next(&BTreeSet::new()).unwrap(),
        Effect::Done
    ));
}
