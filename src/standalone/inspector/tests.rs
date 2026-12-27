use super::{Detail, Markdown, Rows, Tab};
use obim_native_editor::Session;

fn parse(text: &str) -> Markdown {
    Markdown::parse(&Session::new("note".into(), text).snapshot())
}

#[test]
fn outline_uses_real_headings_and_reopens_only_when_structure_changes() {
    let source = "---\r\ntitle: Source\r\n---\r\n# Title ###\r\nBody\r\n\r\n## First\r\n#### Deep\r\n~~~\r\n# Example\r\n~~~\r\n\r\nAfter\r\n=====\r\n";
    let mut rows = Rows::project(&parse(source), Tab::Outline);
    let structure: Vec<_> = rows
        .items
        .iter()
        .map(|r| (r.label.as_str(), r.depth, r.branch()))
        .collect();
    assert_eq!(
        structure,
        [
            ("Title", 0, true),
            ("First", 1, true),
            ("Deep", 2, false),
            ("After", 0, false)
        ]
    );
    assert_eq!(rows.current(1), None);
    assert_eq!(rows.current(7), Some(2));
    rows.folded.insert(0);
    rows.filter();
    assert_eq!(rows.visible, [0, 3]);
    assert_eq!(rows.current(7), Some(0));
    let mut body = Rows::project(&parse(&source.replace("Body", "🪐 New text")), Tab::Outline);
    body.inherit_folds(&rows);
    assert_eq!(body.visible, [0, 3]);
    assert!(body.items[3].at > rows.items[3].at);
    let mut changed = Rows::project(&parse(&source.replace("Deep", "Changed")), Tab::Outline);
    changed.inherit_folds(&rows);
    assert_eq!(changed.visible, [0, 1, 2, 3]);
}

#[test]
fn checklist_counts_descendants_across_ordinary_lists_and_ignores_fences() {
    let text = "# 🌌\r\n- [ ] Parent\r\n  - Plain\r\n    - [X] One\r\n      - [x] Two\r\n  - [ ] Three\r\n- [x] Four\r\n\r\n~~~md\r\n- [ ] Example\r\n~~~\r\n";
    let rows = Rows::project(&parse(text), Tab::Checklist);
    assert_eq!(rows.items.len(), 5);
    assert!(matches!(
        rows.items[0].detail,
        Detail::Check {
            done: 2,
            total: 3,
            ..
        }
    ));
    assert!(matches!(
        rows.items[1].detail,
        Detail::Check {
            done: 1,
            total: 1,
            ..
        }
    ));
    // The plain list item has no checkbox. Do not draw a phantom task level.
    assert_eq!(rows.items[1].depth, 1);
    assert_eq!(rows.items[2].depth, 2);
    assert_eq!(rows.task_guides(1).collect::<Vec<_>>(), [true]);
    assert_eq!(rows.task_guides(2).collect::<Vec<_>>(), [false, true]);
    assert_eq!(rows.task_guides(3).collect::<Vec<_>>(), [false]);
    assert!(rows.task_guides(4).next().is_none());
    for row in rows.items {
        let Detail::Check { marker, .. } = row.detail else {
            panic!()
        };
        assert!(matches!(
            &text[marker - 1..marker + 2],
            "[X]" | "[x]" | "[ ]"
        ));
        assert!(text[row.at..].lines().next().unwrap().ends_with(&row.label));
    }
}

#[test]
fn links_keep_authored_order_destinations_and_source_offsets() {
    let text = "Звёзды [local](notes.md#deep) and [[Sky|chart]].\n![image](star.png) `[code](x)`\n\n[Web](https://example.org)\n";
    let rows = Rows::project(&parse(text), Tab::Links);
    assert_eq!(rows.items.len(), 4);
    let mut previous = 0;
    for (row, want) in
        rows.items
            .iter()
            .zip(["notes.md#deep", "Sky", "star.png", "https://example.org"])
    {
        assert!(row.at > previous);
        previous = row.at;
        let Detail::Link {
            destination,
            image,
            wiki,
            ..
        } = &row.detail
        else {
            panic!()
        };
        assert_eq!(destination, want);
        assert_eq!(*wiki, want == "Sky");
        assert_eq!(*image, want == "star.png");
        assert!(text[row.at..].starts_with(['[', '!']));
    }
}

#[test]
fn task_link_rows_are_hidden_without_shifting_other_property_source_offsets() {
    let source = "---\ntype: task\nobim-task-id: own\nowner: Ada\ntask-depends-on: [other]\ntask-blocked-by: Review\n---\n";
    let rows = Rows::project(&parse(source), Tab::Properties);
    assert_eq!(
        rows.items
            .iter()
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        ["type", "owner", "task-blocked-by"]
    );
    assert_eq!(rows.items[1].at, source.find("owner:").unwrap());
    assert_eq!(rows.items[2].at, source.find("task-blocked-by:").unwrap());
    assert_eq!(rows.visible, [0, 1, 2]);
    assert_eq!(rows.additions, ["tags", "status"]);
}

#[test]
fn properties_use_exact_ranges_for_flow_keys_and_show_raw_unsupported_values() {
    let source = "---\n{名字: '夏', 'a: b': true, tags: {nested: value}}\n---\nBody";
    let rows = Rows::project(&parse(source), Tab::Properties);
    assert_eq!(rows.items.len(), 3);
    assert_eq!(rows.items[1].at, source.find("'a: b'").unwrap());
    assert_eq!(rows.items[2].at, source.find("tags").unwrap());
    assert!(matches!(&rows.items[2].detail, Detail::Property(text) if text == "{nested: value}"));

    let source = "---\ncustom:\n  first: 'Unmodified'\n  second: true\n---\nBody";
    let rows = Rows::project(&parse(source), Tab::Properties);
    assert!(matches!(&rows.items[0].detail, Detail::Property(text)
        if text.contains("first: 'Unmodified'\n  second: true")));
}

#[test]
fn properties_preserve_order_and_distinguish_invalid_missing_and_large_headers() {
    let doc = parse("---\r\ntitle: 'M 42'\r\ntags: [sky, deep]\r\nrating: 4\r\n---\r\n# Notes");
    let rows = Rows::project(&doc, Tab::Properties);
    let values: Vec<_> = rows
        .items
        .iter()
        .map(|r| {
            let Detail::Property(value) = &r.detail else {
                panic!()
            };
            (r.label.as_str(), value.as_str())
        })
        .collect();
    assert_eq!(
        values,
        [("title", "M 42"), ("tags", "sky, deep"), ("rating", "4")]
    );
    for source in [
        "---\na: [\n---\n",
        "---\n- entry\n---\n",
        "---\na: 1\na: 2\n---\n",
        "---\nunfinished: true",
    ] {
        let bad = Rows::project(&parse(source), Tab::Properties);
        assert!(bad.items.is_empty() && bad.error.is_some());
        assert!(bad.additions.is_empty());
    }
    for source in ["# Plain", "---\n---\n", "---\n# comment\n---\n"] {
        let empty = Rows::project(&parse(source), Tab::Properties);
        assert!(empty.items.is_empty() && empty.error.is_none());
        assert_eq!(empty.additions, ["tags", "status"]);
    }
    let long = format!("---\nvalue: {}\n---\n", "a".repeat(65536));
    assert!(
        Rows::project(&parse(&long), Tab::Properties)
            .error
            .is_some()
    );
}

#[cfg(feature = "markdown-check")]
mod host {
    use super::*;
    use crate::standalone::{Document, explorer::check::Check, inspector::Action};
    use obim_native_editor::{Edit, Selection, SelectionSet, surface::EditorMode};

    fn note(host: &mut Check, text: &str) {
        host.update(|app, w, cx| {
            let session = Session::new("note".into(), text);
            app.present((Document::blank().0, session), None, false, w, cx);
        });
        host.draw();
    }

    #[test]
    fn inspector_pointer_keyboard_and_board_roundtrip() {
        super::super::check::run(None);
    }

    #[test]
    fn inspector_property_input_keeps_keyboard_when_its_row_scrolls_offscreen() {
        let mut host = Check::new(None, 1180., 700.);
        let fields = (0..100)
            .map(|i| format!("key{i}: value\n"))
            .collect::<String>();
        let source = format!("---\nstatus: Draft\ntags: []\n{fields}---\nBody");
        note(&mut host, &source);
        for key in ["ctrl-cmd-i", "right", "right", "right", "home", "space"] {
            host.key(key);
        }
        host.update(|app, w, cx| {
            assert!(app.inspector_input_focused(w, cx));
            app.inspector.panel().reveal(84);
            cx.notify();
        });
        host.draw();
        host.update(|app, w, cx| {
            let list = app.inspector.panel().wrapped.as_ref().unwrap();
            assert!(list.logical_scroll_top().item_ix > 0);
            assert!(app.inspector_input_focused(w, cx));
        });
        host.key("x");
        host.key("enter");
        host.update(|app, w, cx| {
            assert!(app.inspector.focus.is_focused(w));
            assert_eq!(
                app.editor.read(cx).input.text(),
                source.replace("Draft", "\"x\"")
            );
        });
    }

    #[test]
    fn inspector_properties_wrap_tags_lists_and_multiline_yaml_without_moving_the_source() {
        let mut host = Check::new(None, 1180., 700.);
        let source = "---\nstatus: Draft\ntags: [fieldwork, observing, equipment, travel, telescope]\nplaces: [Venus, Mercury, Neptune, Saturn, Jupiter, Earth]\ncustom:\n  first: sun\n  second: moon\n---\nBody";
        note(&mut host, source);
        host.key("ctrl-cmd-i");
        for _ in 0..3 {
            host.key("right");
        }
        host.update(|app, _, cx| {
            let list = app.inspector.panel().wrapped.as_ref().unwrap();
            let one_line = list.bounds_for_item(0).unwrap().size.height;
            for i in [1, 2, 3] {
                assert!(list.bounds_for_item(i).unwrap().size.height > one_line);
            }
            assert_eq!(app.editor.read(cx).input.text(), source);
        });
        // Confirming the existing status must preserve the authored scalar.
        host.key("home");
        host.key("space");
        host.update(|app, w, cx| assert!(app.inspector_input_focused(w, cx)));
        host.key("enter");
        host.update(|app, w, cx| {
            assert!(app.inspector.focus.is_focused(w));
            assert_eq!(app.editor.read(cx).input.text(), source);
        });
        host.key("end");
        host.key("enter");
        host.update(|app, w, cx| {
            let e = app.editor.read(cx);
            assert!(e.has_focus(w));
            assert_eq!(e.input.range().start, source.find("custom:").unwrap());
        });
    }

    #[test]
    fn inspector_property_reveals_the_input_inside_a_tall_tag_row() {
        let mut host = Check::new(None, 1180., 700.);
        let tags = (0..35)
            .map(|i| format!("long-observation-{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!("---\ntags: [{tags}]\nstatus: Draft\n---\nBody");
        note(&mut host, &source);
        host.update(|app, _, _| app.inspector.settings.width = super::super::MIN);
        for key in ["ctrl-cmd-i", "right", "right", "right", "home", "space"] {
            host.key(key);
        }
        let group = host.update(|app, _, _| app.inspector.bounds.groups[0].get());
        let field = host.active_property_bounds();
        assert!(
            field.bottom() <= group.bottom() && field.top() >= group.top(),
            "{field:?} outside {group:?}"
        );
        host.key("a");
        host.key("b");
        assert_eq!(host.active_property_bounds(), field);
        host.key("escape");
        host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), source));
    }

    #[test]
    fn inspector_property_removes_only_the_clicked_occurrence_and_undo_restores_source() {
        let mut host = Check::new(None, 1180., 700.);
        let source = "---\ntags: [sky, sky, dusk]\nstatus: Draft\n---\nBody";
        note(&mut host, source);
        for key in ["ctrl-cmd-i", "right", "right", "right", "end", "space"] {
            host.key(key);
        }
        let x = f32::from(host.active_property_bounds().left());
        host.key("escape");
        let y = host.update(|app, _, _| {
            app.inspector
                .panel()
                .wrapped
                .as_ref()
                .unwrap()
                .bounds_for_item(0)
                .unwrap()
                .top()
                + super::super::px(14.)
        });
        // The remove affordance follows the three letters in the first tag.
        host.click(x + 39., y.into());
        host.update(|app, w, cx| {
            assert!(app.inspector.focus.is_focused(w));
            assert_eq!(
                app.editor.read(cx).input.text(),
                source.replace("[sky, sky, dusk]", "[\"sky\", \"dusk\"]")
            );
        });
        host.key("cmd-z");
        host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), source));
    }

    #[test]
    fn minimum_properties_split_keeps_the_input_and_accept_and_cancel_buttons_reachable() {
        use super::super::{MIN, Placement, dock};

        let mut host = Check::new(None, 1180., 700.);
        let source = "---\ntags: [fieldwork, observing, equipment, travel, telescope, optics]\nstatus: Draft\n---\nBody";
        note(&mut host, source);
        host.key("ctrl-cmd-i");
        host.update(|app, _, cx| {
            let settings = &mut app.inspector.settings;
            settings.width = MIN;
            assert!(settings.place(Tab::Properties, Placement::Split(0)));
            settings.resize_pair(0, &[700., 700.], -700.);
            cx.notify();
        });
        host.draw();
        let group = host.update(|app, _, _| app.inspector.bounds.groups[0].get());
        // The measurement is inside the panel's one-pixel borders.
        assert_eq!(f32::from(group.size.height) + 2., dock::MIN_PANE);
        let y = f32::from(group.top()) + dock::HEADER + 16.;
        host.key("home");
        host.key("space");
        host.update(|app, w, cx| assert!(app.inspector_input_focused(w, cx)));
        host.key("a");
        host.key("b");
        host.key("cmd-a");
        // Clicking inside the field clears its selection. A focused but
        // clipped field would replace "ab" with "z" instead of appending.
        let input = host.active_property_bounds();
        assert!((f32::from(input.center().y) - y).abs() < 3.);
        host.click(f32::from(input.left()) + 38., y);
        host.key("z");
        host.click_property_action(true);
        let changed = host.update(|app, w, cx| {
            assert!(app.inspector.focus.is_focused(w));
            let text = app.editor.read(cx).input.text();
            assert!(text.contains("abz"), "{text}");
            assert!(text.contains("optics") && text.ends_with("status: Draft\n---\nBody"));
            text
        });
        host.key("end");
        host.key("space");
        host.update(|app, w, cx| assert!(app.inspector_input_focused(w, cx)));
        host.key("cmd-a");
        host.key("x");
        host.click_property_action(false);
        host.update(|app, w, cx| {
            assert!(!app.inspector_input_focused(w, cx));
            assert_eq!(app.editor.read(cx).input.text(), changed);
        });
    }

    #[test]
    fn inspector_properties_clear_quick_edits_while_yaml_is_unfinished() {
        let mut host = Check::new(None, 1180., 700.);
        note(&mut host, "Body");
        host.key("ctrl-cmd-i");
        for _ in 0..3 {
            host.key("right");
        }
        host.update(|app, _, cx| {
            let rows = &app.inspector.panel().rows;
            assert_eq!(rows.additions, ["tags", "status"]);
            app.editor.update(cx, |e, cx| {
                let revision = e.input.session.snapshot().revision;
                e.apply_host_edit(revision, Edit::new(0..0, "---\n"), cx)
                    .unwrap();
            });
        });
        host.draw();
        host.update(|app, _, _| {
            let rows = &app.inspector.panel().rows;
            assert!(rows.error.is_some());
            assert!(rows.additions.is_empty());
        });
        host.key("cmd-z");
        host.update(|app, _, _| {
            let rows = &app.inspector.panel().rows;
            assert!(rows.error.is_none());
            assert_eq!(rows.additions, ["tags", "status"]);
        });
    }

    #[test]
    fn inspector_wraps_checklist_labels_and_reveals_unmeasured_keyboard_targets() {
        let mut host = Check::new(None, 1180., 700.);
        let source = format!(
            "- [ ] {}\n{}- [ ] Last\n",
            "Observe the moon and the outer planets. ".repeat(5),
            "- [x] Short\n".repeat(90)
        );
        note(&mut host, &source);
        host.key("ctrl-cmd-i");
        host.key("right");
        host.update(|app, _, _| {
            let list = app.inspector.panel().wrapped.as_ref().unwrap();
            let first = list.bounds_for_item(0).unwrap();
            let short = list.bounds_for_item(1).unwrap();
            assert!(first.size.height > short.size.height);
            assert!(list.bounds_for_item(91).is_none());
        });
        host.key("end");
        host.key("space");
        host.update(|app, _, cx| {
            let list = app.inspector.panel().wrapped.as_ref().unwrap();
            assert!(list.bounds_for_item(91).is_some());
            assert!(app.editor.read(cx).input.text().ends_with("- [x] Last\n"));
        });
        host.key("home");
        host.key("enter");
        host.update(|app, w, cx| {
            let e = app.editor.read(cx);
            assert!(e.has_focus(w));
            assert_eq!(e.input.range().start, 0);
        });
    }

    #[test]
    fn inspector_properties_follow_draft_edits_and_reuse_unchanged_headers() {
        let mut host = Check::new(None, 1180., 700.);
        let source = "---\ntitle: ☀\n---\n\nBody";
        note(&mut host, source);
        host.key("ctrl-cmd-i");
        for _ in 0..3 {
            host.key("right");
        }
        let (original, label) = host.update(|app, _, cx| {
            let row = &app.inspector.panel().rows.items[0];
            assert!(matches!(&row.detail, Detail::Property(value) if value == "☀"));
            let target = app.inspector.target(0).unwrap();
            app.editor.update(cx, |e, cx| {
                e.apply_host_edit(
                    target.revision,
                    Edit::new(source.len()..source.len(), " text"),
                    cx,
                )
                .unwrap();
            });
            (target, row.label.as_ptr())
        });
        host.draw();
        host.update(|app, w, cx| {
            assert_eq!(app.inspector.panel().rows.items[0].label.as_ptr(), label);
            let revision = app.inspector.target(0).unwrap().revision;
            assert_ne!(revision, original.revision);
            app.inspector_action(original, Action::Jump, w, cx);
            assert!(app.inspector.focus.is_focused(w));
            let start = source.find('☀').unwrap();
            app.editor.update(cx, |e, cx| {
                e.apply_host_edit(revision, Edit::new(start..start + "☀".len(), "☾"), cx)
                    .unwrap();
            });
        });
        host.draw();
        host.update(|app, _, _| {
            let item = &app.inspector.panel().rows.items[0];
            assert!(matches!(&item.detail, Detail::Property(value) if value == "☾"));
        });
        host.key("down");
        host.key("enter");
        host.update(|app, w, cx| {
            let e = app.editor.read(cx);
            assert!(e.has_focus(w));
            assert_eq!(e.input.range().start, source.find("title:").unwrap());
        });
    }

    #[test]
    fn inspector_rejects_replaced_edited_read_only_and_held_targets() {
        let mut host = Check::new(None, 1180., 700.);
        note(&mut host, "- [ ] Old\n");
        host.key("ctrl-cmd-i");
        host.key("right");
        let first = host.update(|app, _, _| app.inspector.target(0).unwrap());
        note(&mut host, "- [ ] New\n");
        host.update(|app, w, cx| {
            let next = app.inspector.target(0).unwrap();
            assert_eq!(next.revision, first.revision);
            assert_ne!(next.owner, first.owner);
            app.inspector_action(first, Action::Toggle, w, cx);
            assert_eq!(app.editor.read(cx).input.text(), "- [ ] New\n");
            app.editor.update(cx, |e, cx| {
                e.apply_host_edit(next.revision, Edit::new(0..0, "- [ ] Other\n"), cx)
                    .unwrap();
            });
            app.inspector_action(next, Action::Toggle, w, cx);
            assert_eq!(app.editor.read(cx).input.text(), "- [ ] Other\n- [ ] New\n");
            app.editor.update(cx, |e, cx| {
                e.input.session.set_read_only(true).unwrap();
                cx.notify();
            });
        });
        host.draw();
        host.update(|app, w, cx| {
            let target = app.inspector.target(1).unwrap();
            assert_eq!(app.inspector.panel().rows.items[1].label, "New");
            app.inspector_action(target, Action::Toggle, w, cx);
            app.inspector_action(target, Action::Jump, w, cx);
            assert_eq!(app.editor.read(cx).input.range().start, 12);
            app.editor.update(cx, |e, _| {
                e.input.session.set_read_only(false).unwrap();
                e.input.dragging = true;
            });
            app.inspector_action(target, Action::Toggle, w, cx);
            app.editor.update(cx, |e, _| e.input.dragging = false);
            assert_eq!(app.editor.read(cx).input.text(), "- [ ] Other\n- [ ] New\n");
        });
    }

    #[test]
    fn inspector_preserves_reverse_and_multiple_selections_across_edits_and_undo() {
        let mut host = Check::new(None, 1180., 700.);
        let source = "# Ä\r\n\r\n- [ ] One\r\n\r\nLong section\r\n";
        let last = source.find("Long").unwrap();
        let selection = SelectionSet::new(
            vec![Selection::caret(0), Selection::range(last + 4, last)],
            1,
        )
        .unwrap();
        note(&mut host, source);
        host.key("ctrl-cmd-i");
        host.key("right");
        host.update(|app, _, cx| {
            app.editor.update(cx, |editor, cx| {
                let rev = editor.input.session.snapshot().revision;
                editor
                    .input
                    .session
                    .select_many(rev, selection.clone())
                    .unwrap();
                cx.notify();
            });
        });
        host.key("down");
        host.key("space");
        host.update(|app, _, cx| {
            let e = app.editor.read(cx);
            assert_eq!(e.input.text(), source.replace("[ ]", "[x]"));
            assert_eq!(e.input.session.selections(), &selection);
            assert!(matches!(
                app.inspector.panel().rows.items[0].detail,
                Detail::Check { checked: true, .. }
            ));
        });
        host.key("cmd-z");
        host.update(|app, _, cx| {
            let e = app.editor.read(cx);
            assert_eq!(e.input.text(), source);
            assert_eq!(e.input.session.selections(), &selection);
        });
    }

    #[test]
    fn inspector_keeps_the_same_parse_in_source_mode_and_suppresses_plain_and_large_documents() {
        let mut host = Check::new(None, 1180., 700.);
        note(&mut host, "# Page\n\n## Chapter\n");
        host.key("cmd-alt-i");
        let first = host.update(|app, _, _| app.inspector.doc.clone().unwrap());
        host.key("ctrl-cmd-/");
        host.update(|app, _, cx| {
            assert_eq!(app.inspector.mode, EditorMode::Source);
            assert!(std::rc::Rc::ptr_eq(
                app.inspector.doc.as_ref().unwrap(),
                &first
            ));
            app.editor
                .update(cx, |editor, cx| editor.set_mode(EditorMode::PlainText, cx));
        });
        host.draw();
        host.update(|app, _, cx| {
            assert!(app.inspector.doc.is_none());
            assert!(app.inspector.target(0).is_none());
            app.editor
                .update(cx, |editor, cx| editor.set_mode(EditorMode::Markdown, cx));
        });
        host.draw();
        host.update(|app, _, _| assert_eq!(app.inspector.panel().rows.visible.len(), 2));
        note(&mut host, &"text\n".repeat(40_001));
        host.update(|app, _, _| {
            assert!(app.inspector.doc.is_none());
            assert!(app.inspector.panel().rows.items.is_empty());
        });
    }

    #[test]
    fn inspector_link_rows_jump_to_the_source_line_and_report_blocked_opens() {
        let mut host = Check::new(None, 1180., 700.);
        let source = "# Page\n\n🌘 Go [here](#missing) or [there](custom:never).\n";
        note(&mut host, source);
        host.key("ctrl-cmd-i");
        host.key("right");
        host.key("right");
        host.key("down");
        host.key("alt-enter");
        host.update(|app, w, _| {
            assert!(app.inspector.focus.is_focused(w));
            assert_eq!(
                app.inspector.error,
                Some((Tab::Links, "Section not found in this note."))
            );
        });
        host.key("down");
        host.key("alt-enter");
        host.update(|app, _, _| {
            assert_eq!(
                app.inspector.error,
                Some((
                    Tab::Links,
                    "This link type cannot be opened from the sidebar."
                ))
            );
        });
        host.key("enter");
        host.update(|app, w, cx| {
            let e = app.editor.read(cx);
            assert!(e.has_focus(w));
            assert_eq!(e.input.range().start, source.find('🌘').unwrap());
            assert!(app.inspector.error.is_none());
        });
    }

    #[test]
    fn inspector_guarded_section_links_reject_reserved_filenames() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let name = "Field #1.md";
        let source = "[Section](#section)\n\n## Section\n";
        std::fs::write(root.join(name), source).unwrap();
        let mut host = Check::new(None, 1180., 700.);
        host.choose(&root);
        host.row(name);
        host.key("ctrl-cmd-i");
        host.key("right");
        host.key("right");
        host.key("down");
        host.key("alt-enter");
        host.update(|app, w, cx| {
            assert!(app.inspector.focus.is_focused(w));
            let (tab, message) = app.inspector.error.unwrap();
            assert_eq!(tab, Tab::Links);
            assert!(message.starts_with("Rename the note"));
            assert_eq!(app.editor.read(cx).input.range().start, 0);
        });
    }

    #[test]
    fn inspector_link_jumps_and_opening_use_the_document_source_and_guarded_host() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(
            root.join("Source.md"),
            "# Page\n\nGo to [Section](#section).\n\n[Next](Next.md)\n\n## Section\n",
        )
        .unwrap();
        std::fs::write(root.join("Next.md"), "## New note\n").unwrap();
        let mut host = Check::new(None, 1180., 700.);
        host.choose(&root);
        host.row("Source.md");
        host.key("ctrl-cmd-i");
        host.key("right");
        host.key("right");
        host.key("down");
        host.key("alt-enter");
        host.update(|app, w, cx| {
            let e = app.editor.read(cx);
            assert!(e.has_focus(w));
            assert_eq!(
                e.input.range().start,
                e.input.text().rfind("Section").unwrap()
            );
            assert!(!app.changed(cx));
        });
        host.key("ctrl-cmd-i");
        host.key("end");
        host.key("alt-enter");
        host.update(|app, _, cx| {
            assert_eq!(app.editor.read(cx).input.text(), "## New note\n");
            assert!(app.inspector.panel().rows.items.is_empty());
            assert_eq!(app.inspector.settings.tab, Tab::Links);
        });
    }
}
