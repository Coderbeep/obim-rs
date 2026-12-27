//! Exercise the real two-pane host in a virtual GPUI window. The fixture is
//! private and short-lived. No native pasteboard or desktop window is opened.
use super::super::{Document, menus};
use super::*;
use std::fs;
pub(in crate::standalone) mod editor;
mod editor_drop;

const FIRST: &str = "Observations/A night at the observatory.md";
const SECOND: &str = "Observations/Collecting light.md";
const PDF: &str = "Reading/Field guide.pdf.notes";

pub(in crate::standalone) struct Check {
    cx: HeadlessAppContext,
    window: WindowHandle<AppView>,
    output: Option<PathBuf>,
}

impl Check {
    pub(in crate::standalone) fn new(output: Option<PathBuf>, width: f32, height: f32) -> Self {
        // Window geometry is expressed in workspace-scaled pixels below, so a
        // previous virtual window must not leak its zoom into this one.
        let _ = zoom::reset();
        let system = Arc::new(gpui_apple::AppleTextSystem::new());
        let mut cx = if output.is_some() {
            HeadlessAppContext::with_platform(
                system,
                Arc::new(()),
                gpui_platform::current_headless_renderer,
            )
        } else {
            HeadlessAppContext::new(system)
        };
        cx.update(menus::install);
        let window = cx
            .open_window(size(px(width), px(height)), |w, cx| {
                w.set_scale_factor(2.);
                cx.new(|cx| {
                    let mut app = AppView::new(Document::sample(), w, cx);
                    app.appearance(Some(false), cx);
                    app.explorer.shown = true;
                    app
                })
            })
            .unwrap();
        let mut check = Self { cx, window, output };
        check.draw();
        check
    }

    pub(in crate::standalone) fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx
            .update_window(self.window.into(), |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        self.cx.run_until_parked();
    }

    pub(in crate::standalone) fn update<R>(
        &mut self,
        f: impl FnOnce(&mut AppView, &mut Window, &mut Context<AppView>) -> R,
    ) -> R {
        self.window.update(&mut self.cx, f).unwrap()
    }

    pub(in crate::standalone) fn pixels(&mut self) -> Option<Vec<u8>> {
        self.draw();
        self.output.as_ref()?;
        Some(
            self.cx
                .capture_screenshot(self.window.into())
                .unwrap()
                .into_raw(),
        )
    }

    pub(in crate::standalone) fn capture(&mut self, name: &str) {
        self.capture_checked(name, |_| {});
    }

    pub(in crate::standalone) fn capture_checked(
        &mut self,
        name: &str,
        check: impl FnOnce(&::image::RgbaImage),
    ) {
        self.draw();
        if let Some(dir) = &self.output {
            fs::create_dir_all(dir).unwrap();
            let frame = self.cx.capture_screenshot(self.window.into()).unwrap();
            frame.save(dir.join(name)).unwrap();
            check(&frame);
            println!("{name} {} × {}", frame.width(), frame.height());
        }
    }

    pub(in crate::standalone) fn event(&mut self, event: PlatformInput) {
        self.cx
            .update_window(self.window.into(), |_, w, cx| {
                w.dispatch_event(event, cx);
            })
            .unwrap();
        self.draw();
    }

    pub(in crate::standalone) fn click(&mut self, x: f32, y: f32) {
        let position = point(px(x), px(y));
        self.event(PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }));
        self.event(PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }));
    }

    pub(in crate::standalone) fn hover(&mut self, x: f32, y: f32) {
        self.event(PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            ..Default::default()
        }));
    }

    pub(in crate::standalone) fn check_file_scrollbar(&mut self) {
        let handle = self.update(|app, _, _| app.explorer.scroll.0.borrow().base_handle.clone());
        let bounds = handle.bounds();
        let edge = bounds.right() - px(6.);
        let before = self.update(|app, _, cx| {
            (
                app.editor.entity_id(),
                app.editor.read(cx).scroll_position(),
            )
        });
        assert!(handle.max_offset().y > px(0.));
        assert_eq!(handle.offset().y, px(0.));
        self.hover(f32::from(edge), f32::from(bounds.top() + px(18.)));
        self.capture("files-scrollbar.png");
        self.drag(
            point(edge, bounds.top() + px(18.)),
            point(edge, bounds.bottom()),
        );
        assert_eq!(-handle.offset().y, handle.max_offset().y);
        self.update(|app, _, cx| {
            assert_eq!(
                before,
                (
                    app.editor.entity_id(),
                    app.editor.read(cx).scroll_position()
                )
            );
        });
    }

    fn section_y(&mut self, index: usize) -> f32 {
        self.update(|app, w, _| {
            let panel = &app.explorer;
            let heights = panel
                .sections
                .heights(panel.section_space(w, app.chrome.footer_height()));
            57. + heights[..index].iter().sum::<f32>() + 16.
        })
    }

    pub(in crate::standalone) fn row_y(&mut self, path: &str) -> f32 {
        self.update(|app, _, _| {
            let panel = &app.explorer;
            let index = panel
                .tree
                .position(Path::new(path))
                .unwrap_or_else(|| panic!("missing {path}"));
            8. + 1.
                + 48.
                + 32.
                + view::ROW * (index as f32 + 0.5)
                + f32::from(panel.scroll.0.borrow().base_handle.offset().y)
        })
    }

    pub(in crate::standalone) fn row(&mut self, path: &str) {
        let y = self.row_y(path);
        self.click(view::RAIL + 105., y);
    }

    fn reveal_row(&mut self, path: &str) {
        self.update(|app, _, cx| {
            let panel = &app.explorer;
            let index = panel.tree.position(Path::new(path)).unwrap();
            panel.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        });
        self.draw();
    }

    fn menu(&mut self, path: &str) -> f32 {
        let y = self.row_y(path);
        let position = point(px(view::RAIL + 105.), px(y));
        self.context_click(position, false);
        self.update(|app, _, _| {
            assert!(
                app.explorer.menu.is_some(),
                "missing menu for {path} at {y}"
            )
        });
        y
    }

    pub(in crate::standalone) fn menu_center(&mut self, label: &str) -> Point<Pixels> {
        self.update(|app, _, _| {
            app.explorer
                .menu
                .as_ref()
                .unwrap()
                .item_bounds(label)
                .unwrap_or_else(|| panic!("Missing menu row {label}"))
                .center()
        })
    }

    pub(in crate::standalone) fn context_click(&mut self, position: Point<Pixels>, control: bool) {
        let button = if control {
            MouseButton::Left
        } else {
            MouseButton::Right
        };
        let modifiers = Modifiers {
            control,
            ..Default::default()
        };
        self.event(PlatformInput::MouseDown(MouseDownEvent {
            position,
            button,
            modifiers,
            click_count: 1,
            ..Default::default()
        }));
        self.event(PlatformInput::MouseUp(MouseUpEvent {
            position,
            button,
            modifiers,
            click_count: 1,
        }));
    }

    fn naming(&mut self, expected: &str) {
        self.update(|app, w, cx| {
            assert!(
                app.explorer.visible(w)
                    || app
                        .explorer
                        .creation
                        .as_ref()
                        .is_some_and(|e| e.header.is_some())
            );
            let field = app
                .explorer
                .name_field()
                .expect("inline name field")
                .read(cx);
            assert!(field.has_focus(w));
            assert_eq!(field.input.text(), expected);
        });
    }

    pub(in crate::standalone) fn advance(&mut self, ms: u64) {
        self.cx.advance_clock(std::time::Duration::from_millis(ms));
        self.draw();
    }

    pub(in crate::standalone) fn key(&mut self, key: &'static str) {
        self.queue_key(key);
        self.draw();
    }

    /// Keep a worker pending between key events until the next draw.
    pub(in crate::standalone) fn queue_key(&mut self, key: &'static str) {
        self.cx
            .update_window(self.window.into(), |_, w, cx| {
                w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
            })
            .unwrap();
    }

    pub(in crate::standalone) fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        let position = from;
        self.event(PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }));
        let position = to;
        self.event(PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        }));
        self.event(PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }));
    }

    fn resize(&mut self, width: f32) {
        let old = self.update(|app, _, _| app.explorer.width);
        self.drag(
            point(px(view::RAIL + old - 4.), px(270.)),
            point(px(view::RAIL + width - 4.), px(270.)),
        );
        self.update(|app, _, _| {
            if width < 212. {
                assert!(!app.explorer.shown);
                assert_eq!(app.explorer.width, old);
            } else {
                assert_eq!(app.explorer.width, width);
            }
            assert!(app.explorer.resize_origin.is_none());
        });
    }

    pub(in crate::standalone) fn watching(path: &Path) -> Self {
        let mut check = Self::new(None, 1000., 640.);
        check.update(|app, _, _| app.explorer.live = true);
        check.choose(path);
        check
    }

    pub(in crate::standalone) fn choose(&mut self, path: &Path) {
        self.update(|app, w, cx| app.choose_folder(path.to_owned(), w, cx));
        self.draw();
        self.update(|app, _, _| assert_eq!(app.explorer.root(), Some(path)));
    }
}

fn shortcut_presses(output: Option<PathBuf>) {
    fn press(check: &mut Check, list: usize, row: usize, button: MouseButton) {
        let position = check.update(|app, _, _| {
            let scroll = &app.explorer.shortcut_scroll[list].0.borrow().base_handle;
            let bounds = scroll.bounds();
            let at = point(
                bounds.center().x,
                bounds.top() + scroll.offset().y + px(view::ROW * (row as f32 + 0.5)),
            );
            assert!(bounds.contains(&at));
            at
        });
        check.event(PlatformInput::MouseDown(MouseDownEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        }));
        check.event(PlatformInput::MouseUp(MouseUpEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        }));
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Review");
    let note = Path::new("Drafts/Review.v2.markdown");
    let pdf = Path::new("Review.v2.pdf");
    fs::create_dir_all(root.join("Drafts")).unwrap();
    fs::create_dir_all(root.join(".obim")).unwrap();
    fs::write(root.join(note), "draft").unwrap();
    fs::write(
        root.join(pdf),
        crate::standalone::pdf::fixture::document("Review", 2, false),
    )
    .unwrap();
    let bookmarks = root.join(".obim/bookmarks.json");
    let before = r#"{"items":[{"type":"file","path":"Drafts/Review.v2.markdown"},{"type":"file","path":"Review.v2.pdf"}]}"#;
    fs::write(&bookmarks, before).unwrap();

    let mut small = Check::new(output.clone(), 940., 308.);
    small.choose(&root);
    let recent = small.section_y(2);
    small.click(120., recent);
    let header = small.section_y(2);
    let (x, y) = small.update(|app, w, _| {
        let panel = &app.explorer;
        let height = panel
            .sections
            .heights(panel.section_space(w, app.chrome.footer_height()))[2];
        assert!(panel.sections.recent && panel.recent.is_empty());
        (view::RAIL + panel.width / 2., header + height / 2.)
    });
    small.click(x, y);
    small.update(|app, w, cx| {
        let picker = app
            .explorer
            .picker
            .as_ref()
            .expect("Search files from empty Recent");
        assert!(picker.field.read(cx).has_focus(w) && picker.results.is_empty());
    });
    small.capture("explorer-empty-recent-search.png");
    drop(small);

    let mut check = Check::new(output, 1040., 750.);
    check.choose(&root);
    let recent = check.section_y(2);
    check.click(120., recent);
    let selected = check.update(|app, _, _| {
        assert_eq!(app.explorer.bookmarks.len(), 2);
        app.explorer.tree.selected.clone()
    });
    press(&mut check, 0, 0, MouseButton::Left);
    check.update(|app, w, cx| {
        assert_eq!(app.explorer.current.as_deref(), Some(note));
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.explorer.tree.selected, selected);
    });
    press(&mut check, 0, 1, MouseButton::Middle);
    check.update(|app, _, _| {
        assert_eq!(app.explorer.current.as_deref(), Some(pdf));
        assert!(app.file.pdf.is_some());
        assert_eq!(app.tabs.order().count(), 2);
        assert_eq!(app.explorer.recent[0].as_ref(), pdf);
        assert_eq!(app.explorer.recent[1].as_ref(), note);
    });
    press(&mut check, 1, 1, MouseButton::Left);
    check.update(|app, w, cx| {
        assert_eq!(app.explorer.current.as_deref(), Some(note));
        assert_eq!(app.editor.read(cx).input.text(), "draft");
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.explorer.recent[0].as_ref(), note);
    });
    check.capture("explorer-shortcut-presses.png");
    assert_eq!(fs::read_to_string(bookmarks).unwrap(), before);
}

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    crate::standalone::media::check::run(output.clone());
    workspace_switch(output.clone());
    shortcut_presses(output.clone());
    editor_drop::run(output.clone());
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    let collecting = "# Collecting light\n\n[[A night at the observatory#lens-notes|lens notes]]\n\n[Log](observing-plan.md#observation-log)\n\n![[track.svg|580]]";
    let welcome = include_str!("../welcome.md").replace("Observations/December", "December");
    for path in [
        "Archive/2025.md",
        "Observations/Sketches/M42.md",
        FIRST,
        SECOND,
        "Observations/December.md",
        "Observations/Night sky photography in winter.md",
        "Observations/Orion.png",
        "Observations/track.svg",
        "Observations/observing-plan.md",
        "Reading/Deep sky atlas.pdf",
        "Reading/Field guide.pdf",
        "Reading/Field guide.pdf.notes/Optics.md",
        "Reading/Field guide.pdf.notes/Star charts.md",
        "Equipment checklist.md",
        "Inbox.md",
        "Mount diagram.zip",
        "Weekend plans.markdown",
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(
            file,
            match path {
                FIRST => &welcome,
                SECOND => collecting,
                "Equipment checklist.md" => "---\ntype: task\ntask-status: open\n---\n\n# Equipment checklist\n\n- [ ] Collimate the telescope",
                "Observations/track.svg" => include_str!("../../../tests/data/preview.svg"),
                "Observations/observing-plan.md" => {
                    "## Observation log\n\n- [ ] Bring the red torch"
                }
                _ => "# Inbox\n\nPlan the next observing session.",
            },
        )
        .unwrap();
    }
    let mut check = Check::new(output.clone(), 1180., 790.);
    check.capture("explorer-start.png");
    check.choose(&root);
    check.capture("explorer-folder.png");
    check.row("Observations");
    check.row("Reading");
    let y = check.row_y(PDF);
    let x = check.update(|app, _, _| view::RAIL + app.explorer.width - 37.);
    check.click(x, y);
    check.row("Inbox.md");
    check.update(|app, _, _| {
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new("Inbox.md")));
        assert!(
            app.explorer
                .tree
                .position(Path::new("Reading/Field guide.pdf.notes/Optics.md"))
                .is_some()
        );
    });
    let bookmarks = check.section_y(1);
    check.click(view::RAIL + 265., bookmarks); // Bookmarks + for the open Inbox note
    check.row(SECOND);
    check.click(view::RAIL + 265., bookmarks);
    check.row(FIRST);
    check.update(|app, _, cx| {
        assert_eq!(app.explorer.bookmarks.len(), 2);
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new(FIRST)));
        assert_eq!(app.editor.read(cx).input.text(), welcome);
    });
    check.capture("explorer.png");
    check.key("cmd-p");
    check.capture("explorer-search-recent.png");
    let gate = check.update(|app, _, _| app.explorer.library.hold_next_content());
    check.query("observ");
    check
        .cx
        .advance_clock(std::time::Duration::from_millis(160));
    check.draw();
    check.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(picker.searching() && !picker.results.is_empty());
        assert_eq!(picker.status().1, "Searching contents");
        assert!(picker.current_row(0, &picker.results[0].item));
        assert!(
            picker
                .results
                .iter()
                .all(|hit| hit.matched.excerpt().is_none())
        );
    });
    check.capture("explorer-search-filenames.png");
    drop(gate);
    check.draw();
    check.capture("explorer-search.png");
    check.typing_in_quick_open();
    check.key("cmd-a");
    check.query("red torch");
    check.update(|app, _, _| assert_eq!(app.explorer.picker.as_ref().unwrap().results.len(), 2));
    check.capture("explorer-search-two.png");
    check.query(" and");
    check.update(|app, _, _| assert_eq!(app.explorer.picker.as_ref().unwrap().results.len(), 1));
    check.capture("explorer-search-one.png");
    check.key("cmd-a");
    check.query("lunar eclipse");
    check.update(|app, _, _| assert!(app.explorer.picker.as_ref().unwrap().results.is_empty()));
    check.capture("explorer-search-empty.png");
    check.key("escape");
    check.key("cmd-p");
    check.key("shift-tab");
    check.query("field");
    check.key("ctrl-shift-h");
    check.update(|app, w, cx| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(picker.hide_done && picker.field.read(cx).has_focus(w));
        assert_eq!(picker.results.len(), 1);
        assert_eq!(
            picker.results[0].item.path.as_ref(),
            Path::new("Reading/Field guide.pdf")
        );
    });
    check.capture("explorer-search-pdfs.png");
    check.type_text("another query");
    check.clear_search_button();
    check.settle_search();
    check.update(|app, w, cx| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(!picker.has_query() && picker.field.read(cx).has_focus(w));
        assert_eq!(picker.filter, super::search::Filter::Pdfs);
        assert!(picker.hide_done);
        assert_eq!(picker.status(), (None, "Recently opened"));
        assert!(picker.results.is_empty());
    });
    check.key("escape");
    check.click(view::RAIL + 264., 28.);
    check.update(|app, _, _| assert!(app.explorer.menu.is_some(), "sort button"));
    check.capture("explorer-sort.png");
    check.key("escape");
    check.click(20., 28.);
    check.update(|app, w, cx| {
        assert!(!app.explorer.visible(w));
        assert!(app.editor.read(cx).has_focus(w));
    });
    check.capture("explorer-hidden.png");
    check.click(20., 28.);
    check.update(|app, w, cx| {
        assert!(app.explorer.visible(w));
        assert_eq!(app.editor.read(cx).input.text(), welcome);
    });
    check.resize(180.);
    check.click(20., 77.);
    check.update(|app, w, _| {
        assert!(app.explorer.visible(w));
        assert_eq!(app.explorer.width, 300.);
    });
    check.key("shift-tab");
    check.key("enter");
    check.key("tab");
    check.hover(view::RAIL + 265., 73.);
    check.hover(110., 130.);
    check.update(|app, _, _| {
        assert!(app.explorer.new_actions);
        assert!(app.explorer.at_control(view::FileControl::Folder));
    });
    check.capture("explorer-actions-keyboard.png");
    check.key("tab");
    check.update(|app, _, _| assert!(app.explorer.at_control(view::FileControl::Canvas)));
    check.key("escape");
    check.update(|app, _, _| {
        assert!(!app.explorer.new_actions);
        assert!(app.explorer.at_control(view::FileControl::Create));
    });
    check.key("tab");
    check.hover(view::RAIL + 265., 73.);
    check.update(|app, _, _| assert!(app.explorer.new_actions));
    check.capture("explorer-actions.png");
    check.click(view::RAIL + 209., 73.);
    check.naming("Untitled 1");
    check.key("escape");
    assert!(root.join("Untitled 1.md").is_file());
    check.key("cmd-w");
    // The new tab revealed its generated filename near the end of Files.
    check.reveal_row("Observations");
    check.hover(110., 130.);
    let y = check.menu("Observations");
    check.capture("explorer-menu.png");
    check.click(192., y + 18.);
    check.naming("Untitled 1");
    check.capture("explorer-create.png");
    check.key("shift-f10");
    let copy = check.update(|app, _, cx| {
        app.explorer
            .name_field()
            .unwrap()
            .read(cx)
            .menu_row("Copy")
            .unwrap()
            .center()
    });
    check.click(copy.x.into(), copy.y.into());
    check.naming("Untitled 1");
    check.update(|_, _, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "Untitled 1"
        )
    });
    check.key("escape");
    check.update(|app, _, _| assert!(app.explorer.creation.is_none()));
    assert!(root.join("Observations/Untitled 1.md").is_file());
    check.key("cmd-w");
    check.reveal_row("Equipment checklist.md");
    let y = check.row_y("Equipment checklist.md");
    check.context_click(point(px(145.), px(y)), true);
    check.update(|app, _, _| {
        let menu = app.explorer.menu.as_ref().unwrap();
        let bounds = |label| menu.item_bounds(label).unwrap();
        for (last, first) in [
            ("Open in new pane", "Copy"),
            ("Duplicate", "Rename"),
            ("Move to folder…", "Add bookmark"),
            ("Show in Finder", "Move to Trash…"),
        ] {
            assert!(
                bounds(first).top() > bounds(last).bottom(),
                "separator before {first}"
            );
        }
    });
    check.capture("explorer-file-menu.png");
    check.key("home");
    for _ in 0..3 {
        check.key("down");
    }
    check.key("right");
    check.capture("explorer-copy-path.png");
    let path_row = check.menu_center("Relative path");
    check.click(path_row.x.into(), path_row.y.into());
    check.update(|app, _, cx| {
        assert!(app.explorer.menu.is_none());
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "Equipment checklist.md"
        );
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new(FIRST)));
    });
    check.menu("Equipment checklist.md");
    let add = check.menu_center("Add bookmark");
    check.click(add.x.into(), add.y.into());
    check.update(|app, _, _| {
        assert_eq!(app.explorer.bookmarks.len(), 3);
        assert!(
            app.explorer
                .bookmarks
                .contains(&Arc::from(Path::new("Equipment checklist.md")))
        );
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new(FIRST)));
    });
    check.menu("Equipment checklist.md");
    check.key("end");
    check.key("up");
    check.key("up");
    check.key("enter");
    check.update(|app, _, _| assert_eq!(app.explorer.bookmarks.len(), 2));
    let selected = check.update(|app, _, _| app.explorer.tree.selected.clone());
    assert_eq!(selected.len(), 1);
    assert!(selected.contains(Path::new("Equipment checklist.md")));
    let recent = check.section_y(2);
    check.click(120., recent);
    check.update(|app, _, _| assert!(app.explorer.sections.recent));
    check.capture("explorer-recent.png");
    let recent = check.section_y(2);
    let at = |y: f32| point(px(150.), px(y - 13.));
    check.drag(at(recent), at(recent - 52.));
    assert!((check.section_y(2) - recent + 52.).abs() < 0.01);
    check.update(|app, _, _| assert!(app.explorer.section_drag.is_none()));
    check.drag(at(recent - 52.), at(recent));
    let recent = check.section_y(2);
    check.click(120., recent);
    check.update(|app, _, _| assert!(!app.explorer.sections.recent));
    check.update(|app, _, cx| app.appearance(Some(true), cx));
    check.capture("explorer-dark.png");
    check.menu("Equipment checklist.md");
    check.capture("explorer-file-menu-dark.png");
    check.key("escape");
    check.click(view::RAIL + 105., bookmarks + 52.); // second bookmark
    check.update(|app, _, _| assert_eq!(app.explorer.current.as_deref(), Some(Path::new(SECOND))));
    check.update(|app, _, _| {
        assert_eq!(app.explorer.tree.selected, selected);
    });
    check.resize(220.);
    check.key("ctrl-cmd-e");
    check.key("down");
    check.key("shift-down");
    check.update(|app, _, _| {
        assert_eq!(app.explorer.tree.selected.len(), 2);
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new(SECOND)));
    });
    check.capture("explorer-narrow.png");
    check.key("escape");
    check.key("cmd-alt-e");
    check.update(|app, _, _| assert!(!app.explorer.shown));
    println!(
        "Passed folder browsing, PDF companions, pointer open, bookmarks, theme, resize, range and shortcut checks."
    );
    println!(
        "Passed both rail buttons, drag-to-hide, Files actions, inline cancellation, context bookmarks and Recent."
    );
    let empty_root = dir.path().canonicalize().unwrap().join("New project");
    fs::create_dir(&empty_root).unwrap();
    let mut empty = Check::new(output.clone(), 920., 640.);
    empty.choose(&empty_root);
    empty.capture("explorer-empty.png");
    let mid = 89. + ((empty.section_y(1) - 16.) - 89.) / 2.;
    empty.click(190., mid + 22.);
    empty.naming("Untitled 1");
    empty.key("enter");
    assert!(empty_root.join("Untitled 1.md").is_file());
    println!("Passed resizing expanded sections and creating the first note from an empty folder.");
    // The following range-selection fixture relies on the original sibling
    // order. Both generated files survived cancelling the title and closing.
    for path in ["Untitled 1.md", "Observations/Untitled 1.md"] {
        let path = root.join(path);
        assert!(fs::read(&path).unwrap().is_empty());
        fs::remove_file(path).unwrap();
    }
    operations(&root, output.clone());
    linked_move(dir.path(), output.clone());
    let mut compact = Check::new(output.clone(), 430., 590.);
    compact.choose(&root);
    compact.row("Observations");
    compact.row(FIRST);
    compact.update(|app, w, _| {
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new(FIRST)));
        assert!(!app.explorer.focus.is_focused(w));
    });
    compact.key("cmd-p");
    compact.query("check");
    compact.capture("explorer-search-narrow.png");
    compact.key("cmd-a");
    compact.query("field");
    compact.key("shift-tab");
    compact.key("ctrl-shift-h");
    compact.update(|app, w, cx| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(picker.hide_done && picker.field.read(cx).has_focus(w));
        assert_eq!(picker.results.len(), 1);
    });
    compact.capture("explorer-search-pdfs-narrow.png");
    compact.clear_search_button();
    compact.settle_search();
    compact.update(|app, w, cx| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(!picker.has_query() && picker.field.read(cx).has_focus(w));
        assert_eq!(picker.filter, super::search::Filter::Pdfs);
        assert_eq!(picker.status(), (None, "Recently opened"));
    });
    compact.key("escape");
    compact.key("cmd-alt-e");
    compact.update(|app, w, _| assert!(app.explorer.focus.is_focused(w)));
    compact.key("escape");
    compact.update(|app, w, _| assert!(!app.explorer.focus.is_focused(w)));
    compact.click(20., 28.);
    compact.update(|app, w, _| assert!(app.explorer.visible(w)));
    compact.menu("Archive");
    compact.capture("explorer-folder-menu-compact.png");
    compact.key("down");
    compact.key("enter");
    compact.naming("New folder 1");
    compact.key("enter");
    assert!(root.join("Archive/New folder 1").is_dir());
    compact.key("cmd-n");
    compact.naming("Untitled 1");
    compact.key("enter");
    compact.update(|app, w, _| {
        assert!(!app.explorer.visible(w));
        assert_eq!(
            app.explorer.current.as_deref(),
            Some(Path::new("Archive/New folder 1/Untitled 1.md"))
        );
    });
    println!(
        "Passed compact-width navigation, nested folder and note creation, and return to the editor."
    );
    for (zoom, image) in [
        (1.1, "explorer-search-pdfs-zoom-110.png"),
        (1.5, "explorer-search-pdfs-zoom-150.png"),
        (2., "explorer-search-pdfs-zoomed.png"),
    ] {
        let mut zoomed = Check::new(output.clone(), 330., 220.);
        zoomed.choose(&root);
        zoomed.update(|app, w, cx| app.change_zoom(zoom, w, cx));
        zoomed.key("cmd-p");
        zoomed.query("field");
        zoomed.update(|app, w, _| {
            let frame = app.explorer.picker.as_ref().unwrap().bounds.get();
            let gutter = if zoom::base(w.viewport_size().width) < 232. {
                6.
            } else {
                8.
            };
            // The measurement excludes the one-pixel card border.
            assert!(
                (zoom::base(frame.left()) - gutter).abs() <= 1.5,
                "at {zoom}: {frame:?}"
            );
            assert!(
                (zoom::base(frame.top()) - 4.).abs() <= 1.5,
                "at {zoom}: {frame:?}"
            );
        });
        if zoom == 2. {
            zoomed.click(129., 45.);
            zoomed.click(20., 66.);
        } else {
            zoomed.key("shift-tab");
            zoomed.key("ctrl-shift-h");
        }
        zoomed.update(|app, w, cx| {
            let picker = app.explorer.picker.as_ref().unwrap();
            assert_eq!(picker.filter, super::search::Filter::Pdfs, "at {zoom}");
            assert!(picker.hide_done && picker.field.read(cx).has_focus(w));
            assert_eq!(picker.results.len(), 1);
            let bounds = picker.scroll.viewport_bounds();
            assert!(bounds.bottom() <= w.viewport_size().height);
        });
        zoomed.capture(image);
        if zoom == 2. {
            zoomed.click(140., 19.);
            zoomed.settle_search();
            zoomed.update(|app, w, cx| {
                let picker = app.explorer.picker.as_ref().unwrap();
                assert!(!picker.has_query() && picker.field.read(cx).has_focus(w));
                assert_eq!(picker.filter, super::search::Filter::Pdfs);
            });
            zoomed.query("field");
            zoomed.key("cmd-a");
            zoomed.key("backspace");
            zoomed.settle_search();
            zoomed.update(|app, _, _| {
                let picker = app.explorer.picker.as_ref().unwrap();
                assert!(!picker.has_query());
                assert_eq!(picker.status(), (None, "Recently opened"));
            });
        }
        zoomed.update(|app, w, cx| app.change_zoom(1., w, cx));
    }
}

/// Test the actual OS event source in a virtual GPUI window. The fallback
/// interval is longer than each deadline and cannot mask a broken subscription.
pub(in crate::standalone) fn watch() {
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let root = dir.join("A");
    let other = dir.join("B");
    fs::create_dir_all(root.join("Topic")).unwrap();
    fs::create_dir(&other).unwrap();
    fs::write(root.join("Draft.md"), "Original").unwrap();
    let mut check = Check::watching(&root);
    check.update(|app, w, cx| {
        app.request_note(Arc::from(Path::new("Draft.md")), true, w, cx);
    });
    check.draw();
    check.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            editor.input.replace(None, "local ").unwrap();
            cx.notify();
        });
        app.explorer.tree.expanded.insert(PathBuf::from("Topic"));
        app.project(cx);
    });
    check.draw();
    fn wait(
        check: &mut Check,
        action: &str,
        ready: impl Fn(&Explorer, &crate::standalone::tasks::Tasks) -> bool,
    ) {
        let start = Instant::now();
        for _ in 0..140 {
            std::thread::sleep(Duration::from_millis(20));
            check.cx.advance_clock(Duration::from_millis(20));
            check.draw();
            if check.update(|app, _, cx| {
                assert!(app.changed(cx));
                assert_eq!(app.editor.read(cx).input.text(), "local Original");
                ready(&app.explorer, &app.tasks)
            }) {
                println!("OS event → GPUI refresh: {action} ({:?})", start.elapsed());
                return;
            }
        }
        panic!("no filesystem notification for {action}");
    }
    fs::write(root.join("Topic/New.md"), "1").unwrap();
    wait(&mut check, "nested creation", |p, _| {
        p.tree.position(Path::new("Topic/New.md")).is_some()
    });
    fs::rename(root.join("Topic/New.md"), root.join("Topic/Renamed.md")).unwrap();
    wait(&mut check, "external rename", |p, _| {
        p.tree.position(Path::new("Topic/New.md")).is_none()
            && p.tree.position(Path::new("Topic/Renamed.md")).is_some()
    });
    check.key("cmd-p");
    check.query("glowing lantern");
    check.update(|app, _, _| assert!(app.explorer.picker.as_ref().unwrap().results.is_empty()));
    fs::write(root.join("Topic/Renamed.md"), "a glowing lantern").unwrap();
    wait(&mut check, "new content in an open search", |p, _| {
        let picker = p.picker.as_ref().unwrap();
        !picker.searching()
            && picker.results.len() == 1
            && picker.results[0].item.path.as_ref() == Path::new("Topic/Renamed.md")
    });
    // A replacement can change how the same path and query should open.
    let task = format!(
        "---\ntype: task\n# {}\ntask-status: done\ntask-title: glowing lantern\n---\nBody",
        "x".repeat(17_000)
    );
    fs::write(root.join("Topic/Renamed.md"), task).unwrap();
    wait(&mut check, "body match moved into task YAML", |p, _| {
        let picker = p.picker.as_ref().unwrap();
        !picker.searching()
            && picker.results.len() == 1
            && matches!(picker.results[0].matched, search::Match::Yaml(_))
            && picker.results[0].status == super::tasks::Status::Done
    });
    check.key("escape");
    fs::write(root.join("Topic/Renamed.md"), "a hidden lantern").unwrap();
    // Let the real watcher refresh with the picker closed. An unrelated
    // query on reopening must use the new snapshot.
    let scan = check.update(|app, _, _| app.explorer.scan_id);
    wait(&mut check, "new content with the search closed", |p, _| {
        p.scan_id > scan && !p.refreshing
    });
    check.key("cmd-p");
    check.query("hidden lantern");
    check.update(|app, _, _| assert_eq!(app.explorer.picker.as_ref().unwrap().results.len(), 1));
    check.key("cmd-a");
    check.query("glowing lantern");
    check.update(|app, _, _| assert!(app.explorer.picker.as_ref().unwrap().results.is_empty()));
    check.key("escape");
    fs::create_dir(root.join(".obim")).unwrap();
    fs::write(
        root.join(".obim/bookmarks.json"),
        r#"{"items":[{"type":"file","path":"Topic/Renamed.md"}]}"#,
    )
    .unwrap();
    wait(&mut check, "external bookmark", |p, _| {
        p.bookmarks.len() == 1
    });
    let replacement = root.join(".obim/staged");
    fs::write(&replacement, r#"{"items":[{"type":"file","path":"Draft.md"},{"type":"file","path":"Topic/Renamed.md"}]}"#).unwrap();
    fs::rename(replacement, root.join(".obim/bookmarks.json")).unwrap();
    wait(&mut check, "atomic bookmark replacement", |p, _| {
        p.bookmarks.len() == 2 && p.bookmarks[0].as_ref() == Path::new("Draft.md")
    });
    // Let our own rename and atomic bookmark write reach the real watcher.
    // A follow-up external change must see the remapped, still-dirty note.
    check.key("ctrl-cmd-e");
    check.key("end");
    check.key("f2");
    check.naming("Draft");
    check.query("Night log");
    check.key("enter");
    assert_eq!(
        fs::read_to_string(root.join("Night log.md")).unwrap(),
        "Original"
    );
    assert!(!root.join("Draft.md").exists());
    fs::write(root.join("Topic/Another.md"), "Follow-up").unwrap();
    wait(
        &mut check,
        "dirty rename and subsequent creation",
        |p, _| {
            let renamed = Path::new("Night log.md");
            p.current.as_deref() == Some(renamed)
                && p.recent.first().is_some_and(|p| p.as_ref() == renamed)
                && p.bookmarks.first().is_some_and(|p| p.as_ref() == renamed)
                && p.tree.selected.contains(renamed)
                && p.tree.position(Path::new("Topic/Another.md")).is_some()
                && p.tree.position(Path::new("Draft.md")).is_none()
        },
    );
    check.key("cmd-alt-t");
    let task_path = root.join("Topic/Renamed.md");
    let task = "---\ntype: task\ntask-stage: review\n---\n\n- [ ] Align the lens\n";
    fs::write(&task_path, task).unwrap();
    wait(&mut check, "turn an ordinary note into a task", |_, t| {
        t.is_task(Path::new("Topic/Renamed.md"))
    });
    let board_dir = root.join(".todo");
    fs::create_dir(&board_dir).unwrap();
    let config = board_dir.join("taskboard.json");
    fs::write(
        &config,
        r#"{"projects":[],"pinnedTasks":["Topic/Renamed.md"]}"#,
    )
    .unwrap();
    wait(&mut check, "external pin", |_, t| {
        t.is_pinned(Path::new("Topic/Renamed.md"))
    });
    let staged = board_dir.join("replacement");
    fs::write(&staged, r#"{"projects":[],"pinnedTasks":[]}"#).unwrap();
    fs::rename(staged, &config).unwrap();
    wait(&mut check, "atomic board replacement", |_, t| {
        !t.is_pinned(Path::new("Topic/Renamed.md"))
    });
    fs::write(&task_path, "- [ ] Ordinary note").unwrap();
    wait(&mut check, "remove task type", |_, t| {
        !t.is_task(Path::new("Topic/Renamed.md"))
    });
    check.key("cmd-alt-t");
    check.key("cmd-alt-e");
    let temp_note = root.join("staged");
    fs::write(&temp_note, "External").unwrap();
    fs::rename(temp_note, root.join("Night log.md")).unwrap();
    fs::remove_file(root.join("Topic/Renamed.md")).unwrap();
    wait(&mut check, "removal while hidden", |p, _| {
        !p.shown
            && p.bookmarks.len() == 1
            && p.bookmarks[0].as_ref() == Path::new("Night log.md")
            && p.tree.position(Path::new("Topic/Renamed.md")).is_none()
    });
    check.update(|app, _, cx| {
        assert_eq!(app.file.path.as_ref(), Some(&root.join("Night log.md")));
        assert!(app.changed(cx));
    });
    check.choose(&other);
    fs::write(root.join("Stale.md"), "outside").unwrap();
    fs::write(other.join("Right.md"), "inside").unwrap();
    wait(&mut check, "replacement subscription", |p, _| {
        p.tree.position(Path::new("Right.md")).is_some()
            && p.tree.position(Path::new("Stale.md")).is_none()
    });
    check.update(|app, _, _| {
        assert_eq!(
            app.file.recovery,
            Some(crate::standalone::disk::Recovery::Changed)
        );
    });
    watch_documents(&mut check, &other);
    check.update(|app, w, cx| app.open_date("2026-04-04".parse().unwrap(), w, cx));
    check.draw();
    let today = other.join("2026-04-04.md");
    check.update(|app, _, _| assert_eq!(app.file.empty_day.as_ref(), Some(&today)));
    fs::write(&today, "Discovered by the watcher").unwrap();
    let start = Instant::now();
    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(20));
        check.advance(20);
        if check.update(|app, _, cx| {
            app.file.path.as_ref() == Some(&today)
                && app.editor.read(cx).input.text() == "Discovered by the watcher"
                && !app.changed(cx)
        }) {
            println!(
                "OS event → GPUI refresh: empty date becomes a note ({:?})",
                start.elapsed()
            );
            println!("Passed live refresh, folder switching and open-note reconciliation.");
            crate::standalone::pdf::check::watch();
            return;
        }
    }
    panic!("no notification for the new daily note");
}

fn watch_documents(h: &mut Check, root: &Path) {
    use crate::standalone::disk::Recovery;
    use std::time::{Duration, Instant};
    let path = root.join("Right.md");
    h.update(|app, w, cx| {
        app.open_another_tab(Arc::from(Path::new("Right.md")), true, None, w, cx);
    });
    h.draw();
    h.key("cmd-\\");
    h.update(|app, _, _| assert_eq!(app.doc_views(app.editor.entity_id()).count(), 2));
    let wait = |h: &mut Check, action: &str, body: &str, dirty: bool, issue: Option<Recovery>| {
        let start = Instant::now();
        for _ in 0..140 {
            std::thread::sleep(Duration::from_millis(20));
            h.advance(20);
            if h.update(|app, _, cx| {
                let mut count = 0;
                for id in app.tabs.order() {
                    let file = app.tab_file(id);
                    let text = app.tab_editor(id).read(cx).input.text();
                    if file.path.as_deref() == Some(&path) {
                        if text != body
                            || app.tab_changed(id, cx) != dirty
                            || file.recovery != issue
                        {
                            return false;
                        }
                        count += 1;
                    } else {
                        assert_eq!(text, "local Original");
                        assert!(app.tab_changed(id, cx));
                    }
                }
                count == 2
            }) {
                println!("OS event → GPUI refresh: {action} ({:?})", start.elapsed());
                return;
            }
        }
        panic!("no document notification for {action}");
    };
    let temp = root.join("write-in-progress");
    fs::write(&temp, "header\nbody\nend").unwrap();
    fs::rename(&temp, &path).unwrap();
    wait(
        h,
        "clean atomic replacement in two views",
        "header\nbody\nend",
        false,
        None,
    );
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            editor.input.select(0, false).unwrap();
            editor.input.replace(None, "local ").unwrap();
            cx.notify();
        });
    });
    h.draw();
    fs::write(&path, "header\nexternal\nend").unwrap();
    wait(
        h,
        "disjoint edits in two views",
        "local header\nexternal\nend",
        true,
        None,
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "header\nexternal\nend");
    fs::write(&path, "conflict\nexternal\nend").unwrap();
    wait(
        h,
        "overlap preserved in two views",
        "local header\nexternal\nend",
        true,
        Some(Recovery::Changed),
    );
    fs::remove_file(&path).unwrap();
    wait(
        h,
        "unavailable file preserved",
        "local header\nexternal\nend",
        true,
        Some(Recovery::Unavailable),
    );
    fs::write(&path, "header\nexternal\nrestored").unwrap();
    wait(
        h,
        "returned file merged",
        "local header\nexternal\nrestored",
        true,
        None,
    );
    h.key("cmd-s");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "local header\nexternal\nrestored"
    );
    h.update(|app, w, cx| {
        let old = app
            .tabs
            .order()
            .find(|&id| app.tab_file(id).name() == "Night log.md")
            .unwrap();
        app.select_tab(old, false, w, cx);
    });
    h.draw();
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), "local Original"));
    fs::write(&path, "after save").unwrap();
    wait(
        h,
        "inactive and hidden views after our own save",
        "after save",
        false,
        None,
    );
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), "local Original"));
}

impl Check {
    fn finder_drop(&mut self, sources: &[PathBuf], y: f32, submit: bool) {
        let position = point(px(148.), px(y));
        self.event(PlatformInput::FileDrop(FileDropEvent::Entered {
            position,
            paths: ExternalPaths(sources.iter().cloned().collect()),
        }));
        self.event(PlatformInput::FileDrop(FileDropEvent::Pending { position }));
        self.event(PlatformInput::FileDrop(if submit {
            FileDropEvent::Submit { position }
        } else {
            FileDropEvent::Exited
        }));
        self.cx.advance_clock(std::time::Duration::from_millis(80));
        self.draw();
        self.update(|app, _, cx| assert!(app.explorer.drag.is_none() && !cx.has_active_drag()));
    }

    fn type_text(&mut self, text: &str) {
        self.update(|app, _, cx| {
            app.explorer.name_field().unwrap().update(cx, |field, cx| {
                field.input.replace(None, text).unwrap();
                cx.notify();
            });
        });
        self.draw();
    }

    pub(in crate::standalone) fn query(&mut self, text: &str) {
        self.type_text(text);
        self.settle_search();
    }

    fn clear_search_button(&mut self) {
        let bounds = self.update(|app, _, _| app.explorer.picker.as_ref().unwrap().bounds.get());
        self.click(
            f32::from(bounds.right()) - 30.,
            f32::from(bounds.top()) + 28.,
        );
    }

    fn settle_search(&mut self) {
        self.cx.advance_clock(std::time::Duration::from_millis(100));
        self.draw();
    }

    fn typing_in_quick_open(&mut self) {
        let old = self.update(|app, _, _| {
            let picker = app.explorer.picker.as_ref().unwrap();
            assert_eq!(picker.results.len(), 13);
            picker
                .results
                .iter()
                .map(|h| h.item.clone())
                .collect::<Vec<_>>()
        });
        // Warm filename previews stay interactive when there is no
        // matching excerpt to retain from a prior full-text search.
        self.key("cmd-a");
        self.key("backspace");
        self.type_text("observ");
        let mut previous = None;
        for (key, text) in [
            ("a", "observa"),
            ("t", "observat"),
            ("backspace", "observa"),
            ("t", "observat"),
        ] {
            if key == "backspace" {
                self.key(key);
            } else {
                self.type_text(key);
            }
            let visible = self.update(|app, _, cx| {
                let picker = app.explorer.picker.as_ref().unwrap();
                assert_eq!(picker.field.read(cx).input.text(), text);
                assert!(picker.searching());
                assert_eq!(picker.status().1, "Searching contents");
                assert_eq!(picker.highlight.as_ref().unwrap().as_str(), text);
                assert!(!picker.results.is_empty() && picker.results.len() < old.len());
                for (index, hit) in picker.results.iter().enumerate() {
                    assert!(picker.current_row(index, &hit.item));
                    assert!(hit.matched.excerpt().is_none());
                }
                assert!(!picker.current_row(old.len() - 1, old.last().unwrap()));
                picker.scroll.viewport_bounds()
            });
            if let Some(bounds) = previous {
                assert_eq!(visible, bounds, "stable list while updating highlights");
            }
            previous = Some(visible);
            self.advance(20);
        }
        self.capture("explorer-search-typing.png");
        let bounds = previous.unwrap();
        self.hover(f32::from(bounds.center().x), f32::from(bounds.top()) + 84.);
        self.update(|app, w, cx| {
            let picker = app.explorer.picker.as_ref().unwrap();
            assert_eq!(
                picker.cursor, 1,
                "current filenames support pointing before content is ready"
            );
            assert!(picker.field.read(cx).has_focus(w));
        });
        self.settle_search();
        self.update(|app, _, _| assert!(!app.explorer.picker.as_ref().unwrap().searching()));
    }

    fn grab(&mut self, path: &str, y: f32) {
        let start = point(px(148.), px(self.row_y(path)));
        self.grab_at(start, point(px(148.), px(y)));
        self.update(|app, _, _| assert!(app.explorer.drag.is_some()));
    }

    pub(in crate::standalone) fn grab_at(&mut self, start: Point<Pixels>, target: Point<Pixels>) {
        self.event(PlatformInput::MouseDown(MouseDownEvent {
            position: start,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }));
        for position in [start + point(px(8.), px(0.)), target] {
            self.event(PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }));
        }
        self.update(|_, _, cx| assert!(cx.has_active_drag()));
    }

    fn release(&mut self, y: f32) {
        self.release_at(point(px(148.), px(y)));
    }

    pub(in crate::standalone) fn release_at(&mut self, position: Point<Pixels>) {
        self.event(PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }));
        self.cx.advance_clock(std::time::Duration::from_millis(80));
        self.draw();
        self.update(|app, _, cx| assert!(app.explorer.drag.is_none() && !cx.has_active_drag()));
    }
}

fn operations(root: &Path, output: Option<PathBuf>) {
    let mut check = Check::new(output, 1180., 790.);
    check.choose(root);
    check.row("Inbox.md");
    check.key("ctrl-cmd-e");
    check.key("f2");
    check.naming("Inbox");
    check.query("Observing log");
    check.capture("explorer-rename.png");
    check.key("enter");
    assert!(root.join("Observing log.md").is_file());
    check.menu("Observing log.md");
    let move_to = check.menu_center("Move to folder…");
    check.click(move_to.x.into(), move_to.y.into());
    check.update(|app, _, _| assert!(app.explorer.picker.is_some()));
    check.query("re");
    check.capture("explorer-move.png");
    check.key("escape");
    let y = check.row_y("Archive");
    check.grab("Observing log.md", y);
    check.capture("explorer-drag.png");
    check.key("escape");
    check.release(y);
    assert!(root.join("Observing log.md").is_file());
    check.grab("Observing log.md", y);
    check
        .cx
        .advance_clock(std::time::Duration::from_millis(540));
    check.draw();
    check.update(|app, _, _| {
        assert!(
            app.explorer.tree.expanded.contains(Path::new("Archive")),
            "auto expand"
        )
    });
    check.release(y);
    assert!(root.join("Archive/Observing log.md").is_file());
    check.update(|app, _, cx| {
        assert_eq!(
            app.explorer.current.as_deref(),
            Some(Path::new("Archive/Observing log.md"))
        );
        assert!(!app.changed(cx));
    });
    let y = check.section_y(0);
    check.grab("Archive/Observing log.md", y);
    check.release(y);
    assert!(root.join("Observing log.md").is_file());
    check.row("Reading");
    let y = check.row_y("Reading/Deep sky atlas.pdf");
    check.grab("Observing log.md", y);
    check.release(y);
    assert!(
        root.join("Reading/Deep sky atlas.pdf.notes/Observing log.md")
            .is_file()
    );
    check.update(|app, _, _| {
        assert_eq!(
            app.explorer.current.as_deref(),
            Some(Path::new(
                "Reading/Deep sky atlas.pdf.notes/Observing log.md"
            ))
        );
    });
    check.menu("Mount diagram.zip");
    check.key("escape");
    let y = check.row_y("Reading/Deep sky atlas.pdf.notes");
    check.grab("Mount diagram.zip", y);
    check.release(y);
    assert!(root.join("Mount diagram.zip").is_file());
    println!(
        "Passed search, sort menu, rename, move picker, Escape, hover expansion, root drop, PDF attach and invalid drop checks."
    );
    check.key("ctrl-cmd-e");
    check.key("end");
    check.key("shift-up");
    check.update(|app, _, _| {
        let selected = &app.explorer.tree.selected;
        assert_eq!(selected.len(), 2);
        assert!(selected.contains(Path::new("Mount diagram.zip")));
        assert!(selected.contains(Path::new("Weekend plans.markdown")));
    });
    let y = check.row_y("Archive");
    check.grab("Mount diagram.zip", y);
    check.release(y);
    for path in ["Mount diagram.zip", "Weekend plans.markdown"] {
        assert!(!root.join(path).exists());
        assert!(root.join("Archive").join(path).is_file());
    }
    check.update(|app, _, _| assert_eq!(app.explorer.tree.selected.len(), 2));
    check.menu("Archive/Weekend plans.markdown");
    let copy = check.menu_center("Copy");
    check.hover(copy.x.into(), copy.y.into());
    check
        .cx
        .advance_clock(std::time::Duration::from_millis(120));
    check.draw();
    check.capture("explorer-copy.png");
    let relative = check.menu_center("2 relative paths");
    check.click(relative.x.into(), relative.y.into());
    check.update(|app, _, cx| {
        assert!(app.explorer.menu.is_none());
        assert_eq!(
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .as_deref(),
            Some("Archive/Mount diagram.zip\nArchive/Weekend plans.markdown")
        );
    });
    let outside = tempfile::tempdir().unwrap();
    let imported = outside.path().join("Transit.md");
    fs::write(&imported, "Outside").unwrap();
    let sources = [imported.clone()];
    let y = check.row_y("Archive");
    check.finder_drop(&sources, y, false);
    assert!(!root.join("Archive/Transit.md").exists());
    check.finder_drop(&sources, y, true);
    assert_eq!(
        fs::read_to_string(root.join("Archive/Transit.md")).unwrap(),
        "Outside"
    );
    check.finder_drop(&sources, y, true);
    assert_eq!(
        fs::read_to_string(root.join("Archive/Transit 1.md")).unwrap(),
        "Outside"
    );
    let y = check.section_y(0);
    check.finder_drop(&sources, y, true);
    assert_eq!(
        fs::read_to_string(root.join("Transit.md")).unwrap(),
        "Outside"
    );
    let y = check.row_y("Reading/Deep sky atlas.pdf.notes");
    check.finder_drop(&sources, y, true);
    assert_eq!(
        fs::read_to_string(root.join("Reading/Deep sky atlas.pdf.notes/Transit.md")).unwrap(),
        "Outside"
    );
    assert_eq!(fs::read_to_string(&imported).unwrap(), "Outside");
    check.update(|app, _, cx| {
        assert_eq!(
            app.explorer.current.as_deref(),
            Some(Path::new(
                "Reading/Deep sky atlas.pdf.notes/Observing log.md"
            ))
        );
        assert!(!app.changed(cx));
    });
    println!(
        "Passed multi-row drag, Copy submenu, and simulated Finder exit and drops into a folder, the root and a PDF."
    );
}

fn linked_move(temp: &Path, output: Option<PathBuf>) {
    let root = temp.canonicalize().unwrap().join("Observation journal");
    for folder in ["Archive", "Images", "Reading"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    let note = "# Tracking the sky\n\nThe stars move from east to west as Earth rotates.\n\n![Star trails](./Images/track.svg)\n\n## At the telescope\n\nFollow the [setup checklist](./Reading/Setup.md#mount) before the next exposure.";
    fs::write(root.join("Evening.md"), note).unwrap();
    fs::write(
        root.join("Images/track.svg"),
        include_str!("../../../tests/data/preview.svg"),
    )
    .unwrap();
    fs::write(root.join("Reading/Setup.md"),"# Setup\n\n## Mount\n\nLevel the tripod. Check polar alignment before taking a long exposure.").unwrap();
    fs::write(root.join("Reading/Atlas.pdf"), "fixture").unwrap();
    let mut check = Check::new(output, 1180., 790.);
    check.choose(&root);
    check.row("Evening.md");
    let y = check.row_y("Archive");
    check.grab("Evening.md", y);
    check.release(y);
    let repaired = note.replace("](./", "](../");
    assert_eq!(
        fs::read_to_string(root.join("Archive/Evening.md")).unwrap(),
        repaired
    );
    check.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).input.text(), repaired);
        assert!(!app.changed(cx));
    });
    check.row("Images");
    check.row("Reading");
    check.key("escape");
    check.draw();
    check.capture("explorer-linked-move.png");
    check.menu("Reading/Atlas.pdf");
    check.capture("explorer-pdf-menu.png");
    let at = check.menu_center("Add note");
    check.click(at.x.into(), at.y.into());
    check.naming("Untitled 1");
    let companion = "Reading/Atlas.pdf.notes/Untitled 1.md";
    assert!(root.join(companion).is_file());
    check.update(|app, _, _| {
        assert_eq!(app.tabs.order().count(), 2);
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new(companion)));
        assert_eq!(
            app.explorer.creation.as_ref().unwrap().header,
            Some(app.editor.entity_id())
        );
    });
    check.query("Field annotations");
    check.capture("explorer-add-note.png");
    check.key("escape");
    assert_eq!(std::fs::read_to_string(root.join(companion)).unwrap(), "");
    assert!(
        !root
            .join("Reading/Atlas.pdf.notes/Field annotations.md")
            .exists()
    );
    check.key("cmd-w");
    check.update(|app, _, cx| app.appearance(Some(true), cx));
    check.key("cmd-p");
    check.query("polar alignment");
    check.update(|app, _, _| {
        let hits = &app.explorer.picker.as_ref().unwrap().results;
        assert_eq!(hits.len(), 1);
        assert!(matches!(hits[0].matched, search::Match::Content(_)));
    });
    check.capture("explorer-search-content.png");
    // Open by clicking the right edge, well beyond the title and excerpt.
    let bounds = check.update(|app, _, _| {
        app.explorer
            .picker
            .as_ref()
            .unwrap()
            .scroll
            .viewport_bounds()
    });
    check.click(
        f32::from(bounds.right()) - 12.,
        f32::from(bounds.center().y),
    );
    check.update(|app, _, cx| {
        assert_eq!(
            app.explorer.current.as_deref(),
            Some(Path::new("Reading/Setup.md"))
        );
        assert!(!app.changed(cx));
    });
    check.key("cmd-p");
    check.query("evening");
    let position = check.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert_eq!(picker.results.len(), 1);
        picker.scroll.viewport_bounds().center()
    });
    check.event(PlatformInput::MouseDown(MouseDownEvent {
        position,
        button: MouseButton::Middle,
        click_count: 1,
        ..Default::default()
    }));
    check.event(PlatformInput::MouseUp(MouseUpEvent {
        position,
        button: MouseButton::Middle,
        click_count: 1,
        ..Default::default()
    }));
    check.update(|app, _, cx| {
        assert_eq!(app.tabs.order().count(), 2);
        assert_eq!(app.editor.read(cx).input.text(), repaired);
    });
    check.key("ctrl-tab");
    check.update(|app, _, _| {
        assert_eq!(
            app.explorer.current.as_deref(),
            Some(Path::new("Reading/Setup.md"))
        )
    });
    println!(
        "Passed move with live note and image links, numbered PDF companion and title cancellation, content search by pointer and middle click in Quick Open."
    );
}
pub(in crate::standalone) mod tasks;

fn workspace_switch(output: Option<PathBuf>) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let store = Store::at(&dir.join("Preferences"));
    let first = dir.join("Field notes");
    let second = dir.join("Research");
    for (root, file) in [(&first, "Atlas"), (&second, "Optics")] {
        fs::create_dir(root).unwrap();
        fs::write(root.join(format!("{file}.md")),format!("# {file}\n\nReadings from the north ridge.\n\n## Observations\n\n- Record the time\n- Check the focus")).unwrap();
    }
    let mut h = Check::new(output, 1140., 720.);
    h.update(|app, _, _| app.explorer.store = store);
    h.choose(&first);
    h.row("Atlas.md");
    h.advance(400);
    h.update(|app, w, cx| app.request_switch(second.clone(), None, w, cx));
    h.draw();
    h.row("Optics.md");
    h.advance(160);
    h.click(86., 29.);
    let at = h.menu_center("Field notes");
    h.capture("workspace-switcher.png");
    h.click(at.x.into(), at.y.into());
    h.update(|app, _, _| {
        assert_eq!(app.explorer.root(), Some(first.as_path()));
        assert_eq!(app.file.name(), "Atlas.md");
    });
    h.click(90., 28.);
    let at = h.menu_center("Remove from recent workspaces");
    h.click(at.x.into(), at.y.into());
    h.key("enter");
    h.update(|app, _, _| assert_eq!(app.explorer.roots.len(), 1));
    assert!(second.join("Optics.md").is_file());
    println!(
        "Passed switching workspaces, restoring the original note and forgetting a recent workspace without deleting files."
    );
}
