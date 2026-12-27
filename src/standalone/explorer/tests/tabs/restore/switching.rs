use super::*;

impl Host {
    pub(super) fn switch_to(&mut self, root: Option<&Path>) {
        self.keys("cmd-alt-o");
        self.cx.simulate_path_prompt_response(|options| {
            assert!(options.directories && !options.files && !options.multiple);
            root.map(|p| vec![p.to_owned()])
        });
        self.draw();
    }
    fn switch_recent(&mut self, index: usize) {
        self.update(|app, w, cx| {
            let recent = app.explorer.roots[index].clone();
            app.request_switch(recent.path.clone(), Some(recent), w, cx);
        });
        self.draw();
    }
    fn root_is(&mut self, root: &Path) {
        self.update(|app, _, _| {
            assert!(!app.busy && !app.explorer.switching());
            assert_eq!(
                app.explorer.root(),
                Some(root.canonicalize().unwrap().as_path())
            );
        });
    }
}
#[test]
fn switch_restores_each_root_tabs_history_focus_and_shared_drafts_without_saving_notes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("First");
    let other = dir.path().join("Second");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(false).unwrap();
    let first = put(&root, "A.md", "first");
    put(&root, "B.md", "before");
    let second = put(&other, "A.md", "second");
    let mut h = Host::restart(&root, &store);
    h.open("B.md");
    h.open("A.md");
    h.mirror();
    h.keys("x");
    let first_id = h.update(|app, _, _| app.file.id);
    h.switch_to(None);
    h.root_is(&root);
    h.switch_to(Some(&other));
    h.answer("Cancel");
    h.root_is(&root);
    h.same_note("xfirst", true);
    h.switch_to(Some(&other));
    h.answer("Keep Drafts and Switch");
    h.root_is(&other);
    assert_eq!(h.text(), "");
    h.update(|app, _, _| assert_eq!(app.tabs.panes.len(), 1));
    h.open("A.md");
    h.keys("y");
    h.switch_recent(1);
    h.answer("Keep Drafts and Switch");
    h.root_is(&root);
    h.tabs(&["A.md", "A.md"]);
    h.same_note("xfirst", true);
    h.update(|app, _, _| {
        assert_eq!(app.file.id, first_id);
        assert_eq!(app.tabs.position(app.editor.entity_id()), Some((1, 0)));
    });
    h.keys("ctrl-tab cmd-alt-left");
    assert_eq!(h.text(), "before");
    h.switch_recent(1);
    h.answer("Keep Drafts and Switch");
    h.root_is(&other);
    assert_eq!(h.text(), "ysecond");
    assert_eq!(fs::read_to_string(&first).unwrap(), "first");
    assert_eq!(fs::read_to_string(&second).unwrap(), "second");
    h.keys("cmd-s");
    h.switch_recent(1);
    h.root_is(&root);
    assert_eq!(h.text(), "before");
    h.keys("ctrl-tab");
    assert_eq!(h.text(), "xfirst");
    assert_eq!(fs::read_to_string(second).unwrap(), "ysecond");
}

#[test]
fn details_forms_end_with_their_views_even_when_a_workspace_reopens_the_same_notes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("First");
    let other = dir.path().join("Second");
    let store = Store::at(&dir.path().join("prefs"));
    let source = "---\ncolor: blue\n---\nbody";
    let a = put(&root, "A.md", source);
    let b = put(&root, "B.md", source);
    put(&other, "A.md", "other");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.another("B.md");
    let mut fields = Vec::new();
    for _ in 0..2 {
        h.update(|app, w, cx| app.edit_property(Some("color"), w, cx));
        h.draw();
        fields.push(h.update(|app, _, cx| app.property_controls(cx).0));
        h.keys("r e d ctrl-tab");
    }
    h.switch_to(Some(&other));
    h.root_is(&other);
    assert!(fields.iter().all(|field| field.upgrade().is_none()));
    h.open("A.md");
    assert_eq!(h.text(), "other");
    h.switch_recent(1);
    h.root_is(&root);
    h.tabs(&["A.md", "B.md"]);
    for path in [b, a] {
        assert_eq!(h.text(), source);
        assert_eq!(fs::read_to_string(path).unwrap(), source);
        h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
        h.keys("ctrl-tab");
    }
}

#[test]
fn failed_recovery_checkpoint_or_bad_destination_preserves_the_original_window() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("First");
    let second = dir.path().join("Second");
    let prefs = dir.path().join("prefs");
    let store = Store::at(&prefs);
    store.save_autosave(false).unwrap();
    put(&root, "A.md", "one");
    put(&second, "B.md", "two");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    let id = h.update(|app, _, _| app.editor.entity_id());
    h.switch_to(Some(&dir.path().join("missing")));
    h.answer("Keep Drafts and Switch");
    h.answer("OK");
    h.root_is(&root);
    h.persist();
    fs::rename(prefs.join("Recovery"), prefs.join("held")).unwrap();
    fs::write(prefs.join("Recovery"), "unrelated").unwrap();
    h.switch_to(Some(&second));
    h.answer("Keep Drafts and Switch");
    h.answer("OK");
    h.root_is(&root);
    h.update(|app, w, cx| {
        assert_eq!(app.editor.entity_id(), id);
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.explorer.roots.len(), 1);
    });
    assert_eq!(h.text(), "xone");
    h.keys("cmd-z");
    assert_eq!(h.text(), "one");
    assert_eq!(
        fs::read_to_string(prefs.join("Recovery")).unwrap(),
        "unrelated"
    );
}

#[test]
fn recent_workspaces_are_bounded_removable_and_reject_a_replaced_or_redirected_root() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::at(&dir.path().join("prefs"));
    let roots: Vec<_> = (0..8)
        .map(|i| {
            let p = dir.path().join(format!("workspace {i}"));
            put(&p, "A.md", "one");
            p.canonicalize().unwrap()
        })
        .collect();
    let mut h = Host::restart(&roots[0], &store);
    for root in &roots[1..] {
        h.switch_to(Some(root));
        h.root_is(root);
    }
    drop(h);
    let mut h = Host::restart(&roots[7], &store);
    h.update(|app, _, _| {
        let choices = app.explorer.roots.clone();
        assert_eq!(choices.len(), 6);
        for (i, entry) in choices.iter().enumerate() {
            assert_eq!(entry.path, roots[7 - i]);
        }
        app.explorer.forget_root(&choices[0]);
        assert_eq!(app.explorer.roots, choices);
        app.explorer.forget_root(&choices[2]);
    });
    assert!(roots[5].join("A.md").is_file());
    fs::rename(&roots[6], dir.path().join("old")).unwrap();
    put(&roots[6], "A.md", "wrong");
    h.switch_recent(1);
    h.answer("OK");
    h.root_is(&roots[7]);
    fs::rename(&roots[6], dir.path().join("replaced")).unwrap();
    symlink(&roots[0], &roots[6]).unwrap();
    h.switch_recent(1);
    h.answer("OK");
    h.root_is(&roots[7]);
    drop(h);
    let mut h = Host::restart(&roots[7], &store);
    h.update(|app, _, _| {
        assert_eq!(app.explorer.roots.len(), 5);
        assert!(app.explorer.roots.iter().all(|r| r.path != roots[5]));
    });
}

#[test]
fn unsaved_untitled_and_board_restore_independently_on_workspace_switch() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::at(&dir.path().join("config"));
    let root = dir.path().join("day");
    let other = dir.path().join("night");
    put(&root, "A.md", "A");
    put(&other, "B.md", "B");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("cmd-t x cmd-alt-t");
    h.switch_to(Some(&other));
    h.answer("Keep Drafts and Switch");
    h.root_is(&other);
    h.update(|app, _, _| assert!(!app.tasks.shown && !app.tabs.board));
    h.open("B.md");
    h.switch_recent(1);
    h.root_is(&root);
    h.update(|app, _, _| assert!(app.tasks.shown && app.tabs.board && !app.inspector.visible));
    h.keys("cmd-alt-t");
    assert_eq!(h.text(), "x");
    h.tabs(&["A.md", "Untitled.md"]);
}

#[test]
fn returning_immediately_after_carrying_a_draft_does_not_restore_stale_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("First");
    let other = dir.path().join("Second");
    let store = Store::at(&dir.path().join("prefs"));
    let note = put(&first, "A.md", "one");
    put(&other, "B.md", "two");
    let mut h = Host::restart(&first, &store);
    h.open("A.md");
    h.keys("a");
    h.choose(&other);
    // The automatic checkpoint for Second has not fired. First still
    // references the draft whose most recent edit is now in Second.
    h.keys("escape b");
    assert_eq!(h.text(), "abone");
    h.switch_recent(1);
    h.answer("Keep Drafts and Switch");
    h.root_is(&first);
    assert_eq!(h.text(), "one");
    h.switch_recent(1);
    h.root_is(&other);
    assert_eq!(h.text(), "abone");
    assert_eq!(fs::read_to_string(note).unwrap(), "one");
}

#[test]
fn open_folder_with_live_tabs_requires_a_choice_before_replacing_a_saved_layout() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("First");
    let second = dir.path().join("Second");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(false).unwrap();
    let note = put(&first, "A.md", "one");
    put(&second, "B.md", "two");
    let mut h = Host::restart(&first, &store);
    h.open("A.md");
    h.mirror();
    h.keys("a");
    h.switch_to(Some(&second));
    h.answer("Keep Drafts and Switch");
    h.open("B.md");
    let browse = |h: &mut Host| {
        h.keys("cmd-shift-o");
        h.cx.simulate_path_prompt_response(|_| Some(vec![first.clone()]));
        h.draw();
        assert_eq!(h.text(), "two");
    };
    browse(&mut h);
    h.answer("Cancel");
    h.root_is(&second);
    browse(&mut h);
    h.answer("Switch Workspace");
    h.root_is(&first);
    h.same_note("aone", true);
    h.switch_recent(1);
    h.answer("Keep Drafts and Switch");
    h.root_is(&second);
    browse(&mut h);
    h.answer("Use Current Tabs");
    h.root_is(&first);
    h.tabs(&["B.md"]);
    h.keys("escape");
    h.update(|app, w, cx| app.recover_drafts(w, cx));
    h.draw();
    assert_eq!(h.text(), "aone");
    assert_eq!(fs::read_to_string(note).unwrap(), "one");
}

#[test]
fn an_edit_arriving_during_the_switch_keeps_the_outgoing_workspace_live() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("First");
    let other = dir.path().join("Second");
    let store = Store::at(&dir.path().join("prefs"));
    let note = put(&first, "A.md", "one");
    put(&other, "B.md", "two");
    let mut h = Host::restart(&first, &store);
    h.open("A.md");
    h.update(|app, w, cx| {
        app.request_switch(other.clone(), None, w, cx);
        assert!(app.explorer.switching());
        app.editor.update(cx, |e, cx| {
            e.input.replace(None, "late ").unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.answer("OK");
    h.root_is(&first);
    assert_eq!(h.text(), "late one");
    assert_eq!(fs::read_to_string(note).unwrap(), "one");
    h.persist();
    drop(h);
    let mut restored = Host::restart(&first, &store);
    assert_eq!(restored.text(), "late one");
}

#[test]
fn a_new_folder_request_only_replaces_an_existing_layout_by_explicit_choice() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Notes");
    let store = Store::at(&dir.path().join("prefs"));
    put(&root, "A.md", "one");
    let mut first = Host::restart(&root, &store);
    first.open("A.md");
    first.persist();
    drop(first);
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.store = store.clone());
    for answer in ["Cancel", "Use Current Tabs"] {
        h.keys("cmd-shift-n");
        h.cx.simulate_path_prompt_response(|_| Some(vec![root.clone()]));
        h.draw();
        h.answer(answer);
        if answer == "Cancel" {
            h.update(|app, _, _| assert!(app.explorer.root().is_none()));
        }
    }
    h.root_is(&root);
    h.keys("x enter");
    assert!(root.join("x").is_dir());
}

#[test]
fn research_untitled_passages_stay_in_the_originating_workspace_after_recovery() {
    use crate::standalone::{explorer::directory::Destination, pdf::fixture};
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("First");
    let other = temp.path().join("Second");
    let store = Store::at(&temp.path().join("prefs"));
    for (root, title) in [(&first, "Lab"), (&other, "Field")] {
        fs::create_dir(root).unwrap();
        fs::write(root.join("Report.pdf"), fixture::document(title, 1, false)).unwrap();
    }
    let mut h = Host::restart(&first, &store);
    let text = "[[Report.pdf#page=1&selection=0,0,0,4|Original]]";
    h.update(|_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned())));
    h.keys("escape ctrl-cmd-/ cmd-v");
    assert_eq!(h.text(), text);
    h.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).mode(),
            obim_native_editor::surface::EditorMode::Source
        );
        assert!(
            app.file
                .accepts_workspace_links(app.explorer.folder.as_ref().unwrap())
        );
    });
    h.keys("ctrl-cmd-/");
    let root_id = h.update(|app, _, _| {
        assert!(app.file.draft_in(app.explorer.folder.as_deref()));
        app.file.draft_root.unwrap()
    });
    h.persist();
    drop(h);
    let mut h = Host::restart(&first, &store);
    assert_eq!(h.text(), text);
    h.update(|app, _, _| assert!(app.file.draft_in(app.explorer.folder.as_deref())));
    h.choose(&other);
    h.root_is(&other);
    h.persist();
    drop(h);
    let mut h = Host::restart(&other, &store);
    h.update(|app, w, cx| {
        assert_eq!(app.file.draft_root, Some(root_id));
        assert!(!app.file.draft_in(app.explorer.folder.as_deref()));
        assert!(
            !app.file
                .accepts_workspace_links(app.explorer.folder.as_ref().unwrap())
        );
        let tree = &app.explorer.tree;
        let item = tree.rows[tree.position(Path::new("Report.pdf")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.relocate(vec![item], Destination::Rename("Revised.pdf".into()), w, cx);
    });
    h.draw();
    assert!(other.join("Revised.pdf").exists() && first.join("Report.pdf").exists());
    assert_eq!(h.text(), text);
    assert!(!other.join("Untitled.md").exists());
}
