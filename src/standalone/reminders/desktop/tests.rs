use super::super::{model, note};
use super::*;
use crate::standalone::explorer::Store;
use serde_json::{Value, json};
use std::os::unix::fs::symlink;

const ID: &str = "da89dcad-556b-4ce2-a8f2-527c93d2ccef";
const NOTES: &str = "\nA private note from Obim.\n";
const CONTAINER: &str = "obim-section:list%3A1:lab%2F%E2%98%85";

struct Fixture {
    temp: tempfile::TempDir,
    folder: Folder,
    list: List,
    store: Store,
    profile: Profile,
    checkpoint: Value,
    owner: Value,
    apple: Value,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let root = base.join("Workspace");
        fs::create_dir(&root).unwrap();
        let folder = Folder::open(&root).unwrap();
        let store = Store::at(&base.join("Obim Editor/Explorer"));
        let profile = Storage::new(&store, &folder).desktop.profiles[0].clone();
        fs::create_dir_all(profile.owners.parent().unwrap()).unwrap();
        assert_eq!(
            profile.sections,
            base.join("obim/apple-reminders").join(format!(
                "{}.sections.json",
                hash(folder.path.to_str().unwrap())
            ))
        );
        // Written with Electron's createTaskMarkdown, setRemindersSyncId and
        // taskReminderFields. Both the v3 and Apple snapshot validators accept it.
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../tests/data/reminders-interchange.json"
        ))
        .unwrap();
        let list: List = serde_json::from_value(fixture["snapshot"]["list"].clone()).unwrap();
        let owner = json!({"version":1,"lists":[{"sourceId":list.source_id,
            "calendarId":list.id,"workspacePath":folder.path}]});
        let checkpoint = fixture["checkpoint"].clone();
        let apple = json!({"sectionSnapshot":fixture["snapshot"]});
        fs::write(
            folder.path.join("Renamed.md"),
            fixture["source"].as_str().unwrap(),
        )
        .unwrap();
        Self {
            temp,
            folder,
            store,
            profile,
            list,
            checkpoint,
            owner,
            apple,
        }
    }

    fn storage(&self) -> Storage {
        Storage::new(&self.store, &self.folder)
    }

    fn save(&self) {
        fs::write(&self.profile.sections, self.checkpoint.to_string()).unwrap();
        fs::write(&self.profile.owners, self.owner.to_string()).unwrap();
    }

    fn prepare(&self) -> Result<Setup> {
        Setup::prepare(
            self.storage(),
            &self.folder,
            Snapshot::decode(&self.apple, &self.list)?,
        )
    }
}

#[test]
fn explicit_checkpoint_transfer_is_paused_uses_ids_and_never_copies_bodies() {
    let v = Fixture::new();
    v.save();
    let before = fs::read(&v.profile.sections).unwrap();
    let setup = v.prepare().unwrap();
    assert!(setup.reuse);
    assert!(v.storage().read().unwrap().is_none());
    setup.commit(&v.folder).unwrap();
    let connection = v.storage().read().unwrap().unwrap();
    assert!(connection.connected && !connection.enabled && connection.notes);
    assert_eq!(connection.sections.len(), 1);
    assert_eq!(connection.sections["lab/★"], "Lab");
    let pair = &connection.pairs[ID];
    assert_eq!(&*pair.path, Path::new("Renamed.md"));
    assert_eq!(pair.revision, "62");
    assert_eq!(pair.common.stage, note::Stage::Doing);
    assert_eq!(pair.common.title, "Study");
    assert_eq!(pair.common.due.unwrap().to_string(), "2027-01-03");
    assert_eq!(pair.common.tags, ["a", "é"]);
    assert_eq!(pair.common.section.as_deref(), Some("lab/★"));
    assert_eq!(pair.notes_hash, Some(model::hash(NOTES)));
    assert!(pair.common.body.is_none() && !pair.deleted);
    let catalog = fs::read_to_string(
        v.store
            .reminders_dir()
            .unwrap()
            .join("reminders-connections.json"),
    )
    .unwrap();
    assert!(!catalog.contains("private note"));
    assert_eq!(fs::read(&v.profile.sections).unwrap(), before);
    assert_eq!(
        fs::read_to_string(&v.profile.owners).unwrap(),
        v.owner.to_string()
    );
}

#[test]
fn preferences_and_detached_identities_survive_transfer_without_a_live_target() {
    let mut v = Fixture::new();
    v.checkpoint["engine"]["syncNotes"] = json!(false);
    v.checkpoint["engine"]["links"][ID]["detached"] = json!(true);
    v.apple["sectionSnapshot"]["reminders"] = json!([]);
    fs::remove_file(v.folder.path.join("Renamed.md")).unwrap();
    v.save();
    let setup = v.prepare().unwrap();
    assert!(setup.reuse && !setup.state.notes);
    assert!(setup.state.pairs[ID].deleted);
    assert!(setup.state.pairs[ID].notes_hash.is_none());
}

#[test]
fn saved_list_and_native_ownership_exclude_other_folders_even_when_paused() {
    let mut v = Fixture::new();
    v.owner["lists"][0]["workspacePath"] = json!("/Other");
    v.save();
    assert!(
        v.storage()
            .reserved_lists()
            .unwrap()
            .contains(&("local".into(), "list:1".into()))
    );
    assert!(v.prepare().is_err());
    v.owner["lists"][0]["workspacePath"] = json!(v.folder.path);
    v.save();
    assert!(v.storage().reserved_lists().unwrap().is_empty());
    let preview = v.prepare().unwrap();
    v.owner["lists"][0]["workspacePath"] = json!("/Changed");
    v.save();
    assert!(preview.commit(&v.folder).is_err());
    assert!(v.storage().read().unwrap().is_none());
}

#[test]
fn invalid_metadata_and_interrupted_operations_never_become_a_new_setup() {
    let mut v = Fixture::new();
    let original = v.checkpoint.clone();
    for (field, value) in [
        ("enabled", json!(true)),
        ("pendingCreate", json!({})),
        ("pendingContainerDeletion", json!({})),
        ("taskDeletionIntents", json!([ID])),
        ("legacyCleanup", json!(true)),
        ("syncNotes", json!(null)),
        ("sourceId", json!("different")),
        ("version", json!(3)),
    ] {
        v.checkpoint = original.clone();
        v.checkpoint["engine"][field] = value;
        v.save();
        assert!(v.prepare().is_err(), "{field}");
    }
    for (field, value) in [
        ("revision", json!("")),
        ("revision", json!("a")),
        ("externalId", json!("other")),
        ("path", json!("../Renamed.md")),
        ("path", json!("/outside.md")),
        ("sourceHash", json!("invalid")),
    ] {
        v.checkpoint = original.clone();
        v.checkpoint["engine"]["links"][ID][field] = value;
        v.save();
        assert!(v.prepare().is_err(), "{field}");
    }
    v.checkpoint = original.clone();
    v.checkpoint["engine"]["links"][ID]["base"]["calendarId"] = json!("obim-section:elsewhere:");
    v.save();
    assert!(v.prepare().is_err());
    v.checkpoint = original;
    v.save();
    fs::remove_file(&v.profile.owners).unwrap();
    assert!(v.prepare().is_err());
    assert!(v.storage().read().unwrap().is_none());
}

#[test]
fn symlink_incomplete_primary_duplicate_profiles_or_pending_legacy_stop_setup() {
    let v = Fixture::new();
    v.save();
    let backup = v.profile.sections.with_extension("json.bak");
    fs::rename(&v.profile.sections, &backup).unwrap();
    assert!(v.prepare().is_err());
    symlink(&backup, &v.profile.sections).unwrap();
    assert!(v.prepare().is_err());
    fs::remove_file(&v.profile.sections).unwrap();
    fs::rename(&backup, &v.profile.sections).unwrap();
    let development = v.storage().desktop.profiles[1].clone();
    fs::create_dir_all(development.owners.parent().unwrap()).unwrap();
    fs::copy(&v.profile.sections, &development.sections).unwrap();
    fs::copy(&v.profile.owners, &development.owners).unwrap();
    assert!(v.prepare().is_err());
    fs::remove_file(&development.sections).unwrap();
    fs::remove_file(&development.owners).unwrap();
    let mut legacy = json!({"version":2,"enabled":false,"mappings":[],"links":{}});
    fs::write(&v.profile.legacy, legacy.to_string()).unwrap();
    assert!(v.prepare().unwrap().reuse);
    legacy["pendingCreate"] = json!({});
    fs::write(&v.profile.legacy, legacy.to_string()).unwrap();
    assert!(v.prepare().is_err());
    assert!(v.storage().read().unwrap().is_none());
}

#[test]
fn resumed_electron_sync_stops_an_active_native_run_before_its_next_effect() {
    let mut v = Fixture::new();
    v.save();
    v.prepare().unwrap().commit(&v.folder).unwrap();
    let storage = v.storage();
    let mut state = storage.read().unwrap().unwrap();
    state.enabled = true;
    storage.save(&mut state).unwrap();
    storage.check(&state).unwrap();
    v.checkpoint["engine"]["enabled"] = json!(true);
    v.save();
    assert!(storage.check(&state).is_err());
    assert!(v.storage().check(&state).is_err());
    state.enabled = false;
    v.storage().save(&mut state).unwrap();
    assert!(!v.storage().read().unwrap().unwrap().enabled);
}

#[test]
fn no_desktop_metadata_means_an_ordinary_paused_connection_and_safe_catalog() {
    let v = Fixture::new();
    let setup = v.prepare().unwrap();
    assert!(!setup.reuse);
    setup.commit(&v.folder).unwrap();
    let state = v.storage().read().unwrap().unwrap();
    assert!(state.connected && !state.enabled && state.pairs.is_empty());
    let other = Folder::open(v.temp.path()).unwrap();
    let other = Storage::new(&v.store, &other);
    assert!(
        other
            .reserved_lists()
            .unwrap()
            .contains(&("local".into(), "list:1".into()))
    );
    let file = v
        .store
        .reminders_dir()
        .unwrap()
        .join("reminders-connections.json");
    fs::remove_file(&file).unwrap();
    assert!(v.storage().read().is_err());
    assert!(other.connect(v.list.clone()).is_err());
}

#[test]
fn large_pairing_history_uses_the_checkpoint_limit_without_expanding_preferences() {
    let v = Fixture::new();
    v.save();
    v.prepare().unwrap().commit(&v.folder).unwrap();
    let storage = v.storage();
    let mut state = storage.read().unwrap().unwrap();
    for i in 0..800 {
        let mut pair = state.pairs[ID].clone();
        pair.native = format!("reminder-{i}");
        pair.external = None;
        pair.common.title = "星".repeat(950);
        pair.path = Path::new(&format!("Task {i}.md")).into();
        state.pairs.insert(uuid::Uuid::new_v4().to_string(), pair);
    }
    storage.save(&mut state).unwrap();
    assert_eq!(storage.read().unwrap().unwrap(), state);
    let name = "reminders-connections.json";
    let path = v.store.reminders_dir().unwrap().join(name);
    assert!(fs::metadata(&path).unwrap().len() > 2 * 1024 * 1024);
    assert!(v.store.load_checked::<Value>(name).is_err());
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(LIMIT + 1).unwrap();
    assert!(storage.read().is_err());
    assert!(storage.save(&mut state).is_err());
    assert_eq!(fs::metadata(&path).unwrap().len(), LIMIT + 1);
}

#[test]
fn section_container_codec_accepts_only_canonical_uri_components_in_the_selected_list() {
    use checkpoint::section_id;
    assert_eq!(
        section_id(CONTAINER, "list:1").unwrap().as_deref(),
        Some("lab/★")
    );
    assert_eq!(
        section_id("obim-section:list%3A1:", "list:1").unwrap(),
        None
    );
    for invalid in [
        "other",
        "obim-section:list%3A1:%",
        "obim-section:list%3a1:",
        "obim-section:list%3A1:%00",
        "obim-section:list%3A1:%FF",
        "obim-section:list%3A1:a:b",
        "obim-section:other:abc",
        "obim-section:list%3A1:%61",
        "obim-section:list%3A1:é",
    ] {
        assert!(section_id(invalid, "list:1").is_err(), "{invalid}");
    }
}

#[test]
fn paused_legacy_mapping_can_coexist_with_a_valid_sections_connection() {
    let v = Fixture::new();
    v.save();
    let mut legacy = json!({"version":2,"enabled":false,"sourceId":"local",
        "mappings":[{"project":"Before","calendarId":"list:1"}],"links":{}});
    fs::write(&v.profile.legacy, legacy.to_string()).unwrap();
    assert_eq!(
        v.storage().desktop.preferred_list().unwrap(),
        Some(("local".into(), "list:1".into()))
    );
    v.prepare().unwrap().commit(&v.folder).unwrap();
    legacy["enabled"] = json!(true);
    fs::write(&v.profile.legacy, legacy.to_string()).unwrap();
    assert!(v.storage().desktop.preferred_list().is_err());
    let mut state = v.storage().read().unwrap().unwrap();
    state.enabled = true;
    assert!(v.storage().save(&mut state).is_err());
}

#[test]
fn missing_native_pairing_cannot_enable_before_an_explicit_reconnect() {
    let v = Fixture::new();
    v.prepare().unwrap().commit(&v.folder).unwrap();
    v.save();
    let storage = v.storage();
    let mut native = storage.read().unwrap().unwrap();
    native.enabled = true;
    for _ in 0..2 {
        assert!(storage.save(&mut native).is_err());
    }
    assert!(storage.read().unwrap().unwrap().pairs.is_empty());
    native.enabled = false;
    native.disconnect().unwrap();
    storage.save(&mut native).unwrap();
    let proposal = v.prepare().unwrap();
    assert!(proposal.reuse);
    proposal.commit(&v.folder).unwrap();
    assert_eq!(
        v.storage().read().unwrap().unwrap().pairs[ID].native,
        "native"
    );
}

#[test]
fn a_newly_recovered_pair_uses_the_verified_live_revision_without_synthesizing_note_text() {
    let mut v = Fixture::new();
    let link = &mut v.checkpoint["engine"]["links"][ID];
    link.as_object_mut().unwrap().remove("revision");
    link["base"].as_object_mut().unwrap().remove("notes");
    v.save();
    let setup = v.prepare().unwrap();
    assert_eq!(setup.state.pairs[ID].revision, "62");
    assert!(setup.state.pairs[ID].notes_hash.is_none());
    v.apple["sectionSnapshot"]["reminders"][0]["externalId"] = json!("changed");
    assert!(v.prepare().is_err());
}

#[test]
fn a_completed_project_deletion_keeps_detached_links_without_restoring_a_section() {
    let mut v = Fixture::new();
    let entry = &mut v.checkpoint["engine"]["mappings"][1];
    entry["deleted"] = json!(true);
    entry["detached"] = json!(true);
    v.apple["sectionSnapshot"]["sections"] = json!([]);
    v.apple["sectionSnapshot"]["reminders"] = json!([]);
    v.save();
    assert!(v.prepare().is_err());
    v.checkpoint["engine"]["links"][ID]["detached"] = json!(true);
    v.save();
    let state = v.prepare().unwrap().state;
    assert!(state.sections.is_empty() && state.pairs[ID].deleted);
}

#[test]
fn active_pending_or_unowned_profiles_cannot_offer_list_creation() {
    let mut v = Fixture::new();
    assert_eq!(v.storage().desktop.preferred_list().unwrap(), None);
    v.checkpoint["engine"]["enabled"] = json!(true);
    v.save();
    assert!(v.storage().desktop.preferred_list().is_err());
    v.checkpoint["engine"]["enabled"] = json!(false);
    v.checkpoint["engine"]["pendingCreate"] = json!({"direction":"to-apple"});
    v.save();
    assert!(v.storage().desktop.preferred_list().is_err());
    v.checkpoint["engine"]
        .as_object_mut()
        .unwrap()
        .remove("pendingCreate");
    v.owner["lists"] = json!([]);
    v.save();
    assert!(v.storage().desktop.preferred_list().is_err());
    assert!(v.storage().read().unwrap().is_none());
}

#[test]
fn first_native_sync_of_an_electron_pair_is_a_read_only_exchange() {
    use super::super::{Effect, Engine, Provider};
    use std::sync::Arc;

    struct ReadOnly(Value);
    impl Provider for ReadOnly {
        fn request(&self, input: Value) -> Result<Value> {
            assert_eq!(
                input["type"], "section-snapshot",
                "unexpected Apple write {input}"
            );
            assert!(input.get("requestAccess").is_none());
            Ok(self.0.clone())
        }
    }

    let v = Fixture::new();
    v.save();
    let source = fs::read_to_string(v.folder.path.join("Renamed.md")).unwrap();
    let stored = fs::read(&v.profile.sections).unwrap();
    v.prepare().unwrap().commit(&v.folder).unwrap();
    let storage = v.storage();
    let mut state = storage.read().unwrap().unwrap();
    assert_eq!(state.pairs[ID].source_hash.as_ref(), Some(&hash(&source)));
    state.enabled = true;
    storage.save(&mut state).unwrap();
    let provider = ReadOnly(v.apple.clone());
    let root = Arc::new(Folder::open(&v.folder.path).unwrap());
    let mut engine = Engine::start(state, storage, root, "Tasks".into(), &provider).unwrap();
    assert!(matches!(
        engine.next(&BTreeSet::new()).unwrap(),
        Effect::Done
    ));
    assert!(engine.warnings.is_empty(), "{}", engine.detail());
    assert_eq!(engine.state.pairs.len(), 1);
    assert_eq!(
        fs::read_to_string(v.folder.path.join("Renamed.md")).unwrap(),
        source
    );
    assert!(!v.folder.path.join("Tasks").exists());
    assert_eq!(fs::read(&v.profile.sections).unwrap(), stored);
}
