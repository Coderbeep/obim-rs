//! Exercise the right dock in the same window and device store as Files.
use super::*;
use crate::standalone::explorer::Store;

fn resize(host: &mut Host, width: f32) {
    host.cx
        .simulate_window_resize(host.window.into(), size(px(width), px(630.)));
    host.draw();
}

fn restore(host: &mut Host, store: Store) {
    host.update(|app, _, cx| {
        app.inspector.settings = store.inspector();
        app.explorer.configure(store.clone(), &store.layout());
        cx.notify();
    });
    host.draw();
}

#[test]
fn narrow_windows_only_suspend_the_saved_inspector_and_move_focus_back() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::at(dir.path());
    let mut host = Host::new();
    restore(&mut host, store.clone());
    host.keys("ctrl-cmd-i right alt-left");
    let prefs = store.inspector();
    host.update(|app, w, _| {
        assert_eq!(app.inspector.width(), Some(340.));
        assert!(app.inspector.focus.is_focused(w));
        assert_eq!(prefs, app.inspector.settings);
    });
    resize(&mut host, 959.);
    host.update(|app, w, cx| {
        assert!(!app.inspector.visible);
        assert!(app.editor.read(cx).has_focus(w));
    });
    assert_eq!(store.inspector(), prefs);
    resize(&mut host, 960.);
    host.update(|app, _, _| assert_eq!(app.inspector.width(), Some(340.)));
    resize(&mut host, 730.);
    host.keys("cmd-alt-i");
    for width in [720., 430., 330., 740.] {
        resize(&mut host, width);
        host.update(|app, _, _| assert!(app.inspector.visible));
    }
    host.keys("cmd-alt-i");
    resize(&mut host, 1180.);
    host.update(|app, _, _| assert!(!app.inspector.visible));
    assert_ne!(store.inspector(), prefs);
    host.keys("cmd-alt-i");
    assert_eq!(store.inspector(), prefs);
    drop(host);
    let mut next = Host::new();
    restore(&mut next, store);
    next.update(|app, _, _| {
        assert_eq!(app.inspector.settings, prefs);
        assert_eq!(app.inspector.width(), Some(340.));
    });
    assert!(!dir.path().join("layout.json").exists());
    let saved = fs::read_to_string(dir.path().join("inspector.json")).unwrap();
    assert!(saved.contains("checklist"));
    assert!(!saved.contains("folder"));
}

#[test]
fn inspector_does_not_follow_untrusted_or_invalid_preferences() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let path = dir.join("inspector.json");
    let store = Store::at(dir);
    fs::write(&path, "broken").unwrap();
    assert_eq!(store.inspector(), Default::default());
    fs::write(&path, r#"{"shown":true,"width":50000,"tab":"links"}"#).unwrap();
    let mut host = Host::new();
    restore(&mut host, store.clone());
    host.update(|app, _, _| assert_eq!(app.inspector.width(), Some(520.)));
    fs::rename(&path, dir.join("other")).unwrap();
    symlink("other", &path).unwrap();
    assert_eq!(store.inspector(), Default::default());
    host.keys("cmd-alt-i");
    assert!(!path.is_symlink());
    assert!(
        fs::read_to_string(dir.join("other"))
            .unwrap()
            .contains("50000")
    );
}

#[test]
fn board_calendar_preserves_a_dirty_editor_and_its_selection() {
    let dir = tempfile::tempdir().unwrap();
    let draft = put(dir.path(), "Draft.md", "# Night\n\n- [ ] Align mirror\n");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("Draft.md");
    host.keys("cmd-alt-i cmd-end x");
    let text = host.text();
    assert!(text.contains('x'));
    let original = host.update(|app, _, cx| {
        assert!(app.inspector.visible && app.changed(cx));
        app.editor.read(cx).input.session.selections().clone()
    });
    host.keys("cmd-alt-t");
    host.keys("cmd-alt-i ctrl-cmd-i");
    host.update(|app, w, _| {
        assert!(app.tasks.shown && app.inspector.focus.is_focused(w));
        assert!(app.calendar_visible());
        assert!(app.explorer.shown);
    });
    host.keys("cmd-alt-t");
    host.update(|app, w, cx| {
        assert!(app.inspector.visible && app.changed(cx));
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(&original, editor.input.session.selections());
    });
    assert_eq!(host.text(), text);
    host.keys("cmd-z");
    assert_eq!(host.text(), fs::read_to_string(draft).unwrap());
}

#[test]
fn quick_open_can_return_to_the_inspector_without_losing_the_draft() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    put(dir, "Note.md", "# A\n\n- [ ] Read\n");
    let mut host = Host::new();
    host.choose(dir);
    host.open("Note.md");
    host.keys("x ctrl-cmd-i cmd-p");
    let draft = host.text();
    host.keys("n o t e cmd-alt-i");
    host.update(|app, w, cx| {
        assert!(app.inspector.visible);
        assert!(app.explorer.name_field().unwrap().read(cx).has_focus(w));
    });
    host.keys("escape");
    host.update(|app, w, _| assert!(app.inspector.focus.is_focused(w)));
    host.keys("cmd-b cmd-shift-k");
    assert_eq!(host.text(), draft);
    host.keys("escape");
    host.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
}

#[test]
fn jumps_only_dismiss_an_inspector_that_overlays_the_note() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Draft.md", "# First\n\n## Second\n");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("Draft.md");
    resize(&mut host, 920.);
    host.keys("ctrl-cmd-i end enter");
    host.update(|app, w, cx| {
        assert!(!app.inspector_overlays_note(w));
        assert!(app.inspector.visible && app.editor.read(cx).has_focus(w));
        assert_eq!(app.editor.read(cx).input.range().start, 9);
    });
    resize(&mut host, 430.);
    host.update(|app, w, _| assert!(app.inspector_overlays_note(w)));
    host.keys("ctrl-cmd-i home enter");
    host.update(|app, w, cx| {
        assert!(!app.inspector.visible && app.editor.read(cx).has_focus(w));
        assert_eq!(app.editor.read(cx).input.range().start, 0);
    });
    resize(&mut host, 1200.);
    host.update(|app, _, _| assert!(app.inspector.visible));
}

#[test]
fn split_widget_keyboard_moves_survive_restore_and_rejoin_the_previous_group() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::at(dir.path());
    let mut host = Host::new();
    restore(&mut host, store.clone());
    host.keys("ctrl-cmd-i right ctrl-shift-down");
    let prefs = store.inspector();
    let layout = serde_json::to_value(&prefs).unwrap();
    assert_eq!(layout["groups"].as_array().unwrap().len(), 2);
    assert_eq!(layout["groups"][1]["active"], "checklist");
    host.keys("cmd-alt-i cmd-alt-i");
    drop(host);
    let mut next = Host::new();
    restore(&mut next, store.clone());
    next.update(|app, _, _| assert_eq!(app.inspector.settings, prefs));
    next.keys("ctrl-cmd-i tab");
    let selected = serde_json::to_value(store.inspector()).unwrap();
    assert_eq!(selected["tab"], "outline");
    next.keys("shift-tab ctrl-shift-left");
    let joined = serde_json::to_value(store.inspector()).unwrap();
    assert_eq!(joined["groups"].as_array().unwrap().len(), 1);
    assert_eq!(joined["groups"][0]["active"], "checklist");
}

#[test]
fn first_checklist_key_is_independent_of_an_outline_in_another_group() {
    let dir = tempfile::tempdir().unwrap();
    let note = "# First\n- [ ] Check the lens\n\n## Second\n\n## Third\n\n## Last\nEnd";
    put(dir.path(), "A.md", note);
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("cmd-end ctrl-cmd-i right");
    host.keys("ctrl-shift-down");
    host.keys("tab");
    host.keys("shift-tab");
    host.keys("down space");
    assert_eq!(host.text(), note.replace("[ ]", "[x]"));
    host.keys("cmd-z");
    assert_eq!(host.text(), note);
}
