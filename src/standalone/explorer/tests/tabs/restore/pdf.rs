//! Verify a PDF can participate in history and layouts while its native
//! reader is still loading. Disk snapshots must never embed its contents.
use super::*;
use crate::standalone::pdf::{Action, Position, SidePanel, fixture};
use obim_native_editor::markdown::Kind as Span;

fn workspace() -> (tempfile::TempDir, PathBuf, Store, Host) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("notes");
    let store = Store::at(&dir.path().join("config"));
    put(&root, "A.md", "Start [here](Paper.PDF#page=3).\n");
    put(&root, "B.md", "[[Paper.PDF#page=2&selection=0,0,0,5]]");
    put(&root, "Paper.PDF.notes/Inside.md", "Some text");
    fs::write(
        root.join("Paper.PDF"),
        fixture::document("A private field guide", 5, false),
    )
    .unwrap();
    let host = Host::restart(&root, &store);
    (dir, root, store, host)
}

impl Host {
    fn open_pdf_link(&mut self) {
        assert!(self.try_open_pdf_link(), "{}", self.text());
    }

    fn try_open_pdf_link(&mut self) -> bool {
        let opened = self.update(|app, _, cx| {
            app.editor.update(cx, |ed, cx| {
                let doc = ed.markdown_snapshot().unwrap();
                let id = doc
                    .spans
                    .iter()
                    .position(|s| matches!(s.kind, Span::Link { .. }))
                    .unwrap();
                ed.open_markdown_link(&doc, id, cx)
            })
        });
        self.draw();
        opened
    }

    fn pdf_position(&mut self, page: usize) -> Position {
        self.update(|app, w, cx| {
            let file = &app.file;
            let position = file.pdf.as_ref().expect("expected PDF tab").position;
            assert_eq!(position.page + 1, page);
            assert!(file.path.is_none() && !app.dirty);
            assert!(app.editor.read(cx).input.session.is_read_only());
            assert!(app.editor.read(cx).has_focus(w));
            assert!(
                app.workspace_notes()
                    .all(|(p, _)| !p.extension().unwrap().eq_ignore_ascii_case("pdf"))
            );
            position
        })
    }
}

#[test]
fn pdf_link_goes_to_page_and_back_forward_survive_restart() {
    let (dir, root, store, mut h) = workspace();
    h.open("A.md");
    h.open_pdf_link();
    h.tabs(&["Paper.PDF"]);
    h.pdf_position(3);
    h.keys("cmd-alt-left");
    h.tabs(&["A.md"]);
    h.keys("cmd-alt-right");
    h.pdf_position(3);
    h.open("B.md");
    h.persist();
    let file = session_file(&dir.path().join("config"), &root);
    let data = fs::read_to_string(file).unwrap();
    assert!(data.contains("Paper.PDF") && !data.contains("A private field guide"));
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.tabs(&["B.md"]);
    h.keys("cmd-alt-left");
    h.pdf_position(3);
    h.keys("cmd-alt-right");
    h.open_pdf_link();
    h.pdf_position(2);
}

#[test]
fn pdf_tabs_restore_independent_positions_and_cannot_become_drafts() {
    let (_dir, root, store, mut h) = workspace();
    h.open("Paper.PDF");
    h.update(|app, _, cx| app.pdf_jump(app.editor.entity_id(), 2, cx));
    h.update(|app, w, cx| app.pdf_action(app.editor.entity_id(), Action::Outline, w, cx));
    h.mirror();
    h.pdf_position(3);
    h.update(|app, w, cx| {
        let id = app.editor.entity_id();
        app.pdf_action(id, Action::Highlights, w, cx);
        app.pdf_jump(id, 4, cx);
        app.file.pdf.as_mut().unwrap().position.y = Some(0.7);
    });
    h.keys("x y z cmd-s cmd-shift-s ctrl-cmd-r");
    assert!(!h.cx.has_pending_prompt());
    let last = h.pdf_position(5);
    assert_eq!(last.y, Some(0.7));
    assert_eq!(last.sidebar, Some(SidePanel::Highlights));
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.columns(&["Paper.PDF", "Paper.PDF"], "Paper.PDF");
    assert_eq!(h.pdf_position(5), last);
    h.update(|app, w, cx| {
        let first = app.tabs.panes[0].active;
        assert_eq!(app.tab_file(first).pdf.as_ref().unwrap().position.page, 2);
        app.select_tab(first, true, w, cx);
    });
    assert_eq!(h.pdf_position(3).sidebar, Some(SidePanel::Outline));
    assert_eq!(
        fs::read(root.join("Paper.PDF")).unwrap(),
        fixture::document("A private field guide", 5, false)
    );
}

#[test]
fn existing_pdf_target_is_selected_in_the_other_pane_without_resetting_a_note() {
    let (_dir, _root, _store, mut h) = workspace();
    h.open("Paper.PDF");
    h.mirror();
    h.open("A.md");
    h.keys("cmd-end x");
    h.open_pdf_link();
    h.columns(&["Paper.PDF", "A.md"], "Paper.PDF");
    h.pdf_position(3);
    h.update(|app, _, cx| {
        let other = app.tabs.panes[1].active;
        assert!(app.tab_editor(other).read(cx).input.text().ends_with('x'));
        assert!(app.tab_changed(other, cx));
    });
}

#[test]
fn moving_a_group_updates_pdf_tabs_preserving_each_position_and_the_note_links() {
    let (_dir, root, store, mut h) = workspace();
    h.open("Paper.PDF");
    h.mirror();
    h.update(|app, w, cx| {
        app.pdf_jump(app.editor.entity_id(), 3, cx);
        let tree = &app.explorer.tree;
        let item = tree.rows[tree.position(Path::new("Paper.PDF.notes")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.relocate(
            vec![item],
            Destination::Rename("Book.PDF".to_owned()),
            w,
            cx,
        );
    });
    h.draw();
    assert!(!h.cx.has_pending_prompt());
    h.update(|app, w, _| assert!(app.explorer.focus.is_focused(w)));
    h.keys("escape");
    h.columns(&["Book.PDF", "Book.PDF"], "Book.PDF");
    h.pdf_position(4);
    assert!(root.join("Book.PDF.notes/Inside.md").is_file());
    assert_eq!(
        fs::read_to_string(root.join("A.md")).unwrap(),
        "Start [here](Book.PDF#page=3).\n"
    );
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.columns(&["Book.PDF", "Book.PDF"], "Book.PDF");
    h.pdf_position(4);
    h.update(|app, _, _| {
        let first = app.tabs.panes[0].active;
        assert_eq!(app.tab_file(first).pdf.as_ref().unwrap().position.page, 0);
    });
}

#[test]
fn reopen_last_pdf_reuses_automatic_blank_and_keeps_reader_position() {
    let (_dir, _, _, mut h) = workspace();
    h.open("Paper.PDF");
    h.update(|app, w, cx| {
        let id = app.editor.entity_id();
        app.pdf_jump(id, 3, cx);
        app.pdf_action(id, Action::Highlights, w, cx);
    });
    h.draw();
    let position = h.pdf_position(4);
    h.keys("cmd-w");
    h.tabs(&["Untitled.md"]);
    h.keys("cmd-alt-shift-t");
    h.tabs(&["Paper.PDF"]);
    assert_eq!(h.pdf_position(4), position);
}

#[test]
fn pdf_recent_reopen_and_malformed_file_rejection_preserve_the_editor() {
    let (_dir, root, store, mut h) = workspace();
    fs::write(root.join("Bad.pdf"), b"not a PDF").unwrap();
    h.open("A.md");
    h.another("Paper.PDF");
    h.pdf_position(1);
    h.update(|app, _, cx| {
        app.pdf_jump(app.editor.entity_id(), 3, cx);
        app.file.pdf.as_mut().unwrap().position.y = Some(0.61);
    });
    h.update(|app, w, cx| app.pdf_action(app.editor.entity_id(), Action::Outline, w, cx));
    let view = h.pdf_position(4);
    assert_eq!(view.sidebar, Some(SidePanel::Outline));
    h.keys("cmd-w");
    h.tabs(&["A.md"]);
    h.update(|app, w, cx| app.reopen_tab(w, cx));
    h.draw();
    assert_eq!(h.pdf_position(4), view);
    h.keys("cmd-w cmd-end x");
    let text = h.text();
    h.open("Bad.pdf");
    h.answer("OK");
    assert_eq!(h.text(), text);
    h.update(|app, _, _| assert!(app.dirty));
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| {
        assert!(
            app.explorer
                .recent
                .iter()
                .any(|entry| entry.as_ref() == Path::new("Paper.PDF"))
        )
    });
    assert_eq!(h.text(), text);
}

#[test]
fn pdf_header_actions_keep_the_reader_and_open_the_new_note_beside_it() {
    use crate::standalone::explorer::NoteAction;
    let (_dir, root, store, mut h) = workspace();
    h.open("Paper.PDF");
    h.update(|app, w, cx| {
        app.pdf_jump(app.editor.entity_id(), 3, cx);
        let target = app.note_target(app.editor.entity_id()).unwrap();
        app.run_note_action(target, NoteAction::Bookmark(true), w, cx);
    });
    h.draw();
    h.keys("f2");
    assert_eq!(h.name().as_deref(), Some("Paper"));
    h.keys("b o o k enter");
    h.tabs(&["book.PDF"]);
    h.pdf_position(4);
    assert!(root.join("book.PDF.notes/Inside.md").exists());
    h.update(|app, w, cx| {
        let target = app.note_target(app.editor.entity_id()).unwrap();
        assert!(target.bookmarked && target.pdf);
        assert_eq!(app.explorer.bookmarks[0].as_ref(), Path::new("book.PDF"));
        app.run_note_action(target, NoteAction::AddPdfNote, w, cx);
    });
    h.draw();
    assert_eq!(h.name().as_deref(), Some("Untitled 1"));
    h.keys("n o t e enter");
    h.tabs(&["book.PDF", "note.md"]);
    assert_eq!(h.current().unwrap(), Path::new("book.PDF.notes/note.md"));
    h.keys("z");
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.tabs(&["book.PDF", "note.md"]);
    assert_eq!(h.text(), "z");
    h.open("book.PDF");
    h.pdf_position(4);
    h.tabs(&["book.PDF", "note.md"]);
}

#[test]
fn nested_pdf_links_resolve_only_the_requested_workspace_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir(root.join("Notes")).unwrap();
    let paper = fixture::document("Right paper", 5, false);
    for file in ["A%20B.pdf", "A B.pdf", "Notes/A B.pdf", "Notes/Only.pdf"] {
        fs::write(root.join(file), &paper).unwrap();
    }
    let links = [
        ("[[../A%20B.pdf#page=2|Study]]", "A%20B.pdf", 2),
        ("[study](../A%20B.pdf#page=3)", "A B.pdf", 3),
        ("[study](./A%20B.pdf#page=4)", "Notes/A B.pdf", 4),
        ("[study](A%20B.pdf#page=5)", "A B.pdf", 5),
    ];
    for (i, (text, _, _)) in links.iter().enumerate() {
        put(&root, &format!("Notes/From{i}.md"), text);
    }
    put(
        &root,
        "Notes/Missing.md",
        "[wrong sibling](Only.pdf#page=1)",
    );
    put(&root, "Notes/Plain.md", "[wrong sibling](Only.pdf)");
    put(
        &root,
        "Notes/Escape.md",
        "[outside](../../A%20B.pdf#page=1)",
    );
    let mut h = Host::new();
    h.choose(&root);
    for (i, (_, file, page)) in links.into_iter().enumerate() {
        h.open(&format!("Notes/From{i}.md"));
        h.open_pdf_link();
        h.pdf_position(page);
        h.update(|app, _, _| assert_eq!(app.file.resource(), Some(root.join(file).as_path())));
    }
    h.open("Notes/Missing.md");
    h.update(|app, _, cx| {
        app.editor
            .update(cx, |ed, cx| ed.set_folder_resources(None, cx));
    });
    assert!(!h.try_open_pdf_link(), "workspace index still loading");
    for source in ["Notes/Missing.md", "Notes/Plain.md", "Notes/Escape.md"] {
        h.open(source);
        assert!(!h.try_open_pdf_link(), "{source}");
        assert_eq!(h.current().as_deref(), Some(Path::new(source)));
    }
}

#[test]
fn copied_pdf_pages_round_trip_with_dotted_percent_and_reserved_names() {
    use obim_native_editor::markdown::PdfReference;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let files = [
        "Papers/A%20study.pdf",
        "Papers/A study.pdf",
        "Papers/A [one] #2.pdf",
        "演習/60% full.PDF",
    ];
    fs::create_dir(root.join("Papers")).unwrap();
    fs::create_dir(root.join("演習")).unwrap();
    fs::create_dir(root.join("Notes")).unwrap();
    fs::create_dir(root.join("Notes/Papers")).unwrap();
    fs::write(
        root.join("Notes/Papers/A study.pdf"),
        fixture::document("Wrong paper", 5, false),
    )
    .unwrap();
    for (i, path) in files.iter().enumerate() {
        fs::write(root.join(path), fixture::document("Right paper", 5, false)).unwrap();
        let link = PdfReference::page_link(path, i as u64 + 1).unwrap();
        fs::write(
            root.join(format!("Notes/From{i}.md")),
            format!("See {link}\n"),
        )
        .unwrap();
    }
    let mut h = Host::new();
    h.choose(&root);
    for (i, path) in files.iter().enumerate() {
        h.open(&format!("Notes/From{i}.md"));
        h.open_pdf_link();
        h.pdf_position(i + 1);
        h.update(|app, _, _| assert_eq!(app.file.resource(), Some(root.join(path).as_path())));
    }
}

#[test]
fn comment_draft_guards_close_switch_replacement_and_failed_switch() {
    for auto in [false, true] {
        let (dir, root, _, mut h) = workspace();
        let other = dir.path().canonicalize().unwrap().join("other");
        put(&other, "A.md", "different");
        h.open("Paper.PDF");
        let (id, field) = h.update(|app, w, cx| {
            app.autosave.enabled = auto;
            (app.editor.entity_id(), app.stage_comment("draft", w, cx))
        });
        h.keys("cmd-w");
        h.answer("Cancel");
        h.open("A.md");
        h.answer("OK");
        h.switch_to(Some(&other));
        h.answer("Cancel");
        h.switch_to(Some(&dir.path().join("missing")));
        h.answer("Discard Comments and Switch");
        h.answer("OK");
        h.update(|app, _, cx| {
            assert_eq!(app.explorer.root(), Some(root.as_path()));
            assert_eq!(app.editor.entity_id(), id);
            assert!(app.pdf.draft(id, cx).is_some());
            assert_eq!(field.read(cx).input.text(), "draft");
        });
        h.keys("cmd-w");
        h.update(|_, _, cx| {
            field.update(cx, |field, cx| {
                field.input.replace(None, "late").unwrap();
                cx.notify();
            })
        });
        h.answer("Discard Comment");
        h.tabs(&["Paper.PDF"]);
        if auto {
            h.switch_to(Some(&other));
            h.answer("Discard Comments and Switch");
            h.update(|app, _, _| assert_eq!(app.explorer.root(), Some(other.as_path())));
        } else {
            h.keys("cmd-w");
            h.answer("Discard Comment");
        }
        h.update(|app, _, cx| assert!(!app.any_dirty(cx)));
    }
}

#[test]
fn comment_draft_is_per_view_and_quit_decisions_are_provisional() {
    let (_dir, _, _, mut h) = workspace();
    h.use_manual_save();
    h.open("Paper.PDF");
    let id = h.update(|app, w, cx| {
        app.stage_comment("first", w, cx);
        app.editor.entity_id()
    });
    h.mirror();
    h.update(|app, w, cx| {
        app.stage_comment("second", w, cx);
    });
    h.keys("cmd-w");
    h.answer("Cancel");
    h.another("A.md");
    h.keys("x");
    h.quit();
    h.answer("Discard Comment");
    h.answer("Discard Comment");
    h.answer("Cancel");
    h.update(|app, _, cx| {
        assert!(app.pdf.draft(id, cx).is_some());
        assert_eq!(
            app.tabs
                .order()
                .filter(|&id| app.pdf.draft(id, cx).is_some())
                .count(),
            2
        );
        assert!(app.changed(cx));
    });
}

#[test]
fn moving_a_pdf_onto_its_sibling_preserves_each_views_comment_draft() {
    let (_dir, root, store, mut h) = workspace();
    h.open("Paper.PDF");
    let (destination, first) =
        h.update(|app, w, cx| (app.editor.entity_id(), app.stage_comment("first", w, cx)));
    h.mirror();
    let (source, second) = h.update(|app, w, cx| {
        let source = app.editor.entity_id();
        let second = app.stage_comment("second", w, cx);
        app.place_tab(source, Placement::Insert(0, 1), w, cx);
        (source, second)
    });
    h.draw();
    assert!(!h.cx.has_pending_prompt());
    h.tabs(&["Paper.PDF", "Paper.PDF"]);
    h.columns(&["Paper.PDF"], "Paper.PDF");
    h.update(|app, _, cx| {
        assert_eq!(app.editor.entity_id(), source);
        assert!(app.pdf.draft(destination, cx).is_some());
        assert!(app.pdf.draft(source, cx).is_some());
        assert_eq!(first.read(cx).input.text(), "first");
        assert_eq!(second.read(cx).input.text(), "second");
    });
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.tabs(&["Paper.PDF", "Paper.PDF"]);
    h.columns(&["Paper.PDF"], "Paper.PDF");
    assert_eq!(comment_texts(&mut h), ["first", "second"]);
    h.keys("cmd-w");
    h.answer("Cancel");
    assert_eq!(comment_texts(&mut h), ["first", "second"]);
    h.keys("cmd-w");
    h.answer("Discard Comment");
    h.tabs(&["Paper.PDF"]);
    assert_eq!(comment_texts(&mut h), ["first"]);
    h.keys("cmd-shift-t");
    h.tabs(&["Paper.PDF", "Paper.PDF"]);
    assert_eq!(comment_texts(&mut h), ["first"]);
}

#[test]
fn comment_draft_blocks_group_trash() {
    let (_dir, root, _, mut h) = workspace();
    h.open("Paper.PDF");
    h.update(|app, w, cx| {
        app.stage_comment("draft", w, cx);
        let tree = &app.explorer.tree;
        let item = tree.rows[tree.position(Path::new("Paper.PDF.notes")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.trash_selection(
            vec![item],
            |_, _| panic!("must not trash a comment draft"),
            w,
            cx,
        );
    });
    h.draw();
    h.answer("Move to Trash");
    h.answer("OK");
    assert!(root.join("Paper.PDF").is_file());
    h.update(|app, _, cx| assert!(app.any_dirty(cx)));
}

#[test]
fn comment_drafts_in_mirrored_panes_follow_a_group_rename() {
    let (_dir, root, _, mut h) = workspace();
    h.open("Paper.PDF");
    let first = h.update(|app, w, cx| app.stage_comment("one", w, cx));
    h.mirror();
    let second = h.update(|app, w, cx| {
        let field = app.stage_comment("two", w, cx);
        let tree = &app.explorer.tree;
        let item = tree.rows[tree.position(Path::new("Paper.PDF.notes")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.relocate(vec![item], Destination::Rename("Renamed.PDF".into()), w, cx);
        field
    });
    h.draw();
    h.columns(&["Renamed.PDF", "Renamed.PDF"], "Renamed.PDF");
    h.update(|app, _, cx| {
        for id in app.tabs.order() {
            assert_eq!(
                app.tab_file(id).resource(),
                Some(root.join("Renamed.PDF").as_path())
            );
            assert!(app.pdf.draft(id, cx).is_some());
        }
        assert_eq!(first.read(cx).input.text(), "one");
        assert_eq!(second.read(cx).input.text(), "two");
    });
}

fn comment_texts(h: &mut Host) -> Vec<String> {
    h.update(|app, _, cx| {
        app.tabs
            .order()
            .filter_map(|id| {
                let source = &app.tab_file(id).pdf.as_deref()?.source;
                app.pdf.draft(id, cx)?;
                Some(app.pdf.comment_image(id, source, cx)?.2.text().to_string())
            })
            .collect()
    })
}

#[test]
fn interrupted_comments_are_private_and_recover_independently_per_reader() {
    use std::os::unix::fs::MetadataExt;
    let (dir, root, store, mut h) = workspace();
    let bytes = fs::read(root.join("Paper.PDF")).unwrap();
    h.open("Paper.PDF");
    h.update(|app, w, cx| {
        app.stage_comment("Unsaved observation", w, cx);
        assert!(app.any_dirty(cx));
    });
    h.mirror();
    h.update(|app, w, cx| {
        app.stage_comment("Second draft", w, cx);
    });
    h.another("A.md");
    h.persist();
    drop(h);
    let json = fs::read_to_string(session_file(&dir.path().join("config"), &root)).unwrap();
    assert_eq!(json.matches("pdf_comment").count(), 2);
    for secret in [
        "Unsaved observation",
        "Second draft",
        "A private field guide",
        "boxes",
    ] {
        assert!(!json.contains(secret));
    }
    assert_eq!(fs::read(root.join("Paper.PDF")).unwrap(), bytes);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 4);
    let recovery = store.recovery_dir().unwrap();
    assert_eq!(
        fs::symlink_metadata(&recovery).unwrap().mode() & 0o777,
        0o700
    );
    assert_eq!(fs::read_dir(&recovery).unwrap().count(), 2);
    for entry in fs::read_dir(&recovery).unwrap() {
        assert_eq!(entry.unwrap().metadata().unwrap().mode() & 0o777, 0o600);
    }

    let mut r = Host::restart(&root, &store);
    assert_eq!(
        comment_texts(&mut r),
        ["Unsaved observation", "Second draft"]
    );
    r.update(|app, w, cx| app.recover_drafts(w, cx));
    r.draw();
    r.answer("OK");
    r.update(|app, w, cx| app.select_tab(app.tabs.panes[0].active, true, w, cx));
    r.keys("cmd-w");
    r.answer("Discard Comment");
    assert_eq!(fs::read_dir(&recovery).unwrap().count(), 1);
    drop(r);
    let mut r = Host::restart(&root, &store);
    assert_eq!(comment_texts(&mut r), ["Second draft"]);
    r.quit();
    r.cx.simulate_prompt_answer("Discard Comment");
    r.cx.run_until_parked();
    drop(r);
    assert_eq!(fs::read_dir(&recovery).unwrap().count(), 0);
    assert!(comment_texts(&mut Host::restart(&root, &store)).is_empty());
    assert_eq!(fs::read(root.join("Paper.PDF")).unwrap(), bytes);
}

#[test]
fn cancelled_quit_and_failed_switch_keep_comments_until_confirmed_switch() {
    let (dir, root, store, mut h) = workspace();
    h.use_manual_save();
    let other = dir.path().canonicalize().unwrap().join("other");
    put(&other, "A.md", "other");
    h.open("Paper.PDF");
    h.update(|app, w, cx| {
        app.stage_comment("Still editing", w, cx);
    });
    h.another("A.md");
    h.keys("x");
    h.persist();
    h.quit();
    h.answer("Discard Comment");
    h.answer("Cancel");
    h.switch_to(Some(&dir.path().join("missing")));
    h.answer("Discard Comments and Switch");
    h.answer("OK");
    drop(h);

    let mut r = Host::restart(&root, &store);
    assert_eq!(comment_texts(&mut r), ["Still editing"]);
    assert!(r.text().starts_with('x'));
    r.switch_to(Some(&other));
    r.answer("Discard Comments and Switch");
    r.switch_to(Some(&root));
    assert!(comment_texts(&mut r).is_empty());
    assert!(r.text().starts_with('x'));
    assert_eq!(
        fs::read_dir(store.recovery_dir().unwrap()).unwrap().count(),
        1
    );
}

#[test]
fn missing_pdf_comments_recover_as_separate_untitled_text_across_restarts() {
    let (_dir, root, store, mut h) = workspace();
    h.open("Paper.PDF");
    h.update(|app, w, cx| {
        app.stage_comment("Lost PDF", w, cx);
    });
    h.mirror();
    h.update(|app, w, cx| {
        app.stage_comment("Other view", w, cx);
    });
    h.persist();
    drop(h);
    fs::remove_file(root.join("Paper.PDF")).unwrap();
    for _ in 0..2 {
        let mut r = Host::restart(&root, &store);
        r.update(|app, _, cx| {
            let texts = app
                .tabs
                .order()
                .map(|id| {
                    assert!(app.tab_file(id).location().is_none());
                    assert!(app.tab_changed(id, cx));
                    let editor = app.tab_editor(id).read(cx);
                    assert_eq!(editor.mode(), EditorMode::PlainText);
                    editor.input.text()
                })
                .collect::<Vec<_>>();
            assert_eq!(texts, ["Lost PDF", "Other view"]);
        });
        r.persist();
        assert!(!root.join("Paper.PDF").exists());
    }
}

#[test]
fn parked_comment_survives_a_rewritten_link_and_restart_after_group_rename() {
    let (_dir, root, store, mut h) = workspace();
    h.open("Paper.PDF");
    h.update(|app, w, cx| {
        app.stage_comment("unpublished observation", w, cx);
    });
    h.another("A.md");
    h.persist();
    h.update(|app, w, cx| {
        let tree = &app.explorer.tree;
        let item = tree.rows[tree.position(Path::new("Paper.PDF.notes")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.relocate(
            vec![item],
            Destination::Rename("Book.PDF".to_owned()),
            w,
            cx,
        );
    });
    h.draw();
    assert_eq!(h.text(), "Start [here](Book.PDF#page=3).\n");
    assert_eq!(comment_texts(&mut h), ["unpublished observation"]);
    let recovery = store.recovery_dir().unwrap();
    assert_eq!(fs::read_dir(&recovery).unwrap().count(), 1);
    h.open_pdf_link();
    h.pdf_position(3);
    assert!(!h.cx.has_pending_prompt());
    assert_eq!(comment_texts(&mut h), ["unpublished observation"]);
    h.persist();
    drop(h);
    assert_eq!(fs::read_dir(recovery).unwrap().count(), 1);
    let mut restarted = Host::restart(&root, &store);
    assert_eq!(comment_texts(&mut restarted), ["unpublished observation"]);
}

fn scan_citations(h: &mut Host, pdf: &Path) -> Vec<crate::standalone::explorer::Citation> {
    let (_version, scan) = h.update(|app, _, cx| app.pdf_citations(pdf, None, cx).unwrap());
    let result = h.cx.foreground_executor.block_test(scan).unwrap();
    assert!(!result.incomplete);
    result.rows
}

#[test]
fn citation_refresh_keeps_a_real_untitled_file_separate_from_a_live_draft() {
    use crate::standalone::explorer::{Citation, CitationVersion};
    type Page = (CitationVersion, Arc<[Citation]>);
    fn page(h: &mut Host, pdf: &Path, previous: Option<&Page>) -> Page {
        let (mut version, job) = h.update(|app, _, cx| {
            let previous = previous.map(|(version, rows)| (version, rows));
            app.pdf_citations(pdf, previous, cx).unwrap()
        });
        let result = h.cx.foreground_executor.block_test(job).unwrap();
        assert!(!result.incomplete);
        assert!(h.update(|app, _, cx| version.current(app, cx)));
        version.published(true);
        (version, result.rows.into())
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let pdf = root.join("Paper.pdf");
    fs::write(&pdf, fixture::document("A private field guide", 5, false)).unwrap();
    let saved = "Saved [here](Paper.pdf#page=1&selection=0,0,0,5).";
    let path = put(&root, "Untitled.md", saved);
    let mut h = Host::new();
    h.choose(&root);
    h.open("Untitled.md");
    let file = h.update(|app, _, _| app.editor.entity_id());
    h.keys("cmd-t");
    let draft = h.update(|app, _, cx| {
        assert!(app.file.is_untitled_note());
        app.editor.update(cx, |ed, cx| {
            ed.input
                .replace(None, "Draft [here](Paper.pdf#page=2&selection=0,0,0,5).")
                .unwrap();
            cx.notify();
        });
        app.editor.entity_id()
    });
    h.draw();
    let initial = page(&mut h, &pdf, None);
    assert_eq!(initial.1.len(), 2);
    assert_eq!(initial.1[0].excerpt, "Saved here.");
    assert_eq!(initial.1[1].excerpt, "Draft here.");
    h.update(|app, _, _| {
        assert_eq!(app.citation_tab(&initial.1[0]), Some(file));
        assert_eq!(app.citation_tab(&initial.1[1]), Some(draft));
    });

    h.keys("cmd-a backspace");
    assert!(!h.update(|app, _, cx| initial.0.current(app, cx)));
    let removed = page(&mut h, &pdf, Some(&initial));
    assert_eq!(removed.1.len(), 1);
    assert_eq!(removed.1[0].excerpt, "Saved here.");
    assert!(removed.1[0].draft.is_none());
    h.keys("cmd-z");
    let restored = page(&mut h, &pdf, Some(&removed));
    assert_eq!(restored.1.len(), 2);
    assert_eq!(restored.1[1].draft, initial.1[1].draft);
    assert_eq!(fs::read_to_string(path).unwrap(), saved);
}

#[test]
fn indexed_citations_match_live_notes_for_encoded_page_keys() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let pdf = root.join("Paper.pdf");
    fs::write(&pdf, fixture::document("A private field guide", 5, false)).unwrap();
    let links = [
        "[Read](Paper.pdf#%70age=3&selection=0,0,0,5)",
        "[[Paper.pdf#%70%61%67%65=3&%61nnotation=13R|Mark]]",
        "[Entity](Paper.pdf#p&#97;ge=3&amp;selection=0,0,0,5)",
    ];
    for (i, link) in links.iter().enumerate() {
        put(&root, &format!("Note{i}.md"), link);
    }
    let mut h = Host::new();
    h.choose(&root);
    h.update(|app, _, _| {
        assert_eq!(
            app.explorer.library.sample.get().unwrap().ready,
            links.len()
        )
    });
    let disk = scan_citations(&mut h, &pdf);
    assert_eq!(disk.len(), links.len());
    assert!(disk.iter().all(|citation| citation.page == 2));
    h.open("Note0.md");
    let live = scan_citations(&mut h, &pdf);
    assert!(
        disk.iter()
            .map(|c| (&c.note, &c.focus))
            .eq(live.iter().map(|c| (&c.note, &c.focus)))
    );
    h.open_pdf_link();
    h.pdf_position(3);
}

#[test]
fn repeated_citations_reveal_the_correct_byte_offset_with_and_without_a_bom() {
    for prefix in ["", "\u{feff}"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let pdf = root.join("Paper.pdf");
        fs::write(&pdf, fixture::document("A private field guide", 5, false)).unwrap();
        let link = "[[Paper.pdf#page=3&selection=0,0,0,5|Passage]]";
        let source = format!("{prefix}# Notes\r\nFirst {link}\r\n\r\nSecond {link}\r\n");
        put(&root, "Note.md", &source);
        let mut h = Host::new();
        h.choose(&root);
        h.open("Paper.pdf");
        let mut refs = scan_citations(&mut h, &pdf);
        assert_eq!(refs.len(), 2);
        let second = refs.pop().unwrap();
        assert!(second.excerpt.contains("Second"));
        h.update(|app, w, cx| app.open_citation(second, w, cx));
        h.draw();
        assert_eq!(h.text(), source);
        let caret = h.update(|app, _, cx| app.editor.read(cx).input.range().start);
        assert_eq!(caret, source.rfind(link).unwrap());
        let first = scan_citations(&mut h, &pdf).remove(0);
        h.update(|app, w, cx| app.open_citation(first, w, cx));
        h.draw();
        let caret = h.update(|app, _, cx| app.editor.read(cx).input.range().start);
        assert_eq!(caret, source.find(link).unwrap());
    }
}

#[test]
fn citation_navigation_preserves_the_reader_in_compact_and_wide_windows_and_reuses_panes() {
    for (width, panes) in [(640., 1), (1320., 2)] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let pdf = root.join("Paper.pdf");
        let bytes = fixture::document("A private field guide", 5, false);
        fs::write(&pdf, &bytes).unwrap();
        let target = "[[Paper.pdf#page=3&selection=0,0,0,5|Passage]]";
        put(&root, "A.md", &format!("A {target}"));
        put(&root, "B.md", &format!("B {target}"));
        let mut h = Host::new();
        h.choose(&root);
        h.open("Paper.pdf");
        h.narrow(width);
        let reader = h.update(|app, _, cx| {
            let id = app.editor.entity_id();
            app.pdf_jump(id, 3, cx);
            id
        });
        let refs = scan_citations(&mut h, &pdf);
        assert_eq!(refs.len(), 2);
        let mut opened = Vec::new();
        for index in [0, 1, 0] {
            h.update(|app, w, cx| {
                app.select_tab(reader, true, w, cx);
                app.open_citation(refs[index].clone(), w, cx);
            });
            h.draw();
            h.update(|app, w, cx| {
                assert_eq!(app.tabs.panes.len(), panes);
                assert_eq!(
                    app.explorer.current.as_deref(),
                    Some(refs[index].note.as_ref())
                );
                assert!(app.editor.read(cx).has_focus(w));
                assert_eq!(app.editor.read(cx).input.range().start, 2);
                assert_eq!(app.tab_file(reader).pdf.as_ref().unwrap().position.page, 3);
                if panes == 2 {
                    assert_eq!(app.tabs.panes[0].active, reader);
                    assert_eq!(app.tabs.panes[1].active, app.editor.entity_id());
                }
                opened.push(app.editor.entity_id());
            });
        }
        assert_eq!(opened[0], opened[2]);
        h.update(|app, _, _| assert_eq!(app.tabs.order().count(), 3));
        assert_eq!(fs::read(pdf).unwrap(), bytes);
    }
}

#[test]
fn citation_scans_keep_links_beyond_4096_and_long_labels_while_excluding_oversize_notes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let pdf = root.join("Paper.pdf");
    fs::write(&pdf, fixture::document("A private field guide", 3, false)).unwrap();
    let target = "[[Paper.pdf#page=1&selection=0,0,0,5|Passage]]";
    put(&root, "A.md", &format!("{target}\r\n\r\n").repeat(4097));
    let long = format!("[{}](Paper.pdf#page=2&annotation=13R)", "前".repeat(3000));
    put(&root, "B.md", &format!("> Previous line\r\n> {long}"));
    let oversized = root.join("Oversized.md");
    let file = std::fs::File::create(&oversized).unwrap();
    std::io::Write::write_all(&mut &file, target.as_bytes()).unwrap();
    file.set_len(crate::standalone::media::TEXT_LIMIT + 1)
        .unwrap();
    let mut h = Host::new();
    h.choose(&root);
    let refs = scan_citations(&mut h, &pdf);
    assert_eq!(refs.len(), 4098);
    assert_eq!(refs[4096].line, 8193);
    let last = &refs[4097];
    assert_eq!(last.page, 1);
    assert_eq!(last.line, 2);
    assert!(last.excerpt.starts_with("Previous line 前"));
    assert_eq!(last.excerpt.chars().count(), 160);
}

#[test]
fn citation_selection_tracks_reference_style_links_after_a_new_paragraph_and_crlf_change() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let pdf = root.join("Paper.pdf");
    fs::write(&pdf, fixture::document("A private field guide", 3, false)).unwrap();
    let source = "## Methods\r\nFor A [one][paper] and for B [two][paper].\r\n\r\n[paper]: ./Paper.pdf#page=2&annotation=1R";
    put(&root, "Note.md", source);
    let mut h = Host::new();
    h.choose(&root);
    let refs = scan_citations(&mut h, &pdf);
    assert_eq!(refs.len(), 2);
    let updated = format!("Preface\n\n{}", source.replace("\r\n", "\n"));
    fs::write(root.join("Note.md"), &updated).unwrap();
    for (index, label) in [(1, "[two][paper]"), (0, "[one][paper]")] {
        h.update(|app, w, cx| app.open_citation(refs[index].clone(), w, cx));
        h.draw();
        h.update(|app, w, cx| {
            let editor = app.editor.read(cx);
            let range = editor.input.range();
            assert!(editor.has_focus(w));
            assert_eq!(&editor.input.text()[range], label);
        });
    }
    assert_eq!(fs::read_to_string(root.join("Note.md")).unwrap(), updated);
}

#[test]
fn deleted_citation_is_not_replaced_by_a_surviving_link_in_a_different_section() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let pdf = root.join("Paper.pdf");
    fs::write(&pdf, fixture::document("A private field guide", 3, false)).unwrap();
    let target = "[[Paper.pdf#page=1&selection=0,0,0,5|Passage]]";
    let other = format!("## Results\n{target}");
    put(&root, "Note.md", &format!("## Methods\n{target}\n{other}"));
    let mut h = Host::new();
    h.choose(&root);
    let refs = scan_citations(&mut h, &pdf);
    assert_eq!(refs.len(), 2);
    assert!(refs[0].resolve(&other).is_none());
    assert_eq!(&other[refs[1].resolve(&other).unwrap()], target);
    let ambiguous = format!("# New heading\n\n## Methods\n{target}\n\n## Methods\n{target}");
    assert!(refs[0].resolve(&ambiguous).is_none());
}
