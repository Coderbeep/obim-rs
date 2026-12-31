mod completion;
use super::super::{Document, menus};
use super::{AppView, Folder, Item, Kind};
use gpui::{
    AnyWindowHandle, Context, TestAppContext, TestDispatcher, Window, WindowHandle, px, size,
};
use std::fs;
use std::os::unix::fs::symlink;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

fn put(root: &Path, path: &str, text: &str) -> PathBuf {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

#[test]
fn single_level_admission_natural_order_and_pdf_companions() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for path in [
        "Folder 2/a.md",
        "Folder 10/z.md",
        "Unpaired.pdf.notes/Text.md",
        ".DS_Store",
        ".hidden/hidden.md",
        ".gitignore",
        ".visible.md",
        "ignored.md",
        "Guide.pdf",
        "Guide.pdf.notes/One.MD",
        "Blank.pdf",
        "Blank.pdf.notes/.DS_Store",
        "Note 10.md",
        "Note 02.markdown",
        "Note 2.MD",
        "Note 1.md",
        "x.png",
        "x.zip",
    ] {
        put(dir, path, "");
    }
    symlink(dir, dir.join("loop")).unwrap();
    symlink(dir.join("Note 10.md"), dir.join("linked.md")).unwrap();
    let folder = Folder::open(dir).unwrap();
    let top = folder.scan(Path::new("")).unwrap();
    let labels: Vec<_> = top.iter().map(Item::label).collect();
    assert_eq!(
        labels,
        [
            "Folder 2",
            "Folder 10",
            "Unpaired.pdf.notes",
            ".gitignore",
            ".visible",
            "Blank.pdf",
            "Guide.pdf",
            "ignored",
            "Note 1",
            "Note 02",
            "Note 2",
            "Note 10",
            "x.png",
            "x.zip",
        ]
    );
    assert_eq!(top[5].kind, Kind::Pdf);
    assert_eq!(top[6].kind, Kind::PdfNotes);
    let note = &folder.scan(&top[6].path).unwrap()[0];
    assert_eq!(note.label(), "One");
    assert_eq!(note.path.as_ref(), Path::new("Guide.pdf.notes/One.MD"));
    assert!(folder.read_note(&note.path).is_ok());
    for name in ["loop", "../", ".hidden", "/"] {
        assert!(folder.scan(Path::new(name)).is_err(), "{name}");
    }
    for name in [
        "linked.md",
        "../note.md",
        "/note.md",
        ".hidden/hidden.md",
        "x.png",
    ] {
        assert!(folder.read_note(Path::new(name)).is_err(), "{name}");
    }
}

#[test]
fn invalid_data_or_replaced_root_cannot_be_opened() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("notes");
    put(&dir, "binary.md", "Hello\0world");
    fs::write(dir.join("not-utf8.md"), [255]).unwrap();
    let folder = Folder::open(&dir).unwrap();
    assert!(folder.read_note(Path::new("binary.md")).is_err());
    assert!(folder.read_note(Path::new("not-utf8.md")).is_err());
    fs::rename(&dir, temp.path().join("original")).unwrap();
    put(&dir, "binary.md", "Replacement");
    assert!(folder.read_note(Path::new("binary.md")).is_err());
    assert!(folder.scan(Path::new("")).is_err());
}

pub(in crate::standalone) struct Host {
    cx: TestAppContext,
    window: WindowHandle<AppView>,
}

impl Host {
    pub(in crate::standalone) fn new() -> Self {
        let mut cx = TestAppContext::build_with_text_system(
            TestDispatcher::new(73),
            None,
            Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        cx.update(menus::install);
        let window = cx.open_window(size(px(1020.), px(670.)), |w, cx| {
            AppView::new(Document::blank(), w, cx)
        });
        let mut host = Self { cx, window };
        host.draw();
        host
    }
    pub(in crate::standalone) fn update<R>(
        &mut self,
        f: impl FnOnce(&mut AppView, &mut Window, &mut Context<AppView>) -> R,
    ) -> R {
        self.window.update(&mut self.cx, f).unwrap()
    }
    pub(in crate::standalone) fn draw(&mut self) {
        self.cx.run_until_parked();
        AnyWindowHandle::from(self.window)
            .update(&mut self.cx, |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        self.cx.run_until_parked();
    }
    pub(in crate::standalone) fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(self.window.into(), keys);
        self.draw();
    }
    fn choose(&mut self, dir: &Path) {
        self.keys("cmd-shift-o");
        self.cx.simulate_path_prompt_response(|options| {
            assert!(options.directories && !options.files && !options.multiple);
            Some(vec![dir.to_owned()])
        });
        self.draw();
        self.update(|app, w, _| {
            assert_eq!(
                app.explorer.root(),
                Some(dir.canonicalize().unwrap().as_path())
            );
            assert!(app.explorer.shown && app.explorer.focus.is_focused(w));
        });
    }
    pub(in crate::standalone) fn answer(&mut self, button: &str) {
        assert!(self.cx.has_pending_prompt(), "{button}");
        self.cx.simulate_prompt_answer(button);
        self.draw();
    }
    fn text(&mut self) -> String {
        self.update(|app, _, cx| app.editor.read(cx).input.text())
    }
    fn current(&mut self) -> Option<PathBuf> {
        self.update(|app, _, _| app.explorer.current.as_deref().map(Path::to_owned))
    }
    fn open(&mut self, path: &str) {
        self.update(|app, w, cx| app.request_note(Arc::from(Path::new(path)), true, w, cx));
        self.draw();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.cx.quit();
    }
}

#[test]
fn picker_keeps_draft_and_keyboard_navigation_isolated_until_activation() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    put(dir, "Folder/note.MARKDOWN", "# Hello\r\n");
    put(dir, "Z.png", "unavailable");
    let mut host = Host::new();
    host.keys("d r a f t");
    host.choose(dir);
    assert_eq!(host.text(), "draft");
    host.update(|app, _, _| {
        assert_eq!(app.explorer.tree.dirs.len(), 1);
        assert!(
            app.explorer
                .tree
                .position(Path::new("Folder/note.MARKDOWN"))
                .is_none()
        );
    });
    host.keys("cmd-a cmd-b cmd-z right");
    assert_eq!(host.text(), "draft");
    host.keys("right");
    host.update(|app, _, _| {
        assert_eq!(
            app.explorer.tree.focus.as_deref(),
            Some(Path::new("Folder/note.MARKDOWN"))
        );
    });
    host.keys("enter");
    host.answer("Cancel");
    assert_eq!(host.text(), "draft");
    assert_eq!(host.current(), None);
    host.keys("end enter");
    assert!(!host.cx.has_pending_prompt());
    assert_eq!(host.current().unwrap(), Path::new("Z.png"));
    host.keys("cmd-w");
    assert_eq!(host.text(), "draft");
    host.keys("ctrl-cmd-e end up enter");
    host.answer("Discard");
    assert_eq!(host.current().unwrap(), Path::new("Folder/note.MARKDOWN"));
    assert_eq!(host.text(), "# Hello\r\n");
    host.keys("x");
    host.open("Folder/note.MARKDOWN");
    assert!(!host.cx.has_pending_prompt());
    assert_eq!(host.text(), "x# Hello\r\n");
    host.keys("cmd-z");
    assert_eq!(host.text(), "# Hello\r\n");
    host.keys("ctrl-cmd-e left left");
    host.update(|app, _, _| assert!(app.explorer.tree.expanded.is_empty()));
    host.keys("escape y");
    assert_eq!(host.text(), "y# Hello\r\n");
    host.keys("cmd-alt-e");
    host.update(|app, _, _| assert!(!app.explorer.shown));
    host.keys("cmd-alt-e cmd-shift-o");
    host.cx.simulate_path_prompt_response(|_| None);
    host.draw();
    assert_eq!(host.current().unwrap(), Path::new("Folder/note.MARKDOWN"));
    assert_eq!(host.text(), "y# Hello\r\n");
}

#[test]
fn cancel_save_discard_and_conflict_only_commit_successful_targets() {
    let dir = tempfile::tempdir().unwrap();
    let a = put(dir.path(), "a.md", "A");
    let b = put(dir.path(), "b.md", "B");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("a.md");
    host.keys("x");
    host.open("b.md");
    host.answer("Cancel");
    host.update(|app, _, cx| {
        let p = &app.explorer;
        assert_eq!(p.current.as_deref(), Some(Path::new("a.md")));
        assert_eq!(p.recent.len(), 1);
        assert!(p.tree.selected.contains(Path::new("a.md")));
        assert_eq!(
            app.editor.read(cx).input.session.selection().head.offset.0,
            1
        );
        assert!(app.changed(cx));
    });
    host.open("b.md");
    host.answer("Save");
    assert_eq!(fs::read_to_string(&a).unwrap(), "xA");
    assert_eq!(host.text(), "B");
    host.keys("cmd-z y");
    assert_eq!(host.text(), "yB");
    fs::write(&b, "External").unwrap();
    host.open("a.md");
    host.answer("Save");
    host.answer("OK");
    assert_eq!(host.text(), "yB");
    assert_eq!(host.current().unwrap(), Path::new("b.md"));
    host.open("a.md");
    host.answer("Discard");
    assert_eq!(host.text(), "xA");
    assert_eq!(fs::read_to_string(&b).unwrap(), "External");
    host.update(|app, _, _| {
        assert_eq!(app.explorer.recent.len(), 2);
        assert_eq!(&*app.explorer.recent[0], Path::new("a.md"));
    });
}

#[test]
fn untitled_save_defaults_to_the_chosen_folder_and_refreshes_new_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    put(&root, "next.md", "Next");
    let destination = root.join("Draft.md");
    let mut host = Host::new();
    host.choose(&root);
    host.keys("escape a b c");
    host.open("next.md");
    host.answer("Save");
    host.cx.simulate_new_path_selection(|base| {
        assert_eq!(base, root);
        None
    });
    host.draw();
    assert_eq!(host.text(), "abc");
    assert_eq!(host.current(), None);
    host.keys("cmd-s");
    host.cx.simulate_new_path_selection(|base| {
        assert_eq!(base, root);
        Some(destination.clone())
    });
    host.draw();
    assert_eq!(host.current().unwrap(), Path::new("Draft.md"));
    assert_eq!(fs::read_to_string(&destination).unwrap(), "abc");
    host.update(|app, _, _| assert!(app.explorer.tree.position(Path::new("Draft.md")).is_some()));
    host.keys("cmd-alt-n");
    assert_eq!(host.current(), None);
    assert_eq!(host.text(), "");
    host.open("Draft.md");
    assert_eq!(host.text(), "abc");
}

#[test]
fn replacing_a_note_or_its_parent_during_the_prompt_preserves_the_draft() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("notes");
    put(&dir, "source.md", "original");
    let target = put(&dir, "sub/target.md", "safe");
    let outside = temp.path().join("outside");
    let other = put(&outside, "target.md", "unrelated");
    let mut host = Host::new();
    host.choose(&dir);
    host.open("source.md");
    host.keys("x");
    host.open("sub/target.md");
    fs::rename(&target, dir.join("sub/bak.md")).unwrap();
    symlink(&other, &target).unwrap();
    host.answer("Discard");
    host.answer("OK");
    assert_eq!(host.text(), "xoriginal");
    fs::remove_file(&target).unwrap();
    fs::rename(dir.join("sub/bak.md"), &target).unwrap();
    host.open("sub/target.md");
    fs::rename(dir.join("sub"), dir.join("moved")).unwrap();
    symlink(&outside, dir.join("sub")).unwrap();
    host.answer("Discard");
    host.answer("OK");
    assert_eq!(host.text(), "xoriginal");
    assert_eq!(host.current().unwrap(), Path::new("source.md"));
    assert_eq!(fs::read_to_string(other).unwrap(), "unrelated");
    host.update(|app, _, cx| {
        assert!(app.changed(cx));
        assert_eq!(app.explorer.recent.len(), 1);
    });
}

#[test]
fn stale_scans_slow_opens_and_external_renames_do_not_replace_the_wrong_document() {
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("One");
    let second = temp.path().join("Two");
    put(&first, "a.md", "One");
    put(&second, "a.md", "Two");
    let b = put(&second, "b.md", "Three");
    let mut host = Host::new();
    host.update(|app, w, cx| {
        app.choose_folder(first.clone(), w, cx);
        app.choose_folder(second.clone(), w, cx);
    });
    host.draw();
    host.update(|app, w, cx| {
        assert_eq!(
            app.explorer.root(),
            Some(second.canonicalize().unwrap().as_path())
        );
        app.request_note(Arc::from(Path::new("a.md")), true, w, cx);
        app.request_note(Arc::from(Path::new("b.md")), true, w, cx);
    });
    host.draw();
    assert_eq!(host.text(), "Three");
    host.update(|app, w, cx| {
        app.request_note(Arc::from(Path::new("a.md")), true, w, cx);
        app.editor.update(cx, |editor, cx| {
            editor.input.replace(None, "x").unwrap();
            cx.notify();
        });
    });
    host.draw();
    assert_eq!(host.text(), "xThree");
    assert_eq!(host.current().unwrap(), Path::new("b.md"));
    fs::rename(second.join("a.md"), second.join("renamed.md")).unwrap();
    host.keys("cmd-r");
    assert_eq!(host.text(), "xThree");
    host.update(|app, w, cx| {
        assert!(
            app.explorer
                .tree
                .position(Path::new("renamed.md"))
                .is_some()
        );
        assert!(app.explorer.tree.position(Path::new("a.md")).is_none());
        assert!(app.explorer.tree.selected.contains(Path::new("b.md")));
        app.refresh_files(w, cx);
        app.choose_folder(first.clone(), w, cx);
    });
    host.draw();
    assert_eq!(host.current(), None);
    assert_eq!(host.text(), "xThree");
    host.update(|app, _, _| {
        assert!(app.explorer.recent.is_empty());
        assert!(app.explorer.tree.position(Path::new("b.md")).is_none());
    });
    host.keys("cmd-s");
    assert_eq!(fs::read_to_string(b).unwrap(), "xThree");
    assert_eq!(fs::read_to_string(first.join("a.md")).unwrap(), "One");
}

#[test]
fn refresh_and_sort_keep_a_scrolled_anchor_and_shortcuts_preserve_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for i in 1..=140 {
        put(root, &format!("Note {i}.md"), &i.to_string());
    }
    let mut host = Host::new();
    host.choose(root);
    host.keys("end");
    host.update(|app, _, _| {
        let p = &app.explorer;
        assert_eq!(p.tree.focus.as_deref(), Some(Path::new("Note 140.md")));
        assert!(p.top().is_some());
        p.scroll.scroll_to_item(60, gpui::ScrollStrategy::Top);
    });
    host.draw();
    let anchor = host.update(|app, _, _| app.explorer.top().unwrap());
    assert_eq!(anchor.0.as_ref(), Path::new("Note 61.md"));
    put(root, "Note 0.md", "0");
    host.keys("cmd-r");
    host.update(|app, _, cx| {
        assert_eq!(app.explorer.top(), Some(anchor.clone()));
        app.explorer.tree.descending = true;
        app.project(cx);
    });
    host.draw();
    host.update(|app, w, cx| {
        assert_eq!(app.explorer.top(), Some(anchor.clone()));
        app.request_note(Arc::from(Path::new("Note 71.md")), false, w, cx);
    });
    host.draw();
    assert_eq!(host.text(), "71");
    host.update(|app, _, _| {
        let p = &app.explorer;
        assert_eq!(p.top(), Some(anchor));
        assert_eq!(p.tree.focus.as_deref(), Some(Path::new("Note 140.md")));
        assert!(p.tree.selected.contains(Path::new("Note 140.md")));
        assert_eq!(p.current.as_deref(), Some(Path::new("Note 71.md")));
    });
    host.keys("ctrl-cmd-e home enter");
    assert_eq!(host.text(), "140");
    host.keys("ctrl-cmd-e end enter");
    assert_eq!(host.text(), "0");
}

#[test]
fn external_open_expands_missing_ancestors_and_hidden_folders_stay_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::new();
    host.choose(dir.path());
    host.update(|app, _, _| {
        assert!(matches!(
            app.explorer.tree.rows.as_slice(),
            [super::Row::Hint {
                message: "Empty folder",
                ..
            }]
        ));
    });
    let relative = "New folder/Group/日本語.md";
    let created = put(dir.path(), relative, "# Unicode");
    host.keys("cmd-o");
    host.cx.simulate_path_prompt_response(|o| {
        assert!(o.files && !o.directories);
        Some(vec![created])
    });
    host.draw();
    host.update(|app, _, _| {
        let p = &app.explorer;
        assert_eq!(p.current.as_deref(), Some(Path::new(relative)));
        assert_eq!(p.tree.focus.as_deref(), Some(Path::new(relative)));
        assert!(p.tree.position(Path::new(relative)).is_some());
    });
    host.keys("cmd-o");
    let hidden = put(dir.path(), ".system/secret.md", "Private");
    host.cx
        .simulate_path_prompt_response(|_| Some(vec![hidden]));
    host.draw();
    assert_eq!(host.text(), "Private");
    assert_eq!(host.current(), None);
    host.update(|app, _, _| assert_eq!(app.explorer.recent.len(), 1));
}

#[test]
fn failed_folder_selection_can_retry_and_never_resets_a_valid_folder() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("unavailable");
    let mut host = Host::new();
    host.update(|app, w, cx| app.choose_folder(path.clone(), w, cx));
    host.draw();
    host.update(|app, _, _| assert!(app.explorer.failed.is_some()));
    put(&path, "Test.md", "Test");
    host.keys("enter");
    host.keys("enter");
    assert_eq!(host.text(), "Test");
    host.keys("x");
    host.update(|app, w, cx| app.choose_folder(temp.path().join("missing"), w, cx));
    host.draw();
    host.answer("OK");
    assert_eq!(host.text(), "xTest");
    assert_eq!(host.current().unwrap(), Path::new("Test.md"));
    host.update(|app, _, _| {
        assert_eq!(
            app.explorer.root(),
            Some(path.canonicalize().unwrap().as_path())
        )
    });
}

#[test]
fn same_named_replacement_is_a_new_folder_and_symlinked_parents_block_saving() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("notes");
    put(&dir, "doc.md", "Original");
    let other = temp.path().join("unrelated");
    let target = put(&other, "doc.md", "Original");
    let mut host = Host::new();
    host.choose(&dir);
    host.open("doc.md");
    host.update(|app, w, cx| app.toggle_bookmark(Arc::from(Path::new("doc.md")), w, cx));
    host.draw();
    host.keys("x");
    fs::rename(&dir, temp.path().join("previous")).unwrap();
    symlink(&other, &dir).unwrap();
    host.keys("cmd-s");
    host.answer("OK");
    assert_eq!(host.text(), "xOriginal");
    assert_eq!(fs::read_to_string(&target).unwrap(), "Original");
    fs::remove_file(&dir).unwrap();
    let replacement = put(&dir, "doc.md", "Original");
    put(&dir, "other.md", "Different folder");
    host.choose(&dir);
    host.update(|app, _, cx| {
        assert!(app.explorer.bookmarks.is_empty());
        assert!(app.explorer.recent.is_empty());
        assert!(app.explorer.current.is_none());
        assert!(app.explorer.tree.position(Path::new("other.md")).is_some());
        assert!(app.changed(cx));
    });
    host.keys("cmd-s");
    host.answer("OK");
    assert_eq!(fs::read_to_string(replacement).unwrap(), "Original");
    assert_eq!(host.text(), "xOriginal");
    host.open("doc.md");
    host.answer("Discard");
    assert_eq!(host.text(), "Original");
}

#[test]
fn shared_bookmarks_are_relative_ordered_and_preserve_unrecognized_records() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("vault");
    put(&dir, "Topic/One.md", "A");
    put(&dir, "Two.MARKDOWN", "B");
    put(&dir, "Reference.pdf", "");
    let root = Folder::open(&dir).unwrap();
    assert!(root.bookmarks().unwrap().is_empty());
    assert!(!dir.join(".obim").exists());
    let source = put(
        &dir,
        ".obim/bookmarks.json",
        r#"{"version":3,"items":[
        {"type":"heading","path":"Topic/One.md","heading":"Heading"},
        {"type":"file","path":"Topic/One.md"},{"type":"file","path":"Topic/One.md"},
        {"type":"file","path":"Reference.pdf"},{"type":"file","path":"missing.md"},
        {"type":"file","path":"../outside.md"}
    ]}"#,
    );
    put(temp.path(), "outside.md", "secret");
    let paths = root
        .set_bookmarks(&[Arc::from(Path::new("Two.MARKDOWN"))], true)
        .unwrap();
    assert_eq!(
        paths.iter().map(|p| p.as_ref()).collect::<Vec<_>>(),
        [
            Path::new("Topic/One.md"),
            Path::new("Reference.pdf"),
            Path::new("Two.MARKDOWN")
        ]
    );
    let paths = root
        .set_bookmarks(&[Arc::from(Path::new("Topic/One.md"))], false)
        .unwrap();
    assert_eq!(paths.len(), 2);
    let parsed: serde_json::Value = serde_json::from_slice(&fs::read(&source).unwrap()).unwrap();
    assert_eq!(parsed["items"][0]["heading"], "Heading");
    assert_eq!(parsed["version"], 3);
    assert_eq!(
        parsed["items"].as_array().unwrap().last().unwrap()["path"],
        "Two.MARKDOWN"
    );
    fs::write(&source, "[broken").unwrap();
    assert!(
        root.set_bookmarks(&[Arc::from(Path::new("Two.MARKDOWN"))], false)
            .is_err()
    );
    assert_eq!(fs::read_to_string(source).unwrap(), "[broken");
}

#[test]
fn link_in_place_of_bookmarks_or_metadata_directory_is_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let outside = put(temp.path(), "external/bookmarks.json", r#"{"items":[]}"#);
    let dir = temp.path().join("root");
    put(&dir, "a.md", "A");
    let folder = Folder::open(&dir).unwrap();
    let metadata = dir.join(".obim");
    symlink(outside.parent().unwrap(), &metadata).unwrap();
    assert!(folder.bookmarks().is_err());
    assert!(
        folder
            .set_bookmarks(&[Arc::from(Path::new("a.md"))], true)
            .is_err()
    );
    fs::remove_file(&metadata).unwrap();
    fs::create_dir(&metadata).unwrap();
    symlink(&outside, metadata.join("bookmarks.json")).unwrap();
    assert!(
        folder
            .set_bookmarks(&[Arc::from(Path::new("a.md"))], true)
            .is_err()
    );
    assert_eq!(fs::read_to_string(outside).unwrap(), r#"{"items":[]}"#);
}

#[test]
fn shortcuts_restore_in_a_fresh_host_and_stay_scoped_to_the_chosen_folder() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("Alpha");
    let b = dir.path().join("Beta");
    let config = dir.path().join("app-data");
    let store = super::Store::at(&config);
    put(&a, "Notes/First.md", "a");
    put(&a, "Second.md", "b");
    put(&b, "Notes/First.md", "c");
    let mut host = Host::new();
    host.update(|app, _, _| app.explorer.store = store.clone());
    host.choose(&a);
    host.open("Second.md");
    host.open("Notes/First.md");
    host.update(|app, w, cx| app.toggle_bookmark(Arc::from(Path::new("Notes/First.md")), w, cx));
    host.draw();
    host.open("Second.md");
    // Collapse before closing. A shortcut to a child must not re-open it.
    host.keys("ctrl-cmd-e home left cmd-alt-e");
    assert!(!store.layout().shown);
    assert_eq!(store.layout().folder.unwrap(), a.canonicalize().unwrap());
    drop(host);
    let mut restored = Host::new();
    restored.update(|app, _, _| app.explorer.store = store.clone());
    restored.choose(&a);
    restored.update(|app, _, _| {
        let panel = &app.explorer;
        assert_eq!(panel.recent.len(), 2);
        assert_eq!(panel.recent[0].as_ref(), Path::new("Second.md"));
        assert_eq!(panel.bookmarks[0].as_ref(), Path::new("Notes/First.md"));
        assert_eq!(panel.tree.dirs.len(), 1);
    });
    restored.choose(&b);
    restored.update(|app, _, _| {
        assert!(app.explorer.recent.is_empty());
        assert!(app.explorer.bookmarks.is_empty());
        assert_eq!(app.explorer.tree.dirs.len(), 1);
    });
    restored.open("Notes/First.md");
    assert!(!b.join(".obim").exists());
    fs::remove_file(a.join("Notes/First.md")).unwrap();
    restored.choose(&a);
    restored.update(|app, _, _| {
        assert_eq!(app.explorer.recent.len(), 1);
        assert!(app.explorer.bookmarks.is_empty());
    });
}

impl Host {
    fn name(&mut self) -> Option<String> {
        self.update(|app, w, cx| {
            app.explorer.name_field().map(|field| {
                assert!(field.read(cx).has_focus(w));
                field.read(cx).input.text()
            })
        })
    }
}

#[test]
fn new_items_are_numbered_exclusive_and_bound_to_the_selected_directory() {
    use super::NewKind::{Folder as Subfolder, Note};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    put(root, "Group/Untitled 1.markdown", "untouched");
    put(root, "Group/Untitled 2.md", "untouched");
    put(root, "Group/New folder 1/test.md", "test");
    put(root, "Group/Guide.pdf", "");
    let folder = Folder::open(root).unwrap();
    let parent = Path::new("Group");
    let (target, suggestion) = folder.prepare(parent, Note).unwrap();
    assert_eq!(suggestion, "Untitled 3");
    assert_eq!(folder.prepare(parent, Subfolder).unwrap().1, "New folder 2");
    for invalid in [
        "",
        " ",
        ".",
        "..",
        ".obim",
        "../escape",
        "/abs",
        "a\\b",
        "a/b",
        "a:b",
        "a\nb",
        "a\0b",
        &"a".repeat(256),
    ] {
        assert!(folder.create(&target, Note, invalid).is_err());
        assert!(folder.create(&target, Subfolder, invalid).is_err());
    }
    assert!(
        folder
            .create(&target, Subfolder, "Guide.pdf.notes")
            .is_err()
    );
    for name in ["Untitled 2", "Untitled 2.md", "Untitled 1.markdown"] {
        let error = folder.create(&target, Note, name).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    }
    assert_eq!(
        fs::read_to_string(root.join("Group/Untitled 2.md")).unwrap(),
        "untouched"
    );
    assert_eq!(
        folder.create(&target, Note, "  Café 🪐  ").unwrap(),
        Path::new("Group/Café 🪐.md")
    );
    assert_eq!(
        folder.create(&target, Note, "图表.MARKDOWN").unwrap(),
        Path::new("Group/图表.MARKDOWN")
    );
    assert_eq!(
        folder.create(&target, Subfolder, "Work").unwrap(),
        Path::new("Group/Work")
    );
    assert!(folder.create(&target, Subfolder, "Work").is_err());
    let outside = temp.path().join("Outside");
    fs::create_dir(&outside).unwrap();
    put(&outside, "Keep.md", "original");
    symlink(outside.join("Keep.md"), root.join("Group/Link.md")).unwrap();
    assert!(folder.create(&target, Note, "Link").is_err());
    assert_eq!(
        fs::read_to_string(outside.join("Keep.md")).unwrap(),
        "original"
    );
    fs::rename(root.join("Group"), root.join("Old")).unwrap();
    symlink(&outside, root.join("Group")).unwrap();
    assert!(folder.create(&target, Note, "Moved").is_err());
    assert!(folder.prepare(parent, Note).is_err());
    fs::remove_file(root.join("Group")).unwrap();
    fs::create_dir(root.join("Group")).unwrap();
    assert!(folder.create(&target, Subfolder, "Moved").is_err());
    for dir in ["Group", "Old", "Outside"] {
        assert!(!root.join(dir).join("Moved.md").exists());
        assert!(!root.join(dir).join("Moved").exists());
    }
}

#[test]
fn files_create_actions_keep_keyboard_focus_and_create_at_the_root() {
    use super::view::FileControl;
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Archive/A.md", "body");
    put(dir.path(), "Plan.md", "other");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("home shift-tab");
    let at = |h: &mut Host, target| {
        h.update(|app, w, _| {
            assert!(app.explorer.focus.is_focused(w));
            assert!(app.explorer.at_control(target), "{target:?}");
        });
    };
    at(&mut h, FileControl::Create);
    h.keys("enter");
    at(&mut h, FileControl::Note);
    h.keys("tab delete cmd-a shift-f10");
    assert!(!h.cx.has_pending_prompt());
    h.update(|app, _, _| {
        assert!(app.explorer.menu.is_none());
        assert_eq!(app.explorer.tree.selected.len(), 1);
    });
    at(&mut h, FileControl::Folder);
    h.keys("shift-tab");
    at(&mut h, FileControl::Note);
    h.keys("escape");
    at(&mut h, FileControl::Create);
    h.update(|app, _, _| assert!(!app.explorer.new_actions));
    h.keys("space tab enter");
    assert_eq!(h.name().as_deref(), Some("New folder 1"));
    h.update(|app, _, _| {
        assert!(app.explorer.control.is_none());
        assert!(!app.explorer.new_actions);
    });
    h.keys("n e s t enter");
    h.update(|app, w, _| {
        assert!(app.explorer.focus.is_focused(w));
        assert!(app.explorer.control.is_none());
        assert!(app.explorer.tree.selected.contains(Path::new("nest")));
    });
    assert!(dir.path().join("nest").is_dir());
    assert!(!dir.path().join("Archive/nest").exists());
    h.keys("ctrl-cmd-e home shift-tab enter enter");
    assert_eq!(h.name().as_deref(), Some("Untitled 1"));
    h.update(|app, _, _| assert!(app.explorer.control.is_none()));
    h.keys("escape");
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    assert!(dir.path().join("Untitled 1.md").is_file());
}

#[test]
fn files_toolbar_tabs_to_sort_and_search_and_dismisses_on_blur() {
    use super::view::FileControl;
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "body");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("shift-tab shift-tab shift-tab");
    h.update(|app, _, _| assert!(app.explorer.at_control(FileControl::Sort)));
    h.keys("tab");
    h.update(|app, _, _| assert!(app.explorer.at_control(FileControl::Files)));
    h.keys("shift-tab enter");
    h.update(|app, _, _| assert!(app.explorer.menu.is_some()));
    h.keys("escape shift-tab");
    h.update(|app, _, _| assert!(app.explorer.at_control(FileControl::Search)));
    h.keys("space");
    h.update(|app, _, _| {
        assert!(app.explorer.picker_open());
        assert!(app.explorer.control.is_none());
    });
    h.keys("escape ctrl-cmd-e shift-tab enter");
    h.update(|app, _, _| assert!(app.explorer.at_control(FileControl::Note)));
    h.keys("cmd-p");
    h.update(|app, _, _| {
        assert!(app.explorer.picker_open());
        assert!(!app.explorer.new_actions);
        assert!(app.explorer.control.is_none());
    });
}

#[test]
fn files_collapsed_tree_never_targets_its_hidden_selection() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "body");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("ctrl-cmd-e home shift-tab shift-tab enter escape");
    h.update(|app, w, cx| {
        assert!(app.editor.read(cx).has_focus(w));
        assert!(!app.explorer.sections.files);
        assert!(app.explorer.control.is_none());
        assert!(app.explorer.tree.selected.contains(Path::new("A.md")));
        // A pointer collapse can leave the panel focused without an
        // active toolbar control. Its old selection is still unavailable.
        w.focus(&app.explorer.focus, cx);
    });
    h.keys("delete cmd-backspace f2 cmd-d shift-f10");
    assert!(!h.cx.has_pending_prompt());
    assert!(h.name().is_none());
    h.update(|app, w, _| {
        assert!(!app.explorer.tree_has_focus(w));
        assert!(app.explorer.menu.is_none());
    });
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    h.keys("home f2");
    assert!(h.name().is_some());
}

#[test]
fn create_in_a_selected_folder_keeps_the_draft_until_a_successful_note_open() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Draft.md", "old");
    let mut host = Host::new();
    host.choose(root);
    host.open("Draft.md");
    host.keys("cmd-a k e e p");
    host.keys("cmd-shift-n");
    assert_eq!(host.name().as_deref(), Some("New folder 1"));
    host.keys("n e s t");
    assert_eq!(host.name().as_deref(), Some("nest"));
    host.keys("cmd-a cmd-b cmd-c cmd-x");
    assert_eq!(host.name().as_deref(), Some(""));
    host.keys("cmd-v");
    assert_eq!(host.name().as_deref(), Some("nest"));
    host.keys("enter");
    assert!(!host.cx.has_pending_prompt());
    assert!(root.join("nest").is_dir());
    assert_eq!(host.text(), "keep");
    host.update(|app, w, cx| {
        assert!(app.explorer.focus.is_focused(w));
        assert!(app.explorer.tree.selected.contains(Path::new("nest")));
        assert!(app.changed(cx));
    });
    host.keys("cmd-n");
    host.answer("Cancel");
    assert!(!root.join("nest/Untitled 1.md").exists());
    assert!(host.name().is_none());
    assert_eq!(host.text(), "keep");
    host.keys("ctrl-cmd-e home cmd-n");
    host.answer("Save");
    assert_eq!(fs::read_to_string(root.join("Draft.md")).unwrap(), "keep");
    assert!(root.join("nest/Untitled 1.md").is_file());
    assert_eq!(host.name().as_deref(), Some("Untitled 1"));
    host.update(|app, _, _| {
        assert_eq!(app.tabs.order().count(), 2);
        assert_eq!(
            app.explorer.creation.as_ref().unwrap().header,
            Some(app.editor.entity_id())
        );
    });
    host.keys("s t a r enter");
    assert!(!root.join("nest/Untitled 1.md").exists());
    assert_eq!(host.current().unwrap(), Path::new("nest/star.md"));
    assert_eq!(host.name(), None);
    assert_eq!(host.text(), "");
    host.update(|app, _, cx| {
        assert!(!app.changed(cx));
        assert_eq!(app.explorer.recent[0].as_ref(), Path::new("nest/star.md"));
        assert!(
            app.explorer
                .tree
                .selected
                .contains(Path::new("nest/star.md"))
        );
    });
    host.keys("a b c cmd-s");
    assert_eq!(
        fs::read_to_string(root.join("nest/star.md")).unwrap(),
        "abc"
    );
}

#[test]
fn naming_survives_refresh_conflicts_and_escape_and_never_undoes_the_note() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Untitled 1.md", "old");
    let mut host = Host::new();
    host.choose(root);
    host.keys("cmd-n");
    assert_eq!(host.name().as_deref(), Some("Untitled 2"));
    host.keys("m y");
    // Replacing a selection and the following insertion are separate groups.
    host.keys("cmd-z");
    assert_eq!(host.name().as_deref(), Some("m"));
    host.keys("cmd-z");
    assert_eq!(host.name().as_deref(), Some("Untitled 2"));
    host.keys("cmd-shift-z cmd-shift-z");
    assert_eq!(host.name().as_deref(), Some("my"));
    put(root, "my.md", "theirs");
    host.update(|app, w, cx| app.rescan(false, w, cx));
    host.draw();
    assert_eq!(host.name().as_deref(), Some("my"));
    host.keys("enter");
    host.update(|app, _, _| assert!(app.explorer.creation.as_ref().unwrap().error.is_some()));
    assert_eq!(fs::read_to_string(root.join("my.md")).unwrap(), "theirs");
    host.keys("cmd-a n e w");
    host.keys("enter");
    assert_eq!(host.current().unwrap(), Path::new("new.md"));
    assert!(!root.join("Untitled 2.md").exists());
    host.keys("x");
    host.keys("cmd-n");
    host.answer("Cancel");
    assert!(host.name().is_none());
    assert!(!root.join("Untitled 2.md").exists());
    assert_eq!(host.text(), "x");
    host.keys("cmd-shift-n");
    host.keys("cmd-alt-e");
    assert_eq!(host.name(), None);
    host.keys("cmd-z");
    assert_eq!(host.text(), "");
    assert!(!root.join("New folder 1").exists());
}

#[test]
fn new_folder_from_no_workspace_prompts_and_uses_the_chosen_root() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::new();
    host.keys("cmd-shift-n");
    host.cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec![dir.path().to_owned()])
    });
    host.draw();
    assert_eq!(host.name().as_deref(), Some("New folder 1"));
    host.keys("enter");
    assert!(dir.path().join("New folder 1").is_dir());
    host.keys("cmd-n");
    host.keys("enter");
    assert_eq!(
        host.current().unwrap(),
        Path::new("New folder 1/Untitled 1.md")
    );
}

#[test]
fn section_weights_redistribute_and_never_hide_the_files_input_in_a_small_window() {
    use super::Sections;
    let sections = Sections::default();
    assert_eq!(sections.heights(632.), [400., 200., 32.]);
    let resized = sections.divider(1, 632.).unwrap().moved(-100.);
    assert_eq!(resized.heights(632.), [300., 300., 32.]);
    let all = Sections {
        recent: true,
        ..resized
    };
    assert_eq!(all.heights(800.), [300., 300., 200.]);
    let hidden = Sections {
        bookmarks: false,
        ..all
    };
    let moved = hidden.divider(2, 632.).unwrap().moved(40.);
    assert_eq!(moved.weights[1], hidden.weights[1]);
    assert!(hidden.divider(1, 632.).is_none());
    assert_eq!(moved.heights(632.).map(f32::round), [400., 32., 200.]);
    assert_eq!(
        all.divider(2, 800.).unwrap().moved(500.).heights(800.)[2],
        72.
    );
    for height in [126., 146., 200., 240., 500., 716., 1100.] {
        for mask in 1..8 {
            let state = Sections {
                files: mask & 1 != 0,
                bookmarks: mask & 2 != 0,
                recent: mask & 4 != 0,
                ..all
            };
            let sizes = state.heights(height);
            assert!((sizes.iter().sum::<f32>() - height).abs() < 0.001);
            assert!(sizes.iter().all(|&n| n >= 32.));
            if state.files {
                assert!(sizes[0] >= 56.);
            }
            for i in [1, 2] {
                if let Some(divider) = state.divider(i, height) {
                    for delta in [-10000., -100., 0., 100., 10000.] {
                        let after = divider.moved(delta).heights(height);
                        assert!((after.iter().sum::<f32>() - height).abs() < 0.001);
                        assert!(after.iter().all(|&h| h.is_finite() && h >= 32.));
                    }
                }
            }
        }
    }
}

#[test]
fn restoring_sidebar_preferences_checks_identity_and_keeps_folder_settings_separate() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("A");
    let b = dir.path().join("B");
    let store = super::Store::at(&dir.path().join("state"));
    put(&a, "A.md", "a");
    put(&b, "B.md", "b");
    let mut host = Host::new();
    host.update(|app, _, _| app.explorer.store = store.clone());
    host.choose(&a);
    let sections = super::Sections {
        files: false,
        bookmarks: true,
        recent: true,
        weights: [1., 1., 2.],
    };
    host.update(|app, _, _| {
        let p = &mut app.explorer;
        p.width = 373.;
        p.sections = sections;
        p.remember_session();
    });
    host.keys("cmd-alt-e");
    drop(host);

    let layout = store.layout();
    assert!(!layout.shown);
    assert_eq!(layout.width, 373.);
    assert_eq!(layout.folder, Some(a.canonicalize().unwrap()));
    let mut host = Host::new();
    host.update(|app, _, _| {
        app.explorer.configure(store.clone(), &layout);
        app.explorer.live = false;
    });
    host.choose(layout.folder.as_deref().unwrap());
    host.update(|app, _, _| {
        assert_eq!(app.explorer.sections, sections);
        assert_eq!(app.explorer.width, 373.);
    });
    host.keys("cmd-alt-e cmd-alt-e");
    host.update(|app, _, _| assert_eq!(app.explorer.sections, sections));
    host.choose(&b);
    host.update(|app, _, _| assert_eq!(app.explorer.sections, super::Sections::default()));
    host.choose(&a);
    host.update(|app, _, _| assert_eq!(app.explorer.sections, sections));
    drop(host);

    fs::rename(&a, dir.path().join("previous")).unwrap();
    symlink(&b, &a).unwrap();
    assert!(store.layout().folder.is_none());
    fs::remove_file(&a).unwrap();
    fs::create_dir(&a).unwrap();
    assert!(store.layout().folder.is_none());
    let folder = Folder::open(&a).unwrap();
    assert_eq!(store.session(&folder).sections, super::Sections::default());
}

#[test]
fn recent_files_restore_the_latest_hundred_successes_and_filter_unavailable_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Notes");
    let store = super::Store::at(&dir.path().join("state"));
    let mut host = Host::new();
    for i in 1..=104 {
        put(&root, &format!("note-{i}.md"), "body");
    }
    host.update(|app, _, _| app.explorer.store = store.clone());
    host.choose(&root);
    for i in 1..=104 {
        host.open(&format!("note-{i}.md"));
    }
    host.open("note-17.md");
    host.open("note-17.md");
    host.open("Missing.md");
    host.answer("OK");
    let folder = Folder::open(&root).unwrap();
    let paths = store.session(&folder).paths;
    assert_eq!(paths.len(), 100);
    assert_eq!(paths[0].as_ref(), Path::new("note-17.md"));
    assert_eq!(paths[1].as_ref(), Path::new("note-104.md"));
    assert_eq!(paths.last().unwrap().as_ref(), Path::new("note-5.md"));
    assert!(!root.join(".obim").exists());
    fs::remove_file(root.join("note-17.md")).unwrap();
    fs::remove_file(root.join("note-5.md")).unwrap();
    symlink(root.join("note-104.md"), root.join("note-5.md")).unwrap();
    host.keys("cmd-r");
    assert_eq!(store.session(&folder).paths.len(), 98);
    assert_eq!(host.current().unwrap(), Path::new("note-17.md"));
    assert_eq!(host.text(), "body");
}

#[test]
fn fallback_refresh_recovers_from_a_missing_root_and_stops_at_folder_switch() {
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("A");
    let b = dir.path().join("B");
    let detached = dir.path().join("Away");
    put(&a, "Open.md", "old");
    put(&b, "Other.md", "other");
    let mut host = Host::new();
    host.choose(&a);
    host.open("Open.md");
    host.keys("x");
    host.update(|app, w, cx| {
        let folder = app.explorer.folder.clone().unwrap();
        app.explorer.watch_task = Some(super::watch::listen(folder, None, w, cx));
    });
    host.draw();
    let tick = |host: &mut Host| {
        host.cx.dispatcher.advance_clock(Duration::from_secs(4));
        host.draw();
    };
    fs::rename(&a, &detached).unwrap();
    tick(&mut host);
    host.update(|app, _, _| {
        assert!(app.explorer.refresh_error.is_some());
        assert_eq!(app.explorer.recent.len(), 1);
        assert!(app.explorer.tree.position(Path::new("Open.md")).is_some());
    });
    put(&a, "Wrong.md", "other folder");
    tick(&mut host);
    host.update(|app, _, _| {
        assert!(app.explorer.refresh_error.is_some());
        assert!(app.explorer.tree.position(Path::new("Wrong.md")).is_none());
    });
    fs::rename(&a, dir.path().join("Wrong")).unwrap();
    fs::rename(&detached, &a).unwrap();
    put(&a, "Another.md", "new");
    tick(&mut host);
    host.update(|app, _, _| {
        assert!(app.explorer.refresh_error.is_none());
        assert!(
            app.explorer
                .tree
                .position(Path::new("Another.md"))
                .is_some()
        );
    });
    host.choose(&b);
    put(&a, "Stale.md", "");
    tick(&mut host);
    host.update(|app, _, _| {
        assert!(app.explorer.watch_task.is_none());
        assert!(app.explorer.tree.position(Path::new("Stale.md")).is_none());
    });
    assert_eq!(host.text(), "xold");
}

#[test]
fn bookmark_failure_recovers_without_publishing_a_false_pin_or_losing_existing_data() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Keep.md", "unchanged");
    put(root, "Other.md", "other");
    let metadata = put(
        root,
        ".obim/bookmarks.json",
        r#"{"items":[{"type":"file","path":"Keep.md"}]}"#,
    );
    let mut host = Host::new();
    host.choose(root);
    host.open("Other.md");
    host.keys("x");
    fs::write(&metadata, "{broken").unwrap();
    host.keys("cmd-r");
    host.update(|app, w, cx| {
        assert!(app.explorer.bookmark_error.is_some());
        app.toggle_bookmark(Arc::from(Path::new("Other.md")), w, cx);
    });
    host.draw();
    host.answer("OK");
    assert_eq!(fs::read_to_string(&metadata).unwrap(), "{broken");
    host.update(|app, _, _| {
        assert_eq!(app.explorer.bookmarks.len(), 1);
        assert_eq!(app.explorer.bookmarks[0].as_ref(), Path::new("Keep.md"));
        assert!(!app.explorer.bookmark_busy);
    });
    fs::write(&metadata, r#"{"items":[]}"#).unwrap();
    host.update(|app, w, cx| {
        app.rescan(false, w, cx);
        app.toggle_bookmark(Arc::from(Path::new("Other.md")), w, cx);
    });
    host.draw();
    host.update(|app, _, _| {
        assert!(app.explorer.bookmark_error.is_none());
        assert_eq!(app.explorer.bookmarks.len(), 1);
        assert_eq!(app.explorer.bookmarks[0].as_ref(), Path::new("Other.md"));
    });
    assert_eq!(host.text(), "xother");
}

#[test]
fn input_composition_and_context_menu_keys_cannot_execute_an_unconfirmed_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Folder/A.md", "body");
    let mut host = Host::new();
    host.choose(root);
    host.keys("home shift-f10");
    host.update(|app, _, _| assert!(app.explorer.menu.is_some()));
    host.keys("enter");
    assert_eq!(host.name().as_deref(), Some("Untitled 1"));
    host.update(|app, _, cx| {
        let field = app.explorer.name_field().unwrap();
        field.update(cx, |e, cx| {
            e.input.mark(None, "東京", Some(2..2)).unwrap();
            cx.notify();
        });
    });
    host.draw();
    host.keys("enter");
    assert!(!root.join("Folder/東京.md").exists());
    assert_eq!(host.name().as_deref(), Some("東京"));
    host.keys("escape");
    assert_eq!(host.name().as_deref(), Some("Untitled 1"));
    host.keys("escape");
    assert!(host.name().is_none());
    assert!(root.join("Folder/Untitled 1.md").is_file());
    host.keys("ctrl-cmd-e home shift-f10");
    host.keys("down enter");
    assert_eq!(host.name().as_deref(), Some("New folder 1"));
    host.keys("cmd-a backspace enter");
    host.update(|app, _, _| assert!(app.explorer.creation.as_ref().unwrap().error.is_some()));
    host.keys("f o l d e r");
    host.keys("enter");
    assert!(root.join("Folder/folder").is_dir());
}

#[test]
fn a_failed_save_or_replaced_create_parent_does_not_discard_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Topic/A.md", "body");
    let path = put(root, "Original.md", "old");
    let mut host = Host::new();
    host.choose(root);
    host.open("Original.md");
    host.keys("x");
    host.keys("ctrl-cmd-e home cmd-n");
    fs::write(&path, "other changes").unwrap();
    host.answer("Save");
    host.answer("OK");
    assert_eq!(host.text(), "xold");
    assert!(!root.join("Topic/Untitled 1.md").exists());
    assert!(host.name().is_none());
    host.keys("ctrl-cmd-e home cmd-n");
    fs::rename(root.join("Topic"), root.join("Previous")).unwrap();
    fs::create_dir(root.join("Topic")).unwrap();
    host.answer("Discard");
    host.answer("OK");
    assert_eq!(host.text(), "xold");
    assert_eq!(fs::read_to_string(&path).unwrap(), "other changes");
    assert!(!root.join("Topic/Untitled 1.md").exists());
    assert!(!root.join("Previous/Untitled 1.md").exists());
    assert_eq!(host.current().unwrap(), Path::new("Original.md"));
    host.keys("ctrl-cmd-e home down cmd-n");
    host.answer("Discard");
    assert_eq!(host.current().unwrap(), Path::new("Topic/Untitled 1.md"));
    assert_eq!(host.text(), "");
}

#[test]
fn mixed_file_menu_counts_changes_and_keeps_unrelated_bookmarks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Archive/Old.md", "");
    for name in ["A.md", "B.md", "C.md", "D.md"] {
        put(root, name, "");
    }
    put(
        root,
        ".obim/bookmarks.json",
        r#"{"items":[{"type":"file","path":"B.md"},{"type":"file","path":"D.md"}]}"#,
    );
    let mut host = Host::new();
    host.choose(root);
    host.keys("home shift-down shift-down shift-down shift-f10");
    host.update(|app, _, _| {
        let menu = app.explorer.menu.as_ref().unwrap();
        assert!(menu.item_bounds("Add bookmarks (2)").is_some());
        assert!(menu.item_bounds("Remove bookmark").is_some());
        assert!(menu.item_bounds("Move 4 items to folder…").is_some());
        assert!(menu.item_bounds("Move 4 items to Trash…").is_some());
        for hidden in ["Open", "Rename", "Show in Finder", "Duplicate"] {
            assert!(menu.item_bounds(hidden).is_none());
        }
    });
    host.keys("end up enter");
    host.update(|app, _, _| {
        assert_eq!(app.explorer.bookmarks.len(), 1);
        assert_eq!(app.explorer.bookmarks[0].as_ref(), Path::new("D.md"));
        assert_eq!(app.explorer.tree.selected.len(), 4);
    });
}

#[test]
fn batch_bookmarks_follow_tree_order_exclude_folders_and_commit_as_one_change() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Archive/Old.md", "");
    put(root, "First.md", "");
    put(root, "Other.md", "");
    put(root, "Third.md", "");
    let source = put(
        root,
        ".obim/bookmarks.json",
        r#"{"items":[{"type":"file","path":"Third.md"}]}"#,
    );
    let mut host = Host::new();
    host.choose(root);
    host.keys("home shift-down shift-down shift-f10");
    host.update(|app, _, _| {
        let menu = app.explorer.menu.as_ref().unwrap();
        assert!(menu.item_bounds("Add bookmarks (2)").is_some());
        assert!(menu.item_bounds("Remove bookmarks (2)").is_none());
    });
    host.keys("end up enter");
    let folder = Folder::open(root).unwrap();
    let paths = || {
        folder
            .bookmarks()
            .unwrap()
            .iter()
            .map(|p| p.to_path_buf())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        paths(),
        [
            Path::new("Third.md"),
            Path::new("First.md"),
            Path::new("Other.md")
        ]
    );
    let metadata = fs::metadata(&source).unwrap();
    // A repeated request is still a no-op, even though the menu no longer
    // offers Add for an entirely bookmarked group.
    host.update(|app, w, cx| {
        app.change_bookmarks(
            vec![Path::new("First.md").into(), Path::new("Other.md").into()],
            true,
            w,
            cx,
        );
    });
    host.draw();
    use std::os::unix::fs::MetadataExt;
    assert_eq!(fs::metadata(&source).unwrap().ino(), metadata.ino());
    host.keys("shift-f10");
    host.update(|app, _, _| {
        let menu = app.explorer.menu.as_ref().unwrap();
        assert!(menu.item_bounds("Remove bookmarks (2)").is_some());
        assert!(menu.item_bounds("Add bookmarks (2)").is_none());
    });
    host.keys("end up enter");
    assert_eq!(paths(), [Path::new("Third.md")]);
    host.update(|app, _, _| {
        assert_eq!(app.explorer.tree.selected.len(), 3);
        assert!(app.explorer.current.is_none());
        assert!(app.explorer.recent.is_empty());
    });
    let pre = fs::read(&source).unwrap();
    let request = [
        Arc::from(Path::new("First.md")),
        Arc::from(Path::new("Gone.md")),
    ];
    assert!(folder.set_bookmarks(&request, true).is_err());
    assert_eq!(fs::read(&source).unwrap(), pre);
}

#[test]
fn rename_in_place_conflicts_escape_and_trash_cancel_keep_draft() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "A.markdown", "saved");
    put(root, "b.markdown", "other");
    let mut host = Host::new();
    host.choose(root);
    host.open("A.markdown");
    host.keys("cmd-a k e e p");
    host.keys("ctrl-cmd-e f2");
    assert_eq!(host.name().as_deref(), Some("A"));
    host.keys("b enter");
    assert_eq!(host.name().as_deref(), Some("b"));
    host.update(|app, _, _| assert!(app.explorer.creation.as_ref().unwrap().error.is_some()));
    host.keys("escape");
    assert_eq!(host.name(), None);
    assert_eq!(
        fs::read_to_string(root.join("b.markdown")).unwrap(),
        "other"
    );
    host.keys("f2");
    host.keys("n e w enter");
    assert_eq!(host.name(), None);
    assert_eq!(host.current().unwrap(), Path::new("new.markdown"));
    assert_eq!(host.text(), "keep");
    assert_eq!(
        fs::read_to_string(root.join("new.markdown")).unwrap(),
        "saved"
    );
    host.keys("cmd-backspace");
    host.answer("Cancel");
    assert!(root.join("new.markdown").is_file());
    assert_eq!(host.text(), "keep");
    host.keys("escape cmd-s");
    assert_eq!(
        fs::read_to_string(root.join("new.markdown")).unwrap(),
        "keep"
    );
    assert!(!root.join("A.markdown").exists());
    host.update(|app, _, cx| {
        assert!(!app.changed(cx));
        assert_eq!(app.explorer.recent.len(), 1);
        assert_eq!(app.explorer.recent[0].as_ref(), Path::new("new.markdown"));
    });
}

#[test]
fn renaming_a_linked_file_keeps_undo_primary_selection_and_live_edits() {
    use obim_native_editor::{Selection, SelectionSet};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "A.md", "A");
    put(root, "B.md", "[[A]] and [[A]]");
    let mut host = Host::new();
    host.choose(root);
    host.open("B.md");
    host.keys("x");
    let before = host.text();
    assert_eq!(before, "x[[A]] and [[A]]");
    let selections = SelectionSet::new(
        vec![
            Selection::caret(0),
            Selection::range(10, 7),
            Selection::caret(before.len()),
        ],
        1,
    )
    .unwrap();
    host.update(|app, _, cx| {
        app.editor.update(cx, |e, _| {
            let s = &mut e.input.session;
            s.select_many(s.snapshot().revision, selections.clone())
                .unwrap();
        });
    });
    host.keys("ctrl-cmd-e home f2");
    host.keys("l o n g enter");
    assert_eq!(host.text(), "x[[long]] and [[long]]");
    assert_eq!(
        fs::read_to_string(root.join("B.md")).unwrap(),
        "[[long]] and [[long]]"
    );
    host.update(|app, _, cx| {
        let e = app.editor.read(cx);
        assert_eq!(
            e.input.session.selections().primary(),
            Selection::range(13, 10)
        );
        assert_eq!(
            e.input.session.selections().ranges()[2],
            Selection::caret(22)
        );
        assert!(app.changed(cx));
    });
    host.keys("escape cmd-z");
    assert_eq!(host.text(), before);
    host.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).input.session.selections(), &selections)
    });
    host.keys("cmd-shift-z cmd-s");
    assert_eq!(
        fs::read_to_string(root.join("B.md")).unwrap(),
        "x[[long]] and [[long]]"
    );
}

#[test]
fn renaming_expanded_folder_keeps_current_descendant_bookmarks_and_pending_save() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Folder/Sub/Note.md", "old");
    put(
        root,
        ".obim/bookmarks.json",
        r#"{"items":[{"type":"file","path":"Folder/Sub/Note.md"}]}"#,
    );
    let mut host = Host::new();
    host.choose(root);
    host.open("Folder/Sub/Note.md");
    host.keys("cmd-a n e w");
    host.keys("ctrl-cmd-e home f2");
    assert_eq!(host.name().as_deref(), Some("Folder"));
    host.keys("g r o u p enter");
    let next = Path::new("group/Sub/Note.md");
    assert_eq!(host.current().unwrap(), next);
    assert_eq!(host.text(), "new");
    host.update(|app, _, cx| {
        let panel = &app.explorer;
        assert!(panel.tree.position(next).is_some());
        assert_eq!(panel.bookmarks[0].as_ref(), next);
        assert_eq!(panel.recent[0].as_ref(), next);
        assert_eq!(panel.tree.focus.as_deref(), Some(Path::new("group")));
        assert!(app.changed(cx));
    });
    host.keys("escape cmd-s");
    assert_eq!(fs::read_to_string(root.join(next)).unwrap(), "new");
    assert!(!root.join("Folder").exists());
}

impl Host {
    fn matches(&mut self) -> Vec<String> {
        self.update(|app, _, _| {
            app.explorer
                .picker
                .as_ref()
                .unwrap()
                .results
                .iter()
                .map(|h| h.item.path.display().to_string())
                .collect()
        })
    }

    fn search_delay(&mut self) {
        self.cx
            .dispatcher
            .advance_clock(std::time::Duration::from_millis(95));
        self.draw();
    }

    fn search_status(&mut self) -> String {
        let (number, label) =
            self.update(|app, _, _| app.explorer.picker.as_ref().unwrap().status());
        number.map_or_else(|| label.to_string(), |n| format!("{n} {label}"))
    }

    // Measure the rendered input, independent of the dialog's layout formula.
    fn query_top(&mut self) -> gpui::Pixels {
        use gpui::EntityInputHandler;
        self.update(|app, w, cx| {
            let input = app.explorer.picker.as_ref().map_or_else(
                || app.command_query_for_test(),
                |picker| picker.field.clone(),
            );
            input.update(cx, |field, cx| {
                field
                    .bounds_for_range(0..0, Default::default(), w, cx)
                    .expect("visible palette input")
                    .origin
                    .y
            })
        })
    }

    fn result_bounds(&mut self) -> gpui::Bounds<gpui::Pixels> {
        self.update(|app, _, _| {
            let picker = app.explorer.picker.as_ref().unwrap();
            picker.scroll.viewport_bounds()
        })
    }
}

#[test]
fn search_index_starts_on_folder_load_reuses_after_edits_and_isolates_folder_changes() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("A");
    let b = dir.path().join("B");
    put(&a, "Book.md", "stars");
    put(&a, "Field/Night.md", "moon");
    put(&b, "Book.md", "different note");
    let mut host = Host::new();
    host.choose(&a);
    host.update(|app, _, _| {
        let panel = &app.explorer;
        assert!(panel.picker.is_none());
        assert!(panel.tree.expanded.is_empty());
        let index = panel.library.sample.get().unwrap();
        assert_eq!((index.scheduled, index.ready), (2, 2));
    });
    host.open("Book.md");
    host.keys("cmd-a m o o n cmd-s");
    host.open("Field/Night.md");
    host.keys("cmd-p m o o n");
    host.cx
        .dispatcher
        .advance_clock(std::time::Duration::from_millis(40));
    host.draw();
    assert!(host.matches().is_empty());
    assert_eq!(host.search_status(), "Searching contents");
    host.cx
        .dispatcher
        .advance_clock(std::time::Duration::from_millis(55));
    host.draw();
    assert_eq!(host.matches(), ["Book.md", "Field/Night.md"]);
    put(&a, "More.md", "moon");
    host.update(|app, w, cx| {
        // A second refresh can race the first metadata walk and a pending
        // query. Neither needs to reindex the two unchanged notes.
        app.refresh_picker(w, cx);
        app.refresh_picker(w, cx);
    });
    host.draw();
    assert_eq!(host.matches(), ["Book.md", "More.md", "Field/Night.md"]);
    host.update(|app, w, cx| {
        let index = app.explorer.library.sample.get().unwrap();
        assert_eq!((index.scheduled, index.ready), (1, 3));
        app.refresh_picker(w, cx);
        app.choose_folder(b.clone(), w, cx);
    });
    host.draw();
    host.update(|app, _, _| {
        assert!(app.explorer.picker.is_none());
        assert_eq!(app.explorer.library.sample.get().unwrap().ready, 1);
    });
    host.keys("cmd-p m o o n");
    host.search_delay();
    assert!(host.matches().is_empty());
    host.keys("cmd-a d i f f e r e n t");
    host.search_delay();
    assert_eq!(host.matches(), ["Book.md"]);
}

#[test]
fn quick_open_reports_slow_content_search_and_discards_superseded_return() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Star.md", "sky");
    put(dir.path(), "Moon.md", "night");
    let mut host = Host::new();
    host.choose(dir.path());
    let publishing = host.update(|app, _, _| app.explorer.library.hold_catalog());
    host.keys("cmd-p s k y");
    host.search_delay();
    assert_eq!(host.search_status(), "Searching contents");
    host.cx
        .dispatcher
        .advance_clock(std::time::Duration::from_millis(150));
    host.draw();
    assert_eq!(host.search_status(), "Searching contents");
    host.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert_eq!(picker.empty_copy().0, "Searching your notes…");
    });

    host.keys("enter");
    host.keys("cmd-a m o o n");
    host.search_delay();
    drop(publishing);
    host.draw();
    assert_eq!(host.matches(), ["Moon.md"]);
    assert_eq!(host.search_status(), "1 result");
    assert!(host.current().is_none());
}

#[test]
fn quick_open_publishes_current_names_during_rapid_edits_and_cancels_stale_contents() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Star.md", "a star chart");
    put(dir.path(), "Atlas.md", "look at the starlight");
    put(dir.path(), "Night.md", "a distant star");
    put(dir.path(), "Starlit.md", "night");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("Night.md");
    host.keys("cmd-p s t a r");
    host.search_delay();
    assert_eq!(
        host.matches(),
        ["Star.md", "Starlit.md", "Night.md", "Atlas.md"]
    );
    let old = host.update(|app, _, _| {
        app.explorer.picker.as_ref().unwrap().results[0]
            .item
            .clone()
    });
    host.keys("end l");
    // The starlight passage still matches. Do not drop it and then restore it.
    assert_eq!(
        host.matches(),
        ["Star.md", "Starlit.md", "Night.md", "Atlas.md"]
    );
    assert_eq!(host.search_status(), "4 results");
    // No earlier excerpt contains “starlit”. Its name is ready immediately.
    host.keys("i t");
    assert_eq!(host.matches(), ["Starlit.md"]);
    host.keys("backspace backspace backspace");
    for key in ["l", "i", "backspace", "i"] {
        host.keys(key);
        assert_eq!(
            host.matches(),
            ["Starlit.md"],
            "immediate filename for {key}"
        );
        host.cx
            .dispatcher
            .advance_clock(std::time::Duration::from_millis(20));
        host.draw();
        assert_eq!(host.search_status(), "Searching contents");
        host.update(|app, _, _| {
            let picker = app.explorer.picker.as_ref().unwrap();
            assert_eq!(picker.cursor, 0);
            assert!(!picker.current_row(0, &old));
            assert!(picker.current_row(0, &picker.results[0].item));
            assert!(picker.results[0].matched.excerpt().is_none());
        });
    }
    host.keys("g h t");
    assert_eq!(host.matches(), ["Starlit.md"]);
    host.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(!picker.current_row(0, &picker.results[0].item));
        assert_eq!(picker.highlight.as_ref().unwrap().as_str(), "starli");
    });
    host.search_delay();
    assert_eq!(host.matches(), ["Atlas.md"]);
    assert_eq!(host.search_status(), "1 result");
    host.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert_eq!(picker.highlight.as_ref().unwrap().as_str(), "starlight");
    });
    host.keys("x");
    assert_eq!(host.matches(), ["Atlas.md"]);
    host.search_delay();
    assert!(host.matches().is_empty());
    assert_eq!(host.search_status(), "0 results");
    host.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert_eq!(picker.empty_copy().0, "No matches for “starlightx”");
    });
    host.keys("backspace");
    assert_eq!(host.search_status(), "0 results");
    host.search_delay();
    assert_eq!(host.matches(), ["Atlas.md"]);
}

#[test]
fn quick_open_pdf_filter_covers_recent_grouped_files_and_current_query() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Books/Optics.PDF.notes/Read.md", "notes");
    put(root, "Optics.md", "optics");
    put(root, "Field notes.md", "optics");
    let bytes = crate::standalone::pdf::fixture::document("Optics", 2, false);
    fs::write(root.join("Books/Optics.PDF"), bytes).unwrap();
    let mut host = Host::new();
    host.choose(root);
    host.open("Optics.md");

    host.keys("cmd-p shift-tab");
    assert!(host.matches().is_empty(), "PDFs exclude recent Markdown");
    host.keys("tab");
    assert_eq!(host.matches(), ["Optics.md"]);
    host.keys("o p t i c s");
    host.search_delay();
    assert!(host.matches().iter().any(|path| path == "Field notes.md"));

    host.keys("shift-tab");
    assert_eq!(host.matches(), ["Books/Optics.PDF"]);
    host.keys("enter");
    host.update(|app, _, _| {
        assert!(app.file.pdf.is_some());
        assert_eq!(
            app.explorer.tree.focus.as_deref(),
            Some(Path::new("Books/Optics.PDF.notes"))
        );
    });

    host.keys("cmd-p shift-tab");
    assert_eq!(host.matches(), ["Books/Optics.PDF"]);
    host.keys("f i e l d");
    host.search_delay();
    assert!(host.matches().is_empty());
    host.keys("cmd-a o p t i c s tab shift-tab enter");
    assert_eq!(host.current().unwrap(), Path::new("Books/Optics.PDF"));
}

#[test]
fn quick_open_restores_completed_task_visibility_per_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let store = super::Store::at(&dir.path().join("store"));
    let a = dir.path().join("A");
    let b = dir.path().join("B");
    for root in [&a, &b] {
        put(root, "Task.md", "---\ntype: task\ntask-status: done\n---\n");
    }
    let launch = || {
        let mut host = Host::new();
        host.update(|app, _, _| app.explorer.store = store.clone());
        host
    };
    let search = |host: &mut Host| {
        host.keys("cmd-p t a s k");
        host.search_delay();
    };
    let switch = |host: &mut Host, folder: Option<&Path>| {
        host.keys("cmd-alt-o");
        host.cx
            .simulate_path_prompt_response(|_| folder.map(|path| vec![path.to_owned()]));
        host.draw();
    };
    let mut host = launch();
    host.choose(&a);
    search(&mut host);
    assert_eq!(host.matches(), ["Task.md"]);
    host.keys("ctrl-shift-h");
    assert!(host.matches().is_empty());
    host.update(|app, w, cx| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(picker.field.read(cx).has_focus(w));
        assert_eq!(picker.field.read(cx).input.text(), "task");
    });
    host.keys("escape");
    switch(&mut host, Some(&b));
    host.update(|app, _, _| {
        assert_eq!(
            app.explorer.root(),
            Some(b.canonicalize().unwrap().as_path())
        );
        assert!(app.explorer.picker.is_none());
    });
    search(&mut host);
    assert_eq!(host.matches(), ["Task.md"]);
    host.keys("escape");
    switch(&mut host, Some(&a));
    search(&mut host);
    assert!(host.matches().is_empty());
    drop(host);

    let mut restored = launch();
    restored.choose(&a);
    search(&mut restored);
    assert!(restored.matches().is_empty());
    restored.keys("ctrl-shift-h");
    assert_eq!(restored.matches(), ["Task.md"]);
    assert!(!store.session(&Folder::open(&a).unwrap()).hide_done);
}

#[test]
fn quick_open_fast_keys_act_only_on_the_latest_complete_query() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Star.md", "old result");
    put(dir.path(), "Atlas.md", "the planet");
    put(dir.path(), "Planet.md", "a planet");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("Star.md");
    host.keys("cmd-p");
    host.keys("p l a n e t");
    assert_eq!(host.matches(), ["Planet.md"]);
    host.keys("enter");
    assert_eq!(host.current().unwrap(), Path::new("Planet.md"));
    // A Down and Return delivered before any page arrives belong to the
    // complete ranking instead of a previous query or the intermediate page.
    host.keys("cmd-p p l a n e t down enter");
    assert_eq!(host.current().unwrap(), Path::new("Atlas.md"));
    host.search_delay();
    assert_eq!(host.text(), "the planet");

    host.keys("cmd-p");
    host.keys("s t a r enter");
    assert_eq!(host.current().unwrap(), Path::new("Star.md"));
    host.keys("cmd-p");
    host.keys("z z z enter");
    assert_eq!(host.search_status(), "0 results");
    host.keys("cmd-a p l a n e t escape cmd-p");
    host.search_delay();
    assert_eq!(host.search_status(), "Recently opened");
    assert_eq!(host.matches(), ["Star.md", "Atlas.md", "Planet.md"]);
    host.keys("a t");
    assert_eq!(host.search_status(), "2 results");
    host.search_delay();
    assert_eq!(host.matches(), ["Atlas.md", "Planet.md"]);
}

#[test]
fn quick_open_extensions_respect_ranking_filters_and_refresh() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "a red torch");
    put(dir.path(), "B.md", "unrelated");
    put(dir.path(), "Red.md", "red torch");
    put(
        dir.path(),
        "Task.md",
        "---\ntype: task\ntask-status: done\n---\nred torch",
    );
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-p r e d");
    host.update(|app, w, cx| app.filter_search(None, w, cx));
    host.draw();
    assert_eq!(host.matches(), ["Red.md", "A.md"]);
    host.keys("space t o r");
    host.search_delay();
    assert_eq!(
        host.matches(),
        ["Red.md", "A.md"],
        "the shorter indexed document ranks first for one phrase"
    );
    host.update(|app, w, cx| app.filter_search(None, w, cx));
    host.draw();
    assert_eq!(host.matches(), ["Red.md", "A.md", "Task.md"]);
    host.keys("down");
    put(dir.path(), "B.md", "red torch");
    host.update(|app, w, cx| app.refresh_picker(w, cx));
    host.draw();
    assert_eq!(host.matches(), ["B.md", "Red.md", "A.md", "Task.md"]);
    host.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert_eq!(picker.results[picker.cursor].label(), "A");
    });
    host.keys("c h");
    host.search_delay();
    assert_eq!(host.matches(), ["B.md", "Red.md", "A.md", "Task.md"]);
    host.keys("cmd-a backspace");
    host.keys("r e d");
    assert_eq!(
        host.search_status(),
        "Searching contents",
        "no flash of Recent"
    );
    assert_eq!(host.matches(), ["Red.md"]);
    host.search_delay();
    assert_eq!(host.matches(), ["Red.md", "B.md", "A.md", "Task.md"]);
}

#[test]
fn quick_open_does_not_narrow_a_capped_page_or_accept_a_premature_fuzzy_hit() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..35 {
        put(dir.path(), &format!("Note {i:02}.md"), "aurora");
    }
    put(dir.path(), "Z.md", "the aurora borealis");
    put(dir.path(), "A U R O R A B O R E A L I S.md", "unrelated");
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-p a u r o r a");
    host.search_delay();
    assert_eq!(host.matches().len(), 30);
    assert!(!host.matches().iter().any(|name| name == "Z.md"));
    host.keys("space b o r e");
    host.search_delay();
    assert_eq!(host.matches(), ["Z.md", "A U R O R A B O R E A L I S.md"]);
    host.keys("a l i s enter");
    assert_eq!(host.current().unwrap(), Path::new("Z.md"));
}

#[test]
fn pending_return_cannot_cross_a_filter_change_or_queue_a_move() {
    use super::search::Filter;
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Star.md", "a note");
    put(dir.path(), "Star.png", "an image");
    put(dir.path(), "Archive/A.md", "archive");
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-p s t a r");
    host.search_delay();
    let enter = gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    // Send all events before giving the background jobs a chance to finish.
    host.update(|app, w, cx| {
        app.filter_search(Some(Filter::Notes), w, cx);
        app.picker_key(&enter, w, cx);
        app.filter_search(Some(Filter::Images), w, cx);
    });
    host.draw();
    assert_eq!(host.matches(), ["Star.png"]);
    assert!(host.current().is_none());
    host.keys("escape");
    host.open("Star.md");
    host.keys("ctrl-cmd-e");
    host.update(|app, w, cx| {
        let item = app.explorer.tree.focused().unwrap().clone();
        assert_eq!(item.label(), "Star");
        app.pick_item(vec![item], w, cx);
        app.picker_key(&enter, w, cx);
    });
    host.draw();
    assert_eq!(host.matches(), ["Archive"]);
    assert!(dir.path().join("Star.md").is_file());
    assert!(!dir.path().join("Archive/Star.md").exists());
}

#[test]
fn quick_open_and_commands_share_the_input_anchor_across_results_and_window_sizes() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Planet.md", "Venus");
    for i in 0..12 {
        put(dir.path(), &format!("Night {i}.md"), "a bright planet");
    }
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("Planet.md");
    for (width, height) in [(1180., 790.), (760., 672.), (430., 590.), (330., 220.)] {
        let check_layout = |host: &mut Host| {
            let card = host.update(|app, _, _| app.explorer.picker.as_ref().unwrap().bounds.get());
            assert!(card.top() >= px(3.) && card.bottom() < px(height));
            let expected = if width <= 760. { width - 16. } else { 672. };
            assert!((f32::from(card.size.width) - expected).abs() <= 2.);
            if height > 300. {
                // The measurement fills the inside of the one-pixel border.
                assert_eq!(
                    card.top(),
                    px((0.12 * height).clamp(48., 112.).round() + 1.),
                    "{width}×{height} {card:?}"
                );
                assert!(f32::from(card.bottom()) <= height - 15.);
            } else {
                assert!(card.top() <= px(6.));
            }
        };
        host.cx
            .simulate_window_resize(host.window.into(), size(px(width), px(height)));
        host.draw();
        host.keys("ctrl-shift-p");
        let commands = host.query_top();
        host.keys("z z z z");
        assert_eq!(host.query_top(), commands);
        host.keys("escape ctrl-p");
        assert_eq!(
            host.query_top(),
            commands,
            "Control aliases at {width}×{height}"
        );
        host.keys("escape cmd-shift-p");
        assert_eq!(host.query_top(), commands);
        host.keys("escape cmd-p");
        assert_eq!(
            host.query_top(),
            commands,
            "Command equivalents at {width}×{height}"
        );
        assert_eq!(host.matches(), ["Planet.md"]);
        assert_eq!(host.search_status(), "Recently opened");
        let top = host.query_top();
        check_layout(&mut host);
        host.keys("p l a n e t");
        assert_eq!(host.matches(), ["Planet.md"]);
        assert_eq!(host.search_status(), "Searching contents");
        assert_eq!(
            host.query_top(),
            top,
            "one filename replacing the recent file"
        );
        host.search_delay();
        assert_eq!(host.matches().len(), 13);
        let full_top = host.query_top();
        check_layout(&mut host);
        assert_eq!(full_top, top, "results arrived");
        let full = host.result_bounds();
        assert!(full.size.height >= px(56.) && full.bottom() < px(height));
        host.keys("backspace");
        assert_eq!(host.matches().len(), 13);
        assert_eq!(host.search_status(), "13 results");
        assert_eq!(
            host.result_bounds(),
            full,
            "keep the mixed page while refining"
        );
        check_layout(&mut host);
        host.search_delay();
        assert_eq!(host.matches().len(), 13);
        assert_eq!(host.result_bounds(), full, "after the second search");
        host.keys("end");
        assert_eq!(host.query_top(), full_top, "scroll to end");
        host.keys("cmd-a v e n u s");
        assert_eq!(host.matches().len(), 13);
        assert_eq!(
            host.result_bounds(),
            full,
            "hold the list until text is ready"
        );
        host.update(|app, _, _| {
            let picker = app.explorer.picker.as_ref().unwrap();
            assert!(picker.searching());
            assert!(!picker.current_row(0, &picker.results[0].item));
        });
        check_layout(&mut host);
        host.search_delay();
        assert_eq!(host.matches(), ["Planet.md"]);
        let single = host.result_bounds();
        check_layout(&mut host);
        assert_eq!(single.origin.y, full.origin.y);
        assert_eq!(host.query_top(), top, "one content result");
        assert_eq!(
            single.size.height,
            px(80.),
            "one row has room for title, path and excerpt"
        );
        host.keys("tab tab");
        assert!(host.matches().is_empty());
        check_layout(&mut host);
        let empty_top = host.query_top();
        assert_eq!(empty_top, top, "no matching results");
        host.keys("tab tab cmd-a z z z");
        host.search_delay();
        assert!(host.matches().is_empty());
        assert_eq!(host.query_top(), empty_top, "no matches");
        host.keys("cmd-a backspace");
        assert_eq!(host.search_status(), "Recently opened");
        host.search_delay();
        assert_eq!(host.matches(), ["Planet.md"]);
        assert_eq!(host.query_top(), top, "back to recent");
        host.keys("escape");
    }
}

#[test]
fn search_recent_fuzzy_nested_paths_filters_and_editor_focus() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "First.md", "first");
    put(root, "Project/Day book.md", "second");
    put(root, "Project/Day image.png", "fake");
    put(root, ".hidden/Day.md", "hidden");
    let mut host = Host::new();
    host.choose(root);
    host.open("First.md");
    host.keys("cmd-p");
    assert_eq!(host.matches(), ["First.md"]);
    host.keys("p r j space d y");
    host.search_delay();
    assert_eq!(host.matches().len(), 2);
    host.keys("tab");
    assert_eq!(host.matches(), ["Project/Day book.md"]);
    host.keys("tab");
    assert_eq!(host.matches(), ["Project/Day image.png"]);
    host.keys("shift-tab enter");
    assert_eq!(host.current().unwrap(), Path::new("Project/Day book.md"));
    assert_eq!(host.text(), "second");
    host.keys("cmd-p");
    assert_eq!(host.matches(), ["Project/Day book.md", "First.md"]);
    host.keys("end");
    host.update(|app, _, _| assert_eq!(app.explorer.picker.as_ref().unwrap().cursor, 1));
    host.keys("escape");
    host.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    host.keys("cmd-p");
    host.keys("d a y tab tab");
    host.keys("enter");
    assert_eq!(host.current().unwrap(), Path::new("Project/Day image.png"));
    host.update(|app, w, cx| {
        assert!(app.file.preview.is_some());
        assert!(app.editor.read(cx).input.session.is_read_only());
        assert!(app.editor.read(cx).has_focus(w));
    });
    host.keys("cmd-alt-left");
    assert_eq!(host.text(), "second");
}

#[test]
fn search_merges_contents_ignores_stale_queries_and_prefers_unsaved_text() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "A.md", "sunlight only on disk");
    put(root, "Folder/B.md", "a bright star cluster");
    put(root, "Star.md", "a bright Star in the sky");
    put(root, "Other.md", "a rare planet");
    let mut host = Host::new();
    host.choose(root);
    host.open("A.md");
    host.keys("cmd-a p l a n e t");
    host.keys("cmd-p");
    assert_eq!(host.matches(), ["A.md"]);
    assert_eq!(host.search_status(), "Recently opened");
    host.keys("s t a r");
    // A warm filename hit replaces Recent before the delayed body scan.
    assert_eq!(host.matches(), ["Star.md"]);
    assert_eq!(host.search_status(), "Searching contents");
    host.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        let first = &picker.results[0];
        assert_eq!(first.matched, super::search::Match::Direct);
        assert!(picker.current_row(0, &first.item));
    });
    host.search_delay();
    assert_eq!(host.matches(), ["Star.md", "Folder/B.md"]);
    host.update(|app, _, _| {
        let hits = &app.explorer.picker.as_ref().unwrap().results;
        assert!(matches!(&hits[0].matched, super::search::Match::Both(text) if text == "a bright Star in the sky"));
        assert!(matches!(&hits[1].matched, super::search::Match::Content(text) if text == "a bright star cluster"));
    });
    host.keys("cmd-a s u n");
    host.keys("cmd-a p l a n e t");
    host.search_delay();
    assert_eq!(host.matches(), ["A.md", "Other.md"]);
    host.keys("cmd-a s u n");
    host.search_delay();
    assert!(host.matches().is_empty());
    host.keys("cmd-a s t a r");
    host.keys("enter");
    host.answer("Cancel");
    host.search_delay();
    assert_eq!(host.text(), "planet");
    assert_eq!(host.current().unwrap(), Path::new("A.md"));
    host.update(|app, _, cx| {
        assert!(app.explorer.picker.is_none());
        assert!(app.changed(cx));
    });
}

#[test]
fn search_completed_task_filter_and_visible_icons_use_current_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(
        root,
        "Task A.md",
        "---\ntype: task\ntask-status: done\n---\n",
    );
    put(
        root,
        "Task B.md",
        "---\ntype: task\ntask-status: cancelled\n---\n",
    );
    let mut host = Host::new();
    host.choose(root);
    host.update(|app, _, cx| assert!(app.is_task(Path::new("Task A.md"), cx)));
    host.open("Task A.md");
    host.keys("cmd-p");
    host.keys("t a s k");
    host.search_delay();
    assert_eq!(host.matches().len(), 2);
    host.update(|app, w, cx| app.filter_search(None, w, cx));
    host.draw();
    host.search_delay();
    assert_eq!(host.matches(), ["Task B.md"]);
    host.keys("escape cmd-p t a s k");
    host.search_delay();
    assert_eq!(host.matches(), ["Task B.md"]);
    host.keys("escape cmd-a h i");
    host.update(|app, _, cx| assert!(app.is_task(Path::new("Task A.md"), cx)));
    assert_eq!(host.text(), "---\ntype: task\ntask-status: done\n---\nhi");
    // Selecting all in preview protects the task metadata. Explicit source mode can remove it.
    host.keys("ctrl-cmd-/ cmd-a h i");
    host.update(|app, _, cx| assert!(!app.is_task(Path::new("Task A.md"), cx)));
    host.keys("cmd-p");
    host.keys("t a s k");
    host.search_delay();
    assert_eq!(host.matches(), ["Task A.md", "Task B.md"]);
}

#[test]
fn move_picker_filters_subtrees_preserves_groups_and_follows_the_open_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Folder/Inner/A.md", "a");
    put(root, "Archive/keep.md", "x");
    put(root, "Note.md", "one");
    put(root, "Second.md", "two");
    let mut host = Host::new();
    host.choose(root);
    host.open("Note.md");
    host.keys("ctrl-cmd-e home down");
    host.update(|app, w, cx| {
        let item = app.explorer.tree.focused().unwrap().clone();
        assert_eq!(item.label(), "Folder");
        app.pick_item(vec![item], w, cx);
    });
    host.draw();
    assert_eq!(host.matches(), ["Archive"]);
    host.keys("escape");
    host.keys("down shift-down");
    host.keys("shift-f10 down enter");
    assert_eq!(host.matches(), ["Archive", "Folder", "Folder/Inner"]);
    host.keys("a r c");
    host.keys("enter");
    assert_eq!(host.text(), "one");
    assert_eq!(host.current().unwrap(), Path::new("Archive/Note.md"));
    assert_eq!(
        fs::read_to_string(root.join("Archive/Second.md")).unwrap(),
        "two"
    );
    host.update(|app, _, cx| {
        let tree = &app.explorer.tree;
        assert!(tree.selected.contains(Path::new("Archive/Note.md")));
        assert!(tree.selected.contains(Path::new("Archive/Second.md")));
        assert_eq!(tree.selected.len(), 2);
        assert!(tree.expanded.contains(Path::new("Archive")));
        assert!(!app.changed(cx));
    });
    host.keys("escape cmd-a k e p t cmd-s");
    assert_eq!(
        fs::read_to_string(root.join("Archive/Note.md")).unwrap(),
        "kept"
    );
    assert!(!root.join("Note.md").exists());
}

#[test]
fn sort_menu_groups_types_persists_direction_and_toggles_all_branches() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    let store = super::Store::at(&dir.path().join("store"));
    for file in [
        "Archive/Inner/deep.md",
        "Zed/foo.md",
        "a.pdf",
        "s.pdf",
        "s.pdf.notes/One.md",
        "f.zip",
        "a.png",
        "b.mp3",
        "z.txt",
        "v.mov",
        "b.md",
        "a.md",
        "other.bin",
    ] {
        put(&root, file, "sample");
    }
    let mut host = Host::new();
    host.update(|app, _, _| app.explorer.store = store.clone());
    host.choose(&root);
    let menu = |host: &mut Host| {
        host.update(|app, w, cx| app.sort_menu(gpui::point(px(263.), px(28.)), w, cx));
        host.draw();
    };
    let labels = |host: &mut Host| {
        host.update(|app, _, _| {
            app.explorer
                .tree
                .rows
                .iter()
                .filter_map(super::Row::item)
                .map(Item::label)
                .collect::<Vec<_>>()
        })
    };
    menu(&mut host);
    host.keys("down enter");
    assert_eq!(
        labels(&mut host),
        [
            "Archive",
            "Zed",
            "f.zip",
            "b.mp3",
            "a.png",
            "a",
            "b",
            "other.bin",
            "s.pdf",
            "a.pdf",
            "z.txt",
            "v.mov"
        ]
    );
    menu(&mut host);
    host.keys("down down enter");
    assert_eq!(
        labels(&mut host),
        [
            "Zed",
            "Archive",
            "v.mov",
            "z.txt",
            "s.pdf",
            "a.pdf",
            "other.bin",
            "b",
            "a",
            "a.png",
            "b.mp3",
            "f.zip"
        ]
    );
    menu(&mut host);
    host.keys("down down down enter");
    host.update(|app, _, _| {
        assert!(app.explorer.tree.all_expanded());
        for path in ["Archive/Inner/deep.md", "s.pdf.notes/One.md", "Zed/foo.md"] {
            assert!(app.explorer.tree.position(Path::new(path)).is_some());
        }
    });
    menu(&mut host);
    host.keys("down down down enter");
    host.update(|app, _, _| assert!(app.explorer.tree.expanded.is_empty()));
    let order = labels(&mut host);
    drop(host);
    let layout = store.layout();
    let mut host = Host::new();
    host.update(|app, _, _| {
        app.explorer.configure(store, &layout);
        app.explorer.live = false;
    });
    host.choose(&root);
    assert_eq!(labels(&mut host), order);
}

#[test]
fn copy_uses_explorer_payloads_and_never_treats_path_text_as_files() {
    use gpui::{ClipboardEntry, ClipboardItem, ExternalPaths};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("notes");
    let other = temp.path().join("other");
    let source = put(&root, "Source.md", "body");
    put(&root, "Folder/Child.md", "child");
    let photo = put(&other, "Photo.png", "image");
    let mut host = Host::new();
    host.choose(&root);
    host.keys("end cmd-c home cmd-v");
    assert_eq!(
        fs::read_to_string(root.join("Folder/Source.md")).unwrap(),
        "body"
    );
    host.update(|app, _, _| {
        assert!(
            app.explorer
                .tree
                .selected
                .contains(Path::new("Folder/Source.md"))
        );
        assert!(app.explorer.tree.expanded.contains(Path::new("Folder")));
    });
    host.keys("cmd-v");
    assert_eq!(
        fs::read_to_string(root.join("Folder/Source 1.md")).unwrap(),
        "body"
    );
    host.cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(
            source.canonicalize().unwrap().display().to_string(),
        ))
    });
    host.keys("cmd-v");
    host.answer("OK");
    assert!(!root.join("Folder/Source 2.md").exists());
    host.cx.update(|cx| {
        cx.write_to_clipboard(
            ClipboardEntry::ExternalPaths(ExternalPaths([photo.clone()].into_iter().collect()))
                .into(),
        )
    });
    host.keys("cmd-v");
    assert_eq!(
        fs::read_to_string(root.join("Folder/Photo.png")).unwrap(),
        "image"
    );
    let mut png = Vec::new();
    ::image::RgbaImage::new(1, 1)
        .write_to(
            &mut std::io::Cursor::new(&mut png),
            ::image::ImageFormat::Png,
        )
        .unwrap();
    host.cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image {
            format: gpui::ImageFormat::Png,
            bytes: png.clone(),
            id: 1,
        }))
    });
    host.keys("cmd-v");
    assert_eq!(fs::read(root.join("Folder/clipboard.png")).unwrap(), png);
    assert_eq!(fs::read_to_string(&photo).unwrap(), "image");
    host.keys("end cmd-c");
    host.choose(&other);
    host.keys("cmd-v");
    host.answer("OK");
    assert!(!other.join("Source.md").exists());
    assert_eq!(host.current(), None);
}

#[test]
fn duplicate_cancels_or_saves_the_edited_note_and_checks_stale_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let note = put(root, "Note.markdown", "disk");
    let mut host = Host::new();
    host.choose(root);
    host.open("Note.markdown");
    host.keys("cmd-a l i v e ctrl-cmd-e cmd-c cmd-v");
    host.answer("Cancel");
    assert_eq!(host.text(), "live");
    assert_eq!(fs::read_to_string(&note).unwrap(), "disk");
    assert!(!root.join("Note 1.markdown").exists());
    host.keys("cmd-d");
    host.answer("Save and Copy");
    assert_eq!(fs::read_to_string(&note).unwrap(), "live");
    assert_eq!(
        fs::read_to_string(root.join("Note 1.markdown")).unwrap(),
        "live"
    );
    host.update(|app, _, cx| {
        assert!(!app.changed(cx));
        assert_eq!(
            app.explorer.current.as_deref(),
            Some(Path::new("Note.markdown"))
        );
    });
    // The atomic save replaced the source inode. The earlier copy selection
    // should still refer to the document we just saved.
    host.keys("cmd-v");
    assert_eq!(
        fs::read_to_string(root.join("Note 2.markdown")).unwrap(),
        "live"
    );
    fs::rename(&note, root.join("original")).unwrap();
    fs::write(&note, "unrelated").unwrap();
    host.keys("cmd-v");
    host.answer("OK");
    assert!(!root.join("Note 3.markdown").exists());
    assert_eq!(host.text(), "live");
}

#[test]
fn copy_submenu_keys_and_multiple_select_do_not_steal_editor_commands() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    put(&root, "A.md", "one");
    put(&root, "B.md", "two");
    let mut host = Host::new();
    host.choose(&root);
    host.keys("cmd-a shift-f10 home right down enter");
    let text = host
        .cx
        .update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(
        text,
        Some(format!(
            "{}\n{}",
            root.join("A.md").display(),
            root.join("B.md").display()
        ))
    );
    host.keys("shift-f10 home right left escape");
    host.update(|app, _, _| assert!(app.explorer.menu.is_none()));
    host.keys("cmd-c cmd-v");
    for path in ["A 1.md", "B 1.md"] {
        assert!(root.join(path).exists());
    }
    host.update(|app, _, _| assert_eq!(app.explorer.tree.selected.len(), 2));
    host.open("A.md");
    host.keys("cmd-a cmd-c");
    assert_eq!(
        host.cx
            .update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some("one")
    );
    host.keys("cmd-v");
    assert_eq!(host.text(), "one");
}

#[test]
fn trash_confirmation_detaches_the_dirty_note_and_clears_a_clean_one() {
    for dirty in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("notes");
        let bin = temp.path().join("test-only");
        fs::create_dir(&bin).unwrap();
        let file = put(&root, "Folder/Edited.md", "saved");
        put(
            &root,
            ".obim/bookmarks.json",
            r#"{"items":[{"type":"file","path":"Folder/Edited.md"}]}"#,
        );
        let mut host = Host::new();
        host.choose(&root);
        host.open("Folder/Edited.md");
        if dirty {
            host.keys("cmd-a l i v e");
        }
        host.keys("ctrl-cmd-e home");
        let fake = bin.clone();
        host.update(|app, w, cx| {
            let item = app.explorer.tree.focused().unwrap().clone();
            assert_eq!(item.kind, Kind::Folder);
            app.trash_selection(
                vec![item],
                move |folder, plan| {
                    folder.trash_with(plan, |src, _| {
                        let target = fake.join(src.file_name().unwrap());
                        fs::rename(src, &target)?;
                        Ok(Some(target))
                    })
                },
                w,
                cx,
            );
        });
        host.draw();
        assert!(file.is_file());
        host.answer("Move to Trash");
        assert!(!file.exists());
        assert_eq!(
            fs::read_to_string(bin.join("Folder/Edited.md")).unwrap(),
            "saved"
        );
        assert_eq!(host.text(), if dirty { "live" } else { "" });
        assert_eq!(host.current(), None);
        host.update(|app, _, cx| {
            assert_eq!(app.changed(cx), dirty);
            assert!(app.file.path.is_none());
            assert!(app.explorer.recent.is_empty());
            assert!(app.explorer.bookmarks.is_empty());
            assert!(!app.busy);
        });
        if dirty {
            host.keys("escape cmd-z");
            assert_eq!(host.text(), "saved");
            assert!(!file.exists());
        }
    }
}

#[test]
fn quick_open_opens_and_reveals_a_grouped_pdf_beside_a_dirty_draft() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Books/Optics.pdf.notes/Read.md", "notes");
    let bytes = crate::standalone::pdf::fixture::document("Optics", 2, false);
    fs::write(dir.path().join("Books/Optics.pdf"), &bytes).unwrap();
    let mut host = Host::new();
    host.keys("d r a f t");
    host.choose(dir.path());
    host.keys("cmd-p o p t i c s enter");
    host.update(|app, w, cx| {
        assert_eq!(
            app.explorer.tree.focus.as_deref(),
            Some(Path::new("Books/Optics.pdf.notes"))
        );
        assert_eq!(
            app.explorer.current.as_deref(),
            Some(Path::new("Books/Optics.pdf"))
        );
        assert!(app.explorer.reveal.is_none());
        assert!(app.file.pdf.is_some());
        assert!(app.file.path.is_none());
        assert!(app.editor.read(cx).input.session.is_read_only());
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.tabs.parked.len(), 1);
    });
    host.keys("cmd-s cmd-w");
    assert_eq!(host.text(), "draft");
    assert_eq!(
        fs::read(dir.path().join("Books/Optics.pdf")).unwrap(),
        bytes
    );
}

#[test]
fn add_pdf_note_honors_the_save_guard_then_edits_the_numbered_note_title() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, "Paper.PDF", "pdf");
    let mut host = Host::new();
    host.keys("d r a f t");
    host.choose(root);
    host.keys("home shift-f10 down down down enter");
    assert!(host.name().is_none());
    assert!(!root.join("Paper.PDF.notes").exists());
    host.answer("Cancel");
    assert!(!root.join("Paper.PDF.notes").exists());
    assert_eq!(host.text(), "draft");
    host.keys("ctrl-cmd-e home cmd-n");
    host.answer("Discard");
    let note = "Paper.PDF.notes/Untitled 1.md";
    assert_eq!(host.name().as_deref(), Some("Untitled 1"));
    host.update(|app, _, _| {
        let edit = app.explorer.creation.as_ref().unwrap();
        assert_eq!(edit.header, Some(app.editor.entity_id()));
        assert!(app.explorer.tree.name_row.is_none());
    });
    host.keys("escape");
    assert!(host.name().is_none());
    assert!(root.join(note).exists());
    assert_eq!(host.current().unwrap(), Path::new(note));
    assert_eq!(host.text(), "");
    host.update(|app, _, _| {
        assert_eq!(app.explorer.tree.focus.as_deref(), Some(Path::new(note)));
        assert!(
            app.explorer
                .tree
                .position(Path::new("Paper.PDF.notes"))
                .is_some()
        );
        assert!(
            app.explorer
                .tree
                .expanded
                .contains(Path::new("Paper.PDF.notes"))
        );
    });
    host.keys("ctrl-cmd-e home cmd-n");
    assert_eq!(host.name().as_deref(), Some("Untitled 2"));
    assert!(root.join("Paper.PDF.notes/Untitled 2.md").exists());
    host.update(|app, _, _| assert_eq!(app.tabs.order().count(), 2));
    host.keys("s u m m a r y enter");
    assert!(!root.join("Paper.PDF.notes/Untitled 2.md").exists());
    assert_eq!(
        host.current().unwrap(),
        Path::new("Paper.PDF.notes/summary.md")
    );
    assert_eq!(fs::read_to_string(root.join("Paper.PDF")).unwrap(), "pdf");
}

#[test]
fn restored_branches_follow_folder_renames_and_never_scan_collapsed_or_symlinked_paths() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("A");
    let b = dir.path().join("B");
    let store = super::Store::at(&dir.path().join("state"));
    put(&a, "Box/Child/Read.md", "a");
    put(&a, "Other/Hidden.md", "a");
    put(&b, "New/Child/Read.md", "b");
    let mut host = Host::new();
    host.update(|app, _, _| app.explorer.store = store.clone());
    host.choose(&a);
    host.keys("home right");
    host.keys("right right");
    host.keys("home f2");
    host.keys("n e w enter");
    host.update(|app, _, _| {
        assert!(
            app.explorer
                .tree
                .position(Path::new("new/Child/Read.md"))
                .is_some()
        )
    });
    drop(host);
    let mut host = Host::new();
    host.update(|app, _, _| app.explorer.store = store.clone());
    host.choose(&a);
    host.update(|app, _, _| {
        let tree = &app.explorer.tree;
        assert!(tree.position(Path::new("new/Child/Read.md")).is_some());
        assert_eq!(tree.dirs.len(), 3);
        assert!(tree.position(Path::new("Other/Hidden.md")).is_none());
    });
    host.choose(&b);
    host.update(|app, _, _| assert_eq!(app.explorer.tree.dirs.len(), 1));
    host.choose(&a);
    host.keys("home left");
    host.choose(&b);
    host.choose(&a);
    host.update(|app, _, _| assert_eq!(app.explorer.tree.dirs.len(), 1));
    host.keys("home right");
    host.update(|app, _, _| {
        assert!(
            app.explorer
                .tree
                .position(Path::new("new/Child/Read.md"))
                .is_some()
        )
    });
    host.choose(&b);
    fs::rename(a.join("new"), a.join("old")).unwrap();
    symlink(b.join("New"), a.join("new")).unwrap();
    host.choose(&a);
    host.update(|app, _, _| {
        assert_eq!(app.explorer.tree.dirs.len(), 1);
        assert!(app.explorer.tree.position(Path::new("new")).is_none());
    });
}

#[test]
fn cross_folder_links_reach_the_right_heading_before_and_after_a_move() {
    use super::directory::Destination;
    for (link, repaired) in [
        (
            "[Details](../Topics/Optics.md#lenses)",
            "[Details](../../Topics/Optics.md#lenses)",
        ),
        ("[[Optics#lenses|Details]]", "[[Optics#lenses|Details]]"),
        (
            "[[Topics/Optics#lenses|Details]]",
            "[[Topics/Optics#lenses|Details]]",
        ),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let note = format!("See details\n\n{link}\n");
        let chapter = "Text\n\n# Lenses\n\nAperture";
        put(root, "Today/Log.md", &note);
        put(root, "Topics/Optics.md", chapter);
        put(root, "Archive/Week/Plan.md", "plan");
        let mut host = Host::new();
        host.choose(root);
        host.open("Today/Log.md");
        host.keys("f6 enter");
        assert_eq!(
            host.current().unwrap(),
            Path::new("Topics/Optics.md"),
            "{link}"
        );
        assert_eq!(host.text(), chapter);
        host.update(|app, _, cx| {
            assert_eq!(
                app.editor.read(cx).input.session.selection().head.offset.0,
                chapter.find("Lenses").unwrap()
            );
        });
        host.open("Today/Log.md");
        host.update(|app, w, cx| {
            let item = app.explorer.tree.focused().unwrap().clone();
            app.relocate(
                vec![item],
                Destination::Into {
                    parent: "Archive/Week".into(),
                    inode: None,
                },
                w,
                cx,
            );
        });
        host.draw();
        assert_eq!(host.current().unwrap(), Path::new("Archive/Week/Log.md"));
        assert_eq!(host.text(), format!("See details\n\n{repaired}\n"));
        host.keys("escape f6 enter");
        assert_eq!(host.current().unwrap(), Path::new("Topics/Optics.md"));
        assert_eq!(host.text(), chapter);
    }
}

#[test]
fn renaming_a_root_note_preserves_sibling_markdown_and_root_wiki_destinations() {
    for (link, repaired, target, intended) in [
        (
            "[Details](light.md)",
            "[Details](./light.md)",
            "Topics/light.md",
            "sibling",
        ),
        ("[[Old|Details]]", "[[./light|Details]]", "light.md", "root"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let source = put(dir.path(), "Topics/Source.md", &format!("Intro\n\n{link}"));
        put(dir.path(), "Topics/light.md", "sibling");
        put(dir.path(), "Old.md", "root");
        let mut host = Host::new();
        host.choose(dir.path());
        host.open("Topics/Source.md");
        host.keys("f6 enter");
        assert_eq!(host.text(), intended);
        host.open("Topics/Source.md");
        host.keys("ctrl-cmd-e end f2");
        assert_eq!(host.name().as_deref(), Some("Old"));
        host.keys("l i g h t enter");
        let saved = fs::read_to_string(source).unwrap();
        assert_eq!(saved, format!("Intro\n\n{repaired}"));
        assert_eq!(host.text(), saved);
        host.keys("escape f6 enter");
        assert_eq!(host.current().as_deref(), Some(Path::new(target)), "{link}");
        assert_eq!(host.text(), intended);
    }
}

#[test]
fn unique_wikilinks_stop_resolving_when_ambiguous_or_after_switching_folders() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("chosen");
    let other = dir.path().join("other");
    let chapter = put(&root, "Books/Light.md", "chapter");
    let duplicate = put(&root, "Notes/Light.markdown", "other chapter");
    put(&root, "Notes/Source.md", "Start\n\n[[Light]]");
    put(&other, "Light.md", "unrelated");
    let mut host = Host::new();
    host.choose(&root);
    host.open("Notes/Source.md");
    host.keys("f6 enter");
    assert_eq!(host.current().unwrap(), Path::new("Notes/Source.md"));
    fs::remove_file(duplicate).unwrap();
    host.keys("cmd-r");
    // Failed activation selects the source. Return to the top so this link
    // is rendered again, without reopening the document.
    host.keys("cmd-up");
    host.keys("f6 enter");
    assert_eq!(host.current().unwrap(), Path::new("Books/Light.md"));
    host.open("Notes/Source.md");
    host.choose(&other);
    host.keys("escape f6 enter");
    assert_eq!(host.current(), None);
    assert_eq!(host.text(), "Start\n\n[[Light]]");
    assert_eq!(fs::read_to_string(chapter).unwrap(), "chapter");
}

#[test]
fn explorer_image_access_is_confined_to_the_admitted_directory_handle() {
    use obim_native_editor::surface::FolderMatch;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("chosen");
    let source = Path::new("Notes/My note.md");
    put(&root, "Notes/My note.md", "![A](../Pictures/Chart.png)");
    let target = put(&root, "Pictures/Chart.png", "pixels");
    let outside = put(temp.path(), "outside.png", "external");
    symlink(&outside, root.join("Pictures/Symlink.png")).unwrap();
    put(&root, ".hidden/Private.png", "private");
    let folder = Arc::new(Folder::open(&root).unwrap());
    let index = folder.resource_index(|| false).unwrap();
    assert_eq!(
        index.lookup(source, "../Pictures/Chart.png", false, true),
        FolderMatch::Found("Pictures/Chart.png")
    );
    for raw in [
        "../../outside.png",
        "../Pictures/Symlink.png",
        "../.hidden/Private.png",
        "%2E%2E/Pictures/Chart.png",
        "..%2FPictures/Chart.png",
        "https://example.com/Chart.png",
    ] {
        assert_eq!(
            index.lookup(source, raw, false, true),
            FolderMatch::Missing,
            "{raw}"
        );
    }
    assert!(index.open_image(Path::new("Pictures/Chart.png")).is_ok());
    fs::rename(&target, root.join("previous.png")).unwrap();
    symlink(&outside, &target).unwrap();
    assert!(index.open_image(Path::new("Pictures/Chart.png")).is_err());
    assert!(index.open_image(&outside).is_err());
    assert!(index.open_image(source).is_err());
    assert!(index.open_image(Path::new(".hidden/Private.png")).is_err());
}

#[test]
fn replacing_a_linked_note_during_save_prompt_never_opens_the_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = put(root, "Notes/Summary.md", "Start\n\n[[Details]]");
    let target = put(root, "Topics/Details.md", "real");
    let mut host = Host::new();
    host.choose(root);
    host.open("Notes/Summary.md");
    host.keys("x");
    host.keys("f6 enter");
    assert!(host.cx.has_pending_prompt());
    fs::rename(&target, root.join("Original.md")).unwrap();
    fs::write(target, "replacement").unwrap();
    host.answer("Discard");
    host.answer("OK");
    assert_eq!(host.text(), "xStart\n\n[[Details]]");
    assert_eq!(fs::read_to_string(source).unwrap(), "Start\n\n[[Details]]");
    host.update(|app, _, cx| assert!(app.changed(cx)));
}

#[test]
fn file_shortcuts_ignore_deselected_rows_even_when_the_cursor_stays_there() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    put(dir.path(), "B.md", "two");
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("cmd-a");
    host.update(|app, _, _| {
        let tree = &mut app.explorer.tree;
        tree.select(Arc::from(Path::new("A.md")), false, true);
        assert_eq!(tree.focused().unwrap().path.as_ref(), Path::new("A.md"));
        assert_eq!(
            tree.selected_item().unwrap().path.as_ref(),
            Path::new("B.md")
        );
    });
    host.keys("f2");
    assert_eq!(host.name().as_deref(), Some("B"));
    host.keys("escape");
    host.update(|app, _, _| {
        let tree = &mut app.explorer.tree;
        tree.select(Arc::from(Path::new("B.md")), false, true);
        assert!(tree.selected_item().is_none());
    });
    host.keys("f2 cmd-d cmd-backspace");
    assert!(host.name().is_none());
    assert!(!host.cx.has_pending_prompt());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn duplicating_a_folder_with_its_selected_child_copies_the_folder_once() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Archive/A.md", "one");
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("home right cmd-a cmd-d");
    assert!(!host.cx.has_pending_prompt());
    assert_eq!(
        fs::read_to_string(dir.path().join("Archive 1/A.md")).unwrap(),
        "one"
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    assert_eq!(fs::read_dir(dir.path().join("Archive")).unwrap().count(), 1);
}

#[test]
fn replacing_a_regular_file_during_discard_cannot_open_an_unrelated_note() {
    for mode in ["tree", "shortcut", "search"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let relative = if mode == "tree" {
            "Chosen.md"
        } else {
            "Folder/Chosen.md"
        };
        let path = put(root, relative, "original target");
        put(root, "Draft.md", "saved");
        let mut host = Host::new();
        host.choose(root);
        host.open("Draft.md");
        host.keys("x");
        match mode {
            "tree" => host.keys("ctrl-cmd-e home enter"),
            "shortcut" => host.update(|app, w, cx| {
                app.request_note(Arc::from(Path::new(relative)), false, w, cx)
            }),
            _ => host.keys("cmd-p c h o s e n enter"),
        }
        host.draw();
        assert!(host.cx.has_pending_prompt(), "{mode}");
        fs::rename(&path, root.join("original.md")).unwrap();
        fs::write(&path, "replacement").unwrap();
        host.answer("Discard");
        host.answer("OK");
        assert_eq!(host.text(), "xsaved", "{mode}");
        assert_eq!(host.current().unwrap(), Path::new("Draft.md"));
        host.update(|app, _, cx| {
            assert!(app.changed(cx));
            assert_eq!(app.explorer.recent.len(), 1);
            assert!(app.explorer.pending.is_none());
        });
    }
}

mod agent;
mod inspector;
mod reminders;
mod search_benchmark;
mod tabs;
mod tasks;

#[test]
fn copy_submenu_uses_visible_order_and_shortcuts_never_reuse_the_tree_group() {
    let dir = tempfile::tempdir().unwrap();
    let first = put(dir.path(), "A.md", "A");
    put(dir.path(), "B.md", "B");
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("end shift-up shift-f10 home right end enter");
    let copied =
        |host: &mut Host| host.update(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap());
    assert_eq!(copied(&mut host), "A.md\nB.md");
    host.update(|app, w, cx| {
        let target = Item {
            kind: Kind::Note,
            path: Path::new("A.md").into(),
            inode: None,
            notes_inode: None,
        };
        app.show_context(target, false, Default::default(), w, cx);
    });
    host.draw();
    host.keys("home down down down right down enter");
    assert_eq!(
        copied(&mut host),
        first.canonicalize().unwrap().display().to_string()
    );
    host.update(|app, w, _| {
        assert_eq!(app.explorer.tree.selected.len(), 2);
        assert!(app.explorer.menu.is_none());
        assert!(app.explorer.focus.is_focused(w));
        assert!(app.explorer.current.is_none());
    });
}

#[test]
fn file_menu_and_inline_name_menus_cannot_trigger_shell_actions_or_lose_the_draft() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Folder/A.md", "sample");
    let mut host = Host::new();
    host.choose(dir.path());
    host.keys("home shift-f10 cmd-alt-t cmd-n cmd-shift-n");
    assert!(host.update(|app, _, _| app.explorer.menu.is_some() && !app.tasks.shown));
    host.keys("enter");
    host.keys("cmd-a a b c cmd-a shift-f10");
    assert!(host.update(|app, _, cx| {
        app.explorer
            .name_field()
            .unwrap()
            .read(cx)
            .context_menu_open(cx)
    }));
    host.keys("cmd-alt-t ctrl-cmd-t tab");
    assert_eq!(host.name().as_deref(), Some("abc"));
    host.keys("shift-f10 home enter"); // Undo typing in the name, not in the document.
    assert_eq!(host.name().as_deref(), Some("ab"));
    host.keys("shift-f10 down enter");
    assert_eq!(host.name().as_deref(), Some("abc"));
    host.keys("escape");
    assert!(!dir.path().join("Folder/abc.md").exists());
    assert_eq!(
        host.current().as_deref(),
        Some(Path::new("Folder/Untitled 1.md"))
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("Folder/Untitled 1.md")).unwrap(),
        ""
    );
}

#[test]
fn details_create_edit_cancel_and_undo_preserve_the_body() {
    let mut host = Host::new();
    host.keys("b o d y");
    host.update(|app, w, cx| app.edit_property(None, w, cx));
    host.draw();
    host.keys("s t a t u s tab o p e n enter");
    let with_header = "---\nstatus: \"open\"\n---\nbody";
    assert_eq!(host.text(), with_header);
    host.keys("cmd-z");
    assert_eq!(host.text(), "body");
    host.keys("cmd-shift-z");
    assert_eq!(host.text(), with_header);
    host.update(|app, w, cx| app.edit_property(Some("status"), w, cx));
    host.draw();
    host.keys("x escape");
    assert_eq!(host.text(), with_header);
    host.update(|app, w, cx| app.edit_property(Some("status"), w, cx));
    host.draw();
    host.keys("d o n e enter");
    assert_eq!(host.text(), with_header.replace("open", "done"));
    host.keys("cmd-z");
    assert_eq!(host.text(), with_header);
    host.keys("cmd-up backspace x");
    assert_eq!(host.text(), with_header.replace("body", "xbody"));
}

#[test]
fn details_source_mode_and_workspace_suggestions_use_current_markdown() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "---\ncolor: green\n---\nBody");
    put(dir.path(), "B.md", "---\ncolor: blue\n---\nAnother");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.update(|app, _, cx| {
        app.editor
            .update(cx, |e, cx| e.set_frontmatter_source(true, cx));
        assert_eq!(app.editor.read(cx).input.session.protected_prefix(), 0);
    });
    host.draw();
    host.keys("cmd-a r");
    assert_eq!(host.text(), "r");
    host.keys("cmd-z");
    host.update(|app, _, cx| {
        app.editor
            .update(cx, |e, cx| e.set_frontmatter_source(false, cx));
        assert_eq!(app.editor.read(cx).input.session.protected_prefix(), 21);
    });
    host.update(|app, w, cx| app.edit_property(Some("color"), w, cx));
    host.draw();
    host.keys("r e d enter");
    host.update(|app, _, cx| {
        assert_eq!(
            app.explorer
                .property_values("color", &app.property_buffers(cx)),
            ["blue", "red"]
        );
    });
}

#[test]
fn details_header_at_eof_is_protected_and_raw_yaml_stays_editable() {
    let dir = tempfile::tempdir().unwrap();
    let eof = "---\ntags: [rust, mac]\n---";
    let raw = "---\nproject:\n  name: Maps\n---\nBody";
    put(dir.path(), "A.md", eof);
    put(dir.path(), "B.md", raw);
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.keys("backspace h i");
    assert_eq!(host.text(), format!("{eof}\nhi"));
    host.keys("cmd-z");
    assert_eq!(host.text(), eof);
    host.open("B.md");
    host.update(|app, _, cx| {
        let e = app.editor.read(cx);
        assert_eq!(e.input.session.protected_prefix(), 0);
        assert!(e.properties().unwrap().status.hidden_envelope().is_none());
    });
    host.keys("cmd-a x");
    assert_eq!(host.text(), "x");
}

#[test]
fn details_reject_stale_edits_and_clear_on_note_switch() {
    let dir = tempfile::tempdir().unwrap();
    let src = "---\nstatus: open\n---\nBody";
    put(dir.path(), "A.md", src);
    put(dir.path(), "B.md", "Other");
    let mut host = Host::new();
    host.choose(dir.path());
    host.open("A.md");
    host.update(|app, w, cx| app.edit_property(Some("status"), w, cx));
    host.draw();
    host.keys("x");
    host.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let snap = e.input.session.snapshot();
            e.apply_host_edit(
                snap.revision,
                obim_native_editor::Edit::new(src.len()..src.len(), "!"),
                cx,
            )
            .unwrap();
        });
    });
    host.keys("enter");
    assert_eq!(host.text(), format!("{src}!"));
    host.open("B.md");
    host.answer("Discard");
    assert_eq!(host.text(), "Other");
    host.keys("x");
    assert_eq!(host.text(), "xOther");
}

mod details;

#[test]
fn files_context_selection_obeys_the_pressed_row_and_rejects_stale_rows() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["A.md", "B.md", "C.md"] {
        put(dir.path(), name, name);
    }
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("home shift-down");
    h.update(|app, _, _| {
        let tree = &mut app.explorer.tree;
        let item = |path: &str| {
            tree.rows[tree.position(Path::new(path)).unwrap()]
                .item()
                .unwrap()
                .clone()
        };
        let a = item("A.md");
        let mut c = item("C.md");
        assert!(tree.context_target(&a));
        assert_eq!(tree.group(&a).len(), 2);
        assert!(tree.context_target(&c));
        assert_eq!(tree.selected.len(), 1);
        assert!(tree.selected.contains(Path::new("C.md")));
        c.inode = Some(c.inode.unwrap_or_default().wrapping_add(1));
        assert!(!tree.context_target(&c));
        assert!(tree.context_target(&Item {
            kind: Kind::Folder,
            path: Arc::from(Path::new("")),
            inode: None,
            notes_inode: None,
        }));
        assert!(tree.selected.is_empty() && tree.focused().is_none());
    });
}

#[test]
fn files_paging_extends_the_selection_and_delete_never_trashes_a_rename() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..80 {
        put(dir.path(), &format!("Chart {i}.md"), "body");
    }
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("home shift-pagedown");
    h.update(|app, _, _| {
        let tree = &app.explorer.tree;
        let at = tree.position(tree.focus.as_deref().unwrap()).unwrap();
        assert!(at > 0 && at < 79);
        assert_eq!(tree.selected.len(), at + 1);
    });
    h.keys("pageup");
    h.update(|app, _, _| {
        assert_eq!(
            app.explorer.tree.focus.as_deref(),
            Some(Path::new("Chart 0.md"))
        );
    });
    h.keys("delete");
    h.answer("Cancel");
    h.keys("f2");
    assert_eq!(h.name().as_deref(), Some("Chart 0"));
    h.keys("delete");
    assert!(!h.cx.has_pending_prompt());
    assert!(h.name().is_some());
    h.keys("escape");
    assert!(dir.path().join("Chart 0.md").is_file());
}
