use super::*;

impl Host {
    fn request_completion(&mut self, needle: &str) {
        let text = self.text();
        let at = text.find(needle).unwrap() + needle.len();
        self.update(|app, w, cx| {
            app.return_to_editor(w, cx);
            app.editor.update(cx, |e, cx| {
                e.input.select(at, false).unwrap();
                cx.notify();
            });
        });
        self.draw();
        self.keys("ctrl-space");
        self.draw();
        self.update(|app, _, cx| {
            let editor = app.editor.read(cx);
            assert!(editor.requesting_resources(), "{text}");
        });
    }
}

#[test]
fn workspace_completion_finds_qualified_notes_and_images_with_undo_and_activation() {
    for (source, query, expected, target) in [
        (
            "[[optc|Read]]",
            "optc",
            "[[Topics/Optics|Read]]",
            Some("Topics/Optics.md"),
        ),
        (
            "[Read](opt)",
            "opt",
            "[Read](Topics/Optics.md)",
            Some("Topics/Optics.md"),
        ),
        (
            "[Read](opt#le)",
            "#le",
            "[Read](Topics/Optics.md#lenses)",
            Some("Topics/Optics.md"),
        ),
        (
            "[[Optics#le|Read]]",
            "#le",
            "[[Topics/Optics#lenses|Read]]",
            Some("Topics/Optics.md"),
        ),
        (
            "[[Field%20notes#le|Plan]]",
            "#le",
            "[[Topics/Field notes#lenses|Plan]]",
            Some("Topics/Field notes.md"),
        ),
        (
            "[Read](/Topics/Optics.md#le)",
            "#le",
            "[Read](Topics/Optics.md#lenses)",
            Some("Topics/Optics.md"),
        ),
        ("![Scan](scn)", "scn", "![Scan](Atlas/Scan.TIFF)", None),
        ("![Sky](map)", "map", "![Sky](<Atlas/Map view.png>)", None),
        ("![[map|56]]", "map", "![[Atlas/Map view.png|56]]", None),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let file = format!("Top\n\n{source}");
        put(root, "Diary/Today.md", &file);
        put(root, "Topics/Optics.md", "Start\n\n# Lenses\n\nAperture");
        put(
            root,
            "Topics/Field notes.md",
            "Start\n\n# Lenses\n\nDirection",
        );
        put(root, "Atlas/Map view.png", "fixture");
        put(root, "Atlas/Scan.TIFF", "fixture");
        let mut h = Host::new();
        h.choose(root);
        h.open("Diary/Today.md");
        h.request_completion(query);
        h.keys("enter");
        assert_eq!(h.text(), format!("Top\n\n{expected}"), "{source}");
        h.keys("cmd-z");
        assert_eq!(h.text(), file);
        if let Some(target) = target {
            h.keys("cmd-shift-z cmd-up");
            h.keys("f6 enter");
            h.answer("Save");
            assert_eq!(h.current().as_deref(), Some(Path::new(target)), "{source}");
            if query.starts_with('#') {
                h.update(|app, _, cx| {
                    let input = &app.editor.read(cx).input;
                    assert_eq!(
                        input.session.selection().head.offset.0,
                        input.text().find("Lenses").unwrap()
                    );
                });
            }
        }
    }
}

#[test]
fn workspace_completion_disambiguates_root_notes_and_rejects_replaced_section_targets() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "Diary/Today.md", "Top\n\n[[Opt|Details]]");
    put(&root, "Optics.md", "right");
    put(&root, "Books/Optics.md", "wrong");
    let mut h = Host::new();
    h.choose(&root);
    h.open("Diary/Today.md");
    h.request_completion("Opt");
    h.keys("enter");
    assert_eq!(h.text(), "Top\n\n[[./Optics|Details]]");
    h.keys("cmd-up");
    h.keys("f6 enter");
    h.answer("Save");
    assert_eq!(h.text(), "right");
    let folder = Arc::new(Folder::open(&root).unwrap());
    let index = folder.resource_index(|| false).unwrap();
    let target = root.join("Books/Optics.md");
    let outside = put(dir.path(), "outside.md", "# Private");
    assert!(index.open_note(Path::new("Books/Optics.md")).is_ok());
    fs::rename(&target, root.join("old.md")).unwrap();
    symlink(outside, target).unwrap();
    assert!(index.open_note(Path::new("Books/Optics.md")).is_err());
    assert!(index.open_note(Path::new("../outside.md")).is_err());
    assert!(index.open_note(Path::new("old.md")).is_err());
}

#[test]
fn workspace_completion_uses_unsaved_headings_from_other_tabs_and_keeps_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = put(root, "Lab/Observations.md", "# Stored\n");
    put(root, "Today/Log.md", "Top\n\n[[Lab/Observations#li|See]]");
    let mut h = Host::new();
    h.choose(root);
    h.open("Lab/Observations.md");
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            editor
                .input
                .replace(Some(0..9), "# Live\n\n# Live\n")
                .unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.keys("cmd-t");
    h.open("Today/Log.md");
    h.request_completion("#li");
    h.keys("down enter");
    assert_eq!(h.text(), "Top\n\n[[Lab/Observations#live-1|See]]");
    assert_eq!(fs::read_to_string(file).unwrap(), "# Stored\n");
}
