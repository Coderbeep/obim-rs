//! Use separate windows and preferences, and only the on-disk session to
//! carry state between them.
mod autosave;
mod backlinks;
mod backup;
mod canvas;
mod chrome;
mod command_center;
mod daily;
mod external;
mod focus;
mod header;
mod json;
mod media;
mod navigation;
mod obim;
mod pdf;
mod recovery;
mod settings;
mod shared;
mod switching;
mod task_board;
mod task_location;
mod zoom;
use super::*;
use crate::standalone::{
    EditorMode,
    explorer::{CreationFolder, Store},
};
use obim_native_editor::{Selection, SelectionSet};
use std::time::Duration;

impl Host {
    fn search_shortcuts(&mut self) {
        self.update(|_, w, cx| {
            w.dispatch_action(Box::new(crate::standalone::menus::SearchShortcuts), cx)
        });
        self.draw();
        self.update(|app, _, _| assert!(app.chrome.sheet_open() && !app.chrome.shortcut_card));
    }

    pub(in crate::standalone::explorer::tests) fn restart(dir: &Path, store: &Store) -> Self {
        let mut host = Self::new();
        host.update(|app, w, cx| {
            app.explorer.configure(store.clone(), &store.layout());
            app.explorer.live = false;
            app.load_preferences(store, w, cx);
            app.choose_folder(dir.to_path_buf(), w, cx);
        });
        host.draw();
        host.draw();
        host
    }
    pub(in crate::standalone::explorer::tests) fn persist(&mut self) {
        self.draw();
        self.cx.dispatcher.advance_clock(Duration::from_millis(400));
        self.draw();
    }
    fn quit(&mut self) {
        self.cx.simulate_keystrokes(self.window.into(), "cmd-q");
        self.cx.run_until_parked();
    }
}

fn session_file(config: &Path, root: &Path) -> PathBuf {
    config.join(Store::workspace_name(Some(&Folder::open(root).unwrap())))
}

#[test]
fn quick_open_pdf_and_note_share_navigation_after_reopen_and_restart() {
    use crate::standalone::pdf::{Action, SidePanel, fixture};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("config"));
    let note = put(&root, "Log.md", "Field notes about the atlas");
    let book = root.join("Atlas.pdf");
    let bytes = fixture::document("Sky atlas", 3, false);
    fs::write(&book, &bytes).unwrap();

    let mut h = Host::restart(&root, &store);
    h.open("Log.md");
    h.keys("ctrl-cmd-/ cmd-end shift-left");
    let selection = h.update(|app, _, cx| app.editor.read(cx).input.range());
    assert_eq!(&h.text()[selection.clone()], "s");
    h.keys("cmd-p a t l a s");
    h.search_delay();
    assert!(h.matches().iter().any(|name| name == "Log.md"));
    h.keys("shift-tab");
    assert_eq!(h.matches(), ["Atlas.pdf"]);
    h.keys("enter");
    h.update(|app, w, cx| {
        let id = app.editor.entity_id();
        app.pdf_action(id, Action::Highlights, w, cx);
        app.pdf_jump(id, 1, cx);
    });
    h.draw();
    h.keys("cmd-w");
    h.keys("cmd-alt-shift-t");
    let check_reader = |h: &mut Host| {
        h.update(|app, _, _| {
            let position = app.file.pdf.as_ref().unwrap().position;
            assert_eq!(position.page, 1);
            assert_eq!(position.sidebar, Some(SidePanel::Highlights));
        });
    };
    check_reader(&mut h);
    h.keys("cmd-alt-left");
    h.update(|app, w, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(editor.mode(), EditorMode::Source);
        assert_eq!(editor.input.range(), selection);
    });
    h.persist();
    drop(h);

    let mut h = Host::restart(&root, &store);
    assert_eq!(h.text(), fs::read_to_string(note).unwrap());
    h.keys("cmd-alt-right");
    check_reader(&mut h);
    assert_eq!(fs::read(book).unwrap(), bytes);
}

#[test]
fn restores_saved_order_focus_mode_selection_and_scroll_from_disk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let config = dir.path().join("prefs");
    let store = Store::at(&config);
    let note = put(&root, "A.md", &"Star chart and notes\n".repeat(240));
    put(&root, "folder/B.markdown", "# Alpha\n");
    put(&root, "C.md", "Third");
    let mut host = Host::restart(&root, &store);
    host.open("A.md");
    host.keys("ctrl-cmd-/");
    let set = SelectionSet::new(vec![Selection::range(12, 5), Selection::caret(27)], 1).unwrap();
    host.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let rev = e.input.session.snapshot().revision;
            e.input.session.select_many(rev, set.clone()).unwrap();
            e.restore_scroll_position(121, 3.);
            cx.notify();
        })
    });
    host.draw();
    host.keys("ctrl-cmd-r");
    host.update(|app, _, cx| {
        let e = app.editor.read(cx);
        assert!(e.input.session.is_read_only());
        assert_eq!(
            e.scroll_position().0,
            121,
            "read-only toggle should preserve scroll"
        );
    });
    host.another("folder/B.markdown");
    host.another("C.md");
    host.keys("ctrl-shift-tab");
    host.tabs(&["A.md", "B.markdown", "C.md"]);
    assert_eq!(host.text(), "# Alpha\n");
    host.quit();
    assert!(!host.cx.has_pending_prompt());
    drop(host);
    let data = fs::read_to_string(session_file(&config, &root)).unwrap();
    assert!(data.contains("folder/B.markdown") && !data.contains("Star chart"));
    assert!(!data.contains(root.to_str().unwrap()));
    fs::write(&note, "Star chart and notes\n".repeat(245)).unwrap();
    let mut restored = Host::restart(&root, &store);
    restored.tabs(&["A.md", "B.markdown", "C.md"]);
    assert_eq!(restored.current().unwrap(), Path::new("folder/B.markdown"));
    restored.keys("ctrl-shift-tab");
    restored.update(|app, w, cx| {
        let e = app.editor.read(cx);
        assert!(e.has_focus(w));
        assert_eq!(e.mode(), EditorMode::Source);
        assert!(e.input.session.is_read_only());
        assert_eq!(e.input.session.selections(), &set);
        assert_eq!(e.scroll_position().0, 121);
        assert_eq!(e.input.text(), fs::read_to_string(note).unwrap());
        assert!(!app.any_dirty(cx));
    });
    restored.keys("cmd-w cmd-w cmd-w");
    restored.quit();
    drop(restored);
    Host::restart(&root, &store).tabs(&["Untitled.md"]);
}

#[test]
fn pending_saves_are_flushed_on_quit_without_recovering_discarded_text_or_prompt_focus() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let config = dir.path().join("prefs");
    let store = Store::at(&config);
    store.save_autosave(false).unwrap();
    let a = put(&root, "A.md", "left");
    let b = put(&root, "B.md", "right");
    let mut host = Host::restart(&root, &store);
    host.open("A.md");
    host.keys("s e c r e t");
    host.another("B.md");
    host.keys("e d i t");
    host.persist();
    let path = session_file(&config, &root);
    let data = fs::read_to_string(&path).unwrap();
    assert!(!data.contains("secret") && !data.contains("left") && !data.contains("right"));
    assert!(
        !data.contains("anchors"),
        "never fingerprint an unsaved draft"
    );
    host.quit();
    host.answer("Save");
    assert_eq!(host.text(), "secretleft");
    host.cx.simulate_prompt_answer("Discard");
    host.cx.run_until_parked();
    drop(host);
    assert_eq!(fs::read_to_string(&a).unwrap(), "left");
    assert_eq!(fs::read_to_string(&b).unwrap(), "editright");
    let mut next = Host::restart(&root, &store);
    next.tabs(&["A.md", "B.md"]);
    assert_eq!(next.text(), "editright");
    next.keys("ctrl-tab");
    assert_eq!(next.text(), "left");
    next.keys("cmd-t x");
    next.persist();
    drop(next);
    let mut last = Host::restart(&root, &store);
    last.tabs(&["A.md", "Untitled.md", "B.md"]);
    assert_eq!(last.text(), "x");
}

#[test]
fn missing_replaced_duplicate_and_invalid_files_never_replace_a_healthy_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let config = dir.path().join("prefs");
    let store = Store::at(&config);
    let note = put(&root, "A.md", "abcdef");
    let link = put(&root, "B.md", "b");
    let gone = put(&root, "C.md", "c");
    put(&root, "folder/D.md", "d");
    let mut host = Host::restart(&root, &store);
    host.open("A.md");
    host.keys("right right");
    for file in ["B.md", "C.md", "folder/D.md"] {
        host.another(file);
    }
    host.quit();
    drop(host);
    let outside = put(dir.path(), "Outside.md", "outside");
    fs::remove_file(link.clone()).unwrap();
    symlink(&outside, &link).unwrap();
    fs::remove_file(gone).unwrap();
    fs::rename(root.join("folder"), root.join("old")).unwrap();
    symlink("old", root.join("folder")).unwrap();
    fs::write(&note, "①").unwrap();
    let path = session_file(&config, &root);
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let list = data["panes"][0]["tabs"].as_array_mut().unwrap();
    list.push(list[0].clone());
    for name in [
        "../Outside.md",
        outside.to_str().unwrap(),
        "empty.json",
        ".private.md",
    ] {
        list.push(serde_json::json!({"path":name}));
    }
    data["active"] = serde_json::json!(44);
    data["panes"][0]["share"] = serde_json::json!(-1);
    fs::write(&path, data.to_string()).unwrap();
    let mut next = Host::restart(&root, &store);
    next.tabs(&["A.md"]);
    assert_eq!(next.text(), "①");
    next.keys("x");
    assert_eq!(next.text(), "x①");
    drop(next);
    for broken in [
        "{bad",
        r#"{"version":123,"panes":[],"board":false,"active":0,"showing_board":false}"#,
    ] {
        fs::write(&path, broken).unwrap();
        let mut idle = Host::restart(&root, &store);
        idle.tabs(&["Untitled.md"]);
        idle.persist();
        idle.quit();
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);
    }
    assert_eq!(fs::read_to_string(outside).unwrap(), "outside");
}

#[test]
fn startup_restore_loses_to_typing_an_explicit_open_or_a_new_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let other = dir.path().join("other");
    let store = Store::at(&dir.path().join("prefs"));
    put(&root, "A.md", "from storage");
    put(&root, "B.md", "from request");
    put(&other, "A.md", "other folder");
    let mut host = Host::restart(&root, &store);
    host.open("A.md");
    host.quit();
    drop(host);
    for kind in 0..4 {
        let mut next = Host::new();
        next.update(|app, w, cx| {
            app.explorer.store = store.clone();
            app.explorer.folder = Some(Arc::new(Folder::open(&root).unwrap()));
            let token = app.launch_token(cx).unwrap();
            app.restore_workspace(token, w, cx);
            match kind {
                0 => app.editor.update(cx, |e, cx| {
                    e.input.replace(None, "start typing").unwrap();
                    cx.notify()
                }),
                1 => app.request_note(Arc::from(Path::new("B.md")), true, w, cx),
                2 => app.choose_folder(other.clone(), w, cx),
                _ => app.new_tab(w, cx),
            }
        });
        next.draw();
        match kind {
            0 => assert_eq!(next.text(), "start typing"),
            1 => assert_eq!(next.text(), "from request"),
            2 => {
                assert_eq!(next.text(), "");
                assert_eq!(
                    next.update(|app, _, _| app.explorer.root().unwrap().to_owned()),
                    other.canonicalize().unwrap()
                );
            }
            _ => {
                next.tabs(&["Untitled.md", "Untitled.md"]);
                assert_eq!(next.update(|app, _, _| app.current_name()), "Untitled 2.md");
            }
        }
    }
}

#[test]
fn restore_keeps_board_full_width_and_rejects_replaced_folders() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    put(&root, "Note.md", "one");
    let mut host = Host::restart(&root, &store);
    host.open("Note.md");
    host.keys("cmd-alt-i cmd-alt-t");
    host.quit();
    drop(host);
    let mut next = Host::restart(&root, &store);
    next.update(|app, w, _| {
        assert!(app.tasks.shown && app.tabs.board && app.tasks.focus.is_focused(w));
        assert!(app.inspector.width().is_none());
    });
    next.keys("cmd-alt-t");
    assert_eq!(next.text(), "one");
    drop(next);
    fs::rename(&root, dir.path().join("previous notes")).unwrap();
    put(&root, "Note.md", "unrelated");
    assert!(store.layout().folder.is_none());
    let mut latest = Host::restart(&root, &store);
    latest.tabs(&["Untitled.md"]);
    assert!(!latest.update(|app, _, _| app.tasks.shown));
}

#[test]
fn independent_workspaces_keep_saved_external_tabs_without_following_replaced_parents() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    let store = Store::at(&dir.path().join("prefs"));
    put(&a, "Note.md", "A");
    put(&b, "Note.md", "B");
    let mut first = Host::restart(&a, &store);
    first.open("Note.md");
    first.choose(&b);
    first.another("Note.md");
    first.quit();
    drop(first);
    let mut second = Host::restart(&b, &store);
    second.tabs(&["Note.md", "Note.md"]);
    assert_eq!(second.text(), "B");
    second.keys("ctrl-tab");
    assert_eq!(second.text(), "A");
    drop(second);
    let mut single = Host::restart(&a, &store);
    single.tabs(&["Note.md"]);
    assert_eq!(single.text(), "A");
    drop(single);
    fs::rename(&a, dir.path().join("old")).unwrap();
    put(&a, "Note.md", "replacement");
    let mut last = Host::restart(&b, &store);
    last.tabs(&["Note.md"]);
    assert_eq!(last.text(), "B");
}

#[test]
fn a_standalone_launch_restores_saved_text_files_but_an_explicit_document_stays_separate() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("prefs");
    let store = Store::at(&config);
    let file = put(dir.path(), "Text.txt", "standalone");
    let open = |host: &mut Host| {
        host.update(|app, w, cx| {
            app.explorer.store = store.clone();
            app.tabs.persistence.standalone = true;
            app.restore_workspace(app.launch_token(cx).unwrap(), w, cx);
        });
        host.draw();
    };
    let mut host = Host::new();
    open(&mut host);
    host.update(|app, w, cx| app.present(Document::load(&file, false).unwrap(), None, true, w, cx));
    host.quit();
    drop(host);
    let path = config.join("workspace.json");
    let data = fs::read(&path).unwrap();
    let mut explicit = Host::new();
    explicit.update(|app, w, cx| {
        app.explorer.store = store.clone();
        app.present(Document::sample(), None, true, w, cx);
        app.flush_workspace(&app.workspace_focus(), cx);
    });
    assert_eq!(data, fs::read(&path).unwrap());
    drop(explicit);
    let mut next = Host::new();
    open(&mut next);
    assert_eq!(next.text(), "standalone");
    assert_eq!(
        next.update(|app, _, cx| app.editor.read(cx).mode()),
        EditorMode::PlainText
    );
}

use crate::standalone::tabs::Placement;

impl Host {
    fn split(&mut self, at: usize) {
        self.update(|app, w, cx| {
            let id = app.editor.entity_id();
            app.place_tab(id, Placement::Split(at), w, cx);
        });
        self.draw();
    }

    fn columns(&mut self, visible: &[&str], current: &str) {
        self.update(|app, _, _| {
            let mut ids = std::collections::HashSet::new();
            for p in &app.tabs.panes {
                assert!(p.tabs.contains(&p.active));
                assert!(p.tabs.iter().all(|&id| ids.insert(id)));
                assert!(p.share > 0. && p.share.is_finite());
            }
            assert_eq!(ids.len(), app.tabs.parked.len() + 1);
            let actual: Vec<_> = app
                .tabs
                .panes
                .iter()
                .map(|p| app.tab_file(p.active).name())
                .collect();
            assert_eq!(actual, visible);
            assert_eq!(app.file.name(), current);
        });
    }

    fn narrow(&mut self, width: f32) {
        self.cx
            .simulate_window_resize(self.window.into(), size(px(width), px(690.)));
        self.draw();
        self.draw();
    }
}

#[test]
fn restores_pane_widths_selected_tabs_and_focus_even_after_shrinking_and_quit_prompts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(false).unwrap();
    for name in ["A.md", "B.md", "C.md", "D.md"] {
        put(&root, name, name);
    }
    let mut before = Host::restart(&root, &store);
    before.narrow(1500.);
    before.open("A.md");
    before.another("B.md");
    before.another("C.md");
    before.split(1);
    before.another("D.md");
    before.keys("ctrl-shift-tab");
    before.columns(&["B.md", "C.md"], "C.md");
    before.update(|app, _, cx| {
        app.tabs.panes[0].share = 1.2;
        app.tabs.panes[1].share = 0.8;
        cx.notify();
    });
    before.draw();
    before.keys("x ctrl-tab y ctrl-tab z");
    before.columns(&["A.md", "D.md"], "A.md");
    before.narrow(330.);
    assert!(!before.update(|app, _, _| app.tabs.combined()));
    before.narrow(169.);
    assert!(!before.update(|app, _, _| app.tabs.combined()));
    before.narrow(168.);
    assert!(before.update(|app, _, _| app.tabs.combined()));
    before.keys("ctrl-tab ctrl-tab");
    before.columns(&["B.md", "C.md"], "C.md");
    before.quit();
    before.answer("Discard");
    before.answer("Discard");
    before.cx.simulate_prompt_answer("Discard");
    before.cx.run_until_parked();
    drop(before);
    let mut after = Host::restart(&root, &store);
    after.narrow(1500.);
    after.tabs(&["A.md", "B.md", "C.md", "D.md"]);
    after.columns(&["B.md", "C.md"], "C.md");
    assert_eq!(after.text(), "C.md");
    after.update(|app, _, cx| {
        assert!(!app.any_dirty(cx) && !app.tabs.combined());
        let w = |i: usize| f32::from(app.tabs.panes[i].bounds.get().size.width);
        assert!((w(0) / w(1) - 1.5).abs() < 0.01);
    });
    after.narrow(330.);
    after.keys("ctrl-tab ctrl-tab");
    after.columns(&["A.md", "D.md"], "A.md");
    after.narrow(1500.);
    after.columns(&["A.md", "D.md"], "A.md");
    after.keys("cmd-w");
    after.columns(&["B.md", "D.md"], "B.md");
    after.keys("cmd-w");
    after.columns(&["D.md"], "D.md");
    after.tabs(&["C.md", "D.md"]);
}

#[test]
fn close_other_tabs_and_save_apply_only_to_the_chosen_pane() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(false).unwrap();
    for name in ["A.md", "B.md", "C.md", "D.md"] {
        put(&root, name, name);
    }
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.another("B.md");
    h.another("C.md");
    h.split(1);
    h.keys("y");
    h.another("D.md");
    let keep = h.update(|app, _, _| app.tabs.panes[0].active);
    h.update(|app, w, cx| app.close_many(Some(keep), vec![], w, cx));
    assert_eq!(h.text(), "xA.md");
    h.answer("Cancel");
    h.columns(&["A.md", "D.md"], "A.md");
    h.update(|app, w, cx| app.close_many(Some(keep), vec![], w, cx));
    h.answer("Save");
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), "xA.md");
    assert_eq!(fs::read_to_string(root.join("C.md")).unwrap(), "C.md");
    h.tabs(&["B.md", "C.md", "D.md"]);
    h.columns(&["B.md", "D.md"], "B.md");
    assert!(h.update(|app, _, cx| app.any_dirty(cx)));
    h.keys("ctrl-tab cmd-s");
    assert_eq!(fs::read_to_string(root.join("C.md")).unwrap(), "yC.md");
    h.keys("cmd-z");
    assert_eq!(h.text(), "C.md");
    h.keys("cmd-w");
    h.answer("Discard");
    h.columns(&["B.md", "D.md"], "D.md");
    h.keys("cmd-w");
    h.columns(&["B.md"], "B.md");
}

#[test]
fn a_missing_column_does_not_shift_the_saved_active_tab_or_duplicate_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    for name in ["A.md", "B.md", "C.md", "D.md"] {
        put(&root, name, name);
    }
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.another("B.md");
    h.split(1);
    h.another("C.md");
    h.split(2);
    h.another("D.md");
    h.quit();
    drop(h);
    for name in ["B.md", "C.md"] {
        fs::remove_file(root.join(name)).unwrap();
    }
    let mut restored = Host::restart(&root, &store);
    restored.columns(&["A.md", "D.md"], "D.md");
    restored.open("A.md");
    restored.columns(&["A.md", "D.md"], "A.md");
    restored.tabs(&["A.md", "D.md"]);
    restored.keys("ctrl-tab");
    restored.another("A.md");
    restored.columns(&["A.md", "A.md"], "A.md");
    restored.tabs(&["A.md", "D.md", "A.md"]);
}

#[test]
fn closing_the_window_flushes_the_latest_selection_and_respects_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(false).unwrap();
    put(&root, "A.md", "A");
    put(&root, "B.md", "second");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.another("B.md");
    h.split(1);
    let mut window = gpui::VisualTestContext::from_window(h.window.into(), &h.cx);
    assert!(!window.simulate_close());
    h.answer("Cancel");
    h.columns(&["A.md", "B.md"], "A.md");
    assert_eq!(h.text(), "xA");
    h.keys("cmd-s ctrl-tab right right right");
    assert!(window.simulate_close());
    drop(window);
    drop(h);
    let mut next = Host::restart(&root, &store);
    next.columns(&["A.md", "B.md"], "B.md");
    assert_eq!(
        next.update(|app, _, cx| app.editor.read(cx).input.range()),
        3..3
    );
}

#[test]
fn repeated_moves_preserve_every_live_buffer_and_valid_geometry() {
    use std::collections::BTreeSet;
    let mut h = Host::new();
    h.update(|app, w, cx| {
        for _ in 1..13 {
            app.new_tab(w, cx)
        }
        let tabs = &mut app.tabs;
        let ids = tabs.order().collect::<Vec<_>>();
        let original = ids.iter().copied().collect::<BTreeSet<_>>();
        let mut seed = 6_816_342_087_223u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) as usize % n
        };
        for _ in 0..5000 {
            let from = ids[next(ids.len())];
            let to = next(tabs.panes.len());
            let target = if next(3) == 0 {
                Placement::Split(next(tabs.panes.len() + 1))
            } else {
                Placement::Insert(to, next(tabs.panes[to].tabs.len() + 1))
            };
            tabs.place(from, target);
            assert_eq!(tabs.order().count(), original.len());
            assert_eq!(tabs.order().collect::<BTreeSet<_>>(), original);
            assert!(
                tabs.panes
                    .iter()
                    .all(|p| p.tabs.contains(&p.active) && p.share.is_finite() && p.share > 0.)
            );
            let width = 330. + next(2900) as f32;
            let widths = tabs.columns(width, false);
            assert!(widths.len() == tabs.panes.len() || widths.len() == 1);
            let minimum = crate::standalone::tabs::MIN_COLUMN;
            assert!(widths.iter().all(|w| *w >= minimum - 0.01));
            let occupied: f32 = widths.iter().sum::<f32>()
                + (widths.len() - 1) as f32 * crate::standalone::tabs::GAP;
            assert!((occupied - width).abs() < 0.02);
        }
        app.select_tab(app.editor.entity_id(), false, w, cx);
    });
}

#[test]
fn restored_overflowing_headers_keep_both_selections_in_view_after_compact_mode() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    for i in 0..512 {
        put(
            &root,
            &format!("Chart {i}.md"),
            &format!("# Chart {i}\n\n[[Chart 0]]\n"),
        );
    }
    let folder = Folder::open(&root).unwrap();
    let column = |start: usize| {
        let tabs: Vec<_> = (start..start + 48)
            .map(|i| serde_json::json!({"path":format!("Chart {i}.md")}))
            .collect();
        serde_json::json!({"tabs":tabs, "active":47, "share":1.})
    };
    store
        .save(
            &Store::workspace_name(Some(&folder)),
            &serde_json::json!({
                "version":1,"panes":[column(0),column(48)],"active":1,
                "board":false,"showing_board":false
            }),
        )
        .unwrap();
    let start = std::time::Instant::now();
    let mut h = Host::restart(&root, &store);
    eprintln!(
        "Restored 96 tabs in a folder with 512 notes in {:?}",
        start.elapsed()
    );
    h.columns(&["Chart 47.md", "Chart 95.md"], "Chart 95.md");
    let check = |h: &mut Host| {
        h.update(|app, _, _| {
            assert_eq!(app.tabs.order().count(), 96);
            assert!(!app.tabs.combined());
            for pane in &app.tabs.panes {
                let at = pane.tabs.iter().position(|t| *t == pane.active).unwrap();
                let scroll = &pane.scroll;
                let center = scroll.bounds_for_item(at).unwrap().center() + scroll.offset();
                assert!(
                    scroll.bounds().contains(&center),
                    "selected title {at} at {center:?} outside {:?}",
                    scroll.bounds()
                );
            }
        })
    };
    check(&mut h);
    h.narrow(330.);
    check(&mut h);
    h.narrow(169.);
    check(&mut h);
    h.narrow(168.);
    h.update(|app, _, _| {
        assert!(app.tabs.combined());
        let bar = &app.tabs.panes[0].scroll;
        assert!(
            bar.bounds()
                .contains(&(bar.bounds_for_item(95).unwrap().center() + bar.offset()))
        );
    });
    h.keys("ctrl-tab");
    assert_eq!(h.text(), "# Chart 0\n\n[[Chart 0]]\n");
    h.narrow(1500.);
    h.columns(&["Chart 0.md", "Chart 95.md"], "Chart 0.md");
    check(&mut h);
    h.keys("ctrl-shift-tab");
    assert_eq!(h.text(), "# Chart 95\n\n[[Chart 0]]\n");
    h.quit();
    drop(h);
    let mut next = Host::restart(&root, &store);
    next.columns(&["Chart 0.md", "Chart 95.md"], "Chart 95.md");
    check(&mut next);
}

#[test]
fn inserted_text_moves_both_ends_of_the_selection_and_the_independent_viewport() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let config = dir.path().join("prefs");
    let store = Store::at(&config);
    let source = (0..220)
        .map(|i| format!("Paragraph {i:03} — a distinct line of observations about Saturn.\r\n"))
        .collect::<String>();
    let original = put(&root, "Saturn.md", &source);
    let head = source.find("105 —").unwrap();
    let anchor = source.find("106 —").unwrap();
    let mut before = Host::restart(&root, &store);
    before.open("Saturn.md");
    before.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let rev = e.input.session.snapshot().revision;
            let ranges = vec![Selection::caret(10), Selection::range(anchor, head)];
            e.input
                .session
                .select_many(rev, SelectionSet::new(ranges, 1).unwrap())
                .unwrap();
            e.restore_scroll_position(72, 4.);
            cx.notify();
        });
    });
    before.draw();
    before.quit();
    drop(before);
    let data = fs::read_to_string(session_file(&config, &root)).unwrap();
    assert!(!data.contains("observations") && !data.contains("Paragraph"));
    let prefix = "A new introduction 🪐\r\nAnother line\r\n";
    fs::write(
        &original,
        format!("{prefix}{source}Added at the end too.\r\n"),
    )
    .unwrap();
    let mut after = Host::restart(&root, &store);
    after.update(|app, _, cx| {
        let editor = app.editor.read(cx);
        let selected = editor.input.session.selections();
        assert_eq!(selected.primary_index(), 1);
        assert_eq!(
            selected.primary(),
            Selection::range(anchor + prefix.len(), head + prefix.len())
        );
        assert_eq!(selected.ranges()[0], Selection::caret(10 + prefix.len()));
        assert_eq!(editor.scroll_position().0, 74);
        assert!(!app.any_dirty(cx));
    });
    after.quit();
    drop(after);
    fs::write(&original, "🪐").unwrap();
    let mut short = Host::restart(&root, &store);
    short.update(|app, _, cx| {
        let editor = app.editor.read(cx);
        assert_eq!(editor.input.range(), 4..4);
        assert_eq!(editor.scroll_position().0, 0);
    });
}
