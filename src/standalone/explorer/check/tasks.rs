//! Render and interact with a disposable workspace. No desktop surfaces,
//! user notes, persistent preferences or system pasteboard are involved.
use super::*;
use crate::standalone::tabs::HEIGHT as BAR;
use crate::standalone::tasks::note::{Stage, today};
use chrono::{Datelike, Days};
use std::time::Duration;

mod dependencies;
mod projects;

fn lane_row(h: &mut Check, stage: Stage, row: usize) -> Bounds<Pixels> {
    h.draw();
    h.update(|app, _, _| {
        app.tasks
            .lane_bounds(stage, row)
            .unwrap_or_else(|| panic!("missing {stage:?} row {row}"))
    })
}

fn reveal_lane(h: &mut Check, stage: Stage) -> Bounds<Pixels> {
    h.update(|app, _, cx| {
        app.tasks.reveal_lane(stage);
        cx.notify();
    });
    h.draw();
    lane_row(h, stage, 0)
}

fn click_at(h: &mut Check, at: Point<Pixels>) {
    h.click(at.x.into(), at.y.into());
}

fn project_tab(h: &mut Check, index: usize) -> Bounds<Pixels> {
    h.draw();
    h.update(|app, _, _| app.tasks.project_tab_bounds(index))
}

fn manage_projects(h: &mut Check) {
    let at = h.update(|app, _, _| app.tasks.project_menu_button());
    click_at(h, at);
}

fn fixture(root: &Path) {
    fs::create_dir_all(root.join("Tasks")).unwrap();
    fs::create_dir_all(root.join(".todo")).unwrap();
    for dir in ["Archive", "Images", "Observations", "Reading"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    fs::write(
        root.join("Observing plan.md"),
        include_str!("../../welcome.md"),
    )
    .unwrap();
    fs::write(
        root.join("Field notes.md"),
        "# Field notes\n\n- [x] Save frames\n- [ ] Check focus\n",
    )
    .unwrap();
    fs::write(
        root.join("Equipment.md"),
        "# Equipment\n\n- [x] Tripod\n  - [x] Mount\n  - [ ] Level\n",
    )
    .unwrap();
    let today = today();
    for ago in [0, 3, 5] {
        let day = today - Days::new(ago);
        fs::write(root.join(format!("{day}.md")), "# Field journal\n").unwrap();
    }
    let tomorrow = today + Days::new(1);
    let next = today + Days::new(4);
    let past = today - Days::new(2);
    let data = [
        (
            "Plan the winter observing night",
            format!("task-due: {tomorrow}\ntask-priority: high\ntags: [fieldwork, events]"),
            "Pick a moonless evening and confirm the group size.\n\n- [x] Check the lunar calendar\n- [ ] Reserve the west terrace\n- [ ] Send invitations",
        ),
        (
            "Check telescope alignment",
            format!("task-due: {next}\ntags: [optics]"),
            "Compare the guide scope against Polaris.",
        ),
        ("Order red filters", "task-priority: low".into(), ""),
        (
            "Prepare a finder chart",
            format!("task-stage: doing\ntask-due: {today}\ntask-priority: medium\ntags: [orion]"),
            "Mark the nebula and the brightest stars on the chart.\n\n- [x] Plot the field\n- [ ] Label the guide stars",
        ),
        (
            "Calibrate the camera",
            "task-stage: doing\ntags: [imaging]".into(),
            "Take dark frames before packing up.",
        ),
        (
            "Review exposure notes",
            format!("task-stage: review\ntask-due: {past}\ntask-priority: high"),
            "Check the last two frames for tracking errors.",
        ),
        (
            "Proofread the field guide",
            "task-stage: review\ntags: [writing]".into(),
            "",
        ),
        (
            "Clean the eyepieces",
            format!("task-status: done\ntask-closed: {today}"),
            "",
        ),
        (
            "Book the dome",
            format!("task-status: done\ntask-closed: {past}"),
            "West dome, 19:30 to 22:00.",
        ),
    ];
    let mut order = vec![];
    for (title, fields, body) in data {
        let path = format!("Tasks/{title}.md");
        fs::write(
            root.join(&path),
            format!(
                "---\ntype: task\ntask-title: {title}\ntask-project: Inbox\n{fields}\n---\n{body}\n"
            ),
        )
        .unwrap();
        order.push(path);
    }
    fs::write(root.join("Reading/Paper.md"),format!("---\ntype: task\ntask-project: Research\ntask-title: Read the sky survey\ntask-due: {next}\n---\n")).unwrap();
    fs::write(root.join(".todo/taskboard.json"),serde_json::to_string(&serde_json::json!({
        "projects":[{"name":"Inbox","colorId":"teal"},{"name":"Research","colorId":"indigo"},{"name":"Observatory","colorId":"amber"}],
        "pinnedTasks":[order[0]],"taskOrder":order
    })).unwrap()).unwrap();
}

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    dependencies::run(output.clone());
    projects::run(output.clone());
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    fixture(&root);
    inline_column_creation(output.clone());
    inline_project_recovery(output.clone());
    layout_recovery(output.clone());
    sort_and_filters(&root, output.clone());
    hover_and_insights(output.clone());
    drop_edges(output.clone());
    floating_editor(&root, output.clone());
    let mut check = Check::new(output.clone(), 1440., 810.);
    let store = Store::at(&dir.path().join("Preferences"));
    check.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    check.choose(&root);
    check.row("Observing plan.md");
    check.key("cmd-alt-t");
    check.update(|app, w, _| {
        assert!(app.tasks.shown);
        assert!(app.tasks.focus.is_focused(w));
    });
    let inbox = project_tab(&mut check, 0);
    check.update(|app, _, _| {
        let sort = app.tasks.task_sort_button();
        assert!((inbox.center().y - sort.y).abs() <= px(1.));
        assert!(inbox.right() < sort.x);
    });
    check.capture("tasks.png");
    // Open a task's due date, then use the month and daily-note controls.
    let card = lane_row(&mut check, Stage::Backlog, 0);
    click_at(
        &mut check,
        point(card.left() + px(192.), card.bottom() - px(59.)),
    );
    check.capture("tasks-quick-date.png");
    check.key("c");
    check.update(|app, _, _| {
        let prefs = app.explorer.task_preferences();
        assert!(app.tasks.shown && app.calendar_visible());
        assert_eq!(prefs.calendar_day, Some(today() + Days::new(1)));
    });
    check.click(1409., 97.);
    check.update(|app, _, _| {
        assert_eq!(
            app.explorer.task_preferences().calendar_day,
            AppView::calendar_month(today() + Days::new(1), true)
        );
    });
    check.click(1368., 97.);
    check.update(|app, _, _| {
        assert_eq!(app.explorer.task_preferences().calendar_day, Some(today()))
    });
    // A real click in the third week works regardless of the current month.
    let middle = today().with_day(15).unwrap();
    let col = middle.weekday().num_days_from_monday() as f32;
    check.click(1155. + col * 41.7, 231.);
    check
        .update(|app, _, _| assert_eq!(app.explorer.task_preferences().calendar_day, Some(middle)));
    check.key("t");
    for _ in 0..4 {
        check.key("right");
    }
    check.capture("tasks-calendar-board.png");
    check.key("a");
    check.capture("tasks-inspector-agenda.png");
    check.key("p");
    check.capture("tasks-inspector-pinned.png");
    check.key("c");
    check.key("cmd-alt-t");
    check.update(|app, _, cx| {
        assert!(app.calendar_visible() && !app.tasks.shown);
        assert_eq!(
            app.editor.read(cx).input.text(),
            include_str!("../../welcome.md")
        );
    });
    check.capture("tasks-calendar.png");
    check.update(|app, _, cx| app.appearance(Some(true), cx));
    check.capture("tasks-calendar-dark.png");
    check.update(|app, _, cx| app.appearance(Some(false), cx));
    check.key("ctrl-cmd-i");
    check.key("ctrl-shift-down");
    let top = crate::standalone::inspector::check::group(&mut check, 0);
    let divider = point(top.center().x, top.bottom() + px(4.));
    check.drag(divider, point(divider.x, px(244.)));
    check.click(1150., 29.);
    check.update(|app, _, _| assert!(app.calendar_visible()));
    check.capture("tasks-calendar-split.png");
    check.click(1170., 272.);
    check.key("ctrl-shift-left");
    // The full date target opens day actions. Return opens the day without
    // the explicit Create action and must leave the folder untouched.
    check.click(1300., 358.);
    check.update(|app, _, _| assert!(app.tasks.menu_row("Create daily note").is_some()));
    check.key("escape");
    check.key("enter");
    let day = today() + Days::new(4);
    check.update(|app, _, _| {
        assert!(!app.tasks.shown);
        assert_eq!(app.daily_date(app.editor.entity_id()), Some(day));
    });
    assert!(!root.join(format!("{day}.md")).exists());
    check.capture("tasks-calendar-day.png");
    check.key("cmd-alt-i");
    check.click(1330., 124.);
    check.update(|app, _, _| {
        assert!(!app.tasks.shown && app.calendar_visible());
        assert_eq!(app.explorer.task_preferences().calendar_day, Some(day));
    });
    check.key("cmd-alt-i");
    check.key("cmd-w");
    check.key("cmd-alt-t");
    check.update(|app, _, cx| app.appearance(Some(true), cx));
    check.capture("tasks-dark.png");
    check.update(|app, _, cx| app.appearance(Some(false), cx));
    check.key("home");
    check.key("e");
    check.update(|app, _, _| assert!(app.tasks.editing()));
    check.update(|app, _, _| assert!(app.tasks.inline_form()));
    check.capture("tasks-edit.png");
    check.key("tab");
    check.key("alt-down");
    check.capture("tasks-tag-choices.png");
    check.key("escape");
    check.key("tab");
    check.key("cmd-a");
    check.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("31022026".into()))
    });
    check.key("cmd-v");
    check.capture("tasks-date-validation.png");
    check.update(|app, _, _| assert!(app.tasks.editing()));
    check.key("escape");
    check.update(|app, _, _| assert!(!app.tasks.editing()));
    check.key("shift-f10");
    check.capture("tasks-options.png");
    check.key("end");
    check.key("up");
    check.key("right");
    check.capture("tasks-stage.png");
    check.update(|app, _, _| {
        let parent = app.tasks.menu_row("Move to stage").unwrap();
        let child = app.tasks.menu_row("Backlog").unwrap();
        // The submenu panel aligns with the triggering row and overlaps
        // it by 2px. Its first button starts inside 1px of border and 4px
        // of padding, like the renderer's context menu.
        assert!((child.left() - parent.right() - px(3.)).abs() < px(1.));
        assert!((child.top() - parent.top() - px(5.)).abs() < px(1.));
    });
    check.key("escape");
    check.update(|app, w, _| {
        assert!(app.tasks.menu_row("Move to stage").is_some());
        assert!(app.tasks.menu_row("Backlog").is_none());
        assert!(app.tasks.focus.is_focused(w));
    });
    check.key("tab");
    let card = lane_row(&mut check, Stage::Backlog, 0);
    let title = point(card.left() + px(105.), card.top() + px(24.));
    check.context_click(title, false);
    let project = check.update(|app, _, _| app.tasks.menu_row("Move to").unwrap().center());
    let stage = check.update(|app, _, _| app.tasks.menu_row("Move to stage").unwrap().center());
    check.hover(project.x.into(), project.y.into());
    let selected = check.update(|app, _, _| app.tasks.menu_row("Inbox").unwrap().center());
    // Cross another parent row briefly on the way to the project choices.
    check.hover(stage.x.into(), stage.y.into());
    check.hover(selected.x.into(), selected.y.into());
    check.cx.advance_clock(Duration::from_millis(120));
    check.draw();
    check.update(|app, _, _| assert!(app.tasks.menu_row("Inbox").is_some()));
    check.update(|app, _, cx| app.appearance(Some(true), cx));
    check.capture("tasks-project-menu.png");
    // Dwelling on a neighboring parent actually switches submenus.
    check.hover(stage.x.into(), stage.y.into());
    check.cx.advance_clock(Duration::from_millis(120));
    check.draw();
    check.update(|app, _, _| {
        assert!(app.tasks.menu_row("Backlog").is_some());
        assert!(app.tasks.menu_row("Inbox").is_none());
    });
    check.hover(project.x.into(), project.y.into());
    check.cx.advance_clock(Duration::from_millis(120));
    check.draw();
    check.click(selected.x.into(), selected.y.into());
    check.update(|app, _, cx| {
        assert!(!app.tasks.popup_open() && app.tasks.shown);
        app.appearance(Some(false), cx);
    });
    check.context_click(title, true);
    check.update(|app, _, _| assert!(app.tasks.popup_open() && app.tasks.shown));
    let open = check.update(|app, _, _| app.tasks.menu_row("Open task").unwrap().center());
    check.context_click(open, true);
    check.update(|app, _, _| assert!(app.tasks.popup_open() && app.tasks.shown));
    check.click(720., 175. + BAR); // Dismiss without opening the task underneath.
    check.update(|app, _, _| assert!(!app.tasks.popup_open() && app.tasks.shown));
    let closed = reveal_lane(&mut check, Stage::Done);
    check.context_click(
        point(closed.left() + px(110.), closed.top() + px(24.)),
        false,
    );
    let disabled = check.update(|app, _, _| {
        assert!(app.tasks.menu_row("Reopen task").is_some());
        app.tasks.menu_row("Pin task").unwrap().center()
    });
    check.hover(disabled.x.into(), disabled.y.into());
    check.click(disabled.x.into(), disabled.y.into());
    check.update(|app, _, _| assert!(app.tasks.menu_row("Pin task").is_some()));
    // A second context gesture should retarget the menu in one step.
    let card = reveal_lane(&mut check, Stage::Backlog);
    check.context_click(point(card.left() + px(105.), card.top() + px(24.)), false);
    check.update(|app, _, _| {
        assert!(app.tasks.menu_row("Complete task").is_some());
        assert!(app.tasks.menu_row("Reopen task").is_none());
    });
    check.key("escape");
    let ellipsis = point(card.right() - px(25.), card.top() + px(25.));
    check.hover(ellipsis.x.into(), ellipsis.y.into());
    click_at(&mut check, ellipsis);
    check.update(|app, _, _| {
        let row = app.tasks.menu_row("Open task").unwrap();
        assert!(
            (row.right() - ellipsis.x).abs() < px(30.),
            "{row:?} vs {ellipsis:?}"
        );
    });
    click_at(&mut check, ellipsis);
    check.update(|app, _, _| assert!(!app.tasks.popup_open() && app.tasks.shown));
    check.key("cmd-f");
    check.key("o");
    check.key("r");
    check.key("i");
    check.capture("tasks-search.png");
    check.key("escape");
    let card = reveal_lane(&mut check, Stage::Backlog);
    let progress = point(card.left() + px(56.), card.bottom() - px(59.));
    let subtask = point(card.left() + px(44.), card.bottom() + px(12.));
    click_at(&mut check, progress);
    check.capture("tasks-subtasks.png");
    let plan = root.join("Tasks/Plan the winter observing night.md");
    click_at(
        &mut check,
        point(card.left() + px(95.), card.bottom() + px(14.)),
    );
    check.update(|app, _, cx| {
        assert!(!app.tasks.shown);
        assert_eq!(app.file.path.as_deref(), Some(plan.as_path()));
        let input = &app.editor.read(cx).input;
        assert_eq!(
            input.range().start,
            input.text().find("[x] Check the lunar calendar").unwrap()
        );
    });
    check.key("cmd-shift-enter");
    check.update(|app, _, cx| {
        assert!(app.changed(cx));
        assert!(
            app.editor
                .read(cx)
                .input
                .text()
                .contains("[ ] Check the lunar calendar")
        );
    });
    check.key("cmd-z");
    check.update(|app, _, cx| assert!(!app.changed(cx)));
    check.key("cmd-alt-t");
    click_at(&mut check, subtask);
    assert!(
        fs::read_to_string(&plan)
            .unwrap()
            .contains("- [ ] Check the lunar calendar")
    );
    click_at(&mut check, subtask);
    assert!(
        fs::read_to_string(&plan)
            .unwrap()
            .contains("- [x] Check the lunar calendar")
    );
    click_at(&mut check, progress);
    click_at(
        &mut check,
        point(card.left() + px(23.), card.top() + px(23.)),
    );
    assert!(
        fs::read_to_string(&plan)
            .unwrap()
            .contains("task-status: done")
    );
    check.update(|app, _, _| assert!(app.tasks.shown));
    check.key("end");
    let closed = reveal_lane(&mut check, Stage::Done);
    click_at(
        &mut check,
        point(closed.left() + px(23.), closed.top() + px(23.)),
    );
    assert!(
        fs::read_to_string(&plan)
            .unwrap()
            .contains("task-status: open")
    );
    check.key("home");
    let selected = check.update(|app, _, _| app.tasks.cursor.clone().unwrap());
    for key in ["a", "b"] {
        check.key(key);
        check.update(|app, _, _| {
            assert_eq!(app.tasks.cursor.as_ref(), Some(&selected));
            assert_eq!(app.explorer.task_preferences().project, "Inbox");
            assert!(app.tasks.lane_bounds(Stage::Backlog, 0).is_some());
        });
    }
    check.key("f2");
    check.update(|app, _, _| assert!(app.tasks.inline_form()));
    check.capture("tasks-board-edit.png");
    check.key("escape");
    check.key("shift-f10");
    check.update(|app, _, _| assert!(app.tasks.menu_row("Move to stage").is_some()));
    check.key("escape");
    click_at(&mut check, inbox.center());
    check.key("ctrl-cmd-t");
    for key in ["p", "a", "c", "k", "space", "b", "a", "g"] {
        check.key(key);
    }
    check.update(|app, _, _| assert!(app.tasks.editing() && !app.tasks.inline_form()));
    check.capture("tasks-global-fields.png");
    for key in ["tab", "tab", "tab", "tab", "space"] {
        check.key(key);
    }
    check.capture("tasks-project-choices.png");
    for key in ["escape", "tab", "enter"] {
        check.key(key);
    }
    check.capture("tasks-global-options.png");
    for key in [
        "space",
        "shift-tab",
        "shift-tab",
        "shift-tab",
        "alt-down",
        "right",
        "enter",
        "cmd-a",
        "backspace",
        "alt-down",
        "home",
        "enter",
    ] {
        check.key(key);
    }
    check.capture("tasks-new.png");
    check.key("alt-down");
    check.capture("tasks-date.png");
    check.key("right");
    check.key("escape");
    check.update(|app, _, _| assert!(app.tasks.editing()));
    check.key("enter");
    let created = root.join("Tasks/pack bag.md");
    assert!(fs::read_to_string(&created).unwrap().contains("type: task"));
    assert!(
        fs::read_to_string(&created)
            .unwrap()
            .contains(&format!("task-due: {}", today()))
    );
    check.update(|app, _, _| assert!(!app.tasks.editing() && app.tasks.shown));
    check.key("home");
    check.key("s");
    for key in ["s", "o", "c", "k", "s", "enter"] {
        check.key(key);
    }
    assert!(
        fs::read_to_string(&created)
            .unwrap()
            .contains("- [ ] socks")
    );
    check.update(|app, _, _| assert!(app.tasks.inline_form()));
    check.key("escape");
    check.key("home");
    check.key("p");
    let config = root.join(".todo/taskboard.json");
    let pinned = || {
        serde_json::from_slice::<serde_json::Value>(&fs::read(&config).unwrap()).unwrap()["pinnedTasks"].clone()
    };
    assert_eq!(pinned(), serde_json::json!(["Tasks/pack bag.md"]));
    check.key("p");
    assert_eq!(pinned(), serde_json::json!([]));
    let card = reveal_lane(&mut check, Stage::Backlog);
    let destination = lane_row(&mut check, Stage::Doing, 0);
    check.drag(
        point(card.left() + px(96.), card.top() + px(24.)),
        point(destination.center().x, destination.bottom() - px(18.)),
    );
    assert!(
        fs::read_to_string(&created)
            .unwrap()
            .contains("task-stage: doing")
    );
    check.key("cmd-f");
    for key in ["s", "o", "c", "k", "s", "enter", "enter"] {
        check.key(key);
    }
    check.update(|app, _, cx| {
        assert_eq!(app.file.path.as_ref(), Some(&created));
        assert!(app.editor.read(cx).input.text().contains("- [ ] socks"));
    });
    check.key("cmd-alt-t");
    check.key("escape"); // Clear the search without leaving the board.
    manage_projects(&mut check);
    check.key("enter");
    check.update(|app, _, _| assert!(app.tasks.editing()));
    for key in ["d", "o", "m", "e", "enter"] {
        check.key(key);
    }
    let projects = || {
        serde_json::from_slice::<serde_json::Value>(&fs::read(&config).unwrap()).unwrap()["projects"].clone()
    };
    assert_eq!(projects()[3]["name"], "dome");
    let settings = |check: &mut Check| {
        manage_projects(check);
        for key in ["down", "down", "down", "down", "enter"] {
            check.key(key);
        }
    };
    settings(&mut check);
    let red = check.update(|app, _, _| app.tasks.menu_row("Red").unwrap().center());
    check.click(red.x.into(), red.y.into());
    assert_eq!(projects()[3]["colorId"], "rose");
    settings(&mut check);
    check.key("enter");
    assert_eq!(projects()[3]["hidden"], true);
    settings(&mut check);
    check.key("enter");
    assert!(projects()[3].get("hidden").is_none());
    // Drop Research just after Observatory, then rename it without
    // touching the note body, pins or the selected project.
    let research = project_tab(&mut check, 1);
    let observatory = project_tab(&mut check, 2);
    check.drag(
        research.center(),
        point(observatory.right() - px(6.), observatory.center().y),
    );
    assert_eq!(projects()[1]["name"], "Observatory");
    assert_eq!(projects()[2]["name"], "Research");
    for key in ["g", "down", "down", "down", "right", "down"] {
        check.key(key);
    }
    check.capture("tasks-manage-projects.png");
    let rename = check.update(|app, _, _| app.tasks.menu_row("Rename project…").unwrap().center());
    check.click(rename.x.into(), rename.y.into());
    check.update(|app, _, _| assert!(app.tasks.editing()));
    check.capture("tasks-rename-project.png");
    for key in ["s", "u", "r", "v", "e", "y", "enter"] {
        check.key(key);
    }
    assert_eq!(projects()[2]["name"], "survey");
    let paper = fs::read_to_string(root.join("Reading/Paper.md")).unwrap();
    assert!(paper.contains(r#"task-project: "survey""#));
    assert!(paper.contains("task-title: Read the sky survey"));
    assert_eq!(pinned(), serde_json::json!([]));
    click_at(&mut check, inbox.center());
    check.key("home");
    calendar_actions(&root.with_file_name("Calendar"), output.clone());
    // Keep the compact layout comparison independent of the mutations above.
    let narrow_root = root.with_file_name("Compact");
    fixture(&narrow_root);
    let mut narrow = Check::new(output, 392., 720.);
    narrow.choose(&narrow_root);
    narrow.key("cmd-alt-t");
    let inbox = project_tab(&mut narrow, 0);
    narrow.update(|app, _, _| assert!(inbox.bottom() < app.tasks.task_sort_button().y));
    narrow.capture("tasks-narrow.png");
    narrow.key("c");
    narrow.key("t");
    narrow.capture("tasks-calendar-narrow.png");
    narrow.key("n");
    narrow.capture("tasks-calendar-create-narrow.png");
    for key in ["tab", "tab", "alt-down"] {
        narrow.key(key);
    }
    narrow.capture("tasks-date-narrow.png");
    narrow.key("escape");
    narrow.update(|app, _, _| assert!(app.tasks.editing()));
    narrow.key("escape");
    narrow.key("cmd-alt-i");
    for key in ["home", "shift-f10", "end", "up", "right"] {
        narrow.key(key);
    }
    narrow.capture("tasks-menu-narrow.png");
    narrow.update(|app, w, _| {
        let parent = app.tasks.menu_row("Move to stage").unwrap();
        let child = app.tasks.menu_row("Backlog").unwrap();
        assert!(parent.right() < w.viewport_size().width);
        assert!(child.left() >= px(8.) && child.right() < parent.left());
    });
    narrow.key("left");
    narrow.key("escape");
    println!(
        "Passed single project board, themes, sidebar Agenda, Calendar, daily notes, due pickers, forms, projects, drag, pins, search, subtask jump and Undo, nested menus, Control-click, keyboard, dismiss and narrow pane."
    );
}

// Exercise the widget without ever opening the board or a task command.
fn calendar_actions(root: &Path, output: Option<PathBuf>) {
    fixture(root);
    let mut host = Check::new(output, 1440., 810.);
    host.choose(root);
    host.row("Observing plan.md");
    host.key("cmd-alt-i");
    // Open the Calendar tab beside Outline, Checklist, Links and Properties.
    host.click(1355., 29.);
    host.update(|app, _, _| assert!(app.calendar_visible() && !app.tasks.shown));
    host.key("t");
    let due = today() + Days::new(4);
    for _ in 0..4 {
        host.key("right");
    }
    host.update(|app, _, _| assert_eq!(app.calendar_count(due), 2));
    host.click(1180., 358.);
    host.update(|app, _, _| {
        assert!(app.tasks.menu_row("Create daily note").is_some());
        assert!(app.tasks.menu_row("New task").is_some());
    });
    host.key("escape");
    host.update(|app, w, _| {
        assert!(!app.tasks.popup_open() && app.inspector.focus.is_focused(w));
    });
    assert!(!root.join(format!("{due}.md")).exists());
    host.click(1395., 358.);
    host.update(|app, _, _| assert!(app.tasks.editing() && !app.tasks.shown));
    host.key("escape");
    host.update(|app, w, _| {
        assert!(!app.tasks.editing() && !app.tasks.shown);
        assert!(app.inspector.focus.is_focused(w));
    });
    host.click(1395., 358.);
    for key in ["a", "l", "p", "h", "a", "enter"] {
        host.key(key);
    }
    let task = root.join("Tasks/alpha.md");
    assert!(
        fs::read_to_string(&task)
            .unwrap()
            .contains(&format!("task-due: {due}"))
    );
    host.update(|app, _, _| {
        assert_eq!(app.calendar_count(due), 3);
        assert!(!app.tasks.editing() && !app.tasks.shown && !app.tabs.board);
        assert_eq!(app.file.name(), "Observing plan.md");
    });
    // The task options and context menu must both work off the board.
    host.click(1408., 411.);
    host.capture("calendar-task-actions.png");
    let reschedule = host.update(|app, _, _| {
        assert!(app.tasks.menu_row("Next day").is_none());
        assert!(app.tasks.menu_row("Open task").is_none());
        app.tasks.menu_row("Reschedule").unwrap().center()
    });
    host.click(reschedule.x.into(), reschedule.y.into());
    host.update(|app, _, _| assert!(app.tasks.editing() && !app.tasks.shown));
    host.capture("calendar-task-reschedule.png");
    host.key("escape");
    host.context_click(point(px(1220.), px(411.)), false);
    let edit = host.update(|app, _, _| app.tasks.menu_row("Edit task").unwrap().center());
    host.click(edit.x.into(), edit.y.into());
    host.update(|app, _, _| assert!(app.tasks.editing() && !app.tasks.shown));
    host.key("escape");
    host.click(1362., 411.);
    assert!(
        fs::read_to_string(&task)
            .unwrap()
            .contains(&format!("task-due: {}", due + Days::new(1)))
    );
    host.key("u");
    assert!(
        fs::read_to_string(&task)
            .unwrap()
            .contains(&format!("task-due: {due}"))
    );
    host.click(1149., 411.);
    host.update(|app, _, _| {
        assert_eq!(app.calendar_count(due), 2);
        assert_eq!(app.file.name(), "Observing plan.md");
    });
    assert!(
        fs::read_to_string(&task)
            .unwrap()
            .contains("task-status: done")
    );
    host.capture("calendar-task-undo.png");
    host.key("u");
    host.update(|app, _, _| assert_eq!(app.calendar_count(due), 3));
    assert!(
        fs::read_to_string(&task)
            .unwrap()
            .contains("task-status: open")
    );
    host.click(1149., 411.);
    host.click(1220., 411.);
    host.update(|app, _, _| {
        assert_eq!(app.file.name(), "Check telescope alignment.md");
        assert!(app.calendar_visible() && !app.tasks.shown);
    });
    // The first click on an adjacent month redraws the grid. The second
    // click should open the original choice even after its cell moved.
    let position = point(px(1405.), px(307.));
    host.click(position.x.into(), position.y.into());
    let selected = host.update(|app, _, _| app.calendar_day());
    assert_ne!(selected.month(), due.month());
    host.event(PlatformInput::MouseDown(MouseDownEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    }));
    host.event(PlatformInput::MouseUp(MouseUpEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    }));
    host.update(|app, _, _| {
        assert_eq!(app.daily_date(app.editor.entity_id()), Some(selected));
        assert!(app.calendar_visible() && !app.tasks.shown);
    });
    assert!(!root.join(format!("{selected}.md")).exists());
}

fn floating_editor(root: &Path, output: Option<PathBuf>) {
    let mut check = Check::new(output.clone(), 1200., 800.);
    check.choose(root);
    check.row("Observing plan.md");
    check.update(|app, w, cx| app.configure_task_behavior(true, 7, w, cx));
    check.key("cmd-alt-t");
    check.key("home");
    check.key("enter");
    check.draw();
    check.update(|app, w, cx| assert!(app.tasks.floating() && app.editor.read(cx).has_focus(w)));
    check.capture("tasks-hover.png");
    // 768 × 680 centered at (600, 400). Move the title, then resize and
    // expand the resulting pane using the keyboard-accessible grip.
    check.drag(point(px(300.), px(79.)), point(px(340.), px(103.)));
    check.update(|app, _, _| assert_eq!(app.tasks.task_frame(), Some((256., 84., 768., 680.))));
    check.drag(point(px(1013.), px(753.)), point(px(881.), px(689.)));
    check.update(|app, _, _| assert_eq!(app.tasks.task_frame(), Some((256., 84., 636., 616.))));
    check.key("shift-right");
    check.update(|app, _, _| assert_eq!(app.tasks.task_frame(), Some((256., 84., 684., 616.))));
    check.capture("tasks-hover-resized.png");
    check.key("escape");
    check.update(|app, _, _| assert!(app.tasks.shown && !app.tasks.floating()));
    check.key("enter");
    check.draw();
    check.click(940., 81.);
    check.update(|app, _, _| assert!(!app.tasks.board_visible()));
    let mut small = Check::new(output, 386., 352.);
    small.choose(root);
    small.row("Observing plan.md");
    small.update(|app, w, cx| {
        app.explorer.shown = false;
        app.return_to_editor(w, cx);
        app.appearance(Some(true), cx);
        app.configure_task_behavior(true, 0, w, cx);
    });
    small.draw();
    small.key("cmd-alt-t");
    small.update(|app, w, _| assert!(app.tasks.shown && app.tasks.focus.is_focused(w)));
    small.key("home");
    small.update(|app, _, _| assert!(app.tasks.cursor.is_some()));
    small.key("enter");
    small.draw();
    small.update(|app, _, _| assert!(app.tasks.floating()));
    small.capture("tasks-hover-compact.png");
    small.key("cmd-w");
    small.update(|app, _, _| assert!(app.tasks.shown && !app.tasks.floating()));
}

fn sort_and_filters(root: &Path, output: Option<PathBuf>) {
    use crate::standalone::tasks::board::{Direction, Sort};
    fn choose(check: &mut Check, name: &str) {
        let p = check.update(|app, _, _| {
            app.tasks
                .menu_row(name)
                .unwrap_or_else(|| panic!("Can't find {name}"))
                .center()
        });
        check.click(p.x.into(), p.y.into());
    }
    let dir = tempfile::tempdir().unwrap();
    let store = Store::at(&dir.path().join("Preferences"));
    let order = root.join(".todo/taskboard.json");
    let before = fs::read(&order).unwrap();
    let open = |width, height| {
        let mut check = Check::new(output.clone(), width, height);
        check.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
        check.choose(root);
        check.row("Observing plan.md");
        check.key("cmd-alt-t");
        if width < 500. {
            check.update(|app, _, cx| {
                app.explorer.shown = false;
                cx.notify();
            });
            check.draw();
        }
        check
    };
    let mut check = open(1240., 720.);
    check.key("o");
    check.capture("tasks-sort-fields.png");
    choose(&mut check, "Due date");
    choose(&mut check, "Sort order 1, Earliest first");
    check.capture("tasks-sort-direction.png");
    choose(&mut check, "Latest first");
    choose(&mut check, "Add sort");
    check.update(|app, _, _| assert!(app.tasks.menu_row("Due date").is_none()));
    choose(&mut check, "Priority");
    choose(&mut check, "Move sort rule 2 up");
    choose(&mut check, "Add sort");
    choose(&mut check, "First Tag");
    let mut due = Sort::Due.rule();
    due.direction = Direction::Descending;
    check.update(|app, _, _| {
        let prefs = app.explorer.task_preferences();
        assert_eq!(
            prefs.sorting.rules(),
            &[Sort::Priority.rule(), due, Sort::Tag.rule()]
        );
        assert!(!prefs.manual());
    });
    check.capture("tasks-sort-rules.png");
    check.update(|app, _, cx| app.appearance(Some(true), cx));
    check.capture("tasks-sort-dark.png");
    check.key("escape");
    check.key("f");
    choose(&mut check, "Today + next 7 days");
    check.key("f");
    choose(&mut check, "High priority");
    check.capture("tasks-filter-chips.png");
    check.update(|app, _, _| {
        let prefs = app.explorer.task_preferences();
        assert_eq!(prefs.filters.chips().len(), 2);
    });
    check.click(405., 64. + BAR); // Remove just the priority chip.
    check.update(|app, _, _| {
        let prefs = app.explorer.task_preferences();
        assert_eq!(prefs.filters.chips().len(), 1);
        assert!(prefs.filters.priority.is_empty());
    });
    drop(check);
    let mut check = open(318., 332.);
    check.key("o");
    check.capture("tasks-sort-compact.png");
    choose(&mut check, "Add sort");
    choose(&mut check, "Title");
    check.key("down");
    check.key("enter");
    choose(&mut check, "Created");
    check.key("end");
    check.capture("tasks-sort-scroll.png");
    check.update(|app, _, _| assert!(app.tasks.menu_row("Completed tasks").is_none()));
    check.key("home");
    choose(&mut check, "Remove sort rule 1");
    check.update(|app, _, _| {
        assert_eq!(
            app.explorer.task_preferences().sorting.rules(),
            &[
                due,
                Sort::Tag.rule(),
                Sort::Title.rule(),
                Sort::Created.rule()
            ]
        );
    });
    check.key("end");
    choose(&mut check, "Clear sorts");
    check.update(|app, _, _| assert!(app.explorer.task_preferences().sorting.rules().is_empty()));
    drop(check);

    let mut check = open(1240., 720.);
    check.key("f");
    choose(&mut check, "Clear filters");
    let filter = check.update(|app, _, _| app.tasks.task_filter_button());
    click_at(&mut check, filter);
    choose(&mut check, "Add filter");
    check.capture("tasks-filter-properties.png");
    choose(&mut check, "Priority");
    choose(&mut check, "High");
    choose(&mut check, "Add filter");
    check.update(|app, _, _| assert!(app.tasks.menu_row("Priority").is_none()));
    choose(&mut check, "Tags");
    choose(&mut check, "fieldwork");
    choose(&mut check, "Add filter");
    choose(&mut check, "YAML property");
    choose(&mut check, "task-project");
    check.capture("tasks-filter-rules.png");
    choose(&mut check, "Change YAML property operator, has");
    check.update(|app, _, _| {
        let filters = app.explorer.task_preferences().filters;
        assert_eq!(filters.chips().len(), 3);
        assert!(filters.has_tag("fieldwork"));
        assert_eq!(filters.property, Some(("task-project".into(), false)));
    });
    check.update(|app, _, cx| app.appearance(Some(true), cx));
    check.capture("tasks-filter-dark.png");
    choose(&mut check, "Change filter property, Priority");
    choose(&mut check, "Due date");
    choose(&mut check, "Date range…");
    check.key("alt-down");
    check.capture("tasks-filter-range.png");
    check.key("escape");
    check.key("escape");
    check.update(|app, _, _| assert!(!app.explorer.task_preferences().filters.priority.is_empty()));
    check.key("shift-f");
    choose(&mut check, "Save filter…");
    for key in ["s", "k", "y", "enter", "shift-f"] {
        check.key(key);
    }
    check.capture("tasks-filter-saved.png");
    choose(
        &mut check,
        "Clear sky, high, fieldwork, YAML does not have task-project",
    );
    check.update(|app, _, _| assert!(!app.explorer.task_preferences().filters.active()));
    check.key("shift-f");
    choose(
        &mut check,
        "Apply sky, high, fieldwork, YAML does not have task-project",
    );
    check.update(|app, _, _| assert_eq!(app.explorer.task_preferences().filters.chips().len(), 3));
    drop(check);

    let mut check = open(318., 332.);
    check.key("shift-f");
    check.capture("tasks-filter-compact.png");
    choose(&mut check, "Add filter");
    choose(&mut check, "Due date");
    choose(&mut check, "Today");
    check.key("end");
    check.capture("tasks-filter-scrolled.png");
    choose(&mut check, "Clear filters");
    check.update(|app, _, _| assert!(!app.explorer.task_preferences().filters.active()));
    choose(&mut check, "Delete saved filter sky");
    check.update(|app, _, _| assert!(app.explorer.task_preferences().saved.is_empty()));
    assert_eq!(fs::read(&order).unwrap(), before);
}

fn hover_and_insights(output: Option<PathBuf>) {
    use crate::standalone::tasks::board::TaskPanel;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("A small project");
    fixture(&root);
    let path = Path::new("Tasks/Plan the winter observing night.md");
    let store = Store::at(&dir.path().join("state"));
    let mut check = Check::new(output.clone(), 1440., 810.);
    check.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    check.choose(&root);
    check.row("Observing plan.md");
    check.key("cmd-alt-t");
    let card = lane_row(&mut check, Stage::Backlog, 0);
    click_at(
        &mut check,
        point(card.left() + px(117.), card.bottom() - px(59.)),
    );
    check.update(|app, _, _| assert!(app.tasks.menu_row("High").is_some()));
    check.capture("tasks-quick-priority.png");
    check.key("escape");
    check.hover(
        (card.left() + px(97.)).into(),
        (card.top() + px(22.)).into(),
    );
    check.key("shift-p");
    check.update(|app, _, _| assert!(app.tasks.is_pinned(path)));
    check.key("p");
    check.update(|app, _, _| assert!(!app.tasks.is_pinned(path)));
    check.hover(
        (card.left() + px(97.)).into(),
        (card.top() + px(23.)).into(),
    );
    check.key("e");
    check.update(|app, _, _| assert!(app.tasks.editing()));
    check.key("escape");
    check.hover(
        (card.left() + px(97.)).into(),
        (card.top() + px(25.)).into(),
    );
    check.key("enter");
    check.update(|app, _, _| assert_eq!(app.file.path.as_deref(), Some(root.join(path).as_path())));
    check.key("cmd-alt-t");
    check.key("c");
    check.click(1280., 64.);
    check.update(|app, _, _| {
        assert_eq!(
            app.explorer.task_preferences().task_panel,
            TaskPanel::Agenda
        )
    });
    let task = Path::new("Tasks/Review exposure notes.md");
    check.key("home");
    check.capture("tasks-inspector-agenda-first.png");
    let row = check.update(|app, _, _| app.tasks.insight_bounds(task).unwrap());
    let title = point(row.left() + px(56.), row.top() + px(20.));
    check.hover(title.x.into(), title.y.into());
    check.capture("tasks-inspector-agenda-hover.png");
    click_at(&mut check, title);
    check.update(|app, _, _| {
        assert_eq!(app.tasks.cursor.as_deref(), Some(task));
        assert!(app.tasks.agenda_highlighted(task));
    });
    check.capture("tasks-inspector-reveal.png");
    check.click(1380., 64.);
    check.update(|app, _, _| {
        assert_eq!(
            app.explorer.task_preferences().task_panel,
            TaskPanel::Pinned
        )
    });
    check.capture("tasks-inspector-no-pins.png");
    let mut compact = Check::new(output, 386., 462.);
    compact.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    compact.choose(&root);
    compact.key("cmd-alt-t");
    compact.key("c");
    compact.key("a");
    compact.key("end");
    compact.capture("tasks-inspector-compact.png");
    compact.key("enter");
    compact.update(|app, w, _| {
        assert!(app.tasks.shown && app.tasks.focus.is_focused(w));
        assert!(app.tasks.cursor.is_some());
        assert!(!app.calendar_visible());
    });
}

fn drop_edges(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Drop targets");
    fs::create_dir_all(root.join(".todo")).unwrap();
    let config = root.join(".todo/taskboard.json");
    let sequence = r#"{"projects":[],"taskOrder":["A.md","Closed.md","B.md","C.md"]}"#;
    fs::write(&config, sequence).unwrap();
    for letter in ["A", "B", "C"] {
        fs::write(root.join(format!("{letter}.md")), "---\ntype: task\n---\n").unwrap();
    }
    fs::write(
        root.join("Closed.md"),
        "---\ntype: task\ntask-status: done\ntask-closed: 2020-01-01\n---\n",
    )
    .unwrap();
    let store = Store::at(&dir.path().join("state"));
    let mut check = Check::new(output, 1440., 810.);
    check.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    check.choose(&root);
    check.row("A.md");
    check.key("cmd-alt-t");
    let a = lane_row(&mut check, Stage::Backlog, 0);
    let b = lane_row(&mut check, Stage::Backlog, 1);
    let start = point(a.left() + px(100.), a.top() + px(23.));
    let after = point(start.x, b.bottom() - px(18.));
    check.drag(start, point(start.x, b.top() + px(6.)));
    assert_eq!(fs::read_to_string(&config).unwrap(), sequence);
    check.drag(start, after);
    let saved = fs::read(&config).unwrap();
    let settings = serde_json::from_slice::<serde_json::Value>(&saved).unwrap();
    let visible: Vec<_> = settings["taskOrder"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s.as_str())
        .filter(|s| *s != "Closed.md")
        .collect();
    assert_eq!(visible, ["B.md", "A.md", "C.md"]);
    check.key("o");
    check.key("enter");
    check.key("escape");
    check.drag(start, after);
    assert_eq!(fs::read(&config).unwrap(), saved);
}

fn layout_recovery(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Observatory");
    fixture(&root);
    let config = root.join(".todo/taskboard.json");
    let original = fs::read(&config).unwrap();
    fs::write(&config, "{").unwrap();
    let mut h = Check::new(output, 386., 566.);
    h.update(|app, _, _| app.explorer.live = false);
    h.choose(&root);
    h.key("ctrl-cmd-t");
    for key in [
        "a", "l", "i", "g", "n", "space", "m", "i", "r", "r", "o", "r",
    ] {
        h.key(key);
    }
    h.key("shift-tab");
    h.update(|app, w, _| assert_eq!(app.tasks.layout_help_focus(w), Some("Reload")));
    h.capture("tasks-layout-recovery.png");
    fs::write(&config, original).unwrap();
    h.key("enter");
    h.update(|app, w, _| {
        assert!(app.tasks.editing());
        assert_eq!(app.tasks.layout_help_focus(w), None);
    });
    h.key("escape");
    assert!(!root.join("Tasks/align mirror.md").exists());
}

fn inline_project_recovery(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("Observing plan.md");
    let initial =
        "---\ntype: task\ntask-project: Observatory\ntask-title: Check optics\ntags: [sky]\n---\n";
    fs::write(&path, initial).unwrap();
    let mut h = Check::new(output, 390., 688.);
    h.update(|app, _, _| app.explorer.live = false);
    h.choose(&root);
    for key in "cmd-alt-t home e space k i t shift-tab".split_whitespace() {
        h.key(key);
    }
    h.capture("tasks-inline-project-save.png");
    fs::remove_file(&path).unwrap();
    h.update(|app, w, cx| app.refresh_tasks(w, cx));
    h.draw();
    h.update(|app, _, _| assert!(app.tasks.inline_form() && app.tasks.inline_recovery()));
    h.key("tab");
    h.capture("tasks-inline-project-recovery.png");
    h.key("enter");
    h.update(|app, _, cx| {
        assert!(app.tasks.inline_recovery());
        let copied = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(copied.contains("Check optics kit"), "{copied}");
    });
    h.key("escape");
    assert!(!path.exists());
}

// Click through two real column buttons and return to the first draft. This
// catches a full-window overlay even when the editor itself looks inline.
fn inline_column_creation(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Observatory");
    fixture(&root);
    let mut h = Check::new(output.clone(), 1500., 860.);
    h.choose(&root);
    h.row("Observing plan.md");
    h.key("ctrl-cmd-t");
    h.update(|app, _, _| assert!(!app.tasks.shown && app.tasks.editing()));
    h.capture("tasks-inline-global.png");
    h.key("escape");
    h.key("cmd-alt-t");
    h.capture("tasks-inline-start.png");
    let add = |h: &mut Check, stage| {
        let row = lane_row(h, stage, 0);
        let plus = point(row.right() - px(9.), row.top() - px(22.));
        h.hover(plus.x.into(), plus.y.into());
        click_at(h, plus);
        h.update(|app, _, _| assert!(app.tasks.inline_form(), "{stage:?} at {plus:?}"));
    };
    add(&mut h, Stage::Doing);
    for key in "t e s t space o p t i c s tab s k y tab".split_whitespace() {
        h.key(key);
    }
    h.capture("tasks-inline-create.png");
    h.key("alt-down");
    h.capture("tasks-inline-calendar.png");
    h.key("escape");
    add(&mut h, Stage::Backlog);
    for key in "s k e t c h".split_whitespace() {
        h.key(key);
    }
    let backlog = lane_row(&mut h, Stage::Backlog, 0);
    let toggle = point(backlog.left() + px(8.), backlog.top() - px(22.));
    click_at(&mut h, toggle);
    h.update(|app, w, _| assert!(!app.tasks.editing() && app.tasks.focus.is_focused(w)));
    h.capture("tasks-inline-folded.png");
    click_at(&mut h, toggle);
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    h.capture("tasks-inline-unfolded.png");
    // A real click on a different card must reach its actions even
    // while the Backlog editor has focus. It must not submit that draft.
    // The creation draft stays above the saved cards in Doing.
    let card = lane_row(&mut h, Stage::Doing, 1);
    let at = point(card.right() - px(25.), card.top() + px(25.));
    h.hover(at.x.into(), at.y.into());
    click_at(&mut h, at);
    let edit = h.update(|app, _, _| app.tasks.menu_row("Edit task").unwrap().center());
    click_at(&mut h, edit);
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    h.capture("tasks-inline-edit.png");
    h.key("tab");
    h.key("alt-down");
    h.capture("tasks-inline-tags.png");
    h.key("escape");
    h.key("escape");
    h.update(|app, _, _| assert!(!app.tasks.editing()));
    h.key("shift-n");
    h.update(|app, _, _| {
        assert!(
            app.tasks
                .menu_row("test optics, New task, Inbox, Doing")
                .is_some()
        );
        assert!(
            app.tasks
                .menu_row("sketch, New task, Inbox, Backlog")
                .is_some()
        );
    });
    h.capture("tasks-inline-draft-menu.png");
    h.key("escape");
    // Return to the note without closing the board tab.
    h.key("cmd-alt-t");
    h.update(|app, _, _| assert!(!app.tasks.shown && app.tabs.board));
    h.key("cmd-alt-t");
    let preview = lane_row(&mut h, Stage::Doing, 0);
    click_at(&mut h, preview.center());
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    h.capture("tasks-inline-resumed.png");
    let file = root.join("Tasks/test optics.md");
    assert!(!file.exists() && !root.join("Tasks/sketch.md").exists());
    h.key("enter");
    let note = fs::read_to_string(&file).unwrap();
    assert!(
        note.contains("task-stage: doing") && note.contains(r#"tags: ["sky"]"#),
        "{note}"
    );
    h.update(|app, _, _| {
        assert_eq!(
            app.tasks.cursor.as_deref(),
            Some(Path::new("Tasks/test optics.md"))
        )
    });
    h.capture("tasks-inline-saved.png");
    add(&mut h, Stage::Backlog);
    h.key("escape");
    assert!(!root.join("Tasks/sketch.md").exists());
    h.key("home");
    h.key("s");
    for key in "c h e c k space t h e space s k y".split_whitespace() {
        h.key(key);
    }
    h.capture("tasks-inline-subtask.png");
    h.key("escape");
    h.update(|app, _, _| assert!(!app.tasks.editing()));
    // Explicitly closing the board discards its in-memory column drafts.
    h.key("n");
    h.key("x");
    // Opening the filter menu parks the active draft.
    let filter = h.update(|app, _, _| app.tasks.task_filter_button());
    click_at(&mut h, filter);
    h.key("escape");
    h.key("cmd-alt-t");
    h.update(|app, _, _| assert!(!app.tasks.shown && app.tabs.board && !app.tasks.editing()));
    for key in ["cmd-alt-t", "cmd-w", "cmd-shift-t", "n", "enter"] {
        h.key(key);
    }
    h.update(|app, _, _| assert!(app.tasks.inline_form()));
    assert!(!root.join("Tasks/x.md").exists());
    h.key("escape");

    let mut compact = Check::new(output, 390., 688.);
    compact.choose(&root);
    compact.key("cmd-alt-t");
    compact.key("n");
    compact.update(|app, _, _| assert!(app.tasks.inline_form()));
    for key in "t e s t space l e n s tab tab tab right".split_whitespace() {
        compact.key(key);
    }
    compact.capture("tasks-inline-compact.png");
    compact.key("escape");
    compact.key("home");
    compact.key("s");
    compact.update(|app, _, _| assert!(app.tasks.inline_form()));
    compact.capture("tasks-subtask-compact.png");
    compact.key("escape");
    compact.update(|app, _, cx| app.appearance(Some(true), cx));
    compact.key("home");
    compact.key("f2");
    compact.capture("tasks-inline-dark.png");
    compact.key("escape");
    assert!(!root.join("Tasks/test lens.md").exists());
    println!(
        "Passed per-column creation, switching drafts, inherited stage, top insertion and compact card editors."
    );
}
