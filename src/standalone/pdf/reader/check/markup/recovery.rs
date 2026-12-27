use super::{
    Action, Check, PDF, Tool, action, comment, drag_heading, fixture, fs, page, picker, settle,
    text,
};
use crate::standalone::explorer::Store;
use gpui::Focusable;
use std::path::{Path, PathBuf};

fn launch(root: &Path, store: &Store) -> Check {
    let mut h = Check::new(None, 1230., 806.);
    h.update(|app, _, _| app.explorer.store = store.clone());
    h.choose(root);
    h.draw();
    settle(&mut h);
    h
}

fn resume(h: &mut Check, text: &str, stale: bool) {
    h.draw();
    h.update(|app, w, cx| {
        let id = app.editor.entity_id();
        let reader = &app.pdf.readers[&id];
        let picker = reader.picker.as_ref().expect("recovered picker");
        assert!(picker.recovered());
        assert!(picker.bounds.get().size.width > gpui::px(80.));
        assert_eq!(picker.stale, stale);
        assert_eq!(reader.editable(), !stale);
        let field = reader.comment().unwrap();
        assert_eq!(field.read(cx).input.text(), text);
        assert!(app.pdf.draft(id, cx).is_some());
        w.focus(&field.focus_handle(cx), cx);
    });
}

fn fixture_with_comment() -> (tempfile::TempDir, PathBuf, Store) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("notes");
    fs::create_dir(&root).unwrap();
    let store = Store::at(&dir.path().join("config"));
    let bytes = fixture::document("A clear night", 4, false);
    fs::write(root.join(PDF), &bytes).unwrap();
    let mut h = launch(&root, &store);
    h.row(PDF);
    page(&mut h, 1);
    drag_heading(&mut h);
    action(&mut h, Action::Markup(Tool::Comment));
    comment(&mut h, "First comment");
    h.advance(400);
    // Let the first checkpoint settle. Subsequent text and pending color
    // must independently schedule another checkpoint without any navigation.
    comment(&mut h, "Look north 🌙\nOn a clear night");
    h.advance(400);
    action(&mut h, Action::Markup(Tool::Color(3)));
    h.advance(400);
    assert_eq!(fs::read(root.join(PDF)).unwrap(), bytes);
    (dir, root, store)
}

#[test]
fn interrupted_selection_and_existing_highlight_comments_save_only_on_request() {
    let (_dir, root, store) = fixture_with_comment();
    let bytes = fs::read(root.join(PDF)).unwrap();
    let mut h = launch(&root, &store);
    resume(&mut h, "Look north 🌙\nOn a clear night", false);
    picker(&mut h, |p| assert_eq!(p.color, Some(3)));
    assert_eq!(fs::read(root.join(PDF)).unwrap(), bytes);
    h.key("cmd-enter");
    settle(&mut h);
    let id = picker(&mut h, |p| {
        let hit = p.hit().expect("saved highlight");
        assert_eq!(hit.comment, "Look north 🌙\nOn a clear night");
        assert_eq!(hit.color, 3);
        hit.id
    });
    let updated = fs::read(root.join(PDF)).unwrap();
    assert!(updated.starts_with(&bytes) && updated.len() > bytes.len());
    assert_eq!(
        fs::read_dir(store.recovery_dir().unwrap()).unwrap().count(),
        0
    );

    action(&mut h, Action::Markup(Tool::Comment));
    comment(&mut h, "New observation");
    h.advance(400);
    drop(h);
    let mut h = launch(&root, &store);
    resume(&mut h, "New observation", false);
    picker(&mut h, |p| {
        assert_eq!(p.hit().unwrap().id, id);
        assert_eq!(p.hit().unwrap().comment, "Look north 🌙\nOn a clear night");
    });
    assert_eq!(fs::read(root.join(PDF)).unwrap(), updated);
    h.key("cmd-enter");
    settle(&mut h);
    picker(&mut h, |p| {
        assert_eq!(p.hit().unwrap().id, id);
        assert_eq!(p.hit().unwrap().comment, "New observation");
    });
    assert_eq!(
        fs::read_dir(store.recovery_dir().unwrap()).unwrap().count(),
        0
    );
    // Clearing an existing comment is a draft even with zero text bytes.
    action(&mut h, Action::Markup(Tool::Comment));
    h.key("cmd-a");
    h.key("backspace");
    h.advance(400);
    drop(h);
    let mut h = launch(&root, &store);
    resume(&mut h, "", false);
    h.key("escape");
    action(&mut h, Action::Markup(Tool::Comment));
    action(&mut h, Action::Markup(Tool::Color(1)));
    h.advance(400);
    drop(h);
    let mut h = launch(&root, &store);
    resume(&mut h, "New observation", false);
    picker(&mut h, |p| assert_eq!(p.color, Some(1)));
    h.key("escape");
    drop(h);
    let mut h = launch(&root, &store);
    h.update(|app, _, cx| assert!(!app.any_dirty(cx)));
}

#[test]
fn changed_or_unreadable_pdf_keeps_a_visible_copy_only_comment_until_cancel() {
    for replacement in [
        fixture::document("Different", 1, false),
        b"%PDF-1.6\ninvalid".to_vec(),
    ] {
        let (_dir, root, store) = fixture_with_comment();
        fs::write(root.join(PDF), &replacement).unwrap();
        for _ in 0..2 {
            let mut h = launch(&root, &store);
            resume(&mut h, "Look north 🌙\nOn a clear night", true);
            h.key("cmd-enter");
            settle(&mut h);
            h.key("cmd-a");
            h.key("cmd-c");
            assert_eq!(text(&mut h), "Look north 🌙\nOn a clear night");
            h.advance(400);
            assert_eq!(fs::read(root.join(PDF)).unwrap(), replacement);
        }
        let mut h = launch(&root, &store);
        resume(&mut h, "Look north 🌙\nOn a clear night", true);
        h.key("escape");
        assert_eq!(
            fs::read_dir(store.recovery_dir().unwrap()).unwrap().count(),
            0
        );
        drop(h);
        let mut h = launch(&root, &store);
        h.update(|app, _, cx| assert!(!app.any_dirty(cx)));
    }
}
