//! Exercise the actual serial reader, Metal raster uploads and input routing
//! using disposable files and the existing virtual workspace test harness.
use super::super::{
    fixture, geometry,
    layout::{Spread, Zoom},
};
use super::{input::Action, *};
use crate::standalone::explorer::check::Check;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

mod markup;
mod research;

const PDF: &str = "Night sky.pdf";
const GROUP: &str = "Night sky.pdf.notes";
const NOTE: &str = "Night sky.pdf.notes/Observations.md";

pub(super) const LOCKED_PDF: &str = "Orbit.pdf";
pub(super) const FIXTURE_PASSWORD: &str = "Atlas sample";

pub(super) fn install_locked(root: &Path, heading: &str) -> Source {
    let path = root.join(LOCKED_PDF);
    let mut doc = lopdf::Document::load_mem(&fixture::document(heading, 4, false)).unwrap();
    fixture::protect(&mut doc, FIXTURE_PASSWORD);
    let mut bytes = vec![];
    doc.save_to(&mut bytes).unwrap();
    fs::write(&path, bytes).unwrap();
    Source::probe(path.clone(), fs::File::open(path).unwrap()).unwrap()
}

fn protected(output: Option<PathBuf>, root: &Path) {
    fs::create_dir_all(root).unwrap();
    let source = install_locked(root, "A clear night");
    let bytes = source.read().unwrap();
    let mut h = Check::new(output, 940., 680.);
    h.choose(root);
    h.row(LOCKED_PDF);
    settle(&mut h);
    h.update(|_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(FIXTURE_PASSWORD.into()));
    });
    h.key("cmd-v");
    h.capture("pdf-password.png");
    h.key("enter");
    settle(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.password.is_none());
        assert!(reader.source.access.is_some());
        assert!(!reader.info.as_ref().unwrap().editable);
    });
    assert_eq!(source.read().unwrap(), bytes);
}

#[track_caller]
pub(super) fn settle(h: &mut Check) {
    // The test executor's virtual clock cannot advance the native worker.
    // Measuring 70 distinct pages is a sequence of jobs. Keep the same
    // stall limit per job, with a hard bound even for a changing workspace.
    let start = Instant::now();
    let mut progress = start;
    let mut high_water = 0;
    loop {
        h.advance(5);
        let (ready, pages) = h.update(|app, _, _| {
            let ready = app.pdf.rendering.is_none()
                && app.pdf.writing.is_none()
                && app.pdf.readers.values().all(|reader| {
                    reader.loading.is_none()
                        && (!reader.mounted || !reader.panel.busy())
                        && reader.selecting.is_none()
                        && reader
                            .picker
                            .as_ref()
                            .is_none_or(|p| p.preparing.is_none() && p.copying.is_none())
                        && reader.passage.locating.is_none()
                        && (!reader.mounted
                            || reader.passage.request.is_none()
                            || reader.error.is_some())
                        && reader.search.as_ref().is_none_or(|f| f.scanning.is_none())
                });
            let pages = app
                .pdf
                .readers
                .values()
                .filter(|reader| reader.mounted)
                .map(|reader| reader.panel.notes.quotes.len())
                .sum::<usize>();
            (ready, pages)
        });
        if ready {
            if pages >= 64 && high_water > 0 && high_water < pages {
                println!(
                    "Measured citations on {pages} pages in {:?}",
                    start.elapsed()
                );
            }
            return;
        }
        if pages > high_water {
            high_water = pages;
            progress = Instant::now();
        }
        assert!(
            progress.elapsed() < Duration::from_secs(8)
                && start.elapsed() < Duration::from_secs(60),
            "PDF worker timed out after {:?}, {pages} citation pages measured, no progress for {:?}",
            start.elapsed(),
            progress.elapsed()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn action(h: &mut Check, action: Action) {
    h.update(|app, w, cx| app.pdf_action(app.editor.entity_id(), action, w, cx));
    settle(h);
}

fn page(h: &mut Check, number: usize) {
    settle(h);
    h.update(|app, _, cx| {
        let file = app.file.pdf.as_ref().expect("PDF tab");
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert_eq!(reader.error, None);
        assert!(reader.layout.is_some());
        assert_eq!(file.position.page + 1, number);
        let dims = reader.bounds.get().size;
        let viewport = reader.layout.as_ref().unwrap().viewport();
        assert!(
            (f32::from(dims.width) - viewport.width).abs() < 2.,
            "{dims:?} vs {viewport:?}"
        );
        assert!(
            (f32::from(dims.height) - viewport.height).abs() < 2.,
            "{dims:?} vs {viewport:?}"
        );
        assert!(app.pdf.page(file.source.stamp, number - 1, 1024).is_some());
        assert!(!app.dirty && app.editor.read(cx).input.session.is_read_only());
    });
}

fn point_on_page(h: &mut Check, idx: usize, x: f32, y: f32) -> Point<Pixels> {
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let r = reader.layout.as_ref().unwrap().rect(idx);
        reader.bounds.get().origin + point(px(r.x + x * r.w), px(r.y + y * r.h))
    })
}

/// Click at actual window coordinates. `Check::click` takes base units and
/// scales them by workspace zoom, while PDF geometry is already in window px.
fn click_at(h: &mut Check, at: Point<Pixels>) {
    h.event(PlatformInput::MouseDown(MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
    h.event(PlatformInput::MouseUp(MouseUpEvent {
        position: at,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    }));
}

fn wait_ready(h: &mut Check) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        settle(h);
        let ready = h.update(|app, _, _| {
            let Some(reader) = app.pdf.readers.get(&app.editor.entity_id()) else {
                return false;
            };
            let Some(layout) = &reader.layout else {
                return false;
            };
            let dims = reader.bounds.get().size;
            reader.mounted
                && reader.error.is_none()
                && reader.info.is_some()
                && !app.pdf.pages.is_empty()
                && (f32::from(dims.width) - layout.viewport().width).abs() < 2.
                && (f32::from(dims.height) - layout.viewport().height).abs() < 2.
        });
        if ready {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "PDF geometry did not settle at workspace zoom"
        );
        std::thread::sleep(Duration::from_millis(2));
        h.draw();
    }
}

/// Verify the measured PDF surface matches the actual scaled workspace
/// chrome and the rendered pane width. The PDF toolbar stays at its fixed
/// 42px height. The frame, footer, tab strip and note header scale with zoom.
fn assert_geometry(h: &mut Check, factor: f32) {
    wait_ready(h);
    h.update(|app, w, _| {
        assert!((app.zoom - factor).abs() < 0.001);
        assert!((obim_native_editor::zoom::factor() - factor).abs() < 0.001);
        let id = app.editor.entity_id();
        let reader = &app.pdf.readers[&id];
        let layout = reader.layout.as_ref().expect("PDF layout");
        let chrome = if app.chrome.focused() {
            0.
        } else {
            (26. + 8.) * factor
        } + if app.chrome.single() {
            0.
        } else {
            40. * factor
        } + if app.chrome.focused() {
            0.
        } else {
            40. * factor
        };
        let expected_height = f32::from(w.viewport_size().height) - chrome - TOOLBAR;
        assert!(
            (layout.viewport().height - expected_height).abs() < 1.5,
            "zoom {factor}: PDF viewport height {} != expected {expected_height}",
            layout.viewport().height
        );
        let bounds = reader.bounds.get().size;
        assert!(
            (f32::from(bounds.width) - layout.viewport().width).abs() < 2.
                && (f32::from(bounds.height) - layout.viewport().height).abs() < 2.,
            "zoom {factor}: measured PDF bounds {bounds:?} != viewport {:?}",
            layout.viewport()
        );
        let rendered = if app.tabs.combined() {
            0
        } else {
            app.tabs.position(id).expect("PDF pane").0
        };
        let pane = f32::from(app.tabs.panes[rendered].bounds.get().size.width);
        assert!(pane > 0.);
        assert!(
            (layout.viewport().width - pane).abs() < 1.5,
            "zoom {factor}: PDF viewport width {} != pane width {pane}",
            layout.viewport().width
        );
    });
}

fn workspace_zoom_regression(output: Option<PathBuf>, root: &Path) {
    let mut h = Check::new(output, 800., 640.);
    h.choose(root);
    h.row(GROUP);
    wait_ready(&mut h);
    let pdf = h.update(|app, _, _| app.editor.entity_id());
    h.update(|app, w, cx| {
        app.open_another_tab(PathBuf::from(NOTE).into(), true, None, w, cx);
    });
    h.draw();
    h.update(|app, w, cx| {
        let note = app.editor.entity_id();
        assert_ne!(note, pdf);
        app.place_tab(note, tabs::Placement::Split(1), w, cx);
        app.select_tab(pdf, true, w, cx);
    });
    assert_geometry(&mut h, 1.0);
    h.update(|app, _, _| {
        let layout = app.pdf.readers[&app.editor.entity_id()]
            .layout
            .as_ref()
            .unwrap();
        assert!(
            layout.viewport().width < 520.,
            "test requires a narrow pane"
        );
        assert_eq!(app.tabs.panes.len(), 2);
        assert_eq!(app.tab_file(app.tabs.panes[0].active).name(), PDF);
        assert_eq!(
            app.tab_file(app.tabs.panes[1].active).name(),
            "Observations.md"
        );
        assert_eq!(app.file.name(), PDF);
    });

    h.update(|app, w, cx| app.change_zoom(1.5, w, cx));
    assert_geometry(&mut h, 1.5);
    h.update(|app, _, _| {
        assert_eq!(app.file.pdf.as_ref().unwrap().position.zoom, Zoom::Width);
    });

    // PDF content zoom remains independent of workspace zoom in both
    // directions, including through the focused-PDF shortcut path.
    action(&mut h, Action::Fit(Zoom::Scale(1.)));
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert_eq!(reader.layout.as_ref().unwrap().scale(), 1.);
        assert_eq!(app.zoom, 1.5);
    });
    h.key("cmd-=");
    wait_ready(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(matches!(
            app.file.pdf.as_ref().unwrap().position.zoom,
            Zoom::Scale(scale) if (scale - 1.15).abs() < 0.01
        ));
        assert_eq!(reader.layout.as_ref().unwrap().scale(), 1.15);
        assert_eq!(app.zoom, 1.5);
    });
    h.key("cmd-0");
    wait_ready(&mut h);
    h.update(|app, _, _| {
        assert_eq!(app.file.pdf.as_ref().unwrap().position.zoom, Zoom::Width);
        assert_eq!(app.zoom, 1.5);
    });

    // Pointer hit testing, link activation, wheel scrolling and text
    // selection all stay aligned with the scaled PDF surface.
    let before = h.update(|app, _, _| {
        app.pdf.readers[&app.editor.entity_id()]
            .layout
            .as_ref()
            .unwrap()
            .y()
    });
    let at = point_on_page(&mut h, 0, 0.47, 0.41);
    h.event(PlatformInput::Scroll(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(-53.))),
        ..Default::default()
    }));
    h.draw();
    h.update(|app, _, _| {
        let layout = app.pdf.readers[&app.editor.entity_id()]
            .layout
            .as_ref()
            .unwrap();
        assert!(
            (layout.y() - before - 53.).abs() < 0.1,
            "{before} -> {}",
            layout.y()
        );
    });
    action(&mut h, Action::GoTo(0));
    let link = point_on_page(&mut h, 0, 0.19, 0.242);
    click_at(&mut h, link);
    settle(&mut h);
    h.update(|app, _, _| {
        assert_eq!(app.file.pdf.as_ref().unwrap().position.page, 1);
    });
    action(&mut h, Action::GoTo(0));
    let a = point_on_page(&mut h, 0, 0.095, 0.15);
    let b = point_on_page(&mut h, 0, 0.409, 0.15);
    h.drag(a, b);
    settle(&mut h);
    h.update(|app, _, _| {
        let selection = &app.pdf.readers[&app.editor.entity_id()].selection;
        assert!(selection.text.contains("clear"), "{:?}", selection.text);
    });
    h.key("escape");
    settle(&mut h);

    // Narrow panes overlay the outline instead of taking more page width.
    action(&mut h, Action::Outline);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let width = reader.layout.as_ref().unwrap().viewport().width;
        assert!(reader.outline && width < 520.);
        assert_eq!(reader.outline_width(width), 0.);
        assert!(!reader.panel.open);
    });
    action(&mut h, Action::Outline);
    h.update(|app, _, _| {
        assert!(!app.pdf.readers[&app.editor.entity_id()].outline);
    });

    // Focus mode hides the footer and note header; single-pane focus also
    // hides the tab strip, so only the fixed PDF toolbar remains.
    h.update(|app, w, cx| app.toggle_focus(w, cx));
    assert_geometry(&mut h, 1.5);
    h.update(|app, _, _| {
        assert!(app.chrome.focused() && !app.chrome.single());
    });
    h.update(|app, w, cx| {
        app.set_focus_layout(crate::standalone::chrome::Layout::ActivePane, w, cx);
    });
    assert_geometry(&mut h, 1.5);
    h.update(|app, _, _| {
        assert!(app.chrome.focused() && app.chrome.single());
    });
    println!(
        "Passed workspace zoom at 150% beside a note, narrow pane controls, pointer/scroll geometry, independent PDF zoom and focus-mode chrome heights."
    );
}

fn zoom_shortcut_preserves_field(
    h: &mut Check,
    label: &str,
    field: impl Fn(&Reader) -> Option<&Entity<PlainTextEditor>>,
    draft: &str,
) {
    let workspace = h.update(|app, _, _| app.zoom);
    let before = h.update(|app, _, _| app.file.pdf.as_ref().unwrap().position.zoom);
    h.key("cmd-=");
    h.update(|app, w, cx| {
        assert_eq!(app.zoom, workspace, "{label}: workspace zoom changed");
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let zoom = app.file.pdf.as_ref().unwrap().position.zoom;
        assert!(matches!(zoom, Zoom::Scale(_)), "{label}: {zoom:?}");
        assert_ne!(zoom, before, "{label}: PDF zoom did not change");
        let field = field(reader).unwrap_or_else(|| panic!("{label}: field disappeared"));
        assert!(field.read(cx).has_focus(w), "{label}: focus left the field");
        assert_eq!(field.read(cx).input.text(), draft, "{label}: draft changed");
    });
    h.key("cmd-0");
    h.update(|app, w, cx| {
        assert_eq!(app.zoom, workspace, "{label}: workspace zoom changed");
        assert_eq!(
            app.file.pdf.as_ref().unwrap().position.zoom,
            Zoom::Width,
            "{label}: reset zoom"
        );
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let field = field(reader).unwrap_or_else(|| panic!("{label}: field disappeared"));
        assert!(field.read(cx).has_focus(w), "{label}: reset left the field");
        assert_eq!(
            field.read(cx).input.text(),
            draft,
            "{label}: reset changed draft"
        );
    });
}

fn plain_key_types_in_field(
    h: &mut Check,
    label: &str,
    key: &'static str,
    field: impl Fn(&Reader) -> Option<&Entity<PlainTextEditor>>,
    expected: &str,
) {
    let zoom = h.update(|app, _, _| app.file.pdf.as_ref().unwrap().position.zoom);
    h.key(key);
    h.update(|app, w, cx| {
        assert_eq!(
            app.file.pdf.as_ref().unwrap().position.zoom,
            zoom,
            "{label}: unmodified {key} zoomed the PDF"
        );
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let field = field(reader).unwrap_or_else(|| panic!("{label}: field disappeared"));
        assert!(field.read(cx).has_focus(w), "{label}: focus left the field");
        assert_eq!(
            field.read(cx).input.text(),
            expected,
            "{label}: draft after typing {key}"
        );
    });
}

fn pdf_field_zoom_regression(output: Option<PathBuf>, root: &Path) {
    let mut h = Check::new(output, 1000., 760.);
    h.choose(root);
    h.row(GROUP);
    wait_ready(&mut h);

    // Page field: workspace zoom reflows the PDF surface but keeps the
    // open field, its draft and PDF content zoom intact.
    action(&mut h, Action::EnterPage);
    h.update(|app, w, cx| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let field = reader.page_field.as_ref().expect("page field");
        assert!(field.read(cx).has_focus(w));
        field.update(cx, |field, cx| {
            field.input.replace(None, "4").unwrap();
            cx.notify();
        });
    });
    let pdf_zoom = h.update(|app, _, _| app.file.pdf.as_ref().unwrap().position.zoom);
    h.update(|app, w, cx| app.change_zoom(1.5, w, cx));
    assert_geometry(&mut h, 1.5);
    h.update(|app, w, cx| {
        assert_eq!(app.file.pdf.as_ref().unwrap().position.zoom, pdf_zoom);
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let field = reader.page_field.as_ref().expect("page field");
        assert!(
            field.read(cx).has_focus(w),
            "workspace zoom blurred page field"
        );
        assert_eq!(field.read(cx).input.text(), "4");
    });
    zoom_shortcut_preserves_field(&mut h, "page", |r| r.page_field.as_ref(), "4");
    plain_key_types_in_field(&mut h, "page", "=", |r| r.page_field.as_ref(), "4=");
    h.update(|app, _, cx| {
        let field = app.pdf.readers[&app.editor.entity_id()]
            .page_field
            .as_ref()
            .unwrap()
            .clone();
        let len = field.read(cx).input.text().encode_utf16().count();
        field.update(cx, |field, cx| {
            field.input.replace(Some(0..len), "4").unwrap();
            cx.notify();
        });
    });
    h.key("enter");
    wait_ready(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert_eq!(app.file.pdf.as_ref().unwrap().position.page, 3);
        assert!(reader.page_field.is_none());
        assert_eq!(app.zoom, 1.5);
    });

    // Search field: zoom keys adjust the PDF, while unmodified keys edit the
    // query. Dismissing Find restores document keyboard focus.
    h.key("cmd-f");
    h.update(|app, _, cx| {
        app.pdf.readers[&app.editor.entity_id()]
            .search
            .as_ref()
            .unwrap()
            .field
            .update(cx, |field, cx| {
                field.input.replace(None, "bright").unwrap();
                cx.notify();
            });
    });
    h.advance(140);
    settle(&mut h);
    zoom_shortcut_preserves_field(
        &mut h,
        "search",
        |r| r.search.as_ref().map(|find| &find.field),
        "bright",
    );
    plain_key_types_in_field(
        &mut h,
        "search",
        "-",
        |r| r.search.as_ref().map(|find| &find.field),
        "bright-",
    );
    h.key("escape");
    settle(&mut h);
    h.update(|app, w, cx| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.search.is_none());
        assert!(app.editor.read(cx).has_focus(w));
    });

    // Comment field: selection remains in place and the draft survives both
    // PDF zoom and the workspace zoom factor already applied above.
    h.key("home");
    wait_ready(&mut h);
    let a = point_on_page(&mut h, 0, 0.095, 0.15);
    let b = point_on_page(&mut h, 0, 0.409, 0.15);
    h.drag(a, b);
    settle(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let picker = reader.picker.as_ref().expect("PDF picker");
        assert!(picker.mapping.is_some() && picker.hit().is_none());
    });
    let origin = h.update(|app, _, _| {
        app.pdf.readers[&app.editor.entity_id()]
            .picker
            .as_ref()
            .unwrap()
            .bounds
            .get()
            .origin
    });
    let comment = origin + point(px(289.), px(20.));
    click_at(&mut h, comment);
    settle(&mut h);
    h.update(|app, w, cx| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let field = reader.comment().expect("comment field");
        assert!(field.read(cx).has_focus(w));
        field.update(cx, |field, cx| {
            field.input.replace(None, "Draft comment").unwrap();
            cx.notify();
        });
    });
    zoom_shortcut_preserves_field(&mut h, "comment", |r| r.comment(), "Draft comment");
    plain_key_types_in_field(&mut h, "comment", "=", |r| r.comment(), "Draft comment=");
    h.key("escape");
    settle(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.comment().is_none());
        assert_eq!(app.zoom, 1.5);
        assert_eq!(app.file.pdf.as_ref().unwrap().position.zoom, Zoom::Width);
    });
    h.key("escape");
    settle(&mut h);
    println!(
        "Passed PDF page, Find and comment field focus/draft preservation across PDF zoom shortcuts and workspace zoom."
    );
}

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("Field notes");
    if let Some(repo) = std::env::var_os("OBIM_PDF_REFERENCE_ROOT") {
        obim_examples(
            output.clone(),
            Path::new(&repo),
            &root.with_file_name("Research"),
        );
    }
    fs::create_dir_all(root.join(GROUP)).unwrap();
    let bytes = fixture::document("A clear night", 6, false);
    fs::write(root.join(PDF), &bytes).unwrap();
    fs::write(
        root.join("Atlas.pdf"),
        fixture::document("Bright stars", 4, true),
    )
    .unwrap();
    fs::write(
        root.join(NOTE),
        "# Observations\n\nStart with [the summer triangle](../Night%20sky.pdf#page=2).\n",
    )
    .unwrap();
    fs::write(
        root.join("Equipment.md"),
        "# Equipment\n\n- 25 mm eyepiece\n- Red torch\n",
    )
    .unwrap();
    protected(output.clone(), &root.with_file_name("Protected"));
    research::run(output.clone(), &root.with_file_name("Evidence"));
    markup::run(output.clone(), &root.with_file_name("References"));
    markup::imported(output.clone(), &root.with_file_name("Imported"));
    markup::backlinks(output.clone(), &root.with_file_name("Backlinks"));
    markup::offscreen_citations(output.clone(), &root.with_file_name("Offscreen"));
    markup::combined_citations(output.clone(), &root.with_file_name("Combined"));
    companion(output.clone(), &root);
    long_book(output.clone(), &root);
    compact(output.clone(), &root);
    workspace_zoom_regression(output.clone(), &root);
    pdf_field_zoom_regression(output.clone(), &root);
    let mut h = Check::new(output.clone(), 1220., 806.);
    h.choose(&root);
    h.row(GROUP);
    page(&mut h, 1);
    h.capture("pdf-reader.png");
    commands(&mut h);
    shortcuts(&mut h);
    h.click(420., 101.);
    h.update(|app, w, cx| {
        let field = app.pdf.readers[&app.editor.entity_id()]
            .page_field
            .as_ref()
            .unwrap();
        assert!(field.read(cx).has_focus(w));
        field.update(cx, |field, cx| {
            field.input.replace(None, "4").unwrap();
            cx.notify();
        });
    });
    h.key("enter");
    page(&mut h, 4);
    h.key("home");
    page(&mut h, 1);
    let pt = point_on_page(&mut h, 0, 0.19, 0.242);
    h.click(pt.x.into(), pt.y.into());
    page(&mut h, 2);
    h.key("pagedown");
    page(&mut h, 3);
    h.key("home");
    page(&mut h, 1);
    h.click(1189., 101.);
    let fit = h.update(|app, _, _| app.tabs.menu_bounds("Fit page").center());
    h.capture("pdf-view-settings.png");
    h.click(fit.x.into(), fit.y.into());
    page(&mut h, 1);
    h.update(|app, _, _| assert_eq!(app.file.pdf.as_ref().unwrap().position.zoom, Zoom::Page));
    h.click(360., 101.);
    page(&mut h, 1);
    h.capture("pdf-outline.png");
    action(&mut h, Action::Outline);
    action(&mut h, Action::Spread(Spread::Odd));
    page(&mut h, 1);
    h.capture("pdf-spreads.png");
    action(&mut h, Action::Spread(Spread::Single));
    h.key("cmd-f");
    h.capture("pdf-find-empty.png");
    h.update(|app, _, cx| {
        let search = app.pdf.readers[&app.editor.entity_id()]
            .search
            .as_ref()
            .expect("PDF Find");
        search.field.update(cx, |field, cx| {
            field.input.replace(None, "bright stars").unwrap();
            cx.notify();
        });
    });
    h.advance(140);
    settle(&mut h);
    h.update(|app, _, _| {
        let find = app.pdf.readers[&app.editor.entity_id()]
            .search
            .as_ref()
            .unwrap();
        assert_eq!(find.matches.len(), 6);
        assert_eq!(find.active, Some(0));
    });
    h.key("enter");
    page(&mut h, 2);
    h.capture("pdf-find.png");
    h.update(|app, _, cx| {
        let find = app.pdf.readers[&app.editor.entity_id()]
            .search
            .as_ref()
            .unwrap();
        find.field.update(cx, |field, cx| {
            field
                .input
                .replace(Some(0..12), "  bríght   stars ")
                .unwrap();
            cx.notify();
        });
    });
    h.advance(140);
    settle(&mut h);
    page(&mut h, 2);
    h.update(|app, _, _| {
        let find = app.pdf.readers[&app.editor.entity_id()]
            .search
            .as_ref()
            .unwrap();
        assert_eq!(find.active, Some(1));
        assert_eq!(find.matches.len(), 6);
    });
    h.key("shift-enter");
    page(&mut h, 1);
    h.key("escape");
    let a = point_on_page(&mut h, 0, 0.095, 0.15);
    let b = point_on_page(&mut h, 0, 0.409, 0.15);
    h.drag(a, b);
    settle(&mut h);
    h.update(|app, _, _| {
        let selection = &app.pdf.readers[&app.editor.entity_id()].selection;
        assert!(selection.text.contains("clear"), "{:?}", selection.text);
    });
    h.capture("pdf-selection.png");
    h.key("cmd-c");
    h.update(|_, _, cx| {
        assert!(
            cx.read_from_clipboard()
                .unwrap()
                .text()
                .unwrap()
                .contains("clear")
        )
    });
    h.context_click(a, false);
    let copy = h.update(|app, _, _| app.tabs.menu_bounds("Copy page reference").center());
    h.capture("pdf-page-menu.png");
    h.click(copy.x.into(), copy.y.into());
    h.update(|_, _, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "[[Night sky.pdf#page=1|Night sky, p. 1]]"
        )
    });
    h.key("escape");
    h.click(1199., 60.);
    h.update(|app, _, _| {
        app.tabs.menu_bounds("Add note");
        app.tabs.menu_bounds("Add bookmark");
    });
    h.key("escape");
    h.key("cmd-s");
    assert_eq!(fs::read(root.join(PDF)).unwrap(), bytes);
    h.update(|app, w, cx| app.open_in_new_pane(app.editor.entity_id(), w, cx));
    settle(&mut h);
    h.key("pagedown");
    page(&mut h, 2);
    h.update(|app, _, _| {
        assert_eq!(app.tabs.panes.len(), 2);
        let left = app.tabs.panes[0].active;
        assert_eq!(app.tab_file(left).pdf.as_ref().unwrap().position.page, 0);
    });
    h.capture("pdf-split.png");
    h.update(|app, w, cx| {
        fs::write(root.join(PDF), b"invalid replacement").unwrap();
        app.check_pdfs(|_| true, w, cx);
    });
    settle(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.error.is_some() && reader.layout.is_some());
    });
    h.capture("pdf-reload-error.png");
    h.update(|app, w, cx| {
        fs::write(root.join(PDF), fixture::document("New edition", 3, false)).unwrap();
        app.check_pdfs(|_| true, w, cx);
        app.appearance(Some(true), cx);
    });
    page(&mut h, 2);
    h.update(|app, _, _| {
        assert!(
            app.pdf
                .readers
                .values()
                .all(|r| r.info.as_ref().unwrap().pages.len() == 3)
        );
    });
    h.capture("pdf-refresh-dark.png");
    drop(h);
    sidebar_relaunch(output);
    println!(
        "Passed PDF rendering, keys, outline, spreads, Find, selection, passage links, highlights, comments, citations, splits and external replacement."
    );
}

fn shortcuts(h: &mut Check) {
    use crate::standalone::{explorer::Store, menus::bindings::SHORTCUTS};
    let rebind = |h: &mut Check, name: &str, value: Option<&'static str>| {
        let shortcut = SHORTCUTS.iter().find(|item| item.id == name).unwrap();
        h.update(|app, _, cx| {
            app.chrome
                .bindings
                .replace(
                    shortcut,
                    value.map(|key| {
                        vec![Keystroke::parse(key).unwrap().unparse(OperatingSystem::Mac)]
                    }),
                    &Store::default(),
                    cx,
                )
                .unwrap_or_else(|error| panic!("{name} {value:?}: {error}"))
        });
        h.draw();
    };
    let zoom = |h: &mut Check| h.update(|app, _, _| app.file.pdf.as_ref().unwrap().position.zoom);
    let scale = |h: &mut Check| {
        h.update(|app, _, _| {
            app.pdf.readers[&app.editor.entity_id()]
                .layout
                .as_ref()
                .unwrap()
                .scale()
        })
    };
    let fit = scale(h);
    h.key("=");
    page(h, 1);
    assert!(scale(h) > fit);
    h.key("-");
    h.key("0");
    page(h, 1);
    assert_eq!(zoom(h), Zoom::Width);
    // Workspace shortcuts win over the reader’s unmodified zoom keys.
    rebind(h, "focus-mode", Some("cmd-="));
    h.key("cmd-=");
    h.update(|app, _, _| assert!(app.chrome.focused()));
    assert_eq!(zoom(h), Zoom::Width);
    h.key("cmd-=");
    h.update(|app, _, _| assert!(!app.chrome.focused()));
    rebind(h, "focus-mode", None);
    rebind(h, "find-note", Some("cmd-alt-j"));
    h.key("cmd-f");
    h.update(|app, _, _| assert!(app.pdf.readers[&app.editor.entity_id()].search.is_none()));
    h.key("cmd-alt-j");
    h.key("0");
    h.update(|app, w, cx| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let field = &reader.search.as_ref().unwrap().field;
        assert!(field.read(cx).has_focus(w));
        assert_eq!(field.read(cx).input.text(), "0");
    });
    h.key("cmd-alt-j");
    h.update(|app, w, cx| {
        assert!(app.pdf.readers[&app.editor.entity_id()].search.is_none());
        assert!(app.editor.read(cx).has_focus(w));
    });
    rebind(h, "find-note", None);
    page(h, 1);
    println!("Passed PDF plain zoom keys, remapped workspace precedence and Find toggle.");
}

fn commands(h: &mut Check) {
    use crate::standalone::chrome::check::filter;
    h.update(|_, w, cx| w.dispatch_action(Box::new(crate::standalone::menus::SearchShortcuts), cx));
    h.draw();
    filter(h, "pdf");
    h.capture("pdf-shortcuts.png");
    h.key("escape");
    h.key("cmd-shift-p");
    filter(h, "pdf");
    h.capture("pdf-commands.png");
    h.key("escape");
    let run = |h: &mut Check, command: &str| {
        h.key("cmd-shift-p");
        filter(h, command);
        h.key("enter");
        h.update(|app, _, _| assert!(!app.chrome.sheet_open(), "{command}"));
    };
    h.key("cmd-shift-p");
    filter(h, "copy selected text");
    h.key("enter");
    h.update(|app, _, _| assert!(app.chrome.sheet_open(), "empty selection"));
    h.key("escape");
    run(h, "go to page");
    h.update(|app, w, cx| {
        let field = app.pdf.readers[&app.editor.entity_id()]
            .page_field
            .as_ref()
            .unwrap();
        assert!(field.read(cx).has_focus(w));
        field.update(cx, |field, cx| {
            field.input.replace(None, "3").unwrap();
            cx.notify();
        });
    });
    h.key("enter");
    page(h, 3);
    run(h, "copy page reference");
    h.update(|_, _, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "[[Night sky.pdf#page=3|Night sky, p. 3]]"
        )
    });
    run(h, "actual size");
    page(h, 3);
    h.update(|app, _, _| {
        assert_eq!(
            app.file.pdf.as_ref().unwrap().position.zoom,
            Zoom::Scale(1.)
        )
    });
    run(h, "fit width");
    run(h, "first page");
    page(h, 1);
    run(h, "find in pdf");
    h.update(|app, w, cx| {
        assert!(
            app.pdf.readers[&app.editor.entity_id()]
                .search
                .as_ref()
                .unwrap()
                .field
                .read(cx)
                .has_focus(w)
        )
    });
    h.key("escape");
    page(h, 1);
    println!("Passed PDF commands, help, page jump, copy reference, zoom and Find focus.");
}

fn companion(output: Option<PathBuf>, root: &Path) {
    let mut h = Check::new(output, 1220., 806.);
    h.choose(root);
    let y = h.row_y(GROUP);
    h.click(304., y);
    h.row(NOTE);
    let (owner, pt) = h.update(|app, w, cx| {
        let id = app.editor.entity_id();
        assert_eq!(app.file.name(), "Observations.md");
        assert_eq!(app.pdf_parent_label(id).as_deref(), Some(PDF));
        let pt = app.tabs.panes[0]
            .scroll
            .bounds_for_item(0)
            .unwrap()
            .center();
        app.editor.update(cx, |ed, cx| {
            ed.input.replace(None, "Draft  ").unwrap();
            cx.notify();
            ed.focus(w, cx);
        });
        (id, pt)
    });
    h.hover(pt.x.into(), pt.y.into());
    h.advance(36);
    h.update(|app, _, _| assert!(app.pdf.parents.shown.is_none()));
    h.advance(24);
    settle(&mut h);
    h.update(|app, w, cx| {
        assert_eq!(app.pdf.parents.shown, Some(owner));
        assert!(app.editor.read(cx).has_focus(w) && app.dirty);
        let source = app.pdf.parents.source().unwrap();
        assert!(app.pdf.page(source.stamp, 0, 320).is_some());
        assert_eq!(app.tabs.order().count(), 1);
    });
    h.capture("pdf-companion.png");
    h.hover(pt.x.into(), 59.);
    h.advance(80);
    h.update(|app, _, _| assert_eq!(app.pdf.parents.shown, Some(owner)));
    h.hover(820., 516.);
    h.advance(80);
    h.update(|app, _, _| assert!(app.pdf.parents.shown.is_none()));
    h.key("f7");
    h.key("down");
    settle(&mut h);
    h.update(|app, _, _| assert_eq!(app.pdf.parents.shown, Some(owner)));
    h.capture("pdf-parent-keys.png");
    h.key("escape");
    h.update(|app, _, _| assert!(app.pdf.parents.shown.is_none()));
    h.key("down");
    h.key("enter");
    page(&mut h, 1);
    h.update(|app, w, cx| {
        assert_eq!(app.tabs.order().count(), 2);
        assert!(
            app.tab_editor(owner)
                .read(cx)
                .input
                .text()
                .starts_with("Draft")
        );
        app.place_tab(app.editor.entity_id(), tabs::Placement::Split(1), w, cx);
    });
    settle(&mut h);
    h.key("pagedown");
    page(&mut h, 2);
    h.hover(pt.x.into(), pt.y.into());
    h.advance(85);
    settle(&mut h);
    h.update(|app, _, _| assert_eq!(app.pdf.parents.shown, Some(owner)));
    h.click(pt.x.into(), 60.);
    page(&mut h, 2);
    h.update(|app, _, _| assert_eq!(app.tabs.order().count(), 2));
    h.capture("pdf-with-note.png");
    assert!(
        fs::read_to_string(root.join(NOTE))
            .unwrap()
            .starts_with('#')
    );
    println!(
        "Passed parent hover delay, focus preservation, keyboard dismissal, new tab and cross-pane reuse."
    );
}

fn long_book(output: Option<PathBuf>, root: &Path) {
    // Use a separate directory to keep the smaller capture fixtures stable.
    let library = root.with_file_name("Library");
    fs::create_dir(&library).unwrap();
    let path = library.join(PDF);
    fs::write(&path, fixture::document("Deep sky", 144, true)).unwrap();
    fs::write(library.join("Notes.md"), "Another tab").unwrap();
    let mut h = Check::new(output, 832., 634.);
    h.choose(&library);
    let opened = Instant::now();
    h.row(PDF);
    page(&mut h, 1);
    println!(
        "144-page virtual open through first settled page {:?}",
        opened.elapsed()
    );
    let id = h.update(|app, _, _| {
        assert!(app.pdf.pages.len() <= 3);
        app.editor.entity_id()
    });
    research::measure(&mut h);
    let point_at = |h: &mut Check| point_on_page(h, 0, 0.47, 0.41);
    let at = point_at(&mut h);
    h.event(PlatformInput::Pinch(PinchEvent {
        position: at,
        delta: 0.35,
        ..Default::default()
    }));
    page(&mut h, 1);
    assert!((f32::from(point_at(&mut h).y - at.y)).abs() < 1.);
    assert!((f32::from(point_at(&mut h).x - at.x)).abs() < 1.);
    let wheel = |dy, control| {
        PlatformInput::Scroll(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: Modifiers {
                control,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    h.event(wheel(44., true));
    page(&mut h, 1);
    assert!(f32::from(point_at(&mut h).y - at.y).abs() < 1.);
    let expected = h.update(|app, _, _| {
        let reader = &app.pdf.readers[&id];
        let layout = reader.layout.as_ref().unwrap();
        assert!(matches!(layout.position().zoom, Zoom::Scale(_)));
        let key = reader.key(layout, 0);
        assert!(key.width > layout.rect(0).w as u32);
        assert!(app.pdf.pages.contains_key(&key));
        layout.y()
    });
    h.event(wheel(-53., false));
    page(&mut h, 1);
    h.update(|app, _, _| {
        let layout = app.pdf.readers[&id].layout.as_ref().unwrap();
        assert!((layout.y() - expected - 53.).abs() < 0.1);
    });
    h.capture("pdf-zoom.png");
    // Match Obim's replacement contract even while scrolled horizontally
    // and vertically at a custom zoom. No automatic recentering.
    let before = h.update(|app, _, _| app.file.pdf.as_ref().unwrap().position);
    // Republish a PDF while a page-specific command is selected. Enter
    // must not take its reference from the replacement or touch the clipboard.
    h.key("cmd-shift-p");
    crate::standalone::chrome::check::filter(&mut h, "copy page reference");
    h.update(|_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string("Notes".into())));
    let next = library.join("New edition.pdf");
    fs::write(&next, fixture::document("Deep sky observed", 144, true)).unwrap();
    fs::rename(&next, &path).unwrap();
    h.update(|app, w, cx| app.check_documents(false, |p| p == path, w, cx));
    page(&mut h, 1);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&id];
        let layout = reader.layout.as_ref().unwrap();
        assert_eq!(layout.position(), before);
        assert!((layout.y() - expected - 53.).abs() < 0.1);
        assert_eq!(Stamp::current(&path), Some(reader.source.stamp));
    });
    h.key("enter");
    h.update(|app, _, cx| {
        assert!(!app.chrome.sheet_open());
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "Notes");
    });
    h.key("cmd-1");
    page(&mut h, 1);
    h.update(|app, _, _| {
        assert_eq!(
            app.file.pdf.as_ref().unwrap().position.zoom,
            Zoom::Scale(1.)
        )
    });
    h.key("cmd-0");
    page(&mut h, 1);
    h.update(|app, _, _| assert_eq!(app.file.pdf.as_ref().unwrap().position.zoom, Zoom::Width));
    h.key("end");
    page(&mut h, 144);
    h.update(|app, _, _| {
        assert!(app.pdf.pages.len() < 12);
        assert!(app.pdf.pages.keys().all(|k| k.index < 4 || k.index >= 139));
    });
    for index in 0..44 {
        h.update(|app, _, cx| app.pdf_jump(id, 3 * index + 1, cx));
        page(&mut h, 3 * index + 2);
        h.update(|app, _, _| {
            assert!(app.pdf.pages.len() <= 32);
            assert!(app.pdf.pages.values().map(|p| p.bytes).sum::<usize>() <= CACHE_BYTES);
        });
    }
    for _ in 0..8 {
        h.key("home");
        h.key("end");
    }
    h.key("home");
    page(&mut h, 1);
    // Keep an active selection in flight while the copy shortcut arrives.
    h.key("cmd-a");
    h.key("cmd-c");
    settle(&mut h);
    h.update(|_, _, cx| {
        assert!(
            cx.read_from_clipboard()
                .unwrap()
                .text()
                .unwrap()
                .contains("Deep sky")
        );
    });
    h.key("escape");
    h.key("cmd-f");
    h.update(|app, _, cx| {
        app.pdf.readers[&id]
            .search
            .as_ref()
            .unwrap()
            .field
            .update(cx, |field, cx| {
                field.input.replace(None, "bright stars").unwrap();
                cx.notify();
            });
    });
    h.update(|app, w, cx| app.open_another_tab(Path::new("Notes.md").into(), true, None, w, cx));
    h.draw();
    h.update(|app, w, cx| {
        assert_eq!(app.file.name(), "Notes.md");
        let reader = &app.pdf.readers[&id];
        assert!(!reader.mounted && reader.search.as_ref().unwrap().paused);
        assert!(app.pdf.retained.is_empty());
        app.select_tab(id, true, w, cx);
    });
    page(&mut h, 1);
    h.update(|app, _, _| {
        let find = app.pdf.readers[&id].search.as_ref().unwrap();
        assert_eq!(find.matches.len(), 144);
        assert_eq!(find.active, Some(0));
    });
    h.key("cmd-g");
    page(&mut h, 2);
    h.capture("pdf-rotated.png");
    let new_path = library.join("Replacement.pdf");
    fs::write(&new_path, fixture::document("Early summer", 9, false)).unwrap();
    fs::rename(new_path, &path).unwrap();
    h.update(|app, w, cx| app.check_documents(false, |p| p == path, w, cx));
    page(&mut h, 2);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&id];
        let find = reader.search.as_ref().unwrap();
        assert_eq!(find.matches.len(), 9);
        assert_eq!(find.active, Some(1));
        assert!(app.pdf.pages.keys().all(|k| k.stamp == reader.source.stamp));
    });
    h.key("cmd-w");
    settle(&mut h);
    h.update(|app, _, _| {
        assert!(app.pdf.readers.is_empty() && app.pdf.pages.is_empty());
        assert_eq!(app.file.name(), "Notes.md");
    });
    println!(
        "Passed 144-page reader, Retina zoom anchoring, bounded cache, rapid jumps, parked search, atomic replacement and teardown."
    );
}

/// A real notify subscription, still in a virtual GPUI window. Neither the
/// two-second file poll nor the fallback scan can fire during these checks.
pub(in crate::standalone) fn watch() {
    fn wait(h: &mut Check, event: &str, count: usize, failed: bool) {
        let start = Instant::now();
        for _ in 0..65 {
            std::thread::sleep(Duration::from_millis(20));
            h.advance(20);
            if h.update(|app, _, _| {
                let reader = &app.pdf.readers[&app.editor.entity_id()];
                reader.loading.is_none()
                    && reader.error.is_some() == failed
                    && reader
                        .info
                        .as_ref()
                        .is_some_and(|info| info.pages.len() == count)
                    && app.pdf.page(reader.source.stamp, 1, 960).is_some()
            }) {
                println!("OS event → GPUI refresh: {event} ({:?})", start.elapsed());
                return;
            }
        }
        panic!("no notification for {event}");
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join(PDF);
    fs::write(&path, fixture::document("Original", 3, false)).unwrap();
    let mut h = Check::watching(&root);
    h.row(PDF);
    page(&mut h, 1);
    let from = point_on_page(&mut h, 0, 0.095, 0.15);
    let to = point_on_page(&mut h, 0, 0.325, 0.15);
    h.drag(from, to);
    settle(&mut h);
    action(&mut h, Action::Markup(Tool::Color(2)));
    let (version, reference) = h.update(|app, _, _| {
        let r = &app.pdf.readers[&app.editor.entity_id()];
        (
            r.source.clone(),
            r.picker
                .as_ref()
                .unwrap()
                .hit()
                .unwrap()
                .id
                .reference()
                .unwrap(),
        )
    });
    h.key("escape");
    action(&mut h, Action::Highlights);
    let note = root.join("Citation.md");
    for (count, body) in [
        (
            1,
            format!("Look [[{PDF}#page=1&annotation={reference}|here]]."),
        ),
        (0, "A note without a reference".into()),
    ] {
        fs::write(&note, body).unwrap();
        let start = Instant::now();
        let mut observed = false;
        for _ in 0..65 {
            std::thread::sleep(Duration::from_millis(20));
            h.advance(20);
            observed = h.update(|app, _, _| {
                let r = &app.pdf.readers[&app.editor.entity_id()];
                assert_eq!(r.source, version);
                assert!(r.error.is_none());
                let p = &r.panel;
                !p.busy()
                    && p.notes.references.len() == count
                    && p.rows.as_ref().is_some_and(|rows| rows.len() == 1)
            });
            if observed {
                break;
            }
        }
        assert!(observed, "citation watcher did not reach {count}");
        println!(
            "OS event → GPUI refresh: {count} citations, saved highlight retained ({:?})",
            start.elapsed()
        );
    }
    action(&mut h, Action::Highlights);
    h.key("pagedown");
    page(&mut h, 2);
    let incoming = root.join("Replacement.pdf");
    fs::write(&incoming, fixture::document("Revision", 6, true)).unwrap();
    fs::rename(&incoming, &path).unwrap();
    wait(&mut h, "atomic PDF replacement", 6, false);
    fs::rename(&path, &incoming).unwrap();
    wait(&mut h, "missing PDF keeps last page", 6, true);
    fs::write(&path, fixture::document("Recovered", 4, false)).unwrap();
    wait(&mut h, "PDF restored at the same path", 4, false);
    page(&mut h, 2);
    println!("Passed watched PDF replacement, disappearance and recovery.");
}

fn compact(output: Option<PathBuf>, root: &Path) {
    let mut h = Check::new(output, 764., 622.);
    h.choose(root);
    h.row(GROUP);
    page(&mut h, 1);
    h.update(|app, w, cx| app.open_in_new_pane(app.editor.entity_id(), w, cx));
    page(&mut h, 1);
    h.update(|app, _, _| {
        let layout = app.pdf.readers[&app.editor.entity_id()]
            .layout
            .as_ref()
            .unwrap();
        assert!(
            layout.viewport().width < 248.,
            "test requires a narrow pane"
        );
    });
    h.key("pagedown");
    page(&mut h, 2);
    h.key("cmd-f");
    h.capture("pdf-compact.png");
    h.key("escape");
    action(&mut h, Action::Outline);
    page(&mut h, 2);
    h.capture("pdf-compact-outline.png");
    h.key("escape");
    h.key("cmd-w");
    page(&mut h, 1);
}

fn sidebar_relaunch(output: Option<PathBuf>) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("Field notes");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join(PDF), fixture::document("A clear night", 6, false)).unwrap();
    let store = crate::standalone::explorer::Store::at(&base.join("preferences"));
    let launch = |width| {
        let mut h = Check::new(output.clone(), width, 780.);
        h.update(|app, _, _| app.explorer.store = store.clone());
        h.choose(&root);
        h
    };
    let mut h = launch(1600.);
    h.row(PDF);
    wait_ready(&mut h);
    action(&mut h, Action::Outline);
    h.update(|app, w, cx| app.open_in_new_pane(app.editor.entity_id(), w, cx));
    wait_ready(&mut h);
    h.update(|app, w, cx| {
        let id = app.editor.entity_id();
        let mut old = app.file.pdf.as_ref().unwrap().position;
        app.pdf_action(id, Action::Highlights, w, cx);
        old.jump(1);
        app.set_pdf_position(id, old, cx);
    });
    h.advance(500);
    drop(h);

    let mut h = launch(1600.);
    wait_ready(&mut h);
    h.update(|app, _, _| {
        let left = app.tabs.panes[0].active;
        let right = app.tabs.panes[1].active;
        assert!(app.pdf.readers[&left].outline && !app.pdf.readers[&left].outline_overlay);
        let panel = &app.pdf.readers[&right].panel;
        assert!(panel.open && panel.top_height == 0.);
        assert_eq!(app.tab_file(right).pdf.as_ref().unwrap().position.page, 1);
    });
    h.capture("pdf-sidebars-restored.png");
    drop(h);

    let mut h = launch(1450.);
    wait_ready(&mut h);
    h.update(|app, w, cx| app.select_tab(app.tabs.panes[0].active, true, w, cx));
    h.draw();
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.outline && !reader.outline_overlay);
        assert!(reader.layout.as_ref().unwrap().viewport().width < 520.);
    });
    action(&mut h, Action::OutlinePage(1));
    h.update(|app, _, _| {
        assert_eq!(
            app.file.pdf.as_ref().unwrap().position.sidebar,
            Some(SidePanel::Outline)
        )
    });
    h.advance(500);
    drop(h);

    let mut h = launch(764.);
    wait_ready(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.outline && reader.outline_overlay);
    });
    h.capture("pdf-sidebar-compact-restored.png");
    action(&mut h, Action::OutlinePage(1));
    h.advance(500);
    drop(h);
    let mut h = launch(764.);
    wait_ready(&mut h);
    h.update(|app, _, _| assert_eq!(app.file.pdf.as_ref().unwrap().position.sidebar, None));
    action(&mut h, Action::Outline);
    h.advance(500);
    drop(h);

    // Remove the outline from the replacement's catalog without shifting xref offsets.
    let mut bytes = fs::read(root.join(PDF)).unwrap();
    let outline = b"/Outlines 5 0 R";
    let start = bytes
        .windows(outline.len())
        .position(|w| w == outline)
        .unwrap();
    bytes[start..start + outline.len()].fill(b' ');
    let replacement = root.join("Replacement.pdf");
    fs::write(&replacement, bytes).unwrap();
    fs::rename(replacement, root.join(PDF)).unwrap();
    let mut h = launch(1600.);
    wait_ready(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.info.as_ref().unwrap().outline.is_empty());
        assert!(!reader.outline);
    });
    println!(
        "Passed independent PDF sidebars across relaunch, docked and compact navigation, and replacement without an outline."
    );
}

/// Optional cross-project fixtures. Copy the three known files into the
/// disposable workspace so the check can never change the Obim checkout.
fn obim_examples(output: Option<PathBuf>, repo: &Path, root: &Path) {
    use obim_native_editor::markdown::Kind;
    let example = repo.join("work/pdf-references/example");
    let paper = "Papers/Canopy study.pdf";
    let note = "Notes/Reading.md";
    let columns = "split-word-columns.pdf";
    for file in [paper, note] {
        let target = root.join(file);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(example.join(file), target).unwrap();
    }
    fs::copy(
        repo.join("tests/fixtures/pdf").join(columns),
        root.join(columns),
    )
    .unwrap();
    let mut h = Check::new(output, 1340., 800.);
    h.choose(root);
    h.row("Notes");
    h.row(note);
    h.key("cmd-\\");
    h.update(|app, _, cx| {
        assert_eq!(app.file.name(), "Reading.md");
        app.editor.update(cx, |editor, cx| {
            let doc = editor.markdown_snapshot().unwrap();
            let id = doc
                .spans
                .iter()
                .position(|s| matches!(s.kind, Kind::Link { .. }))
                .unwrap();
            assert!(editor.open_markdown_link(&doc, id, cx));
        });
    });
    page(&mut h, 2);
    h.update(|app, _, _| {
        assert_eq!(app.file.resource(), Some(root.join(paper).as_path()));
        assert_eq!(app.tabs.panes.len(), 2);
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let (index, quads) = reader
            .passage
            .linked
            .as_ref()
            .unwrap_or_else(|| panic!("{:?}", reader.passage.notice));
        assert_eq!(*index, 1);
        let page = app.pdf.page(reader.source.stamp, *index, 900).unwrap();
        let mark = page
            .highlights
            .iter()
            .find(|h| h.id.reference().as_deref() == Some("13R"))
            .unwrap();
        assert_eq!(*quads, mark.quads);
        let layout = reader.layout.as_ref().unwrap();
        let r = layout
            .rect(*index)
            .project(geometry::bounds(quads).unwrap());
        assert!(r.y > 0. && r.y + r.h < layout.viewport().height, "{r:?}");
        assert!(app.file.pdf.as_ref().unwrap().position.y.is_some());
    });
    h.capture("pdf-reference.png");
    h.key("escape");
    let (active, position) = h.update(|app, _, _| {
        let id = app.editor.entity_id();
        assert!(!app.pdf.readers[&id].passage.active());
        (id, app.file.pdf.as_ref().unwrap().position)
    });
    // Measure the visible alias. The wrapping point moves as note headers,
    // type sizing, and sidebars change, even at the same window dimensions.
    let alias = h.update(|app, w, cx| {
        let left = app.tabs.panes[0].active;
        app.tab_editor(left).update(cx, |editor, cx| {
            let doc = editor.markdown_snapshot().unwrap();
            let span = doc
                .spans
                .iter()
                .find(|s| matches!(s.kind, Kind::Link { .. }))
                .unwrap();
            let start = span.content.start;
            let end = start
                + doc.source[span.content.clone()]
                    .chars()
                    .next()
                    .unwrap()
                    .len_utf8();
            let range = editor.input.to_utf16(start..end).unwrap();
            editor
                .bounds_for_range(range, Default::default(), w, cx)
                .expect("visible PDF citation")
                .center()
        })
    });
    h.hover(alias.x.into(), alias.y.into());
    settle(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&active];
        let page = app.pdf.page(reader.source.stamp, 1, 900).unwrap();
        assert!(app.pdf.hovered(reader, 1, page).is_some());
        assert_eq!(app.editor.entity_id(), active);
        assert_eq!(app.file.pdf.as_ref().unwrap().position, position);
        assert!(!reader.passage.active() && !reader.panel.open);
    });
    h.capture("pdf-citation-hover.png");
    h.hover(24., 68.);
    settle(&mut h);
    h.update(|app, _, _| assert!(app.pdf.hover.is_none()));
    action(&mut h, Action::Highlights);
    h.update(|app, _, _| {
        let r = &app.pdf.readers[&app.editor.entity_id()];
        let panel = &r.panel;
        assert_eq!(panel.notes.references.len(), 1);
        assert_eq!(panel.notes.references[0].note.as_ref(), Path::new(note));
        assert_eq!(panel.notes.lines.len(), 2);
    });
    h.capture("pdf-citation.png");
    action(&mut h, Action::Highlights);
    h.key("cmd-a");
    h.key("cmd-c");
    settle(&mut h);
    h.update(|_, _, cx| {
        let text = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(text.contains("pavement"), "{text}");
    });
    h.key("escape");
    h.row(columns);
    page(&mut h, 1);
    h.key("cmd-a");
    h.key("cmd-c");
    settle(&mut h);
    h.update(|_, _, cx| {
        let text = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(
            text.contains("microscope")
                && text.contains("column two")
                && text.contains("Second line"),
            "{text}"
        );
    });
    h.capture("pdf-columns.png");
    h.key("escape");
    let follow = |h: &mut Check, params: &str| {
        let reference = obim_native_editor::markdown::PdfReference::parse(&format!(
            "{columns}#page=1&{params}"
        ))
        .unwrap();
        h.update(|app, _, cx| app.pdf_reference(app.editor.entity_id(), reference, cx));
    };
    follow(&mut h, "selection=0,0,1,5");
    settle(&mut h);
    let linked = |h: &mut Check| {
        h.update(|app, _, _| {
            let reader = &app.pdf.readers[&app.editor.entity_id()];
            let (page, quads) = reader
                .passage
                .linked
                .as_ref()
                .unwrap_or_else(|| panic!("{:?}", reader.passage.notice));
            assert_eq!(*page, 0);
            geometry::bounds(quads).unwrap()
        })
    };
    let word = linked(&mut h);
    assert!(word.w > 0.04 && word.w < 0.45, "{word:?}");
    h.capture("pdf-passage.png");
    let at = point_on_page(&mut h, 0, word.x + word.w / 2., word.y + word.h / 2.);
    h.click(at.x.into(), at.y.into());
    settle(&mut h);
    action(&mut h, Action::Markup(Tool::Copy));
    h.update(|_, _, cx| {
        let copied = cx.read_from_clipboard().unwrap().text().unwrap();
        assert_eq!(
            copied,
            "[[split-word-columns.pdf#page=1&selection=0,0,1,5|split-word-columns, p. 1]]"
        );
    });
    follow(&mut h, "selection=0,2,1,3");
    settle(&mut h);
    let part = linked(&mut h);
    assert!(
        part.x > word.x && part.x + part.w < word.x + word.w,
        "{word:?} {part:?}"
    );
    follow(&mut h, "selection=0,0,3,7");
    settle(&mut h);
    h.update(|app, _, _| {
        assert!(
            app.pdf.readers[&app.editor.entity_id()]
                .passage
                .linked
                .as_ref()
                .unwrap()
                .1
                .len()
                >= 2
        )
    });
    for stale in [
        "selection=1,0,1,888",
        "selection=bad",
        "annotation=13R",
        "annotation=wrong",
    ] {
        follow(&mut h, stale);
        settle(&mut h);
        h.update(|app, _, _| {
            let passage = &app.pdf.readers[&app.editor.entity_id()].passage;
            assert!(
                passage.linked.is_none() && passage.notice.is_some(),
                "{stale}"
            );
            assert!(app.file.pdf.as_ref().unwrap().position.y.is_none());
            assert_eq!(
                passage.retry.is_some(),
                stale.ends_with("888") || stale == "annotation=13R"
            );
        });
        if stale == "annotation=13R" {
            h.capture("pdf-unresolved.png");
            action(&mut h, Action::RetryPassage);
            settle(&mut h);
            h.update(|app, _, _| {
                assert!(
                    app.pdf.readers[&app.editor.entity_id()]
                        .passage
                        .retry
                        .is_some()
                );
            });
        }
        action(&mut h, Action::Stay);
        h.update(|app, _, _| {
            assert!(!app.pdf.readers[&app.editor.entity_id()].passage.active());
        });
    }
    follow(&mut h, "selection=0,0,1,5");
    follow(&mut h, "selection=0,2,1,3");
    settle(&mut h);
    assert_eq!(linked(&mut h), part);
    follow(&mut h, "selection=0,0,1,5");
    h.update(|app, _, cx| app.pdf_jump(app.editor.entity_id(), 0, cx));
    settle(&mut h);
    h.update(|app, _, _| {
        assert!(!app.pdf.readers[&app.editor.entity_id()].passage.active());
        assert!(app.file.pdf.as_ref().unwrap().position.y.is_none());
    });
    h.key("cmd-alt-left");
    page(&mut h, 2);
    for file in [paper, note] {
        assert_eq!(
            fs::read(root.join(file)).unwrap(),
            fs::read(example.join(file)).unwrap()
        );
    }
    println!(
        "Passed exact Obim wiki highlight, split-word selections, stale references, cancellation, Back and original bytes."
    );
}

#[cfg(all(test, feature = "markdown-check"))]
mod regressions {
    use super::{GROUP, NOTE, PDF, fixture};
    use std::{fs, path::PathBuf};

    fn make_fixture(name: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join(name);
        fs::create_dir_all(root.join(GROUP)).unwrap();
        fs::write(root.join(PDF), fixture::document("A clear night", 6, false)).unwrap();
        fs::write(
            root.join(NOTE),
            "# Observations\n\nStart with [the summer triangle](../Night%20sky.pdf#page=2).\n",
        )
        .unwrap();
        (dir, root)
    }

    #[test]
    fn pdf_sidebars_relaunch_in_wide_and_compact_panes() {
        super::sidebar_relaunch(None);
    }

    #[test]
    fn workspace_zoom_regression_beside_note() {
        let (_dir, root) = make_fixture("Workspace zoom");
        super::workspace_zoom_regression(None, &root);
    }

    #[test]
    fn pdf_field_zoom_regression_fields() {
        let (_dir, root) = make_fixture("PDF fields");
        super::pdf_field_zoom_regression(None, &root);
    }
}
