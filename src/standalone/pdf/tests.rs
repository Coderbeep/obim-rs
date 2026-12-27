use super::{
    engine::{self, Book, Destination, Select},
    layout::{Layout, Size, Spread, Zoom},
    *,
};
use crate::standalone::Document;
use objc2::rc::autoreleasepool;

fn fixture_file(rotate: bool) -> (tempfile::TempDir, Source) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Guide.PDF");
    fs::write(&path, fixture::document("A clear night", 4, rotate)).unwrap();
    let source = Source::probe(path.clone(), fs::File::open(&path).unwrap()).unwrap();
    (dir, source)
}

#[test]
fn pdf_is_never_an_editable_path_or_a_save_destination() {
    let (_dir, source) = fixture_file(false);
    let bytes = fs::read(&source.path).unwrap();
    let (mut file, session) = Document::load(&source.path, false).unwrap();
    assert!(session.is_read_only() && file.path.is_none() && !file.is_text());
    assert_eq!(file.resource(), Some(source.path.as_path()));
    assert_eq!(file.name(), "Guide.PDF");
    assert!(!file.dirty(&session.snapshot()));
    let output = source.path.with_extension("md");
    assert!(
        file.save_with(&session.snapshot(), Some(output.clone()), |_| Ok(()))
            .is_err()
    );
    assert!(!output.exists());
    let (mut text, session) = Document::blank();
    let alias = source.path.with_extension("alias");
    std::os::unix::fs::symlink(&source.path, &alias).unwrap();
    for target in [
        alias,
        source.path.clone(),
        source.path.with_file_name("new.pdf"),
    ] {
        assert!(
            text.save_with(&session.snapshot(), Some(target), |_| Ok(()))
                .is_err()
        );
    }
    assert_eq!(fs::read(&source.path).unwrap(), bytes);
}

#[test]
fn pdf_reads_reject_links_replaced_directories_replaced_files_and_bad_headers() {
    let (dir, source) = fixture_file(false);
    let root = dir.path().canonicalize().unwrap();
    let folder = Folder::open(&root).unwrap();
    let file = Path::new("Guide.PDF");
    let inode = source.path.metadata().unwrap().ino();
    assert!(folder.read_resource(file, Some(inode)).is_ok());
    assert!(folder.read_note(file).is_err());
    let backup = root.join("other.pdf");
    fs::rename(&source.path, &backup).unwrap();
    fs::copy(&backup, &source.path).unwrap();
    assert!(source.read().is_err());
    assert!(folder.read_resource(file, Some(inode)).is_err());
    let updated = source.refresh().unwrap();
    assert!(updated.read().is_ok());
    fs::remove_file(&source.path).unwrap();
    std::os::unix::fs::symlink(&backup, &source.path).unwrap();
    assert!(updated.refresh().is_err());
    assert!(folder.read_resource(file, None).is_err());
    fs::write(root.join("bad.pdf"), "Plain text").unwrap();
    assert!(folder.read_resource(Path::new("bad.pdf"), None).is_err());
    let huge = fs::File::create(root.join("big.pdf")).unwrap();
    huge.set_len(MAX_BYTES + 1).unwrap();
    assert!(folder.read_resource(Path::new("big.pdf"), None).is_err());
    fs::create_dir(root.join("sub")).unwrap();
    fs::copy(&backup, root.join("sub/guide.pdf")).unwrap();
    let inside = folder
        .read_resource(Path::new("sub/guide.pdf"), None)
        .unwrap()
        .0;
    fs::rename(root.join("sub"), root.join("old")).unwrap();
    std::os::unix::fs::symlink(root.join("old"), root.join("sub")).unwrap();
    assert!(inside.pdf.unwrap().source.refresh().is_err());
}

#[test]
fn render_and_text_geometry_agree_on_cropped_pages_at_every_quarter_turn() {
    let (_dir, source) = fixture_file(true);
    autoreleasepool(|_| {
        let book = Book::open(&source).unwrap();
        let info = book.describe(0).unwrap();
        assert_eq!(info.pages.len(), 4);
        assert!(info.copy);
        assert_eq!(
            info.outline.iter().map(|s| s.page).collect::<Vec<_>>(),
            [0, 1]
        );
        let query = engine::query("   BEFORE   you   start   ").unwrap();
        for index in 0..4 {
            let frame = book.render(index, 768).unwrap();
            assert_eq!(frame.width, 768);
            assert_eq!(frame.height < frame.width, index % 2 == 1);
            if index == 0 {
                assert!(
                    frame
                        .links
                        .iter()
                        .any(|l| matches!(l.target, Destination::Page(1)))
                );
                assert!(frame.links.iter().any(
                    |l| matches!(&l.target,Destination::Url(s) if s=="https://example.org/sky")
                ));
            }
            let found = book.find(index, &query, 100).unwrap();
            assert_eq!(found.len(), 1);
            let area = found[0].rects[0];
            let mut ink = 0;
            for y in (area.y * frame.height as f32) as u32
                ..((area.y + area.h) * frame.height as f32) as u32
            {
                for x in (area.x * frame.width as f32) as u32
                    ..((area.x + area.w) * frame.width as f32) as u32
                {
                    if frame.pixels[((y * frame.width + x) * 4) as usize + 1] < 130 {
                        ink += 1;
                    }
                }
            }
            assert!(ink > 70, "missing text on page {}: {area:?}", index + 1);
            let line = book
                .select(Select::Line(engine::Point {
                    page: index,
                    x: area.x + area.w / 2.,
                    y: area.y + area.h / 2.,
                }))
                .unwrap();
            assert!(line.text.contains("Before you start"), "{}", line.text);
        }
        let range = book.select(Select::Page(0)).unwrap();
        assert!(range.text.contains("A clear night"));
        assert!(!range.marks.is_empty());
        assert!(book.render(4, 512).is_err());
    });
}

#[test]
fn bitmap_budget_also_bounds_long_and_narrow_pages() {
    for height in [1., 50., 600., 5000., 10_000.] {
        for width in [1., 50., 600., 5000., 10_000.] {
            let (w, h) = engine::bitmap_dimensions(Size { width, height }, u32::MAX);
            assert!(w.min(h) > 0 && w.max(h) <= 4096 && w * h <= 6_002_048);
        }
    }
}

#[test]
fn view_anchors_survive_zoom_resize_and_spread_changes() {
    let sizes = vec![
        Size {
            width: 500.,
            height: 700.
        };
        120
    ];
    let viewport = Size {
        width: 840.,
        height: 608.,
    };
    let mut position = Position::default();
    position.jump(47);
    let layout = Layout::new(&sizes, viewport, position);
    assert_eq!(layout.rect(47).y, 16.);
    let layout = Layout::new(&sizes, viewport, layout.scroll(0., 222.));
    let before = layout.rect(47);
    let anchor = (260., 302.);
    let next = Layout::new(
        &sizes,
        viewport,
        layout.zoom_at(&sizes, Zoom::Scale(3.), anchor.0, anchor.1),
    );
    let after = next.rect(47);
    assert!(((anchor.0 - before.x) / before.w - (anchor.0 - after.x) / after.w).abs() < 0.0001);
    assert!(((anchor.1 - before.y) / before.h - (anchor.1 - after.y) / after.h).abs() < 0.0001);
    let other = Size {
        width: 424.,
        height: 550.,
    };
    let resized = Layout::new(&sizes, other, next.position);
    assert!(
        ((other.height / 2. - resized.rect(47).y) / resized.rect(47).h - next.position.y.unwrap())
            .abs()
            < 0.0001
    );
    position.zoom = Zoom::Page;
    for (mode, first, second) in [(Spread::Odd, 46, 47), (Spread::Even, 47, 48)] {
        position.spread = mode;
        let view = Layout::new(&sizes, viewport, position);
        assert_eq!(view.rect(first).y, view.rect(second).y);
        assert!(view.rect(first).x < view.rect(second).x);
        assert_eq!(view.nearest(view.rect(second).x + 1., 100.), second);
        assert!(view.visible().contains(&position.page));
    }
}

#[test]
fn legacy_pdf_position_restores_with_sidebar_closed() {
    let position: Position = serde_json::from_str(r#"{"page":4,"zoom":"Page"}"#).unwrap();
    assert_eq!(position.page, 4);
    assert_eq!(position.zoom, Zoom::Page);
    assert_eq!(position.sidebar, None);
}

#[test]
fn boundary_positions_cannot_overflow_or_allocate_by_untrusted_page_number() {
    let size = Size {
        width: 500.,
        height: 700.,
    };
    let position = Position {
        page: usize::MAX,
        x: -1e30,
        y: Some(1e30),
        zoom: Zoom::Scale(1000.),
        spread: Spread::Even,
        ..Position::default()
    };
    let layout = Layout::new(&[size; 3], size, position);
    assert_eq!(layout.position.page, 2);
    assert_eq!(layout.scale(), 5.);
    assert!(layout.visible().end <= 3);
    assert_eq!(layout.scroll(0., -1e9).page, 0);
}

#[test]
fn copied_page_references_keep_literal_wiki_names_or_fall_back_to_escaped_markdown() {
    use obim_native_editor::markdown::PdfReference;
    assert_eq!(
        PdfReference::page_link("Folder/A 20% study.pdf", 3).as_deref(),
        Some("[[Folder/A 20% study.pdf#page=3|A 20% study, p. 3]]")
    );
    let name = "演習/A [one] | #1.pdf";
    let link = PdfReference::page_link(name, 7).unwrap();
    let target = link.split_once("](").unwrap().1.strip_suffix(')').unwrap();
    assert!(PdfReference::is_reference(target));
    let reference = PdfReference::parse(target).unwrap();
    assert_eq!(reference.path, name);
    assert_eq!(reference.page, 7);
    for invalid in [
        "/etc/skip.pdf",
        "folder/../up.pdf",
        "../up.pdf",
        "./sibling.pdf",
        "folder//paper.pdf",
        "plain.md",
        "bad\nname.pdf",
    ] {
        assert!(PdfReference::page_link(invalid, 1).is_none(), "{invalid}");
    }
    assert!(PdfReference::page_link("test.pdf", 0).is_none());
}

#[test]
fn relocating_an_in_place_rewrite_rechecks_the_file_budget_and_header() {
    let (_dir, source) = fixture_file(false);
    let path = source.path.with_file_name("Moved.pdf");
    fs::rename(&source.path, &path).unwrap();
    let mut view = File {
        source: source.clone(),
        position: Position::default(),
    };
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    assert!(view.relocate(path.clone()).is_err());
    fs::write(&path, "invalid header").unwrap();
    assert!(view.relocate(path.clone()).is_err());
    assert_eq!(view.source, source);
    fs::write(&path, fixture::document("Restored", 2, false)).unwrap();
    view.relocate(path.clone()).unwrap();
    assert_eq!(view.source.path, path);
    assert!(view.source.read().is_ok());
}

#[test]
fn passage_geometry_round_trips_all_crop_rotations() {
    let (_dir, source) = fixture_file(true);
    autoreleasepool(|_| {
        let book = Book::open(&source).unwrap();
        for index in 0..4 {
            let text = book.text(index).unwrap();
            let marks = book
                .find(index, &engine::query("three bright stars").unwrap(), 1)
                .unwrap();
            let boxes: Vec<_> = marks[0]
                .rects
                .iter()
                .map(|r| geometry::Quad::from_rect(*r))
                .collect();
            let span = text.covered(&boxes).expect("PDFKit word to PDF.js range");
            let focus = text.reference(span);
            let obim_native_editor::markdown::PdfFocus::Selection { start, end } = focus else {
                panic!()
            };
            assert_eq!(start.1, 11);
            assert_eq!(end.1, 29);
            let result = book.locate(index, focus).unwrap();
            assert_eq!(result.len(), 1, "{index} {result:?}");
            let (x, y) = result[0].center();
            assert!(
                boxes.iter().any(|q| q.contains(x, y)),
                "{index} {result:?} {boxes:?}"
            );
            assert_eq!(text.covered(&result), Some(span));
            let bad = obim_native_editor::markdown::PdfFocus::Selection {
                start,
                end: (end.0, 9999),
            };
            assert!(book.locate(index, bad).is_err());
            assert!(text.resolve(end, start).is_none());
            assert!(text.resize(span, true, x, y).first > span.first);
            assert!(text.resize(span, false, x, y).last < span.last);
        }
    });
}

mod long_text;
mod markup;

#[test]
fn passage_links_encode_special_paths_and_never_serialize_invalid_offsets_or_local_slots() {
    use obim_native_editor::markdown::{PdfFocus, PdfReference};
    let range = PdfFocus::Selection {
        start: (2, 1),
        end: (3, 4),
    };
    let main = "Folder/60% full.PDF";
    assert_eq!(
        PdfReference::passage_link(main, 3, Some(&range)).unwrap(),
        "[[Folder/60% full.PDF#page=3&selection=2,1,3,4|60% full, p. 3]]"
    );
    let path = "研究/A #4 [copy] | 10%.pdf";
    for focus in [range, PdfFocus::Annotation("5R2".into())] {
        let link = PdfReference::passage_link(path, 2, Some(&focus)).unwrap();
        let target = link.split_once("](").unwrap().1.strip_suffix(')').unwrap();
        assert_eq!(
            PdfReference::parse(target),
            Some(PdfReference {
                path: path.into(),
                page: 2,
                focus: Some(focus)
            })
        );
    }
    for focus in [
        PdfFocus::InvalidSelection,
        PdfFocus::Annotation("pdfobj:page:2:7".into()),
        PdfFocus::Selection {
            start: (1, 3),
            end: (1, 2),
        },
    ] {
        assert!(PdfReference::passage_link(main, 1, Some(&focus)).is_none());
    }
}

#[test]
fn passage_quad_hit_testing_handles_both_orders_without_hitting_a_sloping_gutter() {
    for q in [
        geometry::Quad([0., 0.2, 0.8, 0.7, 0., 0.4, 0.8, 0.9]),
        geometry::Quad([0., 0.2, 0.8, 0.7, 0.8, 0.9, 0., 0.4]),
    ] {
        assert!(q.contains(0.4, 0.55));
        assert!(!q.contains(0.02, 0.85));
        assert!(!q.contains(0.76, 0.3));
    }
}
