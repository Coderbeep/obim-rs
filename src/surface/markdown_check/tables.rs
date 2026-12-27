use super::*;

impl Check {
    fn grip(&mut self, line: usize, column: Option<usize>) -> Point<Pixels> {
        self.with(|e, _, _| e.viewport.borrow().grip_point(line, column))
            .unwrap_or_else(|| panic!("missing table handle for {line}/{column:?}"))
    }
    fn press(&mut self, position: Point<Pixels>) {
        self.mouse(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        }));
    }
    fn pull(&mut self, position: Point<Pixels>) {
        self.mouse(PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        }));
    }
    fn release(&mut self, position: Point<Pixels>) {
        self.mouse(PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            modifiers: Modifiers::default(),
        }));
    }
    pub(super) fn grips() {
        for eol in ["\n", "\r\n"] {
            let source = [
                "Start",
                "",
                "Name | Count | Notes",
                ":--|--:|:--:",
                "Comet 🪐|25|Longer text that should wrap over a few lines",
                "Moon|1|a\\|b",
                "Orion|12|one<br>two",
                "",
                "End",
            ]
            .join(eol);
            let mut t = Self::new(&source, 540., 560.);
            t.select(4, 1);
            let initial = t.state();
            let from = t.grip(4, None);
            let to = t.grip(6, None);
            t.press(from);
            t.pull(to);
            assert!(t.with(|e, _, _| e.gripping()));
            assert_eq!(t.state(), initial);
            t.key("escape");
            t.release(to);
            assert_eq!(t.state(), initial);
            assert!(!t.with(|e, _, _| e.gripping()));
            t.drag(from, to);
            assert_eq!(t.cell(1, 0), "Moon");
            assert_eq!(t.cell(3, 0), "Comet 🪐");
            assert_eq!(t.cell(1, 2), "a|b");
            assert_eq!(t.cell(2, 2), "one\ntwo");
            let moved = t.state();
            t.key("cmd-c");
            let copied = t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap());
            assert!(copied.contains("Comet 🪐") && !copied.contains("Moon"));
            t.key("cmd-z");
            assert_eq!(t.state(), initial);
            t.key("cmd-shift-z");
            assert_eq!(t.state(), moved);
            t.key("cmd-z");
            // The moving strip crosses a neighboring midpoint with its
            // leading edge. The pointer can still be shy of that midpoint.
            let moon = t.grip(5, None);
            t.drag(moon, point(moon.x, to.y - px(4.)));
            assert_eq!(t.cell(2, 0), "Orion");
            assert_eq!(t.cell(3, 0), "Moon");
            t.key("cmd-z");
            assert_eq!(t.state(), initial);

            let from = t.grip(2, Some(2));
            let to = t.grip(2, Some(0));
            t.drag(from, to);
            assert_eq!(t.cell(0, 0), "Notes");
            assert_eq!(t.cell(0, 1), "Name");
            assert_eq!(t.cell(0, 2), "Count");
            assert_eq!(t.cell(2, 0), "a|b");
            t.key("cmd-c");
            let copied = t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap());
            assert!(
                copied.contains("Notes")
                    && copied.contains("one<br>two")
                    && !copied.contains("Count")
            );
            t.key("cmd-z");
            assert_eq!(t.state(), initial);
            t.press(from);
            t.pull(to);
            t.pull(from);
            t.release(from);
            assert_eq!(t.state(), initial);
            // A retracted drag must leave keyboard input with the editor.
            t.key("right");
            assert_eq!(t.range(), 4..4);
            t.click(from);
            t.key("end");
            t.key("enter");
            assert!(!t.text().contains("Notes"));
            t.key("cmd-z");
            assert_eq!(t.text(), source);
            t.key("ctrl-cmd-r");
            assert!(t.with(|e, _, _| e.viewport.borrow().grip_point(2, Some(0)).is_none()));
            t.drag(from, to);
            assert_eq!(t.text(), source);
        }
        println!(
            "Passed nonadjacent row and column drags, mixed-height cells, strip copy, cancellation, menus, read-only and undo/redo with LF and CRLF"
        );
    }
}

impl Check {
    fn scroll_pixels(&mut self, position: Point<Pixels>, x: f32, y: f32, shift: bool) {
        self.mouse(PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            modifiers: Modifiers {
                shift,
                ..Default::default()
            },
            ..Default::default()
        }));
    }
    fn tick_drag(&mut self, n: usize) {
        for _ in 0..n {
            self.cx.advance_clock(Duration::from_millis(32));
            self.frame();
        }
    }

    pub(super) fn scroll_grids() {
        let text = "start\n\n| A | B | C | D | E | F | G | H |\n| - | - | - | - | - | - | - | - |\n| one | two | three | four | five | six | seven | eight |\n\nend";
        let mut t = Self::new(text, 375., 430.);
        let at = text.find("one").unwrap();
        t.select(at, at);
        let y = t.point(at).y;
        let pos = point(px(240.), y + px(8.));
        let before = t.grip(2, Some(0));
        assert!(t.with(|e, _, _| e.viewport.borrow().grip_point(2, Some(7)).is_none()));
        t.scroll_pixels(pos, -750., 0., false);
        let right = t.grip(2, Some(7));
        assert!(right.x < px(375.));
        assert_eq!(t.point(at).y, y);
        t.scroll_pixels(pos, 0., 850., true);
        assert_eq!(t.grip(2, Some(0)), before);
        let initial = t.state();
        let left = t.with(|e, _, _| e.thumb_center());
        t.press(left);
        assert!(t.with(|e, _, _| e.dragging_thumb()));
        t.pull(point(px(380.), left.y + px(30.)));
        assert_eq!(t.grip(2, Some(7)), right);
        t.key("escape");
        t.release(left);
        assert_eq!(t.grip(2, Some(7)), right);
        let end = t.with(|e, _, _| e.thumb_center());
        assert!(end.x > left.x);
        t.key("ctrl-cmd-r");
        t.scroll_pixels(pos, -750., 0., false);
        assert_eq!(t.with(|e, _, _| e.thumb_center()), end);
        t.drag(end, point(px(0.), end.y - px(19.)));
        assert_eq!(t.with(|e, _, _| e.thumb_center()), left);
        t.key("ctrl-cmd-r");
        assert_eq!(t.grip(2, Some(0)), before);
        assert_eq!(t.state(), initial);
        assert!(!t.with(|e, _, _| e.dragging_thumb()));
        for col in ["two", "three", "four", "five", "six", "seven", "eight"] {
            t.key("tab");
            let end = text.find(col).unwrap() + col.len();
            assert_eq!(t.range(), end..end);
            let pos = t.point(end);
            assert!(pos.x > px(28.) && pos.x < px(348.), "{col} {pos:?}");
        }
        let eight = text.find("eight").unwrap();
        let p = t.point(eight + 2) + point(px(0.), px(7.));
        t.click(p);
        assert_eq!(t.range(), eight + 2..eight + 2);
        t.key("x");
        assert_eq!(t.cell(1, 7), "eixght");
        t.key("cmd-z");
        assert_eq!(t.text(), text);
        t.select(at, at);
        assert_eq!(t.grip(2, Some(0)), before);
        let p = point(px(351.), before.y);
        t.press(before);
        t.pull(p);
        t.tick_drag(27);
        assert!(t.grip(2, Some(7)).x < px(375.));
        t.release(p);
        assert_eq!(t.cell(0, 7), "A");
        assert_eq!(t.cell(1, 0), "two");
        assert_eq!(t.cell(1, 7), "one");
        t.key("cmd-z");
        assert_eq!(t.text(), text);
        let text = format!(
            "start\n\n| No | Object |\n| - | - |\n{}\nend",
            (0..25)
                .map(|i| format!("| {i} | Item {i} |\n"))
                .collect::<String>()
        );
        let mut t = Self::new(&text, 470., 275.);
        let first = t.grip(4, None);
        t.press(first);
        let last = point(first.x, px(273.));
        t.pull(last);
        t.tick_drag(56);
        assert_eq!(t.text(), text);
        t.release(last);
        assert_eq!(t.cell(25, 1), "Item 0");
        t.key("cmd-z");
        assert_eq!(t.text(), text);
        println!(
            "Passed horizontal pan, read-only scrollbar drag, Shift-wheel, Tab reveal, hit testing, row and column drag autoscroll, header reordering and undo in narrow tables"
        );
    }
}

impl Check {
    pub(super) fn retained_rectangles() {
        let source = "top\n\n| A | B | C |\n| - | - | - |\n| Cat | Dog | Elmo |\n| Sun | Moon | Earth |\n\nend";
        let mut t = Self::new(source, 610., 420.);
        let at = |t: &mut Self, word: &str| {
            let i = t.text().find(word).unwrap();
            t.point(i + 1) + point(px(0.), px(8.))
        };
        let p = at(&mut t, "Cat");
        let q = at(&mut t, "Earth");
        t.drag(q, p);
        t.key("cmd-x");
        assert_eq!(t.cell(1, 0), "");
        assert_eq!(t.cell(2, 2), "");
        t.key("cmd-v");
        assert_eq!(t.cell(1, 0), "Cat");
        assert_eq!(t.cell(2, 2), "Earth");
        t.key("cmd-c");
        let paste = t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap());
        assert!(paste.contains("Cat") && paste.contains("Earth"));
        t.key("right");
        let dog = t.text().find("Dog").unwrap();
        assert_eq!(t.range(), dog..dog);
        t.key("cmd-z");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        t.drag(p, q);
        t.key("backspace");
        t.key("delete");
        assert_eq!(t.text().lines().count(), 6);
        assert_eq!(t.cell(0, 0), "A");
        t.key("cmd-z");
        assert_eq!(t.cell(2, 2), "");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        let b = at(&mut t, "B");
        let moon = at(&mut t, "Moon");
        t.drag(b, moon);
        t.key("backspace");
        t.key("backspace");
        assert_eq!(t.cell(0, 1), "C");
        assert_eq!(t.cell(1, 1), "Elmo");
        t.key("cmd-z");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        let a = at(&mut t, "A");
        t.drag(a, q);
        t.key("delete");
        t.key("delete");
        assert_eq!(t.text(), "top\n\n\n\nend");
        t.key("cmd-z");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        println!(
            "Passed rectangle cut and paste, reverse anchor, retained outlines, repeated Delete on full rows, columns and whole tables, and undo"
        );
    }
}

pub(super) fn capture_drag(cx: &mut HeadlessAppContext, output: &std::path::Path) {
    let source = "# Observing log\n\nA clear night on the ridge.\n\n| Target | Lens | Magnification | Details |\n| :-- | :-- | --: | :-- |\n| Moon | 25 mm | 32× | Waxing crescent |\n| Mars | 10 mm | 80× | Pale orange |\n| Saturn | 5 mm | 160× | Rings visible |\n| Pleiades | 25 mm | 32× | Seven stars |\n| Jupiter | 10 mm | 80× | Four moons |\n\nNext time, sketch the rings at **160×**.";
    let handle = capture_note(cx, source, 805., 490., false);
    let at = |i| source.lines().take(i).map(|s| s.len() + 1).sum::<usize>();
    handle
        .update(cx, |e, _, cx| {
            e.input.select(at(2), false).unwrap();
            cx.notify();
        })
        .unwrap();
    draw(cx, handle);
    for (name, first, last, offset) in [
        (
            "table-drag.png",
            (8, None),
            (6, None),
            point(px(19.), px(10.)),
        ),
        (
            "column-drag.png",
            (4, Some(3)),
            (4, Some(1)),
            point(px(32.), px(13.)),
        ),
    ] {
        let (a, b) = handle
            .update(cx, |e, _, _| {
                let v = e.viewport.borrow();
                (
                    v.grip_point(first.0, first.1).unwrap(),
                    v.grip_point(last.0, last.1).unwrap(),
                )
            })
            .unwrap();
        for event in [
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: a,
                click_count: 1,
                ..Default::default()
            }),
            PlatformInput::MouseMove(MouseMoveEvent {
                position: b + offset,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }),
        ] {
            cx.update_window(handle.into(), |_, w, cx| {
                w.dispatch_event(event, cx);
            })
            .unwrap();
            draw(cx, handle);
        }
        assert!(handle.update(cx, |e, _, _| e.gripping()).unwrap());
        cx.capture_screenshot(handle.into())
            .unwrap()
            .save(output.with_file_name(name))
            .unwrap();
        handle
            .update(cx, |e, w, cx| e.menu_key("escape", w, cx))
            .unwrap();
        draw(cx, handle);
    }
    assert_eq!(handle.update(cx, |e, _, _| e.input.text()).unwrap(), source);
}

impl Check {
    pub(super) fn edge_tables() {
        for note in [
            "| First | Second |\r\n| --- | --- |",
            "| First | Second |\r\n| --- | --- |\r\n| A | B |",
            "First | Second\r\n--- | ---\r\nA | B",
        ] {
            let mut t = Self::new(note, 560., 420.);
            let first = t.grip(0, Some(0));
            assert_eq!(t.visible(0), "First");
            assert_eq!(t.text(), note);
            let before = t.with(|e, _, _| e.input.session.snapshot().revision);
            assert_eq!(before, Revision(0));
            let header = note.find("First").unwrap();
            let final_cell = if note.contains("A | B") {
                "B"
            } else {
                "Second"
            };
            let last = note.find(final_cell).unwrap() + final_cell.len();
            t.click(point(first.x, px(7.)));
            assert_eq!(t.range(), 0..0);
            t.key("cmd-x");
            assert_eq!(t.text(), note);
            t.key("down");
            assert_eq!(t.range(), header..header);
            assert_eq!(t.grip(0, Some(0)), first);
            t.key("up");
            t.point(0);
            assert_eq!(t.grip(0, Some(0)), first);
            t.set_clipboard("Above\nHere");
            t.key("cmd-v");
            assert_eq!(t.text(), format!("Above\r\nHere\r\n\r\n{note}"));
            t.key("cmd-z");
            assert_eq!(t.text(), note);
            t.select(last, last);
            t.key("down");
            assert_eq!(t.range(), note.len()..note.len());
            let below = t.point(note.len());
            assert_eq!(t.grip(0, Some(0)), first);
            t.key("up");
            assert_eq!(t.range(), last..last);
            t.click(below + point(px(10.), px(7.)));
            assert_eq!(t.range(), note.len()..note.len());
            t.key("cmd-v");
            assert_eq!(t.text(), format!("{note}\r\n\r\nAbove\r\nHere"));
            t.key("cmd-z");
            assert_eq!(t.text(), note);
        }

        let source = "Choose here\n\n| A | B |\n| - | - |\n| Cat | Dog |\n\nEnd";
        for (line, col) in [(2, Some(1)), (4, None)] {
            let mut t = Self::new(source, 610., 420.);
            t.select_many(
                vec![Selection::range(6, 0), Selection::caret(source.len())],
                0,
            );
            let before = t.state();
            let grip = t.grip(line, col);
            t.click(grip);
            assert_eq!(t.state(), before);
            t.key("enter");
            assert_ne!(t.text(), source);
            let edited = t.state();
            t.key("cmd-z");
            assert_eq!(
                t.state(),
                before,
                "menu action must preserve original selection"
            );
            t.key("cmd-shift-z");
            assert_eq!(t.state(), edited);
        }
        println!(
            "Passed document-edge grid margins, header-only tables, CRLF paste, stable grip positions and menu Undo restoring multiple selections"
        );
    }
}

impl Check {
    fn copied(&mut self) -> String {
        self.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap())
    }

    pub(super) fn cell_actions() {
        let source = "top\n\n| A | B | C |\n| - | - | - |\n| **Cat** | Dog | first<br>last |\n| Sun | Moon | Earth |\n\nend";
        let at = |t: &mut Self, word: &str| {
            let i = t.text().find(word).unwrap();
            t.point(i + 1) + point(px(0.), px(7.))
        };
        let mut t = Self::new(source, 610., 420.);
        for (i, c, name) in [
            (2, None, "Row 1 options"),
            (4, None, "Row 2 options"),
            (2, Some(2), "Column 3 options"),
        ] {
            let p = t.grip(i, c);
            let node = t.with(|e, w, cx| e.inspect_grip(p, true, w, cx)).unwrap();
            assert_eq!(node.label(), Some(name));
            assert_eq!(node.role(), Role::Button);
            assert!(node.supports_action(AccessibleAction::Click));
            assert_eq!(node.is_expanded(), Some(false));
            t.frame();
            assert_eq!(
                t.with(|e, w, cx| e.inspect_grip(p, false, w, cx))
                    .unwrap()
                    .is_expanded(),
                Some(true)
            );
            t.key("escape");
            assert_eq!(
                t.with(|e, w, cx| e.inspect_grip(p, false, w, cx))
                    .unwrap()
                    .is_expanded(),
                Some(false)
            );
            t.key("down");
            assert_eq!(
                t.with(|e, w, cx| e.inspect_grip(p, false, w, cx))
                    .unwrap()
                    .is_expanded(),
                Some(true)
            );
            t.key("escape");
            t.key("escape");
            assert_eq!(t.range(), 0..0);
        }
        println!(
            "Passed table grip AccessKit button labels, activation, expanded state, Escape and keyboard reopening"
        );
        for (word, count, expected) in [
            ("Cat", 2, "Cat"),
            ("Cat", 3, "**Cat**"),
            ("Dog", 3, "Dog"),
            ("last", 3, "last"),
            ("first", 3, "first"),
        ] {
            t.select(0, 0);
            let p = at(&mut t, word);
            t.click_event(p, Modifiers::default(), count);
            assert_eq!(&source[t.range()], expected);
            t.key("cmd-c");
            assert_eq!(t.copied(), expected);
            t.key("x");
            assert_eq!(t.cell(2, 2), "Earth");
            t.key("cmd-z");
            assert_eq!(t.text(), source);
        }
        let dog = at(&mut t, "Dog");
        let earth = at(&mut t, "Earth");
        t.drag(dog, earth);
        let before = t.state();
        t.right_click(dog);
        t.key("enter");
        assert_eq!(t.state(), before);
        let copied = t.copied();
        assert!(copied.contains("Dog") && copied.contains("Earth") && !copied.contains("Cat"));
        t.right_click(earth);
        t.key("down");
        t.key("enter");
        assert_eq!(t.cell(1, 1), "");
        assert_eq!(t.cell(2, 2), "");
        assert_eq!(t.copied(), copied);
        t.key("cmd-z");
        assert_eq!(t.state(), before);
        t.drag(dog, earth);
        let raw = "| U | V |\n| - | - |\n| a | b |";
        t.set_clipboard(raw);
        t.key("cmd-shift-v");
        for (r, c) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
            assert_eq!(t.cell(r, c), raw);
        }
        t.key("cmd-z");
        assert_eq!(t.text(), source);

        t.click(dog);
        let initial = t.state();
        t.set_clipboard(raw);
        t.key("cmd-v");
        assert_eq!(t.cell(1, 1), "U");
        assert_eq!(t.cell(2, 2), "b");
        t.key("cmd-c");
        let pasted = t.copied();
        assert!(pasted.contains("U") && pasted.contains("b") && !pasted.contains("Cat"));
        t.key("cmd-z");
        assert_eq!(t.state(), initial);
        let original = t.state();
        for (line, column, inc, other) in [(5, None, "Earth", "Dog"), (2, Some(0), "Sun", "Moon")] {
            let grip = t.grip(line, column);
            t.click(grip);
            for k in ["end", "up", "up", "enter"] {
                t.key(k);
            }
            let value = t.copied();
            assert!(value.contains(inc) && !value.contains(other), "{value}");
            assert_eq!(t.state(), original);
        }
        for k in ["shift-f10", "end", "up", "up", "up", "up", "enter"] {
            t.key(k);
        }
        let full = t.copied();
        assert!(full.contains("A") && full.contains("Earth") && !full.contains("top"));
        assert_eq!(t.state(), original);
        for k in ["shift-f10", "end", "up", "up", "up", "enter"] {
            t.key(k);
        }
        assert_eq!(t.text(), "top\n\n\n\nend");
        t.key("cmd-z");
        assert_eq!(t.state(), original);

        let mut t = Self::new(source, 488., 213.);
        let grip = t.grip(2, Some(1));
        t.click(grip);
        let scroll = t.with(|e, _, _| e.menu_scroll());
        assert_eq!(scroll.top_item(), 0);
        let cursor = scroll.bounds().center();
        t.scroll_pixels(cursor, 0., -380., false);
        assert!(
            scroll.top_item() > 0,
            "menu should be scrollable by pointer"
        );
        t.key("home");
        assert_eq!(scroll.top_item(), 0);
        t.key("end");
        assert!(
            scroll.top_item() > 0,
            "keyboard selection should be kept visible"
        );
        t.key("escape");
        assert_eq!(t.text(), source);
        println!(
            "Passed word and line clicks inside formatted and multiline cells, rectangle context copy and cut, literal paste, grip copies, whole table removal, menu scrolling and undo"
        );
    }
}

impl Check {
    pub(super) fn local_grid_edits() {
        let unsorted = "top\n\n|Object|Type|\n|---|---|\n|M5|A|\n|M10|B|\n|M2|C|\n|M2|D|\n\nend";
        let mut menu = Self::new(unsorted, 550., 440.);
        menu.select(3, 0);
        let original = menu.state();
        for (index, order) in [(4, ["C", "D", "A", "B"]), (5, ["B", "A", "C", "D"])] {
            let col = menu.grip(2, Some(0));
            menu.click(col);
            menu.key("home");
            for _ in 0..index {
                menu.key("down");
            }
            menu.key("enter");
            assert_eq!(menu.cell(0, 0), "Object");
            for (i, label) in order.iter().enumerate() {
                assert_eq!(menu.cell(i + 1, 1), *label);
            }
            menu.key("cmd-z");
            assert_eq!(menu.state(), original);
        }
        println!("Passed both localized column menu sorts, numeric order, stable ties and Undo");
        let compact = "top\n\n|A|B|\n|-|-|\n|Cat|Dog|\n\nbottom";
        let a = compact.find("Cat").unwrap() + 1;
        let mut t = Self::new(compact, 570., 400.);
        t.set_clipboard("a");
        for key in ["a", "cmd-v", "cmd-shift-v"] {
            t.select(a + 1, a);
            t.key(key);
            assert_eq!(t.range(), a + 1..a + 1);
            assert_eq!(t.text(), compact);
            assert_eq!(
                t.with(|e, _, _| e.input.session.snapshot().revision),
                Revision(0)
            );
        }

        let dog = t.point(compact.find("Dog").unwrap() + 1) + point(px(0.), px(8.));
        let cat = t.point(a) + point(px(0.), px(8.));
        t.drag(dog, cat);
        let outline = t.with(|e, _, _| e.markdown.as_ref().unwrap().cells.unwrap());
        let initial = t.state();
        // A wide clipboard pasted across an outline must not clear cells,
        // pad the entire grid or create an Undo entry.
        t.set_clipboard(&"X".repeat(350_000));
        t.with(|e, w, cx| e.menu_key("cmd-v", w, cx));
        draw(&mut t.cx, t.window);
        t.with(|e, _, _| {
            assert!(std::mem::take(&mut e.error).contains("selected cells"));
            assert_eq!(e.markdown.as_ref().unwrap().cells, Some(outline));
            assert_eq!(e.input.session.snapshot().revision, Revision(0));
        });
        assert_eq!(t.state(), initial);
        t.key("s");
        assert_eq!(t.cell(1, 0), "Cats");
        assert_eq!(t.cell(1, 1), "Dog");
        t.key("cmd-z");
        assert_eq!(t.text(), compact);

        // Re-padding the source must not cause Core Text to measure every
        // cell in a long table. Use unique strings to expose eager shaping.
        for rows in [10, 300] {
            let mut source = String::from("top\n\n|A|B|C|\n|-|-|-|\n");
            for i in 0..rows {
                source.push_str(&format!("|Item {i:03}|B{i}|C{i}|\n"));
            }
            source.push_str("\nbottom");
            let mut t = Self::new(&source, 570., 400.);
            let at = source.find("Item 000").unwrap() + 1;
            t.select(at, at);
            let metrics =
                |t: &mut Self| t.with(|e, _, _| e.markdown.as_ref().unwrap().layout_counts());
            let (cached, before) = metrics(&mut t);
            assert!(
                cached < 25 && before < 75,
                "{rows}: {cached} rows, {before} shapes"
            );
            let start = t.state();
            t.key("x");
            let (cached, after) = metrics(&mut t);
            assert!(
                cached < 25 && after - before <= 4,
                "{rows}: {cached} rows, {} new shapes",
                after - before
            );
            assert_eq!(t.cell(1, 0), "Ixtem 000");
            let changed = t.state();
            t.key("cmd-z");
            assert_eq!(t.state(), start);
            t.key("cmd-shift-z");
            assert_eq!(t.state(), changed);
            t.key("cmd-z");
            t.set_clipboard("| X | Y |\n| - | - |\n| Z | W |");
            t.key("cmd-v");
            assert_eq!(t.cell(1, 0), "X");
            assert_eq!(t.cell(2, 1), "W");
            assert_eq!(t.cell(rows, 2), format!("C{}", rows - 1));
            t.key("cmd-z");
            assert_eq!(t.state(), start);
            let from = t.grip(4, None);
            let to = t.grip(6, None);
            t.drag(from, to);
            assert_eq!(t.cell(3, 0), "Item 000");
            assert_eq!(t.cell(rows, 2), format!("C{}", rows - 1));
            t.key("cmd-z");
            assert_eq!(t.state(), start);
        }
        println!(
            "Passed unchanged cell edits, rejected oversized rectangle paste, typing after reverse drag and bounded layout on 10/300-row grids"
        );
    }
}
