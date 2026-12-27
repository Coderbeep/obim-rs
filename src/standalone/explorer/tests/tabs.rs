//! Exercise the real workspace commands against retained draft sessions.
mod quick_open;
mod restore;
use super::super::directory::Destination;
use super::*;

impl Host {
    fn tabs(&mut self, names: &[&str]) {
        self.update(|app, _, _| {
            assert_eq!(app.tabs.order().count(), app.tabs.parked.len() + 1);
            let order: Vec<_> = app.tabs.order().map(|id| app.tab_file(id).name()).collect();
            assert_eq!(order, names);
        });
    }

    fn another(&mut self, file: &str) {
        self.update(|app, w, cx| {
            app.open_another_tab(Arc::from(Path::new(file)), true, None, w, cx)
        });
        self.draw();
    }
}

#[test]
fn details_drafts_follow_each_tab_until_apply_or_escape() {
    let dir = tempfile::tempdir().unwrap();
    let source = "---\ncolor: blue\n---\n\nbody";
    let a = put(dir.path(), "A.md", source);
    let b = put(dir.path(), "B.md", "other");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("B.md");
    h.another("A.md");
    h.update(|app, w, cx| app.edit_property(Some("color"), w, cx));
    h.draw();
    h.keys("r e d cmd-s ctrl-tab");
    assert_eq!(h.text(), "other");
    h.update(|app, w, cx| app.edit_property(None, w, cx));
    h.draw();
    h.keys("t a ctrl-tab");
    assert!(!h.cx.has_pending_prompt());
    assert!(!h.update(|app, _, cx| app.any_dirty(cx)));
    assert_eq!(h.text(), source);
    assert_eq!(fs::read_to_string(&a).unwrap(), source);
    h.keys("enter");
    assert_eq!(h.text(), source.replace("blue", "\"red\""));
    assert_eq!(fs::read_to_string(&a).unwrap(), source);
    h.keys("ctrl-tab g s enter s k y ctrl-tab");
    assert_eq!(h.text(), source.replace("blue", "\"red\""));
    h.keys("cmd-z ctrl-tab enter");
    assert_eq!(h.text(), "---\ntags: [\"sky\"]\n---\nother");
    h.keys("cmd-z");
    assert_eq!(h.text(), "other");
    h.update(|app, w, cx| app.edit_property(None, w, cx));
    h.draw();
    h.keys("x tab y ctrl-tab ctrl-tab escape z");
    assert_eq!(h.text(), "zother");
    assert_eq!(fs::read_to_string(&b).unwrap(), "other");
}

#[test]
fn details_apply_belongs_to_the_original_form_and_document() {
    let mut h = Host::new();
    h.update(|app, w, cx| app.edit_property(None, w, cx));
    h.draw();
    h.keys("a tab x");
    let (field, apply) = h.update(|app, _, cx| app.property_controls(cx));
    h.keys("cmd-t");
    h.update(|app, w, cx| app.edit_property(None, w, cx));
    h.draw();
    h.keys("b tab y");
    AnyWindowHandle::from(h.window)
        .update(&mut h.cx, |_, w, cx| apply(&Default::default(), w, cx))
        .unwrap();
    assert_eq!(h.text(), "");
    h.keys("enter");
    assert_eq!(h.text(), "---\nb: \"y\"\n---\n");
    h.keys("ctrl-tab");
    assert!(field.upgrade().is_some());
    // Rebind the live editor without changing its revision.
    h.update(|app, _, _| app.file = Document::blank().0);
    h.keys("enter");
    assert_eq!(h.text(), "");
    h.keys("cmd-w");
    assert!(field.upgrade().is_none());
}

#[test]
fn details_forms_are_disposed_on_background_replacement_and_close() {
    let dir = tempfile::tempdir().unwrap();
    let source = "---\ncolor: blue\n---\nbody";
    for name in ["A.md", "B.md", "C.md"] {
        put(dir.path(), name, source);
    }
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.another("B.md");
    h.update(|app, w, cx| app.edit_property(Some("color"), w, cx));
    h.draw();
    h.keys("r e d");
    h.update(|app, w, cx| {
        app.request_note(Arc::from(Path::new("C.md")), true, w, cx);
        app.cycle_tab(true, w, cx);
    });
    h.draw();
    h.tabs(&["A.md", "C.md"]);
    h.keys("ctrl-tab");
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    h.keys("cmd-alt-left");
    h.tabs(&["A.md", "B.md"]);
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    h.update(|app, w, cx| app.edit_property(Some("color"), w, cx));
    h.draw();
    h.keys("r e d cmd-w");
    h.tabs(&["A.md"]);
    h.keys("cmd-shift-t");
    h.tabs(&["A.md", "B.md"]);
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    assert_eq!(h.text(), source);
}

#[test]
fn reopen_last_file_preserves_intentional_empty_and_modified_drafts() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "alpha");
    let launch = || {
        let mut h = Host::new();
        h.choose(dir.path());
        h.open("A.md");
        h
    };

    let mut h = launch();
    h.keys("cmd-t ctrl-tab cmd-w");
    h.tabs(&["Untitled.md"]);
    h.keys("cmd-alt-shift-t");
    h.tabs(&["Untitled.md", "A.md"]);
    drop(h);

    for (keys, current) in [("x", "x"), ("x cmd-z", "")] {
        let mut h = launch();
        h.keys("cmd-w");
        h.keys(keys);
        assert_eq!(h.text(), current);
        h.keys("cmd-alt-shift-t");
        h.tabs(&["Untitled.md", "A.md"]);
        h.keys("ctrl-tab");
        assert_eq!(h.text(), current);
        h.keys(if current.is_empty() {
            "cmd-shift-z"
        } else {
            "cmd-z"
        });
        assert_eq!(h.text(), if current.is_empty() { "x" } else { "" });
    }

    let mut h = launch();
    h.keys("cmd-w");
    h.update(|app, w, cx| app.enter_details(w, cx));
    h.draw();
    h.keys("c o l o r");
    let (field, _) = h.update(|app, _, cx| app.property_controls(cx));
    h.keys("cmd-alt-shift-t");
    h.tabs(&["Untitled.md", "A.md"]);
    h.keys("ctrl-tab");
    h.update(|_, w, cx| {
        let field = field.upgrade().expect("pending editor still exists");
        assert_eq!(field.read(cx).input.text(), "color");
        assert!(field.read(cx).has_focus(w));
    });
}

#[test]
fn separate_carets_and_histories_survive_switching_and_reopening_the_same_path() {
    let dir = tempfile::tempdir().unwrap();
    let a = put(dir.path(), "A.md", "alpha");
    let b = put(dir.path(), "B.md", "beta");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("cmd-end x left left");
    let (a_id, pos) =
        host.update(|app, _, cx| (app.editor.entity_id(), app.editor.read(cx).input.range()));
    host.another("B.md");
    host.keys("y");
    host.tabs(&["A.md", "B.md"]);
    assert_eq!(host.text(), "ybeta");
    host.keys("ctrl-tab");
    assert_eq!(host.text(), "alphax");
    host.update(|app, w, cx| {
        assert_eq!(app.editor.entity_id(), a_id);
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.editor.read(cx).input.range(), pos);
        assert!(app.changed(cx));
        assert!(app.tabs.parked.values().all(|d| d.changed(cx)));
    });
    host.keys("cmd-z ctrl-shift-tab");
    assert_eq!(host.text(), "ybeta");
    host.open("A.md");
    assert_eq!(host.text(), "alpha");
    host.keys("cmd-shift-z");
    assert_eq!(host.text(), "alphax");
    host.open("B.md");
    host.open("B.md");
    host.tabs(&["A.md", "B.md"]);
    host.another("B.md");
    host.tabs(&["A.md", "B.md", "B.md"]);
    assert_eq!(host.text(), "ybeta");
    host.keys("cmd-w");
    host.tabs(&["A.md", "B.md"]);
    assert_eq!(host.text(), "ybeta");
    assert!(!host.cx.has_pending_prompt());
    host.keys("cmd-s ctrl-tab");
    assert_eq!(fs::read_to_string(b).unwrap(), "ybeta");
    assert_eq!(fs::read_to_string(a).unwrap(), "alpha");
    assert_eq!(host.text(), "alphax");
}

#[test]
fn cancelled_quit_keeps_every_unsaved_revision_and_tab_close_prompts_once() {
    let dir = tempfile::tempdir().unwrap();
    let a = put(dir.path(), "A.md", "alpha");
    let b = put(dir.path(), "B.md", "beta");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("x cmd-t");
    host.open("B.md");
    host.keys("y cmd-q");
    host.answer("Discard");
    assert_eq!(host.text(), "xalpha");
    host.answer("Cancel");
    host.tabs(&["A.md", "B.md"]);
    host.keys("ctrl-tab");
    assert_eq!(host.text(), "ybeta");
    host.keys("cmd-w");
    host.answer("Cancel");
    assert_eq!(host.text(), "ybeta");
    host.keys("cmd-w");
    host.answer("Save");
    host.tabs(&["A.md"]);
    assert_eq!(host.text(), "xalpha");
    assert_eq!(fs::read_to_string(&b).unwrap(), "ybeta");
    host.keys("cmd-alt-shift-t");
    host.tabs(&["A.md", "B.md"]);
    assert_eq!(host.text(), "ybeta");
    host.keys("cmd-w cmd-w");
    host.answer("Discard");
    host.tabs(&["Untitled.md"]);
    assert_eq!(host.text(), "");
    assert_eq!(fs::read_to_string(&a).unwrap(), "alpha");
    host.keys("cmd-alt-shift-t");
    assert_eq!(host.text(), "alpha");
}

#[test]
fn save_as_never_replaces_a_parked_draft_and_cancel_keeps_both_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let a = put(dir.path(), "A.md", "original");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("x cmd-t b cmd-s");
    host.cx.simulate_new_path_selection(|_| Some(a.clone()));
    host.draw();
    host.answer("OK");
    host.tabs(&["A.md", "Untitled.md"]);
    assert_eq!(host.text(), "b");
    assert_eq!(fs::read_to_string(a).unwrap(), "original");
    host.keys("cmd-w");
    host.answer("Save");
    host.cx.simulate_new_path_selection(|_| None);
    host.draw();
    assert_eq!(host.text(), "b");
    host.keys("ctrl-tab");
    assert_eq!(host.text(), "xoriginal");
    host.keys("ctrl-tab cmd-s");
    let destination = dir.path().join("B.md");
    host.cx
        .simulate_new_path_selection(|_| Some(destination.clone()));
    host.draw();
    host.tabs(&["A.md", "B.md"]);
    assert_eq!(fs::read_to_string(destination).unwrap(), "b");
}

#[test]
fn quick_open_sees_background_drafts_and_respects_option_return_during_search() {
    let dir = tempfile::tempdir().unwrap();
    let a = put(dir.path(), "A.md", "legacy");
    put(dir.path(), "B.md", "biology");
    put(dir.path(), "C.md", "chemistry");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("cmd-a q u a s a r");
    host.another("B.md");
    host.keys("x cmd-p l e g a c y");
    host.search_delay();
    assert!(host.matches().is_empty());
    host.keys("cmd-a q u a s");
    host.search_delay();
    assert_eq!(host.matches(), ["A.md"]);
    host.keys("a r alt-enter");
    host.tabs(&["A.md", "B.md"]);
    assert_eq!(host.text(), "quasar");
    host.keys("cmd-p c h e m alt-enter");
    host.tabs(&["A.md", "B.md", "C.md"]);
    assert_eq!(host.text(), "chemistry");
    assert!(!host.cx.has_pending_prompt());
    host.keys("ctrl-shift-tab");
    assert_eq!(host.text(), "xbiology");
    assert_eq!(fs::read_to_string(a).unwrap(), "legacy");
}

#[test]
fn switching_tabs_leaves_an_ordinary_open_with_its_originating_tab() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "alpha");
    put(dir.path(), "B.md", "beta");
    put(dir.path(), "C.md", "gamma");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.another("B.md");
    host.update(|app, w, cx| {
        app.request_note(Arc::from(Path::new("C.md")), true, w, cx);
        assert!(app.explorer.pending.is_some());
        app.cycle_tab(true, w, cx);
    });
    host.draw();
    host.tabs(&["A.md", "C.md"]);
    assert_eq!(host.text(), "alpha");
    host.update(|app, _, _| assert!(app.explorer.pending.is_none()));
    host.keys("ctrl-tab");
    assert_eq!(host.text(), "gamma");
    host.keys("cmd-alt-left");
    assert_eq!(host.text(), "beta");
}

#[test]
fn moving_a_directory_repairs_all_live_links_without_saving_either_draft() {
    let dir = tempfile::tempdir().unwrap();
    let a = put(dir.path(), "A.md", "[Go](Old/One.md)");
    let b = put(dir.path(), "B.md", "[See](Old/Two.md)");
    put(dir.path(), "Old/One.md", "one");
    put(dir.path(), "Old/Two.md", "two");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("x");
    host.another("Old/One.md");
    host.keys("z");
    host.another("B.md");
    host.keys("y");
    host.update(|app, w, cx| {
        let tree = &app.explorer.tree;
        let item = tree.rows[tree.position(Path::new("Old")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.relocate(vec![item], Destination::Rename("New".into()), w, cx);
    });
    host.draw();
    assert!(!host.cx.has_pending_prompt());
    assert_eq!(host.text(), "y[See](New/Two.md)");
    assert_eq!(fs::read_to_string(b).unwrap(), "[See](New/Two.md)");
    assert_eq!(fs::read_to_string(a).unwrap(), "[Go](New/One.md)");
    host.keys("escape ctrl-tab");
    assert_eq!(host.text(), "x[Go](New/One.md)");
    host.keys("cmd-z");
    assert_eq!(host.text(), "x[Go](Old/One.md)");
    host.keys("ctrl-tab");
    assert_eq!(host.current().unwrap(), Path::new("New/One.md"));
    assert_eq!(host.text(), "zone");
    host.keys("cmd-s");
    assert_eq!(
        fs::read_to_string(dir.path().join("New/One.md")).unwrap(),
        "zone"
    );
    host.keys("ctrl-tab cmd-z");
    assert_eq!(host.text(), "y[See](Old/Two.md)");
}

#[test]
fn task_board_edits_the_right_session_even_when_another_draft_is_in_front() {
    const TASK: &str =
        "---\ntype: task\ntask-title: Check optics\ntask-stage: doing\n---\n\n- [ ] Align mirror\n";
    for dirty in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let task = put(dir.path(), "A.md", TASK);
        let b = put(dir.path(), "B.md", "second");
        let mut host = Host::new();
        host.choose(dir.path());
        host.open("A.md");
        if dirty {
            host.keys("cmd-end z");
        }
        let before = host.text();
        host.another("B.md");
        host.keys("x cmd-alt-t");
        host.keys("home cmd-enter");
        host.update(|app, w, cx| {
            assert!(app.tasks.shown && app.tasks.focus.is_focused(w));
            assert!(app.inspector.width().is_none());
            let id = app.tab_for_note(Path::new("A.md")).unwrap();
            let text = app.tab_editor(id).read(cx).input.text();
            assert!(text.contains("task-status: done\n"));
            assert_eq!(text.ends_with('z'), dirty);
            assert_eq!(app.tab_changed(id, cx), dirty);
            assert_eq!(
                fs::read_to_string(&task).unwrap(),
                if dirty { TASK } else { &text }
            );
        });
        assert_eq!(host.text(), "xsecond");
        host.keys("cmd-w");
        assert!(host.update(|app, _, _| !app.tasks.shown && !app.tabs.board));
        assert_eq!(host.text(), "xsecond");
        host.keys("ctrl-tab cmd-z");
        assert_eq!(host.text(), before);
        assert_eq!(fs::read_to_string(&b).unwrap(), "second");
    }
}

#[test]
fn property_suggestions_follow_unsaved_headers_in_other_tabs() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "---\ncolor: green\n---\nbody");
    put(dir.path(), "B.md", "---\ncolor: blue\n---\nbody");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.update(|app, w, cx| app.edit_property(Some("color"), w, cx));
    host.draw();
    host.keys("r e d enter");
    host.another("B.md");
    host.update(|app, _, cx| {
        assert_eq!(
            app.explorer
                .property_values("color", &app.property_buffers(cx)),
            ["blue", "red"]
        );
    });
}

#[test]
fn files_and_board_drop_a_task_type_removed_in_a_parked_draft() {
    let dir = tempfile::tempdir().unwrap();
    let task = put(
        dir.path(),
        "A.md",
        "---\ntype: task\ntask-title: Optics\n---\n",
    );
    put(dir.path(), "B.md", "second");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    // Removing the task type requires selecting the header in source mode.
    host.keys("ctrl-cmd-/ cmd-a p l a i n");
    host.another("B.md");
    host.update(|app, _, cx| assert!(!app.is_task(Path::new("A.md"), cx)));
    host.keys("cmd-alt-t");
    host.keys("home cmd-enter enter");
    assert!(host.update(|app, _, _| app.tasks.shown));
    host.keys("escape ctrl-shift-tab");
    assert_eq!(host.text(), "plain");
    assert!(!fs::read_to_string(task).unwrap().contains("task-status"));
}

#[test]
fn a_folder_copy_asks_for_each_affected_draft_and_uses_the_saved_versions() {
    let dir = tempfile::tempdir().unwrap();
    let a = put(dir.path(), "Folder/A.md", "alpha");
    let b = put(dir.path(), "Folder/B.md", "beta");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("Folder/A.md");
    host.keys("x");
    host.another("Folder/B.md");
    host.keys("y");
    host.update(|app, w, cx| {
        let tree = &app.explorer.tree;
        let item = tree.rows[tree.position(Path::new("Folder")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.duplicate(vec![item], w, cx);
    });
    host.draw();
    assert_eq!(host.text(), "xalpha");
    host.answer("Save and Copy");
    assert_eq!(host.text(), "ybeta");
    assert_eq!(fs::read_to_string(&a).unwrap(), "xalpha");
    assert_eq!(fs::read_to_string(&b).unwrap(), "beta");
    host.answer("Save and Copy");
    assert_eq!(fs::read_to_string(&b).unwrap(), "ybeta");
    for (name, expected) in [("A.md", "xalpha"), ("B.md", "ybeta")] {
        assert_eq!(
            fs::read_to_string(dir.path().join("Folder 1").join(name)).unwrap(),
            expected
        );
    }
    host.update(|app, _, cx| assert!(!app.any_dirty(cx)));
}

#[test]
fn simulated_trash_closes_only_clean_background_tabs_and_detaches_unsaved_text() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let trash = dir.path().join("test-only");
    put(&root, "Folder/A.md", "alpha");
    put(&root, "Folder/B.md", "beta");
    put(&root, "C.md", "outside");
    let mut host = Host::new();
    host.choose(&root);
    host.open("Folder/A.md");
    host.keys("x");
    host.another("Folder/B.md");
    host.another("C.md");
    host.update(|app, w, cx| {
        let tree = &app.explorer.tree;
        let folder = tree.rows[tree.position(Path::new("Folder")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.trash_selection(
            vec![folder],
            move |folder, plan| {
                folder.trash_with(plan, |src, _| {
                    fs::rename(src, &trash)?;
                    Ok(Some(trash.clone()))
                })
            },
            w,
            cx,
        );
    });
    host.draw();
    host.answer("Move to Trash");
    host.tabs(&["Untitled.md", "C.md"]);
    assert_eq!(host.text(), "outside");
    host.keys("escape ctrl-tab");
    assert_eq!(host.current(), None);
    assert_eq!(host.text(), "xalpha");
    host.update(|app, _, cx| assert!(app.changed(cx) && app.file.path.is_none()));
    assert!(!root.join("Folder").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("test-only/A.md")).unwrap(),
        "alpha"
    );
}

#[test]
fn close_others_defers_every_discard_and_keeps_the_chosen_draft() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    put(dir.path(), "B.md", "two");
    put(dir.path(), "C.md", "three");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("a");
    let keep = host.update(|app, _, _| app.editor.entity_id());
    host.another("B.md");
    host.keys("b");
    host.another("C.md");
    host.keys("c");
    host.update(|app, w, cx| app.close_many(Some(keep), Vec::new(), w, cx));
    host.draw();
    host.answer("Discard");
    host.answer("Cancel");
    host.tabs(&["A.md", "B.md", "C.md"]);
    assert_eq!(host.text(), "btwo");
    host.keys("ctrl-tab");
    assert_eq!(host.text(), "cthree");
    host.update(|app, w, cx| app.close_many(Some(keep), Vec::new(), w, cx));
    host.draw();
    host.answer("Save");
    host.answer("Discard");
    host.tabs(&["A.md"]);
    assert_eq!(host.text(), "aone");
    assert_eq!(fs::read_to_string(dir.path().join("B.md")).unwrap(), "two");
    assert_eq!(
        fs::read_to_string(dir.path().join("C.md")).unwrap(),
        "cthree"
    );
    host.keys("cmd-alt-shift-t");
    assert_eq!(host.text(), "cthree");
}

#[test]
fn numbered_drafts_keep_their_names_when_an_earlier_tab_closes() {
    let mut host = Host::new();
    host.keys("cmd-t cmd-t");
    assert_eq!(host.update(|app, _, _| app.current_name()), "Untitled 3.md");
    host.keys("ctrl-tab cmd-w");
    assert_eq!(host.update(|app, _, _| app.current_name()), "Untitled 2.md");
    host.keys("ctrl-tab");
    assert_eq!(host.update(|app, _, _| app.current_name()), "Untitled 3.md");
}

#[test]
fn same_name_drafts_are_distinct_and_a_folder_switch_never_shadows_search() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first");
    let other = dir.path().join("other");
    let a = put(&first, "Team/Notes.md", "first");
    let b = put(&other, "Team/Notes.md", "second");
    let mut host = Host::new();
    host.choose(&first);
    host.open("Team/Notes.md");
    host.keys("cmd-a k e p l e r");
    host.open("Team/Notes.md");
    assert!(!host.cx.has_pending_prompt());
    assert_eq!(host.text(), "kepler");
    host.choose(&other);
    host.another("Team/Notes.md");
    host.tabs(&["Notes.md", "Notes.md"]);
    assert_eq!(host.text(), "second");
    host.update(|app, _, _| {
        assert_eq!(app.workspace_notes().count(), 1);
        assert!(app.save_label().ends_with("other/Team/Notes.md"));
    });
    host.keys("x cmd-p k e p l e r");
    host.search_delay();
    assert!(host.matches().is_empty());
    host.keys("escape ctrl-tab");
    assert_eq!(host.current(), None);
    assert_eq!(host.text(), "kepler");
    host.keys("cmd-s ctrl-tab");
    assert_eq!(fs::read_to_string(a).unwrap(), "kepler");
    assert_eq!(fs::read_to_string(b).unwrap(), "second");
    assert_eq!(host.text(), "xsecond");
}

#[test]
fn links_reuse_other_live_notes_and_jump_within_their_current_text() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Body\n\n# Section\nText");
    put(dir.path(), "B.md", "[Go](A.md#section)");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("p r e f i x");
    host.another("B.md");
    host.keys("cmd-end enter x");
    host.keys("f6 enter");
    host.tabs(&["A.md", "B.md"]);
    assert!(!host.cx.has_pending_prompt());
    assert_eq!(host.text(), "prefixBody\n\n# Section\nText");
    host.update(|app, _, cx| {
        let editor = app.editor.read(cx);
        assert_eq!(
            editor.input.range().start,
            editor.input.text().find("Section").unwrap()
        );
    });
    host.keys("ctrl-tab");
    assert!(host.text().ends_with('x'));
}

#[test]
fn the_split_inspector_tracks_each_notes_mode_read_only_flag_and_undo_history() {
    let dir = tempfile::tempdir().unwrap();
    let a = "# Lens\n\n- [ ] Align";
    let b = "# Mirror\n\n- [ ] Clean";
    put(dir.path(), "A.md", a);
    put(dir.path(), "B.md", b);
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("ctrl-cmd-/ ctrl-cmd-r");
    host.keys("ctrl-cmd-i right");
    host.keys("ctrl-shift-down");
    host.keys("tab");
    host.keys("shift-tab");
    let prefs = host.update(|app, _, cx| {
        let e = app.editor.read(cx);
        assert!(e.is_source_mode() && e.input.session.is_read_only());
        app.inspector.settings.clone()
    });
    host.keys("down space");
    assert_eq!(host.text(), a);
    host.another("B.md");
    host.update(|app, _, cx| {
        let e = app.editor.read(cx);
        assert!(!e.is_source_mode() && !e.input.session.is_read_only());
        assert_eq!(app.inspector.settings, prefs);
    });
    host.keys("ctrl-cmd-i down space");
    assert_eq!(host.text(), b.replace("[ ]", "[x]"));
    host.keys("ctrl-tab");
    host.update(|app, _, cx| {
        let e = app.editor.read(cx);
        assert!(e.is_source_mode() && e.input.session.is_read_only());
        assert_eq!(app.inspector.settings, prefs);
    });
    assert_eq!(host.text(), a);
    host.keys("ctrl-tab cmd-z");
    assert_eq!(host.text(), b);
}

#[test]
fn explicit_open_can_reload_foreground_after_a_conflict_but_reuses_a_parked_draft() {
    let dir = tempfile::tempdir().unwrap();
    let a = put(dir.path(), "A.md", "old");
    put(dir.path(), "B.md", "second");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("x");
    host.another("B.md");
    host.keys("y");
    fs::write(&a, "external").unwrap();
    for foreground in [false, true] {
        host.keys("cmd-o");
        host.cx
            .simulate_path_prompt_response(|_| Some(vec![a.clone()]));
        host.draw();
        assert_eq!(host.cx.has_pending_prompt(), foreground);
        assert_eq!(host.text(), "xold");
    }
    host.answer("Discard");
    assert_eq!(host.text(), "external");
    host.keys("ctrl-tab");
    assert_eq!(host.text(), "ysecond");
}

#[test]
fn reopen_closed_notes_refuses_a_replacement_symlink_in_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let a = put(&root, "A.md", "alpha");
    let outside = put(dir.path(), "different.md", "outside");
    let mut host = Host::new();
    host.choose(&root);
    host.open("A.md");
    host.keys("cmd-w");
    fs::remove_file(&a).unwrap();
    symlink(outside, a).unwrap();
    host.keys("cmd-alt-shift-t");
    host.answer("OK");
    host.tabs(&["Untitled.md"]);
    assert_eq!(host.text(), "");
}
