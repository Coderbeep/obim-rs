use super::super::{Reminders, provider::WatchEvent};
use super::*;
use crate::standalone::explorer::check::Check;

fn connected() -> (tempfile::TempDir, Check, Arc<Fake>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let mut host = Check::new(None, 920., 620.);
    let fake = Arc::new(Fake::new(fixture()));
    host.update(|app, _, _| {
        app.explorer.store = Store::at(&dir.path().join("state"));
        app.reminders.setup_provider = Some(fake.clone());
    });
    host.choose(&root.canonicalize().unwrap());
    host.update(|app, w, cx| {
        let store = app.reminder_storage().unwrap();
        let mut state = store.connect(list()).unwrap();
        state.enabled = true;
        store.save(&mut state).unwrap();
        app.bind_reminders(w, cx);
    });
    host.draw();
    (dir, host, fake)
}

fn snapshots(provider: &Fake) -> usize {
    provider
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|input| input["type"] == "section-snapshot")
        .count()
}

#[test]
fn readiness_error_recovery_coalescing_and_generation_are_scoped_to_the_current_workspace() {
    let (_dir, mut host, fake) = connected();
    let old = host.update(|app, w, cx| {
        let generation = app.reminders.generation.clone();
        assert!(!app.reminder_watch_event(&generation, Err("Offline".into()), w, cx));
        app.resume_reminders(w, cx);
        assert_eq!(app.reminders.issue(), Some("Offline"));
        assert!(app.reminder_watch_event(&generation, Ok(WatchEvent::Ready), w, cx));
        assert!(app.reminders.issue().is_none());
        for _ in 0..15 {
            assert!(app.reminder_watch_event(&generation, Ok(WatchEvent::Changed), w, cx));
        }
        generation
    });
    host.draw();
    host.advance(999);
    assert_eq!(snapshots(&fake), 0);
    host.advance(1);
    assert_eq!(snapshots(&fake), 1);
    host.advance(8000);
    assert_eq!(snapshots(&fake), 1);
    host.update(|app, w, cx| {
        app.bind_reminders(w, cx);
        assert!(!app.reminder_watch_event(&old, Err("Stale".into()), w, cx));
        assert!(!app.reminder_watch_event(&old, Ok(WatchEvent::Changed), w, cx));
        assert!(app.reminders.issue().is_none());
        let storage = app.reminder_storage().unwrap();
        let mut state = storage.read().unwrap().unwrap();
        state.enabled = false;
        storage.save(&mut state).unwrap();
        app.bind_reminders(w, cx);
        assert!(!app.reminders.enabled());
    });
    host.draw();
    host.advance(2500);
    assert_eq!(snapshots(&fake), 1);
}

#[test]
fn unrelated_edits_and_idle_rescans_do_not_query_apple_but_saved_tasks_do() {
    let (dir, mut host, fake) = connected();
    let root = dir.path().join("workspace");
    host.advance(1100);
    assert_eq!(snapshots(&fake), 1);
    for text in ["An ordinary note", "More prose", "More prose"] {
        fs::write(root.join("Readme.md"), text).unwrap();
        host.update(|app, w, cx| app.rescan(false, w, cx));
        host.draw();
        host.advance(1200);
        assert_eq!(snapshots(&fake), 1);
    }
    fs::write(
        root.join("Task.md"),
        "---\ntype: task\ntask-title: Study\n---\n",
    )
    .unwrap();
    host.update(|app, w, cx| app.rescan(false, w, cx));
    host.draw();
    host.advance(1200);
    assert_eq!(snapshots(&fake), 2);
    assert!(
        fs::read_to_string(root.join("Task.md"))
            .unwrap()
            .contains("reminders-id:")
    );
    assert_eq!(fake.data()["reminders"].as_array().unwrap().len(), 1);
}

#[test]
fn a_busy_run_coalesces_signals_and_a_discarded_draft_can_retry_without_a_disk_change() {
    let (_dir, mut host, fake) = connected();
    host.update(|app, w, cx| {
        app.sync_reminders(w, cx);
        assert!(app.reminders.running);
        for _ in 0..8 {
            app.queue_reminder_sync(w, cx);
        }
        assert!(app.reminders.queued);
    });
    host.draw();
    assert_eq!(snapshots(&fake), 1);
    host.advance(1050);
    assert_eq!(snapshots(&fake), 2);
    host.advance(2500);
    assert_eq!(snapshots(&fake), 2);
    host.update(|app, w, cx| {
        app.reminders
            .blocked_drafts
            .insert(Path::new("Discarded.md").into());
        app.resume_saved_reminders(w, cx);
        assert!(app.reminders.blocked_drafts.is_empty());
    });
    host.draw();
    host.advance(1100);
    assert_eq!(snapshots(&fake), 3);
    host.advance(2000);
    assert_eq!(snapshots(&fake), 3);
}

#[test]
fn disk_projection_compares_task_content_and_project_names_without_board_presentation() {
    let v = Workspace::new(fixture());
    let reminders = Reminders {
        connection: Some(v.state()),
        ..Default::default()
    };
    v.write("A.md", SOURCE);
    v.write(
        ".todo/taskboard.json",
        r#"{"projects":[{"name":"Lab","colorId":"rose"},{"name":"Reading","colorId":"blue"}]}"#,
    );
    let first = v.folder.scan_tasks(&TaskIndex::default()).unwrap();
    assert!(first.layout_error.is_none());
    v.write(".todo/taskboard.json",r#"{"projects":[{"name":"Reading","colorId":"rose"},{"name":"Lab","colorId":"blue"}],"taskOrder":["A.md"]}"#);
    let changed = v.folder.scan_tasks(&first).unwrap();
    assert!(!reminders.inputs_changed(&first, &changed));
    v.write(
        ".todo/taskboard.json",
        r#"{"projects":[{"name":"Field","colorId":"rose"}]}"#,
    );
    let renamed = v.folder.scan_tasks(&changed).unwrap();
    assert!(reminders.inputs_changed(&changed, &renamed));
    v.write("A.md", &format!("{SOURCE}New body."));
    let updated = v.folder.scan_tasks(&renamed).unwrap();
    assert!(reminders.inputs_changed(&renamed, &updated));
    assert!(!Reminders::default().inputs_changed(&renamed, &updated));
    fs::rename(v.folder.path.join("A.md"), v.folder.path.join("B.md")).unwrap();
    let moved = v.folder.scan_tasks(&updated).unwrap();
    assert!(reminders.inputs_changed(&updated, &moved));
}

#[test]
fn stale_catalog_writers_and_unsafe_recovery_records_fail_before_any_effect() {
    let v = Workspace::new(fixture());
    let mut stale = v.state();
    let mut current = stale.clone();
    current.set_notes(false).unwrap();
    v.storage.save(&mut current).unwrap();
    assert!(v.storage.save(&mut stale).is_err());
    let state = v.state();
    assert!(!state.notes);
    let file = v._temp.path().join("state/reminders-connections.json");
    let mut value: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let entry = value["folders"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap();
    entry["pending"] = json!({"Export":{"uuid":"da89dcad-556b-4ce2-a8f2-527c93d2ccef",
        "path":"../Outside.md","common":{"title":"Private","stage":"Backlog","section":null,
        "completed":false,"priority":null,"due":null,"tags":[]},"notes_hash":null}});
    fs::write(file, value.to_string()).unwrap();
    assert!(v.storage.read().is_err());
    assert!(v.provider.calls.lock().unwrap().is_empty());
}

fn call(host: &mut Check, name: &str, args: Value) -> Value {
    let reply = host.update(|app, w, cx| app.agent_fixture_call(name, args, w, cx));
    host.draw();
    reply
}

#[test]
fn parked_card_and_subtask_edits_delay_pairing_until_save_or_cancel() {
    use crate::standalone::tasks::note::Stage;
    let fold = |host: &mut Check| {
        host.update(|app, w, cx| app.toggle_task_column(Stage::Backlog, w, cx));
        host.draw();
    };
    for edit in [true, false] {
        let (dir, mut host, fake) = connected();
        host.advance(1100);
        let request = json!({"requestId":"park","title":"Gate"});
        let result = call(&mut host, "create_task", request.clone());
        let path = result["task"]["path"].as_str().unwrap();
        let file = dir.path().join("workspace").join(path);
        let before = fs::read_to_string(&file).unwrap();
        assert!(!before.contains("reminders-id:"));
        // Open Board after capture while the new file is awaiting its
        // first pairing. No virtual time passes during the keystrokes.
        host.update(|app, w, cx| app.toggle_tasks(w, cx));
        host.draw();
        host.update(|app, w, _| {
            assert!(app.tasks.shown);
            assert!(app.tasks.focus.is_focused(w));
        });
        host.key("home");
        host.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new(path))));
        if edit {
            for key in ["e", "tab", "tab", "tab", "tab", "space", "a", "p", "i"] {
                host.key(key);
            }
        } else {
            host.key("s");
            host.key("x");
        }
        host.update(|app, _, _| assert!(app.tasks.inline_form(), "edit={edit}"));
        fold(&mut host);
        host.update(|app, w, cx| {
            assert!(!app.tasks.editing() && app.tasks.focus.is_focused(w));
            assert!(app.protected_reminders(cx).contains(Path::new(path)));
        });
        host.advance(1100);
        host.update(|app, _, _| assert!(app.reminders.waiting));
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
        assert_eq!(fake.data()["reminders"], json!([]));
        fold(&mut host);
        host.update(|app, _, _| assert!(app.tasks.inline_form()));
        host.key(if edit { "enter" } else { "escape" });
        host.advance(1500);
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains("reminders-id:"), "{saved}");
        assert_eq!(saved.contains("task-blocked-by: \"api\""), edit, "{saved}");
        assert!(!saved.contains("- [ ] x"));
        assert_eq!(fake.data()["reminders"].as_array().unwrap().len(), 1);
        assert_eq!(call(&mut host, "create_task", request)["reused"], true);
    }
}

#[test]
fn agent_reminder_changes_follow_sync_and_keep_one_pair_across_retries_and_moves() {
    let (_dir, mut host, fake) = connected();
    host.key("cmd-alt-t");
    host.advance(1100);
    let status = call(&mut host, "get_reminders_status", json!({}));
    assert_eq!(status["syncEnabled"], true);
    assert_eq!(status["waiting"], false);
    assert!(!status.to_string().contains("account"));
    let invalid = call(
        &mut host,
        "create_task",
        json!({"requestId":"visit","title":"[Doing] Call","requireReminders":true}),
    );
    assert!(invalid["error"].is_string());
    let request = json!({
        "requestId":"visit","title":"Call","body":"Ask for Lee",
        "dueDate":"2028-04-04","requireReminders":true
    });
    let created = call(&mut host, "create_task", request.clone());
    assert_eq!(created["reused"], false, "{created}");
    assert_eq!(created["task"]["reminder"]["state"], "unpaired");
    assert_eq!(created["reminders"]["waiting"], true, "{created}");
    assert_eq!(snapshots(&fake), 1);
    host.update(|app, _, cx| {
        let summary = app.reminder_summary().unwrap();
        assert!(!summary.synced && summary.status == "Waiting to sync");
        let (detail, attention, icon) = app.reminder_status(cx).unwrap();
        assert!(!attention && detail == summary.detail && detail.contains("Waiting"));
        assert_eq!(icon, obim_native_editor::ui::icons::CLOCK);
    });
    host.advance(1100);
    let first = fake.data();
    let item = &first["reminders"][0];
    assert_eq!(item["title"], "Call", "{first}");
    assert_eq!(item["notes"], "Ask for Lee");
    assert!(item["sectionId"].is_null());

    // Sync saved a pairing UUID into Markdown, so the creation version
    // has changed. A retry resolves the same task and its latest version.
    host.advance(1100); // settle the scan of the new pairing UUID
    let retry = call(&mut host, "create_task", request);
    assert_eq!(retry["reused"], true, "{retry}");
    assert_eq!(retry["reminders"]["waiting"], false);
    assert_eq!(
        retry["task"]["reminder"],
        json!({"state":"paired","matchesLastSync":true})
    );
    assert_eq!(retry["task"]["path"], created["task"]["path"]);
    assert_ne!(retry["task"]["version"], created["task"]["version"]);
    let stale = call(
        &mut host,
        "update_task",
        json!({"path":created["task"]["path"],"expectedVersion":created["task"]["version"],
               "changes":{"title":"Stale"}}),
    );
    assert_eq!(stale["errorCode"], "stale_version");
    let project = call(&mut host, "create_project", json!({"name":"Calls"}));
    assert_eq!(project["reused"], false, "{project}");
    assert_eq!(project["reminders"]["waiting"], true);
    host.advance(1100);
    let update = call(
        &mut host,
        "update_task",
        json!({
            "path":retry["task"]["path"],"expectedVersion":retry["task"]["version"],
            "requireReminders":true,
            "changes":{"project":"Calls","dueDate":"2028-04-05","status":"done"}
        }),
    );
    assert_eq!(update["task"]["project"], "Calls", "{update}");
    assert_eq!(update["task"]["reminder"]["matchesLastSync"], false);
    assert_eq!(update["reminders"]["waiting"], true);
    host.advance(1100);
    let read = call(
        &mut host,
        "get_task",
        json!({"path":created["task"]["path"]}),
    );
    assert_eq!(read["task"]["reminder"]["matchesLastSync"], true, "{read}");
    let final_state = fake.data();
    let reminders = final_state["reminders"].as_array().unwrap();
    assert_eq!(reminders.len(), 1);
    let moved = &reminders[0];
    assert_eq!(moved["id"], item["id"]);
    assert_eq!(moved["dueDate"], "2028-04-05");
    assert_eq!(moved["completed"], true);
    assert_eq!(final_state["sections"][0]["title"], "Calls");
    assert_eq!(moved["sectionId"], final_state["sections"][0]["id"]);

    fake.edit(|data| {
        data["sections"] = json!([]);
        data["reminders"][0]["sectionId"] = Value::Null;
        data["reminders"][0]["revision"] = json!("lost-section");
    });
    host.update(|app, w, cx| app.sync_reminders(w, cx));
    host.draw();
    let status = call(&mut host, "get_reminders_status", json!({}));
    assert_eq!(status["needsAttention"], true, "{status}");
    assert!(!status.to_string().contains("Calls"));
    host.update(|app, _, _| assert!(app.reminders.missing_sections));
    let task = call(
        &mut host,
        "get_task",
        json!({"path":created["task"]["path"]}),
    );
    assert_eq!(task["task"], read["task"]);
    assert!(fake.data()["sections"].as_array().unwrap().is_empty());
}

#[test]
fn blockers_stay_local_through_remote_edits_and_paused_writes_keep_both_conflicting_dates() {
    let (dir, mut host, fake) = connected();
    let request = json!({
        "requestId":"release","title":"Ship","requireReminders":true,
        "blockedBy":"Private review #42","dueDate":"2028-04-04"
    });
    let first = call(&mut host, "create_task", request.clone());
    let path = &first["task"]["path"];
    host.advance(1100);
    let file = dir.path().join("workspace").join(path.as_str().unwrap());
    let identity = uuid::Uuid::new_v4().to_string();
    let other = uuid::Uuid::new_v4().to_string();
    let augmented = fs::read_to_string(&file).unwrap().replacen(
        "---\n",
        &format!("---\nobim-task-id: {identity}\ntask-depends-on: [{other}]\n"),
        1,
    );
    fs::write(&file, augmented).unwrap();
    fake.edit(|data| {
        data["reminders"][0]["title"] = json!("[Review] Ship");
        data["reminders"][0]["revision"] = json!("remote-review");
    });
    host.update(|app, w, cx| app.sync_reminders(w, cx));
    host.draw();
    let read = call(&mut host, "get_task", json!({"path":path}));
    assert_eq!(read["task"]["stage"], "review", "{read}");
    assert_eq!(read["task"]["blockedBy"], "Private review #42");
    assert_eq!(read["task"]["taskId"], identity);
    assert_eq!(read["task"]["dependencies"][0]["taskId"], other);
    assert_eq!(read["task"]["dependencies"][0]["status"], "missing");
    assert_eq!(read["task"]["reminder"]["matchesLastSync"], true);
    assert!(!fake.calls.lock().unwrap().iter().any(|payload| {
        let text = payload.to_string();
        text.contains("Private review") || text.contains(&identity) || text.contains(&other)
    }));

    let enable = |host: &mut Check, enabled| {
        host.update(|app, w, cx| {
            let storage = app.reminder_storage().unwrap();
            let mut state = storage.read().unwrap().unwrap();
            state.enabled = enabled;
            storage.save(&mut state).unwrap();
            app.bind_reminders(w, cx);
        });
        host.draw();
    };
    enable(&mut host, false);
    let calls = snapshots(&fake);
    let mut edit = json!({
        "path":path,"expectedVersion":read["task"]["version"],"requireReminders":true,
        "changes":{"dueDate":"2028-04-05"}
    });
    assert!(call(&mut host, "update_task", edit.clone())["error"].is_string());
    edit["requireReminders"] = json!(false);
    let local = call(&mut host, "update_task", edit.clone());
    assert_eq!(
        local["task"]["reminder"]["matchesLastSync"], false,
        "{local}"
    );
    assert_eq!(local["reminders"]["syncEnabled"], false);
    assert_eq!(local["reminders"]["waiting"], false);
    let retry = call(&mut host, "create_task", request);
    assert_eq!(retry["reused"], true);
    assert_eq!(retry["task"], local["task"]);
    host.advance(2500);
    assert_eq!(snapshots(&fake), calls);

    fake.edit(|data| {
        data["reminders"][0]["dueDate"] = json!("2028-04-06");
        data["reminders"][0]["revision"] = json!("remote-due");
    });
    enable(&mut host, true);
    host.advance(1100);
    let status = call(&mut host, "get_reminders_status", json!({}));
    assert_eq!(status["needsAttention"], true, "{status}");
    assert!(!status.to_string().contains("Ship"));
    host.update(|app, _, _| assert!(app.reminders.issue().unwrap().contains("due date")));
    edit["requireReminders"] = json!(true);
    edit["expectedVersion"] = local["task"]["version"].clone();
    edit["changes"]["dueDate"] = json!("2028-04-07");
    assert!(call(&mut host, "update_task", edit)["error"].is_string());
    let kept = call(&mut host, "get_task", json!({"path":path}));
    assert_eq!(kept["task"]["dueDate"], "2028-04-05");
    let remote = fake.data();
    assert_eq!(remote["reminders"][0]["dueDate"], "2028-04-06");
    assert_eq!(remote["reminders"].as_array().unwrap().len(), 1);
    assert_eq!(call(&mut host, "list_tasks", json!({}))["total"], 1);
}
