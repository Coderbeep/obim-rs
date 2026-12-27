//! Verify toolbar geometry and input through the same virtual window as Files.
use super::*;
use crate::standalone::explorer::check::Check;

fn bounds(host: &mut Check, index: usize) -> Bounds<Pixels> {
    host.update(|app, _, _| {
        let handle = &app.tabs.panes[0].scroll;
        let mut b = handle.bounds_for_item(index).expect("tab bounds");
        b.origin += handle.offset();
        b
    })
}

fn all_tabs(host: &mut Check, pane: usize) {
    // The dropdown anchor sits four pixels below the chevron's lower right.
    let at = host.update(|app, _, _| app.tabs.panes[pane].anchor.bottom_right())
        - point(px(16.), px(20.));
    host.click(at.x.into(), at.y.into());
    host.update(|app, _, _| {
        let menu = app.tabs.menu.as_ref().unwrap();
        assert!(menu.item_bounds("Close other tabs").is_none());
        assert!(menu.item_bounds("Tabs and panes").is_none());
        assert!(app.tabs.menu_owner == Some(MenuTriggerOwner::AllTabs(app.editor.entity_id())));
    });
}

fn tab_submenu(host: &mut Check, name: &str) {
    let at = host.update(|app, _, _| app.tabs.menu_bounds(name).center());
    host.hover(at.x.into(), at.y.into());
    host.advance(160);
}

fn select(host: &mut Check, index: usize) {
    let pt = bounds(host, index).center();
    host.click(pt.x.into(), pt.y.into());
}

fn middle(host: &mut Check, position: Point<Pixels>) {
    press_middle(host, position);
    release_middle(host, position);
}

fn press_middle(host: &mut Check, position: Point<Pixels>) {
    host.event(PlatformInput::MouseDown(MouseDownEvent {
        position,
        button: MouseButton::Middle,
        click_count: 1,
        ..Default::default()
    }));
}

fn release_middle(host: &mut Check, position: Point<Pixels>) {
    host.event(PlatformInput::MouseUp(MouseUpEvent {
        position,
        button: MouseButton::Middle,
        click_count: 1,
        ..Default::default()
    }));
}

fn order(host: &mut Check, names: &[&str], active: &str) {
    host.update(|app, _, _| {
        let order: Vec<_> = app.tabs.order().map(|id| app.tab_file(id).name()).collect();
        assert_eq!(order, names);
        assert_eq!(app.file.name(), active);
        assert_eq!(app.tabs.parked.len() + 1, names.len());
        assert!(!app.tabs.dragging());
    });
}

fn press(host: &mut Check, from: Point<Pixels>) {
    host.event(PlatformInput::MouseDown(MouseDownEvent {
        position: from,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
}

fn begin(host: &mut Check, from: Point<Pixels>, position: Point<Pixels>) {
    press(host, from);
    host.event(PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    }));
}

fn release(host: &mut Check, position: Point<Pixels>) {
    host.event(PlatformInput::MouseUp(MouseUpEvent {
        position,
        button: MouseButton::Left,
        ..Default::default()
    }));
}

pub(in crate::standalone) fn run(output: Option<PathBuf>, root: &Path, plan: &str) {
    let mut host = Check::new(output.clone(), 1320., 790.);
    host.choose(root);
    host.row("Equipment.md");
    host.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            e.input.replace(None, "Field kit\n\n").unwrap();
            cx.notify();
        })
    });
    host.draw();
    let toolbar = point(px(714.), px(20.));
    let y = px(host.row_y("Atlas.md"));
    host.grab_at(point(px(148.), y), toolbar);
    host.key("escape");
    host.release_at(toolbar);
    order(&mut host, &["Equipment.md"], "Equipment.md");
    host.grab_at(point(px(148.), y), toolbar);
    host.release_at(toolbar);
    order(&mut host, &["Equipment.md", "Atlas.md"], "Atlas.md");
    let y = px(host.row_y("Equipment.md"));
    host.grab_at(point(px(148.), y), toolbar);
    host.release_at(toolbar);
    order(
        &mut host,
        &["Equipment.md", "Atlas.md", "Equipment.md"],
        "Equipment.md",
    );
    host.update(|app, _, cx| {
        let ids = &app.tabs.panes[0].tabs;
        assert_ne!(ids[0], ids[2]);
        assert_eq!(app.tab_file(ids[0]).id, app.tab_file(ids[2]).id);
        assert!(app.editor.read(cx).input.text().starts_with("Field kit"));
    });
    host.capture("workspace-new-view.png");
    host.key("cmd-w");
    host.key("ctrl-tab");
    order(&mut host, &["Equipment.md", "Atlas.md"], "Equipment.md");
    host.update(|app, _, cx| assert!(app.editor.read(cx).input.text().starts_with("Field kit")));
    let atlas = bounds(&mut host, 1).center();
    middle(&mut host, atlas);
    order(&mut host, &["Equipment.md"], "Equipment.md");
    let y = host.row_y(plan);
    middle(&mut host, point(px(160.), px(y)));
    order(&mut host, &["Equipment.md", plan], plan);
    // The title strip now extends through the former New tab button.
    host.update(|app, w, _| {
        let pane = &app.tabs.panes[0];
        let footer_top = w.viewport_size().height - px(chrome::STATUS_HEIGHT);
        assert_eq!(pane.bounds.get().bottom(), footer_top);
        let gap = pane.anchor.bottom_right().x - pane.scroll.bounds().right();
        assert!(
            (gap - px(36.)).abs() <= px(1.),
            "title strip to chevron: {gap:?}"
        );
    });
    host.key("cmd-t");
    order(
        &mut host,
        &["Equipment.md", plan, "Untitled.md"],
        "Untitled.md",
    );
    host.row("Atlas.md");
    let original = ["Equipment.md", plan, "Atlas.md"];
    order(&mut host, &original, "Atlas.md");
    select(&mut host, 1);
    order(&mut host, &original, plan);
    host.click(1300., 20.);
    host.key("ctrl-cmd-i");
    host.key("right");
    host.key("ctrl-shift-down");
    host.click(1030., 29.);
    host.click(1160., 147.);
    host.update(|app, w, cx| {
        assert!(app.inspector.visible && app.editor.read(cx).has_focus(w));
        assert!(app.tabs.parked[&app.tabs.panes[0].tabs[0]].changed(cx));
    });
    let from = bounds(&mut host, 2).center();
    let before = bounds(&mut host, 0).origin + point(px(10.), px(16.));
    press(&mut host, from);
    host.update(|app, _, _| {
        assert_eq!(app.file.name(), "Atlas.md");
        assert!(app.tabs.dragging());
    });
    host.capture("workspace-tab-pressed.png");
    release(&mut host, from);
    host.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    select(&mut host, 1);
    begin(&mut host, from, before);
    host.capture("workspace-drag.png");
    host.key("escape");
    release(&mut host, before);
    order(&mut host, &original, "Atlas.md");
    host.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    host.drag(from, point(px(580.), px(150.)));
    order(&mut host, &original, "Atlas.md");
    host.drag(from, before);
    let next = ["Atlas.md", "Equipment.md", plan];
    order(&mut host, &next, "Atlas.md");
    select(&mut host, 2);
    order(&mut host, &next, plan);
    host.event(PlatformInput::MouseMove(MouseMoveEvent {
        position: point(px(925.), px(414.)),
        ..Default::default()
    }));
    host.capture("workspace-tabs.png");
    all_tabs(&mut host, 0);
    host.capture("workspace-menu.png");
    let at = host.update(|app, _, _| {
        app.tabs
            .menu
            .as_ref()
            .unwrap()
            .item_bounds("Atlas")
            .unwrap()
            .center()
    });
    host.click(at.x.into(), at.y.into());
    order(&mut host, &next, "Atlas.md");
    host.key("ctrl-shift-tab");
    order(&mut host, &next, plan);
    host.update(|app, _, cx| app.appearance(Some(true), cx));
    host.capture("workspace-dark.png");
    host.click(980., 28.);
    host.update(|app, _, _| assert!(!app.inspector.visible));
    host.click(1300., 20.);
    host.update(|app, _, _| assert!(app.inspector.visible));
    let pt = bounds(&mut host, 0).center();
    middle(&mut host, pt);
    order(&mut host, &["Equipment.md", plan], plan);
    let b = bounds(&mut host, 1);
    host.click((b.right() - px(15.)).into(), b.center().y.into());
    order(&mut host, &["Equipment.md"], "Equipment.md");
    host.update(|app, _, cx| assert!(app.editor.read(cx).input.text().starts_with("Field kit")));
    host.key("cmd-alt-shift-t");
    order(&mut host, &["Equipment.md", plan], plan);
    host.key("cmd-alt-t");
    host.update(|app, _, _| assert!(app.tasks.shown && !app.inspector.visible));
    select(&mut host, 0);
    host.update(|app, _, _| assert!(app.tabs.board && app.inspector.visible && !app.tasks.shown));
    host.key("ctrl-shift-tab");
    host.update(|app, _, _| assert!(app.tasks.shown && !app.inspector.visible));
    host.key("cmd-w");
    host.update(|app, _, _| assert!(!app.tabs.board && app.inspector.visible));
    host.key("cmd-alt-t");
    select(&mut host, 0);
    let board = host.update(|app, _, _| {
        let b = app.tabs.panes[0].scroll.bounds();
        point(b.left() - px(20.), b.center().y)
    });
    host.context_click(board, false);
    let close = host.update(|app, _, _| {
        assert!(app.tabs.board && !app.tasks.shown);
        assert_eq!(app.file.name(), "Equipment.md");
        app.tabs.menu_bounds("Close tab").center()
    });
    host.click(close.x.into(), close.y.into());
    host.update(|app, _, _| assert!(!app.tabs.board && !app.tasks.shown));
    order(&mut host, &["Equipment.md", plan], "Equipment.md");
    host.key("cmd-shift-t");
    let board = host.update(|app, w, _| {
        assert!(app.tabs.board && app.tasks.shown && app.tasks.focus.is_focused(w));
        let b = app.tabs.panes[0].scroll.bounds();
        point(b.left() - px(20.), b.center().y)
    });
    middle(&mut host, board);
    host.update(|app, _, _| assert!(!app.tabs.board && !app.tasks.shown));
    order(&mut host, &["Equipment.md", plan], "Equipment.md");
    println!(
        "Passed top toolbar, Files drop, Files middle click, new, active and inactive close, reopen, reordered notes, drag cancellation, menu and Task Board."
    );

    pointer_close_checks(root, plan);
    compact_split_checks(output.clone(), root);
    zoomed_split_checks(output.clone(), root);
    split_checks(output.clone(), root, plan);
    file_split_checks(output.clone(), root, plan);
    workspace_relaunch(output.clone(), root, plan);
    navigation(output.clone(), root, plan);
    breadcrumbs(output.clone());
    duplicate_titles(output.clone());
    chrome::check::run(output.clone(), root, plan);
    external_changes(output.clone());
    shared_views(output.clone(), root, plan);
    compact_file_menu(output.clone(), root);
    let mut small = Check::new(output, 430., 690.);
    for path in [
        plan,
        "Atlas.md",
        "Equipment.md",
        "December.md",
        "Winter sky.md",
    ] {
        small.update(|app, w, cx| {
            let note = Document::load(&root.join(path), false).unwrap();
            if path == plan {
                app.present(note, None, true, w, cx)
            } else {
                app.add_tab(note, true, w, cx)
            }
        });
        small.draw();
    }
    small.draw();
    let b = bounds(&mut small, 4);
    small.update(|app, _, _| {
        assert!(app.tabs.panes[0].scroll.offset().x < px(0.));
        assert!(
            app.tabs.panes[0].scroll.bounds().contains(&b.center()),
            "last tab {b:?} outside {:?}",
            app.tabs.panes[0].scroll.bounds()
        );
    });
    small.capture("workspace-compact.png");
    small.key("ctrl-tab");
    small.draw();
    let first = bounds(&mut small, 0);
    small.update(|app, _, _| {
        assert_eq!(app.file.name(), plan);
        assert!(app.tabs.panes[0].scroll.bounds().contains(&first.center()));
    });
    let edge = small.update(|app, _, _| {
        let b = app.tabs.panes[0].scroll.bounds();
        point(b.right() - px(4.), b.center().y)
    });
    let names = [
        plan,
        "Atlas.md",
        "Equipment.md",
        "December.md",
        "Winter sky.md",
    ];
    begin(&mut small, first.center(), edge);
    small.advance(190);
    let scrolled = small.update(|app, _, _| app.tabs.panes[0].scroll.offset().x);
    assert!(scrolled < px(-80.), "held edge moved by {scrolled:?}");
    small.key("escape");
    release(&mut small, edge);
    small.advance(200);
    small.update(|app, _, _| assert_eq!(app.tabs.panes[0].scroll.offset().x, scrolled));
    order(&mut small, &names, plan);
    small.key("ctrl-shift-tab");
    small.draw();
    let last = bounds(&mut small, 4);
    let destination = bounds(&mut small, 3).origin + point(px(4.), px(16.));
    small.drag(last.center(), destination);
    order(
        &mut small,
        &[
            plan,
            "Atlas.md",
            "Equipment.md",
            "Winter sky.md",
            "December.md",
        ],
        "Winter sky.md",
    );
    let pt = bounds(&mut small, 3).center();
    small.context_click(pt, true);
    small.capture("workspace-tab-menu-compact.png");
    let at = small.update(|app, _, _| {
        let menu = app.tabs.menu.as_ref().unwrap();
        for label in ["Close other tabs", "Tabs and panes", "New tab", "Copy"] {
            assert!(menu.item_bounds(label).is_none(), "unexpected {label}");
        }
        app.tabs.menu_bounds("Close tab").center()
    });
    small.click(at.x.into(), at.y.into());
    order(
        &mut small,
        &[plan, "Atlas.md", "Equipment.md", "December.md"],
        "Equipment.md",
    );
    small.click(410., 20.);
    small.update(|app, _, _| assert!(app.inspector.visible));
    println!(
        "Passed overflowing tabs, held-edge scrolling, cancellation, reordering after scrolling, single-tab close, active reveal and right control at compact width."
    );
}

fn card(host: &mut Check, i: usize) -> Bounds<Pixels> {
    host.update(|app, _, _| app.tabs.panes[i].bounds.get())
}
fn title(host: &mut Check, i: usize, j: usize) -> Point<Pixels> {
    host.update(|app, _, _| {
        let scroll = &app.tabs.panes[i].scroll;
        let pt = scroll.bounds_for_item(j).unwrap().center() + scroll.offset();
        assert!(
            scroll.bounds().contains(&pt),
            "tab {i}/{j} outside {:?} at {pt:?}",
            scroll.bounds()
        );
        pt
    })
}
fn shown(host: &mut Check, visible: &[&str], focus: &str) {
    host.update(|app, _, cx| {
        let names = app
            .tabs
            .panes
            .iter()
            .map(|p| app.tab_file(p.active).name())
            .collect::<Vec<_>>();
        assert_eq!(names, visible);
        assert_eq!(app.file.name(), focus);
        assert_eq!(app.tabs.order().count(), app.tabs.parked.len() + 1);
        assert!(app.tabs.panes.iter().all(|p| p.tabs.contains(&p.active)));
        assert!(
            app.tabs
                .panes
                .iter()
                .all(|p| p.bounds.get().size.width >= px(200.))
        );
        assert_eq!(
            app.tabs
                .panes
                .iter()
                .filter(|p| p.active == app.editor.entity_id())
                .count(),
            1
        );
        assert!(
            app.tabs
                .order()
                .all(|id| !app.tab_editor(id).read(cx).input.session.is_disposed())
        );
    });
}
fn pointer_close_checks(root: &Path, plan: &str) {
    // At this width four documents share the bar. Repeated closes must
    // leave the next target under the pointer until it leaves the row.
    let mut h = Check::new(None, 780., 630.);
    h.update(|app, _, _| app.explorer.shown = false);
    for path in [plan, "Atlas.md", "Equipment.md", "December.md"] {
        h.update(|app, w, cx| {
            let note = Document::load(&root.join(path), false).unwrap();
            if path == plan {
                app.present(note, None, true, w, cx)
            } else {
                app.add_tab(note, true, w, cx)
            }
        });
        h.draw();
    }
    let b = bounds(&mut h, 1);
    let another = bounds(&mut h, 2).center();
    press_middle(&mut h, b.center());
    order(
        &mut h,
        &[plan, "Atlas.md", "Equipment.md", "December.md"],
        "December.md",
    );
    release_middle(&mut h, another);
    order(
        &mut h,
        &[plan, "Atlas.md", "Equipment.md", "December.md"],
        "December.md",
    );
    press_middle(&mut h, b.center());
    release_middle(&mut h, point(b.center().x, px(100.)));
    h.update(|app, _, _| assert!(app.tabs.middle_press.is_none()));
    let at = point(b.right() - px(15.), b.center().y);
    h.hover(at.x.into(), at.y.into());
    h.click(at.x.into(), at.y.into());
    order(
        &mut h,
        &[plan, "Equipment.md", "December.md"],
        "December.md",
    );
    assert_eq!(bounds(&mut h, 1), b);
    middle(&mut h, at);
    order(&mut h, &[plan, "December.md"], "December.md");
    assert_eq!(bounds(&mut h, 1), b);
    h.hover(at.x.into(), 95.);
    h.update(|app, _, _| assert!(app.tabs.panes[0].frozen_width.get().is_none()));
    assert!(bounds(&mut h, 1).size.width > b.size.width);
}

fn compact_split_checks(output: Option<PathBuf>, root: &Path) {
    let mut h = Check::new(output, 369., 520.);
    h.update(|app, w, cx| {
        app.explorer.shown = false;
        app.explorer.right = true;
        app.tabs.board = true;
        let note = Document::load(&root.join("Atlas.md"), false).unwrap();
        app.present(note, None, true, w, cx);
    });
    h.draw();
    h.key("cmd-\\");
    let left = card(&mut h, 0);
    let right = card(&mut h, 1);
    let available = 369. - 40. - 2. * 8. - 1.;
    assert_eq!(left.left(), px(8.));
    assert_eq!(left.size.width, px(available / 2.));
    assert_eq!(right.size.width, px(available / 2.));
    assert_eq!(right.left() - left.right(), px(1.));
    h.capture("panes-floor.png");
    // The thin line retains an eight-pixel hit target.
    let seam = point(left.right() - px(2.), left.center().y);
    h.drag(seam, seam - point(px(90.), px(0.)));
    let narrow = card(&mut h, 0);
    assert!((narrow.size.width - px(available / 3.)).abs() <= px(1.));
    let menu = h.update(|app, _, _| {
        let pane = &app.tabs.panes[0];
        let row = pane.scroll.bounds();
        assert!(row.size.width >= px(38.));
        assert_eq!(app.tabs.boundary(narrow.center()), None);
        assert!(pane.toolbar.get().contains(&row.center()));
        point(row.right() + px(12.), row.center().y)
    });
    h.capture("panes-floor-resized.png");
    h.click(menu.x.into(), menu.y.into());
    h.update(|app, _, _| {
        assert!(app.tabs.menu_open());
        app.tabs.menu_bounds("Atlas");
    });
    h.key("escape");
    let first = title(&mut h, 0, 0);
    h.click(first.x.into(), first.y.into());
    h.update(|app, _, _| {
        assert_eq!(app.tabs.panes.len(), 2);
        assert_eq!(app.tabs.panes[0].active, app.editor.entity_id());
    });
    h.key("cmd-shift-f");
    let menu = h.update(|app, _, _| {
        assert!(app.chrome.focused() && !app.chrome.single());
        let row = app.tabs.panes[1].scroll.bounds();
        point(row.right() + px(18.), row.center().y)
    });
    h.hover(menu.x.into(), menu.y.into());
    h.update(|app, _, _| assert!(app.chrome.edge().is_none()));
    h.click(menu.x.into(), menu.y.into());
    h.update(|app, _, _| {
        assert!(app.tabs.menu_open());
        assert_eq!(app.tabs.panes[1].active, app.editor.entity_id());
        app.tabs.menu_bounds("Atlas");
    });
    h.capture("panes-focus-tabs.png");
    h.key("escape");
}

fn zoomed_split_checks(output: Option<PathBuf>, root: &Path) {
    // At 200% zoom the 338px window leaves exactly 129 logical pixels:
    // two independent strips and a single separator.
    let mut h = Check::new(output, 338., 1000.);
    h.choose(root);
    h.update(|app, w, cx| {
        app.explorer.shown = false;
        app.explorer.right = true;
        app.tabs.board = true;
        let note = Document::load(&root.join("Atlas.md"), false).unwrap();
        app.present(note, None, true, w, cx);
        app.change_zoom(2., w, cx);
    });
    h.draw();
    h.key("cmd-\\");
    let (active, menu, source, target) = h.update(|app, _, _| {
        assert_eq!(app.tabs.panes.len(), 2);
        assert!(!app.tabs.combined() && !app.tabs.can_split());
        let pane = &app.tabs.panes[0];
        let row = pane.scroll.bounds();
        let right = app.tabs.panes[1].body.get();
        assert_eq!(row.size.width, px(38.));
        assert_eq!(right.size.width, px(64.));
        (
            pane.active,
            point(row.right() + px(12.), row.center().y),
            point(row.left() + px(9.), row.center().y),
            point(right.right() - px(8.), right.center().y),
        )
    });
    h.capture("panes-zoomed-minimum.png");
    press(&mut h, menu);
    release(&mut h, menu);
    h.update(|app, _, _| {
        assert!(app.tabs.menu_open());
        assert_eq!(app.editor.entity_id(), active);
        app.tabs.menu_bounds("Atlas");
        app.tabs.menu_bounds("Task Board");
        app.tabs.menu_bounds("Close Task Board");
        app.tabs.menu_bounds("Toggle note inspector");
    });
    h.capture("panes-zoomed-overflow.png");
    h.key("escape");
    begin(&mut h, source, target);
    for i in 0..2 {
        assert_eq!(card(&mut h, i).size.width, px(64.));
    }
    h.capture("panes-zoomed-move.png");
    release(&mut h, target);
    h.update(|app, w, cx| {
        assert_eq!(app.tabs.panes[1].active, active);
        assert_eq!(app.editor.entity_id(), active);
        assert!(app.editor.read(cx).has_focus(w));
    });
    h.key("cmd-0");
}

fn split_checks(output: Option<PathBuf>, root: &Path, plan: &str) {
    let mut h = Check::new(output, 1540., 830.);
    h.choose(root);
    h.row(plan);
    for note in ["Atlas.md", "Equipment.md"] {
        let y = px(h.row_y(note));
        middle(&mut h, point(px(148.), y));
    }
    h.key("ctrl-tab");
    order(&mut h, &[plan, "Atlas.md", "Equipment.md"], plan);
    let at = card(&mut h, 0);
    let edge = point(at.right() - px(96.), at.center().y);
    let from = title(&mut h, 0, 2);
    begin(&mut h, from, edge);
    h.update(|app, _, _| {
        let tabs = &app.tabs;
        assert_eq!(tabs.boundary(edge), Some(1));
        assert_eq!(tabs.panes[0].bounds.get().right(), at.right() - px(40.));
    });
    h.capture_checked("panes-drag.png", |frame| {
        // Sample the centre of the edge preview in both rows of this
        // light, 2x fixture. A missing paper behind the tint paints black.
        let x = (f32::from(at.right() - px(16.)) * 2.).round() as u32;
        let header = frame.get_pixel(x, 40);
        let body = frame.get_pixel(x, frame.height() / 2);
        assert!(body[0] > 128 && body[3] == 255, "{body:?}");
        assert!(
            header.0.iter().zip(body.0).all(|(a, b)| a.abs_diff(b) < 5),
            "split marker changed from {header:?} to {body:?}"
        );
    });
    h.key("escape");
    release(&mut h, edge);
    shown(&mut h, &["Equipment.md"], "Equipment.md");
    h.drag(from, edge);
    shown(&mut h, &["Atlas.md", "Equipment.md"], "Equipment.md");
    select(&mut h, 0);
    let equipment = title(&mut h, 1, 0);
    h.click(equipment.x.into(), equipment.y.into());
    shown(&mut h, &[plan, "Equipment.md"], "Equipment.md");
    h.capture("panes-side-by-side.png");
    all_tabs(&mut h, 1);
    h.update(|app, _, _| {
        let menu = app.tabs.menu.as_ref().unwrap();
        app.tabs.menu_bounds("Move tab to left pane");
        assert!(menu.item_bounds("Equipment").is_some());
        assert!(menu.item_bounds("Atlas").is_none());
    });
    h.key("escape");
    let inactive = title(&mut h, 0, 1);
    h.context_click(inactive, false);
    let export = h.update(|app, _, _| {
        assert!(app.tabs.menu_owner.is_none());
        assert_eq!(app.file.name(), "Equipment.md");
        let menu = app.tabs.menu.as_ref().unwrap();
        for label in [
            "Close other tabs",
            "Tabs and panes",
            "New tab",
            "Open in new pane",
        ] {
            assert!(menu.item_bounds(label).is_none(), "unexpected {label}");
        }
        for label in [
            "Move to folder…",
            "Add bookmark",
            "Show in Finder",
            "Move to Trash…",
        ] {
            app.tabs.menu_bounds(label);
        }
        app.tabs.menu_bounds("Export as PDF…").center()
    });
    h.update(|app, _, _| {
        let bounds = |label| app.tabs.menu_bounds(label);
        for (last, first) in [
            ("Close tab", "Copy"),
            ("Export as PDF…", "Rename"),
            ("Move to folder…", "Add bookmark"),
            ("Show in Finder", "Move to Trash…"),
        ] {
            assert!(
                bounds(first).top() > bounds(last).bottom(),
                "separator before {first}"
            );
        }
    });
    h.capture("workspace-tab-file-actions.png");
    tab_submenu(&mut h, "Copy");
    h.capture("workspace-tab-copy.png");
    let path = h.update(|app, _, _| app.tabs.menu_bounds("Relative path").center());
    h.click(path.x.into(), path.y.into());
    h.update(|app, _, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("Atlas.md")
        );
        assert_eq!(app.file.name(), "Equipment.md");
        assert!(!app.tabs.menu_open());
    });
    h.context_click(inactive, false);
    h.click(export.x.into(), export.y.into());
    h.update(|app, _, _| {
        assert!(app.chrome.export_open() && !app.tabs.menu_open());
        assert_eq!(app.file.name(), "Atlas.md");
    });
    h.key("escape");
    let original = title(&mut h, 0, 0);
    h.click(original.x.into(), original.y.into());
    let equipment = title(&mut h, 1, 0);
    h.click(equipment.x.into(), equipment.y.into());
    shown(&mut h, &[plan, "Equipment.md"], "Equipment.md");
    let left = card(&mut h, 0);
    let right = card(&mut h, 1);
    assert!((left.size.width - right.size.width).abs() < px(2.));
    let seam = point((left.right() + right.left()) / 2., left.center().y);
    let more = seam + point(px(95.), px(0.));
    begin(&mut h, seam, more);
    assert!(card(&mut h, 0).size.width > left.size.width + px(90.));
    h.key("escape");
    release(&mut h, more);
    assert_eq!(card(&mut h, 0), left);
    h.drag(seam, more);
    let wide = card(&mut h, 0);
    assert!(wide.size.width > left.size.width + px(90.));
    let before = h.update(|app, _, cx| app.editor.read(cx).input.text());
    h.click(
        f32::from(wide.left()) + 80.,
        244. + AppView::NOTE_HEADING_HEIGHT,
    );
    shown(&mut h, &[plan, "Equipment.md"], plan);
    let text = h.update(|app, w, cx| {
        let e = app.editor.read(cx);
        assert!(e.has_focus(w));
        assert!(
            e.input.range().start > 0,
            "first click should also hit the text"
        );
        e.input.text()
    });
    h.key("enter");
    h.update(|app, _, cx| {
        assert!(app.dirty);
        assert_ne!(app.editor.read(cx).input.text(), text);
        let id = app.tabs.panes[1].active;
        assert_eq!(app.tab_editor(id).read(cx).input.text(), before);
    });
    h.key("cmd-alt-i");
    h.update(|app, _, cx| assert!(app.any_dirty(cx)));
    let right = card(&mut h, 1);
    h.click(f32::from(right.left()) + 87., 82.);
    shown(&mut h, &[plan, "Equipment.md"], "Equipment.md");
    h.key("cmd-alt-i");
    h.key("ctrl-tab");
    shown(&mut h, &[plan, "Equipment.md"], plan);
    h.key("cmd-z");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), text));
    h.key("cmd-alt-i");
    h.capture("panes-inspector.png");
    h.update(|app, _, cx| app.appearance(Some(true), cx));
    h.capture("panes-dark.png");
    h.update(|app, _, cx| app.appearance(Some(false), cx));
    h.key("cmd-alt-i");
    // The remaining tab carries the entire pane, even across its own divider.
    let from = title(&mut h, 1, 0);
    begin(&mut h, from, edge);
    h.update(|app, _, _| {
        let tabs = &app.tabs;
        let id = tabs.panes[1].active;
        let intent = tabs.drop_intent(id, edge, false, false).unwrap();
        assert_eq!(intent.blocked, Some("Pane is already at this position"));
        assert_eq!(tabs.panes[1].bounds.get().right(), at.right());
    });
    h.capture("panes-invalid-edge.png");
    h.event(PlatformInput::MouseMove(MouseMoveEvent {
        position: more,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    }));
    let gap = card(&mut h, 1).left() - card(&mut h, 0).right();
    assert!((gap - px(8.)).abs() <= px(1.));
    h.capture("panes-move-seam.png");
    release(&mut h, more);
    shown(&mut h, &["Equipment.md", plan], "Equipment.md");
    assert!((card(&mut h, 1).size.width - wide.size.width).abs() < px(2.));
    let seam = card(&mut h, 0).top_right() + point(px(4.), px(220.));
    let atlas = title(&mut h, 1, 1);
    h.drag(atlas, seam);
    shown(&mut h, &["Equipment.md", "Atlas.md", plan], "Atlas.md");
    h.capture("panes-three.png");
    let atlas = title(&mut h, 1, 0);
    let to = title(&mut h, 2, 0) - point(px(30.), px(0.));
    h.drag(atlas, to);
    order(&mut h, &["Equipment.md", "Atlas.md", plan], "Atlas.md");
    shown(&mut h, &["Equipment.md", "Atlas.md"], "Atlas.md");
    let first = title(&mut h, 0, 0);
    let other = card(&mut h, 1).center();
    begin(&mut h, first, other);
    h.capture("panes-merge.png");
    release(&mut h, other);
    order(&mut h, &["Atlas.md", plan, "Equipment.md"], "Equipment.md");
    shown(&mut h, &["Equipment.md"], "Equipment.md");
    select(&mut h, 0);
    all_tabs(&mut h, 0);
    let split = h.update(|app, _, _| {
        for label in ["Reopen closed tab", "Open in new pane", "Split right"] {
            app.tabs.menu_bounds(label);
        }
        app.tabs.menu_bounds("Split left").center()
    });
    h.capture("workspace-tab-list-actions.png");
    h.click(split.x.into(), split.y.into());
    shown(&mut h, &["Atlas.md", plan], "Atlas.md");
    h.key("cmd-alt-t");
    h.update(|app, _, _| assert!(app.tasks.shown && !app.inspector.visible && app.tabs.combined()));
    h.key("cmd-alt-t");
    shown(&mut h, &["Atlas.md", plan], "Atlas.md");
    h.key("cmd-w");
    shown(&mut h, &[plan], plan);
    println!(
        "Passed both split edges, separator, cancellation, live resize, pane move, merge, first-click editing, Undo, board and close."
    );
}

fn drag_file(h: &mut Check, note: &str, to: Point<Pixels>) {
    let y = px(h.row_y(note));
    h.grab_at(point(px(148.), y), to);
}

fn file_split_checks(output: Option<PathBuf>, root: &Path, plan: &str) {
    let mut h = Check::new(output, 1510., 790.);
    h.choose(root);
    h.row(plan);
    let initial = h.update(|app, _, cx| app.editor.read(cx).input.text());
    let first = card(&mut h, 0);
    let left = point(first.left() + px(76.), first.center().y);
    drag_file(&mut h, "Equipment.md", left);
    assert_eq!(card(&mut h, 0).left(), first.left() + px(40.));
    h.key("escape");
    h.release_at(left);
    assert_eq!(card(&mut h, 0), first);
    shown(&mut h, &[plan], plan);
    // The preview's new gutter must also accept the release.
    let left = point(first.left() + px(6.), first.center().y);
    drag_file(&mut h, "Equipment.md", left);
    h.capture("panes-file-drop.png");
    h.release_at(left);
    shown(&mut h, &["Equipment.md", plan], "Equipment.md");
    let right = card(&mut h, 1);
    let pos = right.origin + point(px(170.), px(332.));
    drag_file(&mut h, "December.md", pos);
    h.update(|app, _, cx| {
        let id = app.tabs.panes[1].active;
        assert!(app.tab_editor(id).read(cx).hovering_files());
        assert!(!app.editor.read(cx).hovering_files());
    });
    h.key("escape");
    h.release_at(pos);
    h.update(|app, _, cx| {
        assert!(
            !app.tab_editor(app.tabs.panes[1].active)
                .read(cx)
                .hovering_files()
        );
    });
    drag_file(&mut h, "December.md", pos);
    h.release_at(pos);
    shown(&mut h, &["Equipment.md", plan], plan);
    h.update(|app, _, cx| {
        let e = app.editor.read(cx);
        assert!(app.changed(cx));
        assert_eq!(
            e.input.text().len(),
            initial.len() + "[December](December.md)".len()
        );
        assert!(!app.tab_changed(app.tabs.panes[0].active, cx));
    });
    h.key("cmd-z");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), initial));
    let bar = title(&mut h, 0, 0);
    drag_file(&mut h, "Winter sky.md", bar);
    h.release_at(bar);
    shown(&mut h, &["Winter sky.md", plan], "Winter sky.md");
    let seam = right.origin + point(px(-86.), px(128.));
    drag_file(&mut h, "Atlas.md", seam);
    assert_eq!(card(&mut h, 1).left() - card(&mut h, 0).right(), px(8.));
    h.capture("panes-file-seam.png");
    h.release_at(seam);
    shown(&mut h, &["Winter sky.md", "Atlas.md", plan], "Atlas.md");
    order(
        &mut h,
        &["Equipment.md", "Winter sky.md", "Atlas.md", plan],
        "Atlas.md",
    );
    h.update(|app, _, cx| assert!(!app.any_dirty(cx)));
    println!(
        "Passed Files edge split, separator, cancellation, inactive toolbar and link drop, and Undo in the target pane."
    );
}

fn workspace_relaunch(output: Option<PathBuf>, root: &Path, plan: &str) {
    // The test stores view metadata outside the workspace, exactly as the
    // shipping host does. A fresh window has no access to the first editors.
    let prefs = tempfile::tempdir().unwrap();
    let store = explorer::Store::at(prefs.path());
    let launch = |width: f32| {
        let mut h = Check::new(output.clone(), width, 810.);
        h.update(|app, _, _| {
            app.explorer.store = store.clone();
            app.inspector.settings = store.inspector();
        });
        h.choose(root);
        h.draw();
        h
    };
    let mut h = launch(1540.);
    h.row(plan);
    for note in ["Atlas.md", "Equipment.md"] {
        let y = px(h.row_y(note));
        middle(&mut h, point(px(148.), y));
    }
    let right = card(&mut h, 0).top_right() + point(px(-5.), px(108.));
    let equip = title(&mut h, 0, 2);
    h.drag(equip, right);
    let y = px(h.row_y("Winter sky.md"));
    middle(&mut h, point(px(148.), y));
    h.key("ctrl-shift-tab");
    h.key("ctrl-tab");
    h.key("ctrl-tab");
    shown(&mut h, &[plan, "Winter sky.md"], plan);
    let equip = title(&mut h, 1, 0);
    h.click(equip.x.into(), equip.y.into());
    let divider = card(&mut h, 1).origin + point(px(-4.), px(240.));
    h.drag(divider, divider + point(px(64.), px(0.)));
    h.key("cmd-alt-i");
    h.key("ctrl-cmd-i");
    h.key("right");
    h.key("ctrl-shift-down");
    h.key("escape");
    let left = card(&mut h, 0);
    h.click(
        f32::from(left.left()) + 112.,
        303. + AppView::NOTE_HEADING_HEIGHT,
    );
    shown(&mut h, &[plan, "Equipment.md"], plan);
    let active = h.update(|app, _, cx| app.editor.read(cx).input.range());
    h.advance(500);
    drop(h);
    let mut restored = launch(1540.);
    shown(&mut restored, &[plan, "Equipment.md"], plan);
    order(
        &mut restored,
        &[plan, "Atlas.md", "Equipment.md", "Winter sky.md"],
        plan,
    );
    assert!((card(&mut restored, 0).size.width - left.size.width).abs() < px(1.));
    restored.update(|app, _, cx| {
        assert!(app.inspector.visible);
        assert_eq!(app.editor.read(cx).input.range(), active);
        assert!(!app.any_dirty(cx));
    });
    restored.capture("panes-restored.png");
    all_tabs(&mut restored, 1);
    restored.update(|app, _, _| {
        assert!(
            app.tabs
                .menu
                .as_ref()
                .unwrap()
                .item_bounds("New tab")
                .is_none()
        );
    });
    restored.key("escape");
    restored.key("cmd-t");
    shown(&mut restored, &[plan, "Untitled.md"], "Untitled.md");
    restored.key("cmd-w");
    shown(&mut restored, &[plan, "Equipment.md"], "Equipment.md");
    drop(restored);
    let mut small = launch(330.);
    small.update(|app, _, _| assert!(!app.tabs.combined() && !app.inspector.visible));
    small.key("ctrl-tab");
    small.update(|app, _, _| assert_eq!(app.file.name(), "Atlas.md"));
    small.capture("panes-compact.png");
    println!(
        "Passed fresh-window restoration of four tabs, two widths and selections, widget groups, New Tab shortcut, and narrow navigation."
    );
}

fn shared_views(output: Option<PathBuf>, root: &Path, plan: &str) {
    use obim_native_editor::{Edit, Selection};
    use std::fs;
    let folder = tempfile::tempdir().unwrap();
    let notes = folder.path().canonicalize().unwrap().join("Field notes");
    fs::create_dir(&notes).unwrap();
    for file in ["Atlas.md", "Equipment.md", "Winter sky.md", "December.md"] {
        fs::copy(root.join(file), notes.join(file)).unwrap();
    }
    let source = fs::read_to_string(root.join(plan)).unwrap()
        + "\n## Field log\n\n| Time | Target | Sky |\n| --- | --- | --- |\n| 21:45 | Orion | Clear |\n| 22:10 | Pleiades | Light haze |\n\n## Next visit\n\n- [ ] Repeat the sketch with a wider field\n- [ ] Compare the two eyepieces\n\n> Bring the printed chart to the north ridge.\n";
    fs::write(notes.join(plan), &source).unwrap();
    let store = explorer::Store::at(&folder.path().join("prefs"));
    let launch = || {
        let mut h = Check::new(output.clone(), 1420., 760.);
        h.update(|app, _, _| app.explorer.store = store.clone());
        h.choose(&notes);
        h.draw();
        h
    };
    let mut h = launch();
    h.row(plan);
    let modifiers = Modifiers {
        alt: true,
        ..Default::default()
    };
    let from = title(&mut h, 0, 0);
    let edge = card(&mut h, 0).top_right() + point(px(-5.), px(190.));
    h.event(PlatformInput::MouseDown(MouseDownEvent {
        modifiers,
        position: from,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
    h.event(PlatformInput::MouseMove(MouseMoveEvent {
        modifiers,
        position: edge,
        pressed_button: Some(MouseButton::Left),
    }));
    h.capture("view-copy-drag.png");
    h.event(PlatformInput::MouseUp(MouseUpEvent {
        modifiers,
        position: edge,
        button: MouseButton::Left,
        click_count: 1,
    }));
    shown(&mut h, &[plan, plan], plan);
    let left = card(&mut h, 0);
    let second = title(&mut h, 1, 0);
    h.drag(second, left.center());
    shown(&mut h, &[plan], plan);
    order(&mut h, &[plan, plan], plan);
    h.capture("view-siblings.png");
    h.key("cmd-w");
    order(&mut h, &[plan], plan);
    let edge = card(&mut h, 0).top_right() + point(px(-4.), px(190.));
    drag_file(&mut h, plan, edge);
    h.release_at(edge);
    shown(&mut h, &[plan, plan], plan);
    h.key("cmd-w");
    let y = h.row_y(plan);
    h.context_click(point(px(132.), px(y)), false);
    let at = h.menu_center("Open in new pane");
    h.click(at.x.into(), at.y.into());
    shown(&mut h, &[plan, plan], plan);
    h.key("cmd-w");
    all_tabs(&mut h, 0);
    let action = h.update(|app, _, _| app.tabs.menu_bounds("Open in new pane").center());
    h.click(action.x.into(), action.y.into());
    shown(&mut h, &[plan, plan], plan);
    let at = source.find("Light haze").unwrap();
    let edited = source.replacen("Light haze", "Clear", 1);
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let rev = e.input.session.snapshot().revision;
            e.apply_host_edit(rev, Edit::new(at..at + "Light haze".len(), "Clear"), cx)
                .unwrap();
        });
    });
    h.draw();
    let first = edited.find("moon sets").unwrap();
    let second = edited.find("25 mm").unwrap();
    h.update(|app, _, cx| {
        assert_eq!(app.workspace_notes().count(), 1);
        for (i, (start, n, line)) in [(first, 18, 0), (second, 14, 18)].into_iter().enumerate() {
            app.tab_editor(app.tabs.panes[i].active)
                .update(cx, |e, cx| {
                    assert_eq!(e.input.text(), edited);
                    let rev = e.input.session.snapshot().revision;
                    e.input
                        .session
                        .select(rev, Selection::range(start, start + n))
                        .unwrap();
                    e.restore_scroll_position(line, 0.);
                    cx.notify();
                });
        }
    });
    h.draw();
    h.capture("view-shared.png");
    h.advance(500);
    drop(h);
    assert_eq!(fs::read_to_string(notes.join(plan)).unwrap(), source);
    let mut r = launch();
    shown(&mut r, &[plan, plan], plan);
    r.update(|app, _, cx| {
        for (i, (start, n)) in [(first, 18), (second, 14)].into_iter().enumerate() {
            let id = app.tabs.panes[i].active;
            assert!(app.tab_changed(id, cx));
            let e = app.tab_editor(id).read(cx);
            assert_eq!(e.input.text(), edited);
            assert_eq!(e.input.range(), start..start + n);
            assert_eq!(e.scroll_position().0 > 0, i == 1);
        }
    });
    r.capture("draft-recovered.png");
    let b = card(&mut r, 0);
    r.click(
        f32::from(b.right()) - 30.,
        f32::from(b.top()) + LOCATION_HEIGHT + 16.,
    );
    r.update(|app, _, cx| {
        assert_eq!(app.editor.entity_id(), app.tabs.panes[0].active);
        assert!(!app.any_dirty(cx));
    });
    assert_eq!(fs::read_to_string(notes.join(plan)).unwrap(), edited);
    r.update(|app, _, cx| app.appearance(Some(true), cx));
    r.capture("view-shared-dark.png");
    // Make another local edit and let an unrelated writer update the file
    // while the window is closed. Both panes must keep the recovered text.
    r.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let rev = e.input.session.snapshot().revision;
            e.apply_host_edit(rev, Edit::new(at..at + 5, "Partly cloudy"), cx)
                .unwrap();
        });
    });
    r.advance(500);
    drop(r);
    let external = format!("{edited}\nUpdated on disk\n");
    fs::write(notes.join(plan), &external).unwrap();
    let mut conflict = launch();
    shown(&mut conflict, &[plan, plan], plan);
    conflict.update(|app, _, cx| {
        for p in &app.tabs.panes {
            assert_eq!(
                app.tab_file(p.active).recovery,
                Some(crate::standalone::disk::Recovery::Conflict)
            );
            assert!(
                app.tab_editor(p.active)
                    .read(cx)
                    .input
                    .text()
                    .contains("Partly cloudy")
            );
        }
    });
    conflict.capture("draft-conflict.png");
    assert_eq!(fs::read_to_string(notes.join(plan)).unwrap(), external);
    println!(
        "Passed Option-drag, merge, Files edge and both menus, two independent positions, draft relaunch, Save from the inactive pane and a later conflict."
    );
}

fn navigation(output: Option<PathBuf>, root: &Path, plan: &str) {
    let mut h = Check::new(output, 1420., 760.);
    h.choose(root);
    for name in ["Atlas.md", plan, "Equipment.md"] {
        h.row(name);
    }
    let go = |h: &mut Check, column: usize, forward: bool| {
        let pt = h.update(|app, _, _| {
            let b = app.tabs.panes[column].bounds.get();
            point(
                b.left() + px(if forward { 47. } else { 21. }),
                b.top() + px(20.),
            )
        });
        h.click(pt.x.into(), pt.y.into());
    };
    go(&mut h, 0, false);
    shown(&mut h, &[plan], plan);
    h.key("cmd-\\");
    h.row("Winter sky.md");
    h.row("December.md");
    go(&mut h, 1, false);
    shown(&mut h, &[plan, "Winter sky.md"], "Winter sky.md");
    h.capture("history-panes.png");
    go(&mut h, 0, true);
    shown(&mut h, &["Equipment.md", "Winter sky.md"], "Equipment.md");
    go(&mut h, 1, true);
    shown(&mut h, &["Equipment.md", "December.md"], "December.md");
    go(&mut h, 0, false);
    shown(&mut h, &[plan, "December.md"], plan);
    h.key("cmd-alt-left");
    shown(&mut h, &["Atlas.md", "December.md"], "Atlas.md");
    h.key("cmd-alt-right");
    shown(&mut h, &[plan, "December.md"], plan);
    h.key("ctrl-cmd-/");
    let selection = h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let text = e.input.text();
            let start = text.find("Before sunset").expect("sample heading");
            let selection =
                obim_native_editor::Selection::range(start, start + "Before sunset".len());
            let revision = e.input.session.snapshot().revision;
            e.input.session.select(revision, selection).unwrap();
            cx.notify();
            selection
        })
    });
    h.key("cmd-w");
    h.key("cmd-alt-shift-t");
    h.update(|app, _, cx| {
        assert_eq!(app.file.name(), plan);
        assert_eq!(app.editor.read(cx).mode(), EditorMode::Source);
        assert_eq!(app.editor.read(cx).input.session.selection(), selection);
        assert!(
            app.tabs
                .destination(app.editor.entity_id(), Direction::Back)
                .is_some()
        );
        assert!(
            app.tabs
                .destination(app.editor.entity_id(), Direction::Forward)
                .is_some()
        );
    });
    h.capture("workspace-reopened-note.png");
    println!(
        "Passed per-pane Back and Forward from inactive panes and restored source, selection and history after reopening a tab."
    );
}

fn external_changes(output: Option<PathBuf>) {
    use crate::standalone::disk::Recovery;
    use obim_native_editor::Edit;
    use std::fs;
    let folder = tempfile::tempdir().unwrap();
    let notes = folder.path().canonicalize().unwrap().join("Observatory");
    fs::create_dir(&notes).unwrap();
    let name = "Field notes.md";
    let path = notes.join(name);
    let source = "# Winter sky\n\nMeet at the trailhead at 20:30.\n\n## Equipment\n\n- 25 mm eyepiece\n- Red flashlight\n- Star chart\n\n## Observations\n\nLight haze above the north ridge.\n";
    let local = source
        .replace("trailhead at 20:30", "lookout at 21:00")
        .replace("Light haze", "Clear skies");
    let remote = source
        .replace("trailhead at 20:30", "parking lot at 20:15")
        .replace("Light haze", "Heavy clouds");
    let launch = |width: f32, height: f32, dark: bool| {
        fs::write(&path, source).unwrap();
        let mut h = Check::new(output.clone(), width, height);
        h.choose(&notes);
        h.update(|app, w, cx| {
            app.appearance(Some(dark), cx);
            app.request_note(Arc::from(Path::new(name)), true, w, cx);
        });
        h.draw();
        if width > 1000. {
            h.key("cmd-\\");
        }
        h.update(|app, _, cx| {
            app.editor.update(cx, |e, cx| {
                let rev = e.input.session.snapshot().revision;
                e.apply_host_edit(rev, Edit::new(0..source.len(), &local), cx)
                    .unwrap();
            })
        });
        h.draw();
        fs::write(&path, &remote).unwrap();
        h.key("cmd-r");
        h.update(|app, _, cx| {
            assert_eq!(app.file.recovery, Some(Recovery::Changed));
            for id in app.tabs.order() {
                assert_eq!(
                    app.tab_save_phase(id, cx),
                    Some(chrome::SavePhase::Conflict)
                );
            }
        });
        if width > 1000. && !dark {
            h.capture("external-change.png");
        }
        let b = card(&mut h, 0);
        h.click(
            f32::from(b.right()) - 113.,
            f32::from(b.top()) + LOCATION_HEIGHT + 16.,
        );
        h.update(|app, _, _| {
            assert_eq!(app.editor.entity_id(), app.tabs.panes[0].active);
            assert!(app.external.reviewing(), "Review at {b:?}");
        });
        h
    };
    for (width, height, dark, frame) in [
        (1420., 800., false, "external-review.png"),
        (1200., 740., true, "external-review-dark.png"),
        (430., 680., false, "external-review-compact.png"),
        (330., 220., true, "external-review-small.png"),
    ] {
        let mut h = launch(width, height, dark);
        if dark {
            h.key("right");
        }
        h.capture(frame);
        h.key("cmd-w");
        h.key("cmd-s");
        h.key("escape");
        h.update(|app, w, cx| {
            assert!(!app.external.reviewing());
            assert!(app.editor.read(cx).has_focus(w));
            assert_eq!(app.editor.read(cx).input.text(), local);
        });
        assert_eq!(fs::read_to_string(&path).unwrap(), remote);
        if width == 1420. {
            fs::remove_file(&path).unwrap();
            h.key("cmd-r");
            h.capture("external-missing.png");
            h.update(|app, _, _| assert_eq!(app.file.recovery, Some(Recovery::Unavailable)));
            fs::write(&path, source).unwrap();
            let b = card(&mut h, 0);
            h.click(
                f32::from(b.right()) - 110.,
                f32::from(b.top()) + LOCATION_HEIGHT + 16.,
            );
            h.update(|app, _, cx| {
                assert_eq!(app.file.recovery, None);
                assert!(app.any_dirty(cx));
                assert_eq!(app.editor.read(cx).input.text(), local);
            });
        }
    }
    println!(
        "Passed external review from inactive and compact panes, modal shortcuts, disappearance and Retry."
    );
}

fn duplicate_titles(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    let mut h = Check::new(output, 888., 690.);
    for folder in ["Archive", "Reading"] {
        let path = root.join("Guides").join(folder).join("2026");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join("Field guide.md"),
            format!("# Field guide\n\n{folder} edition"),
        )
        .unwrap();
    }
    h.choose(&root);
    for folder in ["Archive", "Reading"] {
        let path = root.join(format!("Guides/{folder}/2026/Field guide.md"));
        h.update(|app, w, cx| {
            let note = Document::load(&path, false).unwrap();
            if folder == "Archive" {
                app.present(note, None, true, w, cx);
            } else {
                app.add_tab(note, true, w, cx);
            }
        });
    }
    h.draw();
    h.capture("workspace-same-name.png");
    h.update(|app, w, cx| app.show_tabs_menu(None, w, cx));
    h.draw();
    h.capture("workspace-same-name-menu.png");
    let at = h.update(|app, _, _| {
        let header = app.tabs.menu_bounds("Open tabs");
        let reading = app
            .tabs
            .menu_bounds("Field guide, Guides/Reading/2026/Field guide.md");
        assert!(reading.top() >= header.bottom() && reading.size.height > px(40.));
        app.tabs
            .menu_bounds("Field guide, Guides/Archive/2026/Field guide.md")
            .center()
    });
    h.click(at.x.into(), at.y.into());
    h.update(|app, _, _| {
        assert_eq!(
            app.file.path.as_deref(),
            Some(root.join("Guides/Archive/2026/Field guide.md").as_path())
        )
    });
    h.key("cmd-w");
    order(&mut h, &["Field guide.md"], "Field guide.md");
    h.update(|app, w, cx| app.show_tabs_menu(None, w, cx));
    h.draw();
    h.update(|app, _, _| {
        app.tabs.menu_bounds("Field guide");
    });
    println!(
        "Passed duplicate tab context, menu selection and title reset after closing the other file."
    );
}

fn compact_file_menu(output: Option<PathBuf>, root: &Path) {
    let mut h = Check::new(output, 390., 340.);
    h.choose(root);
    h.update(|app, w, cx| {
        app.explorer.shown = false;
        app.appearance(Some(true), cx);
        app.request_note(Arc::from(Path::new("Atlas.md")), true, w, cx);
    });
    h.draw();
    h.draw();
    h.update(|app, _, _| assert_eq!(app.file.name(), "Atlas.md"));
    let at = bounds(&mut h, 0).center();
    h.context_click(at, false);
    tab_submenu(&mut h, "Copy");
    h.update(|app, _, _| {
        let path = app.tabs.menu_bounds("Relative path");
        assert!(path.left() >= px(8.) && path.right() <= px(382.));
        assert!(path.top() >= px(8.) && path.bottom() <= px(332.));
    });
    h.capture("workspace-tab-copy-compact-dark.png");
    h.key("left");
    h.key("end");
    h.draw();
    h.update(|app, _, _| {
        let trash = app.tabs.menu_bounds("Move to Trash…");
        assert!(trash.top() >= px(8.) && trash.bottom() <= px(332.));
    });
    h.capture("workspace-tab-menu-compact-dark.png");
    h.key("escape");
    h.update(|app, _, _| {
        assert!(!app.tabs.menu_open());
        assert_eq!(app.file.name(), "Atlas.md");
    });
}

fn breadcrumbs(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().canonicalize().unwrap().join("Observatory");
    let source = "# First light\n\nSet up the tripod before sunset.\n\n- [x] Fit the finder\n- [ ] Align the mount";
    std::fs::create_dir_all(root.join("Journal")).unwrap();
    std::fs::write(root.join("Journal/First light.md"), source).unwrap();
    std::fs::write(
        root.join("Star chart.svg"),
        include_bytes!("../../../tests/data/preview.svg"),
    )
    .unwrap();
    let mut h = Check::new(output, 1140., 720.);
    h.choose(root);
    h.row("Journal");
    h.row("Journal/First light.md");
    h.key("cmd-alt-e");
    let b = card(&mut h, 0);
    let x = f32::from(b.center().x);
    let y = f32::from(b.top()) + LOCATION_HEIGHT / 2.;
    h.click(x + 46., y);
    h.update(|app, w, cx| assert!(app.explorer.name_field().unwrap().read(cx).has_focus(w)));
    h.capture("workspace-rename.png");
    h.key("escape");
    h.click(x - 35., y);
    h.update(|app, w, _| {
        assert!(app.explorer.shown && app.explorer.focus.is_focused(w));
        assert_eq!(
            app.explorer.current.as_deref(),
            Some(Path::new("Journal/First light.md"))
        );
    });
    let b = card(&mut h, 0);
    h.click(f32::from(b.right()) - 21., y);
    let mark = h.update(|app, _, _| {
        assert!(app.tabs.menu_owner == Some(MenuTriggerOwner::File(app.editor.entity_id())));
        app.tabs.menu_bounds("Export as PDF…");
        app.tabs
            .menu
            .as_ref()
            .unwrap()
            .item_bounds("Add bookmark")
            .unwrap()
            .center()
    });
    h.capture("workspace-file-menu.png");
    h.click(mark.x.into(), mark.y.into());
    h.update(|app, w, cx| {
        assert!(app.tabs.menu.is_none());
        assert!(app.tabs.menu_owner.is_none());
        assert_eq!(app.editor.read(cx).input.text(), source);
        assert!(app.editor.read(cx).has_focus(w));
    });
    assert!(root.join(".obim/bookmarks.json").exists());

    h.row("Star chart.svg");
    h.draw();
    let image = h.update(|app, _, _| {
        let id = app.editor.entity_id();
        assert!(app.image_ready(id));
        id
    });
    let tab = bounds(&mut h, 0).center();
    h.context_click(tab, false);
    h.update(|app, _, _| {
        app.tabs.menu_bounds("Copy image");
        app.tabs.menu_bounds("Copy");
    });
    h.key("escape");
    h.key("cmd-t");
    h.draw();
    h.context_click(tab, false);
    h.update(|app, _, _| {
        assert!(!app.image_ready(image));
        let menu = app.tabs.menu.as_ref().unwrap();
        assert!(menu.item_bounds("Copy image").is_none());
        assert!(menu.item_bounds("Copy").is_some());
        assert!(menu.item_bounds("Export as PDF…").is_none());
    });
    h.key("escape");
    println!(
        "Passed pane title editing, parent reveal from hidden Files and bookmarking from the options menu."
    );
}
