use super::*;
use crate::standalone::tasks::note::Stage;
use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};

const TASK: &str = "---\ntype: task\n---\n";

fn click_row(host: &mut Host, row: usize) {
    let position = host.update(|app, _, _| app.tasks.stacked_bounds(row).unwrap().center());
    for event in [
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
    ] {
        AnyWindowHandle::from(host.window)
            .update(&mut host.cx, |_, w, cx| {
                w.dispatch_event(event, cx);
            })
            .unwrap();
        host.draw();
    }
}

#[test]
fn restores_and_reveals_the_selected_file_after_its_row_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    for i in 0..60 {
        put(&root, &format!("Tasks/Item {i:02}.md"), TASK);
    }
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-alt-t");
    h.keys("end");
    h.quit();
    drop(h);
    put(&root, "Tasks/First.md", TASK);
    put(&root, "Tasks/Last.md", TASK);
    let mut h = Host::restart(&root, &store);
    h.update(|app, w, _| {
        assert!(app.tasks.shown && app.tasks.focus.is_focused(w));
        let bounds = app
            .tasks
            .stacked_bounds(61)
            .expect("selected card rendered");
        assert!(bounds.center().y > px(0.) && bounds.center().y < w.viewport_size().height);
    });
    h.keys("enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("Tasks/Item 59.md")));
    assert!(!root.join(".todo").exists());
}

#[test]
fn mouse_open_and_rename_follow_the_task_and_removal_clears_the_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    let first = put(&root, "A.md", TASK);
    put(&root, "B.md", TASK);
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-alt-t");
    h.keys("home");
    click_row(&mut h, 2);
    assert_eq!(h.current().as_deref(), Some(Path::new("B.md")));
    h.keys("f2");
    h.keys("n e w enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("new.md")));
    h.quit();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-alt-t");
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("new.md"))));
    h.quit();
    drop(h);
    fs::remove_file(root.join("new.md")).unwrap();
    let mut h = Host::restart(&root, &store);
    h.keys("space enter");
    h.update(|app, _, _| assert!(app.tasks.shown && app.tasks.cursor.is_none()));
    assert_eq!(fs::read_to_string(first).unwrap(), TASK);
}

#[test]
fn collapsing_a_column_disarms_its_hidden_card_and_persists_per_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let other = dir.path().join("other");
    let store = Store::at(&dir.path().join("prefs"));
    let path = put(&root, "A.md", TASK);
    put(&root, "B.md", "---\ntype: task\ntask-stage: doing\n---\n");
    put(&other, "A.md", TASK);
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-alt-t");
    h.keys("home");
    click_row(&mut h, 0);
    h.keys("space enter");
    h.update(|app, _, _| {
        assert!(app.tasks.shown && app.tasks.cursor.is_none());
        assert!(
            app.explorer
                .task_preferences()
                .collapsed
                .contains(&Stage::Backlog)
        );
    });
    assert_eq!(fs::read_to_string(&path).unwrap(), TASK);
    h.quit();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.keys("home enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("B.md")));
    h.switch_to(Some(&other));
    h.keys("cmd-alt-t");
    h.keys("home enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("A.md")));
    assert!(!root.join(".todo").exists());
}

#[test]
fn submitted_search_survives_restart_and_escape_clears_it_before_leaving() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    put(&root, "A.md", TASK);
    put(&root, "Moon.md", TASK);
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-alt-t");
    h.keys("cmd-f");
    h.keys("m o o n enter");
    h.quit();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| {
        assert_eq!(app.explorer.task_preferences().filters.search, "moon");
        assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Moon.md")));
    });
    h.keys("escape");
    h.update(|app, _, _| {
        assert!(app.tasks.shown);
        assert!(app.explorer.task_preferences().filters.search.is_empty());
    });
    h.keys("home enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("A.md")));
    assert!(!root.join(".todo").exists());
}
