//! Exercise the public API without a window or native editor.
use obim_canvas::{
    EMPTY, Item, Scene,
    geometry::{Rect, pt},
    paste,
};
use obim_core::{EditorError, GroupId, HistoryGroup, Session};
use serde_json::json;
use std::collections::HashSet;

fn board(source: &str) -> (Session, Scene) {
    let session = Session::new("one".into(), source);
    let scene = Scene::from_snapshot(session.snapshot()).unwrap();
    (session, scene)
}

fn card(id: &str) -> String {
    format!(
        r#"{{"type":"text","id":"{id}","x":0,"y":0,"width":200,"height":120,"text":"点","vendor":0.000000000000000000010000123456789}}"#
    )
}

const WIRE: &str = r#"{"id":"e","fromNode":"a","toNode":"b","label":"together"}"#;

#[test]
fn inserting_into_missing_arrays_then_editing_preserves_the_original_document() {
    for source in [
        "",
        "{}",
        EMPTY,
        "\u{feff} { \"meta\": [ 1.2300 ], \"edges\": [] }\n",
        r#"{"nodes":[]}"#,
    ] {
        let (mut session, mut scene) = board(source);
        let create = scene
            .plan_insert(
                vec![format!("  {}\n", card("a")), card("b")],
                vec![WIRE.to_owned()],
                false,
            )
            .unwrap();
        let size = create.len_after();
        create
            .apply(&mut scene, &mut session, HistoryGroup::Isolated)
            .unwrap();
        assert_eq!(session.snapshot().len_bytes(), size);
        assert!(scene.is_current(&session.snapshot()));
        let before = session.snapshot();
        let change = scene
            .plan_patch([
                (Item::Node(0), json!({"x": -315, "text": "Écrire ✍"})),
                (Item::Node(1), json!({"y": 120})),
                (Item::Edge(0), json!({"label": "related"})),
            ])
            .unwrap();
        let size = change.len_after();
        change
            .apply(&mut scene, &mut session, HistoryGroup::Isolated)
            .unwrap();
        assert_eq!(session.snapshot().len_bytes(), size);
        let source_now = session.snapshot().text().to_string();
        assert!(source_now.contains("0.000000000000000000010000123456789"));
        if source.starts_with('\u{feff}') {
            assert!(source_now.starts_with("\u{feff} { \"meta\": [ 1.2300 ]"));
        }
        let fresh = Scene::parse(&source_now).unwrap();
        assert_eq!(scene.cards().bounds(), fresh.cards().bounds());
        assert_eq!(scene.wires().bounds(), fresh.wires().bounds());
        assert_eq!(scene.matches("écrire"), [Item::Node(0)]);
        assert_eq!(scene.matches("related"), [Item::Edge(0)]);
        assert_eq!(
            scene.nodes()[0].preview().unwrap().lines[0].text,
            "Écrire ✍"
        );
        session.undo().unwrap();
        assert_eq!(session.snapshot().text(), before.text());
        assert!(!scene.is_current(&session.snapshot()));
        session.undo().unwrap();
        assert_eq!(session.snapshot().text(), source);
    }
}

#[test]
fn a_plan_cannot_cross_sessions_revisions_or_unrelated_projections() {
    let (mut session, mut scene) = board(EMPTY);
    let (mut other, mut unrelated) = board(EMPTY);
    let insert = |scene: &Scene| scene.plan_insert(vec![card("a")], vec![], false).unwrap();
    let isolated = HistoryGroup::Isolated;
    assert!(!scene.is_current(&other.snapshot()));
    assert_eq!(
        insert(&scene)
            .apply(&mut scene, &mut other, isolated)
            .unwrap_err(),
        EditorError::StaleRevision
    );
    assert_eq!(
        insert(&scene)
            .apply(&mut unrelated, &mut session, isolated)
            .unwrap_err(),
        EditorError::StaleRevision
    );
    session.set_read_only(true).unwrap();
    assert_eq!(
        insert(&scene)
            .apply(&mut scene, &mut session, isolated)
            .unwrap_err(),
        EditorError::ReadOnly
    );
    assert!(scene.is_current(&session.snapshot()));
    assert!(scene.nodes().is_empty());
    assert_eq!(session.snapshot().text(), EMPTY);
    assert_eq!(other.snapshot().text(), EMPTY);
    session.set_read_only(false).unwrap();
    let stale = insert(&scene);
    insert(&scene)
        .apply(&mut scene, &mut session, isolated)
        .unwrap();
    let before = session.snapshot();
    assert_eq!(
        stale.apply(&mut scene, &mut session, isolated).unwrap_err(),
        EditorError::StaleRevision
    );
    let delete = scene.plan_delete(&HashSet::from([0]), None).unwrap();
    session.undo().unwrap();
    assert_eq!(
        delete
            .apply(&mut scene, &mut session, isolated)
            .unwrap_err(),
        EditorError::StaleRevision
    );
    assert!(scene.is_current(&before));
    assert_eq!(session.snapshot().text(), EMPTY);
}

#[test]
fn malformed_or_out_of_date_input_is_rejected_before_application() {
    let source = format!(r#"{{"nodes":[{}],"edges":[]}}"#, card("a"));
    let (session, scene) = board(&source);
    let bad = HashSet::from([999]);
    let first = Item::Node(0);
    let broken = Rect {
        min: pt(f64::NAN, 0.),
        max: pt(70., 80.),
    };
    assert!(scene.plan_resize(0, broken).is_err());
    let row = obim_canvas::NewCard::Text("bad").row("b".into(), broken, None);
    assert!(scene.plan_insert(vec![row], Vec::new(), false).is_err());
    assert!(
        Scene::parse(&source)
            .unwrap()
            .plan_patch([(first, json!({"x":4}))])
            .is_err()
    );
    assert!(scene.plan_patch([(first, json!(3))]).is_err());
    assert!(
        scene
            .plan_patch([(first, json!({"x":1})), (first, json!({"x":2}))])
            .is_err()
    );
    assert!(scene.plan_patch([(first, json!({"id":"lost"}))]).is_err());
    assert!(scene.plan_patch([(first, json!({"width":0}))]).is_err());
    assert!(scene.plan_patch([(Item::Node(999), json!({}))]).is_err());
    assert!(scene.plan_patch([(Item::Edge(0), json!({}))]).is_err());
    assert!(scene.plan_delete(&bad, None).is_err());
    assert!(scene.plan_delete(&HashSet::new(), Some(0)).is_err());
    assert!(scene.plan_reorder(&bad, false).is_err());
    assert!(scene.copy(&bad).is_err());
    assert!(scene.endpoints(999).is_none());
    assert!(scene.with_contents(&bad).is_empty());
    assert!(scene.crossing(&bad).is_empty());
    assert!(scene.plan_insert(vec![card("a")], vec![], false).is_err());
    assert!(
        scene
            .plan_insert(vec![format!("{},{}", card("b"), card("c"))], vec![], false)
            .is_err()
    );
    assert!(scene.plan_insert(vec![], vec![], false).unwrap().is_empty());
    assert!(
        scene
            .plan_patch([(first, json!({"x":0}))])
            .unwrap()
            .is_empty()
    );
    assert_eq!(session.snapshot().text(), source.as_str());
}

#[test]
fn clipboard_and_stacking_keep_identity_and_repair_incident_indexes() {
    let (mut session, mut scene) = board(EMPTY);
    let isolated = HistoryGroup::Isolated;
    scene
        .plan_insert(vec![card("a"), card("b")], vec![WIRE.to_owned()], false)
        .unwrap()
        .apply(&mut scene, &mut session, isolated)
        .unwrap();
    let copy = scene.copy(&HashSet::from([0, 1])).unwrap();
    let mut ids = ["c", "d", "f"].into_iter();
    let (cards, edges) = paste(&copy, Some(pt(500., 500.)), || {
        ids.next().unwrap().to_owned()
    })
    .unwrap();
    scene
        .plan_insert(cards, edges, false)
        .unwrap()
        .apply(&mut scene, &mut session, isolated)
        .unwrap();
    assert_eq!(
        scene
            .cards()
            .query(Rect::new(pt(490., 490.), pt(510., 510.))),
        [2, 3]
    );
    assert_eq!(scene.endpoints(1), Some((2, 3)));
    scene
        .plan_reorder(&HashSet::from([2]), false)
        .unwrap()
        .apply(&mut scene, &mut session, isolated)
        .unwrap();
    assert_eq!(scene.node_index("c"), Some(0));
    assert_eq!(scene.endpoints(1), Some((0, 3)));
    assert_eq!(scene.incident(0), [1]);
    scene
        .plan_delete(&HashSet::from([0]), None)
        .unwrap()
        .apply(&mut scene, &mut session, isolated)
        .unwrap();
    assert_eq!(scene.edges().len(), 1);
    assert_eq!(scene.endpoints(0), Some((0, 1)));
    assert!(scene.incident(2).is_empty());
    assert_eq!(scene.copy(&HashSet::from([0, 1])).unwrap(), copy);
}

#[test]
fn native_field_edits_still_form_one_undo_group() {
    let (mut session, mut scene) = board(EMPTY);
    scene
        .plan_insert(vec![card("a")], vec![], false)
        .unwrap()
        .apply(&mut scene, &mut session, HistoryGroup::Isolated)
        .unwrap();
    let before = session.snapshot();
    for word in ["a", "ab", "abc"] {
        scene
            .plan_text(Item::Node(0), word)
            .unwrap()
            .apply(&mut scene, &mut session, HistoryGroup::Continue(GroupId(8)))
            .unwrap();
        assert_eq!(scene.nodes()[0].preview().unwrap().lines[0].text, word);
    }
    session.undo().unwrap();
    assert_eq!(before.text(), session.snapshot().text());
}

#[test]
fn view_independent_movement_and_connectors_use_the_updated_index() {
    let (mut session, mut scene) = board(EMPTY);
    let group = HistoryGroup::Isolated;
    scene
        .plan_insert(vec![card("a"), card("b")], vec![WIRE.into()], false)
        .unwrap()
        .apply(&mut scene, &mut session, group)
        .unwrap();
    let nodes = HashSet::from([1]);
    assert!(scene.plan_move(&nodes, pt(f64::NAN, 0.)).is_err());
    scene
        .plan_move(&nodes, pt(300.4, 0.))
        .unwrap()
        .apply(&mut scene, &mut session, group)
        .unwrap();
    assert_eq!(scene.selection_bounds(&nodes).unwrap().min, pt(300., 0.));
    assert_eq!(
        scene.connection_target(pt(294., 60.), 0, 8.),
        Some((1, obim_canvas::geometry::Side::Left))
    );
    assert!(scene.connection_target(pt(294., 60.), 0, 4.).is_none());
    assert!(scene.plan_cycle_arrows(1).is_err());
    for arrows in [[true, true], [true, false], [false, false], [false, true]] {
        scene
            .plan_cycle_arrows(0)
            .unwrap()
            .apply(&mut scene, &mut session, group)
            .unwrap();
        assert_eq!(scene.edges()[0].arrows(), arrows);
    }
}

#[test]
fn desktop_commands_build_real_cards_without_host_side_json_fields() {
    use obim_canvas::{Endpoint, Field, NewCard, geometry::Side};

    let (mut session, mut scene) = board(EMPTY);
    let isolated = HistoryGroup::Isolated;
    let rect = Rect::new(pt(-25., -35.), pt(175., 85.));
    let rows = [
        NewCard::Text("Start").row("a".into(), rect, None),
        NewCard::Link("https://example.org").row("b".into(), rect, None),
        NewCard::File("Notes/原稿.md").row("c".into(), rect, None),
        NewCard::Group("Research").row("d".into(), rect, Some("5")),
    ]
    .to_vec();
    scene
        .plan_insert(rows, vec![], false)
        .unwrap()
        .apply(&mut scene, &mut session, isolated)
        .unwrap();
    assert_eq!(scene.editable(Item::Node(0)), Some((Field::Text, "Start")));
    assert_eq!(
        scene.editable(Item::Node(1)),
        Some((Field::Url, "https://example.org"))
    );
    assert_eq!(scene.nodes()[2].file(), Some("Notes/原稿.md"));
    assert!(scene.plan_text(Item::Node(2), "").is_err());
    assert_eq!(
        scene.editable(Item::Node(3)),
        Some((Field::Label, "Research"))
    );
    assert_eq!(scene.nodes()[3].color.as_deref(), Some("5"));
    assert!(
        scene
            .plan_connect("bad".into(), (0, Side::Left), (5, Side::Top))
            .is_err()
    );
    scene
        .plan_connect("edge".into(), (0, Side::Left), (1, Side::Top))
        .unwrap()
        .apply(&mut scene, &mut session, isolated)
        .unwrap();
    assert_eq!(scene.edges()[0].from_side, Some(Side::Left));
    scene
        .plan_reconnect(0, Endpoint::To, (2, Side::Bottom))
        .unwrap()
        .apply(&mut scene, &mut session, isolated)
        .unwrap();
    assert_eq!(scene.endpoints(0), Some((0, 2)));
    assert!(scene.incident(1).is_empty());
    assert_eq!(scene.edges()[0].to_side, Some(Side::Bottom));
    let target = Rect::new(pt(20., 40.), pt(330., 200.));
    scene
        .plan_resize(0, target)
        .unwrap()
        .apply(&mut scene, &mut session, isolated)
        .unwrap();
    assert_eq!(scene.nodes()[0].rect, target);
    scene
        .plan_text(Item::Edge(0), "References")
        .unwrap()
        .apply(&mut scene, &mut session, isolated)
        .unwrap();
    assert_eq!(
        scene.editable(Item::Edge(0)),
        Some((Field::Label, "References"))
    );
    for color in [Some("#312af0"), None] {
        scene
            .plan_color([Item::Node(0), Item::Edge(0)], color)
            .unwrap()
            .apply(&mut scene, &mut session, isolated)
            .unwrap();
        assert_eq!(scene.nodes()[0].color.as_deref(), color);
        assert_eq!(scene.edges()[0].color.as_deref(), color);
    }
    let fresh = Scene::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(fresh.wires().bounds(), scene.wires().bounds());
    assert_eq!(fresh.cards().bounds(), scene.cards().bounds());
    assert_eq!(fresh.matches("references"), [Item::Edge(0)]);
}
