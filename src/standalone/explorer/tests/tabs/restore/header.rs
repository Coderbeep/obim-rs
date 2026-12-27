use super::*;
use crate::standalone::explorer::NoteAction;
use gpui::{
    Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, PlatformInput, Point, point,
};

fn tab_event(host: &mut Host, event: PlatformInput) {
    AnyWindowHandle::from(host.window)
        .update(&mut host.cx, |_, w, cx| {
            w.dispatch_event(event, cx);
        })
        .unwrap();
    host.draw();
}

fn press_tab(host: &mut Host, index: Option<usize>) {
    let position = host.update(|app, _, _| {
        let row = &app.tabs.panes[0].scroll;
        if let Some(i) = index {
            row.bounds_for_item(i).unwrap().center() + row.offset()
        } else {
            point(row.bounds().left() - px(20.), row.bounds().center().y)
        }
    });
    press_at(host, position);
}

fn press_at(host: &mut Host, position: Point<Pixels>) {
    tab_event(
        host,
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
    );
}

fn drag_to(h: &mut Host, position: Point<Pixels>) {
    tab_event(
        h,
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        }),
    );
}

fn release_tab(h: &mut Host, position: Point<Pixels>) {
    tab_event(
        h,
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            ..Default::default()
        }),
    );
}

#[test]
fn primary_press_activates_before_drag_and_cancel_keeps_the_pressed_draft() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    put(dir.path(), "B.md", "two");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("x");
    h.another("B.md");
    let center = h.update(|app, _, _| app.tabs.panes[0].bounds.get().center());
    let drag = || {
        PlatformInput::MouseMove(MouseMoveEvent {
            position: center,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        })
    };
    let release = || {
        PlatformInput::MouseUp(MouseUpEvent {
            position: center,
            button: MouseButton::Left,
            ..Default::default()
        })
    };
    press_tab(&mut h, Some(0));
    assert_eq!(h.text(), "xone");
    h.update(|app, _, _| assert!(app.tabs.dragging()));
    tab_event(&mut h, drag());
    h.keys("escape");
    tab_event(&mut h, release());
    h.tabs(&["A.md", "B.md"]);
    h.update(|app, w, cx| {
        assert!(!app.tabs.dragging());
        assert!(app.editor.read(cx).has_focus(w));
    });
    h.keys("y");
    assert_eq!(h.text(), "xyone");
    press_tab(&mut h, Some(0));
    tab_event(&mut h, drag());
    tab_event(&mut h, release());
    h.tabs(&["B.md", "A.md"]);
    assert_eq!(h.text(), "xyone");

    h.keys("cmd-alt-t");
    h.keys("cmd-alt-t");
    press_tab(&mut h, None);
    h.update(|app, w, _| {
        assert!(app.tasks.shown && app.tasks.focus.is_focused(w));
        assert!(!app.tabs.dragging());
    });
    tab_event(&mut h, release());
    h.update(|app, _, _| assert!(app.tasks.shown));
}

#[test]
fn cancelled_tab_drag_restores_the_pressed_tabs_pending_property_field() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "---\ncolor: blue\n---\n\nbody");
    put(dir.path(), "B.md", "other");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.update(|app, w, cx| app.edit_property(Some("color"), w, cx));
    h.draw();
    h.keys("r e d");
    h.another("B.md");
    press_tab(&mut h, Some(0));
    h.keys("escape");
    h.update(|app, w, cx| {
        assert!(app.property_focus(cx).unwrap().is_focused(w));
    });
    h.keys("enter");
    assert_eq!(h.text(), "---\ncolor: \"red\"\n---\n\nbody");
}

#[test]
fn blurring_during_tab_drag_releases_the_toolbar_and_late_mouse_up_is_harmless() {
    let mut h = Host::new();
    h.update(|_, w, _| w.activate_window());
    h.draw();
    h.keys("a cmd-t b");
    let original = h.update(|app, _, _| app.tabs.panes[0].tabs.clone());
    assert_eq!(original.len(), 2);
    press_tab(&mut h, Some(0));
    let center = h.update(|app, _, _| app.tabs.pane_area.get().center());
    drag_to(&mut h, center);
    h.update(|app, w, _| assert!(app.tabs.dragging() && w.is_window_active()));
    let other =
        h.cx.open_window(size(px(400.), px(300.)), |_, _| gpui::Empty);
    other
        .update(&mut h.cx, |_, w, _| w.activate_window())
        .unwrap();
    h.draw();
    h.update(|app, w, _| assert!(!w.is_window_active() && !app.tabs.dragging()));
    h.update(|_, w, _| w.activate_window());
    h.draw();
    release_tab(&mut h, center);
    h.update(|app, w, cx| {
        assert_eq!(app.tabs.panes[0].tabs, original);
        assert!(app.editor.read(cx).has_focus(w));
    });
    h.keys("x");
    assert_eq!(h.text(), "ax");
}

#[test]
fn split_preview_tracks_the_pointer_and_modifier_without_changing_pane_ownership() {
    let mut h = Host::new();
    let original = h.update(|app, _, _| app.tabs.panes[0].bounds.get());
    let left = point(original.left() + px(70.), original.center().y);
    let right = point(original.right() - px(70.), original.center().y);
    press_tab(&mut h, Some(0));
    drag_to(&mut h, left);
    // A sole tab cannot move its pane onto its own boundary.
    h.update(|app, _, _| assert_eq!(app.tabs.panes[0].bounds.get(), original));
    let option = |alt| {
        PlatformInput::ModifiersChanged(ModifiersChangedEvent {
            modifiers: Modifiers {
                alt,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    tab_event(&mut h, option(true));
    h.update(|app, _, _| {
        assert_eq!(
            app.tabs.panes[0].bounds.get().left(),
            original.left() + px(40.)
        );
        assert_eq!(app.tabs.boundary(left), Some(0));
        assert_eq!(app.tabs.panes.len(), 1);
    });
    tab_event(&mut h, option(false));
    release_tab(&mut h, left);
    h.update(|app, _, _| assert_eq!(app.tabs.panes[0].bounds.get(), original));
    h.keys("a cmd-t b");
    let ids = h.update(|app, _, _| app.tabs.panes[0].tabs.clone());
    press_tab(&mut h, Some(0));
    drag_to(&mut h, left);
    drag_to(&mut h, right);
    h.update(|app, _, _| {
        let visible = app.tabs.panes[0].bounds.get();
        assert_eq!(visible.left(), original.left());
        assert_eq!(visible.right(), original.right() - px(40.));
        assert_eq!(app.tabs.panes[0].tabs, ids);
        assert_eq!(app.tabs.pane_area.get(), original);
    });
    // A final pointer update can arrive with the mouse up itself.
    release_tab(&mut h, left);
    h.update(|app, w, cx| {
        assert_eq!(app.tabs.panes.len(), 2);
        assert_eq!(app.tabs.panes[0].active, ids[0]);
        assert_eq!(app.tabs.panes[1].active, ids[1]);
        assert!(app.editor.read(cx).has_focus(w));
    });
}

#[test]
fn dropping_on_tab_group_controls_appends_without_triggering_the_button() {
    let mut h = Host::new();
    h.keys("a cmd-t b");
    let (ids, target) = h.update(|app, _, _| {
        let pane = &app.tabs.panes[0];
        let row = pane.scroll.bounds();
        (
            pane.tabs.clone(),
            point(row.right() + px(12.), row.center().y),
        )
    });
    press_tab(&mut h, Some(0));
    drag_to(&mut h, target);
    release_tab(&mut h, target);
    h.update(|app, _, _| {
        assert_eq!(app.tabs.panes[0].tabs, [ids[1], ids[0]]);
        assert!(!app.tabs.menu_open());
    });
    assert_eq!(h.text(), "a");
}

#[test]
fn all_panes_focus_keeps_the_tab_menu_in_each_compact_strip() {
    let mut h = Host::new();
    h.narrow(369.);
    h.keys("a cmd-t b");
    h.mirror();
    h.keys("cmd-shift-f");
    let (active, position) = h.update(|app, _, _| {
        assert!(app.chrome.focused() && !app.chrome.single());
        let left = &app.tabs.panes[0];
        let row = left.scroll.bounds();
        let menu = point(row.right() + px(16.), row.center().y);
        assert!(left.bounds.get().right() > menu.x);
        assert_ne!(left.active, app.editor.entity_id());
        (left.active, menu)
    });
    press_at(&mut h, position);
    release_tab(&mut h, position);
    h.update(|app, _, _| {
        assert_eq!(app.editor.entity_id(), active);
        assert!(app.tabs.menu_open());
        assert!(app.chrome.focused());
    });
    h.keys("escape");
    h.update(|app, w, cx| {
        assert!(!app.tabs.menu_open());
        assert!(app.chrome.focused());
        assert!(app.editor.read(cx).has_focus(w));
    });
}

#[test]
fn dragging_a_tab_scrolls_faster_near_the_edge_and_stops_in_the_middle() {
    let mut h = Host::new();
    h.narrow(570.);
    h.keys("a cmd-t b cmd-t c cmd-t d cmd-t e cmd-t f ctrl-tab");
    h.draw();
    let row = h.update(|app, _, _| {
        let scroll = &app.tabs.panes[0].scroll;
        assert_eq!(scroll.offset().x, px(0.));
        assert!(scroll.max_offset().x > px(60.));
        scroll.bounds()
    });
    let at = |distance| point(row.right() - px(distance), row.center().y);
    let offset = |h: &mut Host| h.update(|app, _, _| app.tabs.panes[0].scroll.offset().x);
    press_tab(&mut h, Some(0));
    drag_to(&mut h, at(28.));
    let slow = offset(&mut h);
    assert!(slow < px(0.) && slow > px(-10.));
    drag_to(&mut h, at(2.));
    let fast = offset(&mut h);
    assert!(fast < slow - px(12.));
    drag_to(&mut h, row.center());
    h.cx.dispatcher
        .advance_clock(std::time::Duration::from_millis(80));
    h.draw();
    assert_eq!(offset(&mut h), fast);
    h.keys("escape");
    release_tab(&mut h, row.center());
    assert_eq!(h.text(), "a");
}

#[test]
fn compact_split_keeps_a_central_target_and_restores_both_strips_at_the_floor() {
    let mut h = Host::new();
    h.narrow(168.);
    h.update(|app, _, cx| {
        assert_eq!(app.tabs.pane_area.get().size.width, px(128.));
        assert!(!app.tabs.can_split());
        app.tabs.board = true;
        app.explorer.right = true;
        cx.notify();
    });
    h.narrow(169.);
    h.update(|app, _, _| assert!(app.tabs.can_split()));
    h.mirror();
    h.update(|app, _, _| {
        assert!(!app.tabs.combined());
        assert!(!app.tabs.can_split());
        for (i, pane) in app.tabs.panes.iter().enumerate() {
            let rect = pane.bounds.get();
            assert_eq!(rect.size.width, px(64.));
            assert_eq!(pane.scroll.bounds().size.width, px(38.));
            let center = rect.center();
            for dx in [-14., 0., 14.] {
                assert_eq!(app.tabs.boundary(center + point(px(dx), px(0.))), None);
            }
            assert_eq!(app.tabs.boundary(center - point(px(20.), px(0.))), Some(i));
            assert_eq!(
                app.tabs.boundary(center + point(px(20.), px(0.))),
                Some(i + 1)
            );
        }
    });
    h.narrow(257.);
    h.update(|app, _, _| {
        assert!(app.tabs.can_split());
        // The board and inspector return to their original locations.
        assert_eq!(app.tabs.panes[0].scroll.bounds().size.width, px(38.));
    });
    // Allow for the rail, both outer insets and the internal splitter.
    let available = 369. - 40. - 2. * 8. - 1.;
    h.narrow(369.);
    h.update(|app, _, cx| {
        assert!(!app.tabs.combined());
        for pane in &app.tabs.panes {
            assert_eq!(pane.bounds.get().size.width, px(available / 2.));
        }
        app.tabs.resize_pair_key(vec![available / 2.; 2], 0, "home");
        cx.notify();
    });
    h.draw();
    h.update(|app, _, _| {
        let pane = &app.tabs.panes[0];
        let rect = pane.bounds.get();
        assert!((rect.size.width - px(available / 3.)).abs() <= px(1.));
        assert!(pane.scroll.bounds().size.width >= px(38.));
        let center = rect.center();
        for dx in [-20., 0., 20.] {
            assert_eq!(app.tabs.boundary(center + point(px(dx), px(0.))), None);
        }
        assert_eq!(
            app.tabs.boundary(rect.origin + point(px(8.), px(80.))),
            Some(0)
        );
        assert_eq!(
            app.tabs.boundary(point(rect.right() - px(8.), center.y)),
            Some(1)
        );
    });
    h.narrow(168.);
    h.update(|app, _, _| assert!(app.tabs.combined()));
    h.narrow(369.);
    h.update(|app, _, _| {
        assert!(!app.tabs.combined());
        let left = app.tabs.panes[0].bounds.get();
        assert!((left.size.width - px(available / 3.)).abs() <= px(1.));
    });
}

#[test]
fn minimum_width_drag_reorders_panes_without_squeezing_the_headers_or_losing_drafts() {
    let mut h = Host::new();
    h.keys("a cmd-t b");
    h.split(1);
    h.update(|app, _, cx| {
        app.tabs.board = true;
        app.explorer.right = true;
        cx.notify();
    });
    h.narrow(169.);
    let (source, target, original) = h.update(|app, _, _| {
        let panes = &app.tabs.panes;
        let row = panes[0].scroll.bounds();
        let right = panes[1].body.get();
        assert_eq!(row.size.width, px(38.));
        assert!(!app.tabs.can_split());
        (
            point(row.left() + px(9.), row.center().y),
            point(right.right() - px(8.), right.center().y),
            [panes[0].active, panes[1].active],
        )
    });
    press_at(&mut h, source);
    assert_eq!(h.text(), "a");
    drag_to(&mut h, target);
    h.update(|app, _, _| {
        assert!(app.tabs.dragging());
        for pane in &app.tabs.panes {
            assert_eq!(pane.bounds.get().size.width, px(64.));
            assert!(pane.scroll.bounds().size.width >= px(38.));
        }
    });
    release_tab(&mut h, target);
    h.update(|app, w, cx| {
        assert!(!app.tabs.dragging());
        assert_eq!(app.tabs.panes[0].active, original[1]);
        assert_eq!(app.tabs.panes[1].active, original[0]);
        assert!(app.editor.read(cx).has_focus(w));
    });
    h.keys("x");
    assert_eq!(h.text(), "ax");
    h.keys("ctrl-shift-tab");
    assert_eq!(h.text(), "b");
}

#[test]
fn zoom_preserves_independent_pane_keyboard_navigation_until_the_controls_no_longer_fit() {
    let mut h = Host::new();
    h.narrow(330.);
    h.keys("a cmd-t b");
    h.split(1);
    h.keys(&"cmd-= ".repeat(5));
    h.update(|app, _, _| {
        assert_eq!(app.zoom, 1.5);
        assert!(!app.tabs.combined());
        assert_eq!(app.tabs.panes.len(), 2);
    });
    h.keys("f7 tab enter x");
    assert_eq!(h.text(), "ax");
    h.keys(&"cmd-= ".repeat(5));
    h.update(|app, _, _| {
        assert_eq!(app.zoom, 2.);
        assert!(app.tabs.combined());
    });
    h.keys("ctrl-tab");
    assert_eq!(h.text(), "b");
    h.keys("cmd-0");
    h.update(|app, _, _| assert!(!app.tabs.combined()));
    h.keys("f7 shift-tab enter");
    assert_eq!(h.text(), "ax");
}

#[test]
fn three_icon_strips_retain_owner_and_overflow_controls_at_the_split_threshold() {
    let mut h = Host::new();
    h.update(|app, _, cx| {
        app.tabs.board = true;
        app.explorer.right = true;
        cx.notify();
    });
    h.narrow(233.);
    h.mirror();
    h.update(|app, _, _| assert!(!app.tabs.can_split()));
    h.narrow(234.);
    h.mirror();
    let (active, menu) = h.update(|app, _, _| {
        assert!(!app.tabs.combined());
        assert!(!app.tabs.can_split());
        for pane in &app.tabs.panes {
            assert_eq!(pane.bounds.get().size.width, px(64.));
            assert_eq!(pane.scroll.bounds().size.width, px(38.));
        }
        let first = &app.tabs.panes[0];
        let row = first.scroll.bounds();
        (first.active, point(row.right() + px(12.), row.center().y))
    });
    press_at(&mut h, menu);
    release_tab(&mut h, menu);
    let inspector = h.update(|app, _, _| {
        assert_eq!(app.editor.entity_id(), active);
        app.tabs.menu_bounds("Task Board");
        app.tabs.menu_bounds("Close Task Board");
        app.tabs.menu_bounds("Toggle note inspector").center()
    });
    press_at(&mut h, inspector);
    release_tab(&mut h, inspector);
    h.update(|app, _, _| {
        assert!(app.inspector.visible);
        assert!(!app.tabs.menu_open());
        assert_eq!(app.editor.entity_id(), active);
    });
    h.keys("cmd-alt-i");
    h.narrow(233.);
    h.update(|app, _, _| assert!(app.tabs.combined()));
    h.narrow(234.);
    h.update(|app, _, _| {
        assert!(!app.tabs.combined());
        assert_eq!(app.tabs.panes[0].active, active);
    });
    h.keys("f7 shift-tab enter");
    h.update(|app, w, cx| {
        assert_eq!(app.tabs.panes[2].active, app.editor.entity_id());
        assert!(app.editor.read(cx).has_focus(w));
    });
}

#[test]
fn narrow_header_history_buttons_stay_put_and_leave_room_for_renaming() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.txt", "one");
    put(dir.path(), "B.txt", "two");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.txt");
    h.update(|app, _, cx| {
        app.explorer.shown = false;
        cx.notify();
    });
    h.mirror();
    h.open("B.txt");
    h.narrow(257.);
    let right = h.update(|app, _, _| app.tabs.panes[1].bounds.get());
    let click = |host: &mut Host, x| {
        let at = right.origin + point(px(x), px(20.));
        press_at(host, at);
        release_tab(host, at);
    };
    click(&mut h, 14.);
    h.columns(&["A.txt", "A.txt"], "A.txt");
    click(&mut h, 14.);
    h.columns(&["A.txt", "A.txt"], "A.txt");
    click(&mut h, 34.);
    h.columns(&["A.txt", "B.txt"], "B.txt");
    click(&mut h, 94.);
    h.update(|app, _, _| assert!(app.tabs.menu_open()));
    h.keys("escape f2");
    h.update(|app, w, cx| {
        let edit = app.explorer.creation.as_ref().unwrap();
        assert!(!edit.inline && edit.field.read(cx).has_focus(w));
    });
    h.keys("cmd-a c escape");
    h.columns(&["A.txt", "B.txt"], "B.txt");
    assert_eq!(h.text(), "two");
    assert_eq!(fs::read_to_string(dir.path().join("B.txt")).unwrap(), "two");

    // At 64px the options button stays next to the filename. The
    // displaced history controls follow this pane into All tabs.
    h.narrow(169.);
    let right = h.update(|app, _, _| app.tabs.panes[1].bounds.get());
    let options = right.origin + point(px(50.), px(20.));
    press_at(&mut h, options);
    release_tab(&mut h, options);
    h.update(|app, _, _| {
        app.tabs.menu_bounds("Rename");
    });
    h.keys("escape");
    for (action, expected) in [("Go back", "A.txt"), ("Go forward", "B.txt")] {
        h.keys("f7 shift-f10");
        let row = h.update(|app, _, _| app.tabs.menu_bounds(action).center());
        press_at(&mut h, row);
        release_tab(&mut h, row);
        h.columns(&["A.txt", expected], expected);
        h.update(|app, w, cx| {
            assert_eq!(app.editor.entity_id(), app.tabs.panes[1].active);
            assert!(app.editor.read(cx).has_focus(w));
        });
    }
}

#[test]
fn divider_preserves_one_third_of_a_narrow_pair_and_keeps_central_drop_zones() {
    let mut h = Host::new();
    h.narrow(1500.);
    h.mirror();
    h.update(|app, _, _| {
        let left = app.tabs.panes[0].bounds.get();
        let right = app.tabs.panes[1].bounds.get();
        let edge = point(left.left() + px(96.), left.center().y);
        let seam = point(right.left() + px(96.), right.center().y);
        assert_eq!(app.tabs.boundary(edge), Some(0));
        assert_eq!(app.tabs.boundary(seam), Some(1));
        assert_eq!(app.tabs.boundary(right.center()), None);
        let origin = point(app.tabs.boundary_x(1), right.center().y);
        for sign in [-1., 1.] {
            assert_eq!(
                app.tabs.boundary(origin + point(px(127. * sign), px(0.))),
                Some(1)
            );
            assert_eq!(
                app.tabs.boundary(origin + point(px(129. * sign), px(0.))),
                None
            );
        }
        app.tabs.resize_pair_key(vec![264., 264.], 0, "home");
        let widths = app.tabs.columns(528. + crate::standalone::tabs::GAP, false);
        assert!((widths[0] - 176.).abs() < 0.1);
        assert!((widths[1] - 352.).abs() < 0.1);
    });
}

#[test]
fn markdown_titles_distinguish_untitled_daily_and_saved_notes_and_respect_read_only() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Body");
    put(dir.path(), "2026-03-14.md", "Day");
    put(dir.path(), "A.txt", "Plain");
    let mut h = Host::new();
    let heading =
        |h: &mut Host| h.update(|app, _, cx| app.has_note_heading(app.editor.entity_id(), cx));
    assert!(!heading(&mut h));
    h.choose(dir.path());
    h.open("2026-03-14.md");
    assert!(!heading(&mut h));
    h.open("A.txt");
    assert!(!heading(&mut h));
    h.open("A.md");
    assert!(heading(&mut h));
    let active = h.update(|app, _, cx| {
        let target = app.note_target(app.editor.entity_id()).unwrap();
        assert!(app.can_rename_target(&target, cx));
        target
    });
    h.keys("ctrl-cmd-r f2");
    assert_eq!(h.name(), None);
    assert!(heading(&mut h));
    h.update(|app, w, cx| {
        assert!(!app.can_rename_target(&active, cx));
        app.run_note_action(active, NoteAction::RenameAt(0), w, cx);
    });
    h.draw();
    assert_eq!(h.name(), None);
    h.keys("ctrl-cmd-r f2");
    assert_eq!(h.name().as_deref(), Some("A"));
    h.keys("escape");
    assert_eq!(h.current().unwrap(), Path::new("A.md"));
}

#[test]
fn title_acceptance_keeps_focus_mode_and_goes_to_the_first_body_line() {
    for (before, after) in [("enter", "Plan.md"), ("a g e n d a enter", "agenda.md")] {
        let dir = tempfile::tempdir().unwrap();
        let note = "---\r\nstatus: Draft\r\n---\r\n\r\nBody\nSecond line";
        put(dir.path(), "Plan.md", note);
        let mut h = Host::new();
        h.choose(dir.path());
        h.open("Plan.md");
        h.update(|app, w, cx| app.toggle_focus(w, cx));
        h.draw();
        h.keys("cmd-end f2");
        h.update(|app, w, cx| {
            let edit = app.explorer.creation.as_ref().unwrap();
            assert!(app.chrome.focused() && edit.inline);
            assert!(edit.field.read(cx).has_focus(w));
            assert_eq!(edit.field.read(cx).input.range(), 0.."Plan".len());
        });
        h.keys(before);
        assert_eq!(h.current().unwrap(), Path::new(after));
        h.update(|app, w, cx| {
            assert!(app.chrome.focused());
            assert!(app.editor.read(cx).has_focus(w));
            let at = note.find("Body").unwrap();
            assert_eq!(app.editor.read(cx).input.range(), at..at);
        });
        assert_eq!(h.text(), note);
        assert_eq!(fs::read_to_string(dir.path().join(after)).unwrap(), note);
    }
}

#[test]
fn tab_out_of_a_title_commits_a_valid_filename_without_relocating_the_body_caret() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Plan.md", "Draft");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Plan.md");
    h.keys("cmd-end f2");
    assert_eq!(h.name().as_deref(), Some("Plan"));
    h.keys("n e w");
    assert_eq!(h.name().as_deref(), Some("new"));
    h.keys("tab");
    assert_eq!(h.current().unwrap(), Path::new("new.md"));
    assert_eq!(h.text(), "Draft");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.range(), 5..5));
}

#[test]
fn clicking_the_body_commits_the_title_without_editing_the_note() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let original = put(&root, "Observing plan.md", "First line\nSecond line");
    let mut host = crate::standalone::explorer::check::Check::new(None, 1280., 790.);
    host.update(|_, w, _| w.activate_window());
    host.draw();
    host.choose(&root);
    host.row("Observing plan.md");
    host.key("f2");
    host.update(|app, _, cx| {
        let field = app.explorer.name_field().unwrap();
        field.update(cx, |field, cx| {
            field.input.replace(None, "Résumé 🌙").unwrap();
            cx.notify();
        });
    });
    host.draw();
    host.click(669., 340.);
    let renamed = root.join("Résumé 🌙.md");
    host.update(|app, w, cx| {
        assert!(app.explorer.name_field().is_none());
        assert_eq!(app.file.path.as_ref(), Some(&renamed));
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.editor.read(cx).input.text(), "First line\nSecond line");
    });
    assert!(!original.exists());
    assert_eq!(
        fs::read_to_string(renamed).unwrap(),
        "First line\nSecond line"
    );
}

#[test]
fn title_rename_preserves_hidden_files_linked_drafts_and_bookmarks() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Journal/Plan.markdown", "saved");
    let link = put(dir.path(), "Index.md", "[Go](Journal/Plan.markdown)");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Journal/Plan.markdown");
    h.mirror();
    h.keys("x cmd-alt-e");
    h.update(|app, w, cx| {
        let target = app.note_target(app.editor.entity_id()).unwrap();
        app.run_note_action(target, NoteAction::Bookmark(true), w, cx);
    });
    h.draw();
    h.keys("f2");
    assert_eq!(h.name().as_deref(), Some("Plan"));
    h.update(|app, _, _| {
        assert!(!app.explorer.shown);
        assert!(app.explorer.tree.name_row.is_none());
        assert_eq!(
            app.explorer.creation.as_ref().unwrap().header,
            Some(app.editor.entity_id())
        );
    });
    h.keys("n e w enter");
    assert_eq!(h.name(), None);
    h.tabs(&["new.markdown", "new.markdown"]);
    h.same_note("xsaved", true);
    h.update(|app, w, cx| {
        assert!(!app.explorer.shown);
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(
            app.explorer.bookmarks[0].as_ref(),
            Path::new("Journal/new.markdown")
        );
    });
    assert_eq!(
        fs::read_to_string(dir.path().join("Journal/new.markdown")).unwrap(),
        "saved"
    );
    assert_eq!(
        fs::read_to_string(link).unwrap(),
        "[Go](Journal/new.markdown)"
    );
    h.keys("cmd-z");
    h.same_note("saved", false);
}

#[test]
fn title_naming_cancel_validation_and_conflicts_do_not_touch_the_note() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    let other = put(dir.path(), "B.md", "two");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("f2");
    h.keys("enter");
    assert_eq!(h.name(), None);
    h.keys("f2");
    h.keys("b enter");
    h.update(|app, _, _| assert!(app.explorer.creation.as_ref().unwrap().error.is_some()));
    h.keys("escape");
    assert_eq!(h.name(), None);
    h.keys("f2");
    h.keys("backspace enter");
    h.update(|app, _, _| assert!(app.explorer.creation.as_ref().unwrap().error.is_some()));
    h.keys("escape x");
    assert_eq!(h.text(), "xone");
    assert_eq!(h.current().unwrap(), Path::new("A.md"));
    assert_eq!(fs::read_to_string(other).unwrap(), "two");
}

#[test]
fn tab_copy_menu_uses_only_the_pressed_file_and_distinguishes_item_from_path() {
    let dir = tempfile::tempdir().unwrap();
    let source = put(dir.path(), "A.md", "one").canonicalize().unwrap();
    put(dir.path(), "B.md", "two");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    let id = h.update(|app, _, _| app.editor.entity_id());
    h.another("B.md");
    h.update(|app, _, _| {
        let tree = &mut app.explorer.tree;
        tree.select(Arc::from(Path::new("A.md")), false, false);
        tree.select(Arc::from(Path::new("B.md")), false, true);
    });
    for (keys, item) in [("home enter", true), ("home down enter", false)] {
        h.update(|app, w, cx| {
            let at = app.tabs.panes[0].scroll.bounds().center();
            app.show_tabs_menu(Some((id, at)), w, cx);
        });
        h.draw();
        h.keys("home down right");
        h.update(|app, _, _| {
            let a = app.tabs.menu_bounds("Item");
            let b = app.tabs.menu_bounds("Absolute path");
            let c = app.tabs.menu_bounds("Relative path");
            assert!(a.top() < b.top() && b.top() < c.top());
        });
        h.keys(keys);
        h.update(|app, _, cx| {
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().unwrap(),
                source.display().to_string()
            );
            assert_eq!(app.explorer.copied.is_some(), item);
            assert_eq!(app.file.name(), "B.md");
            assert_eq!(app.explorer.tree.selected.len(), 2);
            assert!(!app.tabs.menu_open());
        });
    }
}

#[test]
fn tab_menu_targets_one_note_and_rejects_replaced_or_closed_tabs() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    put(dir.path(), "B.md", "two");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    let target = h.update(|app, _, _| app.note_target(app.editor.entity_id()).unwrap());
    h.another("B.md");
    h.update(|app, w, cx| {
        let tree = &mut app.explorer.tree;
        tree.select(Arc::from(Path::new("A.md")), false, true);
        app.run_note_action(target.clone(), NoteAction::Bookmark(true), w, cx);
    });
    h.draw();
    h.update(|app, _, _| {
        assert_eq!(app.explorer.bookmarks.len(), 1);
        assert_eq!(app.explorer.bookmarks[0].as_ref(), Path::new("A.md"));
    });
    // A replacement in the same editor slot can keep the path and inode.
    h.update(|app, w, cx| {
        let id = app.tabs.panes[0].tabs[0];
        let saved = app.tabs.parked[&id].file.id;
        app.tabs.parked.get_mut(&id).unwrap().file.id = uuid::Uuid::new_v4();
        app.run_note_action(target.clone(), NoteAction::Bookmark(false), w, cx);
        app.tabs.parked.get_mut(&id).unwrap().file.id = saved;
    });
    h.draw();
    h.update(|app, _, _| assert_eq!(app.explorer.bookmarks.len(), 1));
    h.keys("ctrl-tab cmd-w");
    h.update(|app, w, cx| {
        assert!(!app.can_rename_target(&target, cx));
        app.run_note_action(target, NoteAction::Trash, w, cx);
    });
    h.draw();
    assert!(!h.cx.has_pending_prompt());
    h.tabs(&["B.md"]);
    assert_eq!(h.text(), "two");
}

#[test]
fn dismissing_keyboard_tab_actions_preserves_tab_navigation_until_escape() {
    use crate::standalone::chrome::KeyTarget;
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    put(dir.path(), "B.md", "two");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.another("B.md");
    h.keys("f7 shift-f10");
    h.update(|app, _, _| {
        app.tabs.menu_bounds("Current file options");
        app.tabs.menu_bounds("Reopen closed tab");
        app.tabs.menu_bounds("Open in new pane");
    });
    h.keys("escape");
    h.update(|app, w, _| {
        assert!(!app.tabs.menu_open());
        assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Tabs));
    });
    h.keys("left escape");
    assert_eq!(h.text(), "one");
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
}

#[test]
fn keyboard_tab_export_uses_the_pressed_note_and_rejects_a_replaced_document() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    let saved = put(&root, "Journal.MARKDOWN", "observations");
    put(&root, "Next.md", "other pane");
    let mut h = Host::restart(&root, &store);
    h.use_manual_save();
    h.open("Journal.MARKDOWN");
    h.keys("cmd-end x");
    let target = h.update(|app, _, _| app.editor.entity_id());
    h.another("Next.md");
    h.split(1);
    let menu = |h: &mut Host| {
        h.update(|app, w, cx| {
            let at = app.tabs.panes[0].scroll.bounds().center();
            app.show_tabs_menu(Some((target, at)), w, cx);
        });
        h.draw();
        h.update(|app, _, _| {
            app.tabs.menu_bounds("Export as PDF…");
            assert_eq!(app.file.name(), "Next.md");
        });
        h.keys("end up up up up up up"); // Export precedes Rename and Move.
    };
    menu(&mut h);
    h.keys("enter");
    assert!(h.update(|app, _, _| app.chrome.export_open()));
    assert_eq!(h.text(), "observationsx");
    h.keys("escape");
    h.columns(&["Journal.MARKDOWN", "Next.md"], "Journal.MARKDOWN");
    assert_eq!(fs::read_to_string(saved).unwrap(), "observations");

    h.keys("ctrl-tab");
    menu(&mut h);
    // Keep the path but change the edition the menu originally targeted.
    h.update(|app, _, _| {
        app.tabs.parked.get_mut(&target).unwrap().file.id = uuid::Uuid::new_v4();
    });
    h.keys("enter");
    assert!(h.update(|app, _, _| !app.tabs.menu_open() && !app.chrome.export_open()));
    h.columns(&["Journal.MARKDOWN", "Next.md"], "Next.md");
}

#[test]
fn parked_file_actions_on_the_task_board_only_activate_the_target_when_needed() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    put(dir.path(), "B.md", "two");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    let parked = h.update(|app, _, _| app.editor.entity_id());
    h.another("B.md");
    h.keys("cmd-alt-t");
    let menu = |h: &mut Host| {
        h.update(|app, w, cx| {
            assert!(app.tasks.shown && app.tabs.board);
            assert_eq!(app.file.name(), "B.md");
            let at = app.tabs.panes[0].scroll.bounds().center();
            app.show_tabs_menu(Some((parked, at)), w, cx);
        });
        h.draw();
    };
    menu(&mut h);
    h.update(|app, _, _| {
        app.tabs.menu_bounds("Add bookmark");
        app.tabs.menu_bounds("Export as PDF…");
    });
    h.keys("end up up up enter");
    h.update(|app, _, _| {
        assert!(app.tasks.shown && !app.tabs.menu_open());
        assert_eq!(app.explorer.bookmarks.len(), 1);
        assert_eq!(app.explorer.bookmarks[0].as_ref(), Path::new("A.md"));
    });
    menu(&mut h);
    h.keys("end up up up up up up enter");
    h.update(|app, _, _| {
        assert!(app.chrome.export_open() && !app.tasks.shown && app.tabs.board);
        assert_eq!(app.editor.entity_id(), parked);
        assert!(!app.can_reopen_tab());
    });
    h.keys("escape");
    assert_eq!(h.text(), "one");
}

#[test]
fn non_markdown_tab_omits_export_and_bookmarks_the_background_file() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.txt", "plain");
    put(dir.path(), "B.md", "foreground");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.txt");
    let target = h.update(|app, _, _| app.editor.entity_id());
    h.another("B.md");
    h.update(|app, w, cx| {
        let at = app.tabs.panes[0].scroll.bounds().center();
        app.show_tabs_menu(Some((target, at)), w, cx);
    });
    h.draw();
    h.keys("end up up up enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("B.md")));
    h.update(|app, _, _| {
        assert!(!app.chrome.export_open() && !app.tabs.menu_open());
        assert_eq!(app.explorer.bookmarks.len(), 1);
        assert_eq!(app.explorer.bookmarks[0].as_ref(), Path::new("A.txt"));
    });
}

#[test]
fn pdf_header_revalidates_the_file_before_handing_it_to_the_default_app() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    let path = put(&root, "Paper.PDF", "");
    fs::write(
        &path,
        crate::standalone::pdf::fixture::document("Paper", 1, false),
    )
    .unwrap();
    let mut h = Host::restart(&root, &store);
    h.open("Paper.PDF");
    h.update(|app, w, cx| app.show_note_menu(app.editor.entity_id(), None, w, cx));
    h.draw();
    h.update(|app, _, _| {
        app.tabs.menu_bounds("Open in default app");
    });
    // Remove the source before activation. This virtual window must only
    // present the failure prompt, with no system opener involved.
    fs::remove_file(path).unwrap();
    h.keys("home enter");
    h.answer("OK");
    h.tabs(&["Paper.PDF"]);
    assert!(!h.update(|app, _, _| app.tabs.menu_open()));
}
