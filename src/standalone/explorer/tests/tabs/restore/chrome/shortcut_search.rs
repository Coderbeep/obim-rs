use super::*;
use gpui::ClipboardItem;

fn search(h: &mut Host, query: &str, expected: Option<&str>) {
    h.cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(query.to_owned())));
    h.keys("cmd-a cmd-v");
    assert!(h.in_commands());
    assert_eq!(
        h.selection_in_commands().map(|row| row.0),
        expected,
        "query {query}"
    );
}

#[test]
fn shortcut_card_preserves_editor_focus_selection_undo_and_nested_escape() {
    let mut h = Host::new();
    h.keys("s u n cmd-a cmd-shift-/");
    h.update(|app, w, cx| {
        assert!(app.chrome.shortcut_card && !app.chrome.sheet_open());
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.editor.read(cx).input.range(), 0..3);
    });
    h.keys("cmd-b");
    assert_eq!(h.text(), "**sun**");
    h.keys("cmd-z cmd-end space m o o n");
    assert_eq!(h.text(), "sun moon");
    h.keys("cmd-f");
    h.update(|app, w, cx| assert!(app.editor.read(cx).find_has_focus(w, cx)));
    h.keys("escape");
    h.update(|app, w, cx| {
        assert!(app.chrome.shortcut_card && app.editor.read(cx).has_focus(w));
    });
    h.keys("cmd-/");
    h.update(|app, _, _| assert!(!app.chrome.shortcut_card));
    h.keys("cmd-shift-f cmd-/");
    h.keys("escape");
    h.update(|app, _, _| assert!(app.chrome.focused() && !app.chrome.shortcut_card));
    h.keys("escape");
    h.update(|app, _, _| assert!(app.chrome.focused()));
    h.keys("escape");
    h.update(|app, _, _| assert!(!app.chrome.focused()));
    assert_eq!(h.text(), "sun moon");
}

#[test]
fn composition_owns_its_keys_before_a_visible_shortcut_card() {
    let mut h = Host::new();
    h.keys("cmd-/");
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            editor.input.mark(None, "東京", Some(2..2)).unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.keys("cmd-/");
    h.update(|app, _, cx| {
        assert!(app.chrome.shortcut_card && app.editor.read(cx).input.marked().is_some());
    });
    h.keys("escape");
    assert_eq!(h.text(), "");
    h.update(|app, _, _| assert!(app.chrome.shortcut_card));
    h.keys("escape");
    h.update(|app, _, _| assert!(!app.chrome.shortcut_card));
}

#[test]
fn show_shortcut_card_from_settings_is_idempotent_and_returns_to_typing() {
    let mut h = Host::new();
    h.keys("s t a r");
    for _ in 0..2 {
        // Quick reference follows all editable commands. Back-Tab from
        // Search shortcuts reaches it without traversing every binding.
        h.keys("cmd-, alt-down shift-tab enter");
        h.update(|app, w, cx| {
            assert!(app.chrome.shortcut_card && !app.chrome.sheet_open());
            assert!(app.editor.read(cx).has_focus(w));
        });
        h.keys("s");
    }
    assert_eq!(h.text(), "starss");
    h.keys("escape");
    h.update(|app, _, _| assert!(!app.chrome.shortcut_card));
    h.keys("cmd-shift-p s e a r c h space a l l space s h o r t c u t s enter");
    search(&mut h, "cmd shift t", Some("Reopen closed tab"));
    h.keys("cmd-/");
    h.update(|app, w, cx| {
        assert!(app.chrome.shortcut_card && !app.chrome.sheet_open());
        assert!(app.editor.read(cx).has_focus(w));
    });
}

#[test]
fn remapped_shortcut_card_releases_both_defaults_and_keeps_source_toggle_separate() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "A.md", "stars");
    put(
        dir.path(),
        "shortcuts.json",
        r#"{"shortcut-help":["ctrl-cmd-u","f9"]}"#,
    );
    let mut h = Host::restart(&root, &Store::at(dir.path()));
    h.open("A.md");
    for key in ["cmd-/", "cmd-shift-/"] {
        h.keys(key);
        h.update(|app, _, cx| {
            assert!(!app.chrome.shortcut_card && !app.chrome.sheet_open());
            assert_eq!(app.editor.read(cx).mode(), EditorMode::Markdown);
        });
    }
    h.keys("ctrl-cmd-u");
    h.update(|app, _, _| assert!(app.chrome.shortcut_card));
    h.keys("ctrl-cmd-/");
    h.update(|app, _, cx| {
        assert!(app.chrome.shortcut_card);
        assert_eq!(app.editor.read(cx).mode(), EditorMode::Source);
    });
    h.keys("f9");
    h.update(|app, _, _| assert!(!app.chrome.shortcut_card));
    assert_eq!(h.text(), "stars");
}

#[test]
fn desktop_shortcuts_do_not_fall_through_to_source_or_insert_a_table() {
    let mut h = Host::new();
    h.keys("m o o n cmd-a cmd-/");
    assert!(!h.in_commands());
    h.update(|app, w, cx| {
        assert!(app.chrome.shortcut_card && app.editor.read(cx).has_focus(w));
        assert_eq!(app.editor.read(cx).mode(), EditorMode::Markdown);
    });
    h.search_shortcuts();
    search(&mut h, "cmd shift t", Some("Reopen closed tab"));
    search(&mut h, "ctrl cmd shift t", Some("Insert Table"));
    search(&mut h, "ctrl cmd /", Some("Toggle Markdown source"));
    h.keys("escape");
    assert!(!h.in_commands());
    h.keys("cmd-shift-t");
    assert_eq!(h.text(), "moon");
    h.keys("ctrl-cmd-shift-t");
    assert!(h.text().contains('|'));
    h.keys("cmd-z");
    assert_eq!(h.text(), "moon");
}

#[test]
fn old_user_bindings_take_precedence_over_the_relocated_table_and_source_keys() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "A.md", "moon");
    put(
        dir.path(),
        "shortcuts.json",
        r#"{"bold":["ctrl-cmd-/"],"italic":["ctrl-cmd-shift-t"],"shortcut-help":[],"reopen-last-closed-tab":[]}"#,
    );
    let mut h = Host::restart(&root, &Store::at(dir.path()));
    h.open("A.md");
    h.keys("cmd-a cmd-/ cmd-shift-t");
    assert!(!h.in_commands());
    h.update(|app, _, _| assert!(!app.chrome.shortcut_card));
    assert_eq!(h.text(), "moon");
    h.keys("ctrl-cmd-/");
    assert_eq!(h.text(), "**moon**");
    h.keys("cmd-z cmd-a ctrl-cmd-shift-t");
    assert_eq!(h.text(), "*moon*");
    h.keys("cmd-shift-p");
    search(&mut h, "ctrl cmd /", Some("Bold"));
    search(&mut h, "ctrl cmd shift t", Some("Italic"));
}

#[test]
fn shortcut_search_uses_the_installed_binding_and_preserves_the_note_selection() {
    let mut h = Host::new();
    h.keys("m o o n cmd-a");
    h.search_shortcuts();
    search(&mut h, "command menu", Some("Show commands"));
    search(&mut h, "cmd shift p", Some("Show commands"));
    search(&mut h, "⇧⌘P", Some("Show commands"));
    search(&mut h, "command+b", Some("Bold"));
    search(&mut h, "option command left", Some("Go back"));
    h.keys("escape cmd-shift-p");
    search(&mut h, "Command + B", Some("Bold"));
    h.keys("enter");
    assert_eq!(h.text(), "**moon**");
}

#[test]
fn shortcut_search_tracks_remaps_aliases_and_shadowed_defaults_across_sheets() {
    let mut h = Host::new();
    h.keys("cmd-, cmd-f b o l d enter enter ctrl-cmd-b down enter ctrl-cmd-u escape escape");
    h.keys("cmd-, cmd-f");
    search(&mut h, "cmd shift f", Some("Toggle focus mode"));
    h.keys("enter enter cmd-= escape escape");
    for open in [Some("cmd-shift-p"), None, Some("cmd-, cmd-f")] {
        match open {
            Some(keys) => h.keys(keys),
            None => h.search_shortcuts(),
        }
        for query in ["ctrl-cmd-b", "command control u", "⌃⌘U"] {
            search(&mut h, query, Some("Bold"));
        }
        for released in ["cmd-b", "⌘B", "command+shift+f"] {
            search(&mut h, released, None);
        }
        let focus = if open == Some("cmd-, cmd-f") {
            "Toggle focus mode"
        } else {
            "Enter focus mode"
        };
        search(&mut h, "cmd-=", Some(focus));
        h.keys("down");
        assert_eq!(
            h.selection_in_commands().unwrap().0,
            focus,
            "only active bindings"
        );
        search(&mut h, "cmd++", Some("Zoom in"));
        h.update(|app, _, cx| {
            let hint = app.chrome.bindings.label(&crate::standalone::menus::ZoomIn);
            assert!(
                app.selected_command_details(cx)
                    .unwrap()
                    .3
                    .starts_with(&hint)
            );
            assert_ne!(hint, crate::standalone::menus::bindings::display("cmd-="));
        });
        h.keys("escape");
    }
}

#[test]
fn shortcut_search_uses_the_reader_target_and_remapped_zoom_keys() {
    use crate::standalone::pdf::{Action, Position, fixture};
    use std::time::Instant;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("Paper.pdf"), fixture::document("Guide", 2, false)).unwrap();
    put(
        dir.path(),
        "shortcuts.json",
        r#"{"zoom-in":["ctrl-cmd-u"],"zoom-reset":["ctrl-cmd-g"]}"#,
    );
    let mut h = Host::restart(&root, &Store::at(dir.path()));
    h.open("Paper.pdf");
    let deadline = Instant::now() + Duration::from_secs(15);
    while !h.update(|app, _, _| app.pdf_action_enabled(Action::Search)) {
        assert!(Instant::now() < deadline, "PDF did not load");
        h.cx.dispatcher.advance_clock(Duration::from_millis(5));
        h.draw();
        std::thread::sleep(Duration::from_millis(5));
    }
    for open in [None, Some("cmd-shift-p")] {
        match open {
            Some(keys) => h.keys(keys),
            None => h.search_shortcuts(),
        }
        search(&mut h, "⌘1", Some("Actual size"));
        search(&mut h, "⌘+", None);
        search(&mut h, "⌘0", None);
        search(&mut h, "reset zoom", Some("Fit width"));
        search(&mut h, "control command g", Some("Fit width"));
        search(&mut h, "control command u", Some("Zoom in"));
        h.keys("down");
        h.update(|app, _, cx| {
            let (label, group, _, _, _) = app.selected_command_details(cx).unwrap();
            assert_eq!((label, group), ("Zoom in", "PDF"));
        });
        if open.is_none() {
            h.keys("escape");
        }
    }
    h.keys("enter");
    h.update(|app, _, _| {
        assert_ne!(
            app.file.pdf.as_ref().unwrap().position.zoom,
            Position::default().zoom
        );
        assert_eq!(app.zoom, 1.);
    });
}
