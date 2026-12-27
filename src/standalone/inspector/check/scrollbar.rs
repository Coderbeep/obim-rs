//! Use wheel input and drag the actual thumb in the real hosted editor.
use super::*;

pub(super) fn note_scrollbar(output: Option<std::path::PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Observations");
    fs::create_dir(&root).unwrap();
    let text = (1..=240)
        .map(|i| format!("  {{ \"exposure\": {i}, \"duration\": 12.5 }}"))
        .collect::<Vec<_>>()
        .join(",\n");
    fs::write(root.join("Exposures.json"), format!("[\n{text}\n]")).unwrap();
    let body = NOTE.split_once("\n---\n").unwrap().1;
    fs::write(
        root.join("Log.md"),
        format!(
            "---\nstatus: Draft\ntags: [fieldwork]\n---\n{}",
            (1..=120)
                .map(|n| format!("## Session {n}\n\n{body}\n"))
                .collect::<String>()
        ),
    )
    .unwrap();
    fs::write(
        root.join("Summary.md"),
        "---\nstatus: Draft\n---\nShort note",
    )
    .unwrap();
    for i in 1..=48 {
        fs::write(root.join(format!("Target {i:02}.md")), "Field notes").unwrap();
    }
    let mut host = Check::new(output, 1040., 690.);
    host.update(|_, w, _| w.activate_window());
    host.choose(&root);
    let thumb =
        |host: &mut Check| host.update(|app, _, cx| app.editor.read(cx).visible_scrollbar());
    let wheel = |host: &mut Check| {
        host.event(PlatformInput::Scroll(ScrollEvent {
            position: point(px(521.), px(290.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-95.))),
            ..Default::default()
        }));
    };
    for name in ["Exposures.json", "Log.md"] {
        host.row(name);
        host.draw();
        assert!(thumb(&mut host).is_none());
        let body = host.update(|app, _, _| app.tabs.panes[0].body.get());
        let edge = body.right() - px(6.);
        // At-rest discovery works before the very first wheel tick.
        host.hover(f32::from(edge), f32::from(body.center().y));
        host.advance(1400);
        let at_top = thumb(&mut host).expect("hovering the edge reveals an idle scrollbar");
        assert_eq!(at_top.right(), body.right());
        if name == "Log.md" {
            host.capture("document-scrollbar-top.png");
        }
        host.update(|_, _, cx| cx.set_reduce_motion(true));
        host.hover(521., 290.);
        host.advance(999);
        assert!(thumb(&mut host).is_some());
        host.advance(1);
        assert!(thumb(&mut host).is_none());
        host.update(|_, _, cx| cx.set_reduce_motion(false));
        let before = host.update(|app, _, cx| {
            let input = &app.editor.read(cx).input;
            (input.session.snapshot().revision, input.range())
        });
        let header = (name == "Log.md").then(|| host.details_row(0));
        wheel(&mut host);
        host.advance(750);
        if let Some(old_header) = header {
            let new_header = host.details_row(0);
            assert!(
                new_header.top() < old_header.top(),
                "Details moves with the document"
            );
        }
        let first = thumb(&mut host).expect("scrolling must reveal the thumb");
        wheel(&mut host);
        host.advance(750);
        let second = thumb(&mut host).expect("continued scrolling restarts idle delay");
        assert!(second.top() > first.top());
        host.advance(250 + 180);
        assert!(
            thumb(&mut host).is_none(),
            "scrollbar must fade after one idle second"
        );
        wheel(&mut host);
        if name == "Exposures.json" {
            host.capture("json-scrollbar.png");
        } else {
            host.capture("document-scrollbar.png");
        }
        let start = thumb(&mut host).unwrap().center();
        host.drag(start, point(start.x, px(730.)));
        let end = thumb(&mut host).unwrap();
        let expected = body.bottom() - px(16.);
        assert!((end.bottom() - expected).abs() < px(0.001), "{end:?}");
        host.update(|app, _, cx| {
            let editor = app.editor.read(cx);
            let input = &editor.input;
            assert!(editor.scroll_position().0 > 200);
            assert_eq!(before, (input.session.snapshot().revision, input.range()));
            assert!(!app.changed(cx));
        });
        host.drag(end.center(), point(start.x, px(0.)));
        host.update(|app, _, cx| assert_eq!(app.editor.read(cx).scroll_position().0, 0));
        host.advance(1180);
        assert!(thumb(&mut host).is_none());
        host.click(f32::from(edge), f32::from(body.bottom() - px(6.)));
        let step = host.update(|app, _, cx| app.editor.read(cx).scroll_position());
        assert_ne!(step, (0, 0.), "lower arrow scrolls one step");
        if name == "Log.md" {
            // Inline editing shouldn't jump back to the top of a note when
            // the clicked control is still visible after a small scroll.
            let bar = host.details_row(0);
            let x = f32::from(bar.left()) + 15.;
            host.click(x, f32::from(bar.top()) - 31.);
            host.update(|app, w, cx| {
                assert!(app.explorer.name_field().unwrap().read(cx).has_focus(w));
                assert_eq!(app.editor.read(cx).scroll_position(), step);
            });
            host.key("escape");
            host.click(x, f32::from(bar.center().y));
            let field = host.details_row(1);
            host.click(f32::from(field.center().x), f32::from(field.center().y));
            host.update(|app, w, cx| {
                assert!(app.property_focus(cx).unwrap().is_focused(w));
                assert_eq!(app.editor.read(cx).scroll_position(), step);
            });
            host.key("escape");
            host.key("escape");
            host.click(x, f32::from(bar.center().y));
        }
        host.click(f32::from(edge), f32::from(body.center().y));
        host.update(|app, _, cx| {
            let editor = app.editor.read(cx);
            assert!(editor.scroll_position() > step, "track scrolls a page");
            assert_eq!(
                before,
                (
                    editor.input.session.snapshot().revision,
                    editor.input.range()
                )
            );
        });
        if name == "Log.md" {
            host.key("f2");
            host.update(|app, w, cx| {
                assert!(app.explorer.name_field().unwrap().read(cx).has_focus(w));
                assert_eq!(app.editor.read(cx).scroll_position(), (0, 0.));
            });
            // Virtualizing a focused title must keep its field and input
            // routing alive when the heading is outside the viewport.
            for _ in 0..4 {
                wheel(&mut host);
            }
            host.key("x");
            host.update(|app, w, cx| {
                let field = app.explorer.name_field().unwrap().read(cx);
                assert!(field.has_focus(w));
                assert_eq!(field.input.text(), "x");
                let editor = app.editor.read(cx);
                assert!(editor.scroll_position().0 > 0);
                assert_eq!(editor.input.session.snapshot().revision, before.0);
            });
            host.key("escape");
            host.key("ctrl-cmd-i");
            let list = host.update(|app, _, _| {
                app.inspector.panels[Tab::Outline as usize]
                    .scroll
                    .0
                    .borrow()
                    .base_handle
                    .clone()
            });
            assert!(list.max_offset().y > px(0.));
            let x = list.bounds().right() - px(6.);
            host.hover(f32::from(x), f32::from(list.bounds().center().y));
            host.capture("outline-scrollbar.png");
            host.click(f32::from(x), f32::from(list.bounds().center().y));
            assert!(list.offset().y < px(0.));
        }
    }
    host.row("Summary.md");
    wheel(&mut host);
    let bounds = host.update(|app, _, _| app.tabs.panes[0].body.get());
    host.hover(
        f32::from(bounds.right() - px(6.)),
        f32::from(bounds.center().y),
    );
    assert!(thumb(&mut host).is_none());
    host.check_file_scrollbar();
    println!(
        "Passed JSON and Markdown scrolling, idle hiding, thumb drag to both ends, unchanged selection and short notes."
    );
}
