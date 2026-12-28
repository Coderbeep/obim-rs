//! A second host can preview motion and cull the board without saving a draft.
use obim_canvas::{
    Gesture, NewCard, Scene,
    geometry::{Camera, Pt, Rect, Side, pt},
};
use std::collections::HashSet;

fn board() -> Scene {
    let a = NewCard::Text("One").row("a".into(), Rect::new(pt(0., 0.), pt(100., 100.)), None);
    let b = NewCard::Text("Two").row("b".into(), Rect::new(pt(200., 0.), pt(300., 100.)), None);
    Scene::parse(&format!(
        r#"{{"nodes":[{a},{b}],"edges":[{{"id":"w","fromNode":"a","toNode":"b"}}]}}"#
    ))
    .unwrap()
}

#[test]
fn dragging_one_card_previews_a_crossing_wire_and_leaves_the_scene_untouched() {
    let scene = board();
    let mut camera = Camera::default();
    let mut selected = HashSet::from([1]);
    let from = pt(250., 50.);
    let mut drag = scene.begin_move(from, &selected, false);
    let gap = Rect::centered(pt(600., 50.), pt(20., 20.));
    let far = Rect::centered(pt(1050., 50.), pt(20., 20.));
    assert_eq!(scene.visible(gap, gap, None), (vec![], vec![]));
    drag.drag(&scene, &mut camera, &mut selected, pt(1050., 77.), true);
    assert_eq!(scene.visible(gap, gap, Some(&drag)), (vec![], vec![0]));
    assert_eq!(scene.visible(far, far, Some(&drag)).0, [1]);
    let target = scene.preview_rect(1, Some(&drag)).unwrap();
    assert_eq!(target.center(), pt(1050., 50.));
    assert_eq!(
        scene.preview_curve(0, Some(&drag)).unwrap().0[3],
        target.anchor(Side::Left)
    );
    assert_eq!(scene.visible(far, far, None), (vec![], vec![]));
    assert_eq!(scene.nodes()[1].rect.center(), from);
    assert!(scene.preview_rect(30, Some(&drag)).is_none());
    assert!(scene.preview_curve(8, Some(&drag)).is_none());
}

#[test]
fn panning_box_selection_resizing_and_connection_targets_use_camera_units() {
    let scene = board();
    let mut camera = Camera {
        center: pt(150., 50.),
        size: pt(600., 200.),
        zoom: 2.,
    };
    let mut selected = HashSet::from([1]);
    let mut pan = Gesture::Pan {
        start: pt(200., 0.),
        center: camera.center,
    };
    pan.drag(&scene, &mut camera, &mut selected, pt(400., 0.), false);
    assert_eq!(camera.center, pt(50., 50.));
    let mut area = Gesture::Box {
        start: pt(25., 25.),
        end: Pt::default(),
        original: selected.clone(),
    };
    let local = camera.screen(pt(80., 80.));
    area.drag(&scene, &mut camera, &mut selected, local, false);
    assert_eq!(selected, HashSet::from([0, 1]));
    let mut drag = scene.begin_move(pt(50., 50.), &selected, false);
    let local = camera.screen(pt(1050., 50.));
    drag.drag(&scene, &mut camera, &mut selected, local, false);
    let view = Rect::new(pt(990., 0.), pt(1310., 100.));
    assert_eq!(
        scene.visible(view, view, Some(&drag)),
        (vec![0, 1], vec![0])
    );
    let rect = scene.nodes()[1].rect;
    let mut resize = Gesture::Resize {
        node: 1,
        start: rect.max,
        rect,
        handle: pt(1., 1.),
    };
    let local = camera.screen(pt(410., 125.));
    resize.drag(&scene, &mut camera, &mut selected, local, false);
    assert_eq!(
        scene.preview_rect(1, Some(&resize)).unwrap().max,
        pt(410., 125.)
    );
    let clip = Rect::new(pt(387., 115.), pt(395., 121.));
    assert_eq!(scene.visible(clip, clip, Some(&resize)).0, [1]);
    let mut connection = Gesture::Connect {
        node: 0,
        side: Side::Right,
        original: None,
        end: Pt::default(),
        target: None,
    };
    let local = camera.screen(pt(195., 50.));
    connection.drag(&scene, &mut camera, &mut selected, local, false);
    assert!(matches!(
        connection,
        Gesture::Connect {
            target: Some((1, Side::Left)),
            ..
        }
    ));
}
