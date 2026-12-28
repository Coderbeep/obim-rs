use super::*;
fn task(source: &str) -> TaskNote {
    parse(
        Path::new("Tasks/Fallback.md").into(),
        source,
        SystemTime::UNIX_EPOCH,
    )
    .unwrap()
}
const DAY: &str = "2026-12-19";

#[test]
fn dependency_target_ids_are_opt_in_versioned_and_never_replaced() {
    let day = date(DAY).unwrap();
    let source = "\u{feff}---\r\ntype: task\r\ntask-status: done\r\ntask-closed: 2026-11-01\r\nteam: [x, y] # keep\r\n---\r\nBody\r\n";
    let original = task(source);
    assert!(original.id.is_none());
    let id = Uuid::new_v4();
    let change = Change::AssignId(id);
    let next = change.apply(&original, source, day).unwrap();
    assert_eq!(
        next,
        source.replace(
            "---\r\nBody",
            &format!("obim-task-id: \"{id}\"\r\n---\r\nBody")
        )
    );
    let assigned = task(&next);
    assert_eq!(assigned.id, Some(id));
    assert_eq!(change.apply(&assigned, &next, day).unwrap(), next);
    assert!(change.apply(&original, &next, day).is_err());
    assert!(assigned.assign_id(&next, Uuid::new_v4()).is_err());
    assert!(original.assign_id(source, Uuid::nil()).is_err());
    for field in [
        "obim-task-id: old".to_owned(),
        "task-status: unknown".to_owned(),
        format!("task-depends-on: {id}"),
    ] {
        let source = format!("---\ntype: task\n{field}\n---\n");
        assert!(change.apply(&task(&source), &source, day).is_err());
    }
}

#[test]
fn dependency_lists_round_trip_alongside_freeform_blockers() {
    let day = date(DAY).unwrap();
    let mut fields = Fields::new("Checkout");
    fields.title = "Record walkthrough".into();
    let plain = create(&fields, "", day).unwrap();
    assert!(!plain.contains("obim-task-id"));
    assert!(!plain.contains("task-depends-on"));
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    fields.blocked_by = Some("External review".into());
    fields.dependencies = vec![a, b];
    let source = create(&fields, "Body", day).unwrap();
    assert!(source.contains(&format!("task-depends-on: [\"{a}\",\"{b}\"]")));
    assert_eq!(task(&source).fields, fields);
    fields.dependencies.remove(0);
    let source = Change::Fields(fields.clone())
        .apply(&task(&source), &source, day)
        .unwrap();
    assert_eq!(task(&source).fields, fields);
    fields.dependencies.clear();
    let next = Change::Fields(fields.clone())
        .apply(&task(&source), &source, day)
        .unwrap();
    assert!(!next.contains("task-depends-on"));
    assert_eq!(task(&next).fields, fields);
    assert_eq!(body(&next), Some("\nBody"));
}

#[test]
fn dependency_edits_preserve_authored_yaml_and_protect_comments() {
    let day = date(DAY).unwrap();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    for list in [format!(" '{a}'"), format!("\n  - {a}\n  - {b}")] {
        let source = format!("---\ntype: task\ntask-depends-on:{list}\nteam: QA # keep\n---\n");
        let original = task(&source);
        assert_eq!(original.fields.dependencies[0], a);
        let mut fields = original.fields.clone();
        fields.title = "Changed".into();
        let renamed = Change::Fields(fields.clone())
            .apply(&original, &source, day)
            .unwrap();
        assert!(renamed.contains(&format!("task-depends-on:{list}\nteam: QA # keep")));
        fields.dependencies.clear();
        let clear = Change::Fields(fields);
        let cleared = clear.apply(&original, &source, day).unwrap();
        assert!(!cleared.contains("task-depends-on"));
        assert!(cleared.contains("team: QA # keep"));
        let commented = source.replace("\nteam", " # required\nteam");
        assert!(clear.apply(&task(&commented), &commented, day).is_err());
    }
}

#[test]
fn dependency_parser_and_writes_reject_broken_duplicate_and_self_links() {
    let day = date(DAY).unwrap();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let source = format!("---\ntype: task\nobim-task-id: {a}\n---\n");
    let original = task(&source);
    for ids in [vec![Uuid::nil()], vec![b, b], vec![a]] {
        let mut fields = original.fields.clone();
        fields.dependencies = ids;
        assert!(
            Change::Fields(fields)
                .apply(&original, &source, day)
                .is_err()
        );
    }
    for bad in [
        format!("obim-task-id: {}", Uuid::nil()),
        format!("task-depends-on: [{b}, broken]"),
        format!("task-depends-on: [{b}, {b}]"),
        format!("obim-task-id: {a}\ntask-depends-on: [{a}]"),
        "task-depends-on: [null]".into(),
    ] {
        let source = format!("---\ntype: task\n{bad}\n---\n");
        let parsed = task(&source);
        assert!(!parsed.issues.is_empty(), "{bad}");
        assert!(Change::Due(Some(day)).apply(&parsed, &source, day).is_err());
    }
}

#[test]
fn blocking_reason_is_independent_of_stage_closure_and_unrelated_yaml() {
    let day = date(DAY).unwrap();
    let original = "---\r\ntype: task\r\ntask-status: open\r\ntask-stage: review\r\nteam: [x, y] # keep\r\n---\r\nBody\r\n";
    let mut fields = task(original).fields;
    fields.blocked_by = blocker("  API #24: \"auth\"  ").unwrap();
    let mut source = Change::Fields(fields)
        .apply(&task(original), original, day)
        .unwrap();
    assert!(task(&source).matches("api #24"));
    assert!(source.contains("task-blocked-by: \"API #24: \\\"auth\\\"\"\r\n"));
    for status in [Status::Done, Status::Open] {
        source = Change::Status(status)
            .apply(&task(&source), &source, day)
            .unwrap();
        let current = task(&source);
        assert_eq!(current.status, status);
        assert_eq!(current.fields.stage, Stage::Review);
        assert_eq!(
            current.fields.blocked_by.as_deref(),
            Some("API #24: \"auth\"")
        );
    }
    let mut fields = task(&source).fields;
    fields.blocked_by = blocker("").unwrap();
    assert_eq!(
        Change::Fields(fields)
            .apply(&task(&source), &source, day)
            .unwrap(),
        original
    );
}

#[test]
fn blocker_edits_preserve_comments_and_cannot_overwrite_a_different_revision() {
    let day = date(DAY).unwrap();
    let original = "---\ntype: task\ntask-blocked-by: review # keep\n---\n";
    let before = task(original);
    let mut fields = before.fields.clone();
    fields.blocked_by = None;
    let clear = Change::Fields(fields);
    assert!(clear.apply(&before, original, day).is_err());
    assert!(
        clear
            .apply(&before, &original.replace(" # keep", ""), day)
            .is_err()
    );
    assert!(blocker(&"é".repeat(500)).is_ok());
    assert!(blocker(&"é".repeat(501)).is_err());
    assert!(blocker("a\nb").is_err());
    assert!(blocker("a\u{2028}b").is_err());
    assert!(blocker("a\u{2029}b").is_err());
    assert!(web_url("https://example.test/issue/22#review").is_some());
    for text in [
        "file:///tmp/test",
        "https://a@b.test/1",
        "https://b.test/1 and 2",
        "www.test",
    ] {
        assert!(web_url(text).is_none());
    }
}

#[test]
fn board_edits_check_the_final_utf8_size_including_the_closing_date() {
    let day = date(DAY).unwrap();
    let complete = Change::Status(Status::Done);
    let mut source = "---\ntype: task\n---\n".to_owned();
    let header_len = complete.apply(&task(&source), &source, day).unwrap().len();
    source.push_str(&"x".repeat(MAX_BYTES - header_len));
    let next = complete.apply(&task(&source), &source, day).unwrap();
    assert_eq!(next.len(), MAX_BYTES);
    source.pop();
    source.push('é');
    let error = complete.apply(&task(&source), &source, day).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
    assert!(error.to_string().contains("2 MiB"));
}

#[test]
fn template_headers_do_not_create_live_tasks() {
    let header = "---\ntype: task\n---\n";
    assert!(
        parse(
            Path::new("Follow up.knap.md").into(),
            header,
            SystemTime::UNIX_EPOCH
        )
        .is_none()
    );
    assert!(
        parse(
            Path::new("Follow up.md").into(),
            header,
            SystemTime::UNIX_EPOCH
        )
        .is_some()
    );
}

#[test]
fn only_task_notes_and_repairable_candidates() {
    for s in [
        "type: Task",
        "type: [task]",
        "type: ' task '",
        "tags: [task]",
        "nested:\n  type: task\nbroken: [",
    ] {
        let input = format!("---\n{s}\n---\ntype: task");
        assert!(parse(Path::new("x").into(), &input, SystemTime::UNIX_EPOCH).is_none());
    }
    let source = "---\ntype: 'task' # keep\nbroken: [\n---\n";
    let bad = task(source);
    assert!(!bad.issues.is_empty());
    assert_eq!(bad.fields.title, "Fallback");
    assert!(
        Change::Status(Status::Done)
            .apply(&bad, source, date(DAY).unwrap())
            .is_err()
    );
    assert!(
        parse(
            Path::new("x.md").into(),
            "---\ntype: task\nbroken: [",
            SystemTime::UNIX_EPOCH
        )
        .is_none()
    );
}

#[test]
fn metadata_issue_wording_matches_obim() {
    let issues = |properties: &str| task(&format!("---\ntype: task\n{properties}\n---\n")).issues;
    assert_eq!(
        issues("task-status: waiting"),
        ["“task-status” must be open, done, or cancelled."]
    );
    assert_eq!(
        issues("task-status: [open]"),
        ["“task-status” must be open, done, or cancelled."]
    );
    assert_eq!(
        issues("task-stage: planning"),
        ["“task-stage” must be backlog, doing, or review."]
    );
    assert_eq!(
        issues("task-priority: custom"),
        ["“task-priority” must be high, medium, or low."]
    );
    assert_eq!(
        issues("task-project: [Research]"),
        ["“task-project” must be a project name."]
    );
    for key in ["task-created", "task-closed", "task-due"] {
        assert_eq!(
            issues(&format!("{key}: soon")),
            [format!("“{key}” must be a YYYY-MM-DD date.")]
        );
        assert_eq!(
            issues(&format!("{key}: [2026-08-10]")),
            [format!("“{key}” must be a YYYY-MM-DD date.")]
        );
    }
    assert_eq!(
        issues("task-closed: 2026-08-10"),
        ["Open tasks cannot have “task-closed”."]
    );
    assert_eq!(
        issues(
            "task-status: waiting\ntask-closed: 2026-08-10\ntask-project: [x]\ntask-stage: nope\ntask-due: soon\ntask-priority: custom"
        ),
        [
            "“task-status” must be open, done, or cancelled.",
            "Open tasks cannot have “task-closed”.",
            "“task-project” must be a project name.",
            "“task-stage” must be backlog, doing, or review.",
            "“task-due” must be a YYYY-MM-DD date.",
            "“task-priority” must be high, medium, or low.",
        ]
    );
    let quoted = task("---\ntype: \"task\" # keep\ntask-status: 'done' # note\n---\n");
    assert_eq!(quoted.status, Status::Done);
    assert!(quoted.issues.is_empty());
}

#[test]
fn authored_fields_survive_complete_and_reopen() {
    let s = "\u{feff}---\r\ntype: task\r\n# metadata\r\ncustom: {abc: [123]}\r\ntask-stage: doing\r\ntask-project: ' A   B '\r\ntask-priority: Urgent\r\ntask-status: open\r\ntags: [Deep, deep, work]\r\n---\r\n# Fallback\r\n\r\nBody.\r\n";
    let before = task(s);
    assert_eq!(before.preview, "Body.");
    assert_eq!(before.fields.tags, ["Deep", "work"]);
    assert_eq!(before.fields.priority, Some(Priority::High));
    assert_eq!(before.fields.project, "A B");
    let done = Change::Status(Status::Done)
        .apply(&before, s, date(DAY).unwrap())
        .unwrap();
    assert_eq!(
        done,
        s.replace("status: open", "status: done")
            .replace("\r\n---\r\n#", "\r\ntask-closed: 2026-12-19\r\n---\r\n#")
    );
    assert_eq!(task(&done).column(), Stage::Done);
    let reopened = Change::Status(Status::Open)
        .apply(&task(&done), &done, date(DAY).unwrap())
        .unwrap();
    assert_eq!(reopened, s);
    assert_eq!(task(&reopened).column(), Stage::Doing);
}

#[test]
fn deferral_and_date_only_changes_preserve_other_fields_and_require_the_same_source() {
    let source = "---\r\ntype: task\r\ntask-due: 2024-02-28\r\n# keep\r\ncustom: [one, two]\r\n---\r\nBody\r\n";
    let initial = task(source);
    let moved = Change::NextDay
        .apply(&initial, source, date(DAY).unwrap())
        .unwrap();
    assert_eq!(moved, source.replace("2024-02-28", "2024-02-29"));
    let after = task(&moved);
    let restore = Change::Due(initial.fields.due);
    assert!(
        restore
            .apply(&after, &format!("{moved}edit"), date(DAY).unwrap())
            .is_err()
    );
    assert_eq!(
        restore.apply(&after, &moved, date(DAY).unwrap()).unwrap(),
        source
    );
    assert_eq!(
        Change::Due(None)
            .apply(&after, &moved, date(DAY).unwrap())
            .unwrap(),
        source.replace("task-due: 2024-02-28\r\n", "")
    );
    for field in [
        "",
        "task-due: 2024-02-28 # protect",
        "task-due: 9999-12-31",
        "task-due: 2024-02-28\ntask-status: done",
    ] {
        let text = format!("---\ntype: task\n{field}\n---\n");
        assert!(
            Change::NextDay
                .apply(&task(&text), &text, date(DAY).unwrap())
                .is_err()
        );
    }
}

#[test]
fn editable_fields_tags_and_literal_titles() {
    let mut f = Fields::new("A: #1");
    f.title = "📚 Who: \"you\" / me?".into();
    f.due = date("2028-02-29");
    f.tags = tags(["x", " X ", "a  b", "#1"]);
    f.stage = Stage::Review;
    let s = create(&f, "a\n", date(DAY).unwrap()).unwrap();
    assert_eq!(task(&s).fields, f);
    assert_eq!(filename(&f.title), "📚 Who you me");
    assert_eq!(filename("..//\\*"), "Task");
    assert!(filename(&"😀".repeat(90)).len() <= 180);
    assert!(date("2026-02-29").is_none());
    let s = "---\ntype: task\ntags:\n  - hello\n  - there\ncustom: 10\n---\n# Intro";
    let next = Change::Fields(f.clone())
        .apply(&task(s), s, date(DAY).unwrap())
        .unwrap();
    assert_eq!(task(&next).fields, f);
    assert!(next.contains("custom: 10\n"));
    assert!(next.ends_with("---\n# Intro"));
    let moved = Change::Move(Stage::Backlog)
        .apply(&task(&next), &next, date(DAY).unwrap())
        .unwrap();
    assert!(!moved.contains("task-stage:"));
}

#[test]
fn rejects_stale_comments_and_ambiguous_values() {
    for field in [
        "task-status: open # important",
        "task-status: [open]",
        "task-due: 2026-02-29",
        "task-closed: 2026-01-03",
    ] {
        let s = format!("---\ntype: task\n{field}\n---\n");
        let change = Change::Status(Status::Done);
        assert!(change.apply(&task(&s), &s, date(DAY).unwrap()).is_err());
    }
    let before = "---\ntype: task\n---\n";
    assert!(
        Change::Status(Status::Cancelled)
            .apply(&task(before), &format!("{before}x"), date(DAY).unwrap())
            .is_err()
    );
}

#[test]
fn repair_is_all_or_nothing_and_only_unwraps_authored_singletons() {
    let s = "---\ntype: task\n# keep\ntask-priority: [Urgent]\ntask-status: [done]\ntask-closed:\n  - 2024-02-29\ntags: [paper] # shared\ncustom: { x: y }\n---\n\nBody\n";
    let repaired = Change::Repair
        .apply(&task(s), s, date(DAY).unwrap())
        .unwrap();
    assert_eq!(
        repaired,
        s.replace("[Urgent]", "high")
            .replace("[done]", "done")
            .replace("\n  - 2024", " 2024")
    );
    assert_eq!(
        Change::Repair
            .apply(&task(&repaired), &repaired, date(DAY).unwrap())
            .unwrap(),
        repaired
    );
    for field in [
        "task-status: [open, done]",
        "task-status: [open] # keep",
        "task-status: [lost]",
        "task-due: soon",
        "task-status: open\ntask-closed: [2024-02-29]",
        "broken: [",
    ] {
        let source = format!("---\ntype: task\ntask-priority: [high]\n{field}\n---\n");
        assert!(
            Change::Repair
                .apply(&task(&source), &source, date(DAY).unwrap())
                .is_err()
        );
    }
}

#[test]
fn card_previews_show_labels_and_excerpt_without_losing_searchable_links() {
    let task = task(
        "---\ntype: task\n---\n[PR 42](https://example.test/commit/abc)\n\nSource: [Plan](Specs/Plan.md#retry)\n\n~~~text\nKeep the\nsame ID\n~~~\n\n- [ ] Follow up\n",
    );
    assert_eq!(task.card_text, "PR 42. Source: Plan. Keep the same ID");
    assert!(task.matches("commit/abc"));
    assert_eq!(task.checks.len(), 1);
    assert!(card_text(&"🪐".repeat(1500)).chars().count() <= 180);
}

#[test]
fn previews_keep_indented_examples_and_skip_the_first_title_and_real_tasks() {
    for prefix in ["    ", "\t"] {
        let s = format!("---\ntype: task\n---\n\n{prefix}# Fallback\n\n- [ ] Real\n");
        assert_eq!(task(&s).preview, format!("{prefix}# Fallback"));
    }
}

#[test]
fn obim_and_native_tasks_roundtrip_with_the_same_fields_and_exact_lifecycle_edits() {
    // scripts/reference/obim-tasks.cjs checks the other direction with Obim’s
    // actual TypeScript reader and writer. No Node dependency in Rust tests.
    let data: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/data/task-interchange.json")).unwrap();
    let original = data["obim"].as_str().unwrap();
    let before = task(original);
    assert!(before.issues.is_empty());
    assert_eq!(before.fields.title, "Publish: #1");
    assert_eq!(before.fields.project, "Sky Map");
    assert_eq!(before.fields.stage, Stage::Review);
    assert_eq!(before.fields.due, date("2028-02-29"));
    assert_eq!(before.fields.priority, Some(Priority::Medium));
    assert_eq!(before.fields.tags, ["North", "field work"]);
    assert_eq!(before.checks[1].depth, 1);
    assert!(before.checks[1].checked);
    let today = date(data["today"].as_str().unwrap()).unwrap();
    let tomorrow = date(data["tomorrow"].as_str().unwrap()).unwrap();
    let native = create(
        &before.fields,
        data["input"]["initialBody"].as_str().unwrap(),
        today,
    )
    .unwrap();
    assert_eq!(data["native"], native);
    let closed = Change::Status(Status::Done)
        .apply(&before, original, tomorrow)
        .unwrap();
    assert_eq!(data["done"], closed);
    assert_eq!(
        Change::Status(Status::Open)
            .apply(&task(&closed), &closed, tomorrow)
            .unwrap(),
        original
    );
}

#[test]
fn labels_use_display_text_but_commands_retain_the_original_markdown() {
    let s = "- [ ] Check the **sky** and [forecast](weather.md)\n";
    let checks = checklist(s);
    assert_eq!(checks[0].label(), "Check the sky and forecast");
    assert_eq!(
        Change::Toggle(0).checklist(s, &checks).unwrap(),
        s.replace("[ ]", "[x]")
    );
}

#[test]
fn checks_use_real_markers_and_exact_utf8_offsets() {
    let s = "---\ntype: task\nexample: |\n  - [x] yaml\n---\n🪴\n\n- [ ] one\n  - [X] two\n\n```\n- [ ] skipped\n```\n";
    let note = task(s);
    assert_eq!(note.checks.len(), 2);
    assert_eq!(note.checks[1].depth, 1);
    assert_eq!(note.checks[1].text, "two");
    assert!(note.checks[1].checked);
    assert_eq!(
        Change::Toggle(1)
            .apply(&note, s, date(DAY).unwrap())
            .unwrap(),
        s.replace("[X]", "[ ]")
    );
    let add = Change::Append("three".to_owned());
    assert!(
        add.apply(&note, s, date(DAY).unwrap())
            .unwrap()
            .ends_with("\n\n- [ ] three\n")
    );
    assert!(add.checklist("```md\n", &[]).is_err());
}
