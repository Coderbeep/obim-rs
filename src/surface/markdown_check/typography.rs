//! Measure actual painted row origins, not only shaping estimates. A hidden
//! fence must occupy exactly the same wrapped lines as its editable source.
use super::*;

impl Check {
    fn scrolled_fences() {
        let body = (0..64)
            .map(|i| format!("    let n{i:02} = {i};\n"))
            .collect::<String>();
        let text = format!("Title\n\nBefore\n\n~~~rust\n{body}~~~\n\nAfter\n\nFooter\n\nMore");
        let mut t = Self::new(&text, 402., 195.);
        let middle = text.find("let n32").unwrap();
        t.with(|e, _, cx| {
            e.list.scroll_to(ListOffset {
                item_ix: 34,
                offset_in_item: px(9.),
            });
            e.reveal = false;
            cx.notify();
        });
        t.frame();
        let prev = t.point(middle);
        assert!(prev.y > px(26.) && prev.y < px(155.), "{prev:?}");
        t.click(prev + point(px(3.), px(10.)));
        assert_eq!(
            t.point(middle),
            prev,
            "clicked with fence header outside viewport"
        );
        t.key("down");
        assert_eq!(t.point(middle), prev);
        t.key("up");
        t.key("x");
        t.key("cmd-z");
        assert_eq!(t.point(middle), prev);
        assert_eq!(t.text(), text);
        t.select(0, 0);
        for key in ["down", "up"] {
            for _ in 0..72 {
                let at = t.range().end;
                let before = t.point(at);
                t.key(key);
                let head = t.range().end;
                assert_ne!(head, at, "failed to navigate {key} past {at}");
                let p = t.point(head);
                assert!(
                    p.y >= px(-0.1) && p.y <= px(171.),
                    "caret left the viewport moving {key} at {at}: {p:?}"
                );
                let after = t.point(at);
                // Returning to the document start also reveals its page margin.
                let movement = if head == 0 { px(54.) } else { px(26.) };
                assert!(
                    (before.y - after.y).abs() <= movement,
                    "viewport jumped moving {key} from {at} to {head}: {before:?} -> {after:?}"
                );
            }
        }
        let line = "    repeated words on a long line that needs a soft wrap";
        let text = format!(
            "Title\n\n~~~rust\n{}~~~\n\nEnd",
            format!("{line}\n").repeat(18)
        );
        let mut t = Self::new(&text, 402., 195.);
        let at = text.match_indices(line).nth(10).unwrap().0;
        t.select(at, at);
        for _ in 0..15 {
            let at = t.range().end;
            let prev = t.point(at);
            t.key("up");
            let moved = t.point(at);
            assert!(
                (prev.y - moved.y).abs() <= px(26.),
                "wrapped block scrolled too far: {prev:?} to {moved:?}"
            );
        }
        println!(
            "Passed partial scrolling, click with hidden fence header and single-line scroll through a 64-line block in both directions"
        );
    }
    pub(super) fn layout_bounds(&mut self) -> Vec<(usize, Bounds<Pixels>)> {
        self.with(|e, _, _| {
            e.viewport
                .borrow()
                .rows
                .iter()
                .map(|(i, r)| (*i, r.bounds))
                .collect()
        })
    }

    pub(super) fn steady_fences() {
        println!("Code typeface in this run is {}", rich::editor_font());
        Self::scrolled_fences();
        let cases = [
            "~~~rust\nlet value = 42;\n~~~",
            "~~~\n~~~",
            "~~~\n\n~~~",
            "\x60\x60\x60js\nanswer = 42;\n\x60\x60\x60",
            "> ~~~rust\n> code\n> ~~~",
            "   ~~~script\n   line\n   ~~~",
            "~~~a-very-long-language-name-with-extra-options-and-parameters-and-metadata-here\nLong line wrapped × 42 for a narrow screen\n~~~",
            "~~~\nbody without closing marker",
        ];
        for (index, block) in cases.iter().enumerate() {
            for width in [740., 268.] {
                let note = format!("Before\n\n{block}\n\nAfter");
                let note = if index % 2 == 0 {
                    note.replace('\n', "\r\n")
                } else {
                    note
                };
                let mut t = Check::new(&note, width, 1050.);
                let expected = t.layout_bounds();
                let after = note.rfind("After").unwrap();
                let after_y = t.point(after).y;
                let start = note.find(['~', '\x60']).unwrap();
                let body = note[start..].find('\n').unwrap() + start + 1;
                let end = note.rfind(['~', '\x60']).unwrap();
                for pos in [body, start, end, after, 0] {
                    t.select(pos, pos);
                    assert_eq!(
                        t.point(after).y,
                        after_y,
                        "following line moved for {index}, {width}, {pos}"
                    );
                    assert_eq!(
                        t.layout_bounds(),
                        expected,
                        "fence size changed for {index}, {width}, {pos}"
                    );
                }
                if index == 0 {
                    let before = t.point(body);
                    t.click(before + point(px(2.), px(7.)));
                    assert_eq!(t.point(body), before, "activated body moved after a click");
                    assert_eq!(t.layout_bounds(), expected);
                    t.key("up");
                    assert_eq!(t.layout_bounds(), expected);
                    t.key("up");
                    assert_eq!(t.layout_bounds(), expected, "blank line before the fence");
                    t.key("down");
                    t.key("down");
                    assert_eq!(t.point(body), before);
                    t.key("x");
                    assert_eq!(t.point(body), before);
                    t.key("cmd-z");
                    assert_eq!(t.text(), note);
                    assert_eq!(t.layout_bounds(), expected);
                }
            }
        }
        let note = "Intro\n\n~~~\nfirst\n~~~\n\n~~~swift\nsecond\n~~~\n\nEnd";
        let mut t = Self::new(note, 510., 590.);
        let expected = t.layout_bounds();
        t.select_many(
            vec![
                Selection::caret(note.find("first").unwrap()),
                Selection::caret(note.find("second").unwrap()),
            ],
            1,
        );
        assert_eq!(t.layout_bounds(), expected);
        t.select(0, 0);
        for _ in 0..10 {
            t.key("down");
            assert_eq!(
                t.layout_bounds(),
                expected,
                "walking through neighboring fences"
            );
        }
        for _ in 0..10 {
            t.key("up");
            assert_eq!(
                t.layout_bounds(),
                expected,
                "walking back through neighboring fences"
            );
        }
        println!(
            "Passed fixed fence and blank-line positions for click, arrows, typing, undo, multiple cursors, quotes, empty, unclosed and wrapped blocks"
        );
    }
}

pub(super) fn capture_code(cx: &mut HeadlessAppContext, output: &std::path::Path) {
    let source = "# Magnification\n\nDivide the **focal length** of the telescope by the focal length of the *eyepiece*.\n\n\x60\x60\x60rust\nfn magnification(objective: f64, eyepiece: f64) -> f64 {\n    objective / eyepiece\n}\n\x60\x60\x60\n\nAn 800 mm telescope with a \x6010 mm\x60 eyepiece gives 80×.\n\n- [x] Measure the objective\n- [ ] Recheck the eyepiece";
    let handle = capture_note(cx, source, 730., 502., false);
    let body = source.find("objective /").unwrap();
    let mut previous = None;
    for (name, at) in [
        ("code-preview.png", source.find("Divide").unwrap()),
        ("code-edit.png", body),
    ] {
        handle
            .update(cx, |e, _, cx| {
                e.input.select(at, false).unwrap();
                cx.notify();
            })
            .unwrap();
        draw(cx, handle);
        let y = handle
            .update(cx, |e, _, _| {
                e.viewport
                    .borrow()
                    .position(TextPoint::new(body, Affinity::Right))
                    .unwrap()
            })
            .unwrap();
        if let Some(old) = previous {
            assert_eq!(y, old);
        }
        previous = Some(y);
        cx.capture_screenshot(handle.into())
            .unwrap()
            .save(output.with_file_name(name))
            .unwrap();
        println!("Measured code body in {name} at {y:?}");
    }
}

impl Check {
    fn assert_math_below(&mut self, line: usize, end: usize, quoted: bool) {
        self.with(|e, _, _| {
            let viewport = e.viewport.borrow();
            let closing = &viewport.rows[&line];
            let Content::Rich(row) = &closing.content else {
                panic!("missing equation source")
            };
            let caret = TextPoint::new(end, Affinity::Right);
            let bottom = viewport.position(caret).unwrap().y + px(row.caret_height(caret));
            let result = row
                .preview_bounds(closing.bounds.origin)
                .expect("missing live result");
            assert!(
                result.top() > bottom,
                "preview at {result:?} overlaps source ending at {bottom:?}"
            );
            assert!(result.bottom() <= closing.bounds.bottom());
            if !quoted && !row.grid() {
                // Center relative to the readable page. The trailing edge
                // also reserves the scrollbar, even when its thumb fades.
                let width = zoom::base(closing.bounds.size.width);
                let left = closing.bounds.left() + px(PlainTextEditor::markdown_page_inset(width));
                let right = closing.bounds.right() - px(PlainTextEditor::markdown_end_inset(width));
                let center = left + (right - left) * 0.5;
                assert!(
                    (result.center().x - center).abs() <= px(1.),
                    "preview {result:?}, text column {left:?}..{right:?}"
                );
            }
        });
    }

    pub(super) fn steady_previews() {
        let cases = [
            ("$$x^2 + y^2 = z^2$$", "x^2", true),
            ("$$\n\\frac{a}{b} + \\sqrt{x}\n$$", "sqrt", true),
            ("> $$\n> \\sum_{i=1}^{n} x_i^2\n> $$", "sum", true),
            (
                "> > $$\n> > a^2 + b^2 + c^2 + d^2 + e^2 + f^2 + g^2 + h^2\n> > $$",
                "e^2",
                true,
            ),
            (
                "~~~mermaid\nflowchart LR\nA[Write] --> B[Read]\n~~~",
                "Write",
                true,
            ),
            (
                "> ~~~Mermaid title\n> graph TD\n> A[Start] --> B{Ready?}\n> B --> C[Finish]\n> ~~~",
                "Ready",
                true,
            ),
            (
                "~~~mermaid\nsequenceDiagram\nAlice->>Bob: Hello\nBob-->>Alice: Hello!\n~~~",
                "Alice",
                true,
            ),
            (
                "~~~mermaid\nflowchart LR\nA[\"$$\\frac{a}{b}$$\"] --> B[\"$$\\frac{$$\"]\n~~~",
                "frac",
                true,
            ),
            (
                "~~~mermaid\nflowchart TD\nA -->|$$x^2$$| B[\"$$\\sqrt{y}$$\"]\n~~~",
                "sqrt",
                true,
            ),
            ("~~~mermaid\nnot a diagram\n~~~", "diagram", false),
            ("~~~mermaid\nflowchart LR\nA --> B", "flowchart", false),
            ("$$\n\\unknownObimCommand{x}\n$$", "unknown", false),
            ("Compare $a+\nb$ and $c$ over two rows.", "a+", false),
            (
                "With $$\\frac{1}{2}+\n\\sqrt{2}$$ and prose.",
                "sqrt",
                false,
            ),
            ("**Mass** $$\\frac{m^2}{2}$$ and $v$ here.", "frac", false),
            ("A price of $a\\$+b$ in prose.", "a\\", false),
            (
                "Compare $\\frac{a}{b}$ with $\\boldsymbol{\\beta}+\\gamma+\\delta$ at time t.",
                "gamma",
                false,
            ),
            (
                "$\\frac{a}{b}$ with $e^{i\\pi}+1=0$ then $x^2$.",
                "pi",
                false,
            ),
            (
                "With $\\frac{x}{y}$ and a long $$\\sqrt[3]{x^2+y^2+z^2}$$ expression.",
                "sqrt",
                false,
            ),
            (
                "$\\frac{1}{x}$ and $\\sqrt[3]{x}$ and $\\frac{a}{b}$",
                "sqrt",
                false,
            ),
            (
                "A number $\\frac{a}{b}$ followed by some prose.",
                "frac",
                false,
            ),
            (
                "Compare $$x^2+y^2$$ and $\\sqrt{x}$ in the same paragraph.",
                "x^2",
                false,
            ),
            (
                "| Thing | Reading |\n| --- | --- |\n| Count | $\\frac{a}{b}$ |",
                "frac",
                false,
            ),
        ];
        let mut comparisons = 0;
        for width in [792., 420., 246.] {
            for (block, inside, rendered) in cases {
                let text = format!("Before\n\n{block}\n\nAfter\n\nEnd");
                let mut t = Self::new(&text, width, 1250.);
                let initial = t.layout_bounds();
                t.frame();
                let idle = t.layout_bounds();
                assert_eq!(initial, idle, "worker changed rows at {width}, {block:?}");
                let after = text.find("After").unwrap();
                let first = text.find(block).unwrap();
                let end = first + block.len();
                let body = text.find(inside).unwrap();
                let y = t.point(after).y;
                if rendered {
                    let p = t.with(|e, _, _| {
                        let vp = e.viewport.borrow();
                        for i in 2..2 + block.lines().count() {
                            let content = &vp.rows[&i].content;
                            assert!(
                                matches!(content, Content::Rich(r) if r.block_preview()),
                                "row {i} of {block:?} at {width}"
                            );
                        }
                        vp.rows[&(2 + block.lines().count() / 2)].bounds.center()
                    });
                    t.click(p);
                    assert!(t.range().start >= first && t.range().end <= end);
                    if block.contains("$$") && !block.contains("~~~") {
                        t.assert_math_below(1 + block.lines().count(), end, block.starts_with('>'));
                    }
                    assert_eq!(t.layout_bounds(), idle, "click {block:?} at {width}");
                    t.select(0, 0);
                    t.key("down");
                    t.key("down");
                    assert_eq!(
                        t.range().start,
                        first,
                        "entering block from above, {block:?}"
                    );
                    assert_eq!(t.layout_bounds(), idle, "down {block:?}");
                    t.select(after, after);
                    t.key("up");
                    t.key("up");
                    let last = first + block.rfind('\n').map_or(0, |i| i + 1);
                    assert_eq!(
                        t.range().start,
                        last,
                        "entering block from below, {block:?}"
                    );
                    assert_eq!(t.layout_bounds(), idle, "up {block:?}");
                }
                for at in [body, body + 1, after, 0] {
                    t.select(at, at);
                    assert_eq!(
                        t.point(after).y,
                        y,
                        "paragraph moved at offset {at} in {block:?} at {width}"
                    );
                    assert_eq!(
                        t.layout_bounds(),
                        idle,
                        "source row geometry at {at} in {block:?}, {width}"
                    );
                    comparisons += 1;
                }
                t.select(body, body);
                t.key("u");
                t.key("cmd-z");
                t.frame();
                assert_eq!(t.text(), text);
                assert_eq!(t.layout_bounds(), idle, "undo {block:?}");
            }
        }
        let text = "Before\n\n$$\nx^2\n$$\n\n~~~mermaid\ngraph LR\nA --> B\n~~~\n\nEnd";
        let mut t = Self::new(text, 640., 650.);
        t.frame();
        let idle = t.layout_bounds();
        t.select_many(
            vec![
                Selection::caret(text.find("x^2").unwrap()),
                Selection::caret(text.find("A -->").unwrap()),
            ],
            1,
        );
        assert_eq!(t.layout_bounds(), idle);
        t.select(0, text.len());
        assert_eq!(t.layout_bounds(), idle);
        t.select(0, 0);
        let y = t.with(|e, _, _| e.viewport.borrow().rows[&3].bounds.center());
        let target = t.point(text.find("End").unwrap());
        t.drag(y, target);
        assert!(!t.range().is_empty());
        assert_eq!(t.layout_bounds(), idle);
        assert_eq!(t.text(), text);
        Self::scrolled_previews();
        Self::field_of_view();
        Self::tall_previews();
        Self::multiline_formulas();
        Self::embedded_display_math();
        Self::preview_recovery();
        println!(
            "Passed {comparisons} row geometry comparisons for math, Mermaid and table previews plus source clicks, vertical entry, wrapping, mixed selections, drag, scroll anchoring and Undo"
        );
    }

    fn field_of_view() {
        let source = SAMPLE.rsplit_once("\n---\n\n").unwrap().1;
        let start = source.find("$$").unwrap();
        let end = source.rfind("$$").unwrap() + 2;
        let after = source.find("Record the result").unwrap();
        for width in [1118., 740., 352.] {
            let mut t = Self::new(source, width, 640.);
            let idle = t.layout_bounds();
            let next_line = t.point(after);
            for at in [start + 2, source.find("frac").unwrap(), end] {
                t.select(at, at);
                t.assert_math_below(4, end, false);
                assert_eq!(t.layout_bounds(), idle);
                assert_eq!(t.point(after), next_line);
            }
            t.select(after, after);
            assert_eq!(t.layout_bounds(), idle);
            assert_eq!(t.point(after), next_line);
        }
        println!(
            "Passed centered math below the closing delimiter in the welcome note at 1118, 740 and 352 px"
        );
    }

    fn preview_recovery() {
        // A failed expression must never hide its source or the neighboring
        // expression. The table codec must also preserve the original bytes.
        for (text, line) in [
            ("Start\n\n$\\badCommand{x}$ and $z$\n\nEnd", 2),
            (
                "Start\n\n| A | B |\n| --- | --- |\n| $\\badCommand{x}$ and $z$ | 1 |\n\nEnd",
                4,
            ),
        ] {
            let mut t = Self::new(text, 780., 520.);
            assert_eq!(t.visible(line), "$\\badCommand{x}$ and \u{fffc}");
            let at = text.find("\\badCommand{x}").unwrap();
            t.select(at, at + "\\badCommand{x}".len());
            t.key("x");
            t.select(0, 0);
            assert_eq!(t.visible(line), "\u{fffc} and \u{fffc}");
            t.key("cmd-z");
            assert_eq!(t.text(), text);
        }

        // An edit before a block changes its source position, not its
        // pixels. Undo after editing a label can reuse the previous image.
        let source = "Top\n\n~~~mermaid\nflowchart LR\nA[Draft] --> B[Final]\n~~~\n\nEnd";
        let mut t = Self::new(source, 620., 580.);
        t.frame();
        let texture = |t: &mut Self, i| {
            t.with(|e, _, _| {
                let view = e.viewport.borrow();
                let Content::Rich(row) = &view.rows[&i].content else {
                    panic!("missing diagram")
                };
                row.preview_texture().unwrap()
            })
        };
        let first = texture(&mut t, 2);
        t.select(3, 3);
        t.key("enter");
        t.key("a");
        assert_eq!(texture(&mut t, 3), first);
        let point = t.with(|e, _, _| e.viewport.borrow().rows[&4].bounds.center());
        t.click(point);
        let edited = t.text();
        let at = edited.find("flowchart").unwrap();
        assert_eq!(t.range(), at..at);
        let at = edited.find("Draft").unwrap();
        t.select(at, at + 5);
        t.key("b");
        t.select(0, 0);
        t.frame();
        assert_ne!(texture(&mut t, 3), first);
        t.key("cmd-z");
        t.select(0, 0);
        assert_eq!(texture(&mut t, 3), first);
        assert_eq!(t.text(), edited);
        println!(
            "Passed per-expression recovery in prose and tables, moving diagram targets and reuse across edits and Undo"
        );
    }

    fn tall_previews() {
        let diagram = format!(
            "Top\n\n~~~mermaid\nflowchart LR\nA --> B\n{}~~~\n\nAfter",
            "%% detail\n".repeat(730)
        );
        let equation = format!("Top\n\n$$\n{}x + y\n$$\n\nAfter", "\n".repeat(540));
        for text in [diagram, equation] {
            let mut t = Self::new(&text, 630., 520.);
            t.frame();
            let positions = t.layout_bounds();
            let origin = t.with(|e, _, _| {
                assert!(e.markdown.as_ref().unwrap().layout_counts().0 < 80);
                let view = e.viewport.borrow();
                assert_eq!(
                    matches!(&view.rows[&2].content, Content::Rich(r) if r.live_preview()),
                    text.contains("mermaid")
                );
                view.rows[&2].bounds.center()
            });
            if text.contains("mermaid") {
                assert_eq!(t.visible(3), "flowchart LR");
                t.click(origin);
                let at = text.find("flowchart").unwrap();
                assert_eq!(t.range(), at..at);
                assert_eq!(t.layout_bounds(), positions);
                t.select(0, 0);
                assert_eq!(t.layout_bounds(), positions);
            }
            t.select(text.len(), text.len());
            t.frame();
            assert!(t.visible(text.lines().count() - 1).contains("After"));
            if let Some(close) = text.rfind("$$") {
                let line = text[..close].matches('\n').count();
                t.assert_math_below(line, close + 2, false);
                let y = t.point(text.find("After").unwrap()).y;
                t.select(close, close);
                t.assert_math_below(line, close + 2, false);
                assert_eq!(t.point(text.find("After").unwrap()).y, y);
            }
            assert!(t.with(|e, _, _| e.markdown.as_ref().unwrap().layout_counts().0) < 128);
        }
    }

    fn multiline_formulas() {
        for marker in ["$", "$$"] {
            let text = format!("Intro\n\nFirst {marker}a+\nb{marker} last\n\nEnd");
            let mut t = Self::new(&text, 532., 380.);
            let idle = t.layout_bounds();
            assert_eq!(t.visible(2), "First \u{fffc}");
            assert_eq!(t.visible(3), " last");
            let start = text.find(marker).unwrap();
            let p = t.point(start) + point(px(7.), px(10.));
            t.click(p);
            let expression = text.find("a+").unwrap()..text.find("b$").unwrap() + 1;
            assert_eq!(t.range(), expression);
            assert_eq!(t.visible(2), format!("First {marker}a+"));
            assert_eq!(
                t.visible(3),
                if marker == "$$" {
                    "b$$ last"
                } else {
                    "b$ last"
                }
            );
            assert_eq!(t.layout_bounds(), idle);
            let end = expression.end + marker.len();
            if marker == "$$" {
                t.assert_math_below(3, end, false);
            }
            t.select(end - 1, end - 1);
            t.key("right");
            assert_eq!(t.range(), end..end);
            t.key("right");
            assert_eq!(t.range(), end + 1..end + 1);
            t.key("left");
            assert_eq!(t.range(), end..end);
            assert_eq!(t.layout_bounds(), idle);
            t.key("x");
            assert_eq!(t.text(), text.replacen(" last", "x last", 1));
            t.key("cmd-z");
            assert_eq!(t.text(), text);
        }
    }

    fn embedded_display_math() {
        let phrase = "Area $$\\pi r^2$$ in square millimeters.";
        for width in [820., 380.] {
            for (block, line) in [
                (phrase.to_owned(), 2),
                (
                    format!("| Formula | Unit |\n| --- | --- |\n| {phrase} | mm |"),
                    4,
                ),
            ] {
                let source = format!("Start\n\n{block}\n\nEnd");
                let mut t = Self::new(&source, width, 670.);
                let idle = t.layout_bounds();
                let close = source.rfind("$$").unwrap() + 2;
                let last = source.find("millimeters").unwrap() + "millimeters.".len();
                t.select(close, close);
                assert_eq!(
                    t.visible(line),
                    phrase,
                    "live result inserted into the text"
                );
                t.assert_math_below(line, last, false);
                assert_eq!(t.layout_bounds(), idle);
                t.key("right");
                assert_eq!(t.range(), close + 1..close + 1);
                t.key("left");
                assert_eq!(t.range(), close..close);
                t.key("x");
                assert!(t.text().contains("$$x in square"));
                t.key("cmd-z");
                assert_eq!(t.text(), source);
                assert_eq!(t.layout_bounds(), idle);
            }
        }
        println!("Passed live display math below prose and table text, source navigation and Undo");
    }

    fn scrolled_previews() {
        let text = "Top\n\n~~~mermaid\nflowchart TD\nA-->B\nB-->C\nC-->D\nD-->E\nE-->F\n~~~\n\nAfter\n\nEnd\n";
        let mut t = Self::new(text, 398., 197.);
        t.frame();
        t.with(|e, _, cx| {
            e.list.scroll_to(ListOffset {
                item_ix: 5,
                offset_in_item: px(8.),
            });
            e.reveal = false;
            cx.notify();
        });
        t.frame();
        let before = t.layout_bounds();
        assert!(!before.iter().any(|(i, _)| *i == 2));
        let at = text.find("C-->").unwrap();
        t.select(at, at);
        assert_eq!(
            t.layout_bounds(),
            before,
            "entering a partially scrolled diagram changed the scroll anchor"
        );
        for key in ["down", "up", "up", "down"] {
            t.key(key);
            assert_eq!(
                t.layout_bounds(),
                before,
                "{key} in a partially scrolled preview"
            );
        }
        t.select(0, 0);
        let mut previous = 0;
        for _ in 0..15 {
            t.key("down");
            let at = t.range().end;
            assert!(at > previous);
            let p = t.point(at);
            assert!(
                p.y >= px(-0.2) && p.y <= px(173.),
                "caret outside preview viewport at {at}: {p:?}"
            );
            previous = at;
            if at >= text.len() {
                break;
            }
        }
    }
}

pub(super) fn capture_previews(cx: &mut HeadlessAppContext, output: &std::path::Path) {
    // The full-width welcome note used to place the result to the right.
    let example = SAMPLE.rsplit_once("\n---\n\n").unwrap().1;
    let handle = capture_note(cx, example, 1118., 316., true);
    handle
        .update(cx, |editor, _, cx| {
            editor
                .input
                .select(example.find("$$").unwrap() + 2, false)
                .unwrap();
            cx.notify();
        })
        .unwrap();
    draw(cx, handle);
    cx.capture_screenshot(handle.into())
        .unwrap()
        .save(output.with_file_name("math-below.png"))
        .unwrap();

    let source = MATH_AND_DIAGRAM;
    let at = |s: &str| source.find(s).unwrap();
    for (width, height, dark, prefix) in [
        (740., 545., false, "previews"),
        (352., 756., true, "previews-narrow"),
    ] {
        let handle = capture_note(cx, source, width, height, dark);
        let mut previous = None;
        for editing in [false, true] {
            let selections = if editing {
                vec![
                    Selection::caret(at("frac")),
                    Selection::caret(at("Diameter")),
                ]
            } else {
                vec![Selection::caret(at("Doubling"))]
            };
            let name = format!("{prefix}{}.png", if editing { "-edit" } else { "" });
            handle
                .update(cx, |e, _, cx| {
                    e.input
                        .session
                        .select_many(Revision(0), SelectionSet::new(selections, 0).unwrap())
                        .unwrap();
                    cx.notify();
                })
                .unwrap();
            draw(cx, handle);
            draw(cx, handle);
            let origin = handle
                .update(cx, |e, _, _| {
                    let viewport = e.viewport.borrow();
                    for i in [4, 8] {
                        let Content::Rich(row) = &viewport.rows[&i].content else {
                            panic!("Missing preview")
                        };
                        assert_eq!(row.block_preview(), !editing, "row {i} of {name}");
                    }
                    viewport
                        .position(TextPoint::new(at("A 100"), Affinity::Right))
                        .unwrap()
                })
                .unwrap();
            let shot = cx.capture_screenshot(handle.into()).unwrap();
            let scale = shot.height() as f32 / height;
            let y = (f32::from(origin.y) * scale).round() as u32;
            let pixels = (y..y + (25. * scale) as u32)
                .flat_map(|line| (0..shot.width()).map(move |x| (x, line)))
                .map(|(x, line)| *shot.get_pixel(x, line))
                .collect::<Vec<_>>();
            assert!(pixels.iter().any(|color| *color != pixels[0]));
            if let Some((old, line)) = previous {
                assert_eq!(origin, old);
                assert!(
                    pixels == line,
                    "pixels changed in the paragraph following {name}"
                );
            }
            previous = Some((origin, pixels));
            shot.save(output.with_file_name(&name)).unwrap();
            println!("Measured following paragraph in {name} at {origin:?}");
        }
        println!("Identical first line pixels below math and Mermaid at {width} px");
    }
}

impl Check {
    pub(super) fn writing_caret() {
        let mut t = Self::new("Type here", 390., 360.);
        let blink = |t: &mut Self| t.with(|e, _, cx| e.blink.as_ref().map(|b| b.read(cx).visible));
        let advance = |t: &mut Self, ms| {
            t.cx.advance_clock(Duration::from_millis(ms));
            t.frame();
        };
        assert_eq!(blink(&mut t), Some(true));
        advance(&mut t, 500);
        t.key("right");
        advance(&mut t, 300);
        assert_eq!(blink(&mut t), Some(true), "motion should hold the caret");
        advance(&mut t, 450);
        assert_eq!(blink(&mut t), Some(false));
        t.key("x");
        assert_eq!(t.text(), "Txype here");
        assert_eq!(blink(&mut t), Some(true));
        let before = t.layout_bounds();
        let notices = std::rc::Rc::new(std::cell::Cell::new(0));
        let _subscription = t.with(|_, _, cx| {
            let notices = notices.clone();
            cx.observe_self(move |_, _| notices.set(notices.get() + 1))
        });
        advance(&mut t, 750);
        assert_eq!(blink(&mut t), Some(false));
        advance(&mut t, 550);
        assert_eq!(blink(&mut t), Some(true));
        assert_eq!(t.layout_bounds(), before);
        assert_eq!(t.range(), 2..2);
        assert_eq!(notices.get(), 0, "a blink notified the document");
        t.with(|e, w, cx| {
            let ime = e.bounds_for_range(2..2, Default::default(), w, cx).unwrap();
            let top = e
                .viewport
                .borrow()
                .position(e.input.session.selection().head)
                .unwrap();
            assert!(ime.top() > top.y && ime.bottom() < top.y + px(25.));
            assert!((ime.center().x - top.x).abs() <= gpui::px(0.5));
        });

        t.select(0, 3);
        assert_eq!(blink(&mut t), None);
        t.select(2, 2);
        t.with(|e, w, cx| e.replace_and_mark_text_in_range(None, "に", None, w, cx));
        t.frame();
        assert_eq!(blink(&mut t), None, "no blinking during composition");
        t.with(|e, w, cx| e.replace_text_in_range(None, "日", w, cx));
        t.frame();
        assert_eq!(blink(&mut t), Some(true));
        t.cx.update(|cx| cx.set_reduce_motion(true));
        t.frame();
        assert_eq!(blink(&mut t), None);
        assert!(t.with(|e, w, cx| e.show_caret(e.input.session.snapshot().revision, None, w, cx)));
        t.cx.update(|cx| cx.set_reduce_motion(false));
        t.with(|_, w, cx| w.blur(cx));
        t.frame();
        assert_eq!(blink(&mut t), None);
        t.with(|e, w, cx| e.focus(w, cx));
        t.frame();
        assert_eq!(blink(&mut t), Some(true));
        t.key("cmd-f");
        assert_eq!(blink(&mut t), None);
        t.key("k");
        assert!(t.with(|e, _, cx| e.query.as_ref().unwrap().read(cx).blink.is_some()));
        t.key("escape");
        assert_eq!(blink(&mut t), Some(true));
        t.with(|e, _, cx| {
            e.input.session.set_read_only(true).unwrap();
            cx.notify();
        });
        t.frame();
        assert_eq!(blink(&mut t), None);
        let mut scrolled = Self::new(&"word\n".repeat(70), 390., 360.);
        scrolled.with(|e, _, cx| {
            e.list.scroll_to(ListOffset {
                item_ix: 28,
                offset_in_item: px(0.),
            });
            e.reveal = false;
            cx.notify();
        });
        scrolled.frame();
        advance(&mut scrolled, 750);
        assert_eq!(
            blink(&mut scrolled),
            Some(true),
            "offscreen timer still ran"
        );
        assert_eq!(scrolled.range(), 0..0);
        scrolled.key("right");
        advance(&mut scrolled, 750);
        assert_eq!(
            blink(&mut scrolled),
            Some(false),
            "visible timer did not resume"
        );
        println!(
            "Passed caret timing, isolated repaint, typing, motion, composition, focus, Find, scrolling and read-only state"
        );
    }
}

/// Compare two real frames after the initial idle delay. A blink may change
/// only the pixels at the insertion point, never the text or the layout.
pub(super) fn capture_writing(cx: &mut HeadlessAppContext, output: &std::path::Path) {
    let source = "# Lens notes\n\nA darker sky brings out the faintest stars.\n\n> Let your eyes adjust to the dark.\n> Start with the widest lens.\n\n~~~rust\nfn magnification(objective: f64, lens: f64) -> f64 {\n    objective / lens\n}\n~~~\n\nRecord the result in \u{60}observations.md\u{60}.";
    for (name, width, height, dark) in [
        ("writing.png", 740., 485., false),
        ("writing-compact-dark.png", 390., 580., true),
    ] {
        let handle = capture_note(cx, source, width, height, dark);
        let at = source.find(" brings").unwrap();
        handle
            .update(cx, |e, _, cx| {
                e.input.select(at, false).unwrap();
                cx.notify();
            })
            .unwrap();
        draw(cx, handle);
        let (origin, scale) = handle
            .update(cx, |e, w, _| {
                (
                    e.viewport
                        .borrow()
                        .position(TextPoint::new(at, Affinity::Right))
                        .unwrap(),
                    w.scale_factor(),
                )
            })
            .unwrap();
        let visible = cx.capture_screenshot(handle.into()).unwrap();
        visible.save(output.with_file_name(name)).unwrap();
        cx.advance_clock(Duration::from_millis(750));
        draw(cx, handle);
        let hidden = cx.capture_screenshot(handle.into()).unwrap();
        let mut changed = 0;
        for (x, y, pixel) in visible.enumerate_pixels() {
            if pixel != hidden.get_pixel(x, y) {
                let local = point(gpui::px(x as f32 / scale), gpui::px(y as f32 / scale)) - origin;
                assert!(
                    local.x.abs() <= px(2.) && local.y >= px(0.) && local.y <= px(25.),
                    "blink changed content outside the caret at {local:?}"
                );
                changed += 1;
            }
        }
        assert!(changed > 10, "caret did not paint in {name}");
    }
}
