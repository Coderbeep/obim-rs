use super::*;
use gpui::ClipboardItem;

#[test]
fn canvas_navigation_restores_without_touching_the_portable_board() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("notes");
    let config = dir.path().join("preferences");
    let store = Store::at(&config);
    let source = crate::standalone::canvas::EMPTY;
    let path = put(&root, "Map.canvas", source);
    put(&root, "Side.md", "Field notes");
    let mut host = Host::restart(&root, &store);
    host.open("Map.canvas");
    let position = |h: &mut Host| {
        h.update(|app, _, cx| {
            assert!(app.file.is_canvas());
            app.canvases.position(app.editor.entity_id(), cx).unwrap()
        })
    };
    host.persist();
    let fit = position(&mut host);
    host.keys("right down =");
    let changed = position(&mut host);
    assert_ne!(fit, changed);
    host.persist();
    drop(host);

    let mut host = Host::restart(&root, &store);
    assert_eq!(position(&mut host), changed);
    host.open("Side.md");
    assert_eq!(host.text(), "Field notes");
    host.keys("cmd-alt-left");
    assert_eq!(position(&mut host), changed);
    host.keys("cmd-w");
    host.keys("cmd-alt-shift-t");
    assert_eq!(position(&mut host), changed);
    assert_eq!(host.text(), source);
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn canvas_split_panes_keep_independent_views_of_one_editable_board() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("notes");
    let store = Store::at(&dir.path().join("preferences"));
    let source =
        r#"{"nodes":[{"id":"a","type":"text","text":"One","x":0,"y":0,"width":200,"height":120}]}"#;
    let path = put(&root, "Map.canvas", source);
    let mut host = Host::restart(&root, &store);
    host.open("Map.canvas");
    host.mirror();
    host.keys("right down =");
    let views = |h: &mut Host| {
        h.update(|app, _, cx| {
            app.tabs
                .panes
                .iter()
                .map(|pane| app.canvases.position(pane.active, cx).unwrap())
                .collect::<Vec<_>>()
        })
    };
    let positions = views(&mut host);
    assert_eq!(positions.len(), 2);
    assert_ne!(positions[0], positions[1]);
    host.keys("ctrl-tab tab shift-right");
    let moved = source.replace(r#""x":0"#, r#""x":10"#);
    host.same_note(&moved, true);
    host.keys("ctrl-tab cmd-z");
    host.same_note(&moved, true);
    host.keys("ctrl-tab cmd-z");
    host.same_note(source, false);
    assert_eq!(views(&mut host), positions);
    host.persist();
    drop(host);
    let mut host = Host::restart(&root, &store);
    assert_eq!(views(&mut host), positions);
    host.same_note(source, false);
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn canvas_image_paste_respects_read_only_and_keeps_imports_after_undo() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("notes");
    let store = Store::at(&dir.path().join("preferences"));
    let source = crate::standalone::canvas::EMPTY;
    put(&root, "Map.canvas", source);
    let mut host = Host::restart(&root, &store);
    host.open("Map.canvas");
    let mut buffer = std::io::Cursor::new(Vec::new());
    ::image::RgbaImage::from_pixel(4, 3, ::image::Rgba([31, 105, 155, 255]))
        .write_to(&mut buffer, ::image::ImageFormat::Png)
        .unwrap();
    let png = buffer.into_inner();
    host.cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image {
            format: gpui::ImageFormat::Png,
            bytes: png.clone(),
            id: 1,
        }))
    });
    host.keys("ctrl-cmd-r");
    host.keys("cmd-v");
    assert_eq!(host.text(), source);
    assert!(!root.join("Clipboard.png").exists());
    host.keys("ctrl-cmd-r");
    host.keys("cmd-v");
    host.keys("cmd-v");
    let board: serde_json::Value = serde_json::from_str(&host.text()).unwrap();
    let cards = board["nodes"].as_array().unwrap();
    assert_eq!(cards.len(), 2);
    let a = cards[0]["file"].as_str().unwrap();
    let b = cards[1]["file"].as_str().unwrap();
    assert_eq!(a, "Clipboard.png");
    assert_ne!(a, b);
    host.keys("cmd-z cmd-z");
    host.same_note(source, false);
    assert_eq!(fs::read(root.join(a)).unwrap(), png);
    assert_eq!(fs::read(root.join(b)).unwrap(), png);
    host.keys("t");
    host.keys("h i");
    host.keys("cmd-v");
    let updated: serde_json::Value = serde_json::from_str(&host.text()).unwrap();
    assert_eq!(updated["nodes"][0]["text"], "hi");
    assert_eq!(updated["nodes"][1]["type"], "file");
    assert!(
        root.join(updated["nodes"][1]["file"].as_str().unwrap())
            .is_file()
    );
}
