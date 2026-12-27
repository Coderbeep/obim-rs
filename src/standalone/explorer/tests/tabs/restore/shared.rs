use super::*;

impl Host {
    pub(super) fn mirror(&mut self) {
        let n = self.update(|app, _, _| app.tabs.panes.len());
        self.keys("cmd-\\");
        self.update(|app, _, _| assert_eq!(app.tabs.panes.len(), n + 1));
    }

    pub(super) fn same_note(&mut self, expected: &str, dirty: bool) {
        self.update(|app, _, cx| {
            let current = app.editor.read(cx).input.session.snapshot();
            let id = app.editor.entity_id();
            for peer in app.doc_views(id) {
                let view = app.tab_editor(peer).read(cx);
                let text = view.input.session.snapshot();
                assert_eq!(text.text(), expected);
                assert!(text.text().is_instance(current.text()));
                assert_eq!(current.revision, text.revision);
                assert_eq!(app.tab_changed(peer, cx), dirty);
                assert_eq!(app.tab_file(peer).saved(), app.file.saved());
                assert_eq!(app.tab_file(peer).path, app.file.path);
                if let Some(slot) = app.tabs.parked.get(&peer) {
                    assert_eq!(slot.dirty, dirty)
                }
            }
            assert_eq!(app.dirty, dirty);
        });
    }

    pub(super) fn position_view(&mut self, ranges: SelectionSet, line: usize) {
        self.update(|app, _, cx| {
            app.editor.update(cx, |e, cx| {
                let rev = e.input.session.snapshot().revision;
                e.input.session.select_many(rev, ranges).unwrap();
                e.restore_scroll_position(line, 3.);
                cx.notify();
            })
        });
        self.draw();
    }

    pub(super) fn check_positions(&mut self, expected: &[(SelectionSet, usize)]) {
        self.update(|app, _, cx| {
            assert_eq!(app.tabs.panes.len(), expected.len());
            for (p, (selections, line)) in app.tabs.panes.iter().zip(expected) {
                let e = app.tab_editor(p.active).read(cx);
                assert_eq!(e.input.session.selections(), selections);
                assert_eq!(e.scroll_position().0, *line);
            }
        });
    }
}

fn pair(text: &str) -> (tempfile::TempDir, PathBuf, Store, Host) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    put(&root, "A.md", text);
    put(&root, "B.md", "second");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.mirror();
    h.columns(&["A.md", "A.md"], "A.md");
    (dir, root, store, h)
}

#[test]
fn details_edits_update_both_panes_and_keep_undo_local() {
    let original = "---\nstatus: open\n---\nBody";
    let (_dir, _root, _store, mut h) = pair(original);
    h.update(|app, w, cx| app.edit_property(Some("status"), w, cx));
    h.draw();
    h.keys("d o n e enter");
    let changed = "---\nstatus: \"done\"\n---\nBody";
    h.same_note(changed, true);
    h.keys("ctrl-tab cmd-z");
    h.same_note(changed, true);
    h.keys("cmd-up backspace");
    h.same_note(changed, true);
    h.keys("ctrl-tab cmd-z");
    h.same_note(original, false);
}

#[test]
fn details_forms_are_independent_and_a_sibling_edit_makes_the_older_form_stale() {
    let original = "---\nstatus: open\n---\nBody";
    let (_dir, root, _store, mut h) = pair(original);
    for keys in ["d o n e ctrl-tab", "w a i t ctrl-tab"] {
        h.update(|app, w, cx| app.edit_property(Some("status"), w, cx));
        h.draw();
        h.keys(keys);
        h.same_note(original, false);
    }
    h.keys("enter");
    let changed = "---\nstatus: \"done\"\n---\nBody";
    h.same_note(changed, true);
    h.keys("ctrl-tab enter");
    h.same_note(changed, true);
    h.keys("escape ctrl-tab cmd-z");
    h.same_note(original, false);
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), original);
}

#[test]
fn same_text_local_undo_and_save_as_follow_every_pane() {
    let (_dir, root, _store, mut h) = pair("original");
    assert_eq!(h.update(|app, _, _| app.workspace_notes().count()), 1);
    h.keys("a b");
    h.same_note("aboriginal", true);
    h.keys("ctrl-tab cmd-z");
    h.same_note("aboriginal", true);
    h.keys("cmd-end x y");
    h.same_note("aboriginalxy", true);
    h.keys("ctrl-tab cmd-z");
    h.same_note("originalxy", true);
    h.keys("cmd-shift-z");
    h.same_note("aboriginalxy", true);
    h.keys("cmd-s");
    h.same_note("aboriginalxy", false);
    assert_eq!(
        fs::read_to_string(root.join("A.md")).unwrap(),
        "aboriginalxy"
    );
    h.keys("ctrl-tab cmd-z");
    h.same_note("aboriginal", true);
    let new_file = root.join("New.md");
    h.keys("cmd-shift-s");
    h.cx.simulate_new_path_selection(|_| Some(new_file.clone()));
    h.draw();
    h.columns(&["New.md", "New.md"], "New.md");
    h.same_note("aboriginal", false);
    h.keys("ctrl-tab cmd-end z cmd-s");
    h.same_note("aboriginalz", false);
    assert_eq!(fs::read_to_string(new_file).unwrap(), "aboriginalz");
    assert_eq!(
        fs::read_to_string(root.join("A.md")).unwrap(),
        "aboriginalxy"
    );
}

#[test]
fn selection_scroll_mode_and_read_only_belong_to_each_view_across_restart() {
    let text = "line 123456\n".repeat(300);
    let (_dir, root, store, mut h) = pair(&text);
    let left = SelectionSet::new(vec![Selection::range(18, 13), Selection::caret(44)], 1).unwrap();
    let right = Selection::range(2420, 2423).into();
    h.keys("ctrl-cmd-/");
    h.position_view(right, 198);
    h.keys("ctrl-cmd-r ctrl-tab");
    h.position_view(left.clone(), 40);
    let original = [(left, 40), (Selection::range(2420, 2423).into(), 198)];
    h.check_positions(&original);
    h.quit();
    drop(h);
    let mut r = Host::restart(&root, &store);
    r.draw();
    r.columns(&["A.md", "A.md"], "A.md");
    r.check_positions(&original);
    r.update(|app, _, cx| {
        assert_eq!(app.editor.entity_id(), app.tabs.panes[0].active);
        let second = app.tab_editor(app.tabs.panes[1].active).read(cx);
        assert!(second.input.session.is_read_only());
        assert_eq!(second.mode(), EditorMode::Source);
        assert_eq!(app.editor.read(cx).mode(), EditorMode::Markdown);
    });
    r.keys("cmd-home enter");
    r.same_note(&format!("\n{text}"), true);
    r.update(|app, _, cx| {
        let e = app.tab_editor(app.tabs.panes[1].active).read(cx);
        assert_eq!(e.input.range(), 2421..2424);
        assert_eq!(e.scroll_position().0, 199);
    });
    r.keys("ctrl-tab g");
    r.same_note(&format!("\n{text}"), true);
}

#[test]
fn closing_one_of_three_dirty_views_and_quitting_asks_once_and_recovers_one_record() {
    let (dir, root, store, mut h) = pair("first");
    h.use_manual_save();
    h.narrow(1340.);
    h.keys("y");
    h.mirror();
    h.keys("z");
    h.same_note("yzfirst", true);
    h.keys("cmd-w");
    assert!(!h.cx.has_pending_prompt());
    h.columns(&["A.md", "A.md"], "A.md");
    h.quit();
    h.cx.simulate_prompt_answer("Keep Draft");
    h.cx.run_until_parked();
    assert!(!h.cx.has_pending_prompt());
    drop(h);
    assert_eq!(
        fs::read_dir(dir.path().join("prefs/Recovery"))
            .unwrap()
            .count(),
        1
    );
    let mut next = Host::restart(&root, &store);
    next.columns(&["A.md", "A.md"], "A.md");
    next.same_note("yzfirst", true);
    next.keys("cmd-end x");
    next.same_note("yzfirstx", true);
    next.keys("cmd-w cmd-w");
    next.answer("Cancel");
    next.same_note("yzfirstx", true);
    next.keys("cmd-w");
    next.answer("Discard");
    next.tabs(&["Untitled.md"]);
    assert_eq!(
        fs::read_dir(dir.path().join("prefs/Recovery"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), "first");
}

#[test]
fn fresh_tabs_append_shared_views_and_ordinary_opens_reuse_the_local_view() {
    let (_dir, _root, _store, mut h) = pair("one");
    h.use_manual_save();
    h.keys("x");
    h.open("B.md");
    assert!(!h.cx.has_pending_prompt());
    h.columns(&["A.md", "B.md"], "B.md");
    h.another("A.md");
    h.columns(&["A.md", "A.md"], "A.md");
    h.same_note("xone", true);
    let id = h.update(|app, _, _| app.editor.entity_id());
    h.another("A.md");
    let appended = h.update(|app, _, _| app.editor.entity_id());
    assert_ne!(id, appended);
    h.open("A.md");
    assert_eq!(h.update(|app, _, _| app.editor.entity_id()), appended);
    h.tabs(&["A.md", "B.md", "A.md", "A.md"]);
    h.same_note("xone", true);
    h.keys("cmd-w");
    assert!(!h.cx.has_pending_prompt());
    assert_eq!(h.update(|app, _, _| app.editor.entity_id()), id);
    h.tabs(&["A.md", "B.md", "A.md"]);
    h.keys("ctrl-shift-tab");
    h.update(|app, w, cx| app.close_many(Some(app.editor.entity_id()), Vec::new(), w, cx));
    h.draw();
    assert!(!h.cx.has_pending_prompt());
    h.columns(&["A.md", "B.md"], "B.md");
    h.keys("ctrl-tab");
    h.same_note("xone", true);
}

#[test]
fn fresh_resources_and_live_views_both_append_after_the_last_tab_of_the_target_pane() {
    let dir = tempfile::tempdir().unwrap();
    for (name, value) in [("A.md", "one"), ("B.md", "two"), ("C.md", "three")] {
        put(dir.path(), name, value);
    }
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.mirror();
    h.another("B.md");
    h.keys("ctrl-shift-tab");
    h.columns(&["A.md", "A.md"], "A.md");
    h.another("C.md");
    h.tabs(&["A.md", "A.md", "B.md", "C.md"]);
    h.columns(&["A.md", "C.md"], "C.md");
    h.keys("ctrl-shift-tab");
    h.another("A.md");
    h.tabs(&["A.md", "A.md", "B.md", "C.md", "A.md"]);
    h.keys("cmd-w");
    h.columns(&["A.md", "C.md"], "C.md");
    assert_eq!(h.text(), "three");
}

#[test]
fn sibling_lookup_uses_the_visible_view_before_parked_tabs_in_another_pane() {
    let (_dir, _root, _store, mut h) = pair("one");
    h.another("A.md");
    let visible = h.update(|app, _, _| app.editor.entity_id());
    h.keys("ctrl-tab");
    h.open("B.md");
    h.columns(&["B.md", "A.md"], "B.md");
    h.update(|app, _, _| {
        assert_eq!(app.tabs.panes[1].active, visible);
        assert_ne!(app.tabs.panes[1].tabs[0], visible);
        let path = app.tab_file(visible).resource().unwrap();
        assert_eq!(app.tab_by_path(path), Some(visible));
    });
}

#[test]
fn mirrored_untitled_is_one_note_until_save_as_and_stays_linked_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    fs::create_dir(&root).unwrap();
    let store = Store::at(&dir.path().join("prefs"));
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-alt-n x");
    h.mirror();
    h.keys("y");
    h.persist();
    drop(h);
    let mut r = Host::restart(&root, &store);
    r.columns(&["Untitled.md", "Untitled.md"], "Untitled.md");
    r.same_note("xy", true);
    assert_eq!(r.update(|app, _, _| app.current_name()), "Untitled.md");
    let path = root.join("Saved.md");
    r.keys("ctrl-tab cmd-s");
    r.cx.simulate_new_path_selection(|_| Some(path.clone()));
    r.draw();
    r.columns(&["Saved.md", "Saved.md"], "Saved.md");
    r.same_note("xy", false);
    assert_eq!(fs::read_to_string(path).unwrap(), "xy");
}

#[test]
fn files_rename_repairs_links_once_and_saves_all_views_against_the_new_baseline() {
    let (_dir, root, store, mut h) = pair("[Jump](B.md)");
    h.keys("x");
    let rename = |h: &mut Host, path: &str, target: &str| {
        h.update(|app, w, cx| {
            let tree = &app.explorer.tree;
            let item = tree.rows[tree.position(Path::new(path)).unwrap()]
                .item()
                .unwrap()
                .clone();
            app.relocate(vec![item], Destination::Rename(target.to_owned()), w, cx);
        });
        h.draw();
        assert!(!h.cx.has_pending_prompt());
    };
    rename(&mut h, "B.md", "Other.md");
    h.same_note("x[Jump](Other.md)", true);
    assert_eq!(
        fs::read_to_string(root.join("A.md")).unwrap(),
        "[Jump](Other.md)"
    );
    rename(&mut h, "A.md", "Plan.md");
    h.columns(&["Plan.md", "Plan.md"], "Plan.md");
    h.same_note("x[Jump](Other.md)", true);
    drop(h);
    let mut r = Host::restart(&root, &store);
    r.columns(&["Plan.md", "Plan.md"], "Plan.md");
    r.same_note("x[Jump](Other.md)", true);
    r.keys("ctrl-tab cmd-s");
    r.same_note("x[Jump](Other.md)", false);
    assert_eq!(
        fs::read_to_string(root.join("Plan.md")).unwrap(),
        "x[Jump](Other.md)"
    );
    assert!(!root.join("A.md").exists());
}

#[test]
fn board_projects_one_task_and_applies_one_change_to_both_views() {
    const TASK: &str =
        "---\ntype: task\ntask-title: Check optics\ntask-stage: doing\n---\n\n- [ ] Align mirror\n";
    for dirty in [false, true] {
        let (_dir, root, _store, mut h) = pair(TASK);
        if dirty {
            h.keys("cmd-end z");
        }
        let before = h.text();
        h.keys("cmd-alt-t");
        h.keys("home cmd-enter");
        let text = h.text();
        assert!(text.contains("task-status: done\n"));
        h.same_note(&text, dirty);
        assert_eq!(
            fs::read_to_string(root.join("A.md")).unwrap(),
            if dirty { TASK } else { &text }
        );
        h.keys("cmd-w cmd-z");
        h.same_note(&before, true);
    }
}

#[test]
fn trashing_shared_documents_detaches_all_dirty_views_or_releases_both_clean_views() {
    for dirty in [false, true] {
        let (dir, root, store, mut h) = pair("source");
        if dirty {
            h.keys("x");
        }
        let temporary = dir.path().join("removed");
        fs::create_dir(&temporary).unwrap();
        h.update(|app, w, cx| {
            let tree = &app.explorer.tree;
            let item = tree.rows[tree.position(Path::new("A.md")).unwrap()]
                .item()
                .unwrap()
                .clone();
            app.trash_selection(
                vec![item],
                move |folder, plan| {
                    folder.trash_with(plan, |src, _| {
                        let dest = temporary.join(src.file_name().unwrap());
                        fs::rename(src, &dest)?;
                        Ok(Some(dest))
                    })
                },
                w,
                cx,
            );
        });
        h.draw();
        h.answer("Move to Trash");
        assert!(!root.join("A.md").exists());
        if dirty {
            h.same_note("xsource", true);
            h.columns(&["Untitled.md", "Untitled.md"], "Untitled.md");
            h.keys("escape ctrl-tab");
            assert_eq!(h.update(|app, _, _| app.current_name()), "Untitled.md");
            drop(h);
            let mut r = Host::restart(&root, &store);
            r.columns(&["Untitled.md", "Untitled.md"], "Untitled.md");
            r.same_note("xsource", true);
        } else {
            h.tabs(&["Untitled.md"]);
            assert!(!h.update(|app, _, cx| app.any_dirty(cx)));
        }
    }
}

#[test]
fn use_disk_confirms_before_reloading_all_views_and_preserves_a_hidden_tab() {
    let (dir, root, store, mut h) = pair("original");
    h.keys("a");
    h.another("B.md");
    h.keys("ctrl-tab");
    h.persist();
    drop(h);
    let path = root.join("A.md");
    fs::write(&path, "updated").unwrap();
    let mut r = Host::restart(&root, &store);
    r.columns(&["A.md", "B.md"], "A.md");
    r.same_note("aoriginal", true);
    r.update(|app, w, cx| app.review_changes(w, cx));
    r.draw();
    r.update(|app, w, cx| app.resolve_review(crate::standalone::external::Choice::Disk, w, cx));
    r.answer("Cancel");
    r.keys("escape");
    r.same_note("aoriginal", true);
    r.update(|app, w, cx| app.review_changes(w, cx));
    r.draw();
    r.update(|app, w, cx| app.resolve_review(crate::standalone::external::Choice::Disk, w, cx));
    fs::remove_file(&path).unwrap();
    symlink(root.join("B.md"), &path).unwrap();
    r.answer("Use Disk");
    r.answer("OK");
    r.same_note("aoriginal", true);
    fs::remove_file(&path).unwrap();
    fs::write(&path, "latest").unwrap();
    r.keys("cmd-r");
    r.update(|app, w, cx| app.review_changes(w, cx));
    r.draw();
    r.update(|app, w, cx| app.resolve_review(crate::standalone::external::Choice::Disk, w, cx));
    r.answer("Use Disk");
    r.columns(&["A.md", "B.md"], "A.md");
    r.same_note("latest", false);
    assert_eq!(
        fs::read_dir(dir.path().join("prefs/Recovery"))
            .unwrap()
            .count(),
        0
    );
    r.keys("cmd-end k ctrl-tab");
    r.same_note("latestk", true);
    assert_eq!(fs::read_to_string(path).unwrap(), "latest");
}

#[test]
fn explicit_open_reloads_both_views_after_a_single_discard_decision() {
    let (_dir, root, _store, mut h) = pair("before");
    h.keys("x");
    fs::write(root.join("A.md"), "updated").unwrap();
    for answer in ["Cancel", "Discard"] {
        h.update(|app, w, cx| {
            app.transition(crate::standalone::Next::Open(root.join("A.md")), w, cx)
        });
        h.answer(answer);
        if answer == "Cancel" {
            h.same_note("xbefore", true)
        }
    }
    h.columns(&["A.md", "A.md"], "A.md");
    h.same_note("updated", false);
    h.keys("x");
    // The active caret was after the first character before reload.
    h.same_note("uxpdated", true);
}

#[test]
fn a_source_selection_inside_yaml_survives_splitting_and_relaunch() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    put(&root, "A.md", "---\nstatus: open\n---\nBody");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("ctrl-cmd-/");
    h.position_view(Selection::range(12, 16).into(), 0);
    h.mirror();
    let positions = [
        (Selection::range(12, 16).into(), 0),
        (Selection::range(12, 16).into(), 0),
    ];
    h.check_positions(&positions);
    h.quit();
    drop(h);
    let mut restored = Host::restart(&root, &store);
    restored.draw();
    restored.check_positions(&positions);
    restored.keys("ctrl-cmd-/ cmd-a x");
    restored.same_note("---\nstatus: open\n---\nx", true);
}
