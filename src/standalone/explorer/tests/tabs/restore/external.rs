use super::*;
use crate::standalone::disk::Recovery;

fn note(body: &str) -> (tempfile::TempDir, PathBuf, Store, Host) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    let file = put(&root, "A.md", body);
    put(&root, "B.md", "second");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    (dir, file, store, h)
}

impl Host {
    fn issue(&mut self, expected: Option<Recovery>) {
        self.update(|app, _, _| {
            for id in app.doc_views(app.editor.entity_id()) {
                assert_eq!(app.tab_file(id).recovery, expected);
            }
        });
    }
}

#[test]
fn clean_atomic_replacement_maps_selection_scroll_and_read_only_in_all_views_without_undo() {
    let original = "0123456789\n".repeat(252);
    let (_dir, path, _, mut h) = note(&original);
    h.mirror();
    h.keys("ctrl-cmd-/");
    h.position_view(Selection::range(2320, 2324).into(), 192);
    h.keys("ctrl-cmd-r ctrl-tab");
    h.position_view(
        SelectionSet::new(vec![Selection::range(302, 298), Selection::caret(351)], 1).unwrap(),
        23,
    );
    let temp = path.with_extension("tmp");
    let prefix = "introduction 🌒\n";
    fs::write(&temp, format!("{prefix}{original}")).unwrap();
    fs::rename(&temp, &path).unwrap();
    h.keys("cmd-r");
    h.same_note(&format!("{prefix}{original}"), false);
    let shift = prefix.len();
    h.check_positions(&[
        (
            SelectionSet::new(
                vec![
                    Selection::range(302 + shift, 298 + shift),
                    Selection::caret(351 + shift),
                ],
                1,
            )
            .unwrap(),
            24,
        ),
        (Selection::range(2320 + shift, 2324 + shift).into(), 193),
    ]);
    h.update(|app, _, cx| {
        let p = &app.tabs.panes;
        assert!(
            app.tab_editor(p[1].active)
                .read(cx)
                .input
                .session
                .is_read_only()
        );
        assert!(!app.editor.read(cx).input.session.can_undo());
        assert_eq!(app.file.saved(), format!("{prefix}{original}"));
    });
    h.keys("cmd-z");
    h.same_note(&format!("{prefix}{original}"), false);
}

#[test]
fn independent_updates_preserve_each_local_undo_and_save_only_on_request() {
    let (_dir, path, _, mut h) = note("start\nmiddle\nend");
    h.mirror();
    h.keys("x ctrl-tab cmd-end y");
    let theirs = "start\nupdated\nend";
    fs::write(&path, theirs).unwrap();
    h.keys("cmd-r");
    h.same_note("xstart\nupdated\nendy", true);
    h.issue(None);
    assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
    h.keys("cmd-z");
    h.same_note("xstart\nupdated\nend", true);
    h.keys("ctrl-tab cmd-z");
    h.same_note(theirs, false);
    h.keys("cmd-shift-z");
    h.same_note("xstart\nupdated\nend", true);
    h.keys("cmd-s");
    h.same_note("xstart\nupdated\nend", false);
    assert_eq!(fs::read_to_string(&path).unwrap(), "xstart\nupdated\nend");
}

#[test]
fn save_before_an_event_merges_once_but_an_overlap_never_saves_over_disk() {
    let (_dir, path, _, mut h) = note("first\nbody");
    h.keys("x");
    fs::write(&path, "first\nupdated").unwrap();
    h.keys("cmd-s");
    assert!(!h.cx.has_pending_prompt());
    h.same_note("xfirst\nupdated", false);
    assert_eq!(fs::read_to_string(&path).unwrap(), "xfirst\nupdated");
    h.keys("y");
    fs::write(&path, "someone else\nupdated").unwrap();
    h.keys("cmd-s");
    h.reviewing(true);
    h.keys("escape");
    h.same_note("xyfirst\nupdated", true);
    h.issue(Some(Recovery::Changed));
    fs::write(&path, "changed twice\nupdated").unwrap();
    h.keys("cmd-r cmd-s");
    h.reviewing(true);
    h.keys("escape");
    assert_eq!(fs::read_to_string(&path).unwrap(), "changed twice\nupdated");
    h.update(|app, _, _| assert_eq!(app.file.saved(), "xfirst\nupdated"));
    fs::write(&path, "xyfirst\nupdated").unwrap();
    h.keys("cmd-r");
    h.issue(None);
    h.same_note("xyfirst\nupdated", false);
}

#[test]
fn missing_and_redirected_notes_keep_the_last_text_and_can_recover_when_the_file_returns() {
    let (_dir, path, store, mut h) = note("first");
    h.mirror();
    fs::remove_file(&path).unwrap();
    h.keys("cmd-r");
    h.same_note("first", true);
    h.issue(Some(Recovery::Unavailable));
    h.keys("cmd-s");
    h.answer("OK");
    assert!(!path.exists());
    let other = path.with_file_name("B.md");
    symlink(&other, &path).unwrap();
    h.keys("cmd-r");
    h.issue(Some(Recovery::Unavailable));
    h.same_note("first", true);
    fs::remove_file(&path).unwrap();
    fs::write(&path, "returned").unwrap();
    h.keys("cmd-r");
    h.same_note("returned", false);
    h.issue(None);
    fs::remove_file(&path).unwrap();
    h.keys("cmd-r");
    h.persist();
    drop(h);
    let mut r = Host::restart(path.parent().unwrap(), &store);
    r.same_note("returned", true);
    r.issue(Some(Recovery::Detached("A.md".to_string())));
    assert_eq!(fs::read_to_string(other).unwrap(), "second");
}

#[test]
fn a_background_tab_updates_without_stealing_focus_and_a_newer_edit_wins_during_the_read() {
    let (_dir, path, _, mut h) = note("A\nlast");
    h.another("B.md");
    fs::write(&path, "A\nchanged").unwrap();
    h.keys("cmd-r");
    assert_eq!(h.text(), "second");
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    h.keys("ctrl-tab");
    h.same_note("A\nchanged", false);
    fs::write(&path, "A\nnewest").unwrap();
    h.update(|app, w, cx| {
        app.check_documents(false, |_| true, w, cx);
        app.editor.update(cx, |e, cx| {
            e.input.replace(None, "late ").unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.same_note("late A\nnewest", true);
    assert_eq!(fs::read_to_string(&path).unwrap(), "A\nnewest");
}

#[test]
fn composition_holds_refresh_until_the_input_is_committed() {
    let (_dir, path, _, mut h) = note("first\nbody");
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            e.input.mark(None, "東京", Some(2..2)).unwrap();
            cx.notify();
        });
    });
    fs::write(&path, "first\nexternal").unwrap();
    h.keys("cmd-r");
    h.same_note("東京first\nbody", true);
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            assert!(e.input.marked().is_some());
            e.input.commit_composition();
            cx.notify();
        });
    });
    h.persist();
    h.same_note("東京first\nexternal", true);
    h.keys("cmd-z");
    h.same_note("first\nexternal", false);
}

use crate::standalone::external::Choice;

impl Host {
    fn review(&mut self) {
        self.update(|app, w, cx| app.review_changes(w, cx));
        self.draw();
        self.reviewing(true);
    }
    fn reviewing(&mut self, open: bool) {
        self.update(|app, _, _| {
            assert_eq!(app.external.reviewing(), open);
            assert_eq!(app.busy, open);
        })
    }
    fn choose_review(&mut self, choice: Choice) {
        self.update(|app, w, cx| app.resolve_review(choice, w, cx));
        self.draw();
    }
}

#[test]
fn review_owns_focus_and_is_read_only_then_keep_updates_every_view() {
    let (_dir, path, _, mut h) = note("day\nsecond\nnight");
    h.mirror();
    h.keys("x");
    fs::write(&path, "morning\nsecond\nevening").unwrap();
    h.keys("cmd-r");
    h.issue(Some(Recovery::Changed));
    h.review();
    h.keys("right left cmd-s cmd-t cmd-p cmd-alt-left ctrl-tab cmd-w");
    assert!(!h.cx.has_pending_prompt());
    h.columns(&["A.md", "A.md"], "A.md");
    h.keys("tab cmd-a ctrl-cmd-r k cmd-c");
    assert_eq!(
        h.update(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
        "xday\nsecond\nnight"
    );
    h.keys("tab cmd-a cmd-c");
    assert_eq!(
        h.update(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
        "morning\nsecond\nevening"
    );
    h.keys("cmd-f n escape");
    h.reviewing(true);
    h.keys("escape");
    h.reviewing(false);
    h.same_note("xday\nsecond\nnight", true);
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    h.review();
    h.keys("shift-tab enter");
    h.answer("Cancel");
    h.reviewing(true);
    h.choose_review(Choice::Keep);
    h.answer("Keep My Edits");
    h.reviewing(false);
    h.issue(None);
    h.same_note("xday\nsecond\nnight", false);
    assert_eq!(fs::read_to_string(&path).unwrap(), "xday\nsecond\nnight");
    h.keys("cmd-z");
    h.same_note("day\nsecond\nnight", true);
}

#[test]
fn review_rejects_replaced_or_changed_disk_before_keep_or_discard() {
    for choice in [Choice::Keep, Choice::Disk] {
        let (_dir, path, _, mut h) = note("a");
        h.keys("b");
        fs::write(&path, "theirs").unwrap();
        h.keys("cmd-r");
        h.review();
        let button = if choice == Choice::Keep {
            "Keep My Edits"
        } else {
            "Use Disk"
        };
        for remote in ["theirs", "newest"] {
            h.choose_review(choice);
            let replace = path.with_extension("tmp");
            fs::write(&replace, remote).unwrap();
            fs::rename(replace, &path).unwrap();
            h.answer(button);
            h.reviewing(true);
            h.same_note("ba", true);
            assert_eq!(fs::read_to_string(&path).unwrap(), remote);
        }
        h.choose_review(choice);
        h.answer(button);
        let expected = if choice == Choice::Keep {
            "ba"
        } else {
            "newest"
        };
        h.reviewing(false);
        h.same_note(expected, false);
        assert_eq!(fs::read_to_string(path).unwrap(), expected);
    }
}

#[test]
fn review_never_discards_a_newer_local_edit_while_the_prompt_is_open() {
    let (_dir, path, _, mut h) = note("a");
    h.keys("b");
    fs::write(&path, "remote").unwrap();
    h.keys("cmd-r");
    h.review();
    h.choose_review(Choice::Disk);
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            e.input.replace(None, "later").unwrap();
            cx.notify();
        });
    });
    h.answer("Use Disk");
    h.answer("OK");
    h.same_note("blatera", true);
    h.issue(Some(Recovery::Changed));
    assert_eq!(fs::read_to_string(path).unwrap(), "remote");
}

#[test]
fn copy_is_exclusive_then_reloads_the_original_and_survives_restart() {
    let (_dir, path, store, mut h) = note("a");
    h.mirror();
    h.keys("b");
    let existing = path.with_file_name("A — conflict copy.md");
    fs::write(&existing, "unrelated").unwrap();
    let redirect = path.with_file_name("A — conflict copy 2.md");
    symlink(&existing, &redirect).unwrap();
    fs::write(&path, "other").unwrap();
    h.keys("cmd-r");
    h.review();
    h.choose_review(Choice::Copy);
    h.reviewing(false);
    let name = "A — conflict copy 3.md";
    h.tabs(&["A.md", "A.md", name]);
    h.same_note("ba", false);
    assert_eq!(fs::read_to_string(&path).unwrap(), "other");
    assert_eq!(fs::read_to_string(path.with_file_name(name)).unwrap(), "ba");
    assert_eq!(fs::read_to_string(existing).unwrap(), "unrelated");
    assert!(redirect.is_symlink());
    h.keys("ctrl-tab");
    h.same_note("other", false);
    h.persist();
    drop(h);
    let mut r = Host::restart(path.parent().unwrap(), &store);
    r.tabs(&["A.md", "A.md", name]);
    r.same_note("other", false);
}

#[test]
fn matching_disk_text_cannot_retire_a_private_attachment_before_save() {
    use obim_native_editor::surface::StagedAttachments;
    use sha2::{Digest, Sha256};
    let (_dir, path, store, mut h) = note("log");
    let bytes: Arc<[u8]> = Arc::from(&b"unpublished attachment"[..]);
    let suffix = format!("{:x}", Sha256::digest(&bytes));
    let name = format!("attachments/Observations-{}.pdf", &suffix[..24]);
    let link = format!("[PDF](./{name})\n");
    let staged = StagedAttachments::recover(vec![(name.clone(), bytes.clone())]).unwrap();
    h.mirror();
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            e.set_staged_attachments(staged);
            let revision = e.input.session.snapshot().revision;
            e.apply_host_edit(revision, obim_native_editor::Edit::new(0..0, &link), cx)
                .unwrap();
        });
    });
    h.draw();
    let local = format!("{link}log");
    fs::write(&path, &local).unwrap();
    h.keys("cmd-r");
    h.issue(Some(Recovery::Attachments));
    h.same_note(&local, true);
    h.persist();
    drop(h);
    let mut r = Host::restart(path.parent().unwrap(), &store);
    r.issue(Some(Recovery::Attachments));
    r.same_note(&local, true);
    let attachment = path
        .with_file_name("attachments")
        .join(Path::new(&name).file_name().unwrap());
    assert!(!attachment.exists());
    r.keys("cmd-s");
    r.same_note(&local, false);
    assert_eq!(fs::read(attachment).unwrap(), bytes.as_ref());
    fs::write(&path, format!("{local}\nremote")).unwrap();
    r.keys("cmd-r");
    r.same_note(&format!("{local}\nremote"), false);
    r.issue(None);
}

#[test]
fn standalone_and_old_folder_notes_refresh_on_the_timer_without_any_sidebar_event() {
    let dir = tempfile::tempdir().unwrap();
    let file = put(dir.path(), "log.txt", "original\nsecond");
    let mut h = Host::new();
    h.update(|app, w, cx| {
        app.open_from_finder(file.clone(), w, cx);
        app.monitor_other_files(w, cx);
    });
    h.draw();
    let tick = |h: &mut Host| {
        h.cx.dispatcher.advance_clock(Duration::from_secs(2));
        h.draw();
    };
    fs::write(&file, "first\nsecond").unwrap();
    tick(&mut h);
    h.same_note("first\nsecond", false);
    let rev = h.update(|app, _, cx| app.editor.read(cx).input.session.snapshot().revision);
    tick(&mut h);
    assert_eq!(
        rev,
        h.update(|app, _, cx| app.editor.read(cx).input.session.snapshot().revision)
    );
    h.keys("cmd-home x");
    let other = dir.path().join("elsewhere");
    fs::create_dir(&other).unwrap();
    h.choose(&other);
    fs::write(&file, "first\nmiddle").unwrap();
    tick(&mut h);
    h.same_note("xfirst\nmiddle", true);
    fs::write(&file, "other\nmiddle").unwrap();
    tick(&mut h);
    h.issue(Some(Recovery::Changed));
    h.same_note("xfirst\nmiddle", true);
}

#[test]
fn invalid_text_and_save_as_to_a_redirected_original_never_touch_the_other_file() {
    let (_dir, path, _, mut h) = note("clean");
    h.keys("x");
    for invalid in [b"before\0after".as_slice(), b"\xff"] {
        fs::write(&path, invalid).unwrap();
        h.keys("cmd-r");
        h.issue(Some(Recovery::Unavailable));
        h.same_note("xclean", true);
    }
    fs::remove_file(&path).unwrap();
    let other = path.with_file_name("B.md");
    symlink(&other, &path).unwrap();
    let canonical = path.parent().unwrap().canonicalize().unwrap().join("A.md");
    h.update(|app, w, cx| app.write(Some(canonical), None, w, cx));
    h.answer("OK");
    h.same_note("xclean", true);
    assert_eq!(fs::read_to_string(other).unwrap(), "second");
    assert!(path.is_symlink());
    let copy = path.with_file_name("rescue.md");
    h.update(|app, w, cx| app.write(Some(copy.clone()), None, w, cx));
    h.draw();
    h.same_note("xclean", false);
    h.issue(None);
    assert_eq!(fs::read_to_string(&copy).unwrap(), "xclean");
}

#[test]
fn the_merged_draft_survives_restart_against_the_new_disk_baseline() {
    let (_dir, path, store, mut h) = note("a\r\nb\r\nc");
    h.mirror();
    h.keys("x");
    fs::write(&path, "a\r\nβ\r\nc").unwrap();
    h.keys("cmd-r");
    h.same_note("xa\r\nβ\r\nc", true);
    h.persist();
    drop(h);
    let mut r = Host::restart(path.parent().unwrap(), &store);
    r.same_note("xa\r\nβ\r\nc", true);
    r.issue(Some(Recovery::Draft));
    r.update(|app, _, _| assert_eq!(app.file.saved(), "a\r\nβ\r\nc"));
    fs::write(&path, "a\r\nnext\r\nc").unwrap();
    r.keys("cmd-r");
    r.same_note("xa\r\nnext\r\nc", true);
    assert_eq!(fs::read_to_string(&path).unwrap(), "a\r\nnext\r\nc");
    r.keys("ctrl-tab cmd-s");
    r.same_note("xa\r\nnext\r\nc", false);
    r.issue(None);
}

#[test]
fn a_pending_read_loses_to_save_as_and_a_later_reopen_uses_the_right_file() {
    let (_dir, path, _, mut h) = note("old");
    h.mirror();
    h.keys("x");
    fs::write(&path, "theirs").unwrap();
    let dest = path.with_file_name("new.md");
    h.update(|app, w, cx| {
        app.check_documents(false, |_| true, w, cx);
        app.write(Some(dest.clone()), None, w, cx);
    });
    h.draw();
    h.columns(&["new.md", "new.md"], "new.md");
    h.same_note("xold", false);
    h.issue(None);
    assert_eq!(fs::read_to_string(&dest).unwrap(), "xold");
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs");
    h.keys("ctrl-tab");
    h.open("A.md");
    h.same_note("theirs", false);
    fs::write(&path, "theirs again").unwrap();
    h.keys("cmd-r ctrl-tab");
    h.same_note("xold", false);
    h.keys("ctrl-tab");
    h.same_note("theirs again", false);
}

#[test]
fn unrelated_events_skip_other_notes_and_path_bursts_accept_only_the_last_version() {
    let (_dir, path, _, mut h) = note("old");
    fs::write(&path, "first").unwrap();
    h.update(|app, w, cx| app.check_documents(false, |p| p.ends_with("B.md"), w, cx));
    h.draw();
    h.same_note("old", false);
    let before = h.update(|app, w, cx| {
        let rev = app.editor.read(cx).input.session.snapshot().revision;
        for version in 1..=15 {
            fs::write(&path, format!("update {version}")).unwrap();
            app.check_documents(false, |p| p.ends_with("A.md"), w, cx);
        }
        rev
    });
    h.draw();
    h.same_note("update 15", false);
    h.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.session.snapshot().revision.0,
            before.0 + 1
        );
    });
}

#[test]
fn more_than_four_open_documents_refresh_without_changing_the_active_note() {
    let (_dir, path, _, mut h) = note("old");
    let root = path.parent().unwrap();
    for i in 1..=10 {
        put(root, &format!("extra {i}.md"), "fixed");
    }
    h.keys("cmd-r");
    for i in 1..=10 {
        h.another(&format!("extra {i}.md"));
    }
    h.update(|app, _, _| {
        assert_eq!(app.document_tabs().count(), 11);
        for id in app.document_tabs() {
            let file = app.tab_file(id);
            fs::write(file.path.as_ref().unwrap(), file.name()).unwrap();
        }
    });
    h.keys("cmd-r");
    h.update(|app, w, cx| {
        assert_eq!(app.file.name(), "extra 10.md");
        assert!(app.editor.read(cx).has_focus(w));
        for id in app.document_tabs() {
            assert_eq!(
                app.tab_editor(id).read(cx).input.text(),
                app.tab_file(id).name()
            );
        }
        assert!(!app.any_dirty(cx));
    });
}

#[test]
fn disk_decision_follows_each_passage_and_copy_keeps_its_original_position() {
    let source = (0..220)
        .map(|i| format!("Passage {i}\n"))
        .collect::<String>();
    let (_dir, path, _, mut h) = note(&source);
    h.keys("x");
    let draft = format!("x{source}");
    let from = draft.find("Passage 50\n").unwrap();
    let to = draft.find("Passage 170\n").unwrap();
    h.position_view(Selection::range(from, from + 4).into(), 45);
    h.mirror();
    h.keys("ctrl-cmd-/");
    h.position_view(Selection::range(to + 4, to).into(), 168);
    let prefix = "A new cover page\n\n";
    let disk = format!("{prefix}{source}");
    fs::write(&path, &disk).unwrap();
    h.keys("cmd-s");
    h.reviewing(true);
    h.choose_review(Choice::Copy);
    h.reviewing(false);
    h.same_note(&draft, false);
    h.update(|app, _, cx| {
        let copy = app.editor.read(cx);
        assert!(copy.mode() == EditorMode::Source);
        assert_eq!(copy.input.range(), to..to + 4);
        assert_eq!(copy.scroll_position().0, 168);
    });
    h.keys("ctrl-shift-tab");
    let shift = prefix.len() - 1;
    h.same_note(&disk, false);
    h.check_positions(&[
        (Selection::range(from + shift, from + 4 + shift).into(), 47),
        (Selection::range(to + 4 + shift, to + shift).into(), 170),
    ]);
}
