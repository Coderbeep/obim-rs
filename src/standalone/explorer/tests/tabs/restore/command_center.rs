use super::*;
use obim_native_editor::Selection;

fn selected(h: &mut Host) -> Option<(&'static str, String, bool)> {
    h.update(|app, _, cx| app.selected_command(cx))
}

#[test]
fn action_navigation_stays_on_commands_and_moves_five_at_a_time() {
    let mut h = Host::new();
    h.keys("a b c cmd-shift-p");
    let start = selected(&mut h).unwrap();
    h.keys("up");
    assert_eq!(selected(&mut h), Some(start.clone()));
    h.keys("pagedown");
    let fifth = selected(&mut h).unwrap();
    h.keys("pageup");
    assert_eq!(selected(&mut h), Some(start));
    h.keys("down down down down down");
    assert_eq!(selected(&mut h), Some(fifth));
    h.keys("end");
    let last = selected(&mut h).unwrap();
    h.keys("down");
    assert_eq!(selected(&mut h), Some(last));
    h.keys("b o l d");
    assert_eq!(selected(&mut h).unwrap().0, "Bold");
    h.keys("escape");
    assert_eq!(h.text(), "abc");
}

#[test]
fn command_history_is_local_survives_restart_and_resolves_against_current_context() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let prefs = dir.path().join("preferences");
    let store = Store::at(&prefs);
    put(&root, "Orion.md", "stars");
    let mut h = Host::restart(&root, &store);
    h.open("Orion.md");
    h.keys("cmd-a cmd-shift-p b o l d enter");
    assert_eq!(h.text(), "**stars**");
    h.keys("cmd-z cmd-shift-p");
    assert_eq!(selected(&mut h), Some(("Bold", "".into(), false)));
    h.keys("n e w space t a b");
    assert_eq!(selected(&mut h).unwrap().0, "New tab");
    h.keys("cmd-a backspace");
    assert_eq!(selected(&mut h).unwrap().0, "Bold");
    h.keys("escape ctrl-cmd-r cmd-shift-p");
    assert_eq!(selected(&mut h).unwrap().0, "Search files");
    h.keys("b o l d enter");
    assert_eq!(selected(&mut h).unwrap().0, "Bold");
    assert_eq!(h.text(), "stars");
    h.keys("escape ctrl-cmd-r");
    h.search_shortcuts();
    h.keys("i t a l i c enter escape");
    h.persist();
    drop(h);
    let path = prefs.join("recent-commands.json");
    let ids: Vec<String> = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(ids.len(), 1);
    assert!(ids[0].ends_with("::Bold"));
    assert!(!root.join("recent-commands.json").exists());
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-shift-p");
    assert_eq!(selected(&mut h), Some(("Bold", "".into(), false)));
    h.keys("c l e a r space r e c e n t space c o m m a n d s enter");
    assert_eq!(selected(&mut h), None);
    assert_eq!(fs::read_to_string(path).unwrap(), "[]");
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-shift-p");
    assert_eq!(selected(&mut h).unwrap().0, "Search files");
}

#[test]
fn editing_a_shortcut_from_commands_and_help_restores_search_without_running_the_command() {
    let mut h = Host::new();
    h.keys("m o o n cmd-a cmd-shift-p b o l d alt-enter");
    h.update(|app, _, _| assert_eq!(app.binding_state().unwrap().2, ["cmd-b"]));
    h.keys("enter ctrl-cmd-b escape");
    assert_eq!(selected(&mut h), Some(("Bold", "bold".into(), false)));
    assert_eq!(h.text(), "moon");
    h.update(|app, _, cx| {
        assert_eq!(
            app.selected_command_details(cx).unwrap().3,
            crate::standalone::menus::bindings::display("ctrl-cmd-b")
        )
    });
    h.keys("enter");
    assert_eq!(h.text(), "**moon**");
    h.keys("cmd-z");
    h.search_shortcuts();
    h.keys("b o l d alt-enter");
    h.update(|app, _, _| assert_eq!(app.binding_state().unwrap().2, ["ctrl-cmd-b"]));
    h.keys("end enter escape");
    assert_eq!(selected(&mut h), Some(("Bold", "bold".into(), true)));
    h.update(|app, _, cx| {
        assert_eq!(
            app.selected_command_details(cx).unwrap().3,
            crate::standalone::menus::bindings::display("cmd-b")
        )
    });
    h.keys("enter escape");
    assert_eq!(h.text(), "moon");
    h.keys("cmd-a cmd-b");
    assert_eq!(h.text(), "**moon**");
}

#[test]
fn shortcut_help_keeps_an_unassigned_command_editable_and_the_recorder_can_cancel() {
    let mut h = Host::new();
    h.keys("s t a r cmd-a");
    h.search_shortcuts();
    h.keys("b o l d alt-enter backspace escape");
    assert_eq!(selected(&mut h), Some(("Bold", "bold".into(), true)));
    h.update(|app, _, cx| assert_eq!(app.selected_command_details(cx).unwrap().3, "Unassigned"));
    h.keys("alt-enter enter cmd-w");
    h.update(|app, _, _| {
        let (recording, problem, keys) = app.binding_state().unwrap();
        assert!(recording && problem.is_some() && keys.is_empty());
    });
    h.keys("escape escape");
    assert_eq!(selected(&mut h), Some(("Bold", "bold".into(), true)));
    h.keys("alt-enter enter ctrl-cmd-u escape escape ctrl-cmd-u");
    assert_eq!(h.text(), "**star**");
}

#[test]
fn the_palette_can_edit_its_own_shortcut_without_dismissing_the_query() {
    let mut h = Host::new();
    h.keys("cmd-shift-p c m d space s h i f t space p");
    assert_eq!(selected(&mut h).unwrap().0, "Edit Commands shortcut");
    h.keys("enter enter ctrl-cmd-u escape");
    assert!(selected(&mut h).is_none());
    h.update(|app, _, _| assert!(app.chrome.sheet_open()));
    h.keys("escape cmd-shift-p");
    h.update(|app, _, _| assert!(!app.chrome.sheet_open()));
    // Editing the primary shortcut must leave the alternate intact.
    h.keys("ctrl-shift-p");
    assert_eq!(selected(&mut h).unwrap().0, "Search files");
    h.keys("escape ctrl-cmd-u");
    assert_eq!(selected(&mut h).unwrap().0, "Search files");
}

#[test]
fn command_center_visits_autosave_without_enabling_it() {
    let mut h = Host::new();
    h.keys("cmd-shift-p a u t o s a v e enter");
    assert_eq!(selected(&mut h), Some(("Autosave", "".into(), false)));
    h.update(|app, _, _| assert!(!app.autosave.enabled));
    h.keys("enter escape");
    h.update(|app, _, _| assert!(app.autosave.enabled));
}

#[test]
fn command_does_not_format_a_selection_changed_while_searching() {
    let mut h = Host::new();
    h.keys("s t a r s cmd-a cmd-shift-p b o l d");
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let session = &mut e.input.session;
            session
                .select(session.snapshot().revision, Selection::range(0, 1))
                .unwrap();
            cx.notify();
        })
    });
    h.keys("enter");
    assert_eq!(h.text(), "stars");
    h.keys("cmd-shift-p");
    assert_eq!(selected(&mut h).unwrap().0, "Search files");
}
