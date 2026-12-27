//! Drive the same sample and quick edits as the demo, without a workspace.
use super::*;

fn text(host: &mut Check) -> String {
    host.update(|app, _, cx| app.editor.read(cx).input.text())
}

fn editing(host: &mut Check, cursor: Cursor) {
    host.update(|app, w, cx| {
        assert_eq!(app.inspector.settings.tab, Tab::Properties);
        assert!(app.inspector.cursor == Some(cursor));
        assert!(app.inspector_input_focused(w, cx));
    });
}

fn row_bounds(host: &mut Check, index: usize) -> Bounds<Pixels> {
    host.update(|app, _, _| {
        let panel = app.inspector.panel();
        let index = panel.property_index(Cursor::Row(index)).unwrap();
        panel
            .wrapped
            .as_ref()
            .unwrap()
            .bounds_for_item(index)
            .unwrap()
    })
}

pub(super) fn run(output: Option<std::path::PathBuf>) {
    let mut host = Check::new(output, 1512., 900.);
    host.update(|app, w, cx| {
        // Deliver real blur notifications when focus crosses the inspector.
        w.activate_window();
        app.explorer.shown = false;
        cx.notify();
    });
    host.draw();
    let original = text(&mut host);
    host.key("ctrl-cmd-i");
    let tab = tab_bounds(&mut host, Tab::Properties).center();
    host.click(tab.x.into(), tab.y.into());
    host.update(|app, _, _| {
        let rows = &app.inspector.panel().rows;
        assert!(rows.visible.is_empty());
        assert_eq!(rows.additions, ["tags", "status"]);
    });
    host.capture("inspector-properties-empty.png");

    // Hit the trailing end, well outside the text of each action.
    let panel = group(&mut host, 0);
    let x = f32::from(panel.right()) - 25.;
    let y = f32::from(panel.top()) + dock::HEADER + metrics::FIELD / 2.;
    host.click(x, y);
    editing(&mut host, Cursor::Add("tags"));
    for key in ["s", "k", "y"] {
        host.key(key);
    }
    let values_left = f32::from(host.active_property_bounds().left());
    host.capture("inspector-properties-tag.png");
    host.key("escape");
    assert_eq!(text(&mut host), original);
    host.key("down");
    host.key("enter");
    editing(&mut host, Cursor::Add("status"));
    host.key("enter");
    editing(&mut host, Cursor::Add("status"));
    assert_eq!(text(&mut host), original);
    host.key("escape");

    host.click(x, y + metrics::FIELD + 4.);
    editing(&mut host, Cursor::Add("status"));
    for key in ["d", "r", "a", "f", "t"] {
        host.key(key);
    }
    host.capture("inspector-properties-status.png");
    host.click_property_action(true);
    let status = format!("---\nstatus: \"draft\"\n---\n{original}");
    assert_eq!(text(&mut host), status);
    host.update(|app, w, _| {
        assert!(app.inspector.focus.is_focused(w));
        assert!(app.inspector.cursor == Some(Cursor::Row(0)));
    });
    host.click(x, y);
    editing(&mut host, Cursor::Add("tags"));
    for key in ["s", "k", "y", "enter"] {
        host.key(key);
    }
    let both = format!("---\nstatus: \"draft\"\ntags: [\"sky\"]\n---\n{original}");
    assert_eq!(text(&mut host), both);
    host.capture("inspector-properties-added.png");
    host.update(|app, w, _| {
        assert!(app.inspector.focus.is_focused(w));
        assert!(app.inspector.cursor == Some(Cursor::Row(1)));
    });

    let status_row = row_bounds(&mut host, 0);
    let tag_row = row_bounds(&mut host, 1);
    // Filling the second slot before the first must leave both in place.
    assert!((f32::from(tag_row.center().y) - (y + 2.)).abs() < 1.);
    assert!((f32::from(status_row.center().y) - (y + 2. + metrics::FIELD + 4.)).abs() < 1.);
    host.click(x, status_row.center().y.into());
    editing(&mut host, Cursor::Row(0));
    host.key("x");
    host.capture("inspector-properties-edit.png");
    host.click_property_action(false);
    host.update(|app, w, _| assert!(app.inspector.focus.is_focused(w)));
    assert_eq!(text(&mut host), both);
    let tags = row_bounds(&mut host, 1);
    let tag_y = f32::from(tags.center().y);
    host.click(values_left + 12., tag_y);
    editing(&mut host, Cursor::Row(1));
    for key in ["cmd-a", "r", "e", "d"] {
        host.key(key);
    }
    assert_eq!(row_bounds(&mut host, 1), tags);
    assert_eq!(row_bounds(&mut host, 0), status_row);
    host.capture("inspector-properties-rename.png");
    host.key("escape");
    assert_eq!(text(&mut host), both);
    host.click(values_left + 12., tag_y);
    for key in ["cmd-a", "r", "e", "d", "enter"] {
        host.key(key);
    }
    assert_eq!(text(&mut host), both.replace("sky", "red"));
    host.key("cmd-z");
    assert_eq!(text(&mut host), both);
    host.click(x, f32::from(tags.bottom()) - 16.);
    assert_eq!(row_bounds(&mut host, 1), tags);
    editing(&mut host, Cursor::Row(1));
    for key in ["r", "e", "d", "enter"] {
        host.key(key);
    }
    assert_eq!(
        text(&mut host),
        both.replace("[\"sky\"]", "[\"sky\", \"red\"]")
    );
    for previous in [&both, &status, &original] {
        host.key("cmd-z");
        assert_eq!(&text(&mut host), previous);
    }

    // A direct field switch keeps a rejected input. A successful switch
    // writes precisely one change and leaves the next field ready to type.
    host.click(x, y);
    host.key("space");
    host.click(x, y + metrics::FIELD + 4.);
    editing(&mut host, Cursor::Add("tags"));
    assert_eq!(text(&mut host), original);
    for key in ["s", "k", "y"] {
        host.key(key);
    }
    host.click(x, y + metrics::FIELD + 4.);
    editing(&mut host, Cursor::Add("status"));
    assert_eq!(
        text(&mut host),
        format!("---\ntags: [\"sky\"]\n---\n{original}")
    );
    host.key("escape");
    host.key("cmd-z");
    assert_eq!(text(&mut host), original);

    // The minimum split has room for only one line. Neither action may
    // shadow the other, even when keyboard focus is on another widget.
    host.update(|app, _, cx| {
        let settings = &mut app.inspector.settings;
        settings.width = MIN;
        assert!(settings.place(Tab::Properties, Placement::Split(0)));
        settings.resize_pair(0, &[900., 900.], -900.);
        settings.activate(Tab::Outline);
        app.appearance(Some(true), cx);
        cx.notify();
    });
    host.draw();
    let panel = group(&mut host, 0);
    let y = f32::from(panel.top()) + dock::HEADER + metrics::FIELD / 2.;
    host.capture("inspector-properties-compact-actions.png");
    host.click(f32::from(panel.left()) + 25., y);
    editing(&mut host, Cursor::Add("tags"));
    host.key("escape");
    host.click(f32::from(panel.right()) - 25., y);
    editing(&mut host, Cursor::Add("status"));
    host.key("x");
    host.capture("inspector-properties-compact.png");
    host.key("escape");
    assert_eq!(text(&mut host), original);
}
