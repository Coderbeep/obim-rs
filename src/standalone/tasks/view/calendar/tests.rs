//! Virtual windows, temporary notes and an isolated preference store only.
use super::{Date, TaskAction};
use crate::standalone::{
    AppView, Document,
    explorer::{Folder, Store},
    menus,
    tabs::Placement,
    tasks::{
        edit::Field,
        note::{Change, Status},
    },
};
use gpui::{
    AnyWindowHandle, Context, TestAppContext, TestDispatcher, Window, WindowHandle, px, size,
};
use obim_native_editor::Edit;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const TASK: &str = "---\ntype: task\ntask-status: open\ntask-title: Optics\ntask-stage: doing\ntask-project: Lab\ntask-due: 2024-02-28\n# keep\ncustom: [3, 5]\n---\nBody\n";

fn day() -> Date {
    "2024-02-28".parse().unwrap()
}

struct Host {
    cx: TestAppContext,
    window: WindowHandle<AppView>,
    root: PathBuf,
    _temp: tempfile::TempDir,
}

impl Host {
    fn new(width: f32, initial: &str) -> Self {
        Self::with_setup(width, initial, |_| {})
    }

    fn with_setup(width: f32, initial: &str, setup: impl FnOnce(&Path)) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("notes");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("Task.md"), TASK).unwrap();
        fs::write(root.join("Other.md"), "Other note").unwrap();
        setup(&root);
        let mut cx = TestAppContext::build_with_text_system(
            TestDispatcher::new(73),
            None,
            Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        cx.update(menus::install);
        let window = cx.open_window(size(px(width), px(730.)), |w, cx| {
            AppView::new(Document::blank(), w, cx)
        });
        let store = Store::at(&temp.path().join("prefs"));
        let mut host = Self {
            cx,
            window,
            root: root.clone(),
            _temp: temp,
        };
        host.update(|app, w, cx| {
            // Keep the test host's filesystem watcher disabled.
            app.explorer.store = store;
            app.choose_folder(root, w, cx);
        });
        host.draw();
        host.draw();
        host.update(|app, w, cx| app.request_note(Arc::from(Path::new(initial)), true, w, cx));
        host.draw();
        host.select(day());
        host.update(|app, _, _| {
            assert_eq!(app.file.name(), initial);
            assert!(app.calendar_visible() && !app.tasks.shown);
            assert_eq!(app.calendar_count(day()), 1);
        });
        host
    }

    fn update<R>(
        &mut self,
        f: impl FnOnce(&mut AppView, &mut Window, &mut Context<AppView>) -> R,
    ) -> R {
        self.window.update(&mut self.cx, f).unwrap()
    }

    fn draw(&mut self) {
        self.cx.run_until_parked();
        AnyWindowHandle::from(self.window)
            .update(&mut self.cx, |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        self.cx.run_until_parked();
    }

    fn select(&mut self, date: Date) {
        self.update(|app, w, cx| app.select_calendar_day(date, w, cx));
        self.draw();
        self.draw();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(self.window.into(), keys);
        self.draw();
    }

    fn answer(&mut self, button: &str) {
        assert!(self.cx.has_pending_prompt());
        self.cx.simulate_prompt_answer(button);
        self.draw();
    }

    fn action(&mut self, action: TaskAction) {
        self.update(|app, w, cx| {
            let task = app.tasks.tasks_due_on(app.calendar_day())[0].clone();
            app.calendar_task_action(task, action, w, cx);
        });
        self.draw();
    }

    fn saved(&self) -> String {
        fs::read_to_string(self.root.join("Task.md")).unwrap()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.cx.quit();
    }
}

#[test]
fn guarded_undo_is_short_lived_does_not_chain_and_rejects_later_edits() {
    let mut host = Host::new(1280., "Other.md");
    host.action(TaskAction::NextDay);
    assert_eq!(host.saved(), TASK.replace("2024-02-28", "2024-02-29"));
    host.update(|app, w, _| {
        assert_eq!(app.tasks.undo.len(), 1);
        assert!(app.inspector.focus.is_focused(w));
    });
    host.keys("u");
    assert_eq!(host.saved(), TASK);
    host.update(|app, _, _| assert!(app.tasks.undo.is_empty()));
    host.action(TaskAction::Complete);
    let saved = host.saved();
    assert!(saved.contains("task-status: done"));
    let later = format!("{saved}Edited elsewhere\n");
    fs::write(host.root.join("Task.md"), &later).unwrap();
    host.keys("u");
    assert_eq!(host.saved(), later);
    host.update(|app, _, _| {
        assert!(app.tasks.undo.is_empty() && app.tasks.error.is_some());
        assert!(!app.tasks.shown);
        assert_eq!(app.file.name(), "Other.md");
    });

    let mut other = Host::new(1280., "Other.md");
    other.update(|app, w, cx| {
        let task = app.tasks.tasks_due_on(day())[0].clone();
        app.change_task(task, Change::Status(Status::Cancelled), w, cx);
    });
    other.draw();
    assert!(other.saved().contains("task-status: cancelled"));
    other.cx.dispatcher.advance_clock(Duration::from_secs(8));
    other.draw();
    other.update(|app, w, cx| {
        assert!(app.tasks.undo.is_empty());
        assert!(!app.undo_task_action(None, w, cx));
    });
}

#[test]
fn calendar_edits_dirty_tasks_without_saving_unrelated_text() {
    let mut host = Host::new(1180., "Task.md");
    host.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let before = e.input.session.snapshot();
            let at = before.len_bytes();
            e.apply_host_edit(before.revision, Edit::new(at..at, "Draft"), cx)
                .unwrap();
        });
    });
    host.draw();
    host.action(TaskAction::NextDay);
    host.update(|app, _, cx| {
        assert!(
            app.editor
                .read(cx)
                .input
                .text()
                .contains("task-due: 2024-02-29")
        );
        assert_eq!(app.tasks.undo.len(), 1);
    });
    host.keys("u");
    host.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).input.text(), format!("{TASK}Draft"));
        assert!(app.changed(cx) && app.tasks.undo.is_empty());
    });
    assert_eq!(host.saved(), TASK);
}

#[test]
fn compact_day_menu_opens_an_existing_note_and_shortcut_keeps_empty_days_virtual() {
    let mut host = Host::with_setup(420., "Other.md", |root| {
        fs::write(root.join("2024-02-28.md"), "Daily entry").unwrap();
    });
    host.keys("space");
    host.update(|app, _, _| {
        assert!(app.tasks.menu_row("Open daily note").is_some());
        assert!(app.tasks.menu_row("Create daily note").is_none());
    });
    host.keys("home enter");
    host.update(|app, _, cx| {
        assert_eq!(app.file.name(), "2024-02-28.md");
        assert_eq!(app.editor.read(cx).input.text(), "Daily entry");
    });
    let tomorrow = day().succ_opt().unwrap();
    host.select(tomorrow);
    host.keys("alt-enter");
    host.update(|app, _, _| {
        assert_eq!(app.daily_date(app.editor.entity_id()), Some(tomorrow));
        assert!(app.file.empty_day.is_some());
    });
    assert!(!host.root.join("2024-02-29.md").exists());
}

#[test]
fn compact_open_waits_for_the_read_before_dismissing_the_calendar() {
    let mut host = Host::new(420., "Other.md");
    host.action(TaskAction::Open);
    host.update(|app, w, cx| {
        assert_eq!(app.file.name(), "Task.md");
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.tabs.order().count(), 2);
        assert!(!app.tasks.floating() && !app.tasks.shown && !app.calendar_visible());
    });
}

#[test]
fn compact_edit_can_pick_unused_projects_and_toggle_workspace_tags_before_saving() {
    let source = TASK.replace("# keep", "tags: ['A, B']\n# keep");
    let mut host = Host::with_setup(420., "Other.md", |root| {
        fs::write(root.join("Task.md"), &source).unwrap();
        fs::create_dir(root.join(".todo")).unwrap();
        fs::write(
            root.join(".todo/taskboard.json"),
            r#"{"projects":[{"name":"Sky","colorId":"amber"}],"taskOrder":[]}"#,
        )
        .unwrap();
        fs::write(
            root.join("Other.md"),
            "---\ntags: [Scope, scope]\n---\nOther note",
        )
        .unwrap();
    });
    host.action(TaskAction::Edit);
    host.keys("tab tab tab tab alt-down");
    host.update(|app, _, _| {
        let picker = app.tasks.form.as_ref().unwrap().choices.as_ref().unwrap();
        assert_eq!(picker.len(), 2);
        assert!(picker.row(picker.cursor).unwrap().selected);
        assert_eq!(picker.row(0).unwrap().color, Some(0xf1a43c));
    });
    host.keys("down enter");
    host.update(|app, w, cx| {
        let form = app.tasks.form.as_ref().unwrap();
        assert!(form.choices.is_none());
        let project = form.items[1].1.read(cx);
        assert!(project.has_focus(w));
        assert_eq!(project.input.text(), "Sky");
    });
    host.keys("cmd-z");
    host.update(|app, _, cx| {
        assert_eq!(
            app.tasks.form.as_ref().unwrap().items[1]
                .1
                .read(cx)
                .input
                .text(),
            "Lab"
        );
    });
    host.keys("cmd-shift-z shift-tab shift-tab shift-tab alt-down");
    host.update(|app, _, _| {
        let picker = app.tasks.form.as_ref().unwrap().choices.as_ref().unwrap();
        assert_eq!(picker.len(), 2);
        assert_eq!(picker.row(0).unwrap().name, "A, B");
        assert_eq!(picker.row(1).unwrap().name, "Scope");
    });
    host.keys("down enter enter enter");
    host.keys("d e e p space s k y");
    host.keys("enter");
    host.update(|app, w, cx| {
        let form = app.tasks.form.as_ref().unwrap();
        let picker = form.choices.as_ref().unwrap();
        assert!(picker.search.field.read(cx).has_focus(w));
        assert_eq!(picker.len(), 3);
        assert_eq!(
            form.items[3].1.read(cx).input.text(),
            r"A\, B, Scope, deep sky"
        );
    });
    host.keys("escape");
    assert_eq!(host.saved(), source);
    host.keys("cmd-enter");
    let updated = host.saved();
    let task = crate::standalone::tasks::note::parse(
        Path::new("Task.md").into(),
        &updated,
        std::time::SystemTime::now(),
    )
    .unwrap();
    assert_eq!(task.fields.project, "Sky");
    assert_eq!(task.fields.tags, ["A, B", "Scope", "deep sky"]);
    assert!(
        updated.ends_with("# keep\ncustom: [3, 5]\n---\nBody\n"),
        "{updated}"
    );
}

#[test]
fn date_typing_keeps_the_caret_and_validation_in_sync_with_the_draft() {
    let mut host = Host::new(420., "Other.md");
    host.action(TaskAction::Edit);
    host.keys("x");
    host.update(|app, _, cx| {
        let form = app.tasks.form.as_ref().unwrap();
        assert_eq!(form.items[0].1.read(cx).input.text(), "Opticsx");
    });
    host.keys("cmd-a backspace");
    host.update(|app, _, cx| {
        let form = app.tasks.form.as_ref().unwrap();
        assert!(form.validation(cx, false).is_none());
        assert!(form.validation(cx, true).is_some());
    });
    host.keys("enter");
    host.update(|app, _, _| assert_eq!(app.tasks.error.as_deref(), Some("Enter a task name.")));
    host.keys("s k y tab tab cmd-a 1 4");
    host.update(|app, _, cx| {
        let form = app.tasks.form.as_ref().unwrap();
        assert_eq!(form.items[2].1.read(cx).input.text(), "14-");
        assert!(form.validation(cx, false).is_some() && app.tasks.error.is_none());
    });
    host.keys("0 9 2 0 2 6");
    host.update(|app, _, cx| {
        let form = app.tasks.form.as_ref().unwrap();
        assert!(form.validation(cx, false).is_none());
        form.items[2].1.update(cx, |field, _| {
            assert_eq!(field.input.text(), "14-09-2026");
            field.input.select(3, false).unwrap();
            field.input.select(5, true).unwrap();
        });
    });
    host.keys("1 0");
    host.update(|app, _, cx| {
        let field = app.tasks.form.as_ref().unwrap().items[2].1.read(cx);
        assert_eq!(field.input.text(), "14-10-2026");
        assert_eq!(field.input.range(), 6..6);
    });
    host.keys("cmd-z cmd-shift-z");
    host.update(|app, _, cx| {
        let field = app.tasks.form.as_ref().unwrap().items[2].1.read(cx);
        assert_eq!(field.input.range(), 6..6);
    });
    host.keys("cmd-right backspace backspace");
    host.update(|app, _, cx| {
        let field = app.tasks.form.as_ref().unwrap().items[2].1.read(cx);
        assert_eq!(field.input.text(), "14-10-20");
    });
    assert_eq!(host.saved(), TASK);
    host.keys("2 7 enter");
    assert!(host.saved().contains("task-due: 2027-10-14"));
}

#[test]
fn compact_rescheduling_preserves_invalid_text_supports_the_keyboard_and_clears_dates() {
    let mut host = Host::new(420., "Other.md");
    host.keys("space down down right right down enter");
    host.update(|app, _, _| assert!(app.tasks.form.as_ref().unwrap().kind() == Field::Due));
    host.keys("cmd-a 3 1 - 0 2 - 2 0 2 4 enter");
    host.update(|app, _, cx| {
        assert!(app.tasks.error.is_some());
        let form = app.tasks.form.as_ref().unwrap();
        assert_eq!(form.items[0].1.read(cx).input.text(), "31-02-2024");
    });
    assert_eq!(host.saved(), TASK);
    host.keys("escape");
    host.answer("Keep editing");
    host.keys("cmd-a 2 8 0 2 2 0 2 4 tab right enter");
    host.update(|app, _, cx| {
        let form = app.tasks.form.as_ref().unwrap();
        assert_eq!(form.selected_date(cx), day().succ_opt());
    });
    assert_eq!(host.saved(), TASK);
    host.keys("enter");
    assert_eq!(host.saved(), TASK.replace("2024-02-28", "2024-02-29"));
    host.select(day().succ_opt().unwrap());
    host.action(TaskAction::Reschedule);
    host.keys("cmd-a backspace enter");
    assert_eq!(host.saved(), TASK.replace("task-due: 2024-02-28\n", ""));
    host.update(|app, _, _| {
        assert!(!app.tasks.shown && !app.tasks.editing());
        assert_eq!(app.tasks.undo.len(), 1);
        assert_eq!(app.file.name(), "Other.md");
    });
    host.keys("u");
    assert_eq!(host.saved(), TASK.replace("2024-02-28", "2024-02-29"));
    host.update(|app, _, _| {
        assert!(app.tasks.undo.is_empty());
        assert_eq!(app.calendar_count(day().succ_opt().unwrap()), 1);
    });
}

#[test]
fn calendar_forms_keep_authored_drafts_and_never_publish_them_into_another_folder() {
    let mut host = Host::new(1240., "Other.md");
    host.action(TaskAction::Edit);
    host.keys("escape");
    assert!(!host.cx.has_pending_prompt());
    host.action(TaskAction::Edit);
    host.keys("cmd-a x escape");
    host.answer("Discard changes");
    assert_eq!(host.saved(), TASK);
    host.action(TaskAction::Edit);
    host.keys("cmd-a y");
    let other = tempfile::tempdir().unwrap();
    let path = other.path().join("Task.md");
    fs::write(&path, TASK).unwrap();
    host.update(|app, w, cx| {
        app.explorer.folder = Some(Arc::new(Folder::open(other.path()).unwrap()));
        app.tasks_for_folder(false, w, cx);
        app.submit_task(w, cx);
        assert!(app.tasks.form.as_ref().unwrap().stale(app));
        app.copy_task_draft(cx);
        let copied = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(copied.contains("task-title: \"y\""), "{copied}");
    });
    host.draw();
    assert_eq!(host.saved(), TASK);
    assert_eq!(fs::read_to_string(path).unwrap(), TASK);
}

#[test]
fn floating_the_current_task_keeps_one_original_tab_and_its_draft() {
    let mut host = Host::new(1180., "Task.md");
    let origin = host.update(|app, w, cx| {
        app.configure_task_behavior(true, 7, w, cx);
        app.editor.update(cx, |e, cx| {
            let before = e.input.session.snapshot();
            let at = before.len_bytes();
            e.apply_host_edit(before.revision, Edit::new(at..at, "Draft"), cx)
                .unwrap();
        });
        app.editor.entity_id()
    });
    host.draw();
    for in_tab in [false, true] {
        host.action(TaskAction::Open);
        host.update(|app, w, cx| {
            let owner = app.editor.entity_id();
            assert!(app.tasks.floating() && app.tasks.temporary_view(owner));
            assert_ne!(owner, origin);
            assert_eq!(app.pane_content(0), origin);
            assert_eq!(app.tab_file(origin).id, app.file.id);
            assert_eq!(app.editor.read(cx).input.text(), format!("{TASK}Draft"));
            app.finish_task_window(in_tab, w, cx);
        });
        host.draw();
        host.update(|app, _, cx| {
            assert_eq!(app.editor.entity_id(), origin);
            assert_eq!(app.tabs.order().count(), 1);
            assert!(!app.tasks.floating() && app.changed(cx));
            assert_eq!(app.editor.read(cx).input.text(), format!("{TASK}Draft"));
        });
        assert_eq!(host.saved(), TASK);
    }
}

#[test]
fn floating_calendar_tasks_respect_split_panes_and_survive_a_lost_background_tab() {
    let mut host = Host::new(1640., "Other.md");
    let (origin, peer) = host.update(|app, w, cx| {
        let origin = app.editor.entity_id();
        let note = app
            .explorer
            .folder
            .as_ref()
            .unwrap()
            .read_note(Path::new("Task.md"))
            .unwrap();
        app.add_tab(note, true, w, cx);
        let peer = app.editor.entity_id();
        app.place_tab(peer, Placement::Split(1), w, cx);
        app.select_tab(origin, false, w, cx);
        app.configure_task_behavior(true, 7, w, cx);
        (origin, peer)
    });
    host.select(day());
    host.action(TaskAction::Open);
    host.update(|app, w, cx| {
        let owner = app.editor.entity_id();
        assert!(app.tasks.floating() && !app.tasks.board_visible());
        assert!(app.tasks.temporary_view(owner));
        assert_eq!(app.pane_content(0), origin);
        assert_eq!(app.pane_content(1), peer);
        assert_eq!(app.tab_file(peer).id, app.file.id);
        app.finish_task_window(false, w, cx);
    });
    host.draw();
    host.update(|app, w, _| {
        assert_eq!(app.editor.entity_id(), origin);
        assert_eq!(app.pane_content(1), peer);
        assert_eq!(app.tabs.order().count(), 2);
        assert!(!app.tasks.shown && !app.tasks.floating());
        assert!(app.inspector.focus.is_focused(w));
    });
    host.action(TaskAction::Open);
    host.update(|app, _, cx| {
        assert!(app.tasks.floating());
        app.tabs.forget(origin);
        cx.notify();
    });
    host.draw();
    host.update(|app, _, _| {
        assert!(!app.tasks.floating() && !app.tasks.board_visible());
        assert_eq!(app.pane_content(0), app.editor.entity_id());
        assert_eq!(app.pane_content(1), peer);
        assert_eq!(app.file.name(), "Task.md");
        assert_eq!(app.tabs.order().count(), 2);
    });
}
