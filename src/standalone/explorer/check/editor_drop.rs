//! Exercise the actual row drag threshold, GPUI event routing, and the host
//! save path. Keep both the workspace and Finder originals in a private fixture.
use super::{Check, view};
use crate::standalone::tabs::FileDrop;
use gpui::{
    EntityInputHandler, ExternalPaths, FileDropEvent, Pixels, PlatformInput, Point, point, px,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

// The saved Markdown fixtures show their filename and collapsed Properties.
const DETAILS_HEIGHT: f32 = crate::standalone::chrome::WORKSPACE_INSET
    + crate::standalone::AppView::NOTE_HEADING_HEIGHT
    + 32.;
const LOG: &str = "Journal/Winter sky.md";
const CHART: &str = "Images/Star trails.svg";
const NOTE: &str = "Reading/Alignment.md";
const GUIDE: &str = "Reading/Field guide.pdf.notes";

impl Check {
    fn text(&mut self) -> String {
        self.update(|app, _, cx| app.editor.read(cx).input.text())
    }

    fn drag_to_note(&mut self, path: &str, position: Point<Pixels>) {
        let start = point(px(148.), px(self.row_y(path)));
        let before = self.text();
        self.grab_at(start, position);
        assert_eq!(self.text(), before);
    }
}

pub(super) fn run(output: Option<PathBuf>) {
    viewer_file_drop(output.clone());
    compact_file_drop(output.clone());
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("Observatory");
    let original = "# Winter sky\n\nThe stars trace arcs around the celestial pole. A long exposure makes the rotation of Earth visible.\n\n## Tracking the stars\n\nCompare the trails at different distances from the pole.\n\n";
    for (name, data) in [
        (LOG, original),
        (CHART, include_str!("../../../../tests/data/preview.svg")),
        ("Journal/Images/Star trails.svg", "wrong file"),
        (NOTE, "# Polar alignment\n\nLevel the tripod first."),
        ("Reading/Field guide.pdf", "%PDF-1.6"),
        ("Reading/Field guide.pdf.notes/Optics.md", "Lens notes"),
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    let mut t = Check::new(output, 1180., 790.);
    t.choose(&root);
    for row in ["Images", "Reading", "Journal", LOG] {
        t.row(row);
    }
    assert_eq!(t.text(), original);
    let end = point(
        px(510.),
        px(323.
            + crate::standalone::tabs::HEIGHT
            + crate::standalone::tabs::LOCATION_HEIGHT
            + DETAILS_HEIGHT),
    );
    t.drag_to_note(NOTE, end);
    t.key("escape");
    t.release_at(end);
    assert_eq!(t.text(), original);
    t.drag_to_note("Images", end);
    t.update(|app, _, cx| assert!(!app.editor.read(cx).hovering_files()));
    t.release_at(end);
    assert_eq!(t.text(), original);
    t.drag_to_note(CHART, end);
    t.update(|app, _, cx| assert!(app.editor.read(cx).hovering_files()));
    t.capture("editor-drop.png");
    t.release_at(end);
    let chart = format!("{original}![Star trails](</Images/Star trails.svg>)");
    assert_eq!(t.text(), chart);
    t.update(|app, w, cx| {
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new(LOG)));
        assert!(app.editor.read(cx).has_focus(w));
        assert!(app.changed(cx));
        assert!(!app.explorer.is_mutating());
    });
    t.key("cmd-up");
    t.capture("editor-embed.png");
    assert_eq!(fs::read_to_string(root.join(LOG)).unwrap(), original);
    assert!(root.join(CHART).is_file());
    assert!(!root.join("Journal/attachments").exists());
    t.key("cmd-z");
    assert_eq!(t.text(), original);
    t.key("cmd-shift-z");
    assert_eq!(t.text(), chart);

    // Drag selected rows over a dirty document. A grouped PDF represents
    // the PDF file, not its companion directory. Both links share one Undo.
    t.update(|app, _, cx| {
        let tree = &mut app.explorer.tree;
        tree.select(Arc::from(Path::new("Reading")), false, false);
        tree.select(Arc::from(Path::new(NOTE)), false, true);
        tree.select(Arc::from(Path::new(GUIDE)), false, true);
        cx.notify();
    });
    t.draw();
    let top = point(
        px(351.),
        px(34.
            + crate::standalone::tabs::HEIGHT
            + crate::standalone::tabs::LOCATION_HEIGHT
            + DETAILS_HEIGHT),
    );
    t.drag_to_note(NOTE, top);
    t.update(|app, _, cx| {
        assert!(app.explorer.pane_drop.is_none());
        assert!(app.editor.read(cx).hovering_files());
    });
    t.release_at(top);
    // At the start of a rendered heading the hidden marker stays intact.
    let mut linked = chart.clone();
    linked.insert_str(
        2,
        "[Alignment](Reading/Alignment.md)\n[Field guide](<Reading/Field guide.pdf>)",
    );
    assert_eq!(t.text(), linked);
    t.key("cmd-z");
    assert_eq!(t.text(), chart);
    assert!(root.join(NOTE).is_file());
    assert!(root.join(GUIDE).is_dir());
    t.key("cmd-z");
    assert_eq!(t.text(), original);
    println!(
        "Passed Files to editor, drag cancellation, grouped PDFs, multi-row undo, image embeds and dirty draft preservation."
    );

    // Both shortcut sections drag one reference, regardless of the Files
    // selection. Landing on a folder must not relocate a shortcut's target.
    t.row(NOTE);
    let bookmarks = t.section_y(1);
    t.click(view::RAIL + 265., bookmarks);
    t.row(LOG);
    let bookmark = point(px(148.), px(bookmarks + 28.));
    t.grab_at(bookmark, end);
    t.release_at(end);
    let linked = format!("{original}[Alignment](Reading/Alignment.md)");
    assert_eq!(t.text(), linked);
    t.key("cmd-z");
    let folder = point(px(148.), px(t.row_y("Images")));
    t.grab_at(bookmark, folder);
    t.release_at(folder);
    assert!(root.join(NOTE).is_file());
    assert!(!root.join("Images/Alignment.md").exists());
    let recent = t.section_y(2);
    t.click(120., recent);
    let second = point(px(148.), px(t.section_y(2) + 52.));
    t.grab_at(second, end);
    t.release_at(end);
    assert_eq!(t.text(), linked);
    t.key("cmd-z");
    assert_eq!(t.text(), original);
    println!("Passed Bookmarks and Recent links and blocked shortcut moves.");

    // Enter over Files and release over the note. Only the final target
    // should own the drop. Nothing is copied until the user saves.
    let external = base.join("Observing plan.md");
    let plan = "Check the weather before setting out.";
    fs::write(&external, plan).unwrap();
    t.update(|_, w, _| assert!(w.last_input_was_keyboard()));
    t.event(PlatformInput::FileDrop(FileDropEvent::Entered {
        position: folder,
        paths: ExternalPaths([external.clone()].into_iter().collect()),
    }));
    for position in [folder, end] {
        t.event(PlatformInput::FileDrop(FileDropEvent::Pending { position }));
        t.update(|app, _, cx| assert_eq!(app.editor.read(cx).hovering_files(), position == end));
    }
    assert_eq!(t.text(), original);
    t.event(PlatformInput::FileDrop(FileDropEvent::Submit {
        position: end,
    }));
    let text = t.text();
    let destination = text
        .strip_prefix(&format!("{original}[Observing plan](./"))
        .unwrap_or_else(|| panic!("unexpected editor contents after Finder drop: {text:?}"))
        .strip_suffix(')')
        .unwrap();
    assert!(destination.starts_with("attachments/Observing-plan-") && destination.ends_with(".md"));
    let copy = root.join("Journal").join(destination);
    assert!(!root.join("Images/Observing plan.md").exists());
    assert!(!root.join("Journal/attachments").exists());
    assert_eq!(fs::read_to_string(root.join(LOG)).unwrap(), original);
    t.key("cmd-s");
    assert_eq!(fs::read_to_string(root.join(LOG)).unwrap(), text);
    assert_eq!(fs::read_to_string(&copy).unwrap(), plan);
    assert_eq!(fs::read_to_string(&external).unwrap(), plan);
    t.row(NOTE);
    t.row(LOG);
    assert_eq!(t.text(), text);
    // The lines above the link wrap differently with proportional text.
    // Use the visible label so this still tests a real click after reopening.
    let label = "Observing plan";
    let start = text.find(label).unwrap();
    let link = t.update(|app, w, cx| {
        app.editor.update(cx, |editor, cx| {
            let range = editor.input.to_utf16(start..start + label.len()).unwrap();
            editor
                .bounds_for_range(range, Default::default(), w, cx)
                .expect("visible attachment label")
                .center()
        })
    });
    t.capture("editor-drop-link.png");
    t.click(link.x.into(), link.y.into());
    assert_eq!(t.text(), plan);
    t.update(|app, _, _| assert_eq!(app.file.path.as_deref(), Some(copy.as_path())));
    println!(
        "Passed Finder across Files into the note, explicit Save and reopening the local attachment."
    );
}

#[test]
fn research_carried_draft_cannot_get_a_new_pdf_base_from_a_file_drop() {
    use crate::standalone::pdf::fixture;
    use gpui::ClipboardItem;
    use obim_native_editor::markdown::Kind;
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let first = base.join("Lab");
    let other = base.join("Field");
    for (root, title) in [(&first, "Lab"), (&other, "Field")] {
        fs::create_dir(root).unwrap();
        fs::write(root.join("Report.pdf"), fixture::document(title, 1, false)).unwrap();
    }
    fs::write(other.join("Other.md"), "A different study").unwrap();
    let mut h = Check::new(None, 1150., 790.);
    h.choose(&first);
    let source = "[[Report.pdf#page=1&selection=0,0,0,4|Original]]";
    h.update(|app, w, cx| {
        app.new_tab(w, cx);
        cx.write_to_clipboard(ClipboardItem::new_string(source.into()));
    });
    h.draw();
    h.key("cmd-v");
    assert_eq!(h.text(), source);
    h.choose(&other);
    h.key("escape");
    assert_eq!(h.text(), source);
    let at = point(px(628.), px(323.));
    h.drag_to_note("Other.md", at);
    h.update(|app, _, cx| assert!(!app.editor.read(cx).hovering_files()));
    h.release_at(at);
    h.draw();
    assert_eq!(h.text(), source);
    h.update(|app, _, cx| {
        app.editor.update(cx, |ed, cx| {
            let doc = ed.markdown_snapshot().unwrap();
            let id = doc
                .spans
                .iter()
                .position(|s| matches!(s.kind, Kind::Link { .. }))
                .unwrap();
            assert!(!ed.open_markdown_link(&doc, id, cx));
        });
        assert!(app.file.is_untitled_note());
    });
    assert!(!other.join("Untitled.md").exists());
    assert_eq!(
        fs::read_to_string(other.join("Other.md")).unwrap(),
        "A different study"
    );
}

#[test]
fn drop_routes_in_the_two_pane_host() {
    run(None);
}

fn viewer_file_drop(output: Option<PathBuf>) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::write(
        root.join("Chart.svg"),
        include_str!("../../../../tests/data/preview.svg"),
    )
    .unwrap();
    fs::write(root.join("Draft.md"), "Observations").unwrap();
    let mut t = Check::new(output, 1450., 730.);
    t.choose(&root);
    t.row("Chart.svg");
    t.key("cmd-\\");
    t.row("Draft.md");
    let (viewer, draft, destination) = t.update(|app, _, cx| {
        let left = &app.tabs.panes[0];
        assert!(app.tab_file(left.active).preview.is_some());
        app.editor.update(cx, |e, cx| {
            e.input.replace(None, "Evening ").unwrap();
            cx.notify();
        });
        (
            left.active,
            app.editor.entity_id(),
            left.body.get().center(),
        )
    });
    t.draw();
    assert_eq!(t.text(), "Evening Observations");
    t.drag_to_note("Draft.md", destination);
    t.update(|app, _, cx| {
        assert_eq!(app.explorer.pane_drop, Some(FileDrop::Open(viewer)));
        assert_eq!(app.editor.entity_id(), draft);
        assert!(!app.tab_editor(viewer).read(cx).hovering_files());
    });
    t.capture("panes-file-viewer.png");
    t.key("escape");
    t.release_at(destination);
    t.update(|app, _, _| {
        assert_eq!(app.editor.entity_id(), draft);
        assert_eq!(app.tabs.order().count(), 2);
        assert!(app.explorer.pane_drop.is_none());
    });
    t.drag_to_note("Draft.md", destination);
    t.release_at(destination);
    t.update(|app, _, cx| {
        let copy = app.editor.entity_id();
        assert_ne!(copy, draft);
        assert_eq!(app.tabs.panes[0].tabs, [viewer, copy]);
        assert_eq!(app.tabs.panes[1].tabs, [draft]);
        assert_eq!(app.tab_file(draft).id, app.file.id);
        assert!(app.changed(cx) && app.tab_changed(draft, cx));
        assert!(!app.tab_changed(viewer, cx));
    });
    assert_eq!(t.text(), "Evening Observations");
    assert_eq!(
        fs::read_to_string(root.join("Draft.md")).unwrap(),
        "Observations"
    );
}

fn compact_file_drop(output: Option<PathBuf>) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::write(root.join("Notes.md"), "Notes").unwrap();
    fs::write(root.join("Atlas.md"), "Atlas").unwrap();
    // Files leaves a 330 px page. The centre of a compact pane should
    // accept links while its edges can still open another independent pane.
    let mut t = Check::new(output, 670., 540.);
    t.choose(&root);
    t.row("Notes.md");
    let body = t.update(|app, _, _| app.tabs.panes[0].body.get());
    let edge = point(body.left() + px(98.), body.center().y);
    t.drag_to_note("Atlas.md", edge);
    t.update(|app, _, cx| {
        assert_eq!(app.explorer.pane_drop, Some(FileDrop::Split(0)));
        assert!(!app.editor.read(cx).hovering_files());
    });
    t.capture("panes-file-compact.png");
    t.release_at(edge);
    let (middle, edge) = t.update(|app, _, _| {
        assert_eq!(app.tabs.panes.len(), 2);
        assert!(app.tabs.can_split());
        let left = app.tabs.panes[0].body.get();
        let right = app.tabs.panes[1].body.get();
        (
            right.center(),
            point(left.left() + px(20.), left.center().y),
        )
    });
    t.drag_to_note("Atlas.md", middle);
    t.update(|app, _, cx| {
        assert!(app.explorer.pane_drop.is_none());
        assert!(
            app.tab_editor(app.tabs.panes[1].active)
                .read(cx)
                .hovering_files()
        );
    });
    t.key("escape");
    t.release_at(middle);
    t.drag_to_note("Atlas.md", edge);
    t.update(|app, _, _| assert_eq!(app.explorer.pane_drop, Some(FileDrop::Split(0))));
    t.release_at(edge);
    t.capture("panes-file-three.png");
    for count in 3..5 {
        let edge = t.update(|app, _, _| {
            assert_eq!(app.tabs.panes.len(), count);
            assert!(app.tabs.can_split());
            let left = app.tabs.panes[0].body.get();
            point(left.left() + px(12.), left.center().y)
        });
        t.drag_to_note("Atlas.md", edge);
        t.update(|app, _, _| {
            assert_eq!(app.explorer.pane_drop, Some(FileDrop::Split(0)));
            assert!(!app.tabs.combined());
            for pane in &app.tabs.panes {
                assert!(pane.scroll.bounds().size.width >= px(38.));
            }
        });
        t.release_at(edge);
    }
    let destination = t.update(|app, _, _| {
        assert_eq!(app.tabs.panes.len(), 5);
        assert!(!app.tabs.can_split());
        assert!(!app.tabs.combined());
        let right = app.tabs.panes[4].body.get();
        // Even a drop near the outer edge belongs to the note when no
        // further pane will fit.
        point(right.right() - px(12.), right.center().y)
    });
    t.capture("panes-file-five.png");
    t.drag_to_note("Atlas.md", destination);
    t.update(|app, _, cx| {
        assert!(app.explorer.pane_drop.is_none());
        assert!(
            app.tab_editor(app.tabs.panes[4].active)
                .read(cx)
                .hovering_files()
        );
    });
    t.release_at(destination);
    assert_eq!(t.text(), "Notes[Atlas](Atlas.md)");
    t.key("cmd-z");
    assert_eq!(t.text(), "Notes");
}

#[test]
fn pdf_json_plain_text_and_read_only_notes_open_the_dropped_file_as_another_tab() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::write(root.join("Notes.md"), "Observations").unwrap();
    fs::write(root.join("Data.json"), "[1,2]").unwrap();
    fs::write(root.join("Log.txt"), "A record").unwrap();
    fs::write(root.join("Read only.md"), "Protected").unwrap();
    fs::write(
        root.join("Guide.pdf"),
        crate::standalone::pdf::fixture::document("Guide", 2, false),
    )
    .unwrap();
    let mut t = Check::new(None, 1180., 760.);
    t.choose(&root);
    for file in ["Guide.pdf", "Data.json", "Log.txt", "Read only.md"] {
        t.row(file);
        if file == "Read only.md" {
            t.key("ctrl-cmd-r");
        }
        let (original, at) = t.update(|app, _, _| {
            assert_eq!(app.file.name(), file);
            (
                app.editor.entity_id(),
                app.tabs.panes[0].body.get().center(),
            )
        });
        let before = t.text();
        t.drag_to_note("Notes.md", at);
        t.update(|app, _, _| assert_eq!(app.explorer.pane_drop, Some(FileDrop::Open(original))));
        t.release_at(at);
        assert_eq!(t.text(), "Observations");
        t.update(|app, _, _| assert_eq!(app.tabs.panes[0].tabs.len(), 2));
        t.key("cmd-w");
        t.update(|app, _, _| assert_eq!(app.editor.entity_id(), original));
        assert_eq!(t.text(), before);
    }
}

#[test]
fn a_compact_sidebar_blocks_the_editor_drop_caret() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let path = base.join("Source.md");
    fs::write(&path, "Source").unwrap();
    let mut t = Check::new(None, 430., 590.);
    t.choose(&base);
    let position = point(px(319.), px(179.));
    t.event(PlatformInput::FileDrop(FileDropEvent::Entered {
        position,
        paths: ExternalPaths([path].into_iter().collect()),
    }));
    t.update(|app, w, cx| {
        assert!(app.explorer.visible(w));
        assert!(!app.editor.read(cx).hovering_files());
    });
    t.event(PlatformInput::FileDrop(FileDropEvent::Exited));
}

#[test]
fn dropped_names_round_trip_through_markdown_and_folder_lookup() {
    use obim_native_editor::{
        markdown::{Kind, Markdown},
        surface::FolderMatch,
    };

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let log = "Journal/Notes.md";
    fs::create_dir(root.join("Journal")).unwrap();
    fs::write(root.join(log), "Notes\n\n").unwrap();
    let names = [
        "Notes [1] & more.md",
        "Case #2?.md",
        "www.example.md",
        "100%25.pdf",
        "Archive (2).zip",
        "星 chart.svg",
    ];
    for name in names {
        fs::write(root.join(name), "fixture").unwrap();
    }
    let mut t = Check::new(None, 1180., 790.);
    t.choose(&root);
    t.row("Journal");
    t.row(log);
    let folder = t.update(|app, _, _| app.explorer.folder.clone().unwrap());
    let index = folder.resource_index(|| false).unwrap();
    let end = point(px(510.), px(179. + DETAILS_HEIGHT));
    for name in names {
        t.drag_to_note(name, end);
        t.release_at(end);
        let doc =
            t.update(|app, _, cx| Markdown::parse(&app.editor.read(cx).input.session.snapshot()));
        let (target, image) = doc
            .spans
            .iter()
            .find_map(|s| match &s.kind {
                Kind::Link {
                    destination, image, ..
                } => Some((destination, *image)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing link for {name}: {}", doc.source));
        assert_eq!(image, name.ends_with(".svg"));
        assert_eq!(
            index.lookup(Path::new(log), target, false, image),
            FolderMatch::Found(name),
            "{name}: {target}"
        );
        t.key("cmd-z");
    }
}

#[test]
fn moving_the_source_repairs_a_link_in_an_unsaved_note() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir(root.join("Books")).unwrap();
    fs::write(root.join("Log.md"), "Notes\n\n").unwrap();
    fs::write(root.join("Guide.md"), "Reference").unwrap();
    let mut t = Check::new(None, 1180., 790.);
    t.choose(&root);
    t.row("Log.md");
    let end = point(px(510.), px(179. + DETAILS_HEIGHT));
    t.drag_to_note("Guide.md", end);
    t.release_at(end);
    assert_eq!(t.text(), "Notes\n\n[Guide](Guide.md)");
    let folder = t.row_y("Books");
    t.grab("Guide.md", folder);
    t.release(folder);
    let repaired = "Notes\n\n[Guide](Books/Guide.md)";
    assert_eq!(t.text(), repaired);
    assert_eq!(
        fs::read_to_string(root.join("Log.md")).unwrap(),
        "Notes\n\n"
    );
    assert!(root.join("Books/Guide.md").is_file());
    t.key("escape");
    t.key("cmd-s");
    assert_eq!(fs::read_to_string(root.join("Log.md")).unwrap(), repaired);
    t.key("cmd-up");
    t.key("f6");
    t.key("enter");
    assert_eq!(t.text(), "Reference");
}

#[test]
fn dragged_rows_cannot_outlive_the_file_folder_or_note() {
    use crate::standalone::Next;

    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let first = base.join("First");
    let second = base.join("Second");
    for folder in [&first, &second] {
        fs::create_dir(folder).unwrap();
        fs::write(folder.join("Source.md"), "Source").unwrap();
        fs::write(folder.join("Target.md"), "Target").unwrap();
    }
    let mut t = Check::new(None, 1180., 790.);
    t.choose(&first);
    t.row("Target.md");
    let end = point(px(510.), px(225. + DETAILS_HEIGHT));
    t.drag_to_note("Source.md", end);
    fs::rename(first.join("Source.md"), base.join("Moved.md")).unwrap();
    fs::write(first.join("Source.md"), "Replacement").unwrap();
    t.release_at(end);
    assert_eq!(t.text(), "Target");
    t.drag_to_note("Source.md", end);
    t.choose(&second);
    t.release_at(end);
    assert_eq!(t.text(), "Target");
    t.row("Target.md");
    t.drag_to_note("Source.md", end);
    t.update(|app, w, cx| app.transition(Next::Blank, w, cx));
    t.draw();
    t.release_at(end);
    assert_eq!(t.text(), "");
    t.drag_to_note("Source.md", end);
    t.release_at(end);
    assert_eq!(t.text(), "[Source](Source.md)");
    t.key("cmd-z");
    assert_eq!(t.text(), "");
    assert!(!second.join("attachments").exists());
}

#[test]
fn the_note_inspector_cannot_receive_workspace_or_finder_drops() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("Source.md");
    fs::write(&path, "Source").unwrap();
    fs::write(root.join("Draft.md"), "# Draft\n").unwrap();
    for width in [1180., 740.] {
        let mut t = Check::new(None, width, 590.);
        t.choose(&root);
        t.row("Draft.md");
        t.key("cmd-alt-i");
        t.update(|app, w, _| {
            assert!(app.inspector.visible);
            assert_eq!(app.inspector_overlays_note(w), width < 800.);
        });
        let position = point(px(width - 127.), px(179.));
        t.drag_to_note("Source.md", position);
        t.update(|app, _, cx| assert!(!app.editor.read(cx).hovering_files(), "workspace {width}"));
        t.release_at(position);
        assert_eq!(t.text(), "# Draft\n");
        t.event(PlatformInput::FileDrop(FileDropEvent::Entered {
            position,
            paths: ExternalPaths([path.clone()].into_iter().collect()),
        }));
        t.event(PlatformInput::FileDrop(FileDropEvent::Pending { position }));
        t.update(|app, _, cx| assert!(!app.editor.read(cx).hovering_files(), "Finder {width}"));
        t.event(PlatformInput::FileDrop(FileDropEvent::Submit { position }));
        assert_eq!(t.text(), "# Draft\n");
        assert!(!root.join("attachments").exists());
    }
}
