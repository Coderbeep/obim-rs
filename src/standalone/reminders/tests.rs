//! A disposable provider implements the same revision gates as the native
//! helper. These tests never launch EventKit or request system access.
use super::model::{List, Shared, Snapshot, hash};
use super::{
    Arc, BTreeSet, Connection, Effect, Engine, Folder, Key, Provider, Result, Storage, state,
};
use crate::standalone::explorer::{Store, TaskIndex};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

fn list() -> List {
    List {
        id: "list".into(),
        title: "Research".into(),
        source_id: "account".into(),
        source_title: "Fixture".into(),
        writable: true,
    }
}

fn reminder(id: &str, title: &str) -> Value {
    json!({"id":id,"externalId":format!("external-{id}"),"calendarId":"list","revision":"1","title":title,
        "tags":[],"completed":false,"sectionId":null,"notes":""})
}

fn fixture() -> Value {
    json!({"list":list(),"metadataRevision":"1","sections":[],"reminders":[]})
}

pub(in crate::standalone) struct Fake {
    snapshot: Mutex<Value>,
    calls: Mutex<Vec<Value>>,
    interrupt: AtomicBool,
}

impl Fake {
    fn new(snapshot: Value) -> Self {
        Self {
            snapshot: Mutex::new(snapshot),
            calls: Mutex::new(vec![]),
            interrupt: AtomicBool::new(false),
        }
    }
    pub(in crate::standalone) fn data(&self) -> Value {
        self.snapshot.lock().unwrap().clone()
    }
    pub(in crate::standalone) fn edit(&self, apply: impl FnOnce(&mut Value)) {
        let mut data = self.snapshot.lock().unwrap();
        apply(&mut data);
        advance(&mut data);
    }
}

fn advance(data: &mut Value) {
    let n = data["metadataRevision"]
        .as_str()
        .unwrap()
        .parse::<usize>()
        .unwrap()
        + 1;
    data["metadataRevision"] = json!(n.to_string());
}

impl Provider for Fake {
    fn request(&self, input: Value) -> Result<Value> {
        self.calls.lock().unwrap().push(input.clone());
        let mut data = self.snapshot.lock().unwrap();
        if input["type"] == "snapshot" {
            assert_eq!(input["requestAccess"], true);
            return Ok(
                json!({"success":true,"snapshot":{"lists":[list()],"sources":[{"id":"account","title":"Fixture"}]}}),
            );
        }
        assert!(input.get("requestAccess").is_none());
        if input["type"] == "create-section-list" {
            assert_eq!(input["sourceId"], "account");
            let mut list = list();
            list.id = "new-list".into();
            list.title = input["title"].as_str().unwrap().into();
            data["list"] = json!(list);
            return Ok(json!({"success":true,"list":list}));
        }
        assert_eq!(input["calendarId"], data["list"]["id"]);
        assert_eq!(input["sourceId"], "account");
        if input["type"] == "section-snapshot" {
            return Ok(json!({"success":true,"sectionSnapshot":*data}));
        }
        if input["expectedMetadataRevision"] != data["metadataRevision"]
            || input["expectedSections"] != data["sections"]
        {
            return Err("Snapshot changed".into());
        }
        let mut reply = json!({"success":true});
        advance(&mut data);
        let revision = data["metadataRevision"].clone();
        match input["type"].as_str().unwrap() {
            "create-section" => {
                let section = json!({"id":format!("section-{revision}"),"title":input["title"]});
                data["sections"].as_array_mut().unwrap().push(section);
            }
            "rename-section" => {
                let section = data["sections"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|row| row["id"] == input["id"])
                    .unwrap();
                assert_eq!(section["title"], input["expectedTitle"]);
                section["title"] = input["title"].clone();
            }
            "section-upsert" => {
                let mut next = input["reminder"].clone();
                let rows = data["reminders"].as_array_mut().unwrap();
                next["revision"] = revision.clone();
                if let Some(expected) = input.get("expected") {
                    let old = rows.iter_mut().find(|row| row["id"] == next["id"]).unwrap();
                    assert_eq!(*old, *expected);
                    if next.get("notes").is_none() {
                        next["notes"] = old["notes"].clone();
                    }
                    *old = next.clone();
                } else {
                    next["id"] = json!(format!("item-{revision}"));
                    if next.get("notes").is_none() {
                        next["notes"] = json!("");
                    }
                    rows.push(next.clone());
                }
                reply["reminder"] = next;
            }
            "delete-section" => {
                let sections = data["sections"].as_array_mut().unwrap();
                let index = sections
                    .iter()
                    .position(|row| row["id"] == input["id"])
                    .unwrap();
                assert_eq!(sections.remove(index)["title"], input["expectedTitle"]);
                let rows = data["reminders"].as_array_mut().unwrap();
                let targets = rows
                    .iter()
                    .filter(|row| row["sectionId"] == input["id"])
                    .cloned()
                    .collect::<Vec<_>>();
                assert_eq!(json!(targets), input["expectedReminders"]);
                rows.retain(|row| row["sectionId"] != input["id"]);
            }
            "section-delete" => {
                let rows = data["reminders"].as_array_mut().unwrap();
                let index = rows
                    .iter()
                    .position(|row| row["id"] == input["id"])
                    .unwrap();
                assert_eq!(rows.remove(index), input["expected"]);
            }
            other => panic!("Unexpected operation {other}"),
        }
        if self.interrupt.swap(false, Ordering::SeqCst) {
            return Err("Lost response".into());
        }
        reply["sectionSnapshot"] = data.clone();
        Ok(reply)
    }
}

struct Workspace {
    _temp: tempfile::TempDir,
    folder: Arc<Folder>,
    storage: Storage,
    provider: Fake,
}

impl Workspace {
    fn new(snapshot: Value) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("notes");
        fs::create_dir(&root).unwrap();
        let folder = Arc::new(Folder::open(&root).unwrap());
        let storage = Storage::new(&Store::at(&temp.path().join("state")), &folder);
        let mut state = storage.connect(list()).unwrap();
        state.enabled = true;
        storage.save(&mut state).unwrap();
        Self {
            _temp: temp,
            folder,
            storage,
            provider: Fake::new(snapshot),
        }
    }
    fn engine(&self) -> Engine {
        Engine::start(
            self.state(),
            self.storage.clone(),
            self.folder.clone(),
            "Planning/Actions".into(),
            &self.provider,
        )
        .unwrap()
    }
    fn state(&self) -> Connection {
        self.storage.read().unwrap().unwrap()
    }
    fn write(&self, path: &str, source: &str) {
        let path = self.folder.path.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path.join(path)).unwrap()
    }
    fn run(&self, dirty: &[&str]) -> Result<Engine> {
        let mut engine = self.engine();
        let protected = dirty
            .iter()
            .map(|name| Path::new(name).into())
            .collect::<BTreeSet<Key>>();
        loop {
            match engine.next(&protected)? {
                Effect::Local(write) => engine.local(write, |task, change| {
                    self.folder
                        .change_task(task, change)
                        .map_err(|e| e.to_string())
                })?,
                Effect::Apple(input) => engine.remote(input, &self.provider)?,
                Effect::Done => return Ok(engine),
            }
        }
    }
}

const SOURCE: &str = "---\ntype: task\ntask-project: Lab\ntask-title: Study\ntask-stage: doing\ntags: [sky, old]\nowner: Ada # keep\n---\n\n- [ ] Observe\n";

#[test]
fn setup_only_requests_permission_explicitly_and_respects_workspace_ownership() {
    let v = Workspace::new(fixture());
    assert!(v.provider.calls.lock().unwrap().is_empty());
    assert_eq!(v.provider.connect().unwrap().lists, vec![list()]);
    let old = v.state();
    let dir = v._temp.path().join("other");
    fs::create_dir(&dir).unwrap();
    let other = Folder::open(&dir).unwrap();
    let other = Storage::new(&Store::at(&v._temp.path().join("state")), &other);
    assert!(other.read().unwrap().is_none());
    assert!(other.connect(list()).is_err());
    let mut next = old.clone();
    assert!(next.disconnect().is_err());
    next.enabled = false;
    v.storage.save(&mut next).unwrap();
    assert!(v.storage.check(&old).is_err());
    assert!(other.connect(list()).is_err());
    next.disconnect().unwrap();
    v.storage.save(&mut next).unwrap();
    assert!(!other.connect(list()).unwrap().enabled);
    assert!(v.storage.connect(list()).is_err());
}

#[test]
fn scope_changes_and_incomplete_metadata_cannot_mutate_apple_or_the_workspace() {
    let mut data = fixture();
    data["reminders"] = json!([reminder("a", "New")]);
    for key in ["tags", "sectionId", "revision", "completed", "notes"] {
        let mut broken = data.clone();
        broken["reminders"][0].as_object_mut().unwrap().remove(key);
        assert!(Snapshot::decode(&json!({"sectionSnapshot":broken}), &list()).is_err());
    }
    for sections in [
        json!([{"id":"a","title":"Inbox"}]),
        json!([{"id":"a","title":"Lab"},{"id":"b","title":"lab"}]),
    ] {
        let mut broken = data.clone();
        broken["sections"] = sections;
        assert!(Snapshot::decode(&json!({"sectionSnapshot":broken}), &list()).is_err());
    }
    let v = Workspace::new(fixture());
    v.write("A.md", SOURCE);
    let mut engine = v.engine();
    let Effect::Apple(command) = engine.next(&BTreeSet::new()).unwrap() else {
        panic!()
    };
    let mut state = v.state();
    state.enabled = false;
    v.storage.save(&mut state).unwrap();
    assert!(engine.remote(command, &v.provider).is_err());
    assert_eq!(v.provider.data(), fixture());
    assert_eq!(v.text("A.md"), SOURCE);
}

#[test]
fn projects_tags_and_independent_fields_merge_and_conflicts_preserve_both_sides() {
    let v = Workspace::new(fixture());
    v.write("A.md", SOURCE);
    v.run(&[]).unwrap();
    let snapshot = v.provider.data();
    let row = &snapshot["reminders"][0];
    assert_eq!(snapshot["sections"][0]["title"], "Lab");
    assert_eq!(row["sectionId"], snapshot["sections"][0]["id"]);
    assert_eq!(row["title"], "[Doing] Study");
    assert_eq!(row["notes"], "\n- [ ] Observe\n");
    assert!(!row.to_string().contains("reminders-id"));
    assert!(v.text("A.md").contains("reminders-id: "));
    let source = v
        .text("A.md")
        .replace("Study", "Survey")
        .replace("[sky, old]", "[sky, new]");
    v.write("A.md", &source);
    v.provider.edit(|snapshot| {
        let row = &mut snapshot["reminders"][0];
        row["title"] = json!("[Review] Study");
        row["dueDate"] = json!("2027-01-03");
        row["tags"] = json!(["sky", "old", "apple"]);
        row["revision"] = json!("41");
    });
    let outcome = v.run(&[]).unwrap();
    assert!(outcome.warnings.is_empty(), "{}", outcome.detail());
    let source = v.text("A.md");
    assert!(
        source.contains("task-stage: review")
            && source.contains("task-due: 2027-01-03")
            && source.contains("owner: Ada # keep")
    );
    assert_eq!(
        v.provider.data()["reminders"][0]["title"],
        "[Review] Survey"
    );
    assert_eq!(
        v.provider.data()["reminders"][0]["tags"],
        json!(["apple", "new", "sky"])
    );
    v.write("A.md", &source.replace("Survey", "Local"));
    v.provider
        .edit(|snapshot| snapshot["reminders"][0]["title"] = json!("[Review] Remote"));
    let result = v.run(&[]).unwrap();
    assert!(result.detail().contains("title"));
    assert!(v.text("A.md").contains("Local"));
    assert_eq!(
        v.provider.data()["reminders"][0]["title"],
        "[Review] Remote"
    );
}

#[test]
fn incoming_creation_recovers_after_a_lost_receipt_and_dirty_drafts_wait() {
    let mut data = fixture();
    let mut row = reminder("new", "[Review] Observe");
    row["completed"] = json!(true);
    row["notes"] = json!("\n# Context\n");
    data["reminders"] = json!([row]);
    let v = Workspace::new(data);
    let mut engine = v.engine();
    let Effect::Local(action) = engine.next(&BTreeSet::new()).unwrap() else {
        panic!()
    };
    engine.local(action, |_, _| panic!()).unwrap();
    drop(engine);
    assert!(matches!(
        v.state().pending,
        Some(state::Pending::Import { .. })
    ));
    v.run(&[]).unwrap();
    assert!(v.state().pending.is_none());
    let path = "Planning/Actions/Observe.md";
    let before = v.text(path);
    assert!(
        before.contains("task-stage: review")
            && before.contains("task-status: done")
            && before.ends_with("\n# Context\n")
    );
    assert_eq!(
        v.folder
            .scan_tasks(&TaskIndex::default())
            .unwrap()
            .notes
            .len(),
        1
    );
    v.provider
        .edit(|data| data["reminders"][0]["completed"] = json!(false));
    assert!(v.run(&[path]).unwrap().waiting);
    assert_eq!(before, v.text(path));
    v.run(&[]).unwrap();
    assert!(v.text(path).contains("task-status: open"));
    v.provider.edit(|data| data["reminders"] = json!([]));
    v.run(&[]).unwrap();
    assert!(v.text(path).contains("task-status: cancelled"));
    v.run(&[]).unwrap();
    assert_eq!(v.provider.data()["reminders"], json!([]));
}

#[test]
fn import_retry_cannot_bypass_a_reserved_filename_after_an_external_identity_edit() {
    let mut data = fixture();
    data["reminders"] = json!([reminder("new", "Gate")]);
    let v = Workspace::new(data);
    let mut engine = v.engine();
    let Effect::Local(create) = engine.next(&BTreeSet::new()).unwrap() else {
        panic!("missing import");
    };
    engine.local(create, |_, _| panic!()).unwrap();
    drop(engine);
    let file = "Planning/Actions/Gate.md";
    let original = v.text(file);
    let mut state = v.state();
    let receipt = state.pending.clone();
    assert!(matches!(
        receipt,
        Some(state::Pending::Import { planned: true, .. })
    ));
    let retry =
        |s: &mut Connection| super::settings::prepare_import_retry(s, &v.folder, &v.provider);
    assert!(retry(&mut state).unwrap_err().contains("already exists"));
    let edited = original.replace("reminders-id:", "old-id:");
    assert_ne!(original, edited);
    v.write(file, &edited);
    assert!(retry(&mut state).unwrap_err().contains("occupied"));
    assert_eq!(state.pending, receipt);
    assert!(v.run(&[]).err().unwrap().contains("occupies"));
    assert_eq!(v.text(file), edited);
    assert_eq!(v.provider.data()["reminders"].as_array().unwrap().len(), 1);
    assert!(!v.folder.path.join("Planning/Actions/Gate 1.md").exists());
    // A vanished note can be remade using its reserved identity. Keep
    // that reservation even after confirmation and check the path again.
    fs::remove_file(v.folder.path.join(file)).unwrap();
    retry(&mut state).unwrap();
    assert_eq!(state.pending, receipt);
    v.write(file, &original);
    v.run(&[]).unwrap();
    assert_eq!(v.state().pairs.len(), 1);
    assert!(v.state().pending.is_none());
    assert_eq!(
        v.folder
            .scan_tasks(&TaskIndex::default())
            .unwrap()
            .notes
            .len(),
        1
    );
    assert_eq!(v.provider.data()["reminders"].as_array().unwrap().len(), 1);
}

#[test]
fn interrupted_import_preserves_drafts_and_divergent_notes_until_both_copies_match() {
    let mut data = fixture();
    let mut row = reminder("a", "Import");
    row["notes"] = json!("Original body\n");
    data["reminders"] = json!([row]);
    let v = Workspace::new(data);
    let mut engine = v.engine();
    let Effect::Local(create) = engine.next(&BTreeSet::new()).unwrap() else {
        panic!()
    };
    engine.local(create, |_, _| panic!()).unwrap();
    drop(engine);
    let path = "Planning/Actions/Import.md";
    let before = v.state();
    assert!(matches!(
        before.pending,
        Some(state::Pending::Import { .. })
    ));
    assert!(v.run(&[path]).err().unwrap().contains("draft"));
    assert_eq!(v.state().revision, before.revision);
    let source = v.text(path).replace("Original body", "Local body");
    v.write(path, &source);
    assert!(v.run(&[]).err().unwrap().contains("different notes"));
    assert_eq!(v.state().revision, before.revision);
    assert!(v.state().pairs.is_empty());
    assert_eq!(v.text(path), source);
    assert_eq!(
        v.provider.data()["reminders"][0]["notes"],
        "Original body\n"
    );

    v.provider.edit(|data| {
        let row = &mut data["reminders"][0];
        row["notes"] = json!("Local body\n");
        row["title"] = json!("Updated");
        row["revision"] = json!("2");
    });
    v.run(&[]).unwrap();
    assert!(v.state().pending.is_none());
    assert_eq!(v.state().pairs.len(), 1);
    assert!(v.text(path).contains("Updated"));
    assert!(v.text(path).ends_with("Local body\n"));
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
fn interruption_after_export_never_replays_creation_automatically() {
    let v = Workspace::new(fixture());
    v.write("A.md", "---\ntype: task\n---\n");
    v.provider.interrupt.store(true, Ordering::SeqCst);
    assert!(v.run(&[]).is_err());
    assert!(matches!(
        v.state().pending,
        Some(state::Pending::Export { .. })
    ));
    assert!(v.run(&[]).is_err());
    assert_eq!(v.provider.data()["reminders"].as_array().unwrap().len(), 1);
    assert!(v.state().set_notes(false).is_err());
    let mut paused = v.state();
    paused.enabled = false;
    assert!(
        paused
            .stage_trash(
                &v.folder,
                |p| p.as_ref() == Path::new("A.md"),
                &Default::default()
            )
            .unwrap_err()
            .contains("interrupted reminder")
    );
    assert!(
        paused
            .stage_trash(&v.folder, |_| true, &Default::default())
            .is_err()
    );
    assert!(
        paused
            .stage_trash(&v.folder, |_| false, &Default::default())
            .unwrap()
            .is_empty()
    );
    assert!(paused.trash.is_empty() && paused.pending.is_some());
    v.storage.save(&mut paused).unwrap();
    let reopened = super::Reminders {
        connection: Some(v.state()),
        ..Default::default()
    };
    assert!(reopened.issue().unwrap().contains("already exist"));
    assert_eq!(reopened.detail(), reopened.issue().unwrap());
}

#[test]
fn a_separate_export_checks_the_approved_snapshot_and_task_and_consumes_one_attempt() {
    let v = Workspace::new(fixture());
    v.write("A.md", "---\ntype: task\ntask-title: Check release\n---\n");
    v.provider.interrupt.store(true, Ordering::SeqCst);
    assert!(v.run(&[]).is_err());
    let task = v.text("A.md");
    let original = v.provider.data()["reminders"][0].clone();
    let approve = || {
        let mut engine = v.engine();
        engine.scan().unwrap();
        let local = &engine.tasks[Path::new("A.md")];
        let Some(state::Pending::Export { approval, .. }) = &mut engine.state.pending else {
            panic!("lost creation receipt");
        };
        *approval = Some(state::ExportApproval {
            list_revision: engine.snapshot.metadata_revision,
            source_hash: super::engine::source_hash(&local.task),
        });
        v.storage.save(&mut engine.state).unwrap();
    };

    // The apparent absence was temporary. If the first write becomes
    // visible after confirmation, the next sync must stop before any effect.
    v.provider.edit(|data| data["reminders"] = json!([]));
    approve();
    v.provider
        .edit(|data| data["reminders"] = json!([original]));
    assert!(v.run(&[]).is_err());
    assert_eq!(v.provider.data()["reminders"].as_array().unwrap().len(), 1);
    assert_eq!(
        v.folder
            .scan_tasks(&TaskIndex::default())
            .unwrap()
            .notes
            .len(),
        1
    );

    v.provider.edit(|data| data["reminders"] = json!([]));
    approve();
    v.write("A.md", &format!("{task}A later edit"));
    assert!(v.run(&[]).is_err());
    v.write("A.md", &task);
    assert!(v.run(&["A.md"]).is_err());
    assert_eq!(v.provider.data()["reminders"], json!([]));

    // Lose this reply too, then restart. The explicit decision was used
    // before contacting Apple and can never authorize the next request.
    v.provider.interrupt.store(true, Ordering::SeqCst);
    assert!(v.run(&[]).is_err());
    assert!(matches!(
        v.state().pending,
        Some(state::Pending::Export { approval: None, .. })
    ));
    assert!(v.run(&[]).is_err());
    assert_eq!(v.provider.data()["reminders"].as_array().unwrap().len(), 1);
    assert_eq!(
        v.provider
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request["type"] == "section-upsert")
            .count(),
        2
    );
}

#[test]
fn oversized_creation_is_skipped_before_an_interruption_receipt_or_provider_write() {
    let v = Workspace::new(fixture());
    // The local note fits. Escaping it for the helper exceeds the wire limit.
    let large = format!(
        "---\ntype: task\ntask-title: Large\n---\n{}",
        "\"".repeat(525_000)
    );
    v.write("A.md", &large);
    v.write("B.md", "---\ntype: task\ntask-title: Small\n---\n");
    let outcome = v.run(&[]).unwrap();
    assert!(outcome.detail().contains("1 MiB"));
    assert!(v.state().pending.is_none());
    assert_eq!(v.state().pairs.len(), 1);
    assert_eq!(v.provider.data()["reminders"][0]["title"], "Small");
    assert_eq!(
        v.provider
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call["type"] == "section-upsert")
            .count(),
        1
    );
}

#[test]
fn reserved_prefixes_invalid_tags_and_divergent_notes_are_not_guessed() {
    for name in ["[Doing]", "[Review] [Doing] Duplicate", "  [Doing] Spaces"] {
        assert!(Shared::remote(&reminder("x", name), true).is_err());
    }
    let longest = format!("[Doing] {}", "🍎".repeat(2044));
    assert!(Shared::remote(&reminder("x", &longest), true).is_ok());
    assert!(Shared::remote(&reminder("x", &(longest + "x")), true).is_err());
    let mut invalid = fixture();
    invalid["reminders"] = json!([reminder("x", "Unsupported")]);
    invalid["reminders"][0]["notes"] = json!("a\0b");
    assert!(Snapshot::decode(&json!({"sectionSnapshot":invalid}), &list()).is_err());
    let mut row = reminder("x", "[Other] title");
    row["tags"] = json!(["one", "One"]);
    assert!(Shared::remote(&row, true).is_err());
    row["tags"] = json!([]);
    let mut local = Shared::remote(&row, true).unwrap();
    let mut remote = local.clone();
    local.body = Some("Local".into());
    remote.body = Some("Remote".into());
    assert!(local.merge(None, &local, &remote).is_err());
    assert_eq!(
        local
            .merge(Some(&hash("Local")), &local, &remote)
            .unwrap()
            .body,
        remote.body
    );
}

#[test]
fn trash_requires_an_acknowledged_id_and_unchanged_apple_revision() {
    for case in [
        "missing",
        "unacknowledged",
        "changed",
        "retagged",
        "confirmed",
    ] {
        let v = Workspace::new(fixture());
        v.write("A.md", SOURCE);
        v.run(&[]).unwrap();
        let mut state = v.state();
        if case != "missing" {
            let staged = state
                .stage_trash(&v.folder, |_| true, &BTreeSet::new())
                .unwrap();
            assert_eq!(staged.len(), 1);
            v.storage.save(&mut state).unwrap();
            if case != "unacknowledged" {
                state.settle_trash(staged, |_| true);
                v.storage.save(&mut state).unwrap();
            }
        }
        fs::remove_file(v.folder.path.join("A.md")).unwrap();
        if case == "changed" {
            v.provider
                .edit(|snapshot| snapshot["reminders"][0]["revision"] = json!("newer"));
        }
        if case == "retagged" {
            v.provider
                .edit(|snapshot| snapshot["reminders"][0]["tags"] = json!(["new"]));
        }
        let outcome = v.run(&[]).unwrap();
        assert_eq!(
            v.provider.data()["reminders"]
                .as_array()
                .unwrap()
                .is_empty(),
            case == "confirmed",
            "{case}"
        );
        assert_eq!(outcome.warnings.is_empty(), case == "confirmed", "{case}");
    }
}

#[test]
fn detached_deletions_do_not_recreate_restored_copies_or_reserve_old_filenames() {
    for confirmed in [false, true] {
        let v = Workspace::new(fixture());
        v.write("A.md", SOURCE);
        v.run(&[]).unwrap();
        let source = v.text("A.md");
        let remote = v.provider.data()["reminders"].clone();
        let mut state = v.state();
        let section = state.sections.keys().next().unwrap().clone();
        if confirmed {
            let staged = state
                .stage_trash(&v.folder, |_| true, &BTreeSet::new())
                .unwrap();
            state.settle_trash(staged, |_| true);
            v.storage.save(&mut state).unwrap();
        } else {
            v.provider.edit(|data| data["reminders"] = json!([]));
        }
        fs::remove_file(v.folder.path.join("A.md")).unwrap();
        assert!(v.run(&[]).unwrap().warnings.is_empty());
        assert!(v.state().pairs.values().next().unwrap().deleted);
        assert!(v.state().trash.is_empty());
        assert!(
            v.engine()
                .plan_removal(&section, &BTreeSet::new(), false)
                .is_ok()
        );
        v.write("A.md", &source);
        v.run(&[]).unwrap();
        assert_eq!(v.provider.data()["reminders"], json!([]));
        assert_eq!(v.text("A.md"), source);
        assert!(
            v.engine()
                .plan_removal(&section, &BTreeSet::new(), false)
                .is_err()
        );
        fs::remove_file(v.folder.path.join("A.md")).unwrap();
        v.provider.edit(|data| data["reminders"] = remote);
        v.run(&[]).unwrap();
        assert!(
            v.folder
                .scan_tasks(&TaskIndex::default())
                .unwrap()
                .notes
                .is_empty()
        );
        v.provider.edit(|data| data["reminders"] = json!([]));
        v.write("A.md", &SOURCE.replace("Study", "New task"));
        assert!(v.run(&[]).unwrap().warnings.is_empty());
        assert_eq!(
            v.provider.data()["reminders"][0]["title"],
            "[Doing] New task"
        );
    }
}

#[test]
fn incoming_rename_and_task_moves_preserve_pins_and_wait_for_drafts() {
    let v = Workspace::new(fixture());
    v.write("A.md", SOURCE);
    v.write(".todo/taskboard.json",r#"{"projects":[{"name":"Lab","colorId":"rose","hidden":true}],"pinnedTasks":["A.md"],"extra":42}"#);
    v.run(&[]).unwrap();
    let before = v.text("A.md");
    v.provider
        .edit(|data| data["sections"][0]["title"] = json!("Observatory"));
    assert!(v.run(&["A.md"]).is_err());
    assert_eq!(v.text("A.md"), before);
    v.run(&[]).unwrap();
    let manifest: Value = serde_json::from_str(&v.text(".todo/taskboard.json")).unwrap();
    assert_eq!(manifest["pinnedTasks"], json!(["A.md"]));
    assert_eq!(manifest["extra"], 42);
    assert_eq!(
        manifest["projects"][0],
        json!({"name":"Observatory","colorId":"rose","hidden":true})
    );
    assert!(v.text("A.md").contains("task-project: \"Observatory\""));
    v.provider
        .edit(|data| data["reminders"][0]["sectionId"] = Value::Null);
    v.run(&[]).unwrap();
    assert!(v.text("A.md").contains("task-project: \"Inbox\""));
}

#[test]
fn note_opt_out_omits_apple_notes_and_reenabling_never_overwrites_divergent_text() {
    let v = Workspace::new(fixture());
    let mut state = v.state();
    state.set_notes(false).unwrap();
    v.storage.save(&mut state).unwrap();
    v.write("A.md", SOURCE);
    v.run(&[]).unwrap();
    assert!(
        v.provider
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c["type"] == "section-upsert")
            .all(|c| c["reminder"].get("notes").is_none())
    );
    v.provider
        .edit(|data| data["reminders"][0]["notes"] = json!("Apple only"));
    v.run(&[]).unwrap();
    let local = v.text("A.md");
    assert!(local.ends_with("- [ ] Observe\n"));
    let mut state = v.state();
    state.set_notes(true).unwrap();
    v.storage.save(&mut state).unwrap();
    assert!(v.run(&[]).unwrap().detail().contains("both apps"));
    assert_eq!(local, v.text("A.md"));
    assert_eq!(v.provider.data()["reminders"][0]["notes"], "Apple only");
}

fn project() -> (Workspace, String) {
    let v = Workspace::new(fixture());
    v.write(".todo/taskboard.json",r#"{"projects":[{"name":"Lab","colorId":"rose"},{"name":"Reading","colorId":"mint"}],"extra":42}"#);
    v.write("A.md", SOURCE);
    v.write("B.md", &SOURCE.replace("Study", "Report"));
    v.write(
        "C.md",
        &SOURCE.replace("Lab", "Reading").replace("Study", "Read"),
    );
    v.run(&[]).unwrap();
    let state = v.state();
    let id = state
        .sections
        .into_iter()
        .find(|(_, name)| name == "Lab")
        .unwrap()
        .0;
    (v, id)
}

fn move_to_fixture_trash(v: &Workspace, task: &super::TaskNote) -> Result<()> {
    let path = v.folder.path.join(&task.path);
    let source = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    task.verify(&source).map_err(|e| e.to_string())?;
    let trash = v._temp.path().join("trash");
    fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
    fs::rename(&path, trash.join(&task.path)).map_err(|e| e.to_string())
}

#[test]
fn section_removal_rejects_open_new_or_edited_members_before_touching_either_copy() {
    for case in ["added", "changed", "new-reminder", "revision", "moved"] {
        let (v, id) = project();
        let mut engine = v.engine();
        let open = BTreeSet::from([Path::new("A.md").into()]);
        assert!(engine.plan_removal(&id, &open, false).is_err());
        let plan = engine.plan_removal(&id, &BTreeSet::new(), false).unwrap();
        match case {
            "added" => v.write("New.md", SOURCE),
            "changed" => v.write("A.md", &v.text("A.md").replace("Ada", "Grace")),
            "new-reminder" => v.provider.edit(|data| {
                let mut row = reminder("more", "Extra");
                row["sectionId"] = json!(id);
                data["reminders"].as_array_mut().unwrap().push(row);
            }),
            "revision" => v
                .provider
                .edit(|data| data["reminders"][0]["revision"] = json!("changed")),
            "moved" => v
                .provider
                .edit(|data| data["reminders"][0]["sectionId"] = Value::Null),
            _ => unreachable!(),
        }
        let before = v.provider.data();
        let result = v
            .engine()
            .remove_project(plan, &BTreeSet::new(), &v.provider, |_| panic!());
        assert!(result.is_err(), "{case}");
        assert_eq!(v.provider.data(), before, "{case}");
        assert!(v.state().removal.is_none(), "{case}");
        assert!(v.folder.path.join("A.md").exists());
    }
}

#[test]
fn lost_section_delete_reply_resumes_only_the_exact_saved_plan_and_preserves_siblings() {
    let (v, id) = project();
    let open = BTreeSet::new();
    let plan = v.engine().plan_removal(&id, &open, false).unwrap();
    let sibling = v.text("C.md");
    v.provider.interrupt.store(true, Ordering::SeqCst);
    assert!(
        v.engine()
            .remove_project(plan.clone(), &open, &v.provider, |_| panic!())
            .is_err()
    );
    assert_eq!(v.state().removal, Some(plan.clone()));
    assert_eq!(v.provider.data()["sections"].as_array().unwrap().len(), 1);
    assert_eq!(v.provider.data()["reminders"].as_array().unwrap().len(), 1);
    assert!(v.run(&[]).is_err());
    let original = v.text("B.md");
    v.write("B.md", &original.replace("owner: Ada", "owner: Grace"));
    assert!(v.engine().plan_removal(&id, &open, false).is_err());
    v.write("B.md", &original);
    let mut count = 0;
    let retry = v.engine().plan_removal(&id, &open, false).unwrap();
    assert_eq!(retry, plan);
    assert!(
        v.engine()
            .remove_project(retry, &open, &v.provider, |task| {
                count += 1;
                if count == 2 {
                    return Err("Stopped after the first move".into());
                }
                move_to_fixture_trash(&v, task)
            })
            .is_err()
    );
    let retry = v.engine().plan_removal(&id, &open, false).unwrap();
    v.engine()
        .remove_project(retry, &open, &v.provider, |task| {
            move_to_fixture_trash(&v, task)
        })
        .unwrap();
    v.run(&[]).unwrap();
    assert!(v.state().removal.is_none());
    let pairs = v.state().pairs;
    assert_eq!(pairs.values().filter(|pair| !pair.deleted).count(), 1);
    assert_eq!(pairs.values().filter(|pair| pair.deleted).count(), 2);
    assert_eq!(
        v.provider.data()["sections"],
        json!([{"id":v.state().sections.first_key_value().unwrap().0,"title":"Reading"}])
    );
    let manifest: Value = serde_json::from_str(&v.text(".todo/taskboard.json")).unwrap();
    assert_eq!(manifest["extra"], 42);
    assert_eq!(
        manifest["projects"],
        json!([{"name":"Reading","colorId":"mint"}])
    );
    assert_eq!(v.text("C.md"), sibling);
    assert_eq!(
        v.provider
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|req| req["type"] == "delete-section")
            .count(),
        1
    );
    assert!(v._temp.path().join("trash/A.md").exists());
    assert!(v._temp.path().join("trash/B.md").exists());
}

#[test]
fn missing_section_waits_for_confirmation_then_keeps_previously_moved_notes() {
    let (v, id) = project();
    let before = v.text("A.md");
    let other = v
        .state()
        .sections
        .into_iter()
        .find(|(section, _)| section != &id)
        .unwrap()
        .0;
    v.provider.edit(|data| {
        data["sections"]
            .as_array_mut()
            .unwrap()
            .retain(|s| s["id"] != id);
        let rows = data["reminders"].as_array_mut().unwrap();
        rows.retain(|r| r["title"] != "[Doing] Report");
        let kept = rows
            .iter_mut()
            .find(|r| r["title"] == "[Doing] Study")
            .unwrap();
        kept["sectionId"] = json!(other);
        kept["revision"] = json!("moved");
        kept["dueDate"] = json!("2027-03-04");
    });
    let outcome = v.run(&[]).unwrap();
    assert!(outcome.detail().contains("missing"));
    assert_eq!(v.text("A.md"), before);
    assert!(v.folder.path.join("B.md").exists());
    let open = BTreeSet::new();
    let plan = v.engine().plan_removal(&id, &open, true).unwrap();
    v.engine()
        .remove_project(plan, &open, &v.provider, |task| {
            move_to_fixture_trash(&v, task)
        })
        .unwrap();
    v.run(&[]).unwrap();
    let pairs = v.state().pairs;
    assert_eq!(pairs.values().filter(|pair| !pair.deleted).count(), 2);
    assert_eq!(pairs.values().filter(|pair| pair.deleted).count(), 1);
    assert!(v.text("A.md").contains("task-project: \"Reading\""));
    assert!(v.text("A.md").contains("task-due: 2027-03-04"));
    assert!(!v._temp.path().join("trash/A.md").exists());
    assert!(v._temp.path().join("trash/B.md").exists());
    assert!(
        v.provider
            .calls
            .lock()
            .unwrap()
            .iter()
            .all(|req| req["type"] != "delete-section")
    );
}

#[test]
fn pending_import_recovers_with_the_original_baseline_after_an_apple_edit() {
    let mut data = fixture();
    data["reminders"] = json!([reminder("a", "New")]);
    let v = Workspace::new(data);
    let mut engine = v.engine();
    let Effect::Local(create) = engine.next(&BTreeSet::new()).unwrap() else {
        panic!()
    };
    engine.local(create, |_, _| panic!()).unwrap();
    drop(engine);
    v.provider.edit(|data| {
        let row = &mut data["reminders"][0];
        row["revision"] = json!("2");
        row["title"] = json!("Edited");
    });
    v.run(&[]).unwrap();
    assert!(v.state().pending.is_none());
    assert!(v.text("Planning/Actions/New.md").contains("Edited"));
    assert_eq!(v.state().pairs.len(), 1);
    assert_eq!(v.provider.data()["reminders"].as_array().unwrap().len(), 1);
}

#[test]
fn a_protected_pair_with_a_new_native_id_never_imports_a_duplicate() {
    let mut data = fixture();
    data["reminders"] = json!([reminder("a", "New")]);
    let v = Workspace::new(data);
    v.run(&[]).unwrap();
    v.provider
        .edit(|data| data["reminders"][0]["id"] = json!("new-id"));
    assert!(v.run(&["Planning/Actions/New.md"]).unwrap().waiting);
    assert_eq!(
        v.folder
            .scan_tasks(&TaskIndex::default())
            .unwrap()
            .notes
            .len(),
        1
    );
    v.run(&[]).unwrap();
    assert_eq!(v.state().pairs.values().next().unwrap().native, "new-id");
}

#[test]
fn stale_provider_guards_and_duplicate_note_ids_stop_replay() {
    let v = Workspace::new(fixture());
    v.write("A.md", SOURCE);
    let mut engine = v.engine();
    let Effect::Apple(input) = engine.next(&BTreeSet::new()).unwrap() else {
        panic!()
    };
    v.provider
        .edit(|snapshot| snapshot["list"]["title"] = json!("Changed"));
    assert!(engine.remote(input, &v.provider).is_err());
    assert_eq!(v.provider.data()["sections"], json!([]));
    v.run(&[]).unwrap();
    v.write("B.md", &v.text("A.md"));
    assert!(v.run(&[]).is_err());
    assert_eq!(v.provider.data()["reminders"].as_array().unwrap().len(), 1);
}

impl super::AppView {
    pub(in crate::standalone) fn interrupted_reminder_fixture(
        &mut self,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> Arc<Fake> {
        let provider = Arc::new(Fake::new(fixture()));
        provider.interrupt.store(true, Ordering::SeqCst);
        self.reminders.setup_provider = Some(provider.clone());
        let store = self.reminder_storage().unwrap();
        let mut connection = store.connect(list()).unwrap();
        connection.enabled = true;
        store.save(&mut connection).unwrap();
        self.bind_reminders(w, cx);
        self.sync_reminders(w, cx);
        provider
    }

    pub(in crate::standalone) fn use_reminder_setup_fixture(&mut self) {
        self.reminders.setup_provider = Some(Arc::new(Fake::new(fixture())));
    }

    pub(in crate::standalone) fn reminder_fixture(
        &mut self,
        sync: bool,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let store = self.reminder_storage().unwrap();
        let mut connection = store.connect(list()).unwrap();
        self.bind_reminders(w, cx);
        if sync {
            connection.enabled = true;
            store.save(&mut connection).unwrap();
            self.reminders.connection = Some(connection);
            let mut data = fixture();
            data["reminders"] = json!([reminder("remote", "From Apple")]);
            self.reminders.setup_provider = Some(Arc::new(Fake::new(data)));
            self.sync_reminders(w, cx);
        }
    }
}

#[test]
fn saved_project_rename_updates_apple_once_and_waits_for_unsaved_members() {
    let v = Workspace::new(fixture());
    v.write("A.md", SOURCE);
    v.run(&[]).unwrap();
    let mut state = v.state();
    let id = state.sections.first_key_value().unwrap().0.clone();
    state.renames.insert(id.clone(), "Lab notes".to_owned());
    v.storage.save(&mut state).unwrap();
    v.write(
        ".todo/taskboard.json",
        r#"{"projects":[{"name":"Lab notes","colorId":"rose"}]}"#,
    );
    assert!(v.run(&["A.md"]).is_err());
    assert_eq!(v.provider.data()["sections"][0]["title"], "Lab");
    v.write(
        "A.md",
        &v.text("A.md")
            .replace("task-project: Lab", "task-project: Lab notes"),
    );
    v.run(&[]).unwrap();
    assert_eq!(
        v.provider.data()["sections"],
        json!([{"id":id,"title":"Lab notes"}])
    );
    assert!(v.state().renames.is_empty());
    assert_eq!(v.provider.data()["reminders"][0]["sectionId"], id);
}

#[test]
fn apple_tag_capitalization_does_not_trigger_a_write_or_change_the_local_spelling() {
    let v = Workspace::new(fixture());
    v.write("A.md", SOURCE);
    v.run(&[]).unwrap();
    let before = v.text("A.md");
    v.provider
        .edit(|data| data["reminders"][0]["tags"] = json!(["Sky", "Old"]));
    let remote = v.provider.data();
    v.run(&[]).unwrap();
    assert_eq!(remote, v.provider.data());
    assert_eq!(before, v.text("A.md"));
}

#[test]
fn discovery_keeps_read_only_list_names_but_never_requests_their_contents() {
    struct Discovery;
    impl Provider for Discovery {
        fn request(&self, input: Value) -> Result<Value> {
            assert_eq!(
                input,
                json!({"type":"snapshot","calendarIds":[],"requestAccess":true})
            );
            let mut shared = list();
            shared.id = "shared".into();
            shared.writable = false;
            shared.title = "Shared".into();
            let mut unknown = shared.clone();
            unknown.source_id.clear();
            Ok(json!({"snapshot":{"lists":[shared, unknown, list()], "sources":[]}}))
        }
    }
    let choices = Discovery.connect().unwrap();
    assert_eq!(choices.lists.len(), 2);
    assert_eq!(choices.lists[0], list());
    let shared = &choices.lists[1];
    assert!(!shared.writable);
    assert!(Discovery.snapshot(shared).is_err());
    let dir = tempfile::tempdir().unwrap();
    let folder = Folder::open(dir.path()).unwrap();
    let store = Storage::new(&Store::at(&dir.path().join("prefs")), &folder);
    assert!(store.connect(shared.clone()).is_err());
    assert!(store.read().unwrap().is_none());
}

#[test]
fn settings_status_tracks_the_active_workspace_and_pending_scope() {
    let mut reminders = super::Reminders::default();
    let workspace = Some(Path::new("/Example/Observatory"));
    assert!(reminders.summary(workspace).is_none());
    reminders.connection = Some(Connection::new(list()));
    let summary = reminders.summary(workspace).unwrap();
    assert_eq!(summary.identity, "Research in Fixture for Observatory");
    assert_eq!(summary.status, "Paused");
    assert!(!summary.synced && !reminders.notes_locked());
    reminders.connection.as_mut().unwrap().enabled = true;
    assert_eq!(
        reminders.summary(None).unwrap().status,
        "Waiting for changes"
    );
    reminders.connection.as_mut().unwrap().last_sync = Some("2026-12-22 07:04".into());
    let summary = reminders.summary(None).unwrap();
    assert_eq!(summary.status, "Synced at 07:04");
    assert_eq!(summary.identity, "Research in Fixture");
    assert!(summary.synced && summary.detail.contains("2026-12-22"));
    reminders.waiting = true;
    let summary = reminders.summary(workspace).unwrap();
    assert_eq!(summary.status, "Waiting for saved changes");
    assert!(!summary.synced);
    reminders.running = true;
    assert_eq!(reminders.summary(None).unwrap().status, "Syncing…");
    reminders.running = false;
    reminders.waiting = false;
    reminders.connection.as_mut().unwrap().trash.insert(
        "task".into(),
        state::Deletion {
            revision: "11".into(),
            confirmed: false,
        },
    );
    let summary = reminders.summary(workspace).unwrap();
    assert_eq!(summary.status, "Needs attention");
    assert!(summary.issue.unwrap().contains("deletion"));
    assert!(reminders.notes_locked());
    let state = reminders.connection.as_mut().unwrap();
    state.trash.clear();
    state.enabled = false;
    state.disconnect().unwrap();
    assert!(!reminders.notes_locked());
    assert!(reminders.summary(workspace).is_none());
}

#[path = "engine/tests.rs"]
mod engine_tests;

mod runtime;
