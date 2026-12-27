use super::*;
use gpui::ClipboardEntry;

const IMAGE: &str = "Reading/Star chart.SVG";
const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="680" height="340"><rect width="680" height="340" fill="navy"/></svg>"#;

#[test]
fn image_tabs_share_a_file_across_rename_and_restart_without_overwriting_a_draft() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("notes");
    let store = Store::at(&dir.path().join("config"));
    let note = put(&root, "Reading/A.md", "Start");
    let original = put(&root, IMAGE, SVG);
    let mut h = Host::restart(&root, &store);
    h.open("Reading/A.md");
    h.keys("cmd-end x");
    h.open(IMAGE);
    h.tabs(&["A.md", "Star chart.SVG"]);
    h.draw();
    h.keys("enter 1 cmd-c");
    h.update(|app, w, cx| {
        assert!(app.file.path.is_none() && !app.changed(cx));
        assert!(app.editor.read(cx).input.session.is_read_only());
        assert!(app.editor.read(cx).has_focus(w));
        let clipboard = cx.read_from_clipboard().unwrap();
        let [ClipboardEntry::Image(img)] = clipboard.entries.as_slice() else {
            panic!("expected image")
        };
        let pixels = image::load_from_memory(&img.bytes).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (680, 340));
    });
    h.keys("escape cmd-s cmd-shift-s ctrl-cmd-r");
    assert!(!h.cx.has_pending_prompt());
    h.mirror();
    h.columns(&["Star chart.SVG", "Star chart.SVG"], "Star chart.SVG");
    h.keys("f2");
    assert_eq!(h.name().as_deref(), Some("Star chart"));
    h.keys("o r b i t enter");
    h.draw();
    assert!(!h.cx.has_pending_prompt());
    h.columns(&["orbit.SVG", "orbit.SVG"], "orbit.SVG");
    assert!(!original.exists());
    assert_eq!(
        fs::read_to_string(root.join("Reading/orbit.SVG")).unwrap(),
        SVG
    );
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.columns(&["orbit.SVG", "orbit.SVG"], "orbit.SVG");
    h.open("Reading/A.md");
    assert_eq!(h.text(), "Startx");
    assert_eq!(fs::read_to_string(note).unwrap(), "Start");
}

#[test]
fn preview_history_reopen_and_plain_text_save_keep_resources_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("config"));
    let plain = put(&root, "data.csv", "name,value\r\n");
    let image = put(&root, IMAGE, SVG);
    let archive = put(&root, "Archive.zip", "PK\0");
    let mut h = Host::restart(&root, &store);
    h.open("data.csv");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).mode(), EditorMode::PlainText));
    h.keys("x cmd-s");
    assert_eq!(fs::read_to_string(plain).unwrap(), "xname,value\r\n");
    h.open(IMAGE);
    h.open("Archive.zip");
    assert_eq!(h.current().unwrap(), Path::new("Archive.zip"));
    assert_eq!(h.text(), "");
    h.keys("x cmd-s cmd-alt-left");
    assert_eq!(h.current().unwrap(), Path::new(IMAGE));
    h.keys("cmd-w cmd-alt-shift-t");
    h.draw();
    assert_eq!(h.current().unwrap(), Path::new(IMAGE));
    h.keys("cmd-alt-right");
    assert_eq!(h.current().unwrap(), Path::new("Archive.zip"));
    h.keys("cmd-alt-left");
    assert_eq!(h.current().unwrap(), Path::new(IMAGE));
    h.keys("cmd-alt-left");
    assert_eq!(h.text(), "xname,value\r\n");
    assert_eq!(fs::read_to_string(image).unwrap(), SVG);
    assert_eq!(fs::read(archive).unwrap(), b"PK\0");
}

#[test]
fn a_large_markdown_file_is_a_read_only_prefix_even_after_restart_and_mirroring() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("config"));
    let text = "A paragraph\n".repeat(950_000);
    let source = put(&root, "Large.md", &text);
    let mut h = Host::restart(&root, &store);
    h.open("Large.md");
    h.keys("cmd-a x ctrl-cmd-r cmd-s cmd-shift-s");
    assert!(!h.cx.has_pending_prompt());
    assert_eq!(h.text(), text[..2 * 1024 * 1024]);
    h.update(|app, _, cx| {
        assert!(app.editor.read(cx).input.session.is_read_only());
        assert!(app.workspace_notes().next().is_none());
        assert!(app.file.path.is_none() && !app.changed(cx));
    });
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.mirror();
    h.keys("cmd-end y cmd-s");
    assert_eq!(h.text(), text[..2 * 1024 * 1024]);
    assert_eq!(fs::read_to_string(source).unwrap(), text);
}
