use super::*;
use crate::standalone::tabs::Direction::{self, Back, Forward};

fn workspace() -> (tempfile::TempDir, PathBuf, Store, Host) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    for (name, body) in [
        ("A.md", "one"),
        ("B.md", "two"),
        ("C.md", "three"),
        ("D.md", "four"),
    ] {
        put(&root, name, body);
    }
    let h = Host::restart(&root, &store);
    (dir, root, store, h)
}

impl Host {
    fn trail(&mut self, before: &str, now: &str, after: &str) {
        self.update(|app, _, _| {
            let at = app.editor.entity_id();
            let target = |dir: Direction| {
                app.tabs
                    .destination(at, dir)
                    .and_then(Path::file_name)
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string()
            };
            assert_eq!(
                (target(Back), app.file.name(), target(Forward)),
                (before.to_owned(), now.to_owned(), after.to_owned())
            );
        });
    }
}

#[test]
fn back_and_forward_move_only_the_current_tab_and_a_new_open_branches() {
    let (_dir, _, _, mut h) = workspace();
    h.open("A.md");
    h.trail("", "A.md", "");
    h.open("B.md");
    h.open("C.md");
    h.open("C.md");
    h.trail("B.md", "C.md", "");
    h.keys("cmd-alt-left");
    h.trail("A.md", "B.md", "C.md");
    h.another("D.md");
    h.trail("", "D.md", "");
    h.keys("cmd-alt-left cmd-alt-right");
    h.trail("", "D.md", "");
    h.keys("ctrl-tab");
    h.trail("A.md", "B.md", "C.md");
    h.keys("cmd-alt-right");
    h.trail("B.md", "C.md", "");
    h.keys("cmd-alt-left");
    h.keys("cmd-alt-left");
    h.trail("", "A.md", "B.md");
    h.open("C.md");
    h.trail("A.md", "C.md", "");
    h.keys("cmd-alt-right");
    h.tabs(&["C.md", "D.md"]);
}

#[test]
fn a_history_read_requires_a_successful_decision_and_a_current_target() {
    let (_dir, root, _, mut h) = workspace();
    h.use_manual_save();
    h.open("A.md");
    h.open("B.md");
    h.keys("x cmd-alt-left");
    h.answer("Cancel");
    h.trail("A.md", "B.md", "");
    h.keys("cmd-alt-left");
    fs::remove_file(root.join("A.md")).unwrap();
    symlink(root.join("D.md"), root.join("A.md")).unwrap();
    h.answer("Discard");
    h.answer("OK");
    h.trail("A.md", "B.md", "");
    assert_eq!(h.text(), "xtwo");
    fs::remove_file(root.join("A.md")).unwrap();
    fs::write(root.join("A.md"), "updated first").unwrap();
    h.keys("cmd-alt-left");
    h.answer("Save");
    assert_eq!(fs::read_to_string(root.join("B.md")).unwrap(), "xtwo");
    h.trail("", "A.md", "B.md");
    assert_eq!(h.text(), "updated first");
    h.keys("cmd-alt-right");
    assert_eq!(h.text(), "xtwo");
    h.keys("z cmd-alt-left");
    h.answer("Discard");
    h.keys("cmd-alt-right");
    assert_eq!(h.text(), "xtwo");
}

#[test]
fn superseded_history_read_does_not_consume_a_step_or_replace_newer_typing() {
    let (_dir, _, _, mut h) = workspace();
    h.open("A.md");
    h.open("B.md");
    h.update(|app, w, cx| {
        app.navigate(Back, w, cx);
        app.editor.update(cx, |e, cx| {
            e.input.replace(None, "late ").unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.trail("A.md", "B.md", "");
    assert_eq!(h.text(), "late two");
    h.keys("cmd-z");
    h.update(|app, w, cx| {
        app.navigate(Back, w, cx);
        app.request_note(Arc::from(Path::new("C.md")), true, w, cx);
    });
    h.draw();
    h.trail("B.md", "C.md", "");
    h.update(|app, w, cx| {
        app.navigate(Back, w, cx);
        app.close_active_tab(w, cx);
    });
    h.draw();
    h.trail("", "Untitled.md", "");
}

#[test]
fn restart_remembers_both_stacks_and_each_passage_after_an_insertion() {
    let (dir, root, store, mut h) = workspace();
    let original = (0..160)
        .map(|i| format!("Line {i} of the log\n"))
        .collect::<String>();
    fs::write(root.join("A.md"), &original).unwrap();
    h.open("A.md");
    h.keys("ctrl-cmd-/");
    let offset = original.find("Line 85").unwrap();
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let rev = e.input.session.snapshot().revision;
            let set = SelectionSet::new(
                vec![Selection::caret(10), Selection::range(offset + 7, offset)],
                1,
            )
            .unwrap();
            e.input.session.select_many(rev, set).unwrap();
            e.restore_scroll_position(81, 2.);
            cx.notify();
        })
    });
    h.draw();
    h.open("B.md");
    h.open("C.md");
    h.keys("cmd-alt-left");
    h.trail("A.md", "B.md", "C.md");
    h.quit();
    drop(h);
    let json = fs::read_to_string(session_file(&dir.path().join("prefs"), &root)).unwrap();
    assert!(!json.contains("of the log") && !json.contains(root.to_str().unwrap()));
    let prefix = "# New observations\n\n";
    fs::write(root.join("A.md"), format!("{prefix}{original}")).unwrap();
    let mut r = Host::restart(&root, &store);
    r.trail("A.md", "B.md", "C.md");
    r.keys("cmd-alt-left");
    r.update(|app, w, cx| {
        let e = app.editor.read(cx);
        assert!(e.has_focus(w));
        assert_eq!(e.mode(), EditorMode::Source);
        assert_eq!(e.input.session.selections().primary_index(), 1);
        assert_eq!(
            e.input.session.selection(),
            Selection::range(offset + 7 + prefix.len(), offset + prefix.len())
        );
        assert_eq!(e.scroll_position().0, 83);
    });
    r.keys("cmd-alt-right");
    r.keys("cmd-alt-right");
    r.trail("B.md", "C.md", "");
}

#[test]
fn back_to_another_tabs_live_note_keeps_both_tab_histories_through_restart() {
    let (_dir, root, store, mut h) = workspace();
    h.open("A.md");
    h.keys("right");
    h.open("B.md");
    h.another("A.md");
    h.keys("cmd-end x ctrl-tab");
    h.keys("cmd-alt-left");
    h.trail("", "A.md", "B.md");
    h.tabs(&["A.md", "A.md"]);
    h.same_note("onex", true);
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.range(), 1..1));
    h.keys("ctrl-tab");
    h.trail("", "A.md", "");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.range(), 4..4));
    h.persist();
    drop(h);
    let mut r = Host::restart(&root, &store);
    r.tabs(&["A.md", "A.md"]);
    r.same_note("onex", true);
    r.keys("ctrl-tab");
    r.trail("", "A.md", "B.md");
    r.keys("cmd-alt-right");
    r.tabs(&["B.md", "A.md"]);
    assert!(!r.cx.has_pending_prompt());
    r.keys("ctrl-tab");
    assert_eq!(r.text(), "onex");
}

#[test]
fn a_rename_remaps_historical_targets_and_trash_prunes_them() {
    let (_dir, root, _, mut h) = workspace();
    h.open("A.md");
    h.open("B.md");
    h.open("C.md");
    let item = |app: &AppView, key: &str| {
        let tree = &app.explorer.tree;
        tree.rows[tree.position(Path::new(key)).unwrap()]
            .item()
            .unwrap()
            .clone()
    };
    h.update(|app, w, cx| {
        app.relocate(
            vec![item(app, "B.md")],
            Destination::Rename("Moved.md".into()),
            w,
            cx,
        )
    });
    h.draw();
    h.trail("Moved.md", "C.md", "");
    h.keys("cmd-alt-left");
    assert_eq!(h.text(), "two");
    h.trail("A.md", "Moved.md", "C.md");
    let dest = _dir.path().join("removed");
    h.update(|app, w, cx| {
        app.trash_selection(
            vec![item(app, "A.md")],
            move |folder, plan| {
                folder.trash_with(plan, |src, _| {
                    fs::rename(src, &dest)?;
                    Ok(Some(dest.clone()))
                })
            },
            w,
            cx,
        )
    });
    h.draw();
    h.answer("Move to Trash");
    assert!(!root.join("A.md").exists());
    h.trail("", "Moved.md", "C.md");
}

#[test]
fn moving_a_tab_to_a_new_pane_preserves_its_history_through_reload_and_restart() {
    use crate::standalone::tabs::Placement;
    let (_dir, root, store, mut h) = workspace();
    h.open("A.md");
    h.open("B.md");
    h.another("C.md");
    h.open("D.md");
    h.update(|app, w, cx| app.place_tab(app.editor.entity_id(), Placement::Split(1), w, cx));
    h.draw();
    h.trail("C.md", "D.md", "");
    h.keys("cmd-alt-left");
    h.columns(&["B.md", "C.md"], "C.md");
    h.trail("", "C.md", "D.md");
    h.keys("ctrl-tab x");
    fs::write(root.join("B.md"), "updated").unwrap();
    h.keys("cmd-s");
    h.update(|app, w, cx| app.resolve_review(crate::standalone::external::Choice::Disk, w, cx));
    h.answer("Use Disk");
    h.trail("A.md", "B.md", "");
    h.persist();
    drop(h);
    let mut r = Host::restart(&root, &store);
    r.columns(&["B.md", "C.md"], "B.md");
    r.trail("A.md", "B.md", "");
    r.keys("cmd-alt-left ctrl-tab cmd-alt-right");
    r.columns(&["A.md", "D.md"], "D.md");
}

#[test]
fn restore_skips_history_that_went_missing_or_became_a_symlink() {
    let (_dir, root, store, mut h) = workspace();
    for file in ["A.md", "B.md", "C.md", "D.md"] {
        h.open(file);
    }
    h.persist();
    drop(h);
    fs::remove_file(root.join("B.md")).unwrap();
    fs::remove_file(root.join("C.md")).unwrap();
    symlink(root.join("A.md"), root.join("C.md")).unwrap();
    let mut r = Host::restart(&root, &store);
    r.trail("A.md", "D.md", "");
    r.keys("cmd-alt-left");
    r.trail("", "A.md", "D.md");
    assert_eq!(r.text(), "one");
}

#[test]
fn pending_back_in_a_hidden_tab_cannot_steal_selection_or_replace_a_new_live_draft() {
    let (_dir, _, _, mut h) = workspace();
    h.open("A.md");
    h.open("B.md");
    h.another("D.md");
    h.keys("ctrl-tab");
    h.update(|app, w, cx| {
        app.navigate(Back, w, cx);
        app.cycle_tab(false, w, cx);
        app.editor.update(cx, |e, cx| {
            e.input.replace(None, "edit ").unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.tabs(&["A.md", "D.md"]);
    h.trail("", "D.md", "");
    assert_eq!(h.text(), "edit four");
    h.update(|app, w, cx| {
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new("D.md")));
    });
    h.keys("ctrl-tab");
    h.trail("", "A.md", "B.md");
    assert_eq!(h.text(), "one");
}

#[test]
fn closing_a_sibling_during_back_does_not_discard_the_only_remaining_draft() {
    let (_dir, _, _, mut h) = workspace();
    h.use_manual_save();
    h.open("A.md");
    h.open("B.md");
    h.mirror();
    h.keys("ctrl-tab x");
    h.update(|app, w, cx| {
        app.navigate(Back, w, cx);
        app.cycle_tab(false, w, cx);
        app.close_active_tab(w, cx);
    });
    h.draw();
    h.tabs(&["B.md"]);
    h.same_note("xtwo", true);
    h.trail("A.md", "B.md", "");
}

#[test]
fn separate_ordinary_opens_complete_in_their_issuing_tabs_and_persist() {
    let (_dir, root, store, mut h) = workspace();
    h.open("A.md");
    h.another("B.md");
    h.update(|app, w, cx| {
        app.request_note(Arc::from(Path::new("C.md")), true, w, cx);
        app.cycle_tab(true, w, cx);
        app.request_note(Arc::from(Path::new("D.md")), true, w, cx);
    });
    h.draw();
    h.tabs(&["D.md", "C.md"]);
    h.trail("A.md", "D.md", "");
    assert_eq!(h.current().unwrap(), Path::new("D.md"));
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.trail("A.md", "D.md", "");
    h.keys("ctrl-tab");
    h.trail("B.md", "C.md", "");
    h.keys("cmd-alt-left ctrl-tab cmd-alt-left");
    h.tabs(&["A.md", "B.md"]);
}

#[test]
fn simultaneous_opens_of_one_path_share_a_document_but_keep_their_own_history() {
    let (_dir, _, _, mut h) = workspace();
    h.open("A.md");
    h.another("B.md");
    h.update(|app, w, cx| {
        for _ in 0..2 {
            app.request_note(Arc::from(Path::new("C.md")), true, w, cx);
            app.cycle_tab(false, w, cx);
        }
    });
    h.draw();
    h.tabs(&["C.md", "C.md"]);
    h.trail("B.md", "C.md", "");
    h.keys("x");
    h.same_note("xthree", true);
    h.keys("ctrl-tab");
    h.trail("A.md", "C.md", "");
    h.keys("cmd-alt-left");
    h.tabs(&["A.md", "C.md"]);
    h.keys("ctrl-tab");
    assert_eq!(h.text(), "xthree");
}

#[test]
fn a_newer_visit_closed_origin_or_folder_switch_drops_a_late_ordinary_open() {
    let (dir, _, _, mut h) = workspace();
    h.open("A.md");
    h.open("B.md");
    h.another("C.md");
    h.keys("ctrl-tab");
    h.update(|app, w, cx| {
        app.request_note(Arc::from(Path::new("D.md")), true, w, cx);
        app.navigate(Back, w, cx);
    });
    h.draw();
    h.trail("", "A.md", "B.md");
    h.update(|app, w, cx| {
        app.request_note(Arc::from(Path::new("D.md")), true, w, cx);
        app.close_active_tab(w, cx);
    });
    h.draw();
    h.tabs(&["C.md"]);
    let next = dir.path().join("elsewhere");
    put(&next, "D.md", "unrelated");
    h.update(|app, w, cx| {
        app.request_note(Arc::from(Path::new("D.md")), true, w, cx);
        app.choose_folder(next, w, cx);
    });
    h.draw();
    h.tabs(&["C.md"]);
    assert_eq!(h.text(), "three");
    assert!(h.current().is_none());
}

#[test]
fn yaml_position_after_back_split_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    let src = "---\ncolor: vermilion\n---\nBody";
    put(&root, "A.md", src);
    put(&root, "B.md", "Other");
    let mut h = Host::restart(&root, &store);
    let pos = |h: &mut Host| {
        h.update(|app, _, cx| {
            let e = app.editor.read(cx);
            (e.frontmatter_source(), e.input.range().start)
        })
    };
    let expected = (true, src.find("vermilion").unwrap());
    h.keys("cmd-p v e r m i l i o n");
    h.search_delay();
    h.keys("enter");
    assert_eq!(pos(&mut h), expected);
    h.open("B.md");
    h.keys("cmd-alt-left");
    assert_eq!(h.current().unwrap(), Path::new("A.md"));
    assert_eq!(pos(&mut h), expected);
    h.mirror();
    assert_eq!(pos(&mut h), expected);
    h.keys("ctrl-tab");
    assert_eq!(pos(&mut h), expected);
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    assert_eq!(h.current().unwrap(), Path::new("A.md"));
    assert_eq!(pos(&mut h), expected);
    h.update(|app, w, cx| app.set_details_yaml(false, w, cx));
    h.draw();
    assert_eq!(pos(&mut h), (false, src.find("Body").unwrap()));
    h.keys("ctrl-tab");
    assert_eq!(pos(&mut h), expected);
}

#[test]
fn closing_the_board_joins_file_reopen_order_but_hiding_it_preserves_the_draft() {
    let (_dir, root, _, mut h) = workspace();
    h.use_manual_save();
    h.open("A.md");
    h.keys("cmd-end x");
    h.keys("cmd-alt-t");
    h.keys("cmd-alt-t");
    h.update(|app, _, _| {
        assert!(app.tabs.board && !app.tasks.shown);
        assert!(!app.can_reopen_tab());
    });
    h.another("B.md");
    h.keys("cmd-w");
    h.keys("cmd-alt-t");
    h.keys("cmd-w");
    h.update(|app, _, cx| {
        assert!(!app.tabs.board && !app.tasks.shown && app.changed(cx));
        assert!(app.can_reopen_tab());
    });
    h.keys("cmd-shift-t");
    h.update(|app, w, _| {
        assert!(app.tabs.board && app.tasks.shown && app.tasks.focus.is_focused(w));
    });
    h.keys("cmd-alt-t");
    assert_eq!(h.text(), "onex");
    h.keys("cmd-shift-t");
    h.tabs(&["A.md", "B.md"]);
    assert_eq!(h.text(), "two");
    assert!(!h.update(|app, _, _| app.can_reopen_tab()));
    h.keys("ctrl-shift-tab");
    assert_eq!(h.text(), "onex");
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), "one");
}

#[test]
fn close_other_tabs_remembers_the_board_only_after_all_drafts_are_resolved() {
    let (dir, _, _, mut h) = workspace();
    h.use_manual_save();
    h.open("A.md");
    let keep = h.update(|app, _, _| app.editor.entity_id());
    h.another("B.md");
    h.keys("x");
    h.keys("cmd-alt-t");
    let close_others = |h: &mut Host| {
        h.update(|app, w, cx| app.close_many(Some(keep), Vec::new(), w, cx));
        h.draw();
    };
    close_others(&mut h);
    h.answer("Cancel");
    h.update(|app, _, _| assert!(app.tabs.board && !app.can_reopen_tab()));
    h.tabs(&["A.md", "B.md"]);
    close_others(&mut h);
    h.answer("Discard");
    h.tabs(&["A.md"]);
    h.update(|app, _, _| assert!(!app.tabs.board && app.can_reopen_tab()));
    h.keys("cmd-shift-t");
    assert_eq!(h.text(), "two");
    h.keys("cmd-shift-t");
    h.update(|app, _, _| assert!(app.tasks.shown && !app.can_reopen_tab()));
    h.keys("cmd-w");
    h.keys("cmd-alt-t");
    h.update(|app, _, _| assert!(app.tasks.shown && !app.can_reopen_tab()));
    h.keys("cmd-w");
    assert!(h.update(|app, _, _| app.can_reopen_tab()));
    let other = dir.path().join("other");
    put(&other, "Other.md", "other workspace");
    h.switch_to(Some(&other));
    h.update(|app, _, _| assert!(!app.tabs.board && !app.can_reopen_tab()));
}

#[test]
fn reopen_follows_the_original_pane_after_reordering_and_falls_back_when_it_closed() {
    let (_dir, _, _, mut h) = workspace();
    h.narrow(1500.);
    h.open("A.md");
    h.another("B.md");
    h.split(1);
    h.another("C.md");
    h.open("D.md");
    h.keys("cmd-w");
    h.columns(&["A.md", "B.md"], "B.md");

    // Move the original pane, then request reopen from its neighbor in
    // the combined strip. History belongs to the restored view.
    h.split(0);
    h.keys("ctrl-tab");
    h.columns(&["B.md", "A.md"], "A.md");
    h.narrow(168.);
    h.update(|app, _, _| assert!(app.tabs.combined()));
    h.keys("cmd-alt-shift-t");
    h.trail("C.md", "D.md", "");
    h.narrow(1500.);
    h.tabs(&["B.md", "D.md", "A.md"]);
    h.columns(&["D.md", "A.md"], "D.md");

    h.keys("ctrl-tab cmd-w");
    h.columns(&["D.md"], "D.md");
    h.keys("cmd-alt-shift-t");
    h.columns(&["A.md"], "A.md");
    h.tabs(&["B.md", "D.md", "A.md"]);
}

#[test]
fn cancelled_or_failed_reopen_can_retry_without_losing_the_closed_views_history() {
    let (_dir, root, _, mut h) = workspace();
    h.open("A.md");
    h.another("B.md");
    h.open("C.md");
    h.keys("cmd-w");
    h.update(|app, w, cx| {
        app.reopen_tab(w, cx);
        app.editor.update(cx, |e, cx| {
            e.input.replace(None, "later ").unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.tabs(&["A.md"]);
    assert_eq!(h.text(), "later one");
    h.keys("cmd-z");
    let path = root.join("C.md");
    fs::remove_file(&path).unwrap();
    symlink(root.join("D.md"), &path).unwrap();
    h.keys("cmd-alt-shift-t");
    h.answer("OK");
    h.tabs(&["A.md"]);
    assert!(h.update(|app, _, _| app.can_reopen_tab()));
    fs::remove_file(&path).unwrap();
    fs::write(&path, "recovered").unwrap();
    h.keys("cmd-alt-shift-t");
    h.tabs(&["A.md", "C.md"]);
    h.trail("B.md", "C.md", "");
    assert_eq!(h.text(), "recovered");
    assert!(!h.update(|app, _, _| app.can_reopen_tab()));
}

#[test]
fn missing_last_tab_remains_first_until_success_and_reopens_append_to_the_pane() {
    let (_dir, root, _, mut h) = workspace();
    h.open("A.md");
    h.another("B.md");
    h.another("C.md");
    h.another("D.md");
    h.keys("cmd-w cmd-w ctrl-tab");
    h.tabs(&["A.md", "B.md"]);
    assert_eq!(h.text(), "one");
    fs::remove_file(root.join("C.md")).unwrap();
    h.keys("cmd-shift-t");
    h.answer("OK");
    h.tabs(&["A.md", "B.md"]);
    assert_eq!(h.text(), "one");
    put(&root, "C.md", "back on disk");
    h.keys("cmd-shift-t");
    h.tabs(&["A.md", "B.md", "C.md"]);
    assert_eq!(h.text(), "back on disk");
    h.keys("cmd-shift-t");
    h.tabs(&["A.md", "B.md", "C.md", "D.md"]);
    assert!(!h.update(|app, _, _| app.can_reopen_tab()));
}

#[test]
fn reopening_a_virtual_day_never_creates_a_file_and_reads_a_later_note() {
    let (_dir, root, _, mut h) = workspace();
    let name = "2024-02-29.md";
    let day = root.join(name);
    h.open("A.md");
    h.update(|app, w, cx| app.open_date("2024-02-29".parse().unwrap(), w, cx));
    h.draw();
    h.keys("cmd-w cmd-shift-t");
    h.tabs(&["A.md", name]);
    h.update(|app, w, cx| {
        assert!(app.file.empty_day.is_some());
        assert!(app.editor.read(cx).input.session.is_read_only());
        assert!(app.editor.read(cx).has_focus(w));
    });
    h.keys("cmd-w");
    assert!(!day.exists());
    symlink(root.join("B.md"), &day).unwrap();
    h.keys("cmd-shift-t");
    h.answer("OK");
    h.tabs(&["A.md"]);
    fs::remove_file(&day).unwrap();
    put(&root, name, "written later");
    h.keys("cmd-shift-t");
    h.tabs(&["A.md", name]);
    assert_eq!(h.text(), "written later");
    h.update(|app, _, cx| {
        assert!(app.file.empty_day.is_none());
        assert!(!app.editor.read(cx).input.session.is_read_only());
        assert!(!app.can_reopen_tab());
    });
}

#[test]
fn reopens_an_external_file_without_following_a_replacement_link() {
    let (dir, root, _, mut h) = workspace();
    let path = put(dir.path(), "Outside.md", "external");
    h.open("A.md");
    h.update(|app, w, cx| app.add_tab(Document::load(&path, false).unwrap(), true, w, cx));
    h.draw();
    h.keys("cmd-w");
    fs::remove_file(&path).unwrap();
    symlink(root.join("B.md"), &path).unwrap();
    h.keys("cmd-shift-t");
    h.answer("OK");
    h.tabs(&["A.md"]);
    fs::remove_file(&path).unwrap();
    fs::write(&path, "original location").unwrap();
    h.keys("cmd-shift-t");
    h.tabs(&["A.md", "Outside.md"]);
    assert_eq!(h.text(), "original location");
}

#[test]
fn reopening_shared_views_keeps_their_history_and_uses_the_surviving_live_draft() {
    let (_dir, root, store, mut h) = workspace();
    h.use_manual_save();
    h.open("A.md");
    h.open("B.md");
    h.keys("ctrl-cmd-/ cmd-end");
    h.mirror();
    h.keys("ctrl-tab cmd-w");
    h.tabs(&["B.md"]);
    h.keys("cmd-end x cmd-shift-t");
    h.tabs(&["B.md", "B.md"]);
    h.trail("A.md", "B.md", "");
    h.same_note("twox", true);
    h.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).mode(), EditorMode::Source);
        assert!(!app.can_reopen_tab());
    });
    h.keys("cmd-end y");
    h.same_note("twoxy", true);
    h.keys("ctrl-tab");
    h.trail("", "B.md", "");
    h.persist();
    drop(h);
    assert_eq!(fs::read_to_string(root.join("B.md")).unwrap(), "two");
    let mut h = Host::restart(&root, &store);
    h.tabs(&["B.md", "B.md"]);
    h.same_note("twoxy", true);
    h.keys("ctrl-tab");
    h.trail("A.md", "B.md", "");
    h.keys("cmd-alt-left");
    h.tabs(&["B.md", "A.md"]);
    h.keys("ctrl-tab");
    assert_eq!(h.text(), "twoxy");
}

#[test]
fn each_closed_view_reopens_once_even_if_the_file_was_opened_manually() {
    let (_dir, _, _, mut h) = workspace();
    h.open("A.md");
    h.open("B.md");
    h.mirror();
    h.keys("cmd-w cmd-w");
    h.tabs(&["Untitled.md"]);
    h.open("B.md");
    h.keys("cmd-shift-t");
    h.tabs(&["B.md", "B.md"]);
    h.trail("A.md", "B.md", "");
    h.keys("cmd-shift-t");
    h.tabs(&["B.md", "B.md", "B.md"]);
    h.trail("", "B.md", "");
    assert!(!h.update(|app, _, _| app.can_reopen_tab()));
}

#[test]
fn reopen_closed_note_restores_reading_position_and_both_history_directions() {
    let (_dir, root, _, mut h) = workspace();
    let original = (0..160)
        .map(|i| format!("Line {i} of the log\n"))
        .collect::<String>();
    fs::write(root.join("B.md"), &original).unwrap();
    h.open("A.md");
    h.open("B.md");
    h.open("C.md");
    h.keys("cmd-alt-left");
    h.keys("ctrl-cmd-/");
    h.trail("A.md", "B.md", "C.md");
    let offset = original.find("Line 85").unwrap();
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let rev = e.input.session.snapshot().revision;
            let set = SelectionSet::new(
                vec![Selection::caret(10), Selection::range(offset + 7, offset)],
                1,
            )
            .unwrap();
            e.input.session.select_many(rev, set).unwrap();
            e.restore_scroll_position(81, 2.);
            cx.notify();
        });
    });
    h.draw();
    h.keys("cmd-w");
    let prefix = "# New observations\n\n";
    fs::write(root.join("B.md"), format!("{prefix}{original}")).unwrap();
    let rename = |app: &mut AppView,
                  w: &mut Window,
                  cx: &mut Context<AppView>,
                  before: &str,
                  after: &str| {
        let tree = &app.explorer.tree;
        let item = tree.rows[tree.position(Path::new(before)).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.relocate(vec![item], Destination::Rename(after.into()), w, cx);
    };
    h.update(|app, w, cx| rename(app, w, cx, "A.md", "Earlier.md"));
    h.draw();
    h.update(|app, w, cx| rename(app, w, cx, "B.md", "Log.md"));
    h.draw();
    h.keys("cmd-alt-shift-t");
    h.tabs(&["Log.md"]);
    h.trail("Earlier.md", "Log.md", "C.md");
    assert_eq!(h.text(), format!("{prefix}{original}"));
    h.update(|app, w, cx| {
        let e = app.editor.read(cx);
        assert!(e.has_focus(w));
        assert_eq!(e.mode(), EditorMode::Source);
        assert_eq!(e.input.session.selections().primary_index(), 1);
        assert_eq!(
            e.input.session.selection(),
            Selection::range(offset + 7 + prefix.len(), offset + prefix.len())
        );
        assert_eq!(e.scroll_position().0, 83);
    });
    h.keys("cmd-alt-left");
    h.trail("", "Earlier.md", "Log.md");
    h.keys("cmd-alt-right");
    h.keys("cmd-alt-right");
    h.trail("Log.md", "C.md", "");
}

#[test]
fn reopen_notes_closed_together_keeps_view_state_and_discards_unsaved_text() {
    let (_dir, _, _, mut h) = workspace();
    h.open("A.md");
    h.another("B.md");
    h.keys("ctrl-cmd-/ cmd-end x");
    h.another("C.md");
    let keep = h.update(|app, _, _| app.editor.entity_id());
    h.update(|app, w, cx| app.close_many(Some(keep), Vec::new(), w, cx));
    h.draw();
    h.answer("Discard");
    h.tabs(&["C.md"]);
    h.keys("cmd-alt-shift-t");
    h.tabs(&["C.md", "B.md"]);
    assert_eq!(h.text(), "two");
    h.update(|app, _, cx| {
        let e = app.editor.read(cx);
        assert_eq!(e.mode(), EditorMode::Source);
        assert_eq!(e.input.range(), 3..3);
        assert!(!app.changed(cx));
    });
    h.keys("cmd-alt-shift-t");
    h.tabs(&["C.md", "B.md", "A.md"]);
    assert_eq!(h.text(), "one");
}
