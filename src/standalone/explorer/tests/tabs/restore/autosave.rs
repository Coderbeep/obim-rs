use super::*;
use std::os::unix::fs::MetadataExt;

impl Host {
    fn elapse(&mut self, ms: u64) {
        self.cx.dispatcher.advance_clock(Duration::from_millis(ms));
        self.draw();
    }

    // Discard and Keep Draft prompts are reachable for writable local files
    // when the user explicitly chooses manual saving.
    pub(super) fn use_manual_save(&mut self) {
        self.update(|app, _, _| assert!(app.autosave.enabled));
        self.toggle_autosave();
        self.update(|app, _, _| assert!(!app.autosave.enabled));
    }

    fn toggle_autosave(&mut self) {
        self.keys("cmd-, cmd-f a u t o s a v e enter escape");
    }
}

#[test]
fn autosave_defaults_to_on_for_editable_workspace_files_and_respects_opt_out() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    assert!(store.autosave());
    let mut files = vec![];
    for (name, value) in [
        ("A.md", "one"),
        ("B.CSV", "two,three"),
        ("C.JSON", "[1]"),
        ("D.geojson", "{}"),
    ] {
        files.push((name, value, put(&root, name, value)));
    }
    let mut h = Host::restart(&root, &store);
    for (name, value, path) in &files {
        h.open(name);
        h.keys("cmd-end space");
        h.elapse(1900);
        assert_eq!(fs::read_to_string(path).unwrap(), *value);
        h.elapse(200);
        assert_eq!(fs::read_to_string(path).unwrap(), format!("{value} "));
    }
    h.toggle_autosave();
    assert!(!store.autosave());
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.open("B.CSV");
    h.keys("cmd-end x");
    h.elapse(11000);
    assert_eq!(fs::read_to_string(&files[1].2).unwrap(), "two,three ");
    h.same_note("two,three x", true);
}

#[test]
fn an_invalid_autosave_preference_stays_off_until_enabled_and_is_cancellable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let prefs = dir.path().join("prefs");
    let store = Store::at(&prefs);
    for value in ["null", "false", "{}", "truncated", "123"] {
        put(&prefs, "autosave.json", value);
        assert!(!store.autosave(), "{value}");
    }
    let path = put(&root, "A.md", "one");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.elapse(2500);
    assert_eq!(fs::read_to_string(&path).unwrap(), "one");
    h.toggle_autosave();
    assert!(store.autosave());
    h.keys("y");
    h.toggle_autosave();
    assert!(!store.autosave());
    h.elapse(2500);
    assert_eq!(fs::read_to_string(&path).unwrap(), "one");
    h.keys("cmd-s");
    h.toggle_autosave();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("cmd-end z");
    h.elapse(2100);
    assert_eq!(fs::read_to_string(path).unwrap(), "xyonez");
}

#[test]
fn autosave_coalesces_shared_edits_and_saves_inactive_without_stealing_focus() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(true).unwrap();
    let path = put(&root, "A.md", "one");
    let b = put(&root, "B.md", "two");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.mirror();
    h.keys("x");
    h.elapse(1300);
    h.keys("cmd-end y");
    h.elapse(1300);
    assert_eq!(fs::read_to_string(&path).unwrap(), "one");
    h.same_note("xoney", true);
    h.another("B.md");
    h.elapse(800);
    assert_eq!(fs::read_to_string(&path).unwrap(), "xoney");
    assert_eq!(h.text(), "two");
    assert_eq!(fs::read_to_string(b).unwrap(), "two");
    let inode = path.metadata().unwrap().ino();
    h.elapse(3000);
    assert_eq!(path.metadata().unwrap().ino(), inode);
    h.open("A.md");
    h.same_note("xoney", false);
    h.keys("cmd-end z cmd-s");
    let inode = path.metadata().unwrap().ino();
    h.elapse(2500);
    assert_eq!(path.metadata().unwrap().ino(), inode);
}

#[test]
fn autosave_uses_a_writable_view_even_when_a_read_only_mirror_has_focus() {
    for lock_before_edit in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("notes");
        let store = Store::at(&dir.path().join("prefs"));
        store.save_autosave(true).unwrap();
        let path = put(&root, "A.md", "one");
        let mut h = Host::restart(&root, &store);
        h.open("A.md");
        h.mirror();
        if lock_before_edit {
            h.keys("ctrl-cmd-r");
        }
        h.keys("ctrl-tab x");
        if !lock_before_edit {
            h.keys("ctrl-tab ctrl-cmd-r");
        }
        h.same_note("xone", true);
        let active = h.update(|app, _, _| app.editor.entity_id());
        h.elapse(2100);
        h.same_note("xone", false);
        assert_eq!(fs::read_to_string(&path).unwrap(), "xone");
        h.update(|app, _, cx| {
            assert_eq!(app.editor.entity_id(), active);
            assert_eq!(
                app.editor.read(cx).input.session.is_read_only(),
                !lock_before_edit
            );
        });

        // Saving through the other pane must leave the mirror protected.
        if lock_before_edit {
            h.keys("ctrl-tab");
        }
        h.keys("z");
        h.same_note("xone", false);
        h.keys("ctrl-tab cmd-end y ctrl-cmd-r");
        h.elapse(2100);
        h.same_note("xoney", true);
        assert_eq!(fs::read_to_string(&path).unwrap(), "xone");
    }
}

#[test]
fn autosave_retains_drafts_after_external_replacement_or_deletion() {
    for deleted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("notes");
        let store = Store::at(&dir.path().join("prefs"));
        store.save_autosave(true).unwrap();
        let path = put(&root, "A.md", "one");
        let mut h = Host::restart(&root, &store);
        h.open("A.md");
        h.keys("x");
        if deleted {
            fs::remove_file(&path).unwrap()
        } else {
            fs::write(&path, "remote").unwrap()
        }
        h.elapse(2100);
        h.elapse(3000);
        assert!(!h.cx.has_pending_prompt());
        h.same_note("xone", true);
        if deleted {
            assert!(!path.exists())
        } else {
            assert_eq!(fs::read_to_string(path).unwrap(), "remote")
        }
    }
}

#[test]
fn autosave_drains_outgoing_workspace_without_writing_the_new_root() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let other = dir.path().join("other");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(true).unwrap();
    let path = put(&root, "A.md", "one");
    let b = put(&other, "A.md", "two");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x cmd-alt-o");
    h.cx.simulate_path_prompt_response(|_| Some(vec![other.clone()]));
    h.draw();
    assert!(!h.cx.has_pending_prompt());
    h.open("A.md");
    h.elapse(3000);
    assert_eq!(h.text(), "two");
    assert_eq!(fs::read_to_string(path).unwrap(), "xone");
    assert_eq!(fs::read_to_string(b).unwrap(), "two");
}

#[test]
fn autosave_follows_a_validated_move_and_never_recreates_the_old_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(true).unwrap();
    let old = put(&root, "A.md", "one");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.update(|app, w, cx| {
        let tree = &app.explorer.tree;
        let item = tree.rows[tree.position(Path::new("A.md")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.relocate(vec![item], Destination::Rename("Moved.md".into()), w, cx);
    });
    h.draw();
    assert!(!old.exists());
    fs::write(&old, "unrelated").unwrap();
    h.elapse(2500);
    h.same_note("xone", false);
    assert_eq!(fs::read_to_string(root.join("Moved.md")).unwrap(), "xone");
    assert_eq!(fs::read_to_string(old).unwrap(), "unrelated");
}

#[test]
fn autosave_bounds_continuous_typing_and_skips_untitled_or_carried_notes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(true).unwrap();
    let path = put(&root, "A.md", "one");
    let other = dir.path().join("other");
    let destination = put(&other, "A.md", "other");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    for _ in 0..10 {
        h.keys("x");
        h.elapse(1000);
    }
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(saved, "xxxxxxxxxxone");
    h.choose(&other);
    h.keys("escape y");
    h.elapse(2500);
    assert_eq!(fs::read_to_string(path).unwrap(), saved);
    assert_eq!(fs::read_to_string(destination).unwrap(), "other");
    // Blank Note replaces the current tab and must respect its external draft.
    h.keys("cmd-alt-n");
    h.answer("Cancel");
    h.keys("cmd-t z");
    h.elapse(2500);
    assert!(!h.cx.has_pending_prompt());
    assert_eq!(h.text(), "z");
    assert_eq!(fs::read_dir(other).unwrap().count(), 1);
}

#[test]
fn autosave_failure_is_non_modal_and_keeps_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(true).unwrap();
    let path = put(&root, "A.md", "one");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    let mut perms = path.metadata().unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&path, perms).unwrap();
    h.elapse(2500);
    h.elapse(5000);
    assert!(!h.cx.has_pending_prompt());
    h.update(|app, _, cx| assert_eq!(app.read_status(cx).0, "Save failed"));
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.same_note("xone", true);
    assert_eq!(fs::read_to_string(path).unwrap(), "one");
}

#[test]
fn autosave_flushes_close_and_quit_without_replaying_old_timers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    store.save_autosave(true).unwrap();
    let a = put(&root, "A.md", "first");
    let b = put(&root, "B.md", "second");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.another("B.md");
    h.keys("y cmd-w");
    assert!(!h.cx.has_pending_prompt());
    assert_eq!(fs::read_to_string(&b).unwrap(), "ysecond");
    fs::write(&b, "later").unwrap();
    h.quit();
    assert!(!h.cx.has_pending_prompt());
    assert_eq!(fs::read_to_string(&a).unwrap(), "xfirst");
    assert_eq!(fs::read_to_string(&b).unwrap(), "later");
}

#[test]
fn autosave_preference_write_failure_leaves_the_previous_mode_in_effect() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let prefs = dir.path().join("prefs");
    let store = Store::at(&prefs);
    let path = put(&root, "A.md", "one");
    fs::create_dir_all(prefs.join("autosave.json")).unwrap();
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("cmd-, cmd-f a u t o s a v e enter");
    h.answer("OK");
    h.keys("escape x");
    h.elapse(3000);
    h.same_note("xone", true);
    assert!(!store.autosave());
    assert_eq!(fs::read_to_string(path).unwrap(), "one");
}
