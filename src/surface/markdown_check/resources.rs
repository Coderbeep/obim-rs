//! Exercise actual keyboard dispatch, pointer targets, subscriptions and
//! history. Local fixture files never leave the temporary test directory.
use super::*;

impl Check {
    pub(super) fn resource_folder(&mut self, root: &std::path::Path) {
        self.with(|e, _, cx| e.set_resource_base(Some(root.to_owned()), cx));
        self.frame();
        self.frame();
    }

    fn has_menu(&mut self) -> bool {
        self.with(|e, _, _| e.menu_visible())
    }

    pub(super) fn resources() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        std::fs::create_dir(base.join("attachments")).unwrap();
        std::fs::create_dir(base.join("notes")).unwrap();
        for path in [
            "Alpha.md",
            "Alpine.MARKDOWN",
            "notes/Chapter 1.md",
            "Résumé.md",
            "Read here.pdf",
            "double.md",
            "double.markdown",
        ] {
            std::fs::write(base.join(path), "# Tasks\n\n# Tasks\n").unwrap();
        }
        let picture = base.join("attachments/Map view.png");
        image::RgbaImage::from_pixel(100, 50, image::Rgba([76, 118, 180, 255]))
            .save(&picture)
            .unwrap();
        let source = "Top\n\n[[al|Alias]]";
        let at = source.find('|').unwrap();
        let mut t = Self::new(source, 550., 360.);
        t.resource_folder(base);
        t.select(at, at);
        t.key("ctrl-space");
        assert!(t.has_menu());
        t.key("escape");
        assert!(!t.has_menu());
        assert_eq!(t.range(), at..at);
        t.key("ctrl-space");
        t.key("down");
        t.key("tab");
        assert_eq!(t.text(), "Top\n\n[[Alpine|Alias]]");
        assert!(!t.has_menu());
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        assert_eq!(t.range(), at..at);
        t.key("p");
        assert!(t.has_menu());
        t.key("h");
        t.key("enter");
        assert_eq!(t.text(), "Top\n\n[[Alpha|Alias]]");
        t.key("cmd-z");
        assert_eq!(t.text(), "Top\n\n[[alph|Alias]]");
        t.key("ctrl-space");
        t.key("space");
        assert_eq!(t.text(), "Top\n\n[[alph |Alias]]");
        t.key("escape");
        let s = "![Map](ma \"title\")";
        let mut t = Self::new(s, 550., 360.);
        t.resource_folder(base);
        let at = s.find("ma").unwrap() + 2;
        t.select(at, at);
        t.key("ctrl-space");
        let item = t.with(|e, _, _| e.menu_scroll().bounds().center());
        t.click(item);
        assert_eq!(t.text(), "![Map](<attachments/Map view.png> \"title\")");
        t.key("cmd-z");
        assert_eq!(t.text(), s);
        t.key("ctrl-space");
        t.with(|_, w, cx| w.blur(cx));
        t.frame();
        assert!(!t.has_menu());
        // TIFF works in a Markdown image. In a wiki embed the reference
        // displays literal source, so never complete to an inert preview.
        image::RgbaImage::from_pixel(100, 50, image::Rgba([41, 118, 120, 255]))
            .save(base.join("Scan.tiff"))
            .unwrap();
        for src in ["Top\n\n![[Sca|50]]", "Top\n\n![Scan](Sca)"] {
            let mut t = Self::new(src, 560., 360.);
            t.resource_folder(base);
            let at = src.rfind("Sca").unwrap() + 3;
            t.select(at, at);
            t.key("ctrl-space");
            assert!(t.has_menu());
            t.key("tab");
            if src.contains("[[") {
                // Explicit invocation offers only the no-results message.
                assert!(!t.has_menu());
                assert_eq!(t.text(), src);
                assert_eq!(t.range(), at..at);
            } else {
                assert_eq!(t.text(), "Top\n\n![Scan](Scan.tiff)");
                t.select(0, 0);
                t.frame();
                assert_eq!(t.visible(2), "\u{fffc}");
            }
        }
        let src = "# Tasks\n\n# Tasks\n\n[Second](#ta)\n\nEnd";
        let mut t = Self::new(src, 540., 400.);
        let at = src.find("#ta").unwrap() + 3;
        t.select(at, at);
        t.key("ctrl-space");
        t.key("down");
        t.key("enter");
        assert_eq!(t.text(), src.replace("#ta", "#tasks-1"));
        t.select(0, 0);
        let p = t.point(src.find("Second").unwrap() + 1) + point(px(1.), px(10.));
        t.click(p);
        let second = src.rfind("Tasks").unwrap();
        assert_eq!(t.range(), second..second);

        // All section searches share the same heading syntax and encoded slug,
        // including subfolders, duplicate names, open buffers and wiki aliases.
        std::fs::write(
            base.join("Research 1.md"),
            "# Old\n\n## Tasks\n## Tasks\n# Żółć",
        )
        .unwrap();
        for (src, needle, next, expected) in [
            ("[[Alpha#ta|Read]]", "#ta", true, "[[Alpha#tasks-1|Read]]"),
            (
                "[[Research%201#ta|Read]]",
                "#ta",
                true,
                "[[Research 1#tasks-1|Read]]",
            ),
            (
                "[Read](Research%201.md#ta \"title\")",
                "#ta",
                true,
                "[Read](<Research 1.md#tasks-1> \"title\")",
            ),
            (
                "[Read](Research%201.md#%C5%BC)",
                "#%C5%BC",
                false,
                "[Read](<Research 1.md#%C5%BC%C3%B3%C5%82%C4%87>)",
            ),
            (
                "[Read](notes/Chapter%201.md#ta)",
                "#ta",
                false,
                "[Read](<notes/Chapter 1.md#tasks>)",
            ),
            (
                "[[Research 1#ta|Read]]",
                "#ta",
                true,
                "[[Research 1#tasks-1|Read]]",
            ),
            (
                "[Read](Res#ta)",
                "#ta",
                false,
                "[Read](<Research 1.md#tasks>)",
            ),
        ] {
            let at = src.find(needle).unwrap() + needle.len();
            let mut t = Self::new(src, 540., 370.);
            t.resource_folder(base);
            t.select(at, at);
            t.key("ctrl-space");
            t.frame();
            assert!(t.has_menu(), "{src}");
            if next {
                t.key("down");
            }
            t.key("enter");
            assert_eq!(t.text(), expected, "cross-note heading {src}");
            t.key("cmd-z");
            assert_eq!(t.text(), src);
            assert_eq!(t.range(), at..at);
        }
        let src = "# Unwritten\n\n[[Research 1#un|Read]]";
        let at = src.find("#un").unwrap() + 3;
        let mut t = Self::new(src, 560., 400.);
        t.with(|e, _, cx| e.set_note_path(Some(&base.join("Research 1.md")), cx));
        t.frame();
        t.select(at, at);
        t.key("ctrl-space");
        t.frame();
        t.key("tab");
        assert_eq!(t.text(), src.replace("#un", "#unwritten"));
        t.key("cmd-z");
        // Replace an outstanding query before the background read can finish.
        t.with(|e, w, cx| {
            e.menu_key("ctrl-space", w, cx);
            e.menu_key("escape", w, cx);
            e.input.select(0, false).unwrap();
            cx.notify();
        });
        t.frame();
        t.frame();
        assert!(!t.has_menu());
        assert_eq!(t.range(), 0..0);
        assert_eq!(t.text(), src);

        let src = "top\n\n[Chapter](notes/Ch)\n\nend";
        let mut t = Self::new(src, 540., 360.);
        t.resource_folder(base);
        let at = src.find("/Ch").unwrap() + 3;
        t.select(at, at);
        t.key("ctrl-space");
        t.frame();
        t.key("enter");
        assert_eq!(t.text(), src.replace("notes/Ch", "<notes/Chapter 1.md>"));
        let src = "top\n\n| A | B |\n| --- | --- |\n| [[Al\\|Here]] | ![[Ma\\|32]] |\n\nend";
        let mut t = Self::new(src, 540., 460.);
        t.resource_folder(base);
        let at = src.find("Ma").unwrap() + 2;
        t.select(at, at);
        t.key("ctrl-space");
        t.key("enter");
        assert!(
            t.text().contains(r"![[attachments/Map view.png\|32]]"),
            "{}",
            t.text()
        );
        t.key("cmd-z");
        assert_eq!(t.text(), src);
        t.select_many(
            vec![
                Selection::caret(src.find("Al").unwrap() + 2),
                Selection::caret(at),
            ],
            0,
        );
        t.key("p");
        assert!(!t.has_menu());
        t.key("cmd-z");
        assert_eq!(t.text(), src);

        let source = "Top\n\n[[Alpha#tasks-1|Read]]\n\n[[Read here.pdf#page=7&annotation=8R|Paper]]\n\n[[double|Conflict]]\n\n[Missing](none.md)\n\n[Outside](%2e%2e/Outside.md)";
        let mut t = Self::new(source, 580., 540.);
        t.resource_folder(base);
        let requests = Rc::new(RefCell::new(Vec::new()));
        let hovers = Rc::new(RefCell::new(Vec::new()));
        let recorded = hovers.clone();
        let _on_hover = t.with(|_, _, cx| {
            cx.subscribe_self(move |_, message: &PdfHover, _| {
                recorded.borrow_mut().push(message.0.clone())
            })
        });
        let paper = t.point(source.find("Paper").unwrap() + 1) + point(px(1.), px(10.));
        for position in [paper, paper, point(px(3.), px(3.))] {
            t.mouse(PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Default::default(),
            }));
            t.frame();
        }
        assert_eq!(hovers.borrow().len(), 2);
        assert_eq!(hovers.borrow()[0].as_ref().unwrap().page, 7);
        assert!(hovers.borrow()[1].is_none());
        let received = requests.clone();
        let _events = t.with(|_, _, cx| {
            cx.subscribe_self(move |_, link: &OpenResource, _| {
                received.borrow_mut().push(link.clone())
            })
        });
        let alias = source.find("Paper").unwrap();
        let start = source.find("[[Read here").unwrap();
        assert_eq!(t.visible(4), "\u{fffc}\u{2060}Paper\u{2060}\u{fffc}");
        let icon = t.point(start) + point(px(10.), px(10.));
        assert!(icon.x < t.point(alias).x);
        t.click(icon);
        assert!(
            matches!(requests.borrow().last().map(|r| &r.target), Some(LocalTarget::Pdf {reference: Some(r)}) if r.page == 7)
        );
        requests.borrow_mut().clear();
        t.select(alias, alias);
        assert_eq!(t.visible(4), "[[Read here.pdf#page=7&annotation=8R|Paper]]");
        t.key("q");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        t.select(0, 0);
        for (i, label) in ["Read", "Paper", "Conflict", "Missing", "Outside"]
            .iter()
            .enumerate()
        {
            t.select(0, 0);
            let at = source.find(&format!("{label}]")).unwrap() + 2;
            let p = t.point(at) + point(px(1.), px(10.));
            if i == 0 {
                t.click_with(
                    p,
                    Modifiers {
                        shift: true,
                        ..Default::default()
                    },
                );
                assert!(requests.borrow().is_empty());
                assert!(!t.range().is_empty());
                t.select(0, 0);
            }
            t.click(p);
            if i > 1 {
                assert!(
                    t.range().contains(&at),
                    "unresolved {label} should select source"
                );
            }
        }
        let events = requests.borrow();
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!(
            events[0].target,
            LocalTarget::Document {
                fragment: Some("tasks-1".into())
            }
        );
        assert_eq!(
            events[0].checked_path().unwrap().file_name().unwrap(),
            "Alpha.md"
        );
        assert!(
            events[1]
                .pdf_url()
                .unwrap()
                .as_str()
                .ends_with("Read%20here.pdf#page=7")
        );
        assert!(
            matches!(&events[1].target,LocalTarget::Pdf{reference:Some(r)} if r.page==7 && r.focus.is_some())
        );
        assert_eq!(t.text(), source);
        for link in [
            "[[Read here.pdf#page=2|Canopy study, p. 2]]",
            "[Canopy study, p. 2](Read%20here.pdf#page=2)",
        ] {
            let input = format!("Top\n\nThe largest gap was at noon. {link}\n\nAfter");
            for width in [260., 336., 409., 467., 500., 600.] {
                let mut t = Self::new(&input, width, 460.);
                let suffix = input.find("p. 2").unwrap();
                assert_eq!(
                    t.point(suffix).y,
                    t.point(suffix + 3).y,
                    "{link} at {width}"
                );
                assert!(t.visible(2).contains("p.\u{a0}2"));
                t.key("cmd-f");
                t.set_clipboard("page=2");
                t.key("cmd-v");
                assert!(t.visible(2).contains("page=2"));
                t.key("escape");
                t.select(0, input.len());
                t.key("cmd-c");
                assert_eq!(
                    t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
                    input
                );
            }
        }
        println!(
            "Passed PDF reference icon hit, source reveal, Undo, wrapping, Find and source copy"
        );
        println!(
            "Passed note, heading, image and cell completion, refresh, Undo, named sections, guarded local navigation and PDF intents"
        );
    }
}

impl Check {
    pub(super) fn image_states() {
        let folder = tempfile::tempdir().unwrap();
        let base = folder.path();
        let original = "top\n\n![North](north.png)\n\n![Broken](bad.png)\n\n![[symbol.svg|42]]\n\n![No](evil.svg)\n\n![Private](%2e%2e/secret.png)\n\nlast";
        std::fs::write(base.join("bad.png"), "Bad PNG").unwrap();
        std::fs::write(base.join("symbol.svg"),r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="50" fill="teal"/></svg>"#).unwrap();
        std::fs::write(base.join("evil.svg"),r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><image href="https://example.test/never.png"/></svg>"#).unwrap();
        let mut t = Self::new(original, 600., 640.);
        t.resource_folder(base);
        for _ in 0..3 {
            t.frame();
        }
        assert_eq!(t.visible(2), "Image not found, North");
        assert_eq!(t.visible(4), "Unsupported image, Broken");
        assert_eq!(t.visible(6), "\u{fffc}");
        assert_eq!(t.visible(8), "Unsupported image, No");
        assert_eq!(t.visible(10), "Image path blocked, Private");
        let p =
            t.with(|e, _, _| e.viewport.borrow().rows[&2].bounds.origin) + point(px(68.), px(12.));
        t.click(p);
        assert_eq!(&original[t.range()], "![North](north.png)");
        t.select(0, 0);
        image::RgbaImage::from_pixel(120, 72, image::Rgba([1, 75, 29, 255]))
            .save(base.join("north.png"))
            .unwrap();
        t.right_click(p);
        for k in ["home", "down", "down", "enter"] {
            t.key(k);
        }
        t.frame();
        assert_eq!(t.visible(2), "\u{fffc}");
        assert_eq!(t.text(), original);
        assert!(t.with(|e, _, _| e.input.session.undo().unwrap().is_none()));

        let other = tempfile::tempdir().unwrap();
        // Queue one generation, switch bases before workers can publish, then
        // discard all results except those associated with the second folder.
        t.with(|e, _, cx| e.set_resource_base(Some(base.to_owned()), cx));
        t.cx.update_window(t.window.into(), |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        t.resource_folder(other.path());
        t.frame();
        assert_eq!(t.visible(2), "Image not found, North");
        assert_eq!(t.text(), original);
        let source = "top\n\n[Open](north.png)\n\nLast";
        let mut t = Self::new(source, 520., 320.);
        t.resource_folder(base);
        let p = t.point(source.find("Open").unwrap() + 1) + point(px(1.), px(9.));
        t.click(p);
        t.frame();
        t.key("enter");
        assert_eq!(&source[t.range()], "[Open](north.png)");
        assert_eq!(t.text(), source);
        println!(
            "Passed local image loading, static SVG, missing and blocked states, retry, stale folders and linked-image viewer"
        );
    }
}

pub(super) fn capture_resources(cx: &mut HeadlessAppContext, output: &std::path::Path) {
    let dir = tempfile::tempdir().unwrap();
    let map = include_bytes!("../../../tests/data/preview.svg");
    std::fs::write(dir.path().join("Track.svg"), map).unwrap();
    std::fs::write(dir.path().join("Night log.md"),"# Session one\n\n## Telescope setup\n\n## Tracking notes\n\n## Tracking notes\n\n## Target list\n").unwrap();
    let source = "# Field notes\n\nSee [[Night log|last night’s log]] for the setup and exposure times.\n\n![[Track.svg|580]]\n\nFollow up in [the log](<Night log.md#t>)";
    let at = source.find("#t>").unwrap() + 2;
    let handle = capture_note(cx, source, 700., 530., false);
    handle
        .update(cx, |e, _, cx| {
            e.set_resource_base(Some(dir.path().to_owned()), cx);
            e.input.select(at, false).unwrap();
            cx.notify();
        })
        .unwrap();
    draw(cx, handle);
    draw(cx, handle);
    handle
        .update(cx, |e, w, cx| e.menu_key("ctrl-space", w, cx))
        .unwrap();
    draw(cx, handle);
    draw(cx, handle);
    handle
        .update(cx, |e, w, cx| e.menu_key("down", w, cx))
        .unwrap();
    draw(cx, handle);
    handle
        .update(cx, |e, _, _| assert!(e.menu_visible()))
        .unwrap();
    cx.capture_screenshot(handle.into())
        .unwrap()
        .save(output.with_file_name("links-images.png"))
        .unwrap();
    let position = handle
        .update(cx, |editor, window, cx| {
            editor.menu_key("escape", window, cx);
            editor
                .viewport
                .borrow()
                .position(TextPoint::new(source.find("![[").unwrap(), Affinity::Right))
                .unwrap()
                + point(px(48.), px(43.))
        })
        .unwrap();
    draw(cx, handle);
    for event in [
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        }),
    ] {
        cx.update_window(handle.into(), |_, w, cx| w.dispatch_event(event, cx))
            .unwrap();
        draw(cx, handle);
    }
    handle
        .update(cx, |e, w, cx| {
            assert!(e.viewer_geometry().is_some());
            e.menu_key("=", w, cx);
        })
        .unwrap();
    draw(cx, handle);
    cx.capture_screenshot(handle.into())
        .unwrap()
        .save(output.with_file_name("image-viewer.png"))
        .unwrap();
}

impl Check {
    fn copied_pixels(&mut self) -> image::RgbaImage {
        self.frame();
        let data = self.with(|_, _, cx| cx.read_from_clipboard().unwrap());
        let [ClipboardEntry::Image(image)] = data.entries.as_slice() else {
            panic!("expected PNG, clipboard text {:?}", data.text())
        };
        image::load_from_memory(&image.bytes).unwrap().to_rgba8()
    }
    fn image_spellings() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        std::fs::create_dir(base.join("attachments")).unwrap();
        for (i, path) in [
            "a%20b.png",
            "a b.png",
            "attachments/Star chart.png",
            "File#A.png",
            "Photo%FF.png",
        ]
        .iter()
        .enumerate()
        {
            image::RgbaImage::from_pixel(120, 58, image::Rgba([91 + i as u8, 16, 53, 255]))
                .save(base.join(path))
                .unwrap();
        }
        let source = "top\n\n![Literal](a%20b.png)\n\n![Space](<a b.png>)\n\n![[Star%20chart.png]]\n\n![Hash](File#A.png)\n\n![Percent](Photo%FF.png)\n\nend";
        let mut t = Self::new(source, 550., 740.);
        t.resource_folder(base);
        for _ in 0..3 {
            t.frame();
        }
        for (i, name) in ["![Literal]", "![Space]", "![[Star", "![Hash]", "![Percent]"]
            .iter()
            .enumerate()
        {
            let p = t.point(source.find(name).unwrap()) + point(px(11.), px(10.));
            t.click(p);
            t.key("cmd-c");
            let copy = t.copied_pixels();
            assert_eq!(copy.get_pixel(4, 4).0[0], 91 + i as u8, "{name}");
            t.key("escape");
        }
        for (query, expected) in [("a%2", "a%20b.png"), ("Photo%F", "Photo%FF.png")] {
            let source = format!("top\n\n![Literal]({query} \"title\")");
            let mut t = Self::new(&source, 540., 340.);
            t.resource_folder(base);
            let at = source.find(query).unwrap() + query.len();
            t.select(at, at);
            t.key("ctrl-space");
            t.key("enter");
            assert_eq!(t.text(), source.replace(query, expected));
            t.select(0, 0);
            t.frame();
            let image = source.find("![Literal]").unwrap();
            let y = t.point(image).y;
            t.with(|e, _, cx| e.set_note_path(Some(&base.join("Note.md")), cx));
            t.frame();
            t.frame();
            let layout = t.layout_bounds();
            t.with(|e, _, cx| e.set_note_path(Some(&base.join("Note.md")), cx));
            t.frame();
            assert_eq!(layout, t.layout_bounds());
            assert_eq!(t.point(image).y, y);
            t.key("cmd-z");
            assert_eq!(t.text(), source);
        }
    }

    pub(super) fn image_viewer() {
        Self::image_spellings();
        let tmp = tempfile::tempdir().unwrap();
        let color = [93, 24, 106, 210];
        let path = tmp.path().join("wide.png");
        image::RgbaImage::from_pixel(1900, 560, image::Rgba(color))
            .save(&path)
            .unwrap();
        image::RgbaImage::from_pixel(12, 12, image::Rgba([1, 2, 3, 255]))
            .save(tmp.path().join("a.png"))
            .unwrap();
        let source = "top\n\n![Map|196](wide.png)\n\n| A | B |\n| - | - |\n| ![](a.png) | ![[wide.png\\|80]] |\n\nend";
        let mut t = Self::new(source, 610., 420.);
        t.resource_folder(tmp.path());
        let p = t.point(source.find("![Map").unwrap()) + point(px(20.), px(18.));
        let bounds = |t: &mut Self| t.with(|e, _, _| e.viewer_geometry()).unwrap();
        t.click(p);
        t.frame();
        let (viewport, fit) = bounds(&mut t);
        assert!(
            t.with(|e, _, _| e.blink.is_none()),
            "caret behind image viewer"
        );
        assert!((fit.size.width - viewport.size.width).abs() < px(0.1));
        let pos = fit.center() + point(px(34.), px(4.));
        let wheel = |t: &mut Self, platform: bool| {
            t.mouse(PlatformInput::Scroll(ScrollEvent {
                position: pos,
                delta: ScrollDelta::Pixels(point(px(0.), px(40.))),
                modifiers: Modifiers {
                    platform,
                    ..Default::default()
                },
                ..Default::default()
            }));
            t.frame();
        };
        wheel(&mut t, false);
        assert_eq!(bounds(&mut t).1, fit);
        wheel(&mut t, true);
        assert!((bounds(&mut t).1.size.width - fit.size.width * 1.1).abs() < px(0.1));
        t.key("1");
        assert_eq!(bounds(&mut t).1.size.width, px(1900.));
        let left = bounds(&mut t).1.left();
        t.drag(pos, pos + point(px(-40.), px(0.)));
        assert_eq!(bounds(&mut t).1.left(), left - px(40.));
        t.key("0");
        assert_eq!(bounds(&mut t).1, fit);
        t.key("cmd-c");
        let copy = t.copied_pixels();
        assert_eq!(copy.dimensions(), (1900, 560));
        assert_eq!(copy.get_pixel(10, 10).0, color);
        t.key("escape");
        assert!(t.with(|e, _, _| e.viewer_geometry().is_none()));
        assert_eq!(t.range(), 0..0);
        // Right-clicking the second table picture must copy that bitmap.
        let cell = t.point(source.find("![[wide").unwrap()) + point(px(8.), px(7.));
        t.set_clipboard("keeper");
        t.right_click(cell);
        for k in ["home", "down", "down", "down", "enter"] {
            t.key(k);
        }
        assert_eq!(t.copied_pixels().dimensions(), (1900, 560));
        assert_eq!(t.text(), source);
        // Refuse to copy replacement bytes under the same local filename.
        std::fs::copy(tmp.path().join("a.png"), path).unwrap();
        t.set_clipboard("unchanged");
        t.click(p);
        t.frame();
        t.key("cmd-c");
        t.frame();
        assert_eq!(
            t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
            "unchanged"
        );
        t.key("escape");
        assert!(t.with(|e, _, _| e.input.session.undo().unwrap().is_none()));
        println!(
            "Passed fit, actual size, wheel zoom, drag pan, large image and table bitmap copy, alpha and stale image checks"
        );
    }
}
