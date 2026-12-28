use obim_pdf::{
    bitmap_dimensions, geometry,
    layout::{Layout, Position, Size, Spread, Zoom},
};

#[test]
fn bitmap_budget_also_bounds_long_and_narrow_pages() {
    for height in [1., 50., 600., 5000., 10_000.] {
        for width in [1., 50., 600., 5000., 10_000.] {
            let (w, h) = bitmap_dimensions(Size { width, height }, u32::MAX);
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
    let layout = Layout::new(&sizes, viewport, position).unwrap();
    assert_eq!(layout.rect(47).y, 16.);
    let layout = Layout::new(&sizes, viewport, layout.scroll(0., 222.)).unwrap();
    let before = layout.rect(47);
    let anchor = (260., 302.);
    let next = Layout::new(
        &sizes,
        viewport,
        layout.zoom_at(&sizes, Zoom::Scale(3.), anchor.0, anchor.1),
    )
    .unwrap();
    let after = next.rect(47);
    assert!(((anchor.0 - before.x) / before.w - (anchor.0 - after.x) / after.w).abs() < 0.0001);
    assert!(((anchor.1 - before.y) / before.h - (anchor.1 - after.y) / after.h).abs() < 0.0001);
    let other = Size {
        width: 424.,
        height: 550.,
    };
    let resized = Layout::new(&sizes, other, next.position()).unwrap();
    assert!(
        ((other.height / 2. - resized.rect(47).y) / resized.rect(47).h
            - next.position().y.unwrap())
        .abs()
            < 0.0001
    );
    position.zoom = Zoom::Page;
    for (mode, first, second) in [(Spread::Odd, 46, 47), (Spread::Even, 47, 48)] {
        position.spread = mode;
        let view = Layout::new(&sizes, viewport, position).unwrap();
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
    let layout = Layout::new(&[size; 3], size, position).unwrap();
    assert_eq!(layout.position().page, 2);
    assert_eq!(layout.scale(), 5.);
    assert!(layout.visible().end <= 3);
    assert_eq!(layout.scroll(0., -1e9).page, 0);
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

fn size(width: f32, height: f32) -> Size {
    Size { width, height }
}

#[test]
fn hit_testing_matches_pdf_coordinates_on_every_quarter_turn_after_zoom() {
    // Crop [20, 30, 420, 630]. The same original user-space point is a
    // different corner of the inner rectangle under each clockwise rotation.
    let upright = size(400., 600.);
    let sideways = size(600., 400.);
    for (page, matrix, expected) in [
        (upright, [1., 0., 0., 1., -20., -30.], (0.25, 0.25)),
        (sideways, [0., -1., 1., 0., -30., 420.], (0.75, 0.25)),
        (upright, [-1., 0., 0., -1., 420., 630.], (0.75, 0.75)),
        (sideways, [0., 1., -1., 0., 630., -20.], (0.25, 0.75)),
    ] {
        let projection = geometry::Projection { matrix, size: page };
        assert_eq!(projection.view_point(120., 480.), expected);
        for zoom in [Zoom::Page, Zoom::Width, Zoom::Scale(2.5)] {
            let position = Position {
                page: 3,
                spread: Spread::Odd,
                zoom,
                ..Position::default()
            };
            let pages = [upright, sideways, upright, page, sideways];
            let mut view = Layout::new(&pages, size(850., 710.), position).unwrap();
            let (x, y) = expected;
            view.reposition(view.reveal(3, obim_pdf::layout::Rect { x, y, w: 0., h: 0. }));
            let (vx, vy) = view
                .viewport_point(obim_pdf::Point { page: 3, x, y })
                .unwrap();
            let hit = view.hit(vx, vy, true).unwrap();
            assert_eq!(hit.page, 3);
            let (px, py) = projection.pdf_point(hit.x, hit.y).unwrap();
            assert!((px - 120.).abs() < 0.001 && (py - 480.).abs() < 0.001);
        }
    }
}

#[test]
fn new_strokes_reject_gutters_while_continued_selections_can_clamp() {
    let page = size(400., 600.);
    let view = Layout::new(
        &[page; 2],
        size(850., 710.),
        Position {
            spread: Spread::Odd,
            ..Position::default()
        },
    )
    .unwrap();
    let left = view.rect(0);
    let gutter = left.x + left.w + 1.;
    assert!(view.hit(gutter, 50., true).is_none());
    let clamped = view.hit(gutter, 50., false).unwrap();
    assert_eq!((clamped.page, clamped.x), (0, 1.));
    assert_eq!(view.hit(view.rect(1).x + 1., 50., true).unwrap().page, 1);
    assert!(view.hit(f32::NAN, 50., false).is_none());
    assert!(view.page_rect(usize::MAX).is_none());
    assert!(
        view.viewport_point(obim_pdf::Point {
            page: 2,
            x: 0.,
            y: 0.
        })
        .is_none()
    );
}

#[test]
fn incomplete_layouts_and_invalid_page_transforms_are_rejected() {
    let page = size(400., 600.);
    let p = Position::default();
    assert!(Layout::new(&[], page, p).is_none());
    assert!(Layout::new(&[page], Size::default(), p).is_none());
    assert!(
        Layout::new(
            &[page],
            page,
            Position {
                zoom: Zoom::Scale(f32::NAN),
                ..p
            }
        )
        .is_none()
    );
    assert!(Layout::new(&[size(f32::INFINITY, 20.)], page, p).is_none());
    assert!(Layout::new(&vec![page; obim_pdf::MAX_PAGES + 1], page, p).is_none());
    let view = Layout::new(&[page], page, p).unwrap();
    assert_eq!(view.zoom_at(&[], Zoom::Page, 15., 15.), p);
    assert_eq!(view.reveal(usize::MAX, view.rect(0)), p);
    for matrix in [[1., 1., 1., 1., 0., 0.], [1., 0., 0., 1., 0., f64::NAN]] {
        let transform = geometry::Projection { matrix, size: page };
        assert!(!transform.valid());
        assert!(transform.pdf_point(0.5, 0.5).is_none());
    }
}

#[test]
fn external_links_are_limited_to_ordinary_web_destinations() {
    assert_eq!(
        obim_pdf::web_link("https://example.org").as_deref(),
        Some("https://example.org/")
    );
    for url in [
        "file:///tmp/paper.pdf",
        "obim://note",
        "javascript:void(0)",
        "https://name:secret@example.org/",
        "relative",
    ] {
        assert!(obim_pdf::web_link(url).is_none());
    }
}

#[test]
fn rotated_rectangles_clip_to_the_crop_and_long_passages_start_at_the_first_line() {
    use obim_pdf::layout::Rect;
    let page = size(600., 400.);
    let projection = geometry::Projection {
        matrix: [0., -1., 1., 0., -30., 420.],
        size: page,
    };
    assert_eq!(
        projection.view_rect(20., -120., 100., 300.),
        Some(Rect {
            x: 0.,
            y: 0.,
            w: 0.25,
            h: 0.25
        })
    );
    assert!(projection.view_rect(20., -300., 100., 100.).is_none());
    assert!(projection.view_rect(f64::NAN, 0., 10., 20.).is_none());
    let layout = Layout::new(
        &[page; 2],
        size(500., 320.),
        Position {
            zoom: Zoom::Scale(2.),
            ..Position::default()
        },
    )
    .unwrap();
    let first = Rect {
        x: 0.5,
        y: 0.25,
        w: 0.125,
        h: 0.03125,
    };
    let second = Rect { y: 0.75, ..first };
    let boxes = [
        geometry::Quad::from_rect(first),
        geometry::Quad::from_rect(second),
    ];
    assert_eq!(
        layout.reveal_passage(1, &boxes),
        Some(layout.reveal(1, first))
    );
    assert!(layout.reveal_passage(3, &boxes).is_none());
    assert!(layout.reveal_passage(1, &[]).is_none());
}
