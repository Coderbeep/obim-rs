use super::*;
use crate::standalone::disk::Recovery;
use std::os::unix::fs::MetadataExt;

mod task_layout;

fn drafts(config: &Path) -> Vec<PathBuf> {
    let dir = config.join("Recovery");
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "draft"))
        .collect()
}

fn script() -> (tempfile::TempDir, PathBuf, PathBuf, Store) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let prefs = dir.path().join("prefs");
    let store = Store::at(&prefs);
    put(&root, "A.md", "first");
    put(&root, "B.md", "next");
    (dir, root, prefs, store)
}

#[test]
fn crash_recovers_latest_dirty_and_untitled_text_without_writing_notes_or_layout_bodies() {
    let (_dir, root, prefs, store) = script();
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    // Hex sequences like “abc” can occur in the random draft UUID.
    h.keys("x y z");
    h.persist();
    h.keys("d e f");
    h.persist();
    h.keys("cmd-t");
    let private = "\u{feff}Łódź 🤖\r\n\n";
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            editor.input.replace(None, private).unwrap();
            cx.notify();
        })
    });
    h.persist();
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), "first");
    let json = fs::read_to_string(session_file(&prefs, &root)).unwrap();
    assert!(
        json.contains("draft")
            && !json.contains("first")
            && !json.contains("xyz")
            && !json.contains("Łódź")
    );
    let files = drafts(&prefs);
    assert_eq!(files.len(), 2);
    assert_eq!(
        fs::metadata(prefs.join("Recovery")).unwrap().mode() & 0o777,
        0o700
    );
    for f in &files {
        assert_eq!(fs::metadata(f).unwrap().mode() & 0o777, 0o600);
    }
    drop(h);
    let mut r = Host::restart(&root, &store);
    r.tabs(&["A.md", "Untitled.md"]);
    assert_eq!(r.text(), private);
    r.update(|app, _, cx| {
        assert!(app.dirty && app.any_dirty(cx) && app.tabs.parked.values().all(|d| d.dirty));
        assert_eq!(app.file.recovery, Some(Recovery::Draft));
        assert_eq!(
            app.editor.read(cx).input.range(),
            private.len()..private.len()
        );
    });
    r.keys("cmd-w");
    r.answer("Discard");
    assert_eq!(drafts(&prefs).len(), 1);
    assert_eq!(r.text(), "xyzdeffirst");
    r.keys("cmd-s");
    assert_eq!(
        fs::read_to_string(root.join("A.md")).unwrap(),
        "xyzdeffirst"
    );
    assert!(drafts(&prefs).is_empty());
    assert!(!r.update(|app, _, cx| app.any_dirty(cx)));
}

#[test]
fn keep_draft_flushes_immediately_and_mixed_quit_decisions_are_provisional() {
    let (_dir, root, prefs, store) = script();
    store.save_autosave(false).unwrap();
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.another("B.md");
    h.keys("y");
    h.persist();
    h.quit();
    h.answer("Discard");
    h.answer("Cancel");
    assert_eq!(drafts(&prefs).len(), 2);
    assert_eq!(h.text(), "xfirst");
    h.keys("z");
    h.quit();
    h.answer("Keep Draft");
    h.cx.simulate_prompt_answer("Discard");
    h.cx.run_until_parked();
    drop(h);
    assert_eq!(drafts(&prefs).len(), 1);
    let mut r = Host::restart(&root, &store);
    assert_eq!(r.text(), "xzfirst");
    r.keys("ctrl-tab");
    assert_eq!(r.text(), "next");
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), "first");
    r.keys("ctrl-tab cmd-a");
    r.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            e.input.replace(None, "first").unwrap();
            cx.notify()
        })
    });
    r.persist();
    assert!(drafts(&prefs).is_empty());
}

#[test]
fn conflict_keeps_the_original_base_across_two_restarts_and_requires_a_safe_save() {
    let (_dir, root, prefs, store) = script();
    let path = root.join("A.md");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.persist();
    drop(h);
    fs::write(&path, "external").unwrap();
    for suffix in ["x", "xy"] {
        let mut r = Host::restart(&root, &store);
        assert_eq!(r.text(), format!("{suffix}first"));
        r.update(|app, _, cx| {
            assert_eq!(app.file.saved(), "first");
            assert!(app.changed(cx));
            assert_eq!(app.file.recovery, Some(Recovery::Conflict));
        });
        r.keys("cmd-s");
        r.update(|app, _, _| assert!(app.external.reviewing()));
        r.keys("escape");
        assert_eq!(fs::read_to_string(&path).unwrap(), "external");
        if suffix == "x" {
            r.keys("y");
            r.persist();
        } else {
            let copy = root.join("Copy.md");
            r.keys("cmd-shift-s");
            r.cx.simulate_new_path_selection(|_| Some(copy.clone()));
            r.draw();
            assert_eq!(fs::read_to_string(copy).unwrap(), "xyfirst");
            assert!(drafts(&prefs).is_empty());
            assert_eq!(r.update(|app, _, _| app.file.recovery.clone()), None);
        }
    }
}

#[test]
fn a_missing_or_redirected_note_becomes_a_detached_copy() {
    for linked in [false, true] {
        let (dir, root, prefs, store) = script();
        let outside = put(dir.path(), "outside.md", "other");
        let p = root.join("A.md");
        let mut h = Host::restart(&root, &store);
        h.open("A.md");
        h.keys("x");
        h.persist();
        drop(h);
        fs::remove_file(&p).unwrap();
        if linked {
            symlink(&outside, &p).unwrap();
        }
        let mut r = Host::restart(&root, &store);
        r.update(|app, _, cx| {
            assert!(app.file.path.is_none() && app.changed(cx));
            assert_eq!(app.file.recovery, Some(Recovery::Detached("A.md".into())));
        });
        assert_eq!(r.text(), "xfirst");
        r.keys("cmd-s");
        r.cx.simulate_new_path_selection(|_| None);
        r.draw();
        assert_eq!(fs::read_to_string(&outside).unwrap(), "other");
        assert_eq!(p.exists(), linked);
        assert_eq!(drafts(&prefs).len(), 1);
        r.keys("cmd-w");
        r.answer("Discard");
        assert!(drafts(&prefs).is_empty());
    }
}

#[test]
fn a_damaged_or_symlinked_record_cannot_replace_a_valid_note_or_a_sibling() {
    for redirect in [false, true] {
        let (dir, root, prefs, store) = script();
        let mut h = Host::restart(&root, &store);
        h.open("A.md");
        h.keys("x");
        h.persist();
        let file = drafts(&prefs).pop().unwrap();
        h.another("B.md");
        h.keys("y");
        h.persist();
        drop(h);
        if redirect {
            let other = dir.path().join("other");
            fs::rename(&file, &other).unwrap();
            symlink(other, &file).unwrap();
        } else {
            let mut damaged = fs::read(&file).unwrap();
            damaged.pop();
            fs::write(&file, damaged).unwrap();
        }
        let mut r = Host::restart(&root, &store);
        assert_eq!(r.text(), "ynext");
        r.keys("ctrl-tab");
        assert_eq!(r.text(), "first");
        assert!(!r.update(|app, _, cx| app.changed(cx)));
    }
}

#[test]
fn failed_keep_never_quits_or_follows_a_symlink_and_the_user_can_still_save() {
    let (dir, root, prefs, store) = script();
    store.save_autosave(false).unwrap();
    let target = dir.path().join("elsewhere");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(&prefs).unwrap();
    symlink(&target, prefs.join("Recovery")).unwrap();
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.quit();
    h.answer("Keep Draft");
    h.answer("OK");
    assert_eq!(h.text(), "xfirst");
    assert!(fs::read_dir(target).unwrap().next().is_none());
    h.keys("cmd-s");
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), "xfirst");
}

#[test]
fn explicit_launch_manual_recovery_never_replaces_a_live_document() {
    let (_dir, root, prefs, store) = script();
    let mut h = Host::new();
    h.update(|app, w, cx| {
        app.explorer.store = store.clone();
        app.present(
            Document::load(&root.join("A.md"), false).unwrap(),
            None,
            true,
            w,
            cx,
        );
    });
    h.keys("x");
    h.persist();
    drop(h);
    assert!(!prefs.join("workspace.json").exists());
    let mut r = Host::restart(&root, &store);
    r.open("A.md");
    r.keys("y");
    r.update(|app, w, cx| app.recover_drafts(w, cx));
    r.draw();
    r.tabs(&["A.md", "Untitled.md"]);
    assert_eq!(r.text(), "xfirst");
    r.keys("ctrl-tab");
    assert_eq!(r.text(), "yfirst");
    r.update(|app, w, cx| app.recover_drafts(w, cx));
    r.draw();
    r.answer("OK");
    r.tabs(&["A.md", "Untitled.md"]);
}

#[test]
fn restored_attachments_stay_private_until_save_and_reject_unsafe_paths() {
    use obim_native_editor::surface::StagedAttachments;
    use sha2::{Digest, Sha256};
    let (_dir, root, prefs, store) = script();
    let data: Arc<[u8]> = Arc::from(&b"new attachment"[..]);
    let suffix = format!("{:x}", Sha256::digest(&data));
    let name = format!("attachments/Observations-{}.pdf", &suffix[..24]);
    let text = format!("[Observations](./{name})\n");
    for invalid in [
        name.replace("Observations", "../bad"),
        name.replace("attachments", "scripts"),
        name.replace(&suffix[..24], "123"),
    ] {
        assert!(StagedAttachments::recover(vec![(invalid, data.clone())]).is_err());
    }
    let staged = StagedAttachments::recover(vec![(name.clone(), data.clone())]).unwrap();
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.mirror();
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            editor.set_staged_attachments(staged);
            let revision = editor.input.session.snapshot().revision;
            editor
                .apply_host_edit(
                    revision,
                    obim_native_editor::Edit::new(0..0, text.clone()),
                    cx,
                )
                .unwrap();
        })
    });
    h.persist();
    drop(h);
    let mut r = Host::restart(&root, &store);
    r.columns(&["A.md", "A.md"], "A.md");
    r.same_note(&format!("{text}first"), true);
    assert_eq!(drafts(&prefs).len(), 1);
    assert!(!root.join("attachments").exists());
    r.keys("ctrl-tab cmd-s");
    r.same_note(&format!("{text}first"), false);
    assert_eq!(fs::read(root.join(name)).unwrap(), data.as_ref());
    assert!(drafts(&prefs).is_empty());
}

#[test]
fn two_untitled_notes_survive_quit_without_collapsing_into_one() {
    let (_dir, root, prefs, store) = script();
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-alt-n a cmd-t b");
    h.quit();
    h.answer("Keep Draft");
    h.cx.simulate_prompt_answer("Keep Draft");
    h.cx.run_until_parked();
    drop(h);
    assert_eq!(drafts(&prefs).len(), 2);
    let mut r = Host::restart(&root, &store);
    assert_eq!(r.update(|app, _, _| app.current_name()), "Untitled 2.md");
    assert_eq!(r.text(), "b");
    r.keys("ctrl-tab");
    assert_eq!(r.update(|app, _, _| app.current_name()), "Untitled.md");
    assert_eq!(r.text(), "a");
}

#[test]
fn switching_folders_transfers_recovery_and_saving_prevents_resurrection() {
    let (dir, root, prefs, store) = script();
    let b = dir.path().join("b");
    put(&b, "A.md", "different");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.persist();
    h.choose(&b);
    h.persist();
    drop(h);
    assert_eq!(drafts(&prefs).len(), 1);
    let mut earlier = Host::restart(&root, &store);
    assert_eq!(earlier.text(), "first");
    earlier.update(|app, _, _| assert!(app.explorer.workspace_warning.is_none()));
    drop(earlier);
    let mut r = Host::restart(&b, &store);
    assert_eq!(r.text(), "xfirst");
    r.keys("cmd-s");
    drop(r);
    assert!(drafts(&prefs).is_empty());
    let mut original = Host::restart(&root, &store);
    assert_eq!(original.text(), "xfirst");
    assert!(!original.update(|app, _, cx| app.changed(cx)));
    assert_eq!(fs::read_to_string(b.join("A.md")).unwrap(), "different");
}

#[test]
fn keep_draft_checks_the_latest_revision_even_if_a_previous_checkpoint_went_missing() {
    let (_dir, root, prefs, store) = script();
    store.save_autosave(false).unwrap();
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("a");
    h.persist();
    fs::remove_file(drafts(&prefs).pop().unwrap()).unwrap();
    fs::remove_file(session_file(&prefs, &root)).unwrap();
    h.quit();
    h.cx.simulate_prompt_answer("Keep Draft");
    h.cx.run_until_parked();
    drop(h);
    let mut r = Host::restart(&root, &store);
    assert_eq!(r.text(), "afirst");
    assert_eq!(drafts(&prefs).len(), 1);
}

#[test]
fn a_failed_final_layout_write_preserves_prior_provisional_discards() {
    let (_dir, root, prefs, store) = script();
    store.save_autosave(false).unwrap();
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.another("B.md");
    h.keys("y");
    h.persist();
    let path = session_file(&prefs, &root);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    h.quit();
    h.answer("Discard");
    h.answer("Keep Draft");
    h.answer("OK");
    h.tabs(&["A.md", "B.md"]);
    assert_eq!(drafts(&prefs).len(), 2);
    fs::remove_dir(&path).unwrap();
    h.quit();
    h.answer("Keep Draft");
    h.cx.simulate_prompt_answer("Keep Draft");
    h.cx.run_until_parked();
    drop(h);
    let mut r = Host::restart(&root, &store);
    r.tabs(&["A.md", "B.md"]);
    assert_eq!(r.text(), "xfirst");
    r.keys("ctrl-tab");
    assert_eq!(r.text(), "ynext");
}

#[test]
fn only_the_owner_of_a_draft_can_retire_it_on_a_late_restore_or_a_corrupt_layout() {
    let (_dir, root, prefs, store) = script();
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.persist();
    drop(h);
    fs::write(session_file(&prefs, &root), "{not a layout").unwrap();
    let mut r = Host::restart(&root, &store);
    r.open("B.md");
    r.persist();
    assert_eq!(drafts(&prefs).len(), 1);
    r.update(|app, w, cx| app.recover_drafts(w, cx));
    r.draw();
    assert_eq!(r.text(), "xfirst");
    r.keys("cmd-s");
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), "xfirst");
    assert!(drafts(&prefs).is_empty());
}

#[test]
fn discard_on_quit_reports_an_unremovable_checkpoint_and_allows_retry() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, root, prefs, store) = script();
    store.save_autosave(false).unwrap();
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("x");
    h.persist();
    let dir = prefs.join("Recovery");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    h.quit();
    h.answer("Discard");
    h.answer("OK");
    assert_eq!(h.text(), "xfirst");
    assert_eq!(drafts(&prefs).len(), 1);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    h.quit();
    h.cx.simulate_prompt_answer("Discard");
    h.cx.run_until_parked();
    drop(h);
    assert!(drafts(&prefs).is_empty());
    assert_eq!(Host::restart(&root, &store).text(), "first");
}

#[test]
fn no_folder_uses_one_untitled_recovery_and_a_revert_clears_the_banner_in_both_panes() {
    let (dir, _, prefs, store) = script();
    let launch = || {
        let mut h = Host::new();
        h.update(|app, w, cx| {
            app.explorer.store = store.clone();
            app.tabs.persistence.standalone = true;
            app.restore_workspace(app.launch_token(cx).unwrap(), w, cx);
        });
        h.draw();
        h
    };
    let mut h = launch();
    h.keys("a b c");
    h.mirror();
    h.keys("d");
    h.quit();
    h.cx.simulate_prompt_answer("Keep Draft");
    h.cx.run_until_parked();
    drop(h);
    assert_eq!(drafts(&prefs).len(), 1);
    let mut r = launch();
    r.columns(&["Untitled.md", "Untitled.md"], "Untitled.md");
    r.same_note("abcd", true);
    r.update(|app, _, _| {
        assert!(
            app.tabs
                .order()
                .all(|id| app.tab_file(id).recovery == Some(Recovery::Draft))
        );
    });
    r.keys("cmd-a backspace");
    r.persist();
    r.same_note("", false);
    assert!(drafts(&prefs).is_empty());
    r.keys("ctrl-tab e");
    r.same_note("e", true);
    r.update(|app, _, _| {
        assert!(
            app.tabs
                .order()
                .all(|id| app.tab_file(id).recovery.is_none())
        );
    });
    let path = dir.path().join("Untitled.md");
    r.keys("cmd-s");
    r.cx.simulate_new_path_selection(|_| Some(path.clone()));
    r.draw();
    r.same_note("e", false);
    assert_eq!(fs::read_to_string(path).unwrap(), "e");
}
