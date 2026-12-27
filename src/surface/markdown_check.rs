//! GPUI's TestPlatform owns these in-memory windows. No desktop windows,
//! pasteboard changes, foreground activation, or accessibility permissions.
use super::*;
use std::path::PathBuf;
use std::sync::Arc;
mod clipboard;
mod file_drop;
mod menus;
mod resources;
mod tables;
mod typography;

/// Geometry for the host's offscreen checks. Never expose the menu model.
pub fn visible_menu_bounds(editor: &PlainTextEditor) -> Option<Bounds<Pixels>> {
    editor.menu_visible().then(|| editor.menu_scroll().bounds())
}

/// Real viewport geometry for mouse actions and passage visibility checks.
pub fn text_position(editor: &PlainTextEditor, offset: usize) -> Option<Point<Pixels>> {
    editor
        .viewport
        .borrow()
        .position(TextPoint::new(offset, Affinity::Right))
}

const SAMPLE: &str = include_str!("../standalone/welcome.md");

const MULTI_SELECTION: &str = "# Targets\n\nCompare M42 and **M43**.\n\n\
    | Target | Exposure |\n| :--- | ---: |\n| M42 | 2 s |\n| M42 | 15 s |\n\n\
    - [x] Save M42\n- [ ] Review M42\n";

// Keep the display math and diagram on rows 4 and 8 for the layout checks.
const MATH_AND_DIAGRAM: &str = r#"# Area

Doubling $D$ gives **four times** the area.

$$
A = \pi\left(\frac{D}{2}\right)^2
$$

~~~mermaid
flowchart LR
    A[Diameter] --> B["$$r = \frac{D}{2}$$"]
    B --> C["$$A = \pi r^2$$"]
~~~

A 100 mm diameter gives four times the area of 50 mm."#;

pub fn run() {
    if std::env::args_os().nth(1).is_some_and(|s| s == "--sweep") {
        Check::sweep(false);
        Check::sweep(true);
        return;
    }
    if std::env::args_os().nth(1).is_some_and(|s| s == "--profile") {
        profile();
        return;
    }
    run_into(std::env::args_os().nth(1).map(PathBuf::from));
}

/// Run the virtual editor checks and optionally save a screenshot.
pub fn run_into(output: Option<PathBuf>) {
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
    let mut note = Session::new("example".into(), SAMPLE);
    note.select(
        Revision(0),
        Selection::caret(SAMPLE.find("\n\n").unwrap() + 1),
    )
    .unwrap();
    let window = cx
        .open_window(size(px(910.), px(1180.)), |window, cx| {
            cx.new(|cx| {
                let editor = PlainTextEditor::markdown(note, None, window, cx);
                editor.focus(window, cx);
                editor
            })
        })
        .unwrap();
    for mode in [Some(false), Some(true), None] {
        window
            .update(&mut cx, |editor, _, cx| editor.set_dark_mode(mode, cx))
            .unwrap();
        draw(&mut cx, window);
        window
            .update(&mut cx, |editor, _, _| {
                if let Some(dark) = mode {
                    assert_eq!(editor.markdown.as_ref().unwrap().palette.dark, dark);
                }
                assert_eq!(editor.input.session.snapshot().revision, Revision(0));
                let at = SAMPLE.find("\n\n").unwrap() + 1;
                assert_eq!(editor.input.range(), at..at);
            })
            .unwrap();
        if let (Some(output), Some(dark)) = (&output, mode) {
            let path = if dark {
                output.with_file_name(format!(
                    "{}-dark.png",
                    output.file_stem().unwrap().to_string_lossy()
                ))
            } else {
                output.clone()
            };
            cx.capture_screenshot(window.into())
                .unwrap()
                .save(path)
                .unwrap();
            if !dark {
                for _ in 0..2 {
                    window
                        .update(&mut cx, |editor, _, cx| editor.toggle_source(cx))
                        .unwrap();
                    draw(&mut cx, window);
                    if window
                        .update(&mut cx, |editor, _, _| editor.is_source_mode())
                        .unwrap()
                    {
                        let source = output.with_file_name(format!(
                            "{}-source.png",
                            output.file_stem().unwrap().to_string_lossy()
                        ));
                        cx.capture_screenshot(window.into())
                            .unwrap()
                            .save(source)
                            .unwrap();
                    }
                }
            }
        }
    }
    println!("Passed appearance changes with unchanged source revision and selection");
    window
        .update(&mut cx, |editor, _, _| {
            let view = editor.viewport.borrow();
            println!("{} committed rows {:?}", view.rows.len(), view.bounds);
            for (i, row) in &view.rows {
                if let Content::Rich(content) = &row.content {
                    assert!(content.error.is_none(), "row {i}: {:?}", content.error);
                }
            }
            assert!(view.rows.len() > 10);
            assert_eq!(editor.input.text(), SAMPLE);
        })
        .unwrap();
    if let Some(output) = output {
        capture_diagrams(&mut cx, &output);
        capture_controls(&mut cx, &output);
        capture_selections(&mut cx, &output);
        tables::capture_drag(&mut cx, &output);
        typography::capture_code(&mut cx, &output);
        typography::capture_writing(&mut cx, &output);
        typography::capture_previews(&mut cx, &output);
        resources::capture_resources(&mut cx, &output);
        #[cfg(target_os = "macos")]
        Check::native_image_paste();
    }
    let mut test = Check { cx, window };
    test.exercise();
    Check::find_and_paste();
    Check::image_paste();
    Check::delayed_paste();
    Check::drop_images();
    Check::file_drops();
    Check::find_navigation();
    Check::modes();
    Check::context_menus();
    Check::narrow();
    Check::nested_quotes();
    Check::mapped_folds();
    Check::navigation();
    Check::resources();
    Check::image_states();
    Check::image_viewer();
    Check::controls();
    Check::ordered();
    Check::editing_keys();
    Check::multiple_selections();
    Check::field_notes();
    Check::multiple_pointer();
    Check::multiple_clipboard();
    Check::multiple_cells();
    Check::multiple_wrapped();
    Check::code_copy();
    Check::writing_caret();
    Check::steady_fences();
    Check::steady_previews();
    Check::display_math();
    Check::diagrams();
    Check::preview_boundaries();
    Check::inline_reveal();
    Check::cell_codec();
    Check::tables();
    Check::rectangles();
    Check::grips();
    Check::scroll_grids();
    Check::edge_tables();
    Check::local_grid_edits();
    Check::retained_rectangles();
    Check::cell_actions();
    Check::table_composition();
    Check::long_note();
    println!("Offscreen GPUI editing checks passed");
}

fn capture_selections(cx: &mut HeadlessAppContext, output: &std::path::Path) {
    let source = MULTI_SELECTION;
    let mut session = Session::new("field notes".into(), source);
    session
        .select(
            Revision(0),
            Selection::caret(source.find("M42").unwrap() + 1),
        )
        .unwrap();
    let window = cx
        .open_window(size(px(815.), px(670.)), |w, cx| {
            cx.new(|cx| {
                let editor = PlainTextEditor::markdown(session, None, w, cx);
                editor.focus(w, cx);
                editor
            })
        })
        .unwrap();
    draw(cx, window);
    for key in ["cmd-d", "cmd-shift-l"] {
        window
            .update(cx, |e, w, cx| e.menu_key(key, w, cx))
            .unwrap();
        draw(cx, window);
    }
    for (dark, name) in [(false, "selections.png"), (true, "carets-dark.png")] {
        window
            .update(cx, |e, w, cx| {
                e.set_dark_mode(Some(dark), cx);
                if dark {
                    e.menu_key("right", w, cx);
                }
                let set = e.input.session.selections();
                assert_eq!(set.ranges().len(), source.matches("M42").count());
                assert_eq!(set.all_empty(), dark);
                assert_eq!(e.input.text(), source);
            })
            .unwrap();
        draw(cx, window);
        cx.capture_screenshot(window.into())
            .unwrap()
            .save(output.with_file_name(name))
            .unwrap();
    }
}

fn capture_diagrams(cx: &mut HeadlessAppContext, output: &std::path::Path) {
    let source = r#"# Diagram

A decision with a loop.

## Flow

~~~mermaid
flowchart LR
    A[Check] --> B{Ready?}
    B -->|Yes| C[Done]
    B -->|No| D[Wait]
    D --> A
~~~
"#;
    let mut session = Session::new("diagram".into(), source);
    session
        .select(
            Revision(0),
            Selection::caret(source.find("\n\n").unwrap() + 1),
        )
        .unwrap();
    let window = cx
        .open_window(size(px(860.), px(995.)), |w, cx| {
            cx.new(|cx| PlainTextEditor::markdown(session, None, w, cx))
        })
        .unwrap();
    for dark in [false, true] {
        window
            .update(cx, |editor, _, cx| editor.set_dark_mode(Some(dark), cx))
            .unwrap();
        draw(cx, window);
        draw(cx, window);
        window
            .update(cx, |editor, _, _| {
                let view = editor.viewport.borrow();
                assert!(matches!(&view.rows[&6].content,Content::Rich(r) if r.block_preview()));
            })
            .unwrap();
        let name = if dark {
            "diagram-dark.png"
        } else {
            "diagram.png"
        };
        cx.capture_screenshot(window.into())
            .unwrap()
            .save(output.with_file_name(name))
            .unwrap();
    }
}

struct Check {
    cx: HeadlessAppContext,
    window: WindowHandle<PlainTextEditor>,
}
impl Check {
    fn with<R>(
        &mut self,
        f: impl FnOnce(&mut PlainTextEditor, &mut Window, &mut Context<PlainTextEditor>) -> R,
    ) -> R {
        self.window.update(&mut self.cx, f).unwrap()
    }
    fn frame(&mut self) {
        draw(&mut self.cx, self.window);
        self.with(|e, _, _| {
            assert!(
                e.error.is_empty(),
                "{} at {:?} on {:?}",
                e.error,
                e.input.session.selections(),
                e.input.text()
            );
            for (i, row) in &e.viewport.borrow().rows {
                if let Content::Rich(content) = &row.content {
                    assert!(content.error.is_none(), "row {i}: {:?}", content.error);
                }
            }
        });
    }
    fn key(&mut self, key: &'static str) {
        self.cx
            .update_window(self.window.into(), |_, w, cx| {
                assert!(
                    w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx),
                    "unhandled {key}"
                );
            })
            .unwrap();
        self.frame();
    }
    fn text(&mut self) -> String {
        self.with(|e, _, _| e.input.text())
    }
    fn range(&mut self) -> Range<usize> {
        self.with(|e, _, _| e.input.range())
    }
    fn select(&mut self, anchor: usize, head: usize) {
        self.with(|e, _, cx| {
            e.input.select(anchor, false).unwrap();
            e.input.select(head, true).unwrap();
            e.reveal = true;
            cx.notify();
        });
        self.frame();
    }
    fn point(&mut self, offset: usize) -> Point<Pixels> {
        self.with(|e, _, _| {
            e.viewport
                .borrow()
                .position(TextPoint::new(offset, Affinity::Right))
        })
        .unwrap_or_else(|| panic!("no geometry for {offset}"))
    }
    fn click(&mut self, p: Point<Pixels>) {
        self.click_with(p, Modifiers::default())
    }
    fn click_with(&mut self, p: Point<Pixels>, modifiers: Modifiers) {
        self.click_event(p, modifiers, 1)
    }
    fn click_event(&mut self, p: Point<Pixels>, modifiers: Modifiers, click_count: usize) {
        self.cx
            .update_window(self.window.into(), |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: p,
                        click_count,
                        modifiers,
                        ..Default::default()
                    }),
                    cx,
                );
            })
            .unwrap();
        self.frame();
        self.cx
            .update_window(self.window.into(), |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: p,
                        click_count,
                        modifiers,
                    }),
                    cx,
                );
            })
            .unwrap();
        self.frame();
    }
    fn exercise(&mut self) {
        let start = SAMPLE.find("small").unwrap();
        let p = self.point(start + 2) + point(px(0.), px(8.));
        self.click(p);
        assert_eq!(self.range(), start + 2..start + 2);
        self.key("x");
        assert_eq!(self.text(), SAMPLE.replacen("small", "smxall", 1));
        self.key("cmd-z");
        assert_eq!(self.text(), SAMPLE);
        self.select(start + 5, start);
        self.key("cmd-b");
        assert!(self.text().contains("***small** refractor*"));
        self.key("cmd-z");
        assert_eq!(self.range(), start..start + 5);
        self.key("cmd-shift-z");
        self.key("cmd-z");
        self.key("cmd-/");
        assert!(self.with(|e, _, _| e.is_source_mode()));
        self.key("cmd-/");
        assert_eq!(self.text(), SAMPLE);
        println!("Passed character input, reveal, formatting, history, source toggle");
        let p = self.point(SAMPLE.find("- [ ] Pack").unwrap()) + point(px(8.), px(10.));
        self.click(p);
        assert!(self.text().contains("- [x] Pack"));
        self.key("cmd-z");
        assert_eq!(self.text(), SAMPLE);
        let at = SAMPLE.find("The Moon").unwrap() + 1;
        let p = self.point(at) + point(px(0.), px(11.));
        self.click(p);
        assert_eq!(self.range(), at..at);
        self.key("shift-tab");
        let eighty = SAMPLE.find("80×").unwrap();
        let end = eighty + "80×".len();
        assert_eq!(self.range(), end..end);
        self.key("tab");
        self.key("cmd-a");
        self.key("x");
        assert_eq!(self.cell(2, 2), "x");
        assert_eq!(self.cell(1, 2), "Star fields");
        self.key("cmd-z");
        let last = SAMPLE.find("Planets").unwrap();
        self.select(last, last);
        self.key("tab");
        assert_eq!(self.cell(3, 2), "Planets");
        assert_eq!(self.cell(4, 0), "");
        self.key("cmd-z");
        assert_eq!(self.text(), SAMPLE);
        println!("Passed pointer task toggle, grid hit testing, Tab, final row, undo");
        let formula = SAMPLE.find("$M").unwrap();
        let p = self.point(formula) + point(px(12.), px(10.));
        self.click(p);
        let end = SAMPLE[formula + 1..].find('$').unwrap() + formula + 1;
        assert_eq!(self.range(), formula + 1..end);
        self.key("right");
        assert_eq!(self.range().start, end);
        let heading = SAMPLE.find("Before the next").unwrap();
        let p = self.point(heading) + point(px(-15.), px(14.));
        self.click(p);
        assert!(self.with(|e, _, _| !e.viewport.borrow().rows.contains_key(&7)));
        self.click(p);
        assert!(self.with(|e, _, _| e.viewport.borrow().rows.contains_key(&7)));
        println!("Passed atomic math reveal and heading folding");
        self.select(0, 0);
        self.key("cmd-f");
        for ch in ["p", "l", "a", "n", "e", "t", "s"] {
            self.key(ch)
        }
        self.key("enter");
        assert_eq!(self.range(), last..last + 7);
        self.key("escape");
        assert!(self.with(|e, w, _| e.focus.is_focused(w)));
        self.key("ctrl-cmd-r");
        assert!(self.with(|e, _, _| e.input.session.is_read_only()));
        self.key("ctrl-cmd-r");
        self.select(start, start);
        self.with(|editor, window, cx| {
            editor.replace_and_mark_text_in_range(None, "e\u{301}", Some(2..2), window, cx)
        });
        self.frame();
        assert!(self.with(|e, _, _| e.input.held()));
        self.key("escape");
        assert_eq!(self.text(), SAMPLE);
        println!(
            "Passed find in a table, focus restoration, read-only toggle and composition cancel"
        );
    }
}

fn draw(cx: &mut HeadlessAppContext, window: WindowHandle<PlainTextEditor>) {
    cx.run_until_parked();
    cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))
        .unwrap();
    cx.run_until_parked();
}
impl Check {
    fn new(source: &str, width: f32, height: f32) -> Self {
        let mut cx = HeadlessAppContext::new(Arc::new(gpui_apple::AppleTextSystem::new()));
        let window = cx
            .open_window(size(px(width), px(height)), |w, cx| {
                cx.new(|cx| {
                    let editor = PlainTextEditor::markdown(
                        Session::new("probe".into(), source),
                        None,
                        w,
                        cx,
                    );
                    editor.focus(w, cx);
                    editor
                })
            })
            .unwrap();
        let mut view = Self { cx, window };
        view.frame();
        view
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.drag_with(from, to, Modifiers::default());
    }
    fn drag_with(&mut self, from: Point<Pixels>, to: Point<Pixels>, modifiers: Modifiers) {
        for event in [
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                click_count: 1,
                modifiers,
                ..Default::default()
            }),
            PlatformInput::MouseMove(MouseMoveEvent {
                position: to,
                pressed_button: Some(MouseButton::Left),
                modifiers,
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: to,
                click_count: 1,
                modifiers,
            }),
        ] {
            self.cx
                .update_window(self.window.into(), |_, w, cx| {
                    w.dispatch_event(event, cx);
                })
                .unwrap();
            self.frame();
        }
    }
    fn modes() {
        let mut t = Self::new("- one", 460., 440.);
        t.select(5, 5);
        t.with(|e, _, cx| e.set_mode(EditorMode::PlainText, cx));
        t.key("enter");
        t.set_clipboard("a\tb\r\n**c**");
        t.key("cmd-v");
        assert_eq!(t.text(), "- one\na    b\n**c**");
        t.select(0, 0);
        assert_eq!(t.visible(2), "**c**");
        t.key("ctrl-cmd-r");
        t.key("cmd-z");
        t.key("cmd-v");
        assert_eq!(t.text(), "- one\na    b\n**c**");
        t.key("ctrl-cmd-r");
        t.key("cmd-z");
        assert_eq!(t.text(), "- one\n");
        t.key("cmd-shift-z");
        t.with(|e, _, cx| e.set_mode(EditorMode::Markdown, cx));
        t.select(0, 0);
        assert_eq!(t.visible(2), "c");
        let doc = "top\n\n| A | B |\n| - | - |\n| Alpha | Beta |";
        let mut t = Self::new(doc, 580., 450.);
        let at = doc.find("Alpha").unwrap();
        t.select(at, at);
        t.key("cmd-f");
        t.set_clipboard("Alpha");
        t.key("cmd-v");
        for mode in [
            EditorMode::PlainText,
            EditorMode::Markdown,
            EditorMode::Markdown,
        ] {
            t.with(|e, _, cx| e.set_mode(mode, cx));
            t.frame();
            t.with(|e, _, cx| {
                assert!(e.find_open);
                assert_eq!(e.query.as_ref().unwrap().read(cx).input.text(), "Alpha");
            });
        }
        t.key("enter");
        t.key("escape");
        assert_eq!(t.range(), at..at + 5);
        t.key("y");
        assert_eq!(t.cell(1, 0), "y");
        t.key("cmd-z");
        assert_eq!(t.text(), doc);
        println!(
            "Passed plain text, literal paste, read-only history and Find across mode changes"
        );
    }
    fn navigation() {
        let text =
            "# Index\n\n[Go to note](#more-info) or [[#Index|back]].\n\n## More **info**\n\nBody\n";
        let mut test = Self::new(text, 520., 500.);
        let more = text.find("More").unwrap();
        let cmd = Modifiers {
            platform: true,
            ..Default::default()
        };
        let go = test.point(text.find("Go to").unwrap() + 2) + point(px(0.), px(10.));
        test.drag(go, go + point(px(48.), px(0.)));
        assert!(!test.range().is_empty());
        assert!(test.range().end < more);
        test.select(0, 0);
        test.click(go);
        assert_eq!(test.range(), more..more);
        let back = test.point(text.find("back").unwrap() + 1) + point(px(0.), px(10.));
        test.click_with(back, cmd);
        assert_eq!(test.range(), 2..2);
        test.key("cmd-alt-down");
        assert_eq!(test.range(), more..more);
        test.key("cmd-alt-up");
        assert_eq!(test.range(), 2..2);
        assert_eq!(test.text(), text);
        let table = "top\n\n| A | B |\n| - | - |\n| [Cell](#here) | text |\n\n# Here";
        let mut test = Self::new(table, 520., 480.);
        let at = table.find("Here").unwrap();
        let p = test.point(table.find("Cell").unwrap() + 1) + point(px(1.), px(11.));
        test.mouse(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: p,
            click_count: 1,
            ..Default::default()
        }));
        assert_eq!(test.range(), 0..0);
        test.with(|_, w, cx| w.blur(cx));
        test.frame();
        test.mouse(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: p,
            click_count: 1,
            modifiers: Default::default(),
        }));
        assert_eq!(test.range(), 0..0);
        test.click(p);
        assert_eq!(test.range(), at..at);
        assert_eq!(test.text(), table);
        println!(
            "Passed Markdown, wiki and table links, drag/blur cancellation and keyboard navigation"
        );
    }
    fn visible(&mut self, line: usize) -> String {
        self.with(|e, _, _| {
            let view = e.viewport.borrow();
            let Content::Rich(row) = &view.rows[&line].content else {
                panic!("rich row required")
            };
            row.first_visible_text().to_owned()
        })
    }
    fn preview_boundaries() {
        let text = "Start\n\nTitle\n===\n\nBody\n- \n\n[Jump](#Deep sky)\n\n## Deep sky\n";
        let mut t = Self::new(text, 580., 580.);
        assert_eq!(t.visible(3), "");
        let before = t.with(|e, _, _| e.viewport.borrow().rows[&3].bounds);
        assert!(before.size.height >= px(20.));
        t.click(before.center());
        assert_eq!(t.visible(3), "===");
        assert_eq!(
            t.with(|e, _, _| e.viewport.borrow().rows[&3].bounds),
            before
        );
        t.key("up");
        assert_eq!(t.visible(3), "===");
        t.key("down");
        t.key("down");
        assert_eq!(t.visible(3), "");
        assert_eq!(t.visible(6), "- ");
        assert_eq!(t.visible(8), "\u{fffc}\u{2060}Jump\u{2060}\u{fffc}");
        let p = t.point(text.find("Jump").unwrap() + 1) + point(px(1.), px(10.));
        t.click(p);
        assert_eq!(t.range().start, text.rfind("Deep sky").unwrap());
        let folder = tempfile::tempdir().unwrap();
        image::RgbaImage::from_pixel(100, 50, image::Rgba([24, 114, 94, 255]))
            .save(folder.path().join("night sky.png"))
            .unwrap();
        for path in [
            "night sky.png",
            "night\n sky.png",
            "night\r\nsky.png",
            "night\n> sky.png",
        ] {
            let prefix = if path.contains('>') { "> " } else { "" };
            let src = format!("Top\n\n{prefix}![Sky]({path})\n\nAfter");
            let mut t = Self::new(&src, 530., 540.);
            t.resource_folder(folder.path());
            assert_eq!(t.visible(2), "\u{fffc}", "{src:?}");
            let at = src.find("![Sky]").unwrap();
            let end = src.find(')').unwrap() + 1;
            let after = src.find("After").unwrap();
            let y = t.point(after).y;
            let p = t.point(at) + point(px(8.), px(10.));
            t.click(p);
            t.key("enter");
            assert_eq!(t.range(), at..end);
            assert!(t.visible(2).contains("![Sky]("));
            assert_eq!(t.point(after).y, y, "image reveal moved {src:?}");
            t.key("x");
            assert_eq!(t.text(), format!("Top\n\n{prefix}x\n\nAfter"));
            t.key("cmd-z");
            assert_eq!(t.text(), src);
            t.select(0, 0);
            t.key("cmd-f");
            t.set_clipboard("sky.png");
            t.key("cmd-v");
            assert!(t.visible(2).contains("![Sky]("));
            t.key("escape");
            t.select(0, 0);
            assert_eq!(t.visible(2), "\u{fffc}");
        }
        println!(
            "Passed Setext layout, pending bullets, spaced fragments and multiline image reveal, Find and Undo"
        );
    }

    fn inline_reveal() {
        let text = "Header\n\n**first\nsecond**\n\n![star](star.png)\n\n![[star.png|32]]\n\n![remote](https://example.com/image.jpg)";
        let mut test = Self::new(text, 520., 800.);
        assert_eq!(test.visible(2), "first");
        assert_eq!(test.visible(3), "second");
        let at = text.find("second").unwrap() + 1;
        test.select(at, at);
        assert_eq!(test.visible(2), "**first");
        assert_eq!(test.visible(3), "second**");
        test.select(0, 0);
        assert_eq!(test.visible(2), "first");
        assert_eq!(test.visible(5), "Save to resolve image, star");
        let folder = tempfile::tempdir().unwrap();
        image::RgbaImage::from_pixel(100, 86, image::Rgba([90, 114, 220, 255]))
            .save(folder.path().join("star.png"))
            .unwrap();
        test.resource_folder(folder.path());
        assert_eq!(test.visible(5), "\u{fffc}");
        assert_eq!(test.visible(7), "\u{fffc}");
        assert_eq!(test.visible(9), "Remote image disabled, remote");
        let p = test.point(text.find("![star]").unwrap()) + point(px(12.), px(10.));
        test.click(p);
        assert_eq!(test.range(), 0..0);
        test.key("enter");
        assert_eq!(test.visible(5), "![star](star.png)");
        assert_eq!(&text[test.range()], "![star](star.png)");
        test.select(0, 0);
        test.right_click(p);
        test.key("end");
        test.key("enter");
        assert_eq!(test.text(), text.replace("![star](star.png)", ""));
        test.key("cmd-z");
        test.right_click(p);
        test.key("end");
        test.key("x");
        assert_eq!(
            test.text(),
            text,
            "an open menu must not type through to the note"
        );
        assert!(test.with(|e, _, _| e.menu_visible()));
        test.key("escape");
        test.key("x");
        assert_eq!(test.text(), format!("x{text}"));
        test.key("cmd-z");
        let table = "top\n\n| A | B |\n| - | - |\n| before ![Map](star.png) after | Other |\n\nend";
        let mut cell = Self::new(table, 520., 640.);
        cell.resource_folder(folder.path());
        let p = cell.point(table.find("![Map]").unwrap()) + point(px(10.), px(10.));
        cell.right_click(p);
        cell.key("end");
        cell.key("enter");
        assert_eq!(cell.text(), table.replace("![Map](star.png)", ""));
        cell.key("cmd-z");
        assert_eq!(cell.text(), table);
        assert_eq!(test.text(), text);
        println!("Passed multiline reveal, local Markdown and wiki images and remote fallback");
    }
    fn display_math() {
        for prefix in ["", "> ", "> > "] {
            let source = format!("Body\n\n{prefix}$$\n{prefix}x+1\n{prefix}$$\n\nEnd");
            let mut test = Self::new(&source, 520., 500.);
            let position = test.with(|e, _, _| e.viewport.borrow().rows[&2].bounds.center());
            test.click(position);
            let at = source.find("x+1").unwrap();
            assert_eq!(test.range(), at..at + 3);
            test.key("x");
            assert_eq!(test.text(), source.replace("x+1", "x"));
            test.key("cmd-z");
            assert_eq!(test.text(), source);
            test.select(6, 6);
            test.point(6);
        }
        let source = "Body\n\n**See** $$x+1$$ after $y$";
        let mut t = Self::new(source, 560., 500.);
        let start = source.find("$$").unwrap();
        let end = source.rfind("$$").unwrap() + 2;
        for at in [start, start + 3, end, end + 1] {
            t.select(at, at);
            assert_eq!(t.visible(2).contains("$$x+1$$"), at <= end);
            assert_eq!(t.with(|e,_,_| matches!(&e.viewport.borrow().rows[&2].content, Content::Rich(r) if r.live_preview())), at <= end);
        }
        let mut t = Self::new("Body\n\n$$\n$$\n\nEnd", 520., 500.);
        let p = t.with(|e, _, _| {
            let view = e.viewport.borrow();
            assert!(matches!(&view.rows[&2].content, Content::Rich(r) if r.block_preview()));
            view.rows[&2].bounds.center()
        });
        t.click(p);
        assert_eq!(t.range(), 8..8);
        println!(
            "Passed empty, quoted and inline-positioned display math, boundary previews, click-to-edit and undo"
        );
    }
    fn diagrams() {
        for prefix in ["", "> "] {
            let source = format!(
                "Top\n\n{prefix}~~~MeRmAiD extra\n{prefix}flowchart LR\n{prefix}A[Draft] --> B[Final]\n{prefix}~~~\n\nFin"
            );
            let mut t = Self::new(&source, 660., 560.);
            t.frame();
            let position = t.with(|e, _, _| {
                let view = e.viewport.borrow();
                assert!(matches!(&view.rows[&2].content, Content::Rich(r) if r.block_preview()));
                assert!(matches!(&view.rows[&3].content,Content::Rich(r) if r.block_preview()));
                view.rows[&2].bounds.center()
            });
            t.click(position);
            let at = source.find("flowchart").unwrap();
            assert_eq!(t.range(), at..at);
            assert!(t.visible(3).contains("flowchart LR"));
            t.key("cmd-alt-c");
            assert_eq!(
                t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
                "flowchart LR\nA[Draft] --> B[Final]"
            );
            let label = source.find("Draft").unwrap();
            t.select(label, label + 5);
            t.key("x");
            t.select(0, 0);
            t.frame();
            assert!(t.with(|e,_,_|matches!(&e.viewport.borrow().rows[&2].content, Content::Rich(r) if r.block_preview())));
            t.key("cmd-z");
            assert_eq!(t.text(), source);
            t.select(0, 0);
            t.key("cmd-f");
            t.set_clipboard("Final");
            t.key("cmd-v");
            assert!(t.visible(4).contains("Final"));
            t.key("escape");
            t.key("cmd-/");
            assert!(t.visible(2).contains("MeRmAiD"));
        }
        for source in [
            "top\n\n~~~mermaid\nnot a diagram\n~~~\n",
            "top\n\n~~~mermaid\nflowchart LR\nA-->B",
        ] {
            let mut t = Self::new(source, 660., 560.);
            t.frame();
            assert_eq!(t.visible(3), source.lines().nth(3).unwrap());
        }
        println!(
            "Passed Mermaid background preview, quoted source edit, copy, undo, search and fallback"
        );
    }
    fn code_copy() {
        let text = "Title\r\n\r\n> ~~~rust\r\n>   one\r\n> > two\r\n> ~~~\r\n";
        let mut test = Self::new(text, 520., 500.);
        test.key("ctrl-cmd-r");
        let p = test.with(|editor, _, _| {
            let view = editor.viewport.borrow();
            let row = &view.rows[&2];
            let Content::Rich(content) = &row.content else {
                panic!("expected a rich code row")
            };
            row.bounds.origin + content.copy_bounds().unwrap().center()
        });
        test.click(p);
        assert_eq!(
            test.with(|_, _, cx| cx.read_from_clipboard().and_then(|i| i.text())),
            Some("  one\n> two".to_owned())
        );
        assert_eq!(test.range(), 0..0);
        test.key("ctrl-cmd-r");
        let at = text.find("one").unwrap();
        test.select(at, at);
        test.key("x");
        test.key("cmd-alt-c");
        assert_eq!(
            test.with(|_, _, cx| cx.read_from_clipboard().and_then(|i| i.text())),
            Some("  xone\n> two".to_owned())
        );
        test.key("cmd-z");
        assert_eq!(test.text(), text);
        println!("Passed read-only code copy, quoted code and current-source keyboard copy");
    }
    fn ordered() {
        let text = "1. Parent\n2. Child\n3. Tail";
        let mut test = Self::new(text, 520., 500.);
        let child = text.find("Child").unwrap();
        test.select(child, child);
        test.key("tab");
        assert_eq!(test.text(), "1. Parent\n   1. Child\n2. Tail");
        test.key("shift-tab");
        assert_eq!(test.text(), text);
        test.key("cmd-z");
        test.key("cmd-z");
        assert_eq!(test.text(), text);
        assert_eq!(test.range(), child..child);
        test.select(0, 1);
        test.key("9");
        assert_eq!(test.text(), "9. Parent\n10. Child\n11. Tail");
        test.key("cmd-z");
        test.select(0, 2);
        test.key("x");
        assert_eq!(test.text(), "x Parent\n1. Child\n2. Tail");
        test.key("cmd-z");
        assert_eq!(test.text(), text);
        test.select(child + 5, child + 5);
        test.key("enter");
        assert_eq!(test.text(), "1. Parent\n2. Child\n3. \n4. Tail");
        test.key("cmd-z");
        assert_eq!(test.text(), text);
        println!("Passed ordered list gestures and single-step undo");
    }
    fn narrow() {
        let text = "# Title\n\nStart **bold** and [[Tokyo|東京]] then end\n\n- [ ] Try typing 👩‍👩‍👧‍👦 and e\u{301} and مرحبا here\n\n| A | B |\n| --- | ---: |\n| Wrapped text in a cell with many words | Next |\n| Short | Last |\n\n$$\nx^2\n$$\n";
        let mut test = Self::new(text, 340., 780.);
        for reverse in [false, true] {
            test.select(0, 0);
            let start = text.find("Start").unwrap() + 1;
            let end = text.find("then").unwrap() + 2;
            let offset = point(px(0.), px(10.));
            let (a, b) = (test.point(start) + offset, test.point(end) + offset);
            if reverse {
                test.drag(b, a)
            } else {
                test.drag(a, b)
            }
            let selection = test.with(|editor, _, _| editor.input.session.selection());
            assert_eq!(test.range(), start..end, "drag direction {reverse}");
            assert_eq!(selection.head.offset.0, if reverse { start } else { end });
            assert_eq!(test.text(), text);
            test.key("x");
            test.key("cmd-z");
            assert_eq!(test.range(), start..end);
        }
        let family = "👩‍👩‍👧‍👦";
        let end = text.find(family).unwrap() + family.len();
        test.select(end, end);
        test.key("backspace");
        assert_eq!(test.text(), text.replace(family, ""));
        test.key("cmd-z");
        let at = text.find("Wrapped").unwrap();
        let other = text.find("Short").unwrap();
        test.select(at, at);
        test.key("down");
        assert!(test.range().start > at && test.range().start < other);
        for _ in 0..10 {
            if test.range().start >= other {
                break;
            }
            test.key("down");
        }
        assert_eq!(test.range().start, other + "Short".len());
        test.key("up");
        assert!(test.range().start > at && test.range().start < other);
        test.key("cmd-/");
        test.key("cmd-/");
        assert_eq!(test.text(), text);
        println!(
            "Passed both drag directions over hidden markers, graphemes and wrapped cell navigation"
        );
    }

    fn set_clipboard(&mut self, text: &str) {
        self.with(|_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
    }
    fn find_and_paste() {
        let source = "top\n\n| A | B |\n| - | - |\n| Cat | Dog |\n\nmiddle\n\nX | Y\n--- | ---\nRed | Blue\n\nDog";
        let mut test = Self::new(source, 850., 660.);
        let first = source.find("Dog").unwrap();
        let last = source.rfind("Dog").unwrap();
        assert_eq!(test.visible(4), "Cat");
        test.key("cmd-f");
        test.set_clipboard("Dog");
        test.key("cmd-v");
        assert_eq!(test.visible(4), "| Cat | Dog |");
        assert_eq!(test.visible(10), "Red");
        test.key("enter");
        assert_eq!(test.range(), first..first + 3);
        test.key("cmd-g");
        assert_eq!(test.range(), last..last + 3);
        test.key("shift-f3");
        assert_eq!(test.range(), first..first + 3);
        test.key("escape");
        assert!(test.with(|e, _, _| e.find.ranges.is_empty()));
        assert_eq!(test.visible(4), "Cat");
        assert_eq!(test.range(), first..first + 3);
        let web = "https://example.test/a_(b)?x=1&z=2";
        test.set_clipboard(web);
        test.key("cmd-v");
        assert_eq!(
            test.cell(1, 1),
            "[Dog](<https://example.test/a_(b)?x=1\\&z=2>)"
        );
        test.key("cmd-z");
        test.key("cmd-shift-v");
        assert_eq!(test.cell(1, 1), web);
        test.key("cmd-z");
        test.key("cmd-f");
        test.key("cmd-a");
        let value = "🍎".repeat(2049);
        test.set_clipboard(&value);
        test.key("cmd-v");
        test.key("enter");
        test.key("f3");
        assert!(test.with(|e, _, cx| e.find_over_limit
            && e.find.ranges.is_empty()
            && e.query.as_ref().unwrap().read(cx).input.text() == value));
        assert_eq!(test.range(), first..first + 3);
        test.key("cmd-a");
        test.set_clipboard("Blue");
        test.key("cmd-v");
        test.key("enter");
        test.key("escape");
        let at = source.find("Blue").unwrap();
        assert_eq!(test.range(), at..at + 4);
        assert_eq!(test.text(), source);
        println!(
            "Passed search reveal, F3, Cmd-G, UTF-16 limit, recovery, URL and plain paste in a table"
        );
    }

    fn long_note() {
        let source = (0..1800)
            .map(|i| {
                format!("## Weekly note {i}\n\n- [ ] Read **chapter** {i} and [[links|notes]]\n\n")
            })
            .collect::<String>();
        let mut test = Self::new(&source, 600., 430.);
        assert!(test.with(|e, _, _| e.viewport.borrow().rows.len() < 60));
        let offset = source.rfind("Read").unwrap() + 2;
        test.select(offset, offset);
        assert!(test.point(offset).y < px(430.));
        test.key("x");
        assert_eq!(test.text().len(), source.len() + 1);
        test.key("cmd-z");
        assert_eq!(test.text(), source);
        test.key("cmd-up");
        assert_eq!(test.range(), 0..0);
        assert!(test.with(|e, _, _| e.viewport.borrow().rows.len() < 60));
        println!(
            "Passed long-note reveal and undo over {} source bytes",
            source.len()
        );
        let source = "iiiWWW\n".repeat(41000);
        let mut test = Self::new(&source, 600., 430.);
        assert!(test.with(|e, _, _| e.is_source_mode()));
        let narrow = test.point(3).x - test.point(0).x;
        let wide = test.point(6).x - test.point(3).x;
        assert!((narrow - wide).abs() < px(0.1));
        test.key("x");
        assert_eq!(test.text().len(), source.len() + 1);
        test.key("cmd-z");
        assert_eq!(test.text(), source);
        println!("Passed large document source fallback");
    }
}

impl Check {
    fn cell(&mut self, row: usize, col: usize) -> String {
        self.with(|e, _, _| {
            let doc = crate::markdown::Markdown::parse(&e.input.session.snapshot());
            let table = doc
                .tables
                .first()
                .unwrap_or_else(|| panic!("missing table in {:?}", doc.source));
            let line = table.lines.start + row + usize::from(row > 0);
            crate::markdown::table::decode(&doc.source[table.content(&doc, line, col)])
        })
    }

    fn tables() {
        for source in ["|A|B|\n|-|-|\n|Cat|Dog|", "A | B\n:---|---:\nCat | Dog"] {
            for (key, cell, above) in [("up", "A", true), ("down", "Dog", false)] {
                let mut t = Self::new(source, 550., 420.);
                let at = source.find(cell).unwrap();
                t.select(at, at);
                t.key(key);
                let caret = if above { 0 } else { source.len() };
                assert_eq!(t.range(), caret..caret);
                assert_eq!(t.text(), source);
                t.point(caret);
                for k in ["n", "o", "t", "e"] {
                    t.key(k);
                }
                assert_eq!(
                    t.text(),
                    if above {
                        format!("note\n\n{source}")
                    } else {
                        format!("{source}\n\nnote")
                    }
                );
                t.key("cmd-z");
                assert_eq!(t.text(), source);
            }
            let mut t = Self::new(source, 550., 420.);
            let at = source.find("Cat").unwrap();
            t.select(at, at);
            t.key("tab");
            assert_eq!(t.text(), source);
            t.key("cmd-a");
            for k in ["f", "o", "x"] {
                t.key(k);
            }
            assert_eq!(t.cell(1, 1), "fox");
            assert_eq!(t.cell(1, 0), "Cat");
            let first = t.text();
            t.key("tab");
            let added = t.text();
            t.key("z");
            assert_eq!(t.cell(2, 0), "z");
            let last = t.text();
            for before in [&added, &first, &source.to_owned()] {
                t.key("cmd-z");
                assert_eq!(&t.text(), before);
            }
            for after in [&first, &added, &last] {
                t.key("cmd-shift-z");
                assert_eq!(&t.text(), after);
            }
            t.key("y");
            assert_eq!(t.cell(2, 0), "zy");
        }
        println!(
            "Passed compact and borderless grid edits, table-edge paragraphs, grouped undo and redo across Tab"
        );
    }

    fn cell_codec() {
        let src = "| A | B |\n| --- | --- |\n| a\\|b<br>c | `ab` |\n";
        let mut test = Self::new(src, 540., 420.);
        let at = src.find("\\|").unwrap();
        test.select(at, at);
        let y = test.point(at).y;
        let other = src.find("<br>").unwrap() + 4;
        assert!(test.point(other).y > y, "decoded break did not wrap");
        test.key("right");
        assert_eq!(test.range(), at + 2..at + 2);
        test.key("backspace");
        assert_eq!(test.cell(1, 0), "ab\nc");
        test.key("cmd-z");
        assert_eq!(test.range(), at + 2..at + 2);
        test.key("right");
        test.key("right");
        assert_eq!(test.range(), other..other);
        test.key("backspace");
        assert_eq!(test.cell(1, 0), "a|bc");
        test.key("cmd-z");
        test.key("cmd-a");
        test.key("cmd-c");
        let text = test.with(|_, _, cx| cx.read_from_clipboard().and_then(|i| i.text()));
        assert_eq!(text, Some("a|b\nc".into()));
        let code = src.find("`ab`").unwrap() + 2;
        test.select(code, code);
        test.key("shift-enter");
        assert!(test.text().contains("`a<br data-obim-code=\"newline\">b`"));
        test.key("cmd-z");
        test.select(other + 1, other + 1);
        test.key("space");
        test.key("x");
        assert!(test.text().contains("c x |"));
        println!(
            "Passed decoded line breaks, escaped pipes, copy, deletion and code-cell soft break"
        );
    }
}

/// Optional local diagnostic, including parse, layout and GPUI test paint.
/// Excludes Metal and the OS compositor.
fn profile() {
    use std::time::Instant;
    let sample = "## Study sheet\n\nA calm **morning** on the river. [[Lab|Notes]] and `let x = 0`.\n\n- [ ] Check the lens\n- [x] Focus\n\n| A | B |\n| --- | ---: |\n| 2 | 4 |\n\n";
    for repeats in [60, 600, 3000, 3500] {
        let text = sample.repeat(repeats);
        let mut test = Check::new(&text, 820., 720.);
        assert!(!test.with(|e, _, _| e.is_source_mode()));
        let mut parse = Vec::new();
        let mut draw = Vec::new();
        let mut move_time = Vec::new();
        let mut typing = Vec::new();
        for _ in 0..15 {
            let snapshot = test.with(|editor, _, _| editor.input.session.snapshot());
            let start = Instant::now();
            let doc = crate::markdown::Markdown::parse(&snapshot);
            parse.push(start.elapsed().as_micros());
            std::hint::black_box(doc);
            let start = Instant::now();
            test.frame();
            draw.push(start.elapsed().as_micros());
            let start = Instant::now();
            test.key("x");
            typing.push(start.elapsed().as_micros());
            let start = Instant::now();
            test.key("left");
            move_time.push(start.elapsed().as_micros());
            test.key("right");
        }
        let median = |mut v: Vec<u128>| {
            v.sort_unstable();
            v[v.len() / 2]
        };
        println!(
            "{} bytes, {} lines, median μs over 15 runs | parse {} | redraw {} | move {} | edit {}",
            text.len(),
            text.lines().count(),
            median(parse),
            median(draw),
            median(move_time),
            median(typing)
        );
    }
    for count in [10, 100, 1000] {
        let text = "track **Saturn** in the field\n".repeat(count);
        let mut test = Check::new(&text, 820., 720.);
        let mut select = Vec::new();
        let mut edit = Vec::new();
        let mut undo = Vec::new();
        let at = text.find("Saturn").unwrap();
        for _ in 0..15 {
            test.select(at, at + 6);
            let start = Instant::now();
            test.key("cmd-shift-l");
            select.push(start.elapsed().as_micros());
            assert_eq!(test.selections().ranges().len(), count);
            let start = Instant::now();
            test.key("x");
            edit.push(start.elapsed().as_micros());
            assert_eq!(test.text(), text.replace("Saturn", "x"));
            let start = Instant::now();
            test.key("cmd-z");
            undo.push(start.elapsed().as_micros());
            assert_eq!(test.text(), text);
        }
        let median = |mut v: Vec<u128>| {
            v.sort_unstable();
            v[v.len() / 2]
        };
        println!(
            "{count} simultaneous selections, median μs over 15 runs | select all matches {} | edit {} | undo {}",
            median(select),
            median(edit),
            median(undo)
        );
    }
}

impl Check {
    fn state(&mut self) -> (String, SelectionSet) {
        self.with(|e, _, _| (e.input.text(), e.input.session.selections().clone()))
    }
    /// Deterministic mixed editing through GPUI with a fresh selection per
    /// gesture. Carry one in three edits forward into the next input.
    fn sweep(multiple: bool) {
        let mut seed = 55u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 4) as usize % n
        };
        let originals = [
            SAMPLE,
            "# 你好 🌱\r\n\r\nA **word** and *others* [[doc|label]]\r\n- [ ] café\r\n- [x] e\u{301}🌙\r\n\r\n> [!NOTE]\r\n> $$\r\n> x^2\r\n> $$\r\n\r\n~~~rust\r\nlet f=4;\r\n~~~\r\n",
            "Title\n=====\n\n| key | value | count |\n| :-- | --: |---|\n| **café** | ~~a\\|b~~<br>行 | \x60x\x60 |\n| 👩‍👩‍👧‍👦   | \x60<br>\x60 | $x^2$ |\n\n# End\n",
            "## Tasks\n\n1. First\n2. Next\n   1. Sub\n   2. Child\n3. Last\n\n> 1. Work\n> 2. [ ] TODO\n\nשלום هنا\n\n---\n\n[[missing]] and [broken](http\n",
            MATH_AND_DIAGRAM,
            "# Review\n\n[[Paper.pdf#page=5&annotation=8R|Study]] and [Notes](<read me.md#test>)\n\nCompare $a+\\frac{b}{c}$ and $$a+b$$ with $x^2$.\n\n![A](one\n two.png) ![[file.png|75]]\n\n> ~~~mermaid\n> graph LR\n> A --> B\n> ~~~\n",
        ];
        let keys = [
            "x",
            "y",
            "z",
            "space",
            "cmd-b",
            "cmd-i",
            "cmd-e",
            "cmd-k",
            "cmd-shift-e",
            "cmd-shift-t",
            "cmd-shift-m",
            "cmd-2",
            "cmd-shift-7",
            "cmd-shift-8",
            "cmd-shift-9",
            "cmd-enter",
            "backspace",
            "delete",
            "enter",
            "shift-enter",
            "tab",
            "shift-tab",
            "cmd-/",
            "left",
            "right",
            "up",
            "down",
            "shift-up",
            "shift-down",
            "cmd-left",
            "cmd-right",
            "cmd-alt-up",
            "cmd-alt-down",
        ];
        let mut changed = 0usize;
        let mut trials = 0usize;
        for pass in 0..(24 * originals.len()) {
            let mut test = Self::new(
                originals[pass % originals.len()],
                [333., 463., 640., 910.][(pass / originals.len()) % 4],
                590.,
            );
            for step in 0..175 {
                let before = test.text();
                let points: Vec<_> = before
                    .grapheme_indices(true)
                    .map(|p| p.0)
                    .chain([before.len()])
                    .collect();
                let a = next(points.len());
                let b = if step % 4 == 0 {
                    next(points.len())
                } else if step % 5 == 0 {
                    a.saturating_sub(next(18))
                } else {
                    a
                };
                let mut sel: SelectionSet = Selection::range(points[a], points[b]).into();
                if multiple {
                    for _ in 0..2 + next(4) {
                        let at = next(points.len());
                        let head = if next(3) == 0 {
                            at.saturating_sub(next(8))
                        } else {
                            at
                        };
                        sel = sel.add(Selection::range(points[at], points[head]), next(2) == 0);
                    }
                    test.with(|e, _, cx| {
                        e.input
                            .session
                            .select_many(e.input.session.snapshot().revision, sel.clone())
                            .unwrap();
                        e.reveal = true;
                        cx.notify();
                    });
                    test.frame();
                } else {
                    test.select(points[a], points[b]);
                }
                let additional = [
                    "cmd-d",
                    "cmd-shift-l",
                    "ctrl-alt-down",
                    "ctrl-alt-up",
                    "cmd-x",
                    "cmd-v",
                    "cmd-shift-v",
                    "ctrl-l",
                    "alt-down",
                    "alt-shift-up",
                    "cmd-shift-k",
                    "alt-backspace",
                    "cmd-backspace",
                    "ctrl-t",
                    "ctrl-o",
                    "cmd-shift-enter",
                    "alt-left",
                    "alt-shift-right",
                    "escape",
                ];
                let k = if multiple && step % 3 == 0 {
                    additional[next(additional.len())]
                } else {
                    keys[next(keys.len())]
                };
                if matches!(k, "cmd-v" | "cmd-shift-v") {
                    test.set_clipboard("a|b\n🪴");
                }
                test.key(k);
                let (after, s2) = test.state();
                assert!(
                    s2.ranges()
                        .iter()
                        .all(|s| after.is_char_boundary(s.anchor.offset.0)
                            && after.is_char_boundary(s.head.offset.0))
                );
                if after != before {
                    changed += 1;
                    test.key("cmd-z");
                    assert_eq!(test.state(), (before, sel), "undo {pass}-{step} {k}");
                    test.key("cmd-shift-z");
                    assert_eq!(test.state(), (after, s2), "redo {pass}-{step} {k}");
                    if step % 3 != 0 {
                        test.key("cmd-z");
                    }
                }
                trials += 1;
            }
        }
        println!(
            "GPUI {} sweep: {trials} gestures, {changed} text changes with exact undo/redo including directional selections and primary index. All passed.",
            if multiple {
                "multiple-selection"
            } else {
                "single-selection"
            }
        );
    }
}

impl Check {
    fn mouse(&mut self, event: PlatformInput) {
        self.cx
            .update_window(self.window.into(), |_, w, cx| {
                w.dispatch_event(event, cx);
            })
            .unwrap();
        self.frame();
    }
    fn right_click(&mut self, p: Point<Pixels>) {
        self.mouse(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Right,
            position: p,
            click_count: 1,
            ..Default::default()
        }));
        self.mouse(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Right,
            position: p,
            click_count: 1,
            modifiers: Default::default(),
        }));
    }
    fn controls() {
        for (src, selected) in [
            ("> [!tip]\n> Help", "[!tip]"),
            ("$x+1$", "x+1"),
            ("***", ""),
        ] {
            let text = format!("Intro\n\n{src}\n\nend");
            let mut t = Self::new(&text, 520., 460.);
            t.key("f6");
            t.key("space");
            let r = t.range();
            assert!(r.start >= 7, "{text}");
            assert_eq!(&text[r], selected);
            assert_eq!(t.text(), text);
        }
        let source = "top\n\n- [ ] task";
        let mut t = Self::new(source, 520., 460.);
        for k in ["f6", "space"] {
            t.key(k);
        }
        assert_eq!(t.text(), "top\n\n- [x] task");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        for k in ["ctrl-cmd-r", "f6", "space"] {
            t.key(k);
        }
        assert_eq!(t.text(), source);
        let source = "top\n\n| A | B |\n| - | - |\n| Cat | Dog |\n| Sun | Moon |\n\nend";
        let mut t = Self::new(source, 520., 460.);
        for k in [
            "f6",
            "tab",
            "tab",
            "tab",
            "tab",
            "shift-tab",
            "enter",
            "end",
            "escape",
        ] {
            t.key(k);
        }
        assert_eq!(t.text(), source);
        for k in ["space", "end", "enter"] {
            t.key(k);
        }
        assert!(!t.text().contains("Cat"));
        assert_eq!(t.cell(1, 1), "Moon");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        t.select(0, 0);
        for k in ["f6", "enter", "end", "enter"] {
            t.key(k);
        }
        assert_eq!(t.cell(1, 0), "Dog");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        let at = source.find("Sun").unwrap();
        t.select(at, at);
        for k in ["shift-f10", "end", "up", "up", "enter", "end", "enter"] {
            t.key(k);
        }
        assert_eq!(t.cell(1, 1), "Dog");
        assert!(!t.text().contains("Sun"));
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        println!(
            "Passed keyboard callout, equation, divider, task, row and column controls, menu cancellation, read-only and undo"
        );
    }
}

impl Check {
    fn table_composition() {
        for (result, unmark) in [
            ("日本", false),
            ("日本", true),
            ("文|🍎", false),
            ("文\n🍐", true),
        ] {
            let source = "🍁\n\n|A|B|\n|-|-|\n|Cat|Dog|\n\nend";
            let mut t = Self::new(source, 550., 520.);
            let at = source.find("Cat").unwrap();
            t.select(at + 3, at);
            for s in ["nihon", result] {
                let end = s.encode_utf16().count();
                t.with(|e, w, cx| e.replace_and_mark_text_in_range(None, s, Some(end..end), w, cx));
                t.frame();
                assert!(t.with(|e, _, _| e.input.held()));
                assert_eq!(t.text(), source.replace("Cat", s));
            }
            t.with(|e, w, cx| {
                if unmark {
                    e.unmark_text(w, cx)
                } else {
                    let range = e.marked_text_range(w, cx);
                    e.replace_text_in_range(range, result, w, cx)
                }
                assert!(!e.input.held());
            });
            t.frame();
            assert_eq!(t.cell(1, 0), result);
            assert_eq!(t.cell(1, 1), "Dog");
            let committed = t.text();
            t.key("tab");
            assert_eq!(t.range().start, committed.find("Dog").unwrap() + 3);
            t.key("cmd-z");
            assert_eq!(t.text(), source);
            assert_eq!(t.range(), at..at + 3);
            t.key("cmd-shift-z");
            assert_eq!(t.text(), committed);
            t.with(|e, w, cx| e.replace_and_mark_text_in_range(None, "候補|", None, w, cx));
            t.frame();
            t.key("escape");
            assert_eq!(t.text(), committed);
            t.key("cmd-z");
            assert_eq!(t.text(), source);
        }
        println!(
            "Passed table composition updates, commit, unmark, cancel, Tab and undo for Japanese, emoji, pipes and breaks"
        );
    }
}

impl Check {
    fn editing_keys() {
        for eol in ["\n", "\r\n"] {
            let source = ["café", "two words", "three"].join(eol);
            let mut t = Self::new(&source, 530., 380.);
            let start = source.find("two").unwrap();
            let at = start + 2;
            t.select(at, at);
            t.key("cmd-c");
            assert_eq!(t.text(), source);
            t.key("cmd-v");
            assert_eq!(
                t.text(),
                ["café", "two words", "two words", "three"].join(eol)
            );
            let head = at + 9 + eol.len();
            assert_eq!(t.range(), head..head);
            t.key("cmd-z");
            assert_eq!(t.range(), at..at);
            t.key("cmd-x");
            assert_eq!(t.text(), ["café", "three"].join(eol));
            t.key("cmd-v");
            assert_eq!(t.text(), source);
            t.key("ctrl-a");
            assert_eq!(
                t.range(),
                source.find("three").unwrap()..source.find("three").unwrap()
            );
            t.key("ctrl-p");
            t.key("ctrl-e");
            assert_eq!(t.range(), start + 9..start + 9);
            t.key("alt-backspace");
            assert_eq!(t.text(), ["café", "two ", "three"].join(eol));
            t.key("cmd-z");
            t.key("alt-up");
            assert_eq!(t.text(), ["two words", "café", "three"].join(eol));
            t.key("cmd-z");
            t.key("alt-shift-down");
            assert_eq!(
                t.text(),
                ["café", "two words", "two words", "three"].join(eol)
            );
            t.key("cmd-z");
            t.key("cmd-enter");
            assert_eq!(t.text(), ["café", "two words", "", "three"].join(eol));
            t.key("cmd-z");
            t.select(at, at);
            t.key("ctrl-k");
            assert_eq!(t.text(), ["café", "tw", "three"].join(eol));
            t.key("cmd-z");
            assert_eq!(t.text(), source);
        }
        let source = "- [ ] Task";
        let mut t = Self::new(source, 520., 420.);
        t.key("cmd-shift-enter");
        assert_eq!(t.text(), "- [x] Task");
        t.key("ctrl-cmd-r");
        for key in [
            "cmd-z",
            "cmd-shift-z",
            "cmd-x",
            "cmd-v",
            "cmd-enter",
            "backspace",
            "cmd-b",
        ] {
            t.key(key);
            assert_eq!(t.text(), "- [x] Task");
        }
        t.key("ctrl-cmd-r");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        let lines = "This is a Test\n".repeat(120);
        let mut t = Self::new(&lines, 460., 320.);
        t.key("pagedown");
        assert!(t.range().start > 100);
        t.key("pageup");
        assert!(t.range().start < 30);
        println!(
            "Passed line copy, cut, paste, movement, duplication, deletion, blank line and page navigation, CRLF and read-only history"
        );
    }
}

fn capture_note(
    cx: &mut HeadlessAppContext,
    source: &str,
    width: f32,
    height: f32,
    dark: bool,
) -> WindowHandle<PlainTextEditor> {
    let handle = cx
        .open_window(size(px(width), px(height)), |w, cx| {
            cx.new(|cx| {
                let mut editor =
                    PlainTextEditor::markdown(Session::new("example".into(), source), None, w, cx);
                editor.set_dark_mode(Some(dark), cx);
                editor.focus(w, cx);
                editor
            })
        })
        .unwrap();
    draw(cx, handle);
    handle
}

fn capture_controls(cx: &mut HeadlessAppContext, output: &std::path::Path) {
    for (name, width, height, dark, source, keys) in [
        (
            "find.png",
            355.,
            430.,
            true,
            "# Moonrise\n\nThe **Moon** climbs above the ridge at dusk.\n\n## Field kit\n\n- [x] Binoculars\n- [ ] Moon atlas\n- [ ] Camera\n\n> Look to the east.",
            &["cmd-f", "m", "o", "o", "n", "enter"][..],
        ),
        (
            "table-options.png",
            630.,
            460.,
            false,
            "Time and location\n\n| Time | Meteors | Sky conditions |\n| :--- | ---: | :--- |\n| 00:00 | 8 | Thin cloud |\n| 00:30 | 14 | Clear |\n| 01:00 | 12 | Clear |\n\n## Notes\n\nThe temperature is falling. Keep the spare battery in a warm pocket.",
            &["f6", "tab", "tab", "tab", "tab", "enter", "down"][..],
        ),
        (
            "editor-menu.png",
            740.,
            470.,
            false,
            "# A night at the observatory\n\nCheck the telescope before the group arrives.\n\n## Equipment\n\n- [x] Tripod\n- [ ] Camera\n- [ ] Lens cloth\n\n> The last train leaves at midnight.",
            &[
                "down",
                "down",
                "alt-shift-right",
                "shift-f10",
                "end",
                "up",
                "right",
            ][..],
        ),
    ] {
        let handle = capture_note(cx, source, width, height, dark);
        for key in keys {
            cx.update_window(handle.into(), |_, w, cx| {
                assert!(w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx));
            })
            .unwrap();
            draw(cx, handle);
        }
        draw(cx, handle);
        cx.capture_screenshot(handle.into())
            .unwrap()
            .save(output.with_file_name(name))
            .unwrap();
    }
}

impl Check {
    fn find_navigation() {
        let mut t = Self::new("aaa baaaa", 355., 430.);
        for k in ["cmd-f", "a", "a", "shift-enter"] {
            t.key(k);
        }
        assert_eq!(t.range(), 7..9);
        t.key("shift-f3");
        assert_eq!(t.range(), 5..7);
        t.key("cmd-shift-g");
        assert_eq!(t.range(), 0..2);
        t.click(point(px(62.), px(59.)));
        assert_eq!(t.range(), 5..7);
        t.click(point(px(32.), px(59.)));
        assert_eq!(t.range(), 0..2);
        t.with(|e, w, cx| e.focus(w, cx));
        t.frame();
        t.key("cmd-g");
        assert_eq!(t.range(), 5..7);
        t.key("escape");
        t.key("x");
        assert_eq!(t.text(), "aaa bxaa");

        let source = format!("# Title\n\n{}Title", "Line\n".repeat(90));
        let mut t = Self::new(&source, 355., 430.);
        t.select(10, 10);
        t.key("cmd-f");
        t.set_clipboard("Title");
        t.key("cmd-v");
        for at in [
            source.rfind("Title").unwrap(),
            source.find("Title").unwrap(),
        ] {
            t.key("enter");
            assert_eq!(t.range(), at..at + 5);
            let p = t.point(at + 1) + point(px(0.), px(7.));
            assert!(
                t.with(|e, _, _| e.viewport.borrow().bounds.unwrap().contains(&p)),
                "{p:?}"
            );
            assert!(p.y >= px(78.));
        }
        t.key("escape");
        assert_eq!(t.text(), source);
        let mut t = Self::new("日本 is here, 日本 is there", 355., 430.);
        t.key("cmd-f");
        for text in ["nihon", "日本"] {
            t.with(|e, w, cx| {
                e.query.as_ref().unwrap().update(cx, |q, cx| {
                    q.replace_and_mark_text_in_range(None, text, None, w, cx)
                });
            });
            t.frame();
            assert!(t.with(|e, _, _| e.find.ranges.is_empty()));
        }
        t.with(|e, w, cx| {
            e.query
                .as_ref()
                .unwrap()
                .update(cx, |q, cx| q.replace_text_in_range(None, "日本", w, cx))
        });
        t.frame();
        assert_eq!(t.with(|e, _, _| e.find.ranges.len()), 2);
        t.key("enter");
        assert_eq!(t.range(), 0..6);
        t.key("escape");
        assert_eq!(t.text(), "日本 is here, 日本 is there");
        println!(
            "Passed search buttons, result wrap, overlapping candidates, query composition and narrow-pane first/last visibility"
        );
    }
}

impl Check {
    fn nested_quotes() {
        let src = "Top\n\n> [!note] Project decision\n> Remember the relationship and continue the thought on a new visual line.\n> > Nested\n> > > Three\n> > > > Four\n> > > > > Deep\n> - [ ] Follow up\n\n>Compact";
        let mut t = Self::new(src, 355., 620.);
        let at = |s: &str| src.find(s).unwrap();
        assert_eq!(t.visible(2), "Note Project decision");
        // Nesting is shown by indentation within a shared surface.
        let origin = f32::from(t.point(0).x);
        for (text, depth) in [
            ("[!note]", 1),
            ("Remember", 1),
            ("Nested", 2),
            ("Three", 3),
            ("Four", 4),
            ("Deep", 4),
            ("- [ ]", 1),
            ("Compact", 1),
        ] {
            let x = f32::from(t.point(at(text)).x);
            let expected = origin + 15. + (depth - 1) as f32 * 6.75;
            assert!(
                (x - expected).abs() <= 0.5,
                "{text} at {x}, expected {expected}"
            );
        }
        let x = |t: &mut Self, word: &str| t.point(at(word)).x;
        assert_eq!(x(&mut t, "[!note]"), x(&mut t, "Remember"));
        assert_eq!(x(&mut t, "Four"), x(&mut t, "Deep"));
        assert_eq!(x(&mut t, "Remember"), x(&mut t, "Compact"));
        t.select(at("> Remember"), at("> Remember"));
        assert!(t.visible(3).starts_with("> "));
        t.key("delete");
        assert_eq!(t.text(), src.replace("> Remember", " Remember"));
        t.key("cmd-z");
        assert_eq!(t.text(), src);
        for prefix in ["- ", "1. ", "- [ ] ", "> - [ ] "] {
            let text = format!(
                "Top\n\n{prefix}Begin this long line with a series of words then carry on across several more visual rows."
            );
            let mut t = Self::new(&text, 300., 500.);
            let start = text.find("Begin").unwrap();
            let origin = t.point(start);
            let wrap = (start + 1..text.len())
                .map(|at| t.point(at))
                .find(|p| p.y > origin.y)
                .unwrap();
            assert!(
                (origin.x - wrap.x).abs() < px(1.),
                "{prefix:?} {origin:?} {wrap:?}"
            );
        }
        println!(
            "Passed nested quote indentation, callout and compact quote alignment, quoted task and list wrapping at narrow widths"
        );
    }

    fn mapped_folds() {
        for primary in [0, 1] {
            let source = "# Intro\nhidden body\n# Next\nlast line";
            let mut t = Self::new(source, 500., 380.);
            let last = Selection::range(source.len(), source.len() - 4);
            let initial = SelectionSet::new(
                vec![Selection::caret(source.find("body").unwrap()), last],
                primary,
            )
            .unwrap();
            t.with(|e, _, cx| {
                e.input.session.select_many(Revision(0), initial).unwrap();
                cx.notify();
            });
            t.frame();
            // Click the first heading's fold toggle independently of the primary.
            let p = t.point(2);
            t.click(point(px(13.), p.y + px(14.)));
            assert_eq!(
                t.selections(),
                SelectionSet::new(vec![Selection::caret(7), last], primary).unwrap()
            );
            assert!(!t.with(|e, _, _| e.viewport.borrow().rows.contains_key(&1)));
        }
        let src = "Top\n\n# Intro\nhidden body\n# Next\nlast line";
        let mut t = Self::new(src, 360., 420.);
        let at = src.find("body").unwrap();
        t.select(at, at);
        t.key("f6");
        t.key("enter");
        assert!(!t.with(|e, _, _| e.viewport.borrow().rows.contains_key(&3)));
        assert_eq!(t.range().start, src.find("Intro").unwrap() + 5);
        t.select(0, 0);
        t.key("enter");
        assert!(!t.with(|e, _, _| e.viewport.borrow().rows.contains_key(&4)));
        t.key("cmd-z");
        assert!(!t.with(|e, _, _| e.viewport.borrow().rows.contains_key(&3)));
        t.select(at, at);
        t.point(at);
        assert!(t.with(|e, _, _| e.viewport.borrow().rows.contains_key(&3)));
        assert_eq!(t.text(), src);
        println!("Passed fold relocation across text edits, undo and caret navigation");
    }
}

impl Check {
    fn rectangles() {
        let source = "top\n\n| A | B | C |\n| - | - | - |\n| Cat | Dog | Elmo |\n| Sun | Moon | Earth |\n\nend";
        let mut t = Self::new(source, 610., 420.);
        let at = source.find("Cat").unwrap();
        let other = source.find("Moon").unwrap();
        t.select(at + 3, at + 3);
        t.key("shift-right");
        t.key("shift-down");
        assert_eq!(t.range().start, other + 4);
        t.key("cmd-c");
        let text = t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap());
        assert_eq!(text, "| Cat | Dog  |\n| --- | ---- |\n| Sun | Moon |");
        t.key("backspace");
        for i in 1..=2 {
            for c in 0..=1 {
                assert_eq!(t.cell(i, c), "");
            }
        }
        assert_eq!(t.cell(1, 2), "Elmo");
        assert_eq!(t.cell(2, 2), "Earth");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        let delta = point(px(1.), px(10.));
        let p = t.point(at + 1) + delta;
        let q = t.point(other + 2) + delta;
        t.drag(q, p);
        t.set_clipboard("a|b");
        t.key("cmd-v");
        for i in 1..=2 {
            for c in 0..=1 {
                assert_eq!(t.cell(i, c), "a|b");
            }
        }
        assert_eq!(t.cell(1, 2), "Elmo");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        t.drag(p, q);
        t.key("cmd-x");
        assert_eq!(t.cell(2, 1), "");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        t.select(at + 1, at + 1);
        t.key("up");
        assert_eq!(t.range().start, source.find(" A ").unwrap() + 2);
        t.key("down");
        assert_eq!(t.range().start, at + 3);
        t.key("right");
        assert_eq!(t.range().start, source.find("Dog").unwrap());
        t.key("left");
        assert_eq!(t.range().start, at + 3);
        for (marker, key, expected) in [
            ("A", "shift-tab", 4),
            ("A", "left", 4),
            ("Earth", "right", source.find("\n\nend").unwrap() + 1),
        ] {
            let at = source.find(marker).unwrap() + if key == "right" { marker.len() } else { 0 };
            t.select(at, at);
            t.key(key);
            assert_eq!(t.range(), expected..expected);
        }
        let mut t = Self::new("A|B\n-|-\nSun|Moon", 520., 440.);
        t.key("left");
        t.key("x");
        assert_eq!(t.text(), "x\n\nA|B\n-|-\nSun|Moon");
        t.key("cmd-z");
        t.select(0, 0);
        t.key("tab");
        t.key("tab");
        t.key("tab");
        t.key("right");
        t.key("x");
        assert_eq!(t.text(), "A|B\n-|-\nSun|Moon\n\nx");
        println!(
            "Passed grid boundary navigation, rectangular Shift and reverse-drag selection, Markdown copy, cut, clear, tiled paste and undo"
        );
    }
}

impl Check {
    fn selections(&mut self) -> SelectionSet {
        self.with(|e, _, _| e.input.session.selections().clone())
    }
    fn select_many(&mut self, values: Vec<Selection>, main: usize) {
        let set = SelectionSet::new(values, main).unwrap();
        self.with(|e, _, cx| {
            e.input
                .session
                .select_many(e.input.session.snapshot().revision, set)
                .unwrap();
            e.reveal = true;
            cx.notify();
        });
        self.frame();
    }
    fn ranges(&mut self) -> Vec<Range<usize>> {
        self.selections()
            .ranges()
            .iter()
            .map(|s| s.bytes())
            .collect()
    }
    fn commit_text(&mut self, text: &str) {
        self.with(|e, w, cx| e.replace_text_in_range(None, text, w, cx));
        self.frame();
    }
    fn multiple_selections() {
        let source = "**mint** and *mint* and \x60salt\x60\n\nmint and mint";
        let mut t = Self::new(source, 660., 460.);
        t.select(3, 3);
        t.key("cmd-d");
        assert_eq!(t.range(), 2..6);
        t.key("cmd-d");
        assert_eq!(t.ranges(), vec![2..6, 14..18]);
        assert_eq!(
            t.visible(0),
            "**mint** and *mint* and \u{fffc}\u{2060}salt\u{2060}\u{fffc}"
        );
        assert_eq!(t.selections().primary_index(), 0);
        t.key("cmd-shift-l");
        assert_eq!(
            t.ranges(),
            source
                .match_indices("mint")
                .map(|(i, _)| i..i + 4)
                .collect::<Vec<_>>()
        );
        let before = t.selections();
        t.key("cmd-/");
        assert_eq!(t.visible(0), source.lines().next().unwrap());
        t.key("cmd-/");
        assert_eq!(t.selections(), before);
        t.commit_text("r");
        t.commit_text("ö");
        assert_eq!(t.text(), source.replace("mint", "rö"));
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        assert_eq!(t.selections(), before);
        t.key("cmd-shift-z");
        assert_eq!(t.text(), source.replace("mint", "rö"));
        t.key("cmd-z");
        t.key("cmd-k");
        assert_eq!(t.text(), source.replace("mint", "[mint]()"));
        t.key("cmd-z");
        t.key("ctrl-cmd-r");
        for key in ["cmd-b", "cmd-x", "backspace", "cmd-v", "enter", "cmd-z"] {
            t.key(key);
            assert_eq!(t.text(), source);
            assert_eq!(t.selections(), before);
        }
        t.key("ctrl-cmd-r");
        for s in ["ka", "月"] {
            let end = s.encode_utf16().count();
            t.with(|e, w, cx| e.replace_and_mark_text_in_range(None, s, Some(end..end), w, cx));
            t.frame();
            assert_eq!(t.text(), source.replace("mint", s));
        }
        t.key("escape");
        assert_eq!(t.text(), source);
        assert_eq!(t.selections(), before);
        t.key("escape");
        assert_eq!(t.selections(), before.primary().into());
        t.key("escape");
        assert_eq!(t.range(), 6..6);
        assert_eq!(
            t.visible(0),
            "**mint** and mint and \u{fffc}\u{2060}salt\u{2060}\u{fffc}"
        );

        let source = "root\nsame text\nsame text\nsame text\nlast";
        let mut t = Self::new(source, 660., 460.);
        t.select(7, 7);
        t.key("ctrl-alt-down");
        t.key("ctrl-alt-down");
        assert_eq!(t.ranges(), vec![7..7, 17..17, 27..27]);
        assert_eq!(t.selections().primary_index(), 2);
        t.key("shift-right");
        assert_eq!(t.ranges(), vec![7..8, 17..18, 27..28]);
        t.key("alt-right");
        t.key("ctrl-e");
        assert_eq!(t.ranges(), vec![14..14, 24..24, 34..34]);
        t.key("alt-shift-left");
        assert_eq!(t.ranges(), vec![10..14, 20..24, 30..34]);
        let before = t.selections();
        t.key("cmd-b");
        assert_eq!(t.text(), source.replace("text", "**text**"));
        t.key("cmd-z");
        assert_eq!(t.selections(), before);
        t.key("left");
        t.key("up");
        t.key("down");
        assert_eq!(t.ranges(), vec![10..10, 20..20, 30..30]);
        t.key("cmd-left");
        t.key("ctrl-alt-up");
        assert_eq!(t.ranges(), vec![0..0, 5..5, 15..15, 25..25]);
        println!(
            "Passed multiple-caret shortcuts, Markdown reveal, keyboard movement, grouped typing, IME cancellation, read-only and undo/redo"
        );
    }
    fn field_notes() {
        let source = MULTI_SELECTION;
        let mut t = Self::new(source, 815., 670.);
        let at = source.find("M42").unwrap() + 1;
        let point = t.point(at) + point(px(0.), px(7.));
        t.click(point);
        for key in ["cmd-d", "cmd-d", "cmd-shift-l"] {
            t.key(key);
        }
        let original = t.selections();
        assert_eq!(original.ranges().len(), 5);
        for letter in ["N", "G", "C", " ", "1", "9", "7", "6"] {
            t.commit_text(letter);
        }
        assert_eq!(t.text(), source.replace("M42", "NGC 1976"));
        let updated = t.selections();
        assert_eq!(updated.ranges().len(), 5);
        assert!(updated.all_empty());
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        assert_eq!(t.selections(), original);
        t.key("cmd-shift-z");
        assert_eq!(t.text(), source.replace("M42", "NGC 1976"));
        assert_eq!(t.selections(), updated);
        t.key("cmd-z");
        t.key("right");
        assert!(t.selections().all_empty());
        assert_eq!(t.selections().ranges().len(), 5);
        t.key("escape");
        assert_eq!(t.selections(), Selection::caret(at + 2).into());
        println!("Passed five simultaneous selections across prose, cells and tasks");
    }

    fn multiple_pointer() {
        let mut t = Self::new("one two three\nfour five six\n", 650., 380.);
        let m = Modifiers {
            platform: true,
            ..Default::default()
        };
        let p = |t: &mut Self, i| t.point(i) + point(px(0.), px(7.));
        t.select(3, 0);
        let at = p(&mut t, 7);
        t.click_with(at, m);
        assert_eq!(t.ranges(), vec![0..3, 7..7]);
        assert_eq!(t.selections().primary_index(), 1);
        t.click_with(at, m);
        assert_eq!(t.selections(), Selection::range(3, 0).into());
        let from = p(&mut t, 23);
        let to = p(&mut t, 19);
        t.drag_with(from, to, m);
        assert_eq!(t.ranges(), vec![0..3, 19..23]);
        assert!(
            t.selections()
                .ranges()
                .iter()
                .all(|s| s.anchor.offset > s.head.offset)
        );
        let before = t.selections();
        t.commit_text("🪴");
        assert_eq!(t.text(), "🪴 two three\nfour 🪴 six\n");
        t.key("cmd-z");
        assert_eq!(t.selections(), before);
        let at = p(&mut t, 6);
        t.click(at);
        assert_eq!(t.ranges(), vec![6..6]);
        let at = p(&mut t, 21);
        t.click_with(at, m);
        t.click_event(at, m, 2);
        assert_eq!(t.ranges(), vec![6..6, 19..23]);
        assert_eq!(t.selections().primary_index(), 1);
        t.click_event(at, m, 3);
        assert_eq!(t.ranges(), vec![6..6, 14..27]);
        t.key("cmd-c");
        assert_eq!(
            t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
            "four five six"
        );
        t.key("cmd-x");
        assert_eq!(t.text(), "one two three\n\n");
        t.key("cmd-z");
        assert_eq!(t.ranges(), vec![6..6, 14..27]);
        println!(
            "Passed Command-click, toggle, reverse Command-drag, word and line clicks, mixed range cut, Unicode replacement and ordinary click collapse"
        );
    }
    fn multiple_clipboard() {
        let mut mixed = Self::new("one\r\ntwo\nend", 500., 300.);
        mixed.key("cmd-/");
        mixed.select_many(vec![Selection::caret(1), Selection::caret(6)], 0);
        let original = mixed.state();
        mixed.key("enter");
        assert_eq!(mixed.text(), "o\r\nne\r\nt\nwo\nend");
        assert_eq!(mixed.ranges(), vec![3..3, 9..9]);
        mixed.key("cmd-z");
        assert_eq!(mixed.state(), original);
        mixed.set_clipboard("a\tb\r\nc\td");
        mixed.key("cmd-v");
        assert_eq!(mixed.text(), "oa\tbne\r\ntc\tdwo\nend");
        mixed.key("cmd-z");
        mixed.with(|e, _, cx| e.set_mode(EditorMode::PlainText, cx));
        mixed.frame();
        mixed.key("cmd-v");
        assert_eq!(mixed.text(), "oa    bne\r\ntc    dwo\nend");
        mixed.key("cmd-z");
        assert_eq!(mixed.state(), original);
        mixed.set_clipboard("X\nY\nZ");
        mixed.key("cmd-shift-v");
        assert_eq!(mixed.text(), "oX\r\nY\r\nZne\r\ntX\nY\nZwo\nend");
        mixed.key("cmd-z");
        assert_eq!(mixed.state(), original);
        let mut blank = Self::new("\n", 500., 300.);
        blank.key("ctrl-alt-down");
        blank.key("cmd-x");
        assert_eq!(blank.text(), "");
        blank.key("cmd-z");
        assert_eq!(blank.ranges(), vec![0..0, 1..1]);
        for eol in ["\n", "\r\n"] {
            let source = ["one abc", "two abc", "end"].join(eol);
            let mut t = Self::new(&source, 540., 420.);
            t.select(3, 3);
            t.key("ctrl-alt-down");
            t.key("ctrl-a");
            t.key("alt-shift-right");
            let before = t.selections();
            t.key("cmd-c");
            assert_eq!(
                t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
                "one\ntwo"
            );
            t.key("cmd-x");
            assert_eq!(t.text(), [" abc", " abc", "end"].join(eol));
            t.key("cmd-v");
            assert_eq!(t.text(), source);
            t.key("cmd-z");
            t.key("cmd-z");
            assert_eq!(t.selections(), before);
            t.set_clipboard("1\r\n2");
            t.key("cmd-v");
            assert_eq!(t.text(), ["1 abc", "2 abc", "end"].join(eol));
            t.key("cmd-z");
            t.set_clipboard("X\nY\nZ");
            t.key("cmd-shift-v");
            assert_eq!(
                t.text(),
                ["X", "Y", "Z abc", "X", "Y", "Z abc", "end"].join(eol)
            );
            t.key("cmd-z");
            t.key("right");
            t.key("cmd-c");
            t.key("cmd-v");
            assert_eq!(
                t.text(),
                ["one abc", "one abc", "two abc", "two abc", "end"].join(eol)
            );
            t.key("cmd-z");
            t.key("cmd-x");
            assert_eq!(t.text(), "end");
            t.key("cmd-z");
            assert_eq!(t.text(), source);
        }
        println!(
            "Passed multiple selection copy/cut, linewise clipboard and per-range vs whole-block paste with LF and CRLF"
        );
    }
}

impl Check {
    fn multiple_cells() {
        for eol in ["\n", "\r\n"] {
            let source = [
                "🪴",
                "",
                "| A | B |",
                "| - | - |",
                "| cat cat | cat |",
                "",
                "cat",
            ]
            .join(eol);
            let mut t = Self::new(&source, 720., 500.);
            let at = source.rfind("cat").unwrap();
            t.select(at + 2, at + 2);
            t.key("cmd-d");
            t.key("cmd-shift-l");
            let before = t.selections();
            assert_eq!(before.primary_index(), 3);
            assert_eq!(before.ranges().len(), 4);
            assert_eq!(t.visible(4), "cat cat");
            t.commit_text("🌺|星");
            assert_eq!(t.cell(1, 0), "🌺|星 🌺|星");
            assert_eq!(t.cell(1, 1), "🌺|星");
            assert!(t.text().ends_with("🌺|星"));
            t.key("cmd-z");
            assert_eq!(t.selections(), before);
            t.set_clipboard("a\nb\nc\nd");
            t.key("cmd-v");
            assert_eq!(t.cell(1, 0), "a b");
            assert_eq!(t.cell(1, 1), "c");
            assert!(t.text().ends_with('d'));
            t.key("cmd-z");
            for unmark in [false, true] {
                for candidate in ["ka", "月|森", "文\n🌙"] {
                    let end = candidate.encode_utf16().count();
                    t.with(|e, w, cx| {
                        e.replace_and_mark_text_in_range(None, candidate, Some(end..end), w, cx)
                    });
                    t.frame();
                    assert_eq!(t.text(), source.replace("cat", candidate));
                }
                t.with(|e, w, cx| {
                    if unmark {
                        e.unmark_text(w, cx)
                    } else {
                        let marked = e.marked_text_range(w, cx);
                        e.replace_text_in_range(marked, "🦉|木", w, cx)
                    }
                });
                t.frame();
                let value = if unmark { "文\n🌙" } else { "🦉|木" };
                assert_eq!(t.cell(1, 0), format!("{value} {value}"));
                assert_eq!(t.cell(1, 1), value);
                assert!(t.text().ends_with(value));
                let committed = t.state();
                assert_eq!(committed.1.ranges().len(), 4);
                t.key("cmd-z");
                assert_eq!(t.text(), source);
                assert_eq!(t.selections(), before);
                t.key("cmd-shift-z");
                assert_eq!(t.state(), committed);
                t.key("cmd-z");
            }
        }
        println!(
            "Passed per-range table encoding, paste, marked input with pipes and hard breaks, live primary offsets and single-gesture undo"
        );
    }
}

impl Check {
    fn multiple_wrapped() {
        let line = "Follow the track beyond the white house near the river to the old stone tower.";
        let text = format!("{line}\n\n{line}");
        let mut t = Self::new(&text, 308., 580.);
        let y = t.point(0).y;
        let edge = (1..line.len()).find(|&at| t.point(at).y > y).unwrap();
        let at = edge + 5;
        let first = t.point(at).y;
        assert!(first > y);
        let last = at + line.len() + 2;
        t.select_many(vec![Selection::caret(at), Selection::caret(last)], 1);
        let before = t.selections();
        t.key("cmd-backspace");
        let truncated = format!("{}{}", &line[..edge], &line[at..]);
        assert_eq!(t.text(), format!("{truncated}\n\n{truncated}"));
        t.key("cmd-z");
        assert_eq!(t.selections(), before);
        t.key("cmd-right");
        let end = t.ranges()[0].start;
        assert!(end > at && end < line.len());
        t.key("escape");
        t.select_many(before.ranges().to_vec(), 1);
        t.key("cmd-delete");
        let truncated = format!("{}{}", &line[..at], &line[end..]);
        assert_eq!(t.text(), format!("{truncated}\n\n{truncated}"));
        t.key("cmd-z");
        assert_eq!(t.selections(), before);
        let note = format!("one\n{}one\n", "a line\n".repeat(220));
        let mut t = Self::new(&note, 380., 240.);
        t.select(0, 3);
        t.key("cmd-d");
        let last = note.rfind("one").unwrap();
        assert_eq!(t.ranges(), vec![0..3, last..last + 3]);
        assert_eq!(t.selections().primary_index(), 0);
        t.point(last);
        t.key("cmd-/");
        t.set_clipboard("blue\ngreen");
        t.key("cmd-v");
        assert!(t.text().starts_with("blue\n") && t.text().ends_with("green\n"));
        t.key("cmd-z");
        assert_eq!(t.text(), note);
        t.with(|e, _, cx| e.set_mode(EditorMode::PlainText, cx));
        t.frame();
        t.commit_text("new");
        assert_eq!(t.text(), note.replace("one", "new"));
        t.key("cmd-z");
        assert_eq!(t.ranges(), vec![0..3, last..last + 3]);
        println!(
            "Passed per-caret wrapped deletion, offscreen match reveal, source paste and multiple selections in plain text"
        );
    }
}

#[cfg(test)]
mod template_field {
    use super::{Arc, Check, HeadlessAppContext, PlainTextEditor, px, size};
    use gpui::AppContext;

    #[test]
    fn template_source_field_preserves_literal_input_and_isolates_commands() {
        let source = "---\ntitle: {{ title }}\n---\n- {{ item }}";
        let mut cx = HeadlessAppContext::new(Arc::new(gpui_apple::AppleTextSystem::new()));
        let window = cx
            .open_window(size(px(285.), px(180.)), |w, cx| {
                cx.new(|cx| {
                    let field = PlainTextEditor::template_source_field(source, Some(true), w, cx);
                    field.focus(w, cx);
                    field
                })
            })
            .unwrap();
        let mut t = Check { cx, window };
        t.frame();
        assert_eq!(t.visible(0), "---");
        assert_eq!(t.visible(3), "- {{ item }}");
        t.select(source.len(), source.len());
        t.key("enter");
        t.set_clipboard("a\tb\n**literal**");
        t.key("cmd-v");
        assert_eq!(t.text(), format!("{source}\na\tb\n**literal**"));
        t.key("cmd-z");
        assert_eq!(t.text(), format!("{source}\n"));
        t.key("cmd-f");
        t.key("ctrl-cmd-r");
        assert!(t.with(|e, _, _| !e.find_open && !e.input.session.is_read_only()));
    }
}
