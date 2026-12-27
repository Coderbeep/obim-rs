//! Exercise actual pointer and keyboard dispatch, with a private fixture.
//! The fake replaces the entire transport, including address resolution.
use super::{
    Action, Status, Tab,
    simulated::{Fake, image, page},
};
use crate::standalone::explorer::check::Check;
use std::{fs, path::PathBuf, sync::Arc};

const SOURCE: &str = "# Field links\n\n[Weather forecast](https://example.org/forecast)\n\n[Star charts](//example.org/sky)\n\n[Notebook](Field.md)\n";

pub(in super::super) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("Sources.md"), SOURCE).unwrap();
    fs::write(root.join("Field.md"), "Field book").unwrap();
    let mut host = Check::new(output, 1320., 790.);
    let fake = Arc::new(Fake::default());
    host.update(|app, _, _| app.inspector.web.transport = fake.clone());
    host.choose(&root);
    host.row("Sources.md");
    host.key("ctrl-cmd-i");
    host.key("right");
    host.key("right");
    host.update(|app, _, _| {
        assert_eq!(app.inspector.settings.tab, Tab::Links);
        assert_eq!(app.inspector.panel().rows.items.len(), 3);
    });
    host.hover(1038., 147.);
    host.draw();
    host.click(1150., 107.);
    let selection = host.update(|app, _, cx| {
        let range = app.editor.read(cx).input.range();
        assert_eq!(range.start, SOURCE.find("[Weather forecast]").unwrap());
        range
    });
    assert!(fake.resolved.lock().unwrap().is_empty());
    assert_eq!(fake.len(), 0);

    fake.push(page("<meta property='og:image' content='/sky.png'>"));
    fake.push(image());
    host.click(1038., 107.);
    host.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).input.range(), selection);
        assert!(matches!(
            app.inspector.web.entries[&0].status,
            Status::Loaded(_)
        ));
        assert!(!app.changed(cx));
    });
    assert_eq!(fake.len(), 2);
    host.click(1038., 107.);
    assert_eq!(fake.len(), 2);

    host.key("ctrl-cmd-i");
    host.key("home");
    host.key("down");
    host.key("p");
    host.update(|app, _, _| {
        assert!(matches!(
            app.inspector.web.entries[&1].status,
            Status::Failed
        ))
    });
    assert_eq!(fake.len(), 3);
    host.capture("inspector-website-preview.png");
    fake.push(page(""));
    fake.push(image());
    host.key("p");
    assert_eq!(fake.len(), 5);
    host.key("end");
    host.key("p");
    assert_eq!(fake.len(), 5);
    host.key("tab");
    host.update(|app, _, _| assert!(app.inspector.web.entries.is_empty()));

    host.key("shift-tab");
    host.update(|app, w, cx| {
        let target = app.inspector.target(0).unwrap();
        assert_eq!(target.tab, Tab::Links);
        app.inspector_action(target, Action::Preview, w, cx);
        let entry = &app.inspector.web.entries[&0];
        let Status::Loading(job) = &entry.status else {
            panic!("missing pending thumbnail")
        };
        let request = job.request.clone();
        let id = entry.id;
        app.inspector_action(target, Action::Preview, w, cx);
        assert_eq!(app.inspector.web.entries[&0].id, id);
        app.editor.update(cx, |editor, cx| {
            editor.input.replace(None, "Changed ").unwrap();
            cx.notify();
        });
        app.prepare_inspector(w, cx);
        assert!(request.stopped());
        assert!(app.inspector.web.entries.is_empty());
        app.inspector_action(target, Action::Preview, w, cx);
        assert!(app.inspector.web.entries.is_empty());
    });
    host.draw();
    assert_eq!(fake.len(), 5);
    host.update(|app, w, cx| {
        let target = app.inspector.target(0).unwrap();
        app.inspector_action(target, Action::Preview, w, cx);
        let Status::Loading(job) = &app.inspector.web.entries[&0].status else {
            panic!("missing pending thumbnail");
        };
        let request = job.request.clone();
        let other = crate::standalone::Document::load(&root.join("Field.md"), false).unwrap();
        app.add_tab(other, true, w, cx);
        app.prepare_inspector(w, cx);
        assert!(request.stopped());
        assert!(app.inspector.web.entries.is_empty());
        app.inspector_action(target, Action::Preview, w, cx);
        assert!(app.inspector.web.entries.is_empty());
    });
    host.draw();
    assert_eq!(fake.len(), 5);
}
