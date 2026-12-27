use super::*;
use serde_json::{Value, json};

const TASK: &str = "---\ntype: task\ntask-project: Research\nowner: Ada # keep\n---\n- [ ] Read\n";
const CONFIG: &str = r#"{"projects":[{"name":"Research","colorId":"indigo","calendar":"keep"}],"taskOrder":["A.md","Missing.md"],"pinnedTasks":["A.md"],"custom":14}"#;

fn manifest(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn board(dir: &Path) -> Host {
    let mut h = Host::new();
    h.choose(dir);
    h.keys("cmd-alt-t");
    h
}

fn rename_first(h: &mut Host) {
    h.keys("g down right down enter");
    assert!(h.update(|app, _, _| app.tasks.editing()));
}

#[test]
fn rename_includes_completed_cancelled_and_filtered_notes_and_preserves_every_other_field() {
    let dir = tempfile::tempdir().unwrap();
    let config = put(dir.path(), ".todo/taskboard.json", CONFIG);
    let inputs = [
        ("A.md", TASK.to_owned()),
        (
            "Notes/B.markdown",
            TASK.replace("Research", "reSEarch\ntask-status: done")
                .replace('\n', "\r\n"),
        ),
        (
            "C.md",
            TASK.replace("Research", "Research\ntask-status: cancelled"),
        ),
    ];
    for (name, source) in &inputs {
        put(dir.path(), name, source);
    }
    let mut h = Host::new();
    let store = super::super::super::Store::at(&dir.path().join("preferences"));
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-\\");
    h.keys("cmd-alt-t");
    h.keys("cmd-f n o m a t c h enter");
    rename_first(&mut h);
    h.keys("n e w space space i d e a s enter");
    assert!(!h.update(|app, _, _| app.tasks.editing()));
    for (name, source) in &inputs {
        let expected = source
            .replace("Research", "\"new ideas\"")
            .replace("reSEarch", "\"new ideas\"");
        assert_eq!(fs::read_to_string(dir.path().join(name)).unwrap(), expected);
    }
    let mut expected = serde_json::from_str::<Value>(CONFIG).unwrap();
    expected["projects"][0]["name"] = json!("new ideas");
    assert_eq!(manifest(&config), expected);
    h.update(|app, _, cx| {
        let prefs = app.explorer.task_preferences();
        assert_eq!(prefs.project, "new ideas");
        assert_eq!(prefs.filters.search, "nomatch");
        let ids = app.doc_views(app.editor.entity_id()).collect::<Vec<_>>();
        assert_eq!(ids.len(), 2);
        for id in ids {
            assert_eq!(
                app.tab_editor(id).read(cx).input.text(),
                TASK.replace("Research", "\"new ideas\"")
            );
            assert!(!app.tab_changed(id, cx));
        }
    });
    h.keys("escape escape cmd-z");
    assert_eq!(h.text(), TASK);
}

#[test]
fn delete_requires_confirmation_and_preserves_notes_order_and_pins() {
    let dir = tempfile::tempdir().unwrap();
    let config = put(dir.path(), ".todo/taskboard.json", CONFIG);
    let path = put(dir.path(), "A.md", TASK);
    let mut h = board(dir.path());
    h.keys("g down right end enter");
    h.answer("Cancel");
    assert_eq!(fs::read_to_string(&config).unwrap(), CONFIG);
    assert_eq!(fs::read_to_string(&path).unwrap(), TASK);
    h.keys("g down right end enter");
    h.answer("Delete");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        TASK.replace("task-project: Research\n", "")
    );
    let mut expected = serde_json::from_str::<Value>(CONFIG).unwrap();
    expected["projects"] = json!([]);
    assert_eq!(manifest(&config), expected);
    h.keys("g down right");
    assert!(h.update(|app, _, _| app.tasks.menu_row("Reset Inbox settings…").is_some()));
    // With no settings, keyboard navigation skips the disabled reset action.
    h.keys("end enter");
    assert!(!h.cx.has_pending_prompt());
    assert_eq!(
        manifest(&config)["projects"],
        json!([{"name":"Inbox","colorId":"blush"}])
    );
}

#[test]
fn resetting_configured_inbox_leaves_implicit_and_explicit_members_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let data = CONFIG
        .replace("Research", "iNbOx")
        .replace("\"indigo\"", "\"indigo\",\"hidden\":true");
    let config = put(dir.path(), ".todo/taskboard.json", &data);
    let first = put(dir.path(), "A.md", START);
    let source = TASK.replace("Research", "Inbox");
    let second = put(dir.path(), "B.md", &source);
    let mut h = board(dir.path());
    h.keys("g down right end enter");
    h.answer("Reset settings");
    assert_eq!(manifest(&config)["projects"], json!([]));
    assert_eq!(fs::read_to_string(first).unwrap(), START);
    assert_eq!(fs::read_to_string(second).unwrap(), source);
}

#[test]
fn an_unsaved_completion_and_its_pending_unpin_follow_the_new_project_until_save() {
    let dir = tempfile::tempdir().unwrap();
    let config = put(dir.path(), ".todo/taskboard.json", CONFIG);
    let path = put(dir.path(), "A.md", TASK);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-end x cmd-alt-t");
    h.keys("home cmd-enter");
    assert!(h.text().contains("task-status: done"));
    rename_first(&mut h);
    h.keys("m a p s enter");
    assert_eq!(fs::read_to_string(&path).unwrap(), TASK);
    assert_eq!(manifest(&config)["pinnedTasks"], json!(["A.md"]));
    let draft = h.text();
    assert!(
        draft.ends_with('x') && draft.contains("task-project: \"maps\""),
        "{draft}"
    );
    h.keys("escape cmd-s");
    assert_eq!(manifest(&config)["pinnedTasks"], json!([]));
    assert_eq!(fs::read_to_string(path).unwrap(), draft);
}

#[test]
fn changing_an_assignment_in_a_draft_overrides_the_old_project_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let config = put(dir.path(), ".todo/taskboard.json", CONFIG);
    let path = put(dir.path(), "A.md", TASK);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.update(|app, w, cx| app.edit_property(Some("task-project"), w, cx));
    h.draw();
    h.keys("o t h e r enter");
    let draft = h.text();
    assert!(draft.contains("task-project: \"other\""), "{draft}");
    h.keys("cmd-alt-t");
    rename_first(&mut h);
    h.keys("m a p s enter");
    assert_eq!(manifest(&config)["projects"][0]["name"], "maps");
    assert_eq!(h.text(), draft);
    assert_eq!(fs::read_to_string(path).unwrap(), TASK);
}

#[test]
fn retry_writes_only_unfinished_members_before_publishing_the_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let config = put(dir.path(), ".todo/taskboard.json", CONFIG);
    let first = put(dir.path(), "A.md", TASK);
    let second = put(dir.path(), "B.md", TASK);
    let permissions = fs::metadata(&second).unwrap().permissions();
    let mut protected = permissions.clone();
    protected.set_readonly(true);
    fs::set_permissions(&second, protected.clone()).unwrap();
    let mut h = board(dir.path());
    rename_first(&mut h);
    h.keys("m a p s enter");
    let renamed = TASK.replace("Research", "\"maps\"");
    assert_eq!(fs::read_to_string(&first).unwrap(), renamed);
    assert_eq!(fs::read_to_string(&second).unwrap(), TASK);
    assert_eq!(fs::read_to_string(&config).unwrap(), CONFIG);
    h.keys("g");
    assert!(h.update(|app, _, _| app.tasks.menu_row("Retry remaining").is_some()));
    fs::set_permissions(&second, permissions.clone()).unwrap();
    fs::set_permissions(&first, protected).unwrap();
    h.keys("enter");
    assert_eq!(fs::read_to_string(&first).unwrap(), renamed);
    assert_eq!(fs::read_to_string(second).unwrap(), renamed);
    assert_eq!(manifest(&config)["projects"][0]["name"], "maps");
    fs::set_permissions(first, permissions).unwrap();
}

#[test]
fn stale_manifest_conflict_and_duplicate_names_are_rejected_before_changing_notes() {
    let dir = tempfile::tempdir().unwrap();
    let config = put(dir.path(), ".todo/taskboard.json", CONFIG);
    let path = put(dir.path(), "A.md", TASK);
    put(dir.path(), "B.md", &TASK.replace("Research", "Writing"));
    let mut h = board(dir.path());
    rename_first(&mut h);
    h.keys("w r i t i n g enter");
    assert!(h.update(|app, _, _| app.tasks.editing()));
    assert_eq!(fs::read_to_string(&config).unwrap(), CONFIG);
    let changed = CONFIG.replace("Research", "Reading");
    fs::write(&config, &changed).unwrap();
    h.keys("cmd-a m a p s enter");
    assert!(h.update(|app, _, _| app.tasks.editing()));
    assert_eq!(fs::read_to_string(&config).unwrap(), changed);
    assert_eq!(fs::read_to_string(path).unwrap(), TASK);
    h.keys("escape");
}

#[test]
fn membership_is_rechecked_after_confirmation_and_discovered_projects_need_no_manifest_to_delete() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", TASK);
    let mut h = board(dir.path());
    h.keys("g down right end enter");
    let second = put(dir.path(), "B.md", TASK);
    h.answer("Delete");
    assert_eq!(fs::read_to_string(&path).unwrap(), TASK);
    assert_eq!(fs::read_to_string(&second).unwrap(), TASK);
    h.keys("g down right end enter");
    let independent = TASK.replace("Research", "Other");
    fs::write(&second, &independent).unwrap();
    h.answer("Delete");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        TASK.replace("task-project: Research\n", "")
    );
    assert_eq!(fs::read_to_string(&second).unwrap(), independent);
    assert!(!dir.path().join(".todo").exists());
}

#[test]
fn project_reorder_preserves_hidden_colors_and_does_not_rewrite_notes() {
    let dir = tempfile::tempdir().unwrap();
    let config = put(
        dir.path(),
        ".todo/taskboard.json",
        r#"{"projects":[{"name":"Research","colorId":"blue"},{"name":"Quiet","colorId":"gray","hidden":true},{"name":"Writing","colorId":"indigo"}],"taskOrder":["A.md"]}"#,
    );
    let path = put(dir.path(), "A.md", TASK);
    let mut h = board(dir.path());
    h.keys("g down right down down enter");
    let projects = manifest(&config)["projects"].clone();
    assert_eq!(
        projects[0],
        json!({"name":"Quiet","colorId":"gray","hidden":true})
    );
    assert_eq!(projects[1]["name"], "Writing");
    assert_eq!(projects[2]["name"], "Research");
    assert_eq!(fs::read_to_string(path).unwrap(), TASK);
}

#[test]
fn retry_allows_manual_repairs_and_review_opens_the_original_note() {
    let dir = tempfile::tempdir().unwrap();
    let config = put(dir.path(), ".todo/taskboard.json", CONFIG);
    let source = TASK.replace("Research", "Research # keep this comment");
    let a = put(dir.path(), "A.md", &source);
    let b = put(dir.path(), "B.md", &source);
    let mut h = board(dir.path());
    rename_first(&mut h);
    h.keys("m a p s enter");
    assert_eq!(fs::read_to_string(&a).unwrap(), source);
    assert_eq!(fs::read_to_string(&b).unwrap(), source);
    h.keys("g down right");
    assert!(h.update(|app, _, _| app.tasks.menu_row("A.md").is_some()));
    h.keys("enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("A.md")));
    assert_eq!(h.text(), source);
    h.keys("cmd-alt-t");
    let fixed = source.replace("Research", "maps");
    fs::write(&b, &fixed).unwrap();
    h.keys("g enter");
    assert_eq!(fs::read_to_string(&config).unwrap(), CONFIG);
    h.keys("g down right");
    assert!(h.update(|app, _, _| app.tasks.menu_row("A.md").is_some()));
    assert!(h.update(|app, _, _| app.tasks.menu_row("B.md").is_none()));
    h.keys("tab");
    // A changed project is no longer a member. Retrying must preserve it.
    fs::write(&a, source.replace("Research", "Elsewhere")).unwrap();
    h.keys("g enter");
    assert_eq!(manifest(&config)["projects"][0]["name"], "maps");
    assert_eq!(
        fs::read_to_string(a).unwrap(),
        source.replace("Research", "Elsewhere")
    );
    assert_eq!(fs::read_to_string(b).unwrap(), fixed);
}

#[test]
fn read_only_settings_prevent_partial_writes_and_hidden_project_renames_keep_case() {
    let dir = tempfile::tempdir().unwrap();
    let data = CONFIG.replace("\"indigo\"", "\"indigo\",\"hidden\":true");
    let config = put(dir.path(), ".todo/taskboard.json", &data);
    let path = put(dir.path(), "A.md", TASK);
    let original = fs::metadata(&config).unwrap().permissions();
    let mut protected = original.clone();
    protected.set_readonly(true);
    fs::set_permissions(&config, protected).unwrap();
    let mut h = board(dir.path());
    rename_first(&mut h);
    h.keys("r e s e a r c h enter");
    assert!(h.update(|app, _, _| app.tasks.editing()));
    assert_eq!(fs::read_to_string(&config).unwrap(), data);
    assert_eq!(fs::read_to_string(&path).unwrap(), TASK);
    fs::set_permissions(&config, original).unwrap();
    h.keys("enter");
    let mut expected = serde_json::from_str::<Value>(&data).unwrap();
    expected["projects"][0]["name"] = json!("research");
    assert_eq!(manifest(&config), expected);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        TASK.replace("Research", "\"research\"")
    );
}

#[test]
fn losing_a_member_before_confirmation_never_drops_the_project_settings() {
    let dir = tempfile::tempdir().unwrap();
    let config = put(dir.path(), ".todo/taskboard.json", CONFIG);
    let a = put(dir.path(), "A.md", TASK);
    let b = put(dir.path(), "B.md", TASK);
    let mut h = board(dir.path());
    h.keys("g down right end enter");
    fs::rename(b, dir.path().join(".moved")).unwrap();
    h.answer("Delete");
    assert_eq!(fs::read_to_string(config).unwrap(), CONFIG);
    assert_eq!(fs::read_to_string(a).unwrap(), TASK);
}
