mod dependencies;

use super::super::Store;
use super::*;
use serde_json::{Value, json};

const NOTE: &str = "---\ntype: task\ntask-project: Research\ntask-priority: high\ntask-due: 2026-02-01\nowner: Ada # retain\n---\nObserve planets\n";
const CONFIG: &str = r#"{"projects":[{"name":"Research","colorId":"rose","hidden":true}],"pinnedTasks":["A.md"],"taskOrder":["A.md"]}"#;

fn setup(dir: &Path) -> Host {
    let store = Store::at(&dir.join("state"));
    let root = dir.join("workspace");
    fs::create_dir_all(&root).unwrap();
    let mut host = Host::new();
    host.update(|app, w, cx| {
        app.agent_fixture_codex_home(dir.join("codex"));
        app.explorer.configure(store.clone(), &store.layout());
        app.explorer.live = false;
        app.choose_folder(root.clone(), w, cx);
    });
    host.draw();
    assert_eq!(
        host.update(|app, _, _| app.explorer.root().map(Path::to_owned)),
        Some(root.canonicalize().unwrap())
    );
    host
}

impl Host {
    fn tool(&mut self, name: &str, args: Value) -> Value {
        let result = self.update(|app, w, cx| app.agent_fixture_call(name, args, w, cx));
        self.draw();
        result
    }
}

#[test]
fn task_tools_only_return_discovered_task_fields_and_redact_workspace_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    put(&root, "A.md", NOTE);
    put(&root, ".todo/taskboard.json", CONFIG);
    put(&root, "Private.md", "no frontmatter");
    put(&root, ".private/Hidden.md", NOTE);
    put(dir.path(), "Outside.md", NOTE);
    symlink(dir.path().join("Outside.md"), root.join("Link.md")).unwrap();
    let mut host = setup(dir.path());
    assert_eq!(
        host.tool("list_projects", json!({})),
        json!({"projects":[{"name":"Research","hidden":true}]})
    );
    let list = host.tool(
        "list_tasks",
        json!({"project":" research ","query":"PLANETS"}),
    );
    let detail = host.tool("get_task", json!({"path":"A.md"}));
    assert_eq!(
        list["tasks"],
        json!([{
            "version":detail["task"]["version"],"hasUnsavedEdits":false,"path":"A.md",
            "title":"A","stage":"backlog","status":"open","project":"Research","priority":"high",
            "dueDate":"2026-02-01","blockedBy":null,"needsRepair":false,"tags":[],
            "taskId":null,"dependencies":[],"blocked":false,"ready":true
        }])
    );
    assert_eq!(
        host.tool("list_tasks", json!({"query":"missing"}))["tasks"],
        json!([])
    );
    assert_eq!(detail["task"]["body"], "Observe planets\n");
    assert_eq!(detail["task"]["hasUnsavedEdits"], false);
    assert_eq!(detail["task"]["version"].as_str().unwrap().len(), 64);
    assert!(!detail.to_string().contains("Ada"));
    for path in [
        "Private.md",
        ".private/Hidden.md",
        "../Outside.md",
        "Link.md",
    ] {
        let rejected = host.tool("get_task", json!({"path":path}));
        assert!(rejected["error"].is_string());
        assert!(!rejected.to_string().contains(dir.path().to_str().unwrap()));
    }
}

#[test]
fn malformed_blockers_are_visible_for_repair_but_never_count_as_ready() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let invalid = "---\ntype: task\ntask-blocked-by: [Private, Other]\n---\nReview\n";
    let path = put(&root, "Gate.md", invalid);
    put(&root, "Seed.Knap.md", NOTE);
    let mut host = setup(dir.path());
    let list = host.tool("list_tasks", json!({"status":"open"}));
    assert_eq!(list["total"], 1);
    assert_eq!(list["tasks"][0]["needsRepair"], true);
    assert!(!list.to_string().contains("Private"));
    let detail = host.tool("get_task", json!({"path":"Gate.md"}));
    assert_eq!(detail["task"]["needsRepair"], true);
    assert_eq!(detail["task"]["ready"], false);
    assert_eq!(
        host.tool("list_tasks", json!({"blocked":false}))["total"],
        0
    );
    assert!(host.tool("get_task", json!({"path":"Seed.Knap.md"}))["error"].is_string());
    let edit = host.tool("update_task", json!({
        "path":"Gate.md","expectedVersion":detail["task"]["version"],"changes":{"blockedBy":null}
    }));
    assert!(edit["error"].is_string());
    assert_eq!(fs::read_to_string(path).unwrap(), invalid);
}

#[test]
fn blocked_and_undated_filters_follow_versioned_edits_without_changing_stage_or_notes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    put(&root, "A.md", NOTE);
    put(&root, ".todo/taskboard.json", CONFIG);
    let mut host = setup(dir.path());
    let body = "See [[Design]] and [issue](https://example.test/issue/41).\n- [ ] Verify";
    let request = json!({
        "requestId":"gate","title":"Check migration","stage":"doing",
        "blockedBy":"  API: migration #42  ","body":body
    });
    let created = host.tool("create_task", request.clone());
    let task = &created["task"];
    assert_eq!(task["blockedBy"], "API: migration #42", "{created}");
    assert!(task["dueDate"].is_null());
    let filters = json!({"status":"open","blocked":true,"undated":true,"query":"api:"});
    let list = host.tool("list_tasks", filters);
    assert_eq!(list["total"], 1, "{list}");
    assert_eq!(list["tasks"][0]["blockedBy"], task["blockedBy"]);
    assert_eq!(list["tasks"][0]["version"], task["version"]);
    let ready = json!({"status":"open","blocked":false,"undated":true});
    assert_eq!(host.tool("list_tasks", ready.clone())["total"], 0);

    let closed = host.tool(
        "update_task",
        json!({"path":task["path"],"expectedVersion":task["version"],
               "changes":{"project":"Research","status":"done"}}),
    );
    assert_eq!(closed["task"]["blockedBy"], task["blockedBy"], "{closed}");
    assert_eq!(closed["task"]["stage"], "doing");
    assert_eq!(closed["task"]["status"], "done");
    let mut reopen = json!({"path":task["path"],"expectedVersion":task["version"],
                            "changes":{"blockedBy":null,"status":"open"}});
    let stale = host.tool("update_task", reopen.clone());
    assert_eq!(stale["errorCode"], "stale_version");
    reopen["expectedVersion"] = closed["task"]["version"].clone();
    let opened = host.tool("update_task", reopen);
    assert_eq!(opened["task"]["body"], body, "{opened}");
    assert_eq!(opened["task"]["stage"], "doing");
    assert!(opened["task"]["blockedBy"].is_null());
    assert_eq!(host.tool("list_tasks", ready)["total"], 1);
    let dated = host.tool("list_tasks", json!({"undated":false,"blocked":false}));
    assert_eq!(dated["total"], 1, "{dated}");
    assert_eq!(dated["tasks"][0]["path"], "A.md");
    let retry = host.tool("create_task", request.clone());
    assert_eq!(retry["reused"], true, "{retry}");
    assert_eq!(retry["task"], opened["task"]);
    let mut changed = request;
    changed["blockedBy"] = json!(null);
    assert!(host.tool("create_task", changed)["error"].is_string());
    let source = fs::read_to_string(root.join(task["path"].as_str().unwrap())).unwrap();
    assert!(!source.contains("task-blocked-by") && source.ends_with(body));
}

#[test]
fn versioned_update_saves_a_stable_linked_draft_and_rejects_later_typing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let file = put(&root, "A.md", NOTE);
    let config = put(&root, ".todo/taskboard.json", CONFIG);
    let mut host = setup(dir.path());
    host.open("A.md");
    host.keys("cmd-\\");
    host.keys("cmd-end x");
    let get = |h: &mut Host| h.tool("get_task", json!({"path":"A.md"}))["task"].clone();
    let before = get(&mut host);
    assert_eq!(before["hasUnsavedEdits"], true);
    assert_eq!(before["body"], "Observe planets\nx");
    host.keys("y");
    let update = |h: &mut Host, task: &Value| {
        h.tool("update_task",json!({
        "path":"A.md","expectedVersion":task["version"],
        "changes":{"title":"Plan","stage":"doing","status":"done","tags":["sky","Sky"],"priority":null,"dueDate":null}
    }))
    };
    assert_eq!(update(&mut host, &before)["errorCode"], "stale_version");
    assert_eq!(fs::read_to_string(&file).unwrap(), NOTE);
    let latest = get(&mut host);
    let result = update(&mut host, &latest);
    assert_eq!(result["task"]["title"], "Plan", "{result}");
    assert_eq!(result["task"]["status"], "done");
    assert_eq!(result["task"]["stage"], "doing");
    assert_eq!(result["task"]["tags"], json!(["sky"]));
    assert!(result["task"]["dueDate"].is_null() && result["task"]["priority"].is_null());
    assert_eq!(result["task"]["hasUnsavedEdits"], false);
    let committed = fs::read_to_string(&file).unwrap();
    assert!(
        committed.ends_with("Observe planets\nxy") && committed.contains("owner: Ada # retain")
    );
    assert!(committed.contains("task-closed: "));
    let board: Value = serde_json::from_str(&fs::read_to_string(config).unwrap()).unwrap();
    assert_eq!(board["pinnedTasks"], json!([]));
    assert_eq!(board["taskOrder"], json!(["A.md"]));
    host.update(|app, _, cx| {
        let views = app.doc_views(app.editor.entity_id()).collect::<Vec<_>>();
        assert_eq!(views.len(), 2);
        for id in views {
            assert_eq!(app.tab_editor(id).read(cx).input.text(), committed);
            assert!(!app.tab_changed(id, cx));
        }
    });
    host.keys("cmd-z");
    assert_eq!(host.text(), format!("{NOTE}xy"));
    assert_eq!(fs::read_to_string(file).unwrap(), committed);
}

#[test]
fn closed_updates_preserve_markdown_and_clear_legacy_metadata_without_merging_stale_source() {
    let dir = tempfile::tempdir().unwrap();
    let source = NOTE
        .replace(
            "owner:",
            "obim-agent-request-id: old\nobim-agent-input-hash: legacy\nowner:",
        )
        .replace('\n', "\r\n");
    let path = put(&dir.path().join("workspace"), "A.md", &source);
    let mut host = setup(dir.path());
    let version = host.tool("get_task", json!({"path":"A.md"}))["task"]["version"].clone();
    let update = json!({"path":"A.md","expectedVersion":version,"changes":{"body":"---\nbody: not a header\n---\n","status":"cancelled"}});
    fs::write(&path, format!("{source}outside")).unwrap();
    assert_eq!(
        host.tool("update_task", update.clone())["errorCode"],
        "stale_version"
    );
    assert!(fs::read_to_string(&path).unwrap().ends_with("outside"));
    fs::write(&path, &source).unwrap();
    let result = host.tool("update_task", update);
    assert_eq!(result["task"]["status"], "cancelled", "{result}");
    assert_eq!(result["task"]["body"], "---\nbody: not a header\n---\n");
    let saved = fs::read_to_string(path).unwrap();
    assert!(saved.contains("owner: Ada # retain\r\n"));
    assert!(!saved.contains("obim-agent-"));
}

#[test]
fn retry_follows_a_checked_save_across_restart_but_refuses_a_replacement_at_the_same_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    put(&root, ".todo/taskboard.json", CONFIG);
    let mut host = setup(dir.path());
    let args = json!({"requestId":"repeatable","title":"Map","body":"Observe","project":"research","status":"done"});
    let first = host.tool("create_task", args.clone());
    assert_eq!(first["reused"], false, "{first}");
    assert_eq!(first["task"]["body"], "Observe");
    assert_eq!(first["task"]["project"], "Research");
    assert_eq!(first["task"]["status"], "done");
    let relative = first["task"]["path"].as_str().unwrap();
    let path = root.join(relative);
    assert!(!fs::read_to_string(&path).unwrap().contains("repeatable"));
    host.open(relative);
    host.keys("cmd-end x");
    let draft = host.tool("create_task", args.clone());
    assert_eq!(draft["reused"], true);
    assert_eq!(draft["task"]["hasUnsavedEdits"], true);
    assert_eq!(draft["task"]["body"], "Observex");
    host.keys("cmd-s");
    drop(host);
    let mut host = setup(dir.path());
    let retry = host.tool("create_task", args.clone());
    assert_eq!(retry["reused"], true, "{retry}");
    assert_eq!(retry["task"]["body"], "Observex");
    assert_eq!(retry["task"]["hasUnsavedEdits"], false);
    assert!(
        host.tool(
            "create_task",
            json!({"requestId":"repeatable","title":"Other"})
        )["error"]
            .is_string()
    );
    let moved = root.join("Moved.md");
    fs::rename(&path, &moved).unwrap();
    assert!(host.tool("create_task", args.clone())["error"].is_string());
    fs::copy(&moved, &path).unwrap();
    assert!(host.tool("create_task", args)["error"].is_string());
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn retries_follow_verified_files_moves_link_repairs_and_folder_renames_across_restart() {
    use super::super::directory::Destination;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    put(&root, "Design/API.md", "Decision");
    put(&root, "Work/Release/Gate.md", "Keep this unrelated note");
    let mut host = setup(dir.path());
    let request = json!({"requestId":"move","title":"Gate","body":"[Decision](../Design/API.md)"});
    let first = host.tool("create_task", request.clone());
    assert_eq!(first["task"]["path"], "Tasks/Gate.md", "{first}");
    host.open("Tasks/Gate.md");
    host.keys("cmd-end x");
    relocate(
        &mut host,
        "Tasks/Gate.md",
        Destination::Into {
            parent: "Work/Release".into(),
            inode: None,
        },
    );
    let moved = host.tool("create_task", request.clone());
    assert_eq!(moved["reused"], true, "{moved}");
    assert_eq!(moved["task"]["path"], "Work/Release/Gate 1.md");
    assert_eq!(moved["task"]["body"], "[Decision](../../Design/API.md)x");
    assert_eq!(moved["task"]["hasUnsavedEdits"], true);
    host.keys("escape cmd-s");
    // The task stays put but its repaired link now lives in a new inode.
    relocate(
        &mut host,
        "Design/API.md",
        Destination::Rename("Spec".into()),
    );
    relocate(&mut host, "Work", Destination::Rename("Archive".into()));
    drop(host);

    let mut host = setup(dir.path());
    let retry = host.tool("create_task", request);
    assert_eq!(retry["reused"], true, "{retry}");
    assert_eq!(retry["task"]["path"], "Archive/Release/Gate 1.md");
    assert_eq!(retry["task"]["body"], "[Decision](../../Design/Spec.md)x");
    assert_eq!(retry["task"]["hasUnsavedEdits"], false);
    assert_eq!(host.tool("list_tasks", json!({}))["total"], 1);
    assert!(!root.join("Tasks/Gate.md").exists());
    assert_eq!(
        fs::read_to_string(root.join("Archive/Release/Gate.md")).unwrap(),
        "Keep this unrelated note"
    );
}

fn relocate(host: &mut Host, from: &str, target: super::super::directory::Destination) {
    let path = Path::new(from);
    host.update(|app, w, cx| {
        let item = app
            .explorer
            .folder
            .as_ref()
            .unwrap()
            .scan(path.parent().unwrap())
            .unwrap()
            .into_iter()
            .find(|item| item.path.as_ref() == path)
            .unwrap();
        app.relocate(vec![item], target, w, cx);
    });
    host.draw();
    assert!(!host.cx.has_pending_prompt());
}

#[test]
fn interrupted_export_follows_files_and_rechecks_the_review_before_creating_a_copy() {
    use super::super::directory::Destination;
    use crate::standalone::reminders::ReminderAction;

    let dir = tempfile::tempdir().unwrap();
    let mut host = setup(dir.path());
    let request = json!({"requestId":"review","title":"Gate"});
    let created = host.tool("create_task", request.clone());
    assert_eq!(created["task"]["path"], "Tasks/Gate.md");
    let fake = host.update(|app, w, cx| app.interrupted_reminder_fixture(w, cx));
    host.draw();
    let original = fake.data()["reminders"].clone();
    assert_eq!(original.as_array().unwrap().len(), 1);
    relocate(
        &mut host,
        "Tasks/Gate.md",
        Destination::Rename("Release".into()),
    );
    host.update(|app, w, cx| app.bind_reminders(w, cx));
    host.draw();
    let retry = host.tool("create_task", request.clone());
    assert_eq!(retry["reused"], true, "{retry}");
    assert_eq!(retry["task"]["path"], "Tasks/Release.md");
    assert_eq!(retry["task"]["reminder"]["state"], "unpaired");
    assert_eq!(retry["reminders"]["needsAttention"], true);

    let review = |host: &mut Host| {
        host.update(|app, w, cx| app.reminder_action(ReminderAction::Recover, w, cx));
        host.draw();
        assert_eq!(host.cx.pending_prompt().unwrap().0, "Review reminder");
    };
    review(&mut host);
    host.answer("Cancel");
    fake.edit(|data| data["reminders"] = json!([]));
    review(&mut host);
    host.answer("Create a separate reminder…");
    host.update(|app, w, cx| app.bind_reminders(w, cx));
    host.answer("Create separately"); // a different connection generation
    review(&mut host);
    host.answer("Create a separate reminder…");
    fake.edit(|data| data["reminders"] = original.clone());
    host.answer("Create separately");
    let (title, detail) = host.cx.pending_prompt().unwrap();
    assert_eq!(title, "Apple Reminders");
    assert!(detail.contains("changed"));
    host.answer("OK");

    review(&mut host);
    host.answer("“Gate”");
    host.cx
        .dispatcher
        .advance_clock(std::time::Duration::from_secs(2));
    host.draw();
    let retry = host.tool("create_task", request);
    assert_eq!(retry["reused"], true, "{retry}");
    assert_eq!(retry["task"]["reminder"]["matchesLastSync"], true);
    assert_eq!(retry["task"]["path"], "Tasks/Release.md");
    assert_eq!(host.tool("list_tasks", json!({}))["total"], 1);
    assert_eq!(fake.data()["reminders"], original);
}

#[test]
fn repairing_links_in_an_identical_external_copy_cannot_adopt_it_for_a_retry() {
    use super::super::directory::Destination;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    put(&root, "Design.md", "Decision");
    let mut host = setup(dir.path());
    let request = json!({"requestId":"copied","title":"Gate","body":"[[Design]]"});
    let first = host.tool("create_task", request.clone());
    let path = root.join(first["task"]["path"].as_str().unwrap());
    let original = dir.path().join("original.md");
    fs::rename(&path, &original).unwrap();
    fs::copy(&original, &path).unwrap();
    relocate(&mut host, "Design.md", Destination::Rename("Scope".into()));
    assert!(fs::read_to_string(&path).unwrap().ends_with("[[Scope]]"));
    assert!(host.tool("create_task", request.clone())["error"].is_string());
    drop(host);
    let mut host = setup(dir.path());
    assert!(host.tool("create_task", request)["error"].is_string());
    assert_eq!(host.tool("list_tasks", json!({}))["total"], 1);
}

#[test]
fn interrupted_and_invalid_creation_history_cannot_silently_duplicate_a_task() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    put(&root, "Tasks", "a file blocks creation");
    let mut host = setup(dir.path());
    let args = json!({"requestId":"interrupted","title":"Plan"});
    assert!(host.tool("create_task", args.clone())["error"].is_string());
    fs::remove_file(root.join("Tasks")).unwrap();
    drop(host);
    let mut host = setup(dir.path());
    assert!(host.tool("create_task", args.clone())["error"].is_string());
    assert!(!root.join("Tasks").exists());
    drop(host);
    let receipt = fs::read_dir(dir.path().join("state"))
        .unwrap()
        .filter_map(Result::ok)
        .find(|f| {
            f.file_name()
                .to_string_lossy()
                .starts_with("task-requests-")
        })
        .unwrap()
        .path();
    fs::write(receipt, "invalid").unwrap();
    let mut host = setup(dir.path());
    assert!(host.tool("create_task", args)["error"].is_string());
    assert!(!root.join("Tasks").exists());
}

#[test]
fn unrecognized_project_and_external_draft_conflicts_cannot_publish() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let path = put(&root, "A.md", NOTE);
    let mut host = setup(dir.path());
    assert!(
        host.tool(
            "create_task",
            json!({"requestId":"x","title":"X","project":"unknown"})
        )["error"]
            .is_string()
    );
    assert!(!root.join("Tasks").exists());
    host.open("A.md");
    host.keys("cmd-end x");
    let read = host.tool("get_task", json!({"path":"A.md"}));
    let outside = format!("{NOTE}external");
    fs::write(&path, &outside).unwrap();
    let update = host.tool("update_task",json!({"path":"A.md","expectedVersion":read["task"]["version"],"changes":{"title":"Overwrite"}}));
    assert_eq!(update["errorCode"], "stale_version");
    assert_eq!(fs::read_to_string(path).unwrap(), outside);
    assert_eq!(host.text(), format!("{NOTE}x"));
}

fn rpc_call(host: &mut Host, config: &str, name: &str, args: Value) -> Value {
    use std::{
        io::{Read, Write},
        net::TcpStream,
        thread,
        time::{Duration, Instant},
    };
    let address = config
        .split("http://")
        .nth(1)
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_string();
    assert!(address.starts_with("127.0.0.1:"));
    let auth = config
        .split("Authorization = \"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let body = json!({"jsonrpc":"2.0","id":31,"method":"tools/call","params":{"name":name,"arguments":args}}).to_string();
    let client = thread::spawn(move || {
        let mut socket = TcpStream::connect(&address).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(8)))
            .unwrap();
        write!(socket,"POST /mcp HTTP/1.1\r\nHost: {address}\r\nAuthorization: {auth}\r\nMCP-Protocol-Version: 2025-11-25\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        let rpc: Value = serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        if let Some(result) = rpc.get("result") {
            let text =
                serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap())
                    .unwrap();
            assert_eq!(text, result["structuredContent"]);
        }
        rpc
    });
    let started = Instant::now();
    while !client.is_finished() && started.elapsed() < Duration::from_secs(9) {
        host.draw();
        thread::sleep(Duration::from_millis(5));
    }
    client.join().unwrap()
}

fn check_manual_setup(host: &mut Host, toml: &str) {
    let clipboard = |h: &mut Host| {
        h.cx.update(|cx| cx.read_from_clipboard().unwrap().text().unwrap())
    };
    let detail = |h: &mut Host| {
        let (label, _, detail, _, enabled) =
            h.update(|app, _, cx| app.selected_command_details(cx).unwrap());
        assert_eq!(label, "Manual setup");
        assert!(enabled && !detail.contains("Bearer"));
        detail
    };

    host.keys("down down enter");
    assert!(detail(host).contains("JSON copied"));
    let json = clipboard(host);
    let config_json: Value = serde_json::from_str(&json).unwrap();
    let server = &config_json["mcpServers"]["obim"];
    assert_eq!(server["type"], "http");
    assert!(toml.contains(server["url"].as_str().unwrap()));
    assert!(toml.contains(server["headers"]["Authorization"].as_str().unwrap()));

    // Changing the selected format must never overwrite the clipboard.
    for (key, confirmation, expected) in [
        ("right", "TOML copied", toml),
        ("left", "JSON copied", json.as_str()),
    ] {
        host.cx.update(|cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("unchanged".into()))
        });
        host.keys(key);
        assert!(!detail(host).contains("copied"));
        assert!(clipboard(host) == "unchanged");
        host.keys("enter");
        assert!(detail(host).contains(confirmation));
        assert!(clipboard(host) == expected);
    }

    host.keys("down");
    assert_eq!(
        host.update(|app, _, cx| app.selected_command(cx).unwrap().0),
        "Agent access"
    );
    for (query, expected) in [
        ("cmd-f c o p y space t o m l", toml),
        ("cmd-f c o p y space j s o n", json.as_str()),
    ] {
        let before = clipboard(host);
        host.keys(query);
        assert!(!detail(host).contains("copied"));
        assert!(clipboard(host) == before);
        host.keys("enter");
        assert!(clipboard(host) == expected);
    }
    // While typing a query, arrows edit the search field. Clearing it
    // returns to the section, where arrows control the selected row.
    host.keys("left enter");
    assert!(clipboard(host) == json);
    host.keys("cmd-f backspace end right enter");
    assert!(detail(host).contains("TOML copied"));
    assert!(clipboard(host) == toml);
}

#[test]
fn local_access_is_explicit_rotates_credentials_and_revokes_on_workspace_change() {
    let dir = tempfile::tempdir().unwrap();
    put(&dir.path().join("workspace"), "A.md", NOTE);
    let mut host = setup(dir.path());
    let config = |h: &mut Host| h.update(|app, _, _| app.agent_fixture_configuration());
    let open = |h: &mut Host| {
        h.update(|app, w, cx| app.show_agent_settings(w, cx));
        h.draw();
        assert_eq!(
            h.update(|app, _, cx| app.selected_command(cx).unwrap().0),
            "Agent access"
        );
        assert!(h.cx.pending_prompt().is_none());
    };
    assert!(config(&mut host).is_none());
    open(&mut host);
    host.keys("enter");
    host.answer("Cancel");
    assert!(config(&mut host).is_none());
    host.keys("escape");
    open(&mut host);
    host.keys("enter");
    host.answer("Enable access");
    // Sandboxed test runners can deny even an ephemeral loopback socket.
    // In that environment verify the access-failure path and its prompt.
    if std::net::TcpListener::bind(("127.0.0.1", 0))
        .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
    {
        assert!(config(&mut host).is_none());
        host.answer("OK");
        return;
    }
    let first = config(&mut host).expect("ephemeral loopback grant");
    check_manual_setup(&mut host, &first);
    host.keys("escape");
    let call = rpc_call(&mut host, &first, "list_tasks", json!({}));
    assert_eq!(
        call["result"]["structuredContent"]["tasks"][0]["path"],
        "A.md"
    );
    let denied = rpc_call(&mut host, &first, "get_note", json!({"path":"A.md"}));
    assert_eq!(denied["error"]["code"], -32602);
    host.update(|app, _, cx| {
        assert!(app.agent_activity().unwrap().contains("list_tasks"));
        app.set_agent_mode(2, cx);
        assert_eq!(app.agent_mode(), 0);
    });
    open(&mut host);
    host.keys("enter");
    assert!(config(&mut host).is_none());
    host.keys("down right up enter");
    host.answer("Enable access");
    host.keys("escape");
    let read = config(&mut host).unwrap();
    assert!(read.rsplit("Bearer ").next() != first.rsplit("Bearer ").next());
    let found = rpc_call(&mut host, &read, "search_notes", json!({"query":"planets"}));
    assert_eq!(
        found["result"]["structuredContent"]["notes"][0]["path"], "A.md",
        "{found}"
    );
    let create = json!({"path":"B.md","content":"Hello"});
    let denied = rpc_call(&mut host, &read, "create_note", create.clone());
    assert_eq!(denied["error"]["code"], -32602);
    assert!(!dir.path().join("workspace/B.md").exists());
    open(&mut host);
    host.keys("enter down right up enter");
    host.answer("Enable access");
    host.keys("escape");
    let full = config(&mut host).unwrap();
    let created = rpc_call(&mut host, &full, "create_note", create);
    let version = &created["result"]["structuredContent"]["note"]["version"];
    assert!(version.is_string(), "{created}");
    let edit = rpc_call(
        &mut host,
        &full,
        "update_note",
        json!({"path":"B.md","expectedVersion":version,"append":"!"}),
    );
    assert_eq!(edit["result"]["isError"], false, "{edit}");
    assert_eq!(
        fs::read_to_string(dir.path().join("workspace/B.md")).unwrap(),
        "Hello!"
    );
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    host.choose(&other);
    assert!(config(&mut host).is_none());
    host.update(|app, _, _| {
        assert_eq!(app.agent_mode(), 0);
        assert!(app.agent_activity().is_none());
    });
    host.choose(&dir.path().join("workspace"));
    assert!(config(&mut host).is_none());
}

#[test]
fn configured_task_destination_is_used_only_for_new_requests() {
    use crate::standalone::explorer::CreationFolder;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let mut host = setup(dir.path());
    host.update(|app, _, _| {
        app.explorer
            .save_creation_directory(CreationFolder::Task, Path::new("Ideas/This week"))
            .unwrap()
    });
    let args = json!({"requestId":"destination","title":"Review","body":"A"});
    let first = host.tool("create_task", args.clone());
    assert_eq!(
        first["task"]["path"], "Ideas/This week/Review.md",
        "{first}"
    );
    host.update(|app, _, _| {
        app.explorer
            .save_creation_directory(CreationFolder::Task, Path::new(""))
            .unwrap()
    });
    let retry = host.tool("create_task", args);
    assert_eq!(retry["reused"], true, "{retry}");
    assert_eq!(retry["task"]["path"], first["task"]["path"]);
    assert!(!root.join("Review.md").exists());
    let next = host.tool(
        "create_task",
        json!({"requestId":"newdir","title":"Next","body":"B"}),
    );
    assert_eq!(next["task"]["path"], "Next.md", "{next}");
    assert!(root.join("Next.md").is_file() && !root.join("Tasks").exists());
}

#[test]
fn opening_agent_settings_and_cancelling_cannot_grant_access() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = setup(dir.path());
    host.keys("cmd-, cmd-f a g e n t space t a s k enter");
    host.answer("Cancel");
    host.update(|app, _, _| assert!(!app.agent_enabled() && app.chrome.sheet_open()));
    host.keys("escape");
    host.update(|app, _, _| assert!(!app.agent_enabled() && !app.chrome.sheet_open()));
}

#[test]
fn discovery_search_and_context_use_live_unicode_drafts_and_hide_unadmitted_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    put(&root, "Set/A.md", "🌿 α ");
    put(&root, "Set/B.markdown", "This is LITERAL.* text");
    put(&root, "Set/.token.md", "literal.*");
    put(&root, "Set/.hidden/Secret.md", "literal.*");
    put(&root, "Sets/Other.md", "literal.*");
    put(dir.path(), "Outside.md", "literal.*");
    symlink(dir.path().join("Outside.md"), root.join("Set/link.md")).unwrap();
    let mut host = setup(dir.path());
    host.open("Set/A.md");
    host.keys("cmd-end l i v e");
    let workspace = host.tool("get_workspace", json!({}));
    assert_eq!(workspace["activeNote"]["path"], "Set/A.md");
    assert_eq!(workspace["activeNote"]["selection"]["start"], 8);
    assert_eq!(workspace["activeNote"]["hasUnsavedEdits"], true);
    assert!(!workspace.to_string().contains(dir.path().to_str().unwrap()));
    let first = host.tool("list_notes", json!({"folder":"Set","limit":1}));
    assert_eq!(first["notes"][0]["path"], "Set/A.md");
    assert_eq!(first["notes"][0]["hasUnsavedEdits"], true);
    assert_eq!(first["nextAfter"], "Set/A.md");
    let last = host.tool(
        "list_notes",
        json!({"folder":"Set","after":first["nextAfter"]}),
    );
    assert_eq!(
        last["notes"],
        json!([{"path":"Set/B.markdown","hasUnsavedEdits":false}])
    );
    assert!(last["nextAfter"].is_null());
    let saved = host.tool("search_notes", json!({"folder":"Set","query":"literal.*"}));
    assert_eq!(saved["notes"].as_array().unwrap().len(), 1);
    assert_eq!(saved["notes"][0]["offset"], 8);
    assert_eq!(saved["notes"][0]["excerpt"], "This is LITERAL.* text");
    let live = host.tool("search_notes", json!({"query":"LIVE"}));
    assert_eq!(live["notes"][0]["offset"], 4, "{live}");
    assert_eq!(live["notes"][0]["path"], "Set/A.md");
    assert_eq!(fs::read_to_string(root.join("Set/A.md")).unwrap(), "🌿 α ");
}

#[test]
fn note_commands_create_and_edit_exact_source_without_clobbering_tasks_or_other_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    put(&root, "Task.md", NOTE);
    let outside = put(dir.path(), "sibling/Secret.md", "outside");
    symlink(dir.path().join("sibling"), root.join("alias")).unwrap();
    symlink(&outside, root.join("link.md")).unwrap();
    let mut host = setup(dir.path());
    for path in [
        "alias/Secret.md",
        "link.md",
        "alias/New.md",
        "../sibling/Secret.md",
    ] {
        assert!(host.tool("get_note", json!({"path":path}))["error"].is_string());
        assert!(
            host.tool("create_note", json!({"path":path,"content":"bad"}))["error"].is_string()
        );
    }
    assert_eq!(fs::read_to_string(outside).unwrap(), "outside");
    assert!(!dir.path().join("sibling/New.md").exists());
    let path = "Ideas/New.markdown";
    let source = "---\r\nowner: Ada # keep\r\n---\r\nOne 🪐 two\r\n";
    let created = host.tool("create_note", json!({"path":path,"content":source}));
    let version = &created["note"]["version"];
    assert!(version.is_string(), "{created}");
    assert!(
        host.tool("create_note", json!({"path":path,"content":"collision"}))["error"].is_string()
    );
    assert_eq!(fs::read_to_string(root.join(path)).unwrap(), source);
    let result = host.tool(
        "update_note",
        json!({"path":path,"expectedVersion":version,
        "edits":[{"oldText":"One","newText":"To"},{"oldText":"two","newText":"Mars"}]}),
    );
    assert_eq!(result["note"]["hasUnsavedEdits"], false, "{result}");
    assert_eq!(
        fs::read_to_string(root.join(path)).unwrap(),
        source.replace("One 🪐 two", "To 🪐 Mars")
    );
    let stale = host.tool(
        "update_note",
        json!({"path":path,"expectedVersion":version,"content":"overwrite"}),
    );
    assert_eq!(stale["errorCode"], "stale_version");
    let task = host.tool("get_note", json!({"path":"Task.md"}));
    assert_eq!(task["note"]["isTask"], true);
    assert!(host.tool("update_note",json!({"path":"Task.md","expectedVersion":task["note"]["version"],"content":"overwrite"}))["error"].is_string());
    assert_eq!(fs::read_to_string(root.join("Task.md")).unwrap(), NOTE);
}

#[test]
fn agent_note_edits_follow_split_drafts_and_support_undo_and_external_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(&dir.path().join("workspace"), "A.md", "Plan\n");
    let mut h = setup(dir.path());
    h.open("A.md");
    h.keys("cmd-\\ cmd-end x");
    let get = |h: &mut Host| h.tool("get_note", json!({"path":"A.md"}))["note"].clone();
    let append = |h: &mut Host, note: &Value| {
        h.tool(
            "update_note",
            json!({"path":"A.md","expectedVersion":note["version"],"append":"!"}),
        )
    };
    let before = get(&mut h);
    assert_eq!(before["content"], "Plan\nx");
    let alias = h.tool("get_note", json!({"path":"a.md"}));
    assert!(alias["error"].is_string(), "{alias}");
    h.keys("y");
    assert_eq!(append(&mut h, &before)["errorCode"], "stale_version");
    assert_eq!(fs::read_to_string(&path).unwrap(), "Plan\n");
    let current = get(&mut h);
    assert_eq!(append(&mut h, &current)["note"]["hasUnsavedEdits"], false);
    assert_eq!(fs::read_to_string(&path).unwrap(), "Plan\nxy!");
    h.update(|app, _, cx| {
        let views = app.doc_views(app.editor.entity_id()).collect::<Vec<_>>();
        assert_eq!(views.len(), 2);
        for id in views {
            assert_eq!(app.tab_editor(id).read(cx).input.text(), "Plan\nxy!");
            assert!(!app.tab_changed(id, cx));
        }
    });
    h.keys("cmd-z");
    assert_eq!(h.text(), "Plan\nxy");
    let latest = get(&mut h);
    fs::write(&path, "external").unwrap();
    assert_eq!(append(&mut h, &latest)["errorCode"], "stale_version");
    assert_eq!(fs::read_to_string(&path).unwrap(), "external");
    assert_eq!(h.text(), "Plan\nxy");
}

#[test]
fn projects_and_filtered_versions_support_moves_and_refuse_disconnected_reminder_writes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    put(&root, "A.md", NOTE);
    put(&root, "B.md", NOTE);
    let mut h = setup(dir.path());
    let status = h.tool("get_reminders_status", json!({}));
    assert_eq!(status["connected"], false);
    let blocked = h.tool(
        "create_task",
        json!({"requestId":"x","title":"Call","requireReminders":true}),
    );
    assert!(blocked["error"].is_string(), "{blocked}");
    assert!(!root.join("Tasks").exists());
    let project = h.tool("create_project", json!({"name":"New work"}));
    assert_eq!(project["reused"], false, "{project}");
    assert_eq!(
        h.tool("create_project", json!({"name":"new WORK"}))["reused"],
        true
    );
    let list = h.tool(
        "list_tasks",
        json!({"project":"Research","dueThrough":"2026-02-01","status":"open","limit":1}),
    );
    assert_eq!(list["total"], 2);
    assert_eq!(list["nextOffset"], 1);
    let second = h.tool("list_tasks", json!({"offset":list["nextOffset"]}));
    assert_eq!(second["tasks"][0]["path"], "B.md");
    assert!(second["nextOffset"].is_null());
    let mut movement = json!({"path":"A.md","expectedVersion":list["tasks"][0]["version"],"requireReminders":true,
        "changes":{"project":"New work","dueDate":"2027-01-21","tags":["sky"]}});
    assert!(h.tool("update_task", movement.clone())["error"].is_string());
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), NOTE);
    movement["requireReminders"] = json!(false);
    let moved = h.tool("update_task", movement);
    assert_eq!(moved["task"]["project"], "New work", "{moved}");
    assert_eq!(
        h.tool("list_tasks", json!({"project":"New work","tag":"sky"}))["total"],
        1
    );
}

#[test]
fn add_to_codex_confirms_the_scope_and_registers_a_live_grant_without_copying() {
    let dir = tempfile::tempdir().unwrap();
    put(&dir.path().join("workspace"), "A.md", NOTE);
    let path = dir.path().join("codex/config.toml");
    let mut host = setup(dir.path());
    host.update(|app, w, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("unchanged".into()));
        app.show_agent_settings(w, cx);
    });
    host.draw();
    host.keys("down right down enter");
    let (title, detail) = host.cx.pending_prompt().unwrap();
    assert!(title.contains("Codex"));
    assert!(detail.contains("workspace") && detail.contains("cannot make changes"));
    assert!(detail.contains(path.to_str().unwrap()) && !detail.contains("Bearer"));
    host.answer("Cancel");
    assert!(!path.exists() && !host.update(|app, _, _| app.agent_enabled()));
    host.keys("enter");
    host.answer("Add to Codex");
    if std::net::TcpListener::bind(("127.0.0.1", 0))
        .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
    {
        assert!(!path.exists() && !host.update(|app, _, _| app.agent_enabled()));
        host.answer("OK");
        return;
    }
    let installed = fs::read_to_string(&path).unwrap();
    host.update(|app, _, cx| {
        assert!(app.codex_added() && !app.codex_pending());
        assert!(app.agent_fixture_configuration().as_deref() == Some(installed.as_str()));
        let (label, _, detail, _, _) = app.selected_command_details(cx).unwrap();
        assert_eq!(label, "Codex");
        assert!(detail.contains("Restart Codex") && !detail.contains("Bearer"));
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "unchanged"
        );
    });
    host.keys("enter");
    host.answer("Add to Codex");
    assert!(fs::read_to_string(&path).unwrap() == installed);
    host.keys("escape");
    let read = rpc_call(&mut host, &installed, "get_note", json!({"path":"A.md"}));
    assert_eq!(read["result"]["structuredContent"]["note"]["path"], "A.md");
    let denied = rpc_call(
        &mut host,
        &installed,
        "create_note",
        json!({"path":"B.md","content":"No"}),
    );
    assert_eq!(denied["error"]["code"], -32602);
    host.update(|app, w, cx| app.show_agent_settings(w, cx));
    host.draw();
    host.keys("enter");
    host.update(|app, _, _| assert!(!app.agent_enabled() && !app.codex_added()));
}

#[test]
fn failed_codex_setup_rolls_back_only_a_new_grant() {
    if std::net::TcpListener::bind(("127.0.0.1", 0))
        .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
    {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let user_config = "[mcp_servers.obim]\ncommand = 'existing'";
    put(dir.path(), "codex/config.toml", user_config);
    let mut host = setup(dir.path());
    host.update(|app, w, cx| app.show_agent_settings(w, cx));
    host.draw();
    host.keys("down down enter");
    host.answer("Add to Codex");
    host.answer("OK");
    host.update(|app, _, _| assert!(!app.agent_enabled()));
    host.keys("escape");
    host.update(|app, w, cx| app.show_agent_settings(w, cx));
    host.draw();
    host.keys("enter");
    host.answer("Enable access");
    let previous = host.update(|app, _, _| app.agent_fixture_configuration().unwrap());
    host.keys("down enter");
    host.answer("Add to Codex");
    host.answer("OK");
    host.update(|app, _, _| {
        assert!(!app.codex_added() && !app.codex_pending());
        assert!(app.agent_fixture_configuration().unwrap() == previous);
    });
    assert_eq!(
        fs::read_to_string(dir.path().join("codex/config.toml")).unwrap(),
        user_config
    );
}
