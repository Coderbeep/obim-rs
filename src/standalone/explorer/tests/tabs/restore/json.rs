//! Exercise the real editor, its shared document, shortcuts and inspector.
use super::*;
use obim_native_editor::{Edit, surface::JsonAction};

const SOURCE: &str = r#"{"a":[1,2],"a":"\u0041","number":9007199254740993}"#;
const PRETTY: &str = "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"a\": \"\\u0041\",\n  \"number\": 9007199254740993\n}\n";

fn open(text: &str) -> (tempfile::TempDir, Host) {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.JSON", text);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.JSON");
    h.draw();
    h.update(|app, _, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.is_json());
        assert_eq!(app.status_format(cx), "JSON");
        assert_eq!(editor.mode(), EditorMode::PlainText);
        assert!(editor.json_snapshot().is_some());
    });
    (dir, h)
}

fn action(host: &mut Host, command: JsonAction) -> bool {
    let result =
        host.update(|app, w, cx| app.editor.update(cx, |e, cx| e.json_action(command, w, cx)));
    host.draw();
    result
}

#[test]
fn format_and_minify_share_the_live_document_and_isolate_undo() {
    let (dir, mut h) = open(SOURCE);
    h.mirror();
    let number = SOURCE.find("9007").unwrap();
    let original = SelectionSet::new(
        vec![
            Selection::caret(SOURCE.find('1').unwrap()),
            Selection::range(number + 16, number),
        ],
        1,
    )
    .unwrap();
    h.position_view(original.clone(), 0);
    h.keys("alt-shift-f");
    h.same_note(PRETTY, true);
    h.update(|app, _, cx| {
        let e = app.editor.read(cx);
        let selection = e.input.session.selections();
        let number = PRETTY.find("9007").unwrap();
        assert_eq!(selection.primary(), Selection::range(number + 16, number));
        assert_eq!(
            selection.ranges()[0],
            Selection::caret(PRETTY.find('1').unwrap())
        );
    });
    h.keys("alt-shift-m");
    assert_eq!(h.text(), SOURCE);
    h.keys("cmd-z");
    assert_eq!(h.text(), PRETTY);
    h.keys("cmd-z");
    h.same_note(SOURCE, false);
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.session.selections(), &original));
    h.keys("cmd-shift-z cmd-s");
    h.same_note(PRETTY, false);
    assert_eq!(
        fs::read_to_string(dir.path().join("A.JSON")).unwrap(),
        PRETTY
    );
}

#[test]
fn invalid_json_and_read_only_guards_never_mutate_or_dirty_the_note() {
    let raw = "{\r\n  \"☾\": [1,]\r\n}";
    let (dir, mut h) = open(raw);
    assert!(!action(&mut h, JsonAction::Format));
    assert!(action(&mut h, JsonAction::GoToError));
    h.update(|app, w, cx| {
        let e = app.editor.read(cx);
        assert!(e.has_focus(w));
        assert_eq!(e.input.range().start, raw.find(']').unwrap());
        let data = e.json_snapshot().unwrap();
        assert_eq!(data.as_ref().as_ref().unwrap_err().line, 1);
        assert!(!app.changed(cx));
    });
    h.keys("backspace");
    h.update(|app, _, cx| assert!(app.editor.read(cx).json_snapshot().unwrap().is_ok()));
    h.keys("ctrl-cmd-r");
    assert!(!action(&mut h, JsonAction::Minify));
    assert!(action(&mut h, JsonAction::FoldAll));
    assert!(action(&mut h, JsonAction::UnfoldAll));
    assert_eq!(h.text(), raw.replace(',', ""));
    h.keys("ctrl-cmd-r cmd-z");
    assert_eq!(h.text(), raw);
    assert_eq!(fs::read_to_string(dir.path().join("A.JSON")).unwrap(), raw);
}

#[test]
fn inspector_navigation_opens_folds_without_an_edit() {
    let (_dir, mut h) = open(PRETTY);
    h.keys("cmd-end up up");
    assert!(action(&mut h, JsonAction::FoldAll));
    h.update(|app, _, cx| {
        let editor = app.editor.read(cx);
        assert_eq!(editor.input.range().start, 1);
        assert!(!app.changed(cx));
    });
    h.keys("ctrl-cmd-i home right right enter");
    h.update(|app, w, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(editor.input.range().start, PRETTY.find('1').unwrap());
        assert!(!app.changed(cx));
    });
    h.keys("ctrl-cmd-i home left end enter");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.range().start, 0));
    h.keys("ctrl-cmd-i home right end enter");
    h.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.range().start,
            PRETTY.find("9007").unwrap()
        )
    });
    assert_eq!(h.text(), PRETTY);
}

#[test]
fn a_new_edit_or_renamed_file_invalidates_an_in_flight_layout() {
    let (_dir, mut h) = open(SOURCE);
    h.update(|app, w, cx| {
        app.editor.update(cx, |editor, cx| {
            assert!(editor.json_action(JsonAction::Format, w, cx));
            let rev = editor.input.session.snapshot().revision;
            editor
                .apply_host_edit(rev, Edit::new(0..0, " "), cx)
                .unwrap();
            assert!(editor.json_snapshot().is_none());
        })
    });
    h.draw();
    assert_eq!(h.text(), format!(" {SOURCE}"));
    h.update(|app, w, cx| {
        app.editor.update(cx, |editor, cx| {
            assert!(editor.json_action(JsonAction::Format, w, cx));
            editor.set_note_path(Some(Path::new("renamed.jsonc")), cx);
        })
    });
    h.draw();
    assert_eq!(h.text(), format!(" {SOURCE}"));
    for name in [
        "data.geojson",
        "data.JSONLD",
        "notebook.ipynb",
        "app.webmanifest",
    ] {
        h.update(|app, _, cx| {
            app.editor.update(cx, |editor, cx| {
                editor.set_note_path(Some(Path::new(name)), cx);
                assert!(editor.is_json(), "{name}");
            })
        });
    }
    for name in ["data.json5", "data.txt", "data.jsonc", "record.md"] {
        h.update(|app, w, cx| {
            app.editor.update(cx, |editor, cx| {
                editor.set_note_path(Some(Path::new(name)), cx);
                assert!(!editor.is_json());
                assert!(editor.json_snapshot().is_none());
                assert!(!editor.json_action(JsonAction::Minify, w, cx));
            })
        });
    }
}

#[test]
fn composition_and_selection_changes_protect_the_insertion_point() {
    let (_dir, mut h) = open(SOURCE);
    h.update(|app, w, cx| {
        app.editor.update(cx, |editor, cx| {
            editor.input.mark(Some(0..1), "{", None).unwrap();
            assert!(editor.input.held());
            assert!(!editor.json_action(JsonAction::Format, w, cx));
            editor.input.cancel_composition().unwrap();
            assert!(editor.json_action(JsonAction::Format, w, cx));
            editor.go_to_offset(3, cx);
        });
    });
    h.draw();
    assert_eq!(h.text(), SOURCE);
    h.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).input.range(), 3..3);
        assert!(!app.changed(cx));
    });
}

#[test]
fn rapid_typing_cancels_pending_large_document_diagnostics() {
    let raw = format!("[\n{}0\n]", "  0,\n".repeat(14_000));
    let (_dir, mut h) = open(&raw);
    h.keys("cmd-home x");
    h.update(|app, _, cx| assert!(app.editor.read(cx).json_snapshot().is_none()));
    h.keys("backspace");
    h.cx.dispatcher.advance_clock(Duration::from_millis(150));
    h.draw();
    h.update(|app, _, cx| {
        let data = app.editor.read(cx).json_snapshot().unwrap();
        assert!(data.as_ref().as_ref().unwrap().truncated);
    });
    assert_eq!(h.text(), raw);
}
