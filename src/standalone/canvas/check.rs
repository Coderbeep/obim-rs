//! Run the canvas through a real GPUI view on a private virtual platform.
use super::*;
use explorer::check::Check;
use std::fs;

const BOARD: &str = include_str!("../../../tests/data/canvas-merge.json");

fn inspect<R>(t: &mut Check, f: impl FnOnce(&Board) -> R) -> R {
    t.update(|app, _, cx| {
        let board = app.canvases.panes[&app.editor.entity_id()].read(cx);
        if board.ready() {
            assert!(board.scene.is_current(&board.snapshot(cx)));
        }
        f(board)
    })
}

fn viewport(b: &Board, p: Pt) -> Point<Pixels> {
    let d = b.camera.screen(p);
    b.bounds.origin + point(px(d.x as f32), px(d.y as f32))
}

fn click(t: &mut Check, p: Point<Pixels>) {
    t.click(f32::from(p.x), f32::from(p.y));
}

fn double_click(t: &mut Check, position: Point<Pixels>) {
    t.event(PlatformInput::MouseDown(MouseDownEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    }));
    t.event(PlatformInput::MouseUp(MouseUpEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    }));
}

fn paste(t: &mut Check, s: &str) {
    t.update(|_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(s.into())));
    t.key("cmd-v");
}

fn text(t: &mut Check) -> String {
    t.update(|app, _, cx| app.editor.read(cx).input.text())
}

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Observatory");
    fs::create_dir(&root).unwrap();
    for (name, data) in [
        ("Field notes.canvas", EMPTY),
        ("Orion.canvas", BOARD),
        ("Unreadable.canvas", "{\"nodes\":["),
        (
            "field-notes.md",
            "# Photographing Orion\n\n- [ ] Check focus\n",
        ),
        ("track.svg", include_str!("../../../tests/data/preview.svg")),
        (
            "shapes.excalidraw",
            r##"{
                "type":"excalidraw","version":2,
                "elements":[
                    {"id":"a","type":"rectangle","x":0,"y":0,"width":200,"height":80,"strokeColor":"#64748b"},
                    {"id":"b","type":"ellipse","x":10,"y":10,"width":40,"height":60,"strokeColor":"#2563eb"}
                ],
                "appState":{"viewBackgroundColor":"#ffffff"},"files":{}
            }"##,
        ),
    ] {
        fs::write(root.join(name), data).unwrap();
    }
    let mut t = Check::new(output.clone(), 1280., 800.);
    t.choose(&root);
    t.row("Field notes.canvas");
    t.draw();
    t.capture("canvas-empty.png");
    t.key("t");
    inspect(&mut t, |b| {
        assert!(b.editing.is_some());
        assert_eq!(b.scene.nodes().len(), 1);
    });
    paste(&mut t, "## Clear night\n\nTry a **longer** exposure.");
    paste(&mut t, " 🌙");
    t.capture("canvas-edit.png");
    t.key("escape");
    inspect(&mut t, |b| {
        assert!(b.editing.is_none());
        assert!(
            b.scene.nodes()[0]
                .editable()
                .unwrap()
                .1
                .ends_with("exposure. 🌙")
        );
    });
    t.key("cmd-z");
    assert_eq!(
        Scene::parse(&text(&mut t)).unwrap().nodes()[0]
            .editable()
            .unwrap()
            .1,
        ""
    );
    t.key("cmd-z");
    assert_eq!(text(&mut t), EMPTY);
    t.key("cmd-shift-z");
    assert_eq!(inspect(&mut t, |b| b.scene.nodes().len()), 1);
    t.key("cmd-z");
    let position = inspect(&mut t, |b| viewport(b, pt(-100., -60.)));
    double_click(&mut t, position);
    inspect(&mut t, |b| {
        assert!(b.editing.is_some());
        assert_eq!(b.scene.nodes()[0].rect.center(), pt(-100., -60.));
    });
    t.key("escape");
    t.key("cmd-z");
    let start = point(px(148.), px(t.row_y("field-notes.md")));
    t.grab_at(start, position);
    assert!(inspect(&mut t, |b| b.drop_at.is_some()));
    assert_eq!(text(&mut t), EMPTY);
    t.release_at(position);
    inspect(&mut t, |b| {
        assert_eq!(b.scene.nodes()[0].file(), Some("field-notes.md"));
        assert_eq!(b.scene.nodes()[0].rect.center(), pt(-100., -60.));
    });
    t.key("cmd-z");
    let incoming = tempfile::tempdir().unwrap();
    let source = incoming.path().canonicalize().unwrap().join("External.svg");
    let image = include_str!("../../../tests/data/preview.svg");
    fs::write(&source, image).unwrap();
    t.event(PlatformInput::FileDrop(FileDropEvent::Entered {
        position,
        paths: ExternalPaths([source.clone()].into_iter().collect()),
    }));
    t.event(PlatformInput::FileDrop(FileDropEvent::Pending { position }));
    assert!(
        inspect(&mut t, |b| b.drop_at.is_some()),
        "Finder never reached the board"
    );
    t.capture("canvas-drop.png");
    t.event(PlatformInput::FileDrop(FileDropEvent::Submit { position }));
    t.draw();
    inspect(&mut t, |b| {
        assert_eq!(
            b.scene.nodes().first().and_then(Node::file),
            Some("External.svg"),
            "Finder import failed, notice {:?}",
            b.notice
        )
    });
    assert_eq!(
        fs::read_to_string(root.join("External.svg")).unwrap(),
        image
    );
    t.key("cmd-z");
    assert_eq!(text(&mut t), EMPTY);
    assert_eq!(fs::read_to_string(&source).unwrap(), image);
    paste(&mut t, "https://example.org/sky");
    inspect(&mut t, |b| {
        assert!(matches!(b.scene.nodes()[0].content, Content::Link(_)))
    });
    t.key("cmd-z");
    t.row("Orion.canvas");
    t.draw();
    t.draw();
    t.capture("canvas-orion.png");
    t.key("ctrl-cmd-/");
    assert!(inspect(&mut t, |b| b.source));
    t.key("ctrl-cmd-/");
    assert!(inspect(&mut t, |b| !b.source));
    assert_eq!(text(&mut t), BOARD);
    t.key("cmd-f");
    paste(&mut t, "reframe");
    assert_eq!(inspect(&mut t, |b| b.edge), Some(0));
    t.capture("canvas-find.png");
    t.key("escape");
    assert!(inspect(&mut t, |b| b.find.is_none()));
    t.key("escape");
    t.key("f");
    inspect(&mut t, |b| {
        assert!(b.ready());
        assert_eq!(b.scene.nodes().len(), 6);
        assert_eq!(b.scene.edges().len(), 3);
        for i in [1, 2, 3] {
            let key = Key::of(&b.scene.nodes()[i]).unwrap();
            match b.assets.get(&key) {
                Some(assets::Asset::Image(_, Some(0xffffff))) if i == 2 => {}
                Some(assets::Asset::Image(_, None)) if i == 3 => {}
                Some(assets::Asset::Note(_)) if i == 1 => {}
                Some(assets::Asset::Missing(s)) => panic!("Missing {key:?}: {s}"),
                _ => panic!("No preview for {key:?}"),
            }
        }
    });
    let (from, z) = inspect(&mut t, |b| (viewport(b, pt(-60., 210.)), b.camera.zoom));
    t.drag(from, from + point(px(48.), px(22.)));
    let before = inspect(&mut t, |b| {
        assert!((b.camera.center - pt(-48. / z, -22. / z)).length() < 0.001);
        b.world(from)
    });
    t.event(PlatformInput::Pinch(PinchEvent {
        position: from,
        delta: 0.35,
        ..Default::default()
    }));
    inspect(&mut t, |b| {
        assert!(b.camera.zoom > z);
        assert!((b.world(from) - before).length() < 0.001);
    });
    t.key("ctrl-cmd-/");
    t.key("ctrl-cmd-/");
    inspect(&mut t, |b| {
        assert!(b.ready());
        assert!((b.world(from) - before).length() < 0.001);
    });
    assert_eq!(text(&mut t), BOARD);
    t.key("f");
    let screen = |t: &mut Check, x, y| inspect(t, |b| viewport(b, pt(x, y)));
    let a = screen(&mut t, -270., -120.);
    let b = screen(&mut t, -238., -96.);
    t.event(PlatformInput::MouseDown(MouseDownEvent {
        position: a,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
    t.event(PlatformInput::MouseMove(MouseMoveEvent {
        position: b,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    }));
    inspect(&mut t, |b| {
        assert_eq!(b.rect(1).min, pt(-416., -214.));
        let Some(Gesture::Move { crossing, .. }) = &b.gesture else {
            panic!("expected a card drag")
        };
        assert_eq!(crossing, b.scene.incident(1));
        assert_eq!(b.visible().1, vec![0, 1, 2]);
    });
    assert_eq!(text(&mut t), BOARD);
    t.key("escape");
    t.event(PlatformInput::MouseUp(MouseUpEvent {
        position: b,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
    assert_eq!(text(&mut t), BOARD);
    let (near_edge, origin) = inspect(&mut t, |b| {
        (
            point(b.bounds.right() - px(4.), b.bounds.center().y),
            b.camera.center,
        )
    });
    t.event(PlatformInput::MouseDown(MouseDownEvent {
        position: a,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
    t.event(PlatformInput::MouseMove(MouseMoveEvent {
        position: near_edge,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    }));
    t.advance(32);
    inspect(&mut t, |b| assert!(b.camera.center.x > origin.x));
    t.key("escape");
    t.event(PlatformInput::MouseUp(MouseUpEvent {
        position: near_edge,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
    t.advance(48);
    inspect(&mut t, |b| {
        assert!(b.auto_pan.is_none());
        assert_eq!(b.camera.center, origin);
    });
    assert_eq!(text(&mut t), BOARD);
    t.drag(a, b);
    inspect(&mut t, |b| {
        assert_eq!(b.scene.nodes()[1].rect.min, pt(-416., -214.))
    });
    t.capture("canvas-selection.png");
    let handle = screen(&mut t, -64., 12.);
    let end = screen(&mut t, -44., 24.);
    t.drag(handle, end);
    inspect(&mut t, |b| {
        assert_eq!(b.scene.nodes()[1].rect.size(), pt(372., 238.))
    });
    for _ in 0..2 {
        t.key("cmd-z");
    }
    assert_eq!(text(&mut t), BOARD);
    let group = screen(&mut t, 130., -217.);
    let end = screen(&mut t, 155., -202.);
    t.drag(group, end);
    inspect(&mut t, |b| {
        assert_eq!(b.scene.nodes()[0].rect.min, pt(59., -223.));
        assert_eq!(b.scene.nodes()[3].rect.min, pt(85., -169.));
        assert_eq!(b.scene.nodes()[2].rect.min, pt(-448., 62.));
    });
    t.key("cmd-c");
    t.key("cmd-v");
    inspect(&mut t, |b| assert_eq!(b.scene.nodes().len(), 10));
    t.key("backspace");
    inspect(&mut t, |b| assert_eq!(b.scene.nodes().len(), 6));
    for _ in 0..3 {
        t.key("cmd-z");
    }
    assert_eq!(text(&mut t), BOARD);
    let image = screen(&mut t, 235., -142.);
    click(&mut t, image);
    let port = screen(&mut t, 241., -88.);
    let end = screen(&mut t, 241., -56.);
    t.drag(port, end);
    inspect(&mut t, |b| {
        assert_eq!(b.scene.endpoints(3), Some((3, 4)));
        assert_eq!(b.edge, Some(3));
    });
    t.key("e");
    paste(&mut t, "Track");
    t.key("enter");
    assert_eq!(
        inspect(&mut t, |b| b.scene.edges()[3].label.clone()).as_deref(),
        Some("Track")
    );
    t.key("cmd-s");
    let saved = fs::read_to_string(root.join("Orion.canvas")).unwrap();
    assert_eq!(saved, text(&mut t));
    assert_eq!(Scene::parse(&saved).unwrap().edges().len(), 4);
    let endpoint = inspect(&mut t, |b| viewport(b, b.curve(3).unwrap().0[3]));
    let new_target = screen(&mut t, 241., 113.);
    t.drag(endpoint, new_target);
    inspect(&mut t, |b| {
        assert_eq!(b.scene.endpoints(3), Some((3, 5)));
        assert_eq!(b.scene.edges()[3].label.as_deref(), Some("Track"));
        assert!(!b.scene.incident(4).contains(&3));
        assert!(b.scene.incident(5).contains(&3));
    });
    t.key("cmd-z");
    assert_eq!(text(&mut t), saved);
    t.key("escape");
    t.update(|app, _, cx| app.appearance(Some(true), cx));
    t.draw();
    t.capture("canvas-dark.png");
    t.key("/");
    t.capture("canvas-help.png");
    t.key("escape");
    t.context_click(image, false);
    assert!(inspect(&mut t, |b| b.menu.is_some()));
    t.capture("canvas-context.png");
    t.key("escape");
    assert!(inspect(&mut t, |b| b.menu.is_none()));
    t.row("Unreadable.canvas");
    t.capture("canvas-error.png");
    assert!(inspect(&mut t, |b| b.load_error.is_some()));
    t.key("t");
    assert_eq!(text(&mut t), "{\"nodes\":[");
    t.row("Orion.canvas");
    assert_eq!(text(&mut t), saved);
    t.key("f");
    let board_id = t.update(|app, _, _| app.editor.entity_id());
    let drawing = screen(&mut t, -270., 150.);
    double_click(&mut t, drawing);
    t.draw();
    t.update(|app, _, _| {
        assert!(app.file.preview.is_some());
        assert!(app.image_ready(app.editor.entity_id()));
    });
    t.capture("canvas-drawing.png");
    t.update(|app, w, cx| app.select_tab(board_id, true, w, cx));
    t.draw();
    let note = screen(&mut t, -270., -120.);
    t.key("ctrl-cmd-r");
    click(&mut t, note);
    t.key("backspace");
    t.key("t");
    assert_eq!(text(&mut t), saved);
    assert!(inspect(&mut t, |b| b.editing.is_none()));
    t.key("ctrl-cmd-r");
    click(&mut t, note);
    t.key("enter");
    assert!(text(&mut t).starts_with("# Photographing Orion"));
    t.key("cmd-a");
    paste(&mut t, "Updated field notes");
    t.update(|app, w, cx| app.select_tab(board_id, true, w, cx));
    t.draw();
    t.draw();
    inspect(&mut t, |b| {
        let k = Key::of(&b.scene.nodes()[1]).unwrap();
        let Some(assets::Asset::Note(note)) = b.assets.get(&k) else {
            panic!("missing live note")
        };
        assert!(
            note.lines
                .iter()
                .any(|line| line.text.contains("Updated field notes"))
        );
    });
    assert_eq!(text(&mut t), saved);
    t.update(|_, w, cx| w.dispatch_action(Box::new(menus::NewCanvas), cx));
    t.draw();
    t.update(|app, _, cx| {
        assert!(app.file.is_canvas());
        let title = app.explorer.name_field().expect("new canvas naming");
        assert_eq!(title.read(cx).input.text(), "Canvas 1");
    });
    paste(&mut t, "Ideas");
    t.key("enter");
    assert_eq!(
        fs::read_to_string(root.join("Ideas.canvas")).unwrap(),
        EMPTY
    );
    assert!(inspect(&mut t, |b| b.ready() && b.scene.nodes().is_empty()));
    let mut compact = Check::new(output, 440., 600.);
    compact.choose(&root);
    compact.row("Orion.canvas");
    compact.draw();
    compact.capture("canvas-compact.png");
    drop(compact);
    drop(t);
    scale();
    println!("Passed canvas interaction, preview, source integrity, save and large-board checks.");
}

fn scale() {
    use std::{fmt::Write as _, time::Instant};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut json = String::from("{\"nodes\":[");
    for i in 0..10_000 {
        if i > 0 {
            json.push(',');
        }
        write!(&mut json,r#"{{"id":"{i}","type":"text","text":"Card **{i}**","x":{},"y":{},"width":280,"height":160}}"#,(i%100)*360,(i/100)*260).unwrap();
    }
    json.push_str("],\"edges\":[");
    for i in 1..10_000 {
        if i % 100 == 0 {
            continue;
        }
        if i > 1 {
            json.push(',');
        }
        write!(
            &mut json,
            r#"{{"id":"e{i}","fromNode":"{}","toNode":"{i}"}}"#,
            i - 1
        )
        .unwrap();
    }
    json.push_str("]}");
    fs::write(root.join("Scale.canvas"), &json).unwrap();
    let mut host = Check::new(None, 1280., 800.);
    host.choose(&root);
    let open = Instant::now();
    host.row("Scale.canvas");
    host.draw();
    let opened = open.elapsed();
    inspect(&mut host, |b| {
        assert!(b.ready());
        assert_eq!(b.scene.nodes().len(), 10_000);
        assert_eq!(b.scene.edges().len(), 9_900);
    });
    host.key("0");
    let position = inspect(&mut host, |b| b.bounds.center());
    let start = Instant::now();
    for _ in 0..24 {
        host.event(PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(-98.), px(44.))),
            ..Default::default()
        }));
    }
    let elapsed = start.elapsed();
    inspect(&mut host, |b| {
        let query = b.camera.visible().expand(20.);
        let n = b.scene.cards().query(query).len();
        let e = b.scene.wires().query(query).len();
        assert!((1..30).contains(&n) && e < 30);
        assert_eq!(b.camera.zoom, 1.);
        assert!(
            (b.camera.center.x - b.scene.cards().bounds().unwrap().center().x - 98. * 24.).abs()
                < 1e-5
        );
        println!(
            "10,000 cards + 9,900 edges, open {opened:?}, 24 virtual scroll events and draws {elapsed:?}, {n} cards and {e} wires in viewport"
        );
    });
    host.key("cmd-a");
    let down = inspect(&mut host, |b| {
        let i = b
            .scene
            .cards()
            .query(Rect::centered(b.camera.center, pt(130., 120.)))[0];
        viewport(b, b.scene.nodes()[i].rect.center())
    });
    host.event(PlatformInput::MouseDown(MouseDownEvent {
        position: down,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
    let start = Instant::now();
    for i in 1..=24 {
        host.event(PlatformInput::MouseMove(MouseMoveEvent {
            position: down + point(px(10. * i as f32), px(0.)),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        }));
    }
    let elapsed = start.elapsed();
    inspect(&mut host, |b| {
        let Some(Gesture::Move {
            nodes,
            crossing,
            delta,
            ..
        }) = &b.gesture
        else {
            panic!("expected a board-wide drag")
        };
        assert_eq!(nodes.len(), 10_000);
        assert_eq!(*delta, pt(240., 0.));
        assert!(crossing.is_empty());
        let (cards, wires) = b.visible();
        let view = b.camera.visible().expand(20.);
        let expected = (0..b.scene.nodes().len())
            .filter(|&i| b.rect(i).intersects(view))
            .collect::<Vec<_>>();
        assert_eq!(cards, expected);
        assert!(wires.len() < 30);
        println!(
            "Drag 10,000 selected cards, 24 virtual moves and draws {elapsed:?}, {} cards in viewport",
            cards.len()
        );
    });
    host.key("escape");
    host.event(PlatformInput::MouseUp(MouseUpEvent {
        position: down,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
    assert_eq!(text(&mut host), json);
    host.key("escape");
    click(&mut host, down);
    let node = inspect(&mut host, |b| {
        let Some(Item::Node(i)) = b.primary() else {
            panic!("expected a single selected card")
        };
        assert_eq!(b.scene.incident(i).len(), 2);
        i
    });
    let start = Instant::now();
    host.key("shift-right");
    let moved = start.elapsed();
    inspect(&mut host, |b| {
        assert_eq!(
            b.scene.nodes()[node].rect.min.x,
            (node % 100) as f64 * 360. + 10.
        )
    });
    let start = Instant::now();
    host.key("backspace");
    let deleted = start.elapsed();
    inspect(&mut host, |b| {
        assert!(b.ready());
        assert_eq!(b.scene.nodes().len(), 9_999);
        assert_eq!(b.scene.edges().len(), 9_898);
        assert!(b.scene.node_index(&node.to_string()).is_none());
    });
    println!(
        "10,000-card board, nudge one card {moved:?}, delete it and two connections {deleted:?}"
    );
    for _ in 0..2 {
        host.key("cmd-z");
        host.draw();
    }
    assert_eq!(text(&mut host), json);
}
