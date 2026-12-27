//! Walk one task from a dirty design note to a cross-project review and back.
//! All paths, the pasteboard and the clock belong to the virtual host.
use super::*;
use gpui::{ClipboardItem, EntityInputHandler};

const PLAN: &str =
    "# Checkout\n\n- [ ] Compare logs\n\n## Retry policy\n\nKeep the same request ID";
const LINK: &str = "https://example.test/payments/pull/42#discussion";
const CAPTURED: &str = "Tasks/Retry checkout.md";
const HIDDEN: &str = "Tasks/Trace retries.md";
const REASON: &str = "Payments needs the idempotency header in staging";

fn keys(h: &mut Check, sequence: &'static str) {
    for key in sequence.split_whitespace() {
        h.key(key);
    }
}

fn paste(h: &mut Check, text: &str) {
    h.update(|_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.into())));
    h.key("cmd-v");
}

fn click_menu(h: &mut Check, label: &str) {
    let position = h.update(|app, _, _| {
        app.tasks
            .menu_row(label)
            .unwrap_or_else(|| panic!("no menu row {label}"))
            .center()
    });
    click_at(h, position);
}

fn held_escape(h: &mut Check) {
    h.event(PlatformInput::KeyDown(KeyDownEvent {
        keystroke: Keystroke::parse("escape").unwrap(),
        is_held: true,
        prefer_character_input: false,
    }));
}

fn compact_visits(h: &mut Check) {
    // The title bar is above the project tabs, inside the pane's scrim.
    let pane = h.update(|app, _, _| app.tabs.pane_area.get());
    click_at(h, pane.origin + point(px(48.), px(24.)));
    h.update(|app, w, _| {
        assert!(app.tasks.focus.is_focused(w));
        assert!(app.tasks.cursor.is_none());
    });

    // Leave the selected card at the top while scrolling the viewport away.
    // Two visits must retain that first offset and cursor, even when the
    // intermediate project is hidden and the next one has a different layout.
    let app_tab = project_tab(h, 1);
    click_at(h, app_tab.center());
    h.key("home");
    let (cursor, top, center) = h.update(|app, _, _| {
        assert_eq!(app.explorer.task_preferences().project, "App");
        (
            app.tasks.cursor.clone().unwrap(),
            app.tasks.stacked_bounds(3).unwrap().top(),
            app.tasks.stacked_viewport().center(),
        )
    });
    h.event(PlatformInput::Scroll(ScrollEvent {
        position: center,
        delta: ScrollDelta::Pixels(point(px(0.), px(-124.))),
        ..Default::default()
    }));
    let scrolled = h.update(|app, _, _| app.tasks.stacked_bounds(3).unwrap().top());
    assert!(scrolled < top);
    keys(h, "shift-a n home enter");
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new(HIDDEN))));
    keys(h, "shift-a b home enter");
    h.update(|app, _, _| {
        assert_eq!(
            app.tasks.cursor.as_deref(),
            Some(Path::new("Tasks/Review API.md"))
        );
        assert_eq!(app.tasks.saved_cursor().as_ref(), Some(&cursor));
    });
    click_at(h, point(pane.center().x, pane.top() + px(3.)));
    h.update(|app, w, _| {
        assert!(app.tasks.focus.is_focused(w));
        assert_eq!(app.tasks.cursor.as_ref(), Some(&cursor));
        assert_eq!(app.tasks.stacked_bounds(3).unwrap().top(), scrolled);
    });
}

fn fixture(root: &Path) {
    fs::create_dir_all(root.join(".todo")).unwrap();
    fs::create_dir_all(root.join("Tasks")).unwrap();
    fs::write(root.join("Checkout.md"), PLAN).unwrap();
    let now = today();
    let rows = [
        (
            "Trace retries",
            "Platform",
            "Retry checkout",
            "task-stage: doing\ntask-priority: high\nowner: [gateway] # keep".into(),
        ),
        (
            "Review release",
            "App",
            "Review release notes",
            format!("task-due: {now}\ntask-stage: review"),
        ),
        (
            "Review API",
            "App API",
            "Review release notes",
            format!(
                "task-due: {}\ntask-blocked-by: Waiting for schema review",
                now - Days::new(1)
            ),
        ),
        (
            "Rollback",
            "App API",
            "Verify rollback script",
            format!("task-due: {}\ntask-stage: doing", now + Days::new(7)),
        ),
        (
            "Examples",
            "Docs",
            "Publish request examples",
            "task-blocked-by: https://example.test/docs/issues/6".into(),
        ),
        (
            "Events",
            "App",
            "Compare client traces",
            "task-priority: medium\ntask-stage: doing".into(),
        ),
        (
            "Signoff",
            "App",
            "Get release signoff",
            "task-priority: high".into(),
        ),
        (
            "Limits",
            "App",
            "Document rate limits",
            "task-stage: backlog".into(),
        ),
        (
            "Build",
            "App",
            "Build test image",
            "task-stage: doing\ntask-status: done".into(),
        ),
    ];
    for (name, project, title, extra) in rows {
        fs::write(
            root.join(format!("Tasks/{name}.md")),
            format!(
                "---\ntype: task\ntask-project: {project}\ntask-title: {title}\n{extra}\n---\n"
            ),
        )
        .unwrap();
    }
    let layout = serde_json::json!({
        "projects": [
            {"name":"Inbox","colorId":"teal"},
            {"name":"App","colorId":"indigo"},
            {"name":"App API","colorId":"amber"},
            {"name":"Docs","colorId":"violet"},
            {"name":"Platform","colorId":"teal","hidden":true}
        ],
        "taskOrder": [HIDDEN,"Tasks/Review release.md","Tasks/Signoff.md"]
    });
    fs::write(root.join(".todo/taskboard.json"), layout.to_string()).unwrap();
}

fn select_passage(h: &mut Check) -> String {
    h.row("Checkout.md");
    keys(h, "cmd-end space o n space r e t r y");
    let live = h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            let text = editor.input.text();
            editor
                .input
                .select(text.find("Keep the").unwrap(), false)
                .unwrap();
            editor.input.select(text.len(), true).unwrap();
            cx.notify();
            text
        })
    });
    h.draw();
    assert_eq!(live, format!("{PLAN} on retry"));
    live
}

fn capture(h: &mut Check) {
    h.key("ctrl-cmd-t");
    paste(h, "Retry checkout");
    keys(h, "tab space tab");
    paste(h, LINK);
}

fn open_source(h: &mut Check, root: &Path, live: &str) {
    h.key("enter");
    let link = h.update(|app, w, cx| {
        assert_eq!(
            app.file.path.as_deref(),
            Some(root.join(CAPTURED).as_path())
        );
        app.editor.update(cx, |editor, cx| {
            let start = editor.input.text().find("[Checkout]").unwrap() + 1;
            let range = editor
                .input
                .to_utf16(start..start + "Checkout".len())
                .unwrap();
            editor
                .bounds_for_range(range, Default::default(), w, cx)
                .expect("visible source link")
                .center()
        })
    });
    h.capture("projects-task-note.png");
    click_at(h, link);
    h.update(|app, w, cx| {
        assert_eq!(
            app.file.path.as_deref(),
            Some(root.join("Checkout.md").as_path())
        );
        let editor = app.editor.read(cx);
        assert_eq!(editor.input.text(), live);
        assert!(editor.has_focus(w));
        assert_eq!(
            editor.input.session.selection().head.offset.0,
            PLAN.find("Retry policy").unwrap()
        );
    });
    assert_eq!(fs::read_to_string(root.join("Checkout.md")).unwrap(), PLAN);
}

pub(super) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Engineering");
    fixture(&root);
    let store = Store::at(&dir.path().join("state"));
    let mut h = Check::new(output.clone(), 1440., 850.);
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(&root);
    let live = select_passage(&mut h);
    capture(&mut h);
    h.capture("projects-capture.png");
    h.key("enter");
    let read = |key| fs::read_to_string(root.join(key)).unwrap();
    let text = read(CAPTURED);
    assert!(
        text.contains(LINK) && text.contains("[Checkout](Checkout.md#retry-policy)"),
        "{text}"
    );
    assert!(text.contains("ID on retry") && !text.contains("Compare logs"));
    h.update(|app, w, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(
            editor.input.session.selection().bytes(),
            PLAN.find("Keep the").unwrap()..live.len()
        );
    });

    keys(&mut h, "cmd-alt-t home shift-f10 end up up right");
    click_menu(&mut h, "App");
    h.update(|app, _, _| assert_eq!(app.explorer.task_preferences().project, "App"));
    keys(&mut h, "home e tab tab tab tab space");
    paste(&mut h, REASON);
    h.capture("projects-edit.png");
    h.key("enter");
    assert!(read(CAPTURED).contains(REASON));
    h.advance(8_100);
    h.key("s");
    paste(&mut h, "Test a timeout after commit");
    keys(&mut h, "enter escape");
    assert!(read(CAPTURED).contains("- [ ] Test a timeout after commit"));
    h.capture("projects-board.png");
    open_source(&mut h, &root, &live);

    keys(&mut h, "cmd-alt-t / r e l e a s e enter shift-f");
    click_menu(&mut h, "Save filter…");
    paste(&mut h, "Monday");
    keys(&mut h, "enter home");
    let previous = h.update(|app, _, _| {
        assert_eq!(
            app.explorer.task_preferences().active_filter.as_deref(),
            Some("Monday")
        );
        app.tasks.cursor.clone().unwrap()
    });
    let layout = read(".todo/taskboard.json");
    // Interrupt a real card edit by clicking the toolbar Agenda button
    // immediately to the left of Sort. The focus owner is still a text input.
    keys(&mut h, "e tab tab tab tab space");
    paste(&mut h, "Release coordinator");
    h.advance(300);
    let sort = h.update(|app, _, _| app.tasks.task_sort_button());
    click_at(&mut h, sort - point(px(62.), px(0.)));
    h.update(|app, w, _| {
        assert!(app.inspector.focus.is_focused(w) && !app.tasks.editing());
        assert_eq!(app.tasks.insight_file_count(), 8);
    });
    // The undated group initially shows three. Expand its fourth item
    // above the two blocked rows without changing the saved Board filter.
    keys(&mut h, "end up up enter");
    h.update(|app, _, _| assert_eq!(app.tasks.insight_file_count(), 9));
    keys(&mut h, "r home");
    h.update(|app, _, _| assert_eq!(app.tasks.insight_file_count(), 6));
    h.capture("projects-ready.png");
    keys(&mut h, "b home");
    h.update(|app, _, _| assert_eq!(app.tasks.insight_file_count(), 3));
    h.capture("projects-blocked.png");
    // The full URL offers a named action. Inspect and cancel it without
    // ever launching an external app or contacting a real issue tracker.
    keys(&mut h, "down enter shift-f10");
    h.capture("projects-blocker-link.png");
    h.update(|app, _, _| {
        assert_eq!(
            app.tasks.cursor.as_deref(),
            Some(Path::new("Tasks/Examples.md"))
        );
        assert!(
            app.tasks
                .menu_row("Open blocker link, https://example.test/docs/issues/6")
                .is_some()
        );
    });
    h.key("escape");
    held_escape(&mut h);
    h.update(|app, _, _| {
        assert_eq!(
            app.tasks.cursor.as_deref(),
            Some(Path::new("Tasks/Examples.md"))
        );
        assert_eq!(app.tasks.saved_cursor().as_ref(), Some(&previous));
    });
    keys(&mut h, "escape shift-a");
    h.update(|app, _, cx| app.appearance(Some(true), cx));
    keys(&mut h, "n home");
    h.update(|app, _, _| assert_eq!(app.tasks.insight_file_count(), 6));
    h.capture("projects-undated-dark.png");
    let row = h.update(|app, _, _| app.tasks.insight_bounds(Path::new(HIDDEN)).unwrap());
    click_at(&mut h, point(row.left() + px(56.), row.top() + px(20.)));
    h.update(|app, _, _| {
        assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new(HIDDEN)));
        assert_eq!(app.explorer.task_preferences().project, "App");
    });
    h.capture("projects-reveal-dark.png");
    let before = read(HIDDEN);
    keys(&mut h, "d right enter");
    assert!(read(HIDDEN).contains(&format!("task-due: {}", today() + Days::new(1))));
    h.key("u");
    assert_eq!(read(HIDDEN), before);
    h.key("cmd-enter");
    assert!(read(HIDDEN).contains("task-status: done"));
    h.key("u");
    assert_eq!(read(HIDDEN), before);
    h.key("escape");
    held_escape(&mut h);
    h.update(|app, w, _| {
        assert!(app.tasks.focus.is_focused(w));
        assert_eq!(app.tasks.cursor.as_ref(), Some(&previous));
        assert_eq!(app.explorer.task_preferences().filters.search, "release");
    });
    assert_eq!(read(".todo/taskboard.json"), layout);
    h.capture("projects-return-dark.png");
    keys(&mut h, "shift-n enter");
    h.capture("projects-resume-dark.png");
    // Typing must continue at the old caret in Blocked by. Verify local
    // Undo still belongs to that editor after two temporary reveals.
    keys(&mut h, "s cmd-z s enter");
    let signoff = read("Tasks/Signoff.md");
    assert!(
        signoff.contains("task-blocked-by: \"Release coordinators\""),
        "{signoff}"
    );
    assert!(signoff.contains("task-title: Get release signoff\n"));
    h.advance(8_100);

    let mut small = Check::new(output, 390., 558.);
    let small_store = Store::at(&dir.path().join("compact"));
    small.update(|app, _, _| {
        app.explorer
            .configure(small_store.clone(), &small_store.layout())
    });
    small.choose(&root);
    select_passage(&mut small);
    small.update(|app, _, cx| {
        app.explorer.shown = false;
        app.appearance(Some(true), cx);
    });
    capture(&mut small);
    small.capture("projects-capture-compact-dark.png");
    // Click the checked source, then toggle it back with the keyboard.
    small.click(49., 166.);
    small.capture("projects-capture-off-compact-dark.png");
    small.key("space");
    keys(&mut small, "escape cmd-alt-t shift-a");
    small.click(336., 148.);
    small.key("home");
    small.update(|app, _, _| assert_eq!(app.tasks.insight_file_count(), 4));
    small.capture("projects-blocked-compact-dark.png");
    small.update(|app, _, cx| app.appearance(Some(false), cx));
    keys(&mut small, "n home enter");
    small.capture("projects-reveal-compact.png");
    small.update(|app, _, _| {
        // Empty Backlog takes two rows. The next two are Doing and its card.
        let view = app.tasks.stacked_viewport();
        let header = app.tasks.stacked_bounds(2).unwrap();
        let card = app.tasks.stacked_bounds(3).unwrap();
        assert!(header.top() >= view.top() && card.bottom() <= view.bottom());
    });
    compact_visits(&mut small);
    assert_eq!(read(".todo/taskboard.json"), layout);
    assert_eq!(read("Checkout.md"), PLAN);
    drop(small);

    // Resolve the original task, schedule it from Board, complete via the
    // Calendar day menu, undo, then complete and reopen it from Board.
    keys(&mut h, "shift-a b");
    let row = h.update(|app, _, _| app.tasks.insight_bounds(Path::new(CAPTURED)).unwrap());
    click_at(&mut h, point(row.left() + px(56.), row.top() + px(20.)));
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new(CAPTURED))));
    // Calendar still takes focus next to the visit. Keep promotes the
    // currently visible project and filters to the full-width board.
    h.key("c");
    h.update(|app, w, _| assert!(app.inspector.focus.is_focused(w)));
    keys(&mut h, "escape k");
    h.update(|app, w, _| {
        assert!(app.tasks.focus.is_focused(w));
        assert_eq!(
            app.tasks.saved_cursor().as_deref(),
            Some(Path::new(CAPTURED))
        );
        assert!(app.explorer.task_preferences().filters.search.is_empty());
    });
    keys(&mut h, "f2 tab tab tab tab cmd-a backspace enter");
    assert!(!read(CAPTURED).contains("task-blocked-by"));
    // Measure the collapsed card, then tick the first checkbox right below
    // it. The literal selection stays intact and generates no checklist row.
    if h.update(|app, _, _| app.tasks.subtasks_expanded(Path::new(CAPTURED))) {
        h.key("shift-s");
    }
    let card = lane_row(&mut h, Stage::Backlog, 0);
    h.key("shift-s");
    click_at(
        &mut h,
        point(card.left() + px(44.), card.bottom() + px(12.)),
    );
    assert!(read(CAPTURED).contains("- [x] Test a timeout after commit"));
    keys(&mut h, "d right enter c");
    let scheduled = read(CAPTURED);
    assert!(scheduled.contains(&format!("task-due: {}", today() + Days::new(1))));
    h.update(|app, _, _| assert_eq!(app.calendar_count(app.calendar_day()), 1));
    keys(&mut h, "space down down right right");
    click_menu(&mut h, "Complete task");
    assert!(read(CAPTURED).contains("task-status: done"));
    h.capture("projects-calendar-done-dark.png");
    h.key("u");
    assert_eq!(read(CAPTURED), scheduled);
    h.key("escape");
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new(CAPTURED))));
    h.key("cmd-enter");
    assert!(read(CAPTURED).contains("task-status: done"));
    h.key("cmd-enter");
    let reopened = read(CAPTURED);
    assert!(reopened.contains("task-status: open") && !reopened.contains("task-closed"));
    assert!(reopened.contains(LINK) && reopened.contains("[Checkout](Checkout.md#retry-policy)"));
    h.key("cmd-enter");
    let finished = read(CAPTURED);
    assert!(finished.contains("task-status: done") && finished.contains(LINK));
    assert!(
        finished.contains("- [x] Test a timeout after commit") && finished.contains("ID on retry")
    );
    assert_eq!(read("Checkout.md"), PLAN);
    assert_eq!(read(".todo/taskboard.json"), layout);
    assert_eq!(fs::read_dir(root.join("Tasks")).unwrap().count(), 10);
    println!(
        "Passed project capture, exact source return, triage, follow-up, cross-project review, date and status Undo, hidden project return and compact controls."
    );
}
