//! Exercise the real native controls in an offscreen GPUI window.
use super::{PathBuf, Site};
use crate::standalone::explorer::check::Check;

impl Check {
    pub(in crate::standalone) fn active_property_bounds(&mut self) -> gpui::Bounds<gpui::Pixels> {
        let bounds = self.update(|app, _, _| app.details.draft.as_ref().unwrap().anchor.get());
        assert!(!bounds.is_empty(), "property editor must be visible");
        bounds
    }

    pub(in crate::standalone) fn click_property_action(&mut self, accept: bool) {
        let field = self.active_property_bounds();
        let size = super::metrics::COMPACT;
        let x = field.right() - super::px(3. + if accept { size / 2. } else { size * 1.5 });
        self.click(x.into(), field.center().y.into());
    }

    fn click_first_match(&mut self) {
        let field = self.active_property_bounds();
        let list = self.update(|app, _, _| {
            let d = app.details.draft.as_ref().unwrap();
            assert!(!d.matches.is_empty());
            d.scroll.0.borrow().base_handle.bounds()
        });
        assert!(!list.is_empty());
        assert!(
            !field.intersects(&list),
            "suggestions must leave the field visible"
        );
        self.click(
            list.center().x.into(),
            (list.top() + super::px(super::metrics::CONTROL / 2.)).into(),
        );
    }

    fn details_y(&mut self, index: usize) -> f32 {
        let row = self.details_row(index);
        let y = self.update(|app, _, _| row.center().y + app.details.scroll.offset().y);
        f32::from(y)
    }

    fn detail_click(&mut self, index: usize, x: f32, delta: f32) {
        let y = self.details_y(index);
        self.click(x, y + delta);
    }

    pub(in crate::standalone) fn details_row(
        &mut self,
        index: usize,
    ) -> gpui::Bounds<gpui::Pixels> {
        self.update(|app, _, _| {
            app.details
                .scroll
                .bounds_for_item(index)
                .expect("visible Details row")
        })
    }
}

const TITLE: f32 = super::AppView::NOTE_HEADING_HEIGHT;

const NOTE: &str = "---\ntype: Note\nstatus: Draft # keep\ntags: [fieldwork, orion, telescope]\nobserved: 2026-12-19\nexposures: 42\nreviewed: false\n---\n# Observing plan\n\nThe moon sets at 21:40. Start with the **Orion Nebula**, then move west.\n\n## Before sunset\n\n- [x] Pack the red torch\n- [ ] Prepare the refractor\n- [ ] Check the weather forecast\n\n## At the telescope\n\nUse the wide eyepiece first, then switch to higher magnification.\n";

// A fresh note and existing workspace values exercise both ways of
// filling a property. Every action here targets a rendered control.
fn quick_properties(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    std::fs::create_dir(&root).unwrap();
    let note = "Meet at the north ridge before sunset. The moon rises at 20:15.\n\n## Equipment\n\n- [x] Tripod\n- [ ] Telescope\n- [ ] Red torch\n- [ ] Spare batteries\n";
    for (name, body) in [
        ("Observing plan", note),
        ("Orion", "---\ntags: [sky, dusk]\nstatus: Ready\n---\n"),
        (
            "Star charts",
            "---\ntags: [desk, telescope]\nstatus: In review\n---\n",
        ),
        ("Equipment", "---\ntags: [fieldwork]\nstatus: Draft\n---\n"),
    ] {
        std::fs::write(root.join(format!("{name}.md")), body).unwrap();
    }
    let mut host = Check::new(output, 1366., 820.);
    host.update(|_, w, _| w.activate_window());
    host.choose(&root);
    host.row("Observing plan.md");
    host.update(|app, _, cx| {
        app.explorer.shown = false;
        cx.notify();
    });
    for key in ["ctrl-cmd-i", "right", "right", "right", "escape"] {
        host.key(key);
    }
    host.capture("properties-actions.png");
    host.click(1320., 66.);
    host.key("tab");
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Inspector).unwrap();
        assert!(matches!(&d.control, super::Control::Value { key, .. } if key == "status"));
        assert_eq!(app.editor.read(cx).input.text(), note);
    });
    host.key("shift-tab");
    host.advance(160);
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Inspector).unwrap();
        assert_eq!(d.tags.ranked, [d.matches[0]]);
        assert_eq!(d.options[d.matches[0]].key, "telescope");
        assert!(d.suggestion().is_none());
        assert_eq!(app.editor.read(cx).input.text(), note);
    });
    host.capture("properties-tag-menu.png");
    for key in ["s", "k"] {
        host.key(key);
    }
    host.update(|app, _, _| {
        let d = app.details.draft(Site::Inspector).unwrap();
        assert_eq!(d.matches.len(), 3);
        assert!(d.suggestion().is_none());
        assert_eq!(d.options[d.matches[0]].key, "sky");
    });
    host.capture("properties-filtered.png");
    host.click_first_match();
    let first = format!("---\ntags: [\"sky\"]\n---\n{note}");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), first));
    host.capture("properties-tag-saved.png");
    host.click(1320., 66.);
    for key in ["m", "o", "o", "n"] {
        host.key(key);
    }
    host.capture("properties-add-another.png");
    host.key("tab");
    let both = first.replace("[\"sky\"]", "[\"sky\", \"moon\"]");
    host.update(|app, w, cx| {
        assert!(app.inspector_input_focused(w, cx));
        assert_eq!(app.editor.read(cx).input.text(), both);
    });
    for key in ["r", "e", "down"] {
        host.key(key);
    }
    host.update(|app, _, _| {
        let d = app.details.draft(Site::Inspector).unwrap();
        assert_eq!(d.suggestion(), Some("Ready"));
    });
    let status_input = host.active_property_bounds();
    // Two short tags and their add action should still fit on one line.
    assert!((f32::from(status_input.center().y) - 100.).abs() <= 1.);
    host.capture("properties-status-menu.png");
    host.click_property_action(true);
    let saved = both.replace("]\n---", "]\nstatus: \"Ready\"\n---");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), saved));
    host.capture("properties-saved.png");
    host.update(|app, _, cx| {
        app.appearance(Some(true), cx);
        cx.notify();
    });
    host.draw();
    host.click(1320., 100.);
    host.capture("properties-status-dark.png");
    for key in ["r", "e", "enter"] {
        host.key(key);
    }
    host.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.text(),
            saved.replace("Ready", "re")
        )
    });
    for previous in [saved.as_str(), &both, &first, note] {
        host.key("cmd-z");
        host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), previous));
    }
}

fn tag_suggestions(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let note = "---\ntags: [fieldwork]\nstatus: Atlas\n---\n# Telescope setup\n\nUse the telescope for fieldwork.\n";
    std::fs::write(root.join("Observing plan.md"), note).unwrap();
    std::fs::write(
        root.join("Index.md"),
        "---\ntags: [Atlas, Fieldwork, Telescope, winter, world, writing, xray, youth, zone]\n---\n",
    )
    .unwrap();
    let mut host = Check::new(output, 1160., 700.);
    host.choose(&root);
    host.row("Observing plan.md");
    let open = |host: &mut Check| {
        host.update(|app, w, cx| app.edit_property(Some("tags"), w, cx));
        host.draw();
    };
    open(&mut host);
    host.advance(160);
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        // Exclude the assigned tag even under another spelling. The word
        // "Atlas" only occurs in YAML, so it remains a plain option.
        assert_eq!(d.tags.ranked, [d.matches[0]]);
        assert_eq!(
            d.matches
                .iter()
                .map(|&i| d.options[i].key.as_str())
                .collect::<Vec<_>>(),
            [
                "Telescope",
                "Atlas",
                "winter",
                "world",
                "writing",
                "xray",
                "youth",
                "zone"
            ]
        );
        assert!(d.suggestion().is_none());
        assert_eq!(app.editor.read(cx).input.text(), note);
    });
    host.capture("details-suggested-tags.png");
    host.click_first_match();
    host.advance(160);
    host.update(|app, _, cx| {
        assert!(app.editor.read(cx).input.text().contains("\"Telescope\""));
        let d = app.details.draft(Site::Header).unwrap();
        assert!(d.tags.ranked.is_empty());
        assert!(d.options.iter().all(|o| o.key != "Telescope"));
    });
    host.key("cmd-z");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), note));

    // Hovering a row before the recommendation arrives keeps its click
    // target still. Only the matching row gets the Suggested label.
    open(&mut host);
    let list = host.update(|app, _, _| {
        let d = app.details.draft(Site::Header).unwrap();
        d.scroll.0.borrow().base_handle.bounds()
    });
    host.hover(
        list.center().x.into(),
        (list.top() + super::px(super::metrics::CONTROL / 2.)).into(),
    );
    host.advance(160);
    host.update(|app, _, _| {
        let d = app.details.draft(Site::Header).unwrap();
        assert_eq!(d.options[d.matches[0]].key, "Atlas");
        assert_eq!(d.tags.ranked, [d.matches[1]]);
    });
    host.click_first_match();
    host.update(|app, _, cx| assert!(app.editor.read(cx).input.text().contains("\"Atlas\"")));
    host.key("cmd-z");

    // Deliver a delayed answer while a typed prefix is active. The
    // recommendation only moves up after the user clears the input.
    open(&mut host);
    host.key("w");
    host.key("down");
    host.update(|app, _, cx| {
        let d = app.details.draft.as_mut().unwrap();
        d.finish_tag_suggestions(vec!["Telescope".into(), "unseen".into()], cx);
        assert_eq!(d.tags.ranked.len(), 1);
        assert_eq!(d.matches.len(), 3);
        assert_eq!(d.suggestion(), Some("winter"));
    });
    host.key("backspace");
    host.update(|app, _, _| {
        let d = app.details.draft(Site::Header).unwrap();
        assert_eq!(d.options[d.matches[0]].key, "Telescope");
        assert!(d.suggestion().is_none());
    });
    host.key("escape");
    host.key("escape");

    // Delayed ranking leaves a scrolled menu in place, even when no
    // individual row has been selected with the keyboard yet.
    open(&mut host);
    let list = host.update(|app, _, _| {
        let d = app.details.draft(Site::Header).unwrap();
        d.scroll.0.borrow().base_handle.clone()
    });
    let bottom = -list.max_offset().y;
    assert!(bottom < super::px(0.));
    list.set_offset(gpui::point(super::px(0.), bottom));
    host.advance(160);
    assert_eq!(list.offset().y, bottom);
    host.key("escape");
    host.key("escape");

    // A user who starts navigating immediately keeps their chosen row.
    open(&mut host);
    host.key("down");
    host.advance(160);
    host.update(|app, _, _| {
        let d = app.details.draft(Site::Header).unwrap();
        assert_eq!(d.suggestion(), Some("Atlas"));
        assert!(d.tags.ranked.is_empty());
    });
    host.key("escape");
    host.key("escape");
    open(&mut host);
    host.advance(160);
    host.key("down");
    host.update(|app, _, cx| {
        app.decisions.tags = false;
        app.refresh_tag_suggestions(cx);
        let d = app.details.draft(Site::Header).unwrap();
        assert!(d.tags.ranked.is_empty());
        assert_eq!(d.suggestion(), Some("Telescope"));
        assert_eq!(app.editor.read(cx).input.text(), note);
    });
}

// Measure actual input frames. Switching between name, value and a
// saved tag should never move text into a different column.
fn property_alignment(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let source = "---\nauthor: Jules\ntarget: Orion\n---\n";
    std::fs::write(root.join("Start here.md"), source).unwrap();
    let mut host = Check::new(output, 1280., 720.);
    host.choose(&root);
    host.row("Start here.md");
    host.update(|app, w, cx| {
        app.explorer.shown = false;
        app.start_name(Some("author"), w, cx);
    });
    host.draw();
    let name = host.active_property_bounds();
    host.update(|app, w, cx| app.edit_property(Some("target"), w, cx));
    host.draw();
    let value = host.active_property_bounds();
    let add = host.details_row(3);
    host.detail_click(3, f32::from(add.left()) + 14., 0.);
    let draft = host.active_property_bounds();
    assert_eq!(draft.left(), name.left());
    assert_eq!(draft.right(), name.right());
    assert_eq!(draft.center().y, add.center().y);
    for key in ["t", "a", "g", "s", "enter", "shift-tab", "escape"] {
        host.key(key);
    }
    assert_eq!(host.active_property_bounds(), draft);
    host.capture("details-adding-tags.png");
    host.key("tab");
    assert_eq!(host.active_property_bounds().left(), value.left());
    assert_eq!(host.active_property_bounds().center().y, draft.center().y);
    for key in ["s", "k", "y"] {
        host.key(key);
    }
    host.capture("details-tag-value.png");
    host.key("enter");
    host.capture("details-added-tags.png");
    host.update(|app, _, cx| assert!(app.editor.read(cx).input.text().contains("tags: [\"sky\"]")));
    host.detail_click(3, f32::from(value.left()) + 10., 0.);
    let tag = host.active_property_bounds();
    assert_eq!(tag.left(), value.left());
    assert_eq!(tag.center().y, draft.center().y);

    // Cancel should stay under the pointer as the checkmark appears.
    let x = f32::from(tag.right()) - 15.;
    host.detail_click(3, x, 0.);
    host.update(|app, _, _| assert!(app.details.draft(Site::Header).is_none()));
    for keys in [&["x"][..], &["x", "tab", "a"][..]] {
        host.update(|app, w, cx| app.edit_property(None, w, cx));
        host.draw();
        for key in keys {
            host.key(key);
        }
        host.detail_click(4, x, 0.);
        host.update(|app, _, cx| {
            assert!(app.details.draft(Site::Header).is_none());
            assert!(!app.editor.read(cx).input.text().contains("x:"));
        });
    }
}

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    Check::check_property_search(output.clone());
    tag_suggestions(output.clone());
    property_alignment(output.clone());
    quick_properties(output.clone());
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("Observing plan.md"), NOTE).unwrap();
    std::fs::write(
        root.join("Sky atlas.md"),
        "---\nstatus: Published\ntags: [sky, winter]\n---\n# Sky atlas",
    )
    .unwrap();
    std::fs::write(
        root.join("Cross Entropy Loss.md"),
        "---\ntags: [algorithm, loss]\n---\nCompare the predicted probabilities with the labels.",
    )
    .unwrap();
    field_controls(output.clone(), &root);
    disclosure_continuity(output.clone(), &root);
    compact_details(output.clone(), &root);
    let mut host = Check::new(output, 1280., 800.);
    host.update(|_, w, _| w.activate_window());
    host.draw();
    host.choose(&root);
    host.row("Observing plan.md");
    host.key("ctrl-cmd-i");
    for _ in 0..3 {
        host.key("right");
    }
    host.key("escape");
    let body = host.update(|app, _, _| app.tabs.panes[0].body.get());
    let toolbar = host.details_row(0);
    host.capture_checked("details-summary.png", |frame| {
        let scale = frame.width() as f32 / 1280.;
        let pixel = |x: f32, y: f32| frame.get_pixel((x * scale) as u32, (y * scale) as u32);
        let edge = f32::from(body.left());
        let bottom = f32::from(body.bottom());
        // Both outer corners blend into the window. There is one shared
        // frame around the tabs and document, even with multiple children.
        let outside = pixel(edge + 20., 3.);
        assert_eq!(pixel(edge + 2., 10.), outside);
        assert_eq!(pixel(edge + 2., bottom - 2.), outside);
        let paper = pixel(edge + 26., bottom - 8.);
        assert_ne!(paper, outside);
        // Any rule under the title or disclosure would cross this blank
        // part of the column, to the right of the tags.
        let x = f32::from(toolbar.right()) - 25.;
        for y in (f32::from(body.top()) as u32 + 5)..(f32::from(toolbar.bottom()) as u32 + 16) {
            assert_eq!(pixel(x, y as f32), paper, "unexpected rule at y={y}");
        }
    });
    host.click(435., 157.);
    host.update(|app, w, cx| {
        let input = app.explorer.name_field().unwrap().read(cx);
        assert!(input.has_focus(w));
        assert_eq!(input.input.text(), "Observing plan");
        let caret = input.input.range();
        assert!(caret.is_empty() && (1.."Observing plan".len()).contains(&caret.start));
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
    });
    host.capture("details-title.png");
    host.key("cmd-a");
    host.key("o");
    host.update(|app, _, cx| {
        assert_eq!(
            app.explorer.name_field().unwrap().read(cx).input.text(),
            "o"
        );
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
    });
    host.key("escape");
    // The disclosure keeps its full hit area when the sidebar shows the values.
    host.click(529., 100. + TITLE);
    host.update(|app, w, cx| {
        assert!(app.details.expanded);
        assert!(app.editor.read(cx).has_focus(w));
    });
    host.click(389., 100. + TITLE);
    host.update(|app, w, cx| {
        assert!(!app.details.expanded);
        assert!(app.editor.read(cx).has_focus(w));
    });
    host.key("up");
    host.capture("details-expanded.png");
    host.update(|app, _, _| assert!(app.details.expanded));
    host.key("home");
    host.key("down");
    host.key("enter");
    host.capture("details-suggestions.png");
    let value_left = host.active_property_bounds().left();
    host.update(|app, w, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert_eq!(d.field.read(cx).input.text(), "Draft");
        assert!(d.field.read(cx).has_focus(w));
        assert!(d.options.iter().any(|o| o.key == "Published"));
    });
    host.click_first_match();
    host.update(|app, w, cx| {
        assert_eq!(
            app.editor.read(cx).input.text(),
            NOTE.replace("Draft", "\"Published\"")
        );
        assert!(app.editor.read(cx).has_focus(w));
    });
    host.key("cmd-z");
    host.key("up");
    host.key("up");
    host.key("enter");
    host.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.text(),
            NOTE.replace("false", "true")
        )
    });
    host.key("cmd-z");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), NOTE));
    host.key("up");
    host.key("shift-f10");
    host.capture("details-field-menu.png");
    host.key("right");
    host.capture("details-types.png");
    host.key("left");
    host.key("escape");
    for control in [true, false] {
        host.context_click(gpui::point(gpui::px(393.), gpui::px(130. + TITLE)), control);
        host.update(|app, _, _| assert_eq!(app.details.menu.as_ref().unwrap().key, "status"));
        host.key("escape");
    }
    host.key("escape");
    host.detail_click(2, 558., 0.);
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        let selection = d.field.read(cx).input.range();
        assert!(selection.is_empty() && (1.."fieldwork".len()).contains(&selection.start));
        d.field.update(cx, |e, cx| {
            e.input.replace(None, "!").unwrap();
            cx.notify();
        });
    });
    host.draw();
    host.detail_click(1, 550., 0.);
    host.update(|app, w, cx| {
        assert!(app.editor.read(cx).input.text().contains('!'));
        let d = app.details.draft(Site::Header).unwrap();
        assert_eq!(d.control.row(), Some("status"));
        assert!(d.field.read(cx).has_focus(w));
    });
    host.key("escape");
    host.key("escape");
    host.key("escape");
    host.key("cmd-z");
    host.detail_click(3, 553., 0.);
    host.key("alt-down");
    host.capture("details-calendar.png");
    host.update(|app, _, _| assert!(app.details.draft(Site::Header).unwrap().calendar.is_some()));
    host.key("escape");
    host.key("escape");
    host.click(1230., 100.);
    host.capture("details-inspector.png");
    host.update(|app, w, cx| {
        assert!(app.inspector_input_focused(w, cx));
        let input = &app.details.draft(Site::Inspector).unwrap().field;
        assert!(super::Draft::replace_input(input, "Ready", cx));
    });
    host.draw();
    host.click_property_action(true);
    host.update(|app, w, cx| {
        assert!(app.inspector.focus.is_focused(w));
        assert_eq!(
            app.editor.read(cx).input.text(),
            NOTE.replace("Draft", "\"Ready\"")
        );
    });
    host.key("cmd-z");
    // Selecting a workspace suggestion with the keyboard and clicking
    // the checkmark must apply the selected option, not the typed prefix.
    host.click(1230., 100.);
    for key in ["p", "u", "b", "down"] {
        host.key(key);
    }
    host.update(|app, _, _| {
        assert_eq!(
            app.details.draft(Site::Inspector).unwrap().suggestion(),
            Some("Published")
        );
    });
    host.capture("details-inspector-suggestion.png");
    host.click_property_action(true);
    host.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.text(),
            NOTE.replace("Draft", "\"Published\"")
        )
    });
    host.key("cmd-z");
    host.key("escape");
    host.detail_click(6, 397., 0.);
    host.capture("details-new-field.png");
    host.update(|app, _, _| assert!(app.details.draft(Site::Header).is_some()));
    host.detail_click(6, 393., 0.);
    host.capture("details-new-field-types.png");
    host.update(|app, _, _| {
        assert_eq!(
            app.details.draft(Site::Header).unwrap().type_choice,
            Some(5)
        );
    });
    host.detail_click(6, 437., 123.);
    host.update(|app, w, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert_eq!(d.type_choice, None);
        assert!(d.has_focus(w, cx));
        assert_eq!(d.name_kind(""), super::FieldType::Number);
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
    });
    host.click_first_match();
    host.capture("details-priority.png");
    assert_eq!(host.active_property_bounds().left(), value_left);
    host.update(|app, w, cx| {
        let d = app
            .details
            .draft(Site::Header)
            .expect("Choosing a name should open its value");
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
        assert!(d.control.priority() && d.has_focus(w, cx));
        assert_eq!(d.suggestion(), Some("medium"));
    });
    host.click_first_match();
    host.update(|app, _, cx| {
        assert!(app.details.draft(Site::Header).is_none());
        assert!(
            app.editor
                .read(cx)
                .input
                .text()
                .contains("task-priority: \"high\"")
        );
    });
    host.key("cmd-z");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), NOTE));

    // Choosing the type after naming a custom field focuses the value.
    host.detail_click(6, 397., 0.);
    for key in ["s", "c", "o", "r", "e"] {
        host.key(key);
    }
    host.detail_click(6, 393., 0.);
    host.detail_click(6, 437., 123.);
    host.update(|app, w, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert!(d.has_focus(w, cx));
        assert_eq!(d.field.read(cx).input.text(), "0");
    });
    host.key("4");
    host.key("2");
    host.capture("details-add.png");
    let value = host.active_property_bounds();
    assert_eq!(value.left(), value_left);
    host.detail_click(6, f32::from(value.left()) - 25., 0.);
    host.update(|app, w, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert!(d.has_focus(w, cx));
        assert_eq!(d.field.read(cx).input.text(), "score");
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
    });
    host.detail_click(6, f32::from(value.left()) + 20., 0.);
    host.update(|app, w, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert!(d.has_focus(w, cx));
        assert_eq!(d.field.read(cx).input.text(), "42");
    });
    host.key("enter");
    host.update(|app, _, cx| assert!(app.editor.read(cx).input.text().contains("score: 42")));
    host.key("cmd-z");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), NOTE));
    host.click(877., 100. + TITLE);
    host.capture("details-yaml.png");
    host.update(|app, _, cx| assert!(app.editor.read(cx).frontmatter_source()));
    host.click(874., 100. + TITLE);
    host.update(|app, _, cx| {
        assert!(!app.editor.read(cx).frontmatter_source());
        app.appearance(Some(true), cx);
    });
    host.capture("details-dark.png");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), NOTE));
    // Reuse a real row to verify the clock popover without changing menu
    // positions in the other captures.
    host.update(|app, w, cx| {
        let edited = NOTE.replace("2026-12-19", "2026-12-19T17:22:30.120+01:00");
        app.editor.update(cx, |e, cx| {
            assert!(e.apply_frontmatter_edit(NOTE, &edited, cx))
        });
        app.appearance(Some(false), cx);
        app.edit_property(Some("observed"), w, cx);
    });
    host.draw();
    host.key("alt-down");
    let grid = host.update(|app, _, _| {
        app.details
            .draft(Site::Header)
            .unwrap()
            .calendar
            .as_ref()
            .unwrap()
            .bounds
            .get()
    });
    let right = f32::from(grid.right());
    host.detail_click(3, right - 18., 149.);
    host.capture("details-time.png");
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert_eq!(d.time_input().unwrap().read(cx).input.text(), "17:22:30");
        assert!(
            app.editor
                .read(cx)
                .input
                .text()
                .contains("2026-12-19T17:22:30.120+01:00")
        );
    });
    host.key("tab");
    host.update(|app, w, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        let clock = d.time_input().unwrap();
        assert!(clock.read(cx).has_focus(w));
        assert!(super::Draft::replace_input(clock, "00:01:02", cx));
    });
    host.draw();
    host.detail_click(3, right - 27., 280.);
    host.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.text(),
            NOTE.replace("2026-12-19", "2026-12-20T00:01:02.120+01:00")
        )
    });
    host.detail_click(4, 570., 0.);
    host.key("cmd-a");
    host.key("backspace");
    let row_height = host.update(|app, _, _| {
        assert_eq!(app.details.cursor, 4);
        app.details.scroll.bounds_for_item(4).unwrap().size.height
    });
    host.key("enter");
    host.capture("details-error.png");
    host.update(|app, w, cx| {
        assert_eq!(
            app.details.error(Site::Header),
            Some("Enter a valid number.")
        );
        let input = &app.details.draft(Site::Header).unwrap().field;
        assert!(input.read(cx).has_focus(w));
        let height = app.details.scroll.bounds_for_item(4).unwrap().size.height;
        assert!(height > row_height, "validation must be in the active row");
        assert!(super::Draft::replace_input(input, "81", cx));
    });
    host.draw();
    host.update(|app, _, _| {
        assert!(app.details.error(Site::Header).is_none());
        assert_eq!(
            app.details.scroll.bounds_for_item(4).unwrap().size.height,
            row_height
        );
    });
    host.key("enter");
    host.update(|app, _, cx| assert!(app.editor.read(cx).input.text().contains("exposures: 81")));
    host.detail_click(4, 428., 0.);
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert_eq!(d.field.read(cx).input.text(), "exposures");
        assert!(super::Draft::replace_input(&d.field, "frames", cx));
    });
    host.draw();
    host.detail_click(4, 393., 0.);
    host.update(|app, _, cx| {
        assert!(app.editor.read(cx).input.text().contains("frames: 81"));
        assert_eq!(app.details.menu.as_ref().unwrap().key, "frames");
    });
    host.detail_click(4, 393., 0.);
    host.update(|app, _, _| assert!(app.details.menu.is_none()));
    host.detail_click(4, 570., 0.);
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert!(super::Draft::replace_input(&d.field, "93", cx));
    });
    host.draw();
    host.detail_click(2, 618., 0.);
    host.update(|app, _, cx| {
        let note = app.editor.read(cx).input.text();
        assert!(
            note.contains("frames: 93") && !note.contains("fieldwork"),
            "{note}"
        );
    });
    host.key("cmd-z");
    host.update(|app, _, cx| {
        let note = app.editor.read(cx).input.text();
        assert!(note.contains("frames: 93") && note.contains("fieldwork"));
    });

    // Removing a tag must respect a rejected date in a different row.
    let invalid = "2026-02-31T00:01:02.120+01:00";
    let corrected = "2026-02-28T00:01:02.120+01:00";
    let before = host.update(|app, _, cx| app.editor.read(cx).input.text());
    host.detail_click(3, 553., 0.);
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert_eq!(d.control.row(), Some("observed"));
        assert!(super::Draft::replace_input(&d.field, invalid, cx));
    });
    host.draw();
    host.detail_click(2, 618., 0.);
    host.update(|app, w, cx| {
        assert!(app.details.error(Site::Header).is_some());
        let d = app.details.draft(Site::Header).unwrap();
        assert!(d.has_focus(w, cx));
        assert_eq!(d.field.read(cx).input.text(), invalid);
        assert_eq!(app.editor.read(cx).input.text(), before);
        assert!(super::Draft::replace_input(&d.field, corrected, cx));
    });
    host.draw();
    host.detail_click(2, 618., 0.);
    host.update(|app, _, cx| {
        let text = app.editor.read(cx).input.text();
        assert!(text.contains(corrected) && !text.contains("fieldwork"));
    });
}

fn field_controls(output: Option<PathBuf>, root: &std::path::Path) {
    let source = "---\nstatus: Draft\nlocations: [Lab, Observatory]\nobserved: 2026-12-19\nstarted: 2026-12-19T23:15:00-03:00\nexposures: 42\nreviewed: true\ntask-priority: medium\n---\n# Observing plan\n";
    let mut host = Check::new(output, 1280., 800.);
    host.choose(root);
    host.row("Observing plan.md");
    host.key("ctrl-cmd-i");
    host.key("escape");
    host.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            assert!(e.apply_frontmatter_edit(NOTE, source, cx))
        });
    });
    host.draw();
    host.detail_click(0, 400., 0.);
    host.update(|app, _, _| assert!(app.details.expanded));
    for (dark, open_name, closed_name) in [
        (false, "details-controls.png", "details-sidebar-closed.png"),
        (
            true,
            "details-controls-dark.png",
            "details-sidebar-closed-dark.png",
        ),
    ] {
        host.update(|app, _, cx| app.appearance(Some(dark), cx));
        for (visible, name) in [(true, open_name), (false, closed_name)] {
            host.hover(120., 340.);
            host.advance(200);
            let x = host.update(|app, _, _| {
                assert_eq!(app.inspector.visible, visible, "{name}");
                f32::from(app.tabs.panes[0].body.get().right()) - 20.
            });
            host.capture_checked(name, |frame| {
                let scale = frame.width() as f32 / 1280.;
                let pixel =
                    |x: f32, y: f32| frame.get_pixel((x * scale) as u32, (y * scale) as u32);
                let background = pixel(x - 180., 28.);
                for dx in [-11., 11.] {
                    for dy in [-9., 0., 9.] {
                        assert_eq!(
                            pixel(x + dx, 28. + dy),
                            background,
                            "inspector tile in {name}"
                        );
                    }
                }
                assert!(
                    (-7..=7).any(|dx| pixel(x + dx as f32, 28.) != background),
                    "missing icon in {name}"
                );
            });
            host.click(x, 28.);
        }
    }
    host.update(|app, _, cx| app.appearance(Some(false), cx));
    host.advance(200);
    let first = host.details_row(1);
    let x = f32::from(first.left()) + 14.;
    let y = f32::from(first.center().y);
    host.hover(x + 70., y);
    host.capture("details-row-hover.png");
    host.click(x, y);
    host.capture("details-text-menu.png");
    host.hover(x + 53., y + 42.);
    host.capture("details-text-types.png");
    host.update(|app, _, _| {
        assert!(matches!(
            app.details.menu.as_ref().map(|m| m.action),
            Some(super::FieldAction::Choose(_))
        ))
    });
    // Current type is disabled. Clicking Number reaches confirmation
    // through the nested menu without mutating the text on pointer down.
    host.click(x + 218., y + 189.);
    host.update(|app, _, cx| {
        assert!(app.details.menu.is_some());
        assert_eq!(app.editor.read(cx).input.text(), source);
    });
    host.click(x + 218., y + 129.);
    host.update(|app, _, cx| {
        assert!(matches!(
            app.details.menu.as_ref().map(|m| m.action),
            Some(super::FieldAction::Reset(super::FieldType::Number))
        ));
        assert_eq!(app.editor.read(cx).input.text(), source);
    });
    host.key("escape");
    host.detail_click(3, 647., 0.);
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Header).expect("calendar button");
        assert_eq!(d.control.row(), Some("observed"));
        assert!(d.calendar.is_some());
        assert_eq!(app.editor.read(cx).input.text(), source);
    });
    host.detail_click(3, 647., 0.);
    host.update(|app, _, _| {
        let d = app
            .details
            .draft(Site::Header)
            .expect("date field stays active");
        assert!(d.calendar.is_none(), "second click must close the calendar");
    });
    host.key("escape");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), source));
}

fn compact_details(output: Option<PathBuf>, root: &std::path::Path) {
    let mut host = Check::new(output, 330., 618.);
    host.choose(root);
    host.row("Observing plan.md");
    let row = host.details_row(0);
    host.capture("details-compact-summary.png");
    host.click(f32::from(row.left()) + 15., f32::from(row.center().y));
    let first = host.details_row(1);
    let bounds = host.update(|app, _, cx| {
        assert!(app.details.expanded);
        assert!(app.details.scroll.max_offset().y > gpui::px(0.));
        assert!(
            first.size.height > gpui::px(48.),
            "the value should sit below the name"
        );
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
        app.details.scroll.bounds()
    });
    let button = (f32::from(first.left()) + 14., f32::from(first.top()) + 16.);
    host.click(button.0, button.1);
    host.click(button.0 + 40., button.1 + 40.);
    host.capture("details-compact-types.png");
    host.update(|app, _, _| {
        assert!(matches!(
            app.details.menu.as_ref().map(|m| m.action),
            Some(super::FieldAction::Choose(_))
        ))
    });
    host.key("escape");
    host.key("escape");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), NOTE));
    let x = f32::from(bounds.right()) - 6.;
    host.hover(x, f32::from(bounds.center().y));
    host.capture("details-compact.png");
    host.click(x, f32::from(bounds.bottom()) - 6.);
    host.update(|app, _, cx| {
        assert!(app.details.scroll.offset().y < gpui::px(0.));
        let editor = app.editor.read(cx);
        assert_eq!(editor.scroll_position(), (0, 0.));
        assert_eq!(editor.input.text(), NOTE);
    });
    host.update(|app, w, cx| app.edit_property(Some("status"), w, cx));
    host.draw();
    let saved_left = host.active_property_bounds().left();
    host.key("cmd-a");
    host.key("z");
    host.update(|app, w, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert!(d.has_focus(w, cx));
        assert_eq!(d.field.read(cx).input.text(), "z");
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
    });
    host.key("escape");
    host.update(|app, w, cx| app.edit_property(None, w, cx));
    host.draw();
    let form = host.active_property_bounds();
    let choices = host.update(|app, _, _| {
        let d = app.details.draft(Site::Header).unwrap();
        d.scroll.0.borrow().base_handle.bounds()
    });
    assert!(!choices.is_empty() && !form.intersects(&choices));
    host.capture("details-compact-name.png");
    for key in ["s", "i", "t", "e", "tab"] {
        host.key(key);
    }
    let value = host.active_property_bounds();
    assert_eq!(value.left(), saved_left);
    assert!(value.top() > form.top() && value.bottom() <= form.bottom());
    assert!(value.right() <= bounds.right());
    host.capture("details-compact-value.png");
    host.key("escape");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), NOTE));
}

fn disclosure_continuity(output: Option<PathBuf>, root: &std::path::Path) {
    let prefs = tempfile::tempdir().unwrap();
    let store = crate::standalone::explorer::Store::at(prefs.path());
    let launch = || {
        let mut host = Check::new(output.clone(), 1280., 800.);
        host.update(|app, w, _| {
            app.explorer.store = store.clone();
            w.activate_window();
        });
        host.draw();
        host.choose(root);
        host
    };

    let mut host = launch();
    host.row("Cross Entropy Loss.md");
    host.capture("details-tags.png");
    let header = host.details_row(0);
    host.detail_click(0, f32::from(header.left()) + 25., 0.);
    host.update(|app, w, cx| {
        assert!(app.details.expanded);
        assert!(app.editor.read(cx).has_focus(w));
    });
    host.row("Observing plan.md");
    // Without an inspector the column is centered in the wider pane.
    host.capture("details-wide.png");
    host.click(438., 100. + TITLE);
    host.update(|app, _, _| {
        assert!(app.details.expanded);
        let row = app.details.scroll.bounds_for_item(0).unwrap();
        let body = app.tabs.panes[0].body.get();
        let inset = super::PlainTextEditor::markdown_page_inset(f32::from(body.size.width));
        assert_eq!(row.left() + gpui::px(6.), body.left() + gpui::px(inset));
    });
    host.row("Sky atlas.md");
    host.update(|app, _, _| assert!(!app.details.expanded));
    host.key("cmd-alt-left");
    host.update(|app, _, _| assert!(app.details.expanded));
    host.key("cmd-w");
    host.key("cmd-alt-shift-t");
    host.update(|app, w, cx| {
        assert!(app.details.expanded);
        app.edit_property(Some("status"), w, cx);
        let draft = app.details.draft(Site::Header).unwrap();
        assert!(super::Draft::replace_input(&draft.field, "Unapplied", cx));
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
    });
    host.advance(500);
    drop(host);

    let mut host = launch();
    host.update(|app, w, cx| {
        assert!(app.details.expanded);
        assert!(app.details.draft(Site::Header).is_none());
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
        assert!(app.editor.read(cx).has_focus(w));
    });
    host.capture("details-restored.png");
    host.key("cmd-alt-right");
    host.update(|app, _, _| assert!(!app.details.expanded));
    host.key("cmd-alt-left");
    host.update(|app, _, _| assert!(app.details.expanded));

    let empty = root.join("First field.md");
    std::fs::write(&empty, "---\ntype: Note\n---\nFirst field").unwrap();
    // Open Folder refreshes our virtual tree without enabling a watcher.
    host.choose(root);
    host.row("First field.md");
    host.update(|app, w, cx| {
        app.enter_details(w, cx);
        assert!(app.details.expanded && app.details.draft(Site::Header).is_some());
    });
    host.advance(500);
    drop(host);

    let mut host = launch();
    host.update(|app, w, cx| {
        assert_eq!(app.file.path.as_deref(), Some(empty.as_path()));
        assert!(!app.details.expanded);
        assert!(app.details.draft(Site::Header).is_none());
        assert!(app.editor.read(cx).has_focus(w));
    });
    std::fs::remove_file(empty).unwrap();
}

#[test]
fn details_inspector_token_handoff_respects_composition_and_changed_indices() {
    let source = "---\nstatus: Draft\ntags: [sky, sky, dusk]\n---\nBody";
    let mut host = Check::new(None, 1280., 800.);
    host.update(|app, w, cx| {
        w.activate_window();
        let session = obim_native_editor::Session::new("note".into(), source);
        app.present(
            (crate::standalone::Document::blank().0, session),
            None,
            false,
            w,
            cx,
        );
    });
    host.draw();
    for key in ["ctrl-cmd-i", "right", "right", "right", "escape", "up"] {
        host.key(key);
    }
    host.update(|app, w, cx| app.edit_property(Some("status"), w, cx));
    host.draw();
    let x = f32::from(host.active_property_bounds().left());
    host.key("escape");
    // Verify the exact hit location in this window before the handoff.
    host.detail_click(2, x + 120., 0.);
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        assert_eq!(d.field.read(cx).input.text(), "dusk");
    });
    host.key("escape");
    host.update(|app, w, cx| app.edit_inspector_property("tags", w, cx));
    host.draw();
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Inspector).unwrap();
        d.field.update(cx, |e, cx| {
            e.input.mark(None, "東京", Some(2..2)).unwrap();
            cx.notify();
        });
    });
    host.draw();
    host.detail_click(2, x + 39., 0.);
    host.update(|app, w, cx| {
        assert_eq!(app.editor.read(cx).input.text(), source);
        let d = app.details.draft(Site::Inspector).unwrap();
        assert!(d.has_focus(w, cx));
        d.field.update(cx, |e, cx| {
            assert!(e.input.marked().is_some());
            e.input.commit_composition();
            cx.notify();
        });
    });
    host.draw();
    host.detail_click(2, x + 120., 0.);
    host.update(|app, _, cx| {
        let editor = app.editor.read(cx);
        assert!(
            editor
                .input
                .text()
                .contains("[\"sky\", \"dusk\", \"東京\"]")
        );
        assert!(
            app.details.draft.is_none(),
            "the old index now belongs to the new tag"
        );
    });
}

#[test]
fn details_editor_and_properties_interact_in_a_real_layout() {
    run(None);
}

#[cfg(test)]
pub(in crate::standalone) fn live_kev(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap();
    let note = "---\ntags: [Diary]\n---\nI used my camera and a 50mm lens to shoot portraits in Florence. I edited the photos in Lightroom.";
    std::fs::write(folder.join("Travel in Italy.md"), note).unwrap();
    std::fs::write(
        folder.join("Index.md"),
        "---\ntags: [Baking, Diary, Gardening, Photography, Travel]\n---\n",
    )
    .unwrap();
    let mut host = Check::new(output, 1160., 700.);
    host.choose(&folder);
    host.row("Travel in Italy.md");
    host.update(|app, w, cx| {
        app.decisions.kev = true;
        app.edit_property(Some("tags"), w, cx);
    });
    host.draw();
    host.advance(200);
    host.update(|app, _, cx| {
        let d = app.details.draft(Site::Header).unwrap();
        let tags: Vec<_> = d
            .tags
            .ranked
            .iter()
            .map(|&i| d.options[i].key.as_str())
            .collect();
        // The title provides Travel. Kev may add only one related topic.
        assert_eq!(tags, ["Travel", "Photography"]);
        assert!(!tags.contains(&"Diary") && d.suggestion().is_none());
        assert_eq!(app.editor.read(cx).input.text(), note);
    });
    host.capture("kev-tags.png");
    for key in ["down", "down", "enter"] {
        host.key(key);
    }
    host.update(|app, _, cx| {
        let text = app.editor.read(cx).input.text();
        assert!(text.contains("Photography") && !text.contains("Travel"));
    });
    host.key("cmd-z");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), note));
}
