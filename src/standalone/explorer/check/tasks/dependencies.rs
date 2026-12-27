//! Real menu, focus, picker and board paths in an isolated GPUI window.
use super::*;
use gpui::ClipboardItem;

fn keys(h: &mut Check, steps: &'static str) {
    for key in steps.split_whitespace() {
        h.key(key);
    }
}

fn new_task(h: &mut Check) {
    keys(h, "cmd-shift-p n e w space t a s k");
    h.capture("actions-command.png");
    h.update(|app, _, _| assert!(app.chrome.sheet_open()));
    h.key("enter");
    h.update(|app, _, _| {
        assert!(app.tasks.editing() && !app.tasks.inline_form());
        assert!(!app.chrome.sheet_open());
    });
    h.update(|_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("Share release notes".into()))
    });
    h.key("cmd-v");
}

fn board(root: &Path, output: Option<PathBuf>, width: f32, height: f32) -> Check {
    let mut h = Check::new(output, width, height);
    let store = Store::at(&root.parent().unwrap().join(format!("preferences-{width}")));
    h.update(|app, _, _| app.explorer.configure(store.clone(), &store.layout()));
    h.choose(root);
    h.key("cmd-alt-t");
    h.update(|app, w, cx| {
        assert!(app.tasks.shown && app.tasks.focus.is_focused(w));
        app.explorer.shown = false;
        cx.notify();
    });
    h.draw();
    h
}

pub(super) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Checkout");
    fs::create_dir_all(root.join("Tasks")).unwrap();
    let source = root.join("Tasks/Walkthrough.md");
    let original = "---\ntype: task\ntask-title: Record a checkout walkthrough\ntags: [checkout-release, docs]\ntask-priority: medium\n---\nRecord one continuous example from tapping Pay through a dropped response to a recovered receipt.\n\n- [ ] Show the retry\n- [ ] Verify the receipt\n- [ ] Publish";
    fs::write(&source, original).unwrap();
    for project in ["iOS", "Web"] {
        fs::write(root.join(format!("Tasks/{project}.md")), format!(
            "---\ntype: task\ntask-title: Review the receipt screen\ntask-project: {project}\ntask-stage: review\n---\n"
        )).unwrap();
    }
    let target = root.join("Tasks/iOS.md");
    let mut h = board(&root, output.clone(), 1500., 854.);
    new_task(&mut h);
    h.capture("actions-create.png");
    keys(&mut h, "tab tab tab tab tab space");
    h.capture("actions-options.png");
    keys(&mut h, "tab tab tab space tab space");
    h.capture("actions-dependencies.png");
    keys(&mut h, "escape escape");
    assert!(
        !fs::read_to_string(&target)
            .unwrap()
            .contains("obim-task-id")
    );
    keys(&mut h, "home e");
    h.capture("dependency-editor.png");
    keys(&mut h, "tab tab tab tab space tab space");
    h.capture("dependency-picker.png");
    keys(&mut h, "i o s");
    let option = h.update(|app, _, _| app.tasks.prerequisite_choice_bounds());
    assert!(option.size.height >= px(42.));
    click_at(&mut h, option.center());
    h.capture("dependency-selected.png");
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    assert!(
        !fs::read_to_string(&target)
            .unwrap()
            .contains("obim-task-id")
    );
    h.key("cmd-enter");
    let linked = fs::read_to_string(&source).unwrap();
    assert!(linked.contains("task-depends-on:"), "{linked}");
    assert!(
        fs::read_to_string(&target)
            .unwrap()
            .contains("obim-task-id:")
    );
    assert!(
        !fs::read_to_string(root.join("Tasks/Web.md"))
            .unwrap()
            .contains("obim-task-id:")
    );
    h.advance(8100);
    h.capture("dependency-linked.png");
    h.update(|app, _, cx| app.appearance(Some(true), cx));
    h.capture("dependency-linked-dark.png");
    let row = lane_row(&mut h, Stage::Backlog, 0);
    click_at(&mut h, row.origin + point(px(85.), px(52.)));
    h.update(|app, _, _| assert_eq!(app.tasks.cursor.as_deref(), Some(Path::new("Tasks/iOS.md"))));
    h.capture("dependency-visit-dark.png");
    h.key("shift-f10");
    h.update(|app, _, _| assert!(app.tasks.menu_row("Blocks").is_some()));
    h.capture("dependency-reverse-dark.png");
    keys(&mut h, "escape cmd-enter escape");
    assert_eq!(fs::read_to_string(&source).unwrap(), linked);
    keys(&mut h, "shift-a r");
    h.update(|app, _, _| assert_eq!(app.tasks.insight_file_count(), 2));
    h.capture("dependency-ready-dark.png");

    let mut compact = board(&root, output.clone(), 390., 558.);
    compact.update(|app, w, cx| {
        app.appearance(Some(true), cx);
        app.change_zoom(1.5, w, cx);
    });
    new_task(&mut compact);
    compact.capture("actions-compact-150-dark.png");
    let scroll = compact.update(|app, _, _| app.tasks.task_form_scroll());
    assert!(
        scroll.max_offset().y < px(1.),
        "basic form clipped: {:?}",
        scroll.max_offset()
    );
    keys(&mut compact, "tab tab tab tab tab space tab tab tab space");
    compact.capture("actions-expanded-150-dark.png");
    assert!(scroll.offset().y < px(0.), "{:?}", scroll.offset());
    keys(&mut compact, "tab space");
    compact.capture("actions-picker-150-dark.png");
    keys(&mut compact, "w e b enter");
    compact.capture("actions-linked-150-dark.png");
    assert!(
        (scroll.offset().y + scroll.max_offset().y).abs() < px(1.),
        "new link hidden below the viewport: {:?} of {:?}",
        scroll.offset(),
        scroll.max_offset(),
    );
    compact.key("cmd-enter");
    assert!(
        fs::read_to_string(root.join("Tasks/Share release notes.md"))
            .unwrap()
            .contains("task-depends-on:")
    );
    compact.update(|app, w, cx| app.change_zoom(1., w, cx));
    println!(
        "Passed Actions capture, optional dependencies, guarded pointer selection, project return, completion and 150% keyboard capture."
    );
}
