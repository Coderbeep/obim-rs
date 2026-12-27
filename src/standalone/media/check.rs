//! Virtual GPUI window with a private pasteboard. Exercise the pointer path
//! as well as keyboard controls on a real decoded vector image.
use super::*;
use explorer::check::Check;

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let data = include_bytes!("../../../tests/data/preview.svg");
    fs::write(root.join("Star chart.svg"), data).unwrap();
    fs::write(root.join("Archive.zip"), b"PK\0").unwrap();
    fs::write(root.join("Observations.md"), b"# Observations").unwrap();
    let mut t = Check::new(output.clone(), 1040., 650.);
    t.choose(&root);
    t.row("Star chart.svg");
    t.draw();
    t.capture("workspace-image.png");
    let ready = |app: &AppView| {
        let pane = &app.media.images[&app.editor.entity_id()];
        assert!(pane.picture.is_some(), "{:?}", pane.error);
        assert!(pane.bounds.get().size.width > px(100.));
        pane.expanded
    };
    assert!(!t.update(|app, _, _| ready(app)));
    let at = t.update(|app, _, _| {
        app.media.images[&app.editor.entity_id()]
            .bounds
            .get()
            .center()
    });
    t.context_click(at, false);
    t.update(|app, _, _| {
        for label in [
            "Copy image",
            "Open in default app",
            "Show in Finder",
            "Save a copy",
        ] {
            app.tabs.menu_bounds(label);
        }
    });
    t.key("escape");
    t.click(661., 330.);
    assert!(t.update(|app, _, _| ready(app)));
    t.key("1");
    t.draw();
    t.drag(point(px(430.), px(305.)), point(px(600.), px(300.)));
    t.update(|app, _, cx| {
        let pane = &app.media.images[&app.editor.entity_id()];
        let bounds = pane.bounds.get();
        let layout = pane.view.layout(pane.dimensions(), bounds);
        assert!(layout.center().x > bounds.center().x);
        assert_eq!(layout.center().y, bounds.center().y);
        app.appearance(Some(true), cx);
    });
    t.capture("workspace-image-full.png");
    t.key("shift-f10");
    t.update(|app, _, _| assert!(app.tabs.menu_open()));
    t.key("escape");
    t.update(|app, w, cx| {
        assert!(!app.tabs.menu_open() && ready(app));
        assert!(app.editor.read(cx).has_focus(w));
    });
    let zoom = t.update(|app, _, _| app.zoom);
    t.key("cmd-0");
    assert!(t.update(|app, _, _| app.media.images[&app.editor.entity_id()].view.is_fit()));
    t.key("cmd-=");
    assert!(!t.update(|app, _, _| app.media.images[&app.editor.entity_id()].view.is_fit()));
    assert_eq!(t.update(|app, _, _| app.zoom), zoom);
    t.context_click(point(px(545.), px(300.)), false);
    t.capture("workspace-image-actions.png");
    let at = t.update(|app, _, _| app.tabs.menu_bounds("Copy image").center());
    t.click(at.x.into(), at.y.into());
    t.update(|app, _, cx| {
        assert!(!app.tabs.menu_open() && ready(app));
        assert_eq!(
            app.media.images[&app.editor.entity_id()].message,
            Some("Image copied")
        );
        let clip = cx.read_from_clipboard().unwrap();
        assert!(matches!(
            clip.entries.as_slice(),
            [ClipboardEntry::Image(_)]
        ));
    });
    t.key("cmd-c");
    t.update(|_, _, cx| {
        let clip = cx.read_from_clipboard().unwrap();
        let [ClipboardEntry::Image(img)] = clip.entries.as_slice() else {
            panic!("no PNG")
        };
        let image = ::image::load_from_memory(&img.bytes).unwrap();
        assert_eq!((image.width(), image.height()), (1160, 276));
    });
    t.key("escape");
    assert!(!t.update(|app, _, _| ready(app)));
    t.row("Archive.zip");
    t.capture("workspace-unsupported.png");
    t.key("cmd-alt-left");
    t.draw();
    assert!(!t.update(|app, _, _| ready(app)));
    let mut compact = Check::new(output, 386., 352.);
    compact.choose(&root);
    compact.update(|app, w, cx| {
        app.explorer.shown = false;
        app.request_note(Arc::from(Path::new("Star chart.svg")), true, w, cx)
    });
    compact.draw();
    compact.draw();
    compact.key("enter");
    compact.capture("workspace-image-compact.png");
    assert!(compact.update(|app, _, _| ready(app)));
    assert_eq!(fs::read(root.join("Star chart.svg")).unwrap(), data);
}
