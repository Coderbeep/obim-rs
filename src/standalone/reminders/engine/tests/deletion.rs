use super::*;

#[test]
fn any_replacement_revokes_an_individual_deletion_even_after_planning() {
    for when in ["before scan", "after planning", "invalid metadata"] {
        let v = incoming();
        v.run(&[]).unwrap();
        let mut state = v.state();
        let staged = state
            .stage_trash(&v.folder, |_| true, &BTreeSet::new())
            .unwrap();
        assert_eq!(staged.len(), 1);
        state.settle_trash(staged, |_| true);
        v.storage.save(&mut state).unwrap();
        fs::remove_file(v.folder.path.join(IMPORT)).unwrap();
        let replacement = if when == "invalid metadata" {
            "---\ntype: task\nreminders-id: invalid\n---\n"
        } else {
            "Replacement"
        };
        if when == "after planning" {
            let mut engine = v.engine();
            let Effect::Apple(command) = engine.next(&BTreeSet::new()).unwrap() else {
                panic!()
            };
            v.write(IMPORT, replacement);
            let error = engine.remote(command, &v.provider).unwrap_err();
            assert!(error.contains("restored"));
        } else {
            v.write(IMPORT, replacement);
            assert_eq!(v.run(&[]).is_err(), when == "invalid metadata");
        }
        assert!(v.state().trash.is_empty());
        assert_eq!(v.text(IMPORT), replacement);
        fs::remove_file(v.folder.path.join(IMPORT)).unwrap();
        assert!(!v.run(&[]).unwrap().warnings.is_empty());
        assert_eq!(v.provider.data()["reminders"][0]["id"], "a");
        assert!(
            v.provider
                .calls
                .lock()
                .unwrap()
                .iter()
                .all(|call| call["type"] != "section-delete")
        );
    }
}

#[test]
fn private_body_and_unshared_metadata_must_be_synced_before_project_deletion() {
    let (v, id) = project();
    let mut state = v.state();
    state.set_notes(false).unwrap();
    v.storage.save(&mut state).unwrap();
    v.run(&[]).unwrap();
    let remote = v.provider.data();
    let original = v.text("A.md");
    let open = BTreeSet::new();
    for source in [
        original.replace("Ada", "Grace"),
        original.replace("Observe", "Private checklist"),
    ] {
        v.write("A.md", &source);
        let error = v.engine().plan_removal(&id, &open, false).unwrap_err();
        assert!(error.contains("Sync the latest version"), "{error}");
        assert!(v.state().removal.is_none());
        assert_eq!(v.text("A.md"), source);
    }
    let source = v.text("A.md");
    v.run(&[]).unwrap();
    let state = v.state();
    let pair = state
        .pairs
        .values()
        .find(|pair| pair.path.as_ref() == Path::new("A.md"))
        .unwrap();
    assert_eq!(pair.source_hash, Some(hash(&source)));
    assert!(pair.notes_hash.is_none());
    assert!(
        !serde_json::to_string(&state)
            .unwrap()
            .contains("Private checklist")
    );
    assert!(v.engine().plan_removal(&id, &open, false).is_ok());
    assert_eq!(v.provider.data(), remote);
}

#[test]
fn a_legacy_pairing_needs_a_full_sync_before_project_removal() {
    let (v, id) = project();
    let mut legacy = serde_json::to_value(v.state()).unwrap();
    for pair in legacy["pairs"].as_object_mut().unwrap().values_mut() {
        pair.as_object_mut().unwrap().remove("source_hash");
    }
    let mut legacy: Connection = serde_json::from_value(legacy).unwrap();
    v.storage.save(&mut legacy).unwrap();
    let open = BTreeSet::new();
    let remote = v.provider.data();
    assert!(v.engine().plan_removal(&id, &open, false).is_err());
    assert!(v.state().removal.is_none());
    v.run(&[]).unwrap();
    assert!(v.engine().plan_removal(&id, &open, false).is_ok());
    assert_eq!(v.provider.data(), remote);
}

#[test]
fn a_reminder_claimed_by_another_project_cannot_be_deleted_with_the_section() {
    let (v, id) = project();
    let mut state = v.state();
    let other = state
        .pairs
        .values_mut()
        .find(|pair| pair.path.as_ref() == Path::new("C.md"))
        .unwrap();
    other.external = Some("rotated".into());
    v.storage.save(&mut state).unwrap();
    v.provider.edit(|snapshot| {
        let rows = snapshot["reminders"].as_array_mut().unwrap();
        rows.retain(|row| row["sectionId"] == id);
        rows[0]["externalId"] = json!("rotated");
    });
    let remote = v.provider.data();
    let error = v
        .engine()
        .plan_removal(&id, &BTreeSet::new(), false)
        .unwrap_err();
    assert!(error.contains("same Apple reminder"), "{error}");
    assert_eq!(v.provider.data(), remote);
    assert_eq!(v.state(), state);
}

#[test]
fn restoring_a_trashed_project_member_cannot_replay_its_trash_or_recreate_apple_items() {
    let (v, id) = project();
    let open = BTreeSet::new();
    let plan = v.engine().plan_removal(&id, &open, false).unwrap();
    let mut first = None;
    let result = v.engine().remove_project(plan, &open, &v.provider, |task| {
        if first.is_some() {
            return Err("Stopped after the first task".into());
        }
        first = Some(task.path.clone());
        move_to_fixture_trash(&v, task)
    });
    assert!(result.is_err());
    let first = first.unwrap();
    let original = v._temp.path().join("trash").join(&first);
    let restored = v.folder.path.join(&first);
    let remote = v.provider.data();
    fs::copy(&original, &restored).unwrap();
    let error = v.engine().plan_removal(&id, &open, false).unwrap_err();
    assert!(error.contains("restored"), "{error}");
    assert!(restored.exists());
    assert_eq!(v.provider.data(), remote);

    fs::remove_file(&restored).unwrap();
    let retry = v.engine().plan_removal(&id, &open, false).unwrap();
    v.engine()
        .remove_project(retry, &open, &v.provider, |task| {
            assert_ne!(task.path, first);
            move_to_fixture_trash(&v, task)
        })
        .unwrap();
    fs::copy(&original, &restored).unwrap();
    assert!(v.run(&[]).unwrap().warnings.is_empty());
    assert_eq!(fs::read(&restored).unwrap(), fs::read(&original).unwrap());
    assert_eq!(v.provider.data(), remote);
    assert_eq!(
        v.state().pairs.values().filter(|pair| pair.deleted).count(),
        2
    );
}
