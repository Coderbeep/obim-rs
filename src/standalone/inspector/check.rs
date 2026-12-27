//! Exercise the inspector in a virtual GPUI window with a disposable folder.
//! The optional captures use Metal offscreen. No desktop window is created.
mod knowledge;
mod properties;
mod scrollbar;
use super::*;
use crate::standalone::{Document, explorer::check::Check};
use scrollbar::note_scrollbar;
use std::fs;

const NOTE: &str = "---\ntitle: Observing plan\nstatus: In progress\ntags: [fieldwork, orion]\nlocation: North ridge\n---\n\n# Observing plan\n\nThe moon sets at 21:40. Start with the **Orion Nebula**, then move west.\n\n## Before sunset\n\n- [x] Pack the red torch\n- [ ] Prepare the refractor\n  - [x] Clean the eyepieces\n  - [ ] Align the finder\n- [ ] Check the [weather forecast](https://example.org/forecast)\n\n## At the telescope\n\n### Lens selection\n\nStart with the 25 mm eyepiece. Check the [equipment list](Equipment.md).\n\n### Finding Orion\n\nUse the notes in [[Winter sky]] and the [star chart](Atlas.md#orion).\n\n## After the session\n\n- [ ] Record the results in [December](December.md)\n";
const PLAN: &str = "Observing plan.md";

pub(in crate::standalone) fn run(output: Option<std::path::PathBuf>) {
    knowledge::run(output.clone());
    properties::run(output.clone());
    json_documents(output.clone());
    note_scrollbar(output.clone());
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    fs::create_dir(&root).unwrap();
    for folder in ["Archive", "Images", "Reading", "Sketches"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    fs::write(root.join(PLAN), NOTE).unwrap();
    fs::write(
        root.join("Equipment.md"),
        "# Equipment\n\nOur **west ridge** kit fits in two bags. Use the small bag for optics and keep the tripod straps on the outside.\n\n## Optics\n\n- [x] Refractor and lens caps\n- [x] Diagonal and finder\n- [ ] 25 mm and 10 mm eyepieces\n- [ ] Lens cloth and dew shield\n\n## Eyepiece guide\n\n| Lens | Power | Use |\n| --- | --- | --- |\n| 25 mm | 24× | Find the field |\n| 10 mm | 60× | Resolve detail |\n\n## At the site\n\nLet the telescope cool while you check the [observing plan](Observing%20plan.md). Switch the torch to red before opening the [[Atlas]].\n",
    )
    .unwrap();
    fs::write(root.join("Atlas.md"), "# Atlas\n\n## Orion\n\nUse the belt as a starting point. Follow the line south to the three stars of the sword.\n\n> The middle light is the nebula. Give your eyes a few minutes to adjust.\n\n## Field notes\n\n- Find a clear southern horizon.\n- Locate the Trapezium.\n- Sketch the bright center first.\n\n## References\n\nSee the [equipment guide](Equipment.md) and [[Winter sky]].\n").unwrap();
    fs::write(root.join("Winter sky.md"), "# Winter sky\n").unwrap();
    fs::write(root.join("December.md"), "# December\n").unwrap();
    fs::write(
        root.join("Field checklist.md"),
        "---\ntype: task\ntask-title: Check the lenses\n---\n",
    )
    .unwrap();
    let mut host = Check::new(output.clone(), 1320., 790.);
    host.choose(&root);
    host.row(PLAN);
    host.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
        assert!(app.inspector.width().is_none());
    });
    // The workspace toolbar ends at the docked inspector when it opens.
    host.click(1300., 20.);
    host.update(|app, _, cx| {
        assert_eq!(app.inspector.width(), Some(320.));
        assert_eq!(app.inspector.panel().rows.visible.len(), 6);
        let doc = app.editor.update(cx, |e, _| e.markdown_snapshot().unwrap());
        assert!(Rc::ptr_eq(app.inspector.doc.as_ref().unwrap(), &doc));
    });
    let body = host.update(|app, _, _| app.tabs.panes[0].body.get());
    host.hover(f32::from(body.right()) - 6., f32::from(body.center().y));
    host.capture("workspace-note.png");
    host.update(|app, _, cx| assert!(app.editor.read(cx).visible_scrollbar().is_some()));
    host.click(1030., 63.);
    host.update(|app, _, _| assert_eq!(app.inspector.panel().rows.visible.len(), 1));
    host.click(1030., 63.);
    host.click(1160., 147.);
    host.update(|app, w, cx| {
        assert_eq!(app.inspector.current, Some(3));
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(
            app.editor.read(cx).input.range().start,
            NOTE.find("### Lens selection").unwrap()
        );
    });
    host.capture("inspector-outline.png");
    host.key("ctrl-cmd-i");
    host.key("right");
    host.update(|app, _, _| {
        assert_eq!(app.inspector.settings.tab, Tab::Checklist);
        assert_eq!(app.inspector.panel().rows.visible.len(), 6);
    });
    host.capture("inspector-checklist.png");
    let selection = host.update(|app, _, cx| app.editor.read(cx).input.range());
    host.click(1032., 91.);
    host.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.text(),
            NOTE.replace("[ ] Prepare", "[x] Prepare")
        );
        assert_eq!(app.editor.read(cx).input.range(), selection);
        assert!(app.changed(cx));
    });
    assert_eq!(fs::read_to_string(root.join(PLAN)).unwrap(), NOTE);
    host.key("cmd-z");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), NOTE));
    host.key("ctrl-cmd-i");
    host.key("right");
    host.update(|app, _, _| {
        assert_eq!(app.inspector.settings.tab, Tab::Links);
        assert_eq!(app.inspector.panel().rows.items.len(), 5);
    });
    host.capture("inspector-links.png");
    web::check::run(output.clone());
    host.key("right");
    host.update(|app, _, _| {
        assert_eq!(app.inspector.settings.tab, Tab::Properties);
        assert_eq!(app.inspector.panel().rows.items.len(), 4);
    });
    host.capture("inspector-properties.png");
    // The name jumps to YAML. The wrapped status value edits in place.
    host.click(1080., 100.);
    host.update(|app, w, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(editor.input.range().start, NOTE.find("status:").unwrap());
    });
    host.click(1029., 29.);
    host.update(|app, w, _| {
        assert_eq!(app.inspector.settings.tab, Tab::Outline);
        assert_eq!(app.inspector.current, None);
        assert!(app.inspector.focus.is_focused(w));
    });
    host.click(1160., 147.);
    host.update(|app, _, _| assert_eq!(app.inspector.current, Some(3)));
    host.update(|app, _, cx| app.appearance(Some(true), cx));
    host.capture("inspector-dark.png");
    host.update(|app, _, cx| app.appearance(Some(false), cx));
    arrange(&mut host);
    host.drag(point(px(1004.), px(215.)), point(px(942.), px(215.)));
    host.update(|app, _, _| assert_eq!(app.inspector.width(), Some(382.)));
    host.drag(point(px(942.), px(215.)), point(px(1150.), px(215.)));
    host.update(|app, _, _| assert!(app.inspector.width().is_none()));
    host.key("cmd-alt-i");
    host.update(|app, _, _| assert_eq!(app.inspector.width(), Some(382.)));
    host.key("cmd-p");
    host.key("cmd-alt-i");
    host.update(|app, _, _| {
        assert!(app.explorer.name_field().is_some());
        assert!(app.inspector.visible);
    });
    host.key("escape");
    println!(
        "Passed note widgets, shared Markdown parse, selection, checkbox Undo, Quick Open, resizing and collapse."
    );

    // Only Calendar is available beside the board. Showing or hiding it
    // must not change the underlying editor selection or board state.
    host.key("cmd-alt-t");
    host.update(|app, _, _| {
        assert!(app.tasks.shown && !app.inspector.visible);
        assert!(app.inspector.width().is_none());
    });
    host.key("cmd-alt-i");
    host.key("ctrl-cmd-i");
    host.update(|app, w, _| {
        assert!(app.tasks.shown && app.inspector.settings.shown);
        assert!(app.calendar_visible() && app.inspector.focus.is_focused(w));
    });
    let enabled = host.pixels();
    host.update(|app, _, cx| {
        app.inspector.settings.shown = false;
        cx.notify();
    });
    if let Some(before) = enabled {
        let after = host.pixels().unwrap();
        let delta = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert_eq!(before.len(), after.len());
        assert!(delta > 0, "opening Calendar should change the board layout");
    }
    host.update(|app, _, cx| {
        app.inspector.settings.shown = true;
        cx.notify();
    });
    host.key("cmd-alt-t");
    host.update(|app, _, cx| {
        assert!(app.inspector.visible && !app.tasks.shown);
        assert_eq!(app.editor.read(cx).input.range(), selection);
    });
    println!("Passed task board Calendar, keyboard focus and note restoration.");

    crate::standalone::tabs::check::run(output.clone(), &root, PLAN);
    crate::standalone::daily::check::run(output.clone());

    let mut short = Check::new(None, 330., 220.);
    short.update(|app, _, cx| {
        app.inspector.settings.shown = true;
        for tab in [Tab::Calendar, Tab::Checklist, Tab::Links, Tab::Properties] {
            let at = app.inspector.settings.groups.len();
            assert!(app.inspector.settings.place(tab, Placement::Split(at)));
        }
        cx.notify();
    });
    short.draw();
    short.key("ctrl-cmd-i");
    for tab in [
        Tab::Properties,
        Tab::Outline,
        Tab::Calendar,
        Tab::Checklist,
        Tab::Links,
        Tab::Properties,
    ] {
        short.draw();
        short.update(|app, _, _| {
            let state = &app.inspector;
            assert_eq!(state.settings.tab, tab);
            let area = state.stack.bounds();
            let header = state.bounds.tabs[tab as usize].get();
            assert!(
                area.contains(&header.center()),
                "{tab:?} at {header:?} outside {area:?}"
            );
        });
        short.key("tab");
    }
    println!("Passed keyboard access to five split widgets at the minimum window size.");

    let mut small = Check::new(output, 430., 690.);
    small.update(|app, w, cx| {
        app.present(
            Document::load(&root.join(PLAN), false).unwrap(),
            None,
            true,
            w,
            cx,
        );
        app.inspector.settings.shown = true;
    });
    small.draw();
    small.update(|app, _, _| assert!(!app.inspector.visible));
    small.key("cmd-alt-i");
    small.update(|app, _, _| assert!(app.inspector.visible));
    small.capture("inspector-compact.png");
    small.key("down");
    small.key("enter");
    small.update(|app, w, cx| {
        assert!(!app.inspector.visible && app.inspector.settings.shown);
        assert!(app.editor.read(cx).has_focus(w));
    });
    println!("Passed narrow auto-collapse, deliberate opening, navigation and editor focus.");
}

fn tab_bounds(host: &mut Check, t: Tab) -> Bounds<Pixels> {
    host.update(|app, _, _| app.inspector.bounds.tabs[t as usize].get())
}
pub(in crate::standalone) fn group(host: &mut Check, i: usize) -> Bounds<Pixels> {
    host.update(|app, _, _| app.inspector.bounds.groups[i].get())
}
fn layout(host: &mut Check) -> Vec<Vec<Tab>> {
    host.update(|app, _, _| {
        app.inspector
            .settings
            .groups
            .iter()
            .map(|g| g.tabs.clone())
            .collect()
    })
}
fn start(host: &mut Check, tab: Tab, position: Point<Pixels>) {
    let source = tab_bounds(host, tab).center();
    host.event(PlatformInput::MouseDown(MouseDownEvent {
        position: source,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
    host.event(PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    }));
}
fn end(host: &mut Check, position: Point<Pixels>) {
    host.event(PlatformInput::MouseUp(MouseUpEvent {
        position,
        button: MouseButton::Left,
        ..Default::default()
    }));
}

fn arrange(host: &mut Check) {
    use Tab::*;
    let initial = host.update(|app, _, _| app.inspector.settings.clone());
    let top = group(host, 0);
    let at_bottom = point(top.center().x, top.bottom() - px(24.));
    start(host, Checklist, at_bottom);
    host.capture("inspector-drag.png");
    host.key("escape");
    end(host, at_bottom);
    host.update(|app, _, _| assert_eq!(app.inspector.settings, initial));
    // The release point wins even if the last hover was elsewhere.
    start(host, Checklist, tab_bounds_left(top));
    end(host, point(top.right() - px(60.), top.top() + px(20.)));
    assert_eq!(
        layout(host),
        [vec![Outline, Links, Properties, Calendar, Checklist]]
    );
    start(host, Checklist, at_bottom);
    end(host, at_bottom);
    assert_eq!(
        layout(host),
        [vec![Outline, Links, Properties, Calendar], vec![Checklist]]
    );
    let outline = tab_bounds(host, Outline).center();
    host.click(outline.x.into(), outline.y.into());
    let a = group(host, 0);
    let b = group(host, 1);
    let divider = point(a.center().x, a.bottom() + px(4.));
    host.drag(divider, divider + point(px(0.), px(63.)));
    let new_a = group(host, 0);
    let new_b = group(host, 1);
    assert!((f32::from(new_a.size.height - a.size.height) - 63.).abs() < 1.1);
    assert_eq!(
        a.size.height + b.size.height,
        new_a.size.height + new_b.size.height
    );
    host.capture("inspector-split.png");
    // Interact with two live groups, including the one outside keyboard focus.
    host.click(f32::from(new_a.center().x), f32::from(new_a.top()) + 55.);
    host.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.range().start,
            NOTE.find("# Observing").unwrap()
        );
        assert_eq!(app.inspector.current, Some(0));
    });
    host.click(f32::from(new_b.left()) + 24., f32::from(new_b.top()) + 83.);
    host.update(|app, _, cx| {
        assert!(app.editor.read(cx).input.text().contains("[x] Prepare"));
        for t in [Outline, Checklist] {
            assert_eq!(
                app.inspector.panels[t as usize].revision,
                Some(app.editor.read(cx).input.session.snapshot().revision)
            );
        }
    });
    host.key("cmd-z");
    let divider = point(new_a.center().x, new_a.bottom() + px(4.));
    start(host, Links, divider);
    end(host, divider);
    assert_eq!(
        layout(host),
        [
            vec![Outline, Properties, Calendar],
            vec![Links],
            vec![Checklist]
        ]
    );
    host.capture("inspector-groups.png");
    // A singleton has two adjacent boundaries that must do nothing.
    let second = group(host, 1);
    for y in [second.top() - px(4.), second.bottom() + px(4.)] {
        let pt = point(second.center().x, y);
        start(host, Links, pt);
        end(host, pt);
        assert_eq!(
            layout(host),
            [
                vec![Outline, Properties, Calendar],
                vec![Links],
                vec![Checklist]
            ]
        );
    }
    let before = point(top.center().x, top.top() + px(3.));
    start(host, Links, before);
    end(host, before);
    assert_eq!(
        layout(host),
        [
            vec![Links],
            vec![Outline, Properties, Calendar],
            vec![Checklist]
        ]
    );
    let pt = tab_bounds(host, Properties).origin + point(px(1.), px(16.));
    start(host, Links, pt);
    end(host, pt);
    assert_eq!(
        layout(host),
        [vec![Outline, Links, Properties, Calendar], vec![Checklist]]
    );
    let pt = tab_bounds(host, Links).origin + point(px(1.), px(16.));
    start(host, Checklist, pt);
    end(host, pt);
    assert_eq!(layout(host), [Tab::ALL.to_vec()]);
    let pt = tab_bounds(host, Outline).center();
    host.click(pt.x.into(), pt.y.into());
    let first = group(host, 0);
    host.click(first.center().x.into(), f32::from(first.top()) + 139.);
    host.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
        assert_eq!(app.inspector.current, Some(3));
        assert_eq!(app.inspector.settings, initial);
    });
    println!(
        "Passed precise widget insertion, cancellation, splitting, resizing, simultaneous rows, whole group moves and merging."
    );
}

fn tab_bounds_left(b: Bounds<Pixels>) -> Point<Pixels> {
    point(b.left() + px(2.), b.top() + px(20.))
}

fn json_documents(output: Option<std::path::PathBuf>) {
    use std::{path::Path, sync::Arc};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let config = r#"{"project":"Observatory","active":true,"coordinates":{"latitude":34.224,"longitude":-118.057},"equipment":["Refractor","Wide field lens","Red torch"],"exposure":{"duration":12.50,"count":20,"filter":null}}"#;
    let invalid = "{\n  \"project\": \"Observatory\",\n  \"active\": true,\n  \"equipment\": [\"Red torch\",]\n}\n";
    fs::write(root.join("Settings.JSON"), config).unwrap();
    fs::write(root.join("Draft.json"), invalid).unwrap();
    let mut host = Check::new(output.clone(), 1270., 728.);
    host.choose(&root);
    host.row("Settings.JSON");
    host.draw();
    host.key("cmd-alt-i");
    host.key("alt-shift-f");
    host.draw();
    host.update(|app, _, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.is_json());
        assert_eq!(app.status_format(cx), "JSON");
        assert!(
            editor
                .input
                .text()
                .contains("\n  \"project\": \"Observatory\"")
        );
        let tree = app.inspector.json.as_ref().unwrap();
        assert_eq!(tree.visible.len(), 14);
        assert!(tree.matches(editor.json_snapshot().as_ref()));
    });
    host.capture("json-structure.png");
    // Use real pointer events on the inspector disclosure and value,
    // the editor gutter and each toolbar control.
    let rows = |host: &mut Check| {
        host.update(|app, _, _| app.inspector.json.as_ref().unwrap().visible.len())
    };
    host.click(990., 140.);
    assert_eq!(rows(&mut host), 12);
    host.click(990., 140.);
    assert_eq!(rows(&mut host), 14);
    host.click(1238., 29.);
    assert_eq!(rows(&mut host), 1);
    host.click(1238., 29.);
    assert_eq!(rows(&mut host), 14);
    host.click(1080., 165.);
    host.update(|app, _, cx| {
        let e = app.editor.read(cx);
        assert_eq!(
            e.input.range().start,
            e.input.text().find("34.224").unwrap()
        );
    });
    host.click(357., 224.);
    host.update(|app, _, cx| {
        let e = app.editor.read(cx);
        assert_eq!(
            e.input.range().start,
            e.input.text().find("{\n    \"latitude\"").unwrap() + 1
        );
    });
    host.click(357., 224.);
    host.click(852., 104.);
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), config));
    host.click(802., 104.);
    host.update(|app, _, cx| {
        assert!(
            app.editor
                .read(cx)
                .input
                .text()
                .contains("\n  \"project\":")
        )
    });
    host.update(|app, _, cx| app.appearance(Some(true), cx));
    host.click(899., 104.);
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.range().start, 1));
    host.click(927., 104.);
    host.click(899., 104.);
    host.capture("json-folded-dark.png");
    host.key("ctrl-cmd-i");
    host.key("end");
    host.key("enter");
    host.update(|app, w, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(
            editor.input.range().start,
            editor.input.text().find("null").unwrap()
        );
    });
    host.capture("json-navigation-dark.png");
    for _ in 0..3 {
        host.key("cmd-z");
    }
    host.update(|app, _, cx| assert!(!app.changed(cx)));
    host.row("Draft.json");
    host.draw();
    host.capture("json-invalid.png");
    host.click(420., 104.);
    host.update(|app, w, cx| {
        assert!(app.inspector.json.as_ref().unwrap().visible.is_empty());
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(editor.input.range().start, invalid.find(']').unwrap());
    });
    let mut compact = Check::new(output, 386., 352.);
    compact.choose(&root);
    compact.update(|app, w, cx| {
        app.explorer.shown = false;
        app.request_note(Arc::from(Path::new("Draft.json")), true, w, cx)
    });
    compact.draw();
    compact.draw();
    compact.capture("json-compact.png");
    assert_eq!(
        fs::read_to_string(root.join("Settings.JSON")).unwrap(),
        config
    );
    println!(
        "Passed JSON tools, folds, structure, error navigation, source preservation and Undo."
    );
}
