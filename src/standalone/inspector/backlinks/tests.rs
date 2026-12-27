//! Stop before the executor drains. A settled-state assertion alone misses
//! the one-frame loading message between two otherwise correct pages.
use super::{AppView, Folder};
use crate::standalone::explorer::check::Check;
use gpui::{Context, Window};
use std::{fs, path::Path, sync::Arc};

fn workspace() -> (tempfile::TempDir, Check) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (name, body) in [
        ("A.md", "See [[B]]."),
        ("B.md", "First [[A]]."),
        ("C.md", "Second [[A]]."),
    ] {
        fs::write(root.join(name), body).unwrap();
    }
    let mut h = Check::new(None, 1160., 660.);
    h.choose(&root);
    h.row("A.md");
    h.update(|app, w, cx| app.show_backlinks(w, cx));
    h.draw();
    h.advance(125);
    h.update(|app, _, _| assert_eq!(app.backlink_page().unwrap().len(), 2));
    (dir, h)
}

fn open_b(app: &mut AppView, w: &mut Window, cx: &mut Context<AppView>) {
    let note = app
        .explorer
        .folder
        .as_ref()
        .unwrap()
        .read_note(Path::new("B.md"))
        .unwrap();
    app.add_tab(note, true, w, cx);
    app.prepare_inspector(w, cx);
}

fn inert(app: &mut AppView, shown: &Arc<[usize]>, w: &mut Window, cx: &mut Context<AppView>) {
    let frame = app
        .inspector
        .backlinks
        .page()
        .expect("retain the visible list");
    assert!(Arc::ptr_eq(&frame.shown, shown));
    assert_eq!(frame.scroll.item_count(), shown.len());
    assert!(app.backlink_page().is_none());
    app.visit_backlink(shown, 0, false, w, cx);
    assert!(app.tabs.navigating.is_empty());
}

#[test]
fn backlinks_direction_switch_reuses_only_current_rows_and_retires_old_clicks() {
    let (_dir, mut h) = workspace();
    h.key("/");
    h.key("f");
    let (filtered, rows) = h.update(|app, _, _| {
        let page = app.inspector.backlinks.page().unwrap();
        assert_eq!(page.shown.len(), 1);
        (page.shown.clone(), page.rows.clone())
    });
    h.update(|app, w, cx| {
        app.set_link_direction(false, w, cx);
        app.prepare_inspector(w, cx);
        assert!(app.backlink_field().is_none());
        assert!(app.backlink_page().is_none());
        assert_eq!(app.inspector.backlinks.page().unwrap().shown.len(), 2);

        // Switching back must have a complete, unfiltered list even before
        // the executor has a chance to run another background search.
        app.set_link_direction(true, w, cx);
        app.prepare_inspector(w, cx);
        assert_eq!(app.backlink_page().unwrap().len(), 2);
        let page = app.inspector.backlinks.page().unwrap();
        assert!(Arc::ptr_eq(&page.rows, &rows));
        app.visit_backlink(&filtered, 0, false, w, cx);
        assert!(app.tabs.navigating.is_empty());

        // The inactive direction may reuse the current note's count only.
        app.set_link_direction(false, w, cx);
        open_b(app, w, cx);
        assert!(app.inspector.backlinks.list.is_none());
        app.set_link_direction(true, w, cx);
        app.prepare_inspector(w, cx);
        assert!(app.inspector.backlinks.page().is_none());
    });
    h.draw();
    h.advance(125);
    h.update(|app, _, _| {
        assert_eq!(app.backlink_page().unwrap().len(), 1);
        assert_eq!(
            app.inspector.backlinks.page().unwrap().rows[0]
                .note
                .as_ref(),
            Path::new("A.md")
        );
    });
}

#[test]
fn backlinks_direction_switch_drops_a_changed_source_while_outgoing_is_visible() {
    let (_dir, mut h) = workspace();
    let source = h.update(|app, w, cx| {
        let a = app.editor.entity_id();
        open_b(app, w, cx);
        let b = app.editor.entity_id();
        app.select_tab(a, true, w, cx);
        app.show_backlinks(w, cx);
        b
    });
    h.draw();
    h.advance(125);
    h.key("b");
    h.update(|app, w, cx| {
        assert!(!app.inspector.backlinks.incoming);
        assert_eq!(app.inspector.backlinks.page().unwrap().shown.len(), 2);
        app.tab_editor(source).update(cx, |editor, cx| {
            editor.input.replace(None, "Changed ").unwrap();
            cx.notify();
        });
        app.prepare_inspector(w, cx);
        assert!(app.inspector.backlinks.list.is_none());
        app.set_link_direction(true, w, cx);
        app.prepare_inspector(w, cx);
        assert!(app.backlink_page().is_none());
    });
    h.draw();
    h.advance(125);
    h.update(|app, _, _| {
        let page = app.inspector.backlinks.page().unwrap();
        assert!(page.rows[0].excerpt.contains("Changed"));
    });
}

#[test]
fn backlinks_switch_without_an_intermediate_loading_page_or_a_stale_jump() {
    let (_dir, mut h) = workspace();
    let stale = h.update(|app, w, cx| {
        let a = app.editor.entity_id();
        let stale = app.backlink_page().unwrap().clone();
        open_b(app, w, cx);
        inert(app, &stale, w, cx);
        let b = app.editor.entity_id();
        for id in [a, b] {
            app.select_tab(id, true, w, cx);
            app.prepare_inspector(w, cx);
            inert(app, &stale, w, cx);
        }
        stale
    });
    h.draw();
    h.advance(200);
    h.update(|app, w, cx| {
        let page = app.inspector.backlinks.page().unwrap();
        assert_eq!(page.shown.len(), 1);
        assert_eq!(page.rows[0].note.as_ref(), Path::new("A.md"));
        let current = app.backlink_page().unwrap().clone();
        assert!(!Arc::ptr_eq(&current, &stale));
        app.visit_backlink(&stale, 0, false, w, cx);
        assert!(app.tabs.navigating.is_empty());
        // Unchanged redraws do not start a new projection.
        app.prepare_inspector(w, cx);
        assert!(Arc::ptr_eq(&current, app.backlink_page().unwrap()));
    });
}

#[test]
fn backlinks_filter_and_source_edits_keep_their_last_complete_page() {
    let (_dir, mut h) = workspace();
    let source = h.update(|app, w, cx| {
        let a = app.editor.entity_id();
        open_b(app, w, cx);
        let b = app.editor.entity_id();
        app.select_tab(a, true, w, cx);
        app.show_backlinks(w, cx);
        b
    });
    h.draw();
    h.advance(125);
    h.key("/");
    let all = h.update(|app, _, _| app.backlink_page().unwrap().clone());
    h.queue_key("f");
    h.update(|app, w, cx| inert(app, &all, w, cx));
    h.draw();
    let first = h.update(|app, _, _| app.backlink_page().unwrap().clone());
    assert_eq!(first.len(), 1);
    h.queue_key("i");
    h.update(|app, w, cx| {
        inert(app, &first, w, cx);
        let page = app.inspector.backlinks.page().unwrap();
        assert_eq!(page.pattern.as_ref().unwrap().as_str(), "f");
    });
    h.draw();
    let filtered = h.update(|app, w, cx| {
        let filtered = app.backlink_page().unwrap().clone();
        assert_eq!(filtered.len(), 1);
        app.tab_editor(source).update(cx, |editor, cx| {
            editor.input.replace(None, "Changed ").unwrap();
            cx.notify();
        });
        app.prepare_inspector(w, cx);
        inert(app, &filtered, w, cx);
        filtered
    });
    h.advance(50);
    h.update(|app, w, cx| inert(app, &filtered, w, cx));
    h.advance(100);
    h.update(|app, _, _| {
        let page = app.inspector.backlinks.page().unwrap();
        assert_eq!(app.backlink_page().unwrap().len(), 1);
        assert!(page.rows[page.shown[0]].excerpt.contains("Changed"));
        assert_eq!(page.pattern.as_ref().unwrap().as_str(), "fi");
    });
}

#[test]
fn backlinks_retire_a_slow_switch_and_never_reuse_a_page_across_workspaces() {
    let (dir, mut h) = workspace();
    h.update(|app, w, cx| {
        let stale = app.backlink_page().unwrap().clone();
        open_b(app, w, cx);
        // Keep the worker parked so only the progress timer can publish.
        let list = app.inspector.backlinks.list.as_mut().unwrap();
        list.scan = Some(cx.background_executor().spawn(std::future::pending()));
        inert(app, &stale, w, cx);
    });
    h.draw();
    h.advance(160);
    h.update(|app, w, cx| {
        assert!(app.inspector.backlinks.page().is_none());
        app.refresh_files(w, cx);
        app.prepare_inspector(w, cx);
    });
    h.draw();
    h.update(|app, w, cx| {
        assert_eq!(app.backlink_page().unwrap().len(), 1);
        // Even reopening the same pathname creates a different owner.
        app.explorer.folder = Some(Arc::new(Folder::open(dir.path()).unwrap()));
        app.refresh_files(w, cx);
        app.prepare_inspector(w, cx);
        assert!(app.inspector.backlinks.page().is_none());
        assert!(app.backlink_page().is_none());
    });
}
