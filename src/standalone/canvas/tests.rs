use super::{
    EMPTY, Edit, HashMap, HashSet, HistoryGroup, Item, Revision, Scene, Session, assets, edits,
    explorer, geometry::*, json, repair, text, valid,
};
use std::{path::Path, sync::Arc};

#[test]
fn empty_board_accepts_optional_arrays_and_rejects_bad_json() {
    for text in [EMPTY, "{}", "", r#"{"nodes":[]}"#] {
        assert!(Scene::parse(text).unwrap().nodes.is_empty());
    }
    for text in ["[1]", "not json", r#"{"nodes":null}"#, r#"{"nodes":[{}]}"#] {
        assert!(Scene::parse(text).is_err());
    }
}

const BOARD: &str = r##"{
 "extra": {"schema": 0.000000000000000000010000123456789},
 "edges":[
   {"id":"e","fromNode":"t","fromSide":"right","toNode":"f","toSide":"left","label":"A","extension":123456789012345678900},
   {"id":"lost","fromNode":"x","toNode":"missing"}
 ],
 "nodes":[
   {"id":"g","type":"group","x":-420,"y":0,"width":940,"height":520,"label":"Group","background":"Art/A.jpg","backgroundStyle":"ratio"},
   {"id":"t","type":"text","x":-300,"y":70,"width":300,"height":120,"text":"Ideas 🌱","plugin":{"file":"A.md","extension":0.000000123456789123456789}},
   {"id":"f","type":"file","x":100,"y":70,"width":300,"height":120,"file":"A.md","subpath":"#Intro"},
   {"id":"l","type":"link","x":-300,"y":210,"width":320,"height":120,"url":"https://example.org"},
   {"id":"x","type":"extra","x":3000,"y":40,"width":70,"height":80,"custom":{"a":1}}
 ]
}"##;

fn apply(text: &str, edits: Vec<Edit>) -> String {
    let mut session = Session::new("canvas".into(), text);
    session
        .apply(obim_native_editor::Transaction {
            expected_revision: Revision(0),
            edits,
            selection_after: obim_native_editor::Selection::caret(0),
            origin: obim_native_editor::Origin::Host,
            history_group: HistoryGroup::Isolated,
        })
        .unwrap();
    let next = session.snapshot().text().to_string();
    session.undo().unwrap();
    assert_eq!(session.snapshot().text(), text);
    next
}

#[test]
fn edits_are_local_preserve_unknown_values_and_remap_in_either_array_order() {
    let mut text = format!("\u{feff}{}\r\n", BOARD.replace('\n', "\r\n"));
    let mut scene = Scene::parse(&text).unwrap();
    for changes in [
        vec![
            (Item::Node(1), json!({"x":-12345,"y":8})),
            (Item::Node(2), json!({"x":234,"y":98})),
        ],
        vec![
            (
                Item::Node(1),
                json!({"text":"Ideas 🌿\n\"💡\"","color":"#12acde"}),
            ),
            (Item::Edge(0), json!({"label":"Connect","fromEnd":"arrow"})),
        ],
        vec![(
            Item::Node(1),
            json!({"text":"Ideas 🌲\n\"💡\"","color":null}),
        )],
        vec![
            (Item::Edge(0), json!({"color":"3","toEnd":"none"})),
            (Item::Node(4), json!({"x":-210})),
        ],
    ] {
        let snapshot = Session::new("board".into(), &text).snapshot();
        let mut patch = scene.patch(&snapshot, changes).unwrap();
        text = apply(&text, std::mem::take(&mut patch.edits));
        patch.update(&mut scene);
        let fresh = Scene::parse(&text).unwrap();
        assert_eq!(scene.source.nodes.rows, fresh.source.nodes.rows);
        assert_eq!(scene.source.edges.rows, fresh.source.edges.rows);
        assert_eq!(scene.source.root_end, fresh.source.root_end);
        assert_eq!(scene.cards.bounds(), fresh.cards.bounds());
        assert_eq!(scene.wires.bounds(), fresh.wires.bounds());
        assert!(text.contains("0.000000000000000000010000123456789"));
        assert!(text.contains("123456789012345678900"));
        assert!(text.contains("0.000000123456789123456789"));
        assert!(text.starts_with('\u{feff}') && text.ends_with("\r\n"));
    }
    assert_eq!(scene.nodes[1].rect.min, pt(-12345., 8.));
    assert_eq!(scene.nodes[1].editable().unwrap().1, "Ideas 🌲\n\"💡\"");
    assert!(scene.nodes[1].color.is_none());
    assert_eq!(scene.edges[0].label.as_deref(), Some("Connect"));
    assert_eq!(scene.endpoints(1), None);
    assert_eq!(scene.incident[2], vec![0]);
}

fn compare_projection(scene: &Scene, fresh: &Scene) {
    assert_eq!(scene.source.nodes.rows, fresh.source.nodes.rows);
    assert_eq!(scene.source.edges.rows, fresh.source.edges.rows);
    assert_eq!(scene.source.nodes.array, fresh.source.nodes.array);
    assert_eq!(scene.source.edges.array, fresh.source.edges.array);
    assert_eq!(scene.source.root_end, fresh.source.root_end);
    assert_eq!(scene.incident, fresh.incident);
    assert_eq!(scene.ids, fresh.ids);
    assert_eq!(scene.cards.bounds(), fresh.cards.bounds());
    assert_eq!(scene.wires.bounds(), fresh.wires.bounds());
    assert!(
        scene
            .nodes
            .iter()
            .map(|n| &n.id)
            .eq(fresh.nodes.iter().map(|n| &n.id))
    );
    assert!(
        scene
            .edges
            .iter()
            .map(|n| &n.id)
            .eq(fresh.edges.iter().map(|n| &n.id))
    );
    for n in &scene.nodes {
        assert_eq!(scene.cards.query(n.rect), fresh.cards.query(n.rect));
        assert_eq!(scene.wires.query(n.rect), fresh.wires.query(n.rect));
    }
}

#[test]
fn reconnect_updates_incident_lists_and_wire_index_preserving_extension_values() {
    let mut scene = Scene::parse(BOARD).unwrap();
    let mut text = BOARD.to_string();
    for fields in [
        json!({"toNode":"x","toSide":"bottom"}),
        json!({"fromNode":"x"}),
        json!({"fromNode":"l","toNode":"t"}),
    ] {
        let snap = Session::new("reconnect".into(), &text).snapshot();
        let mut patch = scene.patch(&snap, [(Item::Edge(0), fields)]).unwrap();
        text = apply(&text, std::mem::take(&mut patch.edits));
        patch.update(&mut scene);
        compare_projection(&scene, &Scene::parse(&text).unwrap());
        assert!(text.contains("123456789012345678900"));
        assert_eq!(scene.edges[0].label.as_deref(), Some("A"));
    }
    let snap = Session::new("reconnect".into(), &text).snapshot();
    assert!(
        scene
            .patch(&snap, [(Item::Edge(0), json!({"fromNode":"nonexistent"}))])
            .is_err()
    );
}

#[test]
fn every_deletion_subset_removes_only_incident_edges_and_undo_restores_exact_bytes() {
    let scene = Scene::parse(BOARD).unwrap();
    for mask in 1..32 {
        let nodes = (0..5)
            .filter(|i| (mask & (1 << i)) != 0)
            .collect::<HashSet<_>>();
        let edits = scene.remove(&nodes, None);
        let cuts = edits
            .iter()
            .map(|e| e.range.start.0..e.range.end.0)
            .collect::<Vec<_>>();
        let text = apply(BOARD, edits);
        let next = Scene::parse(&text).unwrap();
        let mut local = Scene::parse(BOARD).unwrap();
        local.prune(&cuts);
        compare_projection(&local, &next);
        assert_eq!(next.nodes.len(), 5 - nodes.len());
        assert_eq!(next.edges.iter().any(|e| e.id == "e"), mask & 6 == 0);
        assert_eq!(next.edges.iter().any(|e| e.id == "lost"), mask & 16 == 0);
    }
    let next = Scene::parse(&apply(BOARD, scene.remove(&HashSet::new(), Some(0)))).unwrap();
    assert_eq!(next.edges[0].id, "lost");
    assert_eq!(next.nodes.len(), 5);
}

#[test]
fn incremental_insert_matches_reparse_for_both_array_orders_and_repeated_insertions() {
    for seed in [
        EMPTY,
        "{\r\n \"edges\": [ \r\n ],\"extra\":77,\"nodes\":[]\r\n}",
    ] {
        let mut text = seed.to_owned();
        let mut scene = Scene::parse(seed).unwrap();
        for i in 0..140 {
            let nodes=vec![json!({"id":i.to_string(),"type":"text","text":"水 🌔","x":i*123,"y":0,"width":110,"height":120}).to_string()];
            let edges = if i == 0 {
                Vec::new()
            } else {
                vec![json!({"id":format!("e{i}"),"fromNode":(i-1).to_string(),"toNode":i.to_string()}).to_string()]
            };
            let extra = scene.additions(&nodes, &edges).unwrap();
            let behind = matches!(i, 0 | 1 | 5 | 130);
            let edits = scene.insert(text.len(), &nodes, &edges, behind);
            text = apply(&text, edits);
            assert!(scene.integrate(extra, behind));
            if matches!(i, 0 | 1 | 2 | 126 | 127 | 128 | 139) {
                let fresh = Scene::parse(&text).unwrap();
                compare_projection(&scene, &fresh);
            }
        }
        let snapshot = Session::new("append".into(), &text).snapshot();
        let mut patch = scene
            .patch(&snapshot, [(Item::Node(139), json!({"x":-453}))])
            .unwrap();
        let moved = apply(&text, std::mem::take(&mut patch.edits));
        patch.update(&mut scene);
        let fresh = Scene::parse(&moved).unwrap();
        assert_eq!(scene.cards.bounds(), fresh.cards.bounds());
        assert_eq!(scene.wires.bounds(), fresh.wires.bounds());
        assert_eq!(scene.source.nodes.rows, fresh.source.nodes.rows);
        assert_eq!(scene.source.edges.rows, fresh.source.edges.rows);
    }
}

#[test]
fn duplicate_group_remaps_ids_and_preserves_internal_edges_and_order() {
    let scene = Scene::parse(BOARD).unwrap();
    let selection = scene.with_contents(&HashSet::from([0, 2]));
    assert_eq!(selection, HashSet::from([0, 1, 2, 3]));
    let snapshot = Session::new("test".into(), BOARD).snapshot();
    let copy = scene.subset(&snapshot, &selection);
    let (nodes, wires) = edits::paste(&copy, None).unwrap();
    for behind in [false, true] {
        let text = apply(BOARD, scene.insert(BOARD.len(), &nodes, &wires, behind));
        let mut projection = Scene::parse(BOARD).unwrap();
        let extra = projection.additions(&nodes, &wires).unwrap();
        assert!(projection.integrate(extra, behind));
        compare_projection(&projection, &Scene::parse(&text).unwrap());
    }
    let text = apply(BOARD, scene.insert(BOARD.len(), &nodes, &wires, false));
    let next = Scene::parse(&text).unwrap();
    assert_eq!(next.nodes.len(), 9);
    assert_eq!(next.edges.len(), 3);
    assert!(next.nodes[5].group());
    assert_eq!(next.endpoints(2), Some((6, 7)));
    assert_eq!(next.nodes[6].rect.min, pt(-268., 102.));
    assert_eq!(text.matches("0.000000123456789123456789").count(), 2);
    for seed in [
        "",
        "{}",
        r#"{"foreign":1}"#,
        r#"{"edges":[]}"#,
        r#"{"nodes":[]}"#,
        EMPTY,
    ] {
        let fresh = Scene::parse(seed).unwrap();
        let next = apply(seed, fresh.insert(seed.len(), &nodes, &wires, true));
        let graph = Scene::parse(&next).unwrap();
        assert_eq!(graph.endpoints(0), Some((1, 2)));
    }
}

#[test]
fn layer_order_stays_stable_and_find_uses_only_visible_labels_and_paths() {
    let scene = Scene::parse(BOARD).unwrap();
    let selected = HashSet::from([1, 3]);
    let snapshot = Session::new("order".into(), BOARD).snapshot();
    for (front, ids) in [
        (true, ["g", "f", "x", "t", "l"]),
        (false, ["t", "l", "g", "f", "x"]),
    ] {
        let (edit, order) = scene.reorder(&snapshot, &selected, front).unwrap();
        let after = apply(BOARD, vec![edit]);
        let moved = Scene::parse(&after).unwrap();
        let mut local = Scene::parse(BOARD).unwrap();
        local.restack(order);
        compare_projection(&local, &moved);
        assert_eq!(
            moved
                .nodes
                .iter()
                .map(|n| n.id.as_str())
                .collect::<Vec<_>>(),
            ids
        );
        assert!(after.contains("0.000000123456789123456789"));
        let (from, to) = moved.endpoints(0).unwrap();
        assert_eq!(moved.nodes[from].id, "t");
        assert_eq!(moved.nodes[to].id, "f");
    }
    assert!(
        scene
            .reorder(&snapshot, &HashSet::from([4]), true)
            .is_none()
    );
    assert_eq!(scene.matches("ideas 🌱"), vec![Item::Node(1)]);
    assert_eq!(scene.matches("A.md"), vec![Item::Node(2)]);
    assert_eq!(scene.matches("Art/A"), vec![Item::Node(0)]);
    assert!(scene.matches("plugin").is_empty());
}

#[test]
fn file_repair_only_touches_real_reference_fields() {
    let paths = HashMap::from([
        (
            Arc::<Path>::from(Path::new("A.md")),
            Arc::<Path>::from(Path::new("Plans/β.md")),
        ),
        (
            Arc::<Path>::from(Path::new("Art/A.jpg")),
            Arc::<Path>::from(Path::new("Photo.jpg")),
        ),
    ]);
    let text = apply(BOARD, repair(BOARD, &paths));
    let scene = Scene::parse(&text).unwrap();
    assert_eq!(scene.nodes[2].file(), Some("Plans/β.md"));
    assert_eq!(scene.nodes[0].file(), Some("Photo.jpg"));
    assert!(text.contains(r#""plugin":{"file":"A.md""#));
    assert!(text.contains(r##""subpath":"#Intro""##));
    assert!(repair("broken", &paths).is_empty());
}

#[test]
fn cursor_zoom_negative_coordinates_resize_and_fit() {
    let mut camera = Camera {
        size: pt(1180., 740.),
        center: pt(-301_240_123., 17_777_777.),
        zoom: 0.9,
    };
    let anchor = pt(92., 684.);
    let world = camera.world(anchor);
    for factor in [1.01, 2., 4., 0.02, 0.00001, 0.5, 50., 0., f64::NAN] {
        camera.zoom_at(anchor, factor);
        assert!((camera.screen(world) - anchor).length() < 0.00001);
        let (phase, step) = camera.grid();
        assert!((18.0..36.01).contains(&step));
        assert!(phase.x >= 0. && phase.y >= 0. && phase.x < step && phase.y < step);
    }
    let area = Rect::new(pt(-500., -300.), pt(1200., 500.));
    camera.fit(Some(area), false);
    assert!(camera.visible().contains(area.min));
    assert!(camera.visible().contains(area.max));
    for h in CORNERS {
        let r = area.resized(h, pt(30., 27.), true);
        assert_eq!(r.corner(h * -1.), area.corner(h * -1.));
        assert!((r.size().x / r.size().y - area.size().x / area.size().y).abs() < 0.003);
        let small = area.resized(h, h * -4000., false);
        assert_eq!(small.size(), pt(64., 44.));
    }
}

#[test]
fn culling_obeys_z_order_at_scale_including_large_groups_and_crossing_wires() {
    let boxes = (0..50_000)
        .map(|i| {
            let at = pt(
                (i % 250) as f64 * 500. - 1000.,
                (i / 250) as f64 * 350. - 700.,
            );
            Rect::new(at, at + pt(280., 170.))
        })
        .chain([Rect::centered(Pt::default(), pt(1e9, 1e9))])
        .collect::<Vec<_>>();
    let mut index = Index::build(boxes.iter().enumerate().map(|(i, &r)| (r, i)));
    for i in 0..20 {
        let rect = Rect::centered(pt(3520. * i as f64, 1340. * i as f64), pt(1440., 900.));
        let visible = index.query(rect);
        let slow = boxes
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.intersects(rect).then_some(i))
            .collect::<Vec<_>>();
        assert_eq!(visible, slow);
        assert!(visible.len() < 30);
    }
    let curve = Curve::between(pt(-10000., -25.), Side::Right, pt(10000., 25.), Side::Left);
    assert!(curve.near(Pt::default(), 4.));
    assert!(!curve.near(pt(0., 300.), 4.));
    let moved = Rect::centered(pt(-1e10, 1e10), pt(320., 200.));
    index.update(&[(731, moved)]);
    assert_eq!(index.query(moved), vec![731]);
    assert!(!index.query(boxes[731]).contains(&731));
    index.update(&(0..15_000).map(|i| (i, moved)).collect::<Vec<_>>());
    assert_eq!(index.query(moved), (0..15_000).collect::<Vec<_>>());
    index.update(&[(731, boxes[731])]);
    assert!(index.query(boxes[731]).contains(&731));
}

#[test]
fn drag_edge_speed_is_screen_relative_and_stops_outside_the_pane() {
    let mut c = Camera {
        center: Pt::default(),
        zoom: 1.,
        size: pt(470., 650.),
    };
    assert_eq!(c.edge_step(pt(235., 325.)), Pt::default());
    assert_eq!(c.edge_step(pt(471., 12.)), Pt::default());
    assert_eq!(c.edge_step(pt(-1., 646.)), Pt::default());
    let v = c.edge_step(pt(467., 2.));
    assert!(v.x > 0. && v.y < 0.);
    assert!(c.edge_step(pt(455., 2.)).x < v.x);
    c.zoom = 0.25;
    assert_eq!(c.edge_step(pt(467., 2.)) * c.zoom, v);
}

#[test]
fn distant_connectors_keep_their_visible_segment_and_reject_offscreen_curves() {
    let c = Curve::between(pt(-1e12, 0.), Side::Right, pt(1e12, 0.), Side::Left);
    let viewport = Rect::centered(Pt::default(), pt(960., 600.));
    let mut segments = Vec::new();
    c.visible(viewport, &mut |v| segments.push(v));
    assert!(segments.len() <= 4 && !segments.is_empty());
    assert!(segments.iter().all(|c| c.bounds().size().x <= 2880.));
    assert!(c.near(pt(0., 2.), 4.));
    c.visible(viewport.translated(pt(0., 1000.)), &mut |_| {
        panic!("offscreen path")
    });
    let loopback = Curve::between(pt(0., 0.), Side::Right, pt(0., 0.), Side::Left);
    assert!(loopback.near(loopback.at(0.2), 0.05));
}

#[test]
fn workspace_links_reject_traversal_symlinks_and_hidden_entries() {
    use std::{fs, os::unix::fs::symlink};
    for path in [
        "/tmp/O.md",
        "../Outside.md",
        "A/../../Outside.md",
        "A/../B.md",
        ".obim/state.json",
        ".env",
        "foo\\bar",
        "",
    ] {
        assert!(!assets::allowed(Path::new(path)), "{path}");
    }
    assert!(assets::allowed(Path::new("Notes/A note.md")));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let workspace = root.join("vault");
    fs::create_dir(&workspace).unwrap();
    fs::write(root.join("Secret.md"), "outside").unwrap();
    symlink(root.join("Secret.md"), workspace.join("Linked.md")).unwrap();
    symlink(&root, workspace.join("Escaping")).unwrap();
    let folder = explorer::Folder::open(&workspace).unwrap();
    for path in ["Linked.md", "Escaping/Secret.md"] {
        assert!(folder.regular(Path::new(path)).is_err());
    }
    let path = folder.canvas_file(root.join("Secret.md")).unwrap();
    assert_eq!(path, Path::new("Secret.md"));
    assert_eq!(
        folder.canvas_file(workspace.join("Secret.md")).unwrap(),
        path
    );
    let second = folder.canvas_file(root.join("Secret.md")).unwrap();
    assert_ne!(second, path);
    assert_eq!(
        fs::read_to_string(root.join("Secret.md")).unwrap(),
        "outside"
    );
}

#[test]
fn catches_duplicate_identity_and_invalid_dimensions_before_editing() {
    assert!(!valid(r#"{"nodes":[["a","text",0,0,50,50,null,"hi"]]}"#));
    assert!(!valid(r#"{"edges":[["a","from","to"]]}"#));
    assert!(!valid(&BOARD.replace("\"id\":\"l\"", "\"id\":\"g\"")));
    assert!(!valid(&BOARD.replace("\"id\":\"lost\"", "\"id\":\"e\"")));
    assert!(!valid(&BOARD.replace("\"width\":300", "\"width\":-3")));
    assert!(!valid(&BOARD.replace("\"width\":300", "\"width\":1e300")));
}

#[test]
fn note_previews_respect_frontmatter_headings_blocks_and_inline_formatting() {
    let source = "---\ntags: [personal]\n---\n# First\n\nHidden\n\n## Second\n\nUse **bold** and [links](https://example.org).\n\nA block ^anchor\n\n## Third\n\nOther";
    let view = text::Body::preview(source, Some("#Second"));
    assert_eq!(view.lines.len(), 3);
    assert!(view.lines[0].heading);
    assert_eq!(view.lines[0].text, "Second");
    assert_eq!(view.lines[1].emphasis.len(), 2);
    assert_eq!(view.lines[2].text, "A block ^anchor");
    assert_eq!(
        text::Body::preview(source, Some("#^anchor")).lines[0].text,
        "A block"
    );
    assert_eq!(text::Body::preview(source, None).lines[0].text, "First");
}
