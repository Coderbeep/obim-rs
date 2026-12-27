use super::*;
use uuid::Uuid;

fn id() -> String {
    Uuid::new_v4().to_string()
}

#[test]
fn dependency_reads_resolve_across_projects_before_filtering_without_exposing_other_notes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let (own, done, cancelled, bad, duplicate, hidden) = (id(), id(), id(), id(), id(), id());
    put(
        &root,
        "Ship.md",
        &format!(
            "---\ntype: task\nobim-task-id: {own}\ntask-project: Release\ntask-depends-on: [{done}, {cancelled}, {bad}, {duplicate}, {hidden}]\n---\n"
        ),
    );
    for (path, target, status) in [
        ("Elsewhere/Review.md", &done, "done"),
        ("Cancel.md", &cancelled, "cancelled"),
        ("Bad.md", &bad, "done\ntask-due: bogus"),
        ("Copy.md", &duplicate, "open"),
        ("Copy 2.md", &duplicate, "done"),
        (".private/Hidden.md", &hidden, "done"),
        ("Template.knap.md", &hidden, "done"),
    ] {
        put(
            &root,
            path,
            &format!("---\ntype: task\nobim-task-id: {target}\ntask-status: {status}\n---\nSecret"),
        );
    }
    put(
        &root,
        "Private.md",
        &format!("---\nobim-task-id: {hidden}\n---\n"),
    );
    let mut host = setup(dir.path());
    let list = host.tool("list_tasks", json!({"project":"Release","blocked":true}));
    assert_eq!(list["total"], 1, "{list}");
    let task = &list["tasks"][0];
    assert_eq!(task["taskId"], own);
    assert_eq!(task["blocked"], true);
    assert_eq!(task["ready"], false);
    assert_eq!(
        task["dependencies"],
        json!([
            {"taskId":done,"status":"done","path":"Elsewhere/Review.md"},
            {"taskId":cancelled,"status":"cancelled","path":"Cancel.md"},
            {"taskId":bad,"status":"invalid","path":"Bad.md"},
            {"taskId":duplicate,"status":"ambiguous"},
            {"taskId":hidden,"status":"missing"}
        ])
    );
    let detail = host.tool("get_task", json!({"path":"Ship.md"}));
    assert_eq!(detail["task"]["dependencies"], task["dependencies"]);
    for private in [
        "Hidden.md",
        "Copy.md",
        "Secret",
        dir.path().to_str().unwrap(),
    ] {
        assert!(!detail.to_string().contains(private));
    }
}

#[test]
fn dependency_reads_use_live_task_drafts_without_publishing_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let target = id();
    put(
        &root,
        "Ship.md",
        &format!("---\ntype: task\ntask-depends-on: {target}\n---\n"),
    );
    let file = put(&root, "Gate.md", "");
    let mut host = setup(dir.path());
    let get = |host: &mut Host| host.tool("get_task", json!({"path":"Ship.md"}))["task"].clone();
    let before = get(&mut host);
    assert_eq!(before["dependencies"][0]["status"], "missing");
    host.open("Gate.md");
    let draft = format!("---\ntype: task\nobim-task-id: {target}\ntask-status: done\n---\n");
    host.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            editor.input.replace(None, &draft).unwrap();
            cx.notify();
        });
    });
    host.draw();
    let live = get(&mut host);
    assert_eq!(live["version"], before["version"]);
    assert_eq!(live["ready"], true, "{live}");
    assert_eq!(live["dependencies"][0]["path"], "Gate.md");
    assert_eq!(fs::read_to_string(file).unwrap(), "");
}

#[test]
fn dependency_updates_and_receipt_retries_follow_targets_without_rewriting_source_links() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let target = id();
    put(
        &root,
        "Gate.md",
        &format!("---\ntype: task\nobim-task-id: {target}\ntask-status: open\n---\n"),
    );
    let mut host = setup(dir.path());
    let request = json!({"requestId":"ship","title":"Ship","blockedBy":"Check receipts"});
    let first = host.tool("create_task", request.clone());
    let path = first["task"]["path"].as_str().unwrap();
    let file = root.join(path);
    let links = format!("task-depends-on: '{target}' # retain");
    let source = fs::read_to_string(&file)
        .unwrap()
        .replace("type: task", &format!("type: task\n{links}"));
    fs::write(&file, &source).unwrap();
    let mut clear = json!({
        "path":path,"expectedVersion":first["task"]["version"],"changes":{"blockedBy":null}
    });
    assert_eq!(
        host.tool("update_task", clear.clone())["errorCode"],
        "stale_version"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), source);
    let retry = host.tool("create_task", request.clone());
    assert_eq!(retry["reused"], true, "{retry}");
    assert_eq!(retry["task"]["dependencies"][0]["status"], "open");
    clear["expectedVersion"] = retry["task"]["version"].clone();
    let edited = host.tool("update_task", clear);
    assert!(edited["task"]["blockedBy"].is_null());
    assert_eq!(edited["task"]["blocked"], true, "{edited}");
    assert_eq!(
        edited["task"]["dependencies"],
        retry["task"]["dependencies"]
    );
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.contains(&links));
    let gate = host.tool("get_task", json!({"path":"Gate.md"}));
    let closed = host.tool(
        "update_task",
        json!({
            "path":"Gate.md","expectedVersion":gate["task"]["version"],"changes":{"status":"done"}
        }),
    );
    assert_eq!(closed["task"]["taskId"], target, "{closed}");
    let done = host.tool("create_task", request);
    assert_eq!(done["reused"], true, "{done}");
    assert_eq!(done["task"]["version"], edited["task"]["version"]);
    assert_eq!(done["task"]["ready"], true);
    assert_eq!(done["task"]["dependencies"][0]["status"], "done");
    let ready = json!({"status":"open","blocked":false});
    assert_eq!(host.tool("list_tasks", ready.clone())["total"], 1);
    let reopened = host.tool(
        "update_task",
        json!({
            "path":"Gate.md","expectedVersion":closed["task"]["version"],"changes":{"status":"open"}
        }),
    );
    assert_eq!(reopened["task"]["status"], "open");
    let blocked = host.tool("get_task", json!({"path":path}));
    assert_eq!(blocked["task"]["ready"], false);
    assert_eq!(blocked["task"]["version"], edited["task"]["version"]);
    assert_eq!(
        host.tool("list_tasks", ready)["tasks"][0]["path"],
        "Gate.md"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), saved);
}
