use super::*;
use chrono::{Local, NaiveDate};

fn workspace() -> (tempfile::TempDir, PathBuf, Store, Host) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    put(&root, "A.md", "one");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    (dir, root, store, h)
}

impl Host {
    fn open_day(&mut self, iso: &str) {
        self.update(|app, w, cx| app.open_date(iso.parse::<NaiveDate>().unwrap(), w, cx));
        self.draw();
    }

    fn assert_day(&mut self, filename: &str, empty: bool) {
        self.update(|app, w, cx| {
            assert_eq!(app.file.name(), filename);
            assert_eq!(app.file.empty_day.is_some(), empty);
            assert_eq!(app.file.path.is_none(), empty);
            assert!(app.daily_date(app.editor.entity_id()).is_some());
            if empty {
                assert!(app.editor.read(cx).input.session.is_read_only());
                assert!(app.editor.read(cx).has_focus(w));
                assert!(!app.inspector.visible || app.calendar_visible());
                assert!(app.explorer.current.is_none());
                assert!(app.note_target(app.editor.entity_id()).is_none());
                assert!(!app.changed(cx));
            }
        });
    }

    fn day_step(&mut self, next: bool) {
        self.update(|app, w, cx| app.adjacent_day(app.editor.entity_id(), next, w, cx));
        self.draw();
    }

    fn set_daily_folder(&mut self, path: &Path) {
        self.update(|app, w, cx| app.choose_creation_directory(CreationFolder::Daily, w, cx));
        self.cx
            .simulate_path_prompt_response(|_| Some(vec![path.to_owned()]));
        self.draw();
    }

    fn undo_into(&mut self, trash: PathBuf) {
        self.update(|app, w, cx| {
            app.undo_day_with(
                move |folder, day| {
                    folder.trash_day_with(day, |path, directory| {
                        assert!(!directory);
                        assert_eq!(path.file_name(), day.path.file_name());
                        fs::rename(path, &trash)?;
                        Ok(Some(trash.clone()))
                    })
                },
                w,
                cx,
            )
        });
        self.draw();
    }

    fn can_undo_day(&mut self, expected: bool) {
        self.update(|app, _, cx| assert_eq!(app.undoable_day(cx).is_some(), expected));
    }
}

#[test]
fn daily_creation_undo_returns_all_views_to_the_virtual_day_and_preserves_history() {
    let (dir, root, store, mut h) = workspace();
    let path = root.join("2024-02-29.md");
    let trash = dir.path().join("deleted.md");
    h.open_day("2024-02-28");
    h.day_step(true);
    h.keys("enter");
    h.assert_day("2024-02-29.md", false);
    h.can_undo_day(true);
    h.mirror();
    h.can_undo_day(true);
    h.undo_into(trash.clone());
    h.assert_day("2024-02-29.md", true);
    assert_eq!(fs::read(&trash).unwrap(), b"");
    assert!(!path.exists());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    h.can_undo_day(false);
    h.update(|app, _, cx| {
        let mut count = 0;
        for id in app.tabs.order() {
            if app.tab_file(id).name() == "2024-02-29.md" {
                count += 1;
                assert!(app.tab_file(id).empty_day.is_some());
                assert!(app.tab_editor(id).read(cx).input.session.is_read_only());
            }
        }
        assert_eq!(count, 2);
        assert!(
            !app.explorer
                .recent
                .iter()
                .any(|p| p.ends_with("2024-02-29.md"))
        );
    });
    h.keys("cmd-w cmd-alt-left");
    h.assert_day("2024-02-28.md", true);
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-alt-right");
    h.assert_day("2024-02-29.md", true);
    assert!(!path.exists());
}

#[test]
fn daily_creation_undo_expires_and_an_old_timer_cannot_dismiss_a_new_offer() {
    let (_dir, root, _store, mut h) = workspace();
    h.open_day("2024-02-28");
    h.keys("enter");
    h.can_undo_day(true);
    h.cx.dispatcher
        .advance_clock(std::time::Duration::from_secs(5));
    h.day_step(true);
    h.keys("enter");
    h.cx.dispatcher
        .advance_clock(std::time::Duration::from_secs(4));
    h.draw();
    h.can_undo_day(true);
    h.cx.dispatcher
        .advance_clock(std::time::Duration::from_secs(4));
    h.draw();
    h.can_undo_day(false);
    h.update(|app, _, _| assert!(app.explorer.created_day.is_none()));
    assert_eq!(fs::read_dir(root).unwrap().count(), 3);
}

#[test]
fn daily_creation_undo_does_not_discard_edited_notes_or_their_redo_history() {
    let (dir, root, _store, mut h) = workspace();
    h.open_day("2024-02-29");
    h.keys("enter");
    h.keys("x");
    assert_eq!(h.text(), "x");
    h.can_undo_day(false);
    h.keys("cmd-z");
    assert_eq!(h.text(), "");
    h.can_undo_day(false);
    h.undo_into(dir.path().join("deleted.md"));
    h.keys("cmd-shift-z");
    assert_eq!(h.text(), "x");
    assert!(root.join("2024-02-29.md").exists());
}

#[test]
fn daily_creation_undo_refuses_replaced_modified_or_linked_files() {
    for mode in ["changed", "replaced", "hardlinked", "symlink"] {
        let (dir, root, _store, mut h) = workspace();
        let path = root.join("2024-02-29.md");
        let trash = dir.path().join("deleted.md");
        h.open_day("2024-02-29");
        h.keys("enter");
        let alias = dir.path().join("other.md");
        match mode {
            "changed" => fs::write(&path, "other writer").unwrap(),
            "replaced" => {
                fs::write(&alias, "").unwrap();
                fs::rename(&alias, &path).unwrap();
            }
            "hardlinked" => fs::hard_link(&path, alias).unwrap(),
            _ => {
                fs::rename(&path, &alias).unwrap();
                std::os::unix::fs::symlink(&alias, &path).unwrap();
            }
        }
        h.undo_into(trash.clone());
        h.answer("OK");
        assert!(!trash.exists(), "{mode}");
        assert!(path.exists(), "{mode}");
        if mode == "changed" {
            assert_eq!(fs::read_to_string(path).unwrap(), "other writer");
        }
    }
}

#[test]
fn daily_creation_undo_rolls_back_a_failed_trash_without_overwriting_a_new_note() {
    for collision in [false, true] {
        let (_dir, root, _store, mut h) = workspace();
        let path = root.join("2024-02-29.md");
        h.open_day("2024-02-29");
        h.keys("enter");
        h.update(|app, w, cx| {
            app.undo_day_with(
                move |folder, day| {
                    folder.trash_day_with(day, |staged, _| {
                        assert_eq!(fs::read(staged)?, b"");
                        assert!(!day.path.exists());
                        if collision {
                            fs::write(&day.path, "new note")?;
                        }
                        Err(std::io::Error::other("Trash unavailable"))
                    })
                },
                w,
                cx,
            )
        });
        h.draw();
        h.answer("OK");
        let retained: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with(".obim-undo-"))
            .collect();
        if collision {
            assert_eq!(fs::read_to_string(&path).unwrap(), "new note");
            assert_eq!(retained.len(), 1);
            assert_eq!(
                fs::read(retained[0].path().join("2024-02-29.md")).unwrap(),
                b""
            );
        } else {
            assert!(retained.is_empty());
            assert_eq!(fs::read(path).unwrap(), b"");
            h.assert_day("2024-02-29.md", false);
        }
    }
}

#[test]
fn today_reuses_a_tab_and_only_explicit_create_writes_the_empty_body() {
    let (_dir, root, store, mut h) = workspace();
    let today = format!("{}.md", Local::now().date_naive());
    h.keys("x cmd-alt-i cmd-shift-p t o d a y enter");
    h.assert_day(&today, true);
    h.keys("x cmd-s cmd-shift-s ctrl-cmd-r cmd-v cmd-b");
    h.assert_day(&today, true);
    h.keys("ctrl-tab");
    assert_eq!(h.text(), "xone");
    h.keys("cmd-shift-p t o d a y enter");
    h.tabs(&["A.md", &today]);
    h.assert_day(&today, true);
    h.persist();
    drop(h);
    assert!(!root.join(&today).exists());
    let mut h = Host::restart(&root, &store);
    h.assert_day(&today, true);
    h.keys("enter");
    h.assert_day(&today, false);
    assert_eq!(fs::read(root.join(&today)).unwrap(), b"");
    h.keys("x cmd-s");
    assert_eq!(fs::read_to_string(root.join(&today)).unwrap(), "x");
    h.keys("ctrl-tab");
    assert_eq!(h.text(), "xone");
}

#[test]
fn adjacent_days_replace_one_tab_and_creation_does_not_add_a_duplicate_history_step() {
    let (_dir, root, store, mut h) = workspace();
    h.use_manual_save();
    put(&root, "2024-02-28.md", "Wednesday");
    put(&root, "2024-03-01.md", "Friday");
    h.open_day("2024-02-28");
    assert_eq!(h.text(), "Wednesday");
    h.keys("x");
    h.day_step(true);
    h.answer("Cancel");
    assert_eq!(h.text(), "xWednesday");
    h.day_step(true);
    h.answer("Save");
    h.assert_day("2024-02-29.md", true);
    h.keys("cmd-shift-p n e x t space d a y enter");
    assert_eq!(h.text(), "Friday");
    h.keys("cmd-alt-left");
    h.assert_day("2024-02-29.md", true);
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.assert_day("2024-02-29.md", true);
    h.keys("cmd-shift-p c r e a t e space d a i l y enter");
    h.assert_day("2024-02-29.md", false);
    h.keys("cmd-alt-left");
    assert_eq!(h.text(), "xWednesday");
    h.keys("cmd-alt-right");
    h.assert_day("2024-02-29.md", false);
    h.keys("cmd-alt-right");
    assert_eq!(h.text(), "Friday");
    h.tabs(&["A.md", "2024-03-01.md"]);
    assert_eq!(fs::read_to_string(root.join("2024-02-29.md")).unwrap(), "");
}

#[test]
fn empty_history_days_survive_relaunch_and_resolve_once_another_writer_creates_the_note() {
    let (_dir, root, store, mut h) = workspace();
    h.open_day("2024-12-31");
    h.day_step(true);
    h.assert_day("2025-01-01.md", true);
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-alt-left");
    h.assert_day("2024-12-31.md", true);
    h.keys("ctrl-tab");
    put(&root, "2024-12-31.md", "from outside");
    h.keys("cmd-r");
    assert_eq!(h.text(), "one");
    h.keys("ctrl-tab");
    h.assert_day("2024-12-31.md", false);
    assert_eq!(h.text(), "from outside");
    h.keys("cmd-alt-right");
    h.assert_day("2025-01-01.md", true);
    put(&root, "2025-01-01.md", "already here");
    h.keys("enter");
    assert_eq!(h.text(), "already here");
    h.can_undo_day(false);
    h.keys("cmd-alt-left");
    assert_eq!(h.text(), "from outside");
    assert_eq!(fs::read_dir(root).unwrap().count(), 3);
}

#[test]
fn daily_directory_seeds_an_unconfigured_session_and_an_explicit_root_wins() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let settings = dir.path().join("Obim Editor/Explorer");
    let store = Store::at(&settings);
    put(&root, "Journal/Field notes/2024-02-29.md", "Field notes");
    put(&root, "2024-02-29.md", "Root");
    let config = serde_json::json!({
        "mainDirectory": root,
        "dailyNoteCreationDirectory": " Journal\\Field notes/ ",
    });
    let path = put(dir.path(), "obim/config.json", &config.to_string());
    let mut h = Host::restart(&root, &store);
    h.open_day("2024-02-29");
    assert_eq!(h.text(), "Field notes");
    h.set_daily_folder(&root.canonicalize().unwrap());
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.open_day("2024-02-29");
    assert_eq!(h.text(), "Root");
    assert_eq!(fs::read_to_string(path).unwrap(), config.to_string());
    let other = dir.path().join("other");
    put(&other, "2024-02-29.md", "Different workspace");
    let mut h = Host::restart(&other, &store);
    h.open_day("2024-02-29");
    assert_eq!(h.text(), "Different workspace");
}

#[test]
fn daily_directory_rejects_nonportable_and_absolute_config_values() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "2026-03-03.md", "Root");
    for (i, value) in [
        "/tmp",
        "../notes",
        ".git",
        "one//two",
        "C:\\journal",
        "con",
        "one/ two",
    ]
    .iter()
    .enumerate()
    {
        let store = Store::at(&dir.path().join(format!("config-{i}")));
        store
            .save(
                "config.json",
                &serde_json::json!({ "dailyNoteCreationDirectory": value }),
            )
            .unwrap();
        let mut h = Host::restart(&root, &store);
        h.open_day("2026-03-03");
        assert_eq!(h.text(), "Root", "{value}");
    }
}

#[test]
fn a_daily_directory_is_per_workspace_and_never_redirects_or_follows_a_link() {
    let (dir, root, store, mut h) = workspace();
    let daily = root.join("Journal");
    fs::create_dir(&daily).unwrap();
    h.set_daily_folder(&dir.path().canonicalize().unwrap());
    h.answer("OK");
    h.set_daily_folder(&daily.canonicalize().unwrap());
    h.open_day("2026-03-03");
    h.assert_day("2026-03-03.md", true);
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| assert_eq!(app.explorer.daily_directory, Path::new("Journal")));
    h.assert_day("2026-03-03.md", true);
    let held = dir.path().join("held");
    fs::rename(&daily, &held).unwrap();
    fs::create_dir(&daily).unwrap();
    h.keys("enter");
    h.answer("OK");
    h.assert_day("2026-03-03.md", true);
    assert!(!daily.join("2026-03-03.md").exists());
    fs::remove_dir(&daily).unwrap();
    std::os::unix::fs::symlink(&held, &daily).unwrap();
    h.keys("enter");
    h.answer("OK");
    assert!(!held.join("2026-03-03.md").exists());
    fs::remove_file(&daily).unwrap();
    fs::rename(&held, &daily).unwrap();
    h.keys("enter");
    h.assert_day("2026-03-03.md", false);
    assert_eq!(fs::read(daily.join("2026-03-03.md")).unwrap(), b"");
    assert!(!root.join("2026-03-03.md").exists());
}

#[test]
fn another_day_in_a_split_can_use_an_existing_draft_without_a_write() {
    let (_dir, root, _store, mut h) = workspace();
    let path = put(&root, "2026-01-02.md", "original");
    h.open_day("2026-01-02");
    h.keys("x");
    h.mirror();
    h.open_day("2026-01-01");
    h.day_step(true);
    assert_eq!(h.text(), "xoriginal");
    h.keys("z ctrl-shift-tab");
    assert_eq!(h.text(), "xzoriginal");
    h.keys("ctrl-shift-tab");
    assert_eq!(h.text(), "xzoriginal");
    h.update(|app, _, _| assert_eq!(app.tabs.panes.len(), 2));
    assert_eq!(fs::read_to_string(path).unwrap(), "original");
}

#[test]
fn late_next_day_respects_the_origin_tab_and_never_retargets_a_closed_day() {
    let (_dir, root, _store, mut h) = workspace();
    h.open_day("2026-01-01");
    h.update(|app, w, cx| {
        app.adjacent_day(app.editor.entity_id(), true, w, cx);
        app.cycle_tab(false, w, cx);
    });
    h.draw();
    assert_eq!(h.text(), "one");
    h.tabs(&["A.md", "2026-01-02.md"]);
    h.keys("ctrl-tab");
    h.update(|app, w, cx| {
        app.adjacent_day(app.editor.entity_id(), true, w, cx);
        app.close_active_tab(w, cx);
    });
    h.draw();
    h.tabs(&["A.md"]);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn materializing_one_empty_split_fills_both_views_and_preserves_history_on_restart() {
    let (_dir, root, store, mut h) = workspace();
    h.open_day("2024-01-31");
    h.day_step(true);
    h.mirror();
    h.assert_day("2024-02-01.md", true);
    h.keys("enter");
    h.assert_day("2024-02-01.md", false);
    h.keys("x ctrl-shift-tab");
    h.assert_day("2024-02-01.md", false);
    assert_eq!(h.text(), "x");
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.assert_day("2024-02-01.md", false);
    assert_eq!(h.text(), "x");
    h.keys("cmd-alt-left");
    h.assert_day("2024-01-31.md", true);
    h.keys("cmd-alt-right");
    assert_eq!(h.text(), "x");
    assert_eq!(fs::read(root.join("2024-02-01.md")).unwrap(), b"");
}

#[test]
fn empty_day_reopens_as_a_writable_file_when_it_appears_while_closed() {
    let (_dir, root, store, mut h) = workspace();
    h.open_day("2025-01-09");
    h.persist();
    drop(h);
    let path = put(&root, "2025-01-09.md", "outside");
    let mut h = Host::restart(&root, &store);
    h.assert_day("2025-01-09.md", false);
    h.keys("x cmd-s");
    assert_eq!(fs::read_to_string(path).unwrap(), "xoutside");
}

#[test]
fn separate_empty_tabs_on_the_same_day_keep_both_histories_across_restart() {
    let (_dir, root, store, mut h) = workspace();
    h.open_day("2024-12-30");
    h.open_day("2024-12-31");
    h.day_step(false);
    h.tabs(&["A.md", "2024-12-30.md", "2024-12-30.md"]);
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.tabs(&["A.md", "2024-12-30.md", "2024-12-30.md"]);
    h.keys("cmd-alt-left");
    h.assert_day("2024-12-31.md", true);
    h.keys("ctrl-shift-tab");
    h.assert_day("2024-12-30.md", true);
}

#[test]
fn renaming_a_daily_directory_moves_its_open_day_history_and_preference_together() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    let daily = root.join("Journal");
    fs::create_dir_all(&daily).unwrap();
    let mut h = Host::restart(&root, &store);
    h.set_daily_folder(&daily.canonicalize().unwrap());
    h.open_day("2026-03-03");
    h.day_step(true);
    h.update(|app, w, cx| {
        let tree = &app.explorer.tree;
        let old = tree.rows[tree.position(Path::new("Journal")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.relocate(vec![old], Destination::Rename("Days".into()), w, cx);
    });
    h.draw();
    h.update(|app, _, _| {
        assert_eq!(app.explorer.daily_directory, Path::new("Days"));
        assert!(
            app.file
                .empty_day
                .as_ref()
                .unwrap()
                .ends_with("Days/2026-03-04.md")
        );
    });
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.assert_day("2026-03-04.md", true);
    h.keys("cmd-alt-left");
    h.assert_day("2026-03-03.md", true);
    h.keys("enter");
    assert_eq!(fs::read(root.join("Days/2026-03-03.md")).unwrap(), b"");
    assert!(!daily.exists());
}

fn selected_event_text(h: &mut Host) -> String {
    h.keys("cmd-a cmd-c");
    h.update(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap())
}

#[test]
fn calendar_event_date_time_edits_preserve_partial_text_and_send_iso_dates() {
    let (_dir, _root, _store, mut h) = workspace();
    let day = "2024-02-29".parse().unwrap();
    let provider = h.update(|app, w, cx| {
        let provider = app.simulated_calendar();
        app.select_calendar_day(day, w, cx);
        provider
    });
    h.draw();
    h.draw();
    h.update(|app, w, cx| app.open_calendar_event(day, "pickup", w, cx));
    h.draw();
    // The title menu and All day switch precede the date. This event has
    // no second same-account destination, so the calendar button is disabled.
    h.keys("tab tab tab");
    assert_eq!(selected_event_text(&mut h), "29-02-2024");
    h.keys("3 1 0 2 2 0 2 4 enter");
    assert_eq!(selected_event_text(&mut h), "31-02-2024");
    h.keys("0 1 0 3 2 0 2 4");
    assert_eq!(selected_event_text(&mut h), "01-03-2024");
    h.cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("2024-03-02".into())));
    h.keys("cmd-v");
    assert_eq!(selected_event_text(&mut h), "02-03-2024");
    h.keys("tab cmd-a 2 5 6 8 enter");
    assert_eq!(selected_event_text(&mut h), "25:68");
    h.keys("0 9 3 8");
    assert_eq!(selected_event_text(&mut h), "09:38");
    h.keys("tab");
    assert_eq!(selected_event_text(&mut h), "02-03-2024");
    h.keys("tab");
    assert_eq!(selected_event_text(&mut h), "10:08");
    h.keys("enter");
    h.update(|app, _, _| assert!(app.calendar.modal()));
    assert!(
        !provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| r["type"] == "update")
    );
    h.keys("ctrl-enter");
    h.draw();
    h.update(|app, _, _| assert!(!app.calendar.modal()));
    let requests = provider.requests.lock().unwrap();
    let walls = requests
        .iter()
        .filter(|r| r["type"] == "resolve-wall-time")
        .map(|r| (r["day"].as_str().unwrap(), r["time"].as_str().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(walls, [("2024-03-02", "09:38"), ("2024-03-02", "10:08")]);
    assert_eq!(requests.iter().filter(|r| r["type"] == "update").count(), 1);
}

#[test]
fn calendar_outside_click_preserves_a_dirty_title_and_never_acts_on_the_note() {
    use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, point};
    let (_dir, _root, _store, mut h) = workspace();
    let day = "2024-02-29".parse().unwrap();
    let provider = h.update(|app, w, cx| {
        let provider = app.simulated_calendar();
        app.select_calendar_day(day, w, cx);
        provider
    });
    h.draw();
    h.draw();
    h.update(|app, w, cx| app.new_calendar_event(day, w, cx));
    h.draw();
    h.keys("s t a r s");
    let position = point(px(380.), px(300.));
    for event in [
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
    ] {
        AnyWindowHandle::from(h.window)
            .update(&mut h.cx, |_, w, cx| {
                w.dispatch_event(event, cx);
            })
            .unwrap();
        h.draw();
    }
    assert!(!h.cx.has_pending_prompt());
    h.keys("enter");
    assert_eq!(selected_event_text(&mut h), "stars");
    h.keys("escape");
    h.keys("tab enter");
    h.update(|app, w, _| {
        assert!(!app.calendar.modal());
        assert!(app.inspector.focus.is_focused(w));
    });
    assert_eq!(h.text(), "one");
    assert!(provider.requests.lock().unwrap().iter().all(|request| {
        !matches!(
            request["type"].as_str(),
            Some("create" | "update" | "delete")
        )
    }));
}

#[test]
fn calendar_conflict_reload_requires_confirmation_and_never_replays_a_write() {
    let (_dir, _root, _store, mut h) = workspace();
    let day = "2024-02-29".parse().unwrap();
    let provider = h.update(|app, w, cx| {
        let provider = app.simulated_calendar();
        app.select_calendar_day(day, w, cx);
        provider
    });
    h.draw();
    h.draw();
    h.update(|app, w, cx| app.open_calendar_event(day, "pickup", w, cx));
    h.draw();
    *provider.fail_update.lock().unwrap() = true;
    h.keys("cmd-a d r a f t enter");
    assert!(
        !provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| r["type"] == "update")
    );
    h.keys("cmd-enter");
    h.draw();
    assert_eq!(selected_event_text(&mut h), "draft");
    h.keys("cmd-r");
    h.keys("escape");
    assert_eq!(selected_event_text(&mut h), "draft");
    h.keys("cmd-r");
    h.keys("shift-tab enter");
    h.draw();
    assert_eq!(selected_event_text(&mut h), "Pick up the telescope");
    h.keys("escape");
    assert!(!h.cx.has_pending_prompt());
    let requests = provider.requests.lock().unwrap();
    assert_eq!(requests.iter().filter(|r| r["type"] == "detail").count(), 2);
    assert_eq!(requests.iter().filter(|r| r["type"] == "update").count(), 1);
    assert!(!requests.iter().any(|r| r["type"] == "delete"));
}

#[test]
fn calendar_delete_confirmation_and_discard_are_bound_to_the_open_event() {
    let (_dir, root, _store, mut h) = workspace();
    let day = "2024-02-29".parse().unwrap();
    let provider = h.update(|app, w, cx| {
        let provider = app.simulated_calendar();
        app.select_calendar_day(day, w, cx);
        provider
    });
    h.draw();
    h.draw();
    let deleted = || {
        provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|v| v["type"] == "delete")
            .count()
    };
    h.update(|app, w, cx| app.open_calendar_event(day, "pickup", w, cx));
    h.draw();
    h.keys("x escape");
    h.keys("cmd-enter enter");
    h.keys("escape");
    h.keys("tab space");
    h.update(|app, _, _| assert!(!app.calendar.modal()));
    h.update(|app, w, cx| app.open_calendar_event(day, "pickup", w, cx));
    h.draw();
    h.keys("tab enter cmd-enter");
    assert!(!h.cx.has_pending_prompt());
    h.keys("enter");
    assert!(!h.cx.has_pending_prompt());
    // The safe action is focused and save shortcuts cannot confirm deletion.
    h.keys("cmd-enter ctrl-enter enter");
    assert_eq!(deleted(), 0);
    h.keys("ctrl-delete");
    h.keys("tab cmd-enter ctrl-enter");
    assert_eq!(deleted(), 0);
    h.keys("enter");
    h.update(|app, _, _| assert!(!app.calendar.modal()));
    assert_eq!(deleted(), 1);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn calendar_day_actions_create_in_an_existing_empty_tab_and_reuse_a_live_note() {
    let (_dir, root, _store, mut h) = workspace();
    let day = "2024-02-29".parse().unwrap();
    let path = root.join("2024-02-29.md");
    h.open_day("2024-02-29");
    h.keys("ctrl-tab");
    h.update(|app, w, cx| app.select_calendar_day(day, w, cx));
    h.draw();
    h.keys("space");
    h.update(|app, _, _| assert!(app.tasks.menu_row("Create daily note").is_some()));
    h.keys("escape");
    h.update(|app, w, _| {
        assert!(app.inspector.focus.is_focused(w));
        assert!(!app.tasks.popup_open() && !app.tasks.shown);
    });
    assert!(!path.exists());
    h.keys("space enter");
    h.assert_day("2024-02-29.md", false);
    h.tabs(&["A.md", "2024-02-29.md"]);
    assert_eq!(fs::read(&path).unwrap(), b"");
    h.keys("x ctrl-tab ctrl-cmd-i space");
    h.update(|app, _, _| assert!(app.tasks.menu_row("Open daily note").is_some()));
    h.keys("enter");
    assert_eq!(h.text(), "x");
    h.tabs(&["A.md", "2024-02-29.md"]);
    assert_eq!(fs::read(path).unwrap(), b"");
}

#[test]
fn calendar_explicit_create_visits_the_selected_day_and_never_replaces_a_competing_note() {
    let (_dir, root, _store, mut h) = workspace();
    let day = "2024-02-29".parse().unwrap();
    h.update(|app, w, cx| app.select_calendar_day(day, w, cx));
    h.draw();
    h.keys("space enter");
    h.assert_day("2024-02-29.md", false);
    assert_eq!(fs::read(root.join("2024-02-29.md")).unwrap(), b"");
    h.keys("ctrl-cmd-i right space");
    h.update(|app, _, _| assert!(app.tasks.menu_row("Create daily note").is_some()));
    let path = put(&root, "2024-03-01.md", "From outside");
    h.keys("enter");
    assert_eq!(h.text(), "From outside");
    assert_eq!(fs::read_to_string(path).unwrap(), "From outside");
    assert_eq!(fs::read_dir(root).unwrap().count(), 3);
}

#[test]
fn task_calendar_round_trips_a_leap_day_and_empty_note_without_creating_it() {
    let (_dir, root, store, mut h) = workspace();
    let leap = NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
    h.open_day("2024-01-31");
    h.keys("cmd-shift-p c a l e n d a r enter");
    h.update(|app, _, _| assert!(!app.tasks.shown && app.calendar_visible()));
    h.keys("pagedown");
    h.update(|app, _, _| {
        let prefs = app.explorer.task_preferences();
        assert_eq!(prefs.calendar_day, Some(leap));
    });
    h.keys("n l e a p enter");
    assert!(
        fs::read_to_string(root.join("Tasks/leap.md"))
            .unwrap()
            .contains("task-due: 2024-02-29")
    );
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, cx| {
        app.inspector.settings = store.inspector();
        assert_eq!(app.calendar_day(), leap);
        cx.notify();
    });
    h.draw();
    h.update(|app, _, _| assert!(app.calendar_visible() && !app.tasks.shown));
    h.keys("ctrl-cmd-i alt-enter");
    h.assert_day("2024-02-29.md", true);
    h.keys("ctrl-cmd-i right d");
    h.assert_day("2024-03-01.md", true);
    for name in ["2024-01-31.md", "2024-02-29.md", "2024-03-01.md", ".todo"] {
        assert!(!root.join(name).exists(), "{name}");
    }
    h.keys("ctrl-cmd-i left d");
    h.assert_day("2024-02-29.md", true);
    h.tabs(&["A.md", "2024-01-31.md", "2024-02-29.md", "2024-03-01.md"]);
}

#[test]
fn calendar_follows_task_draft_due_dates_without_saving_or_crossing_folders() {
    let (dir, root, store, mut h) = workspace();
    let task = "---\ntype: task\ntask-due: 2024-03-01\n---\nBody";
    let path = put(&root, "B.md", task);
    h.open("B.md");
    let march: NaiveDate = "2024-03-01".parse().unwrap();
    let leap: NaiveDate = "2024-02-29".parse().unwrap();
    h.update(|app, w, cx| app.select_calendar_day(march, w, cx));
    h.draw();
    h.update(|app, _, cx| {
        assert!(app.calendar_visible() && !app.tasks.shown);
        assert_eq!(app.calendar_count(march), 1);
        app.editor.update(cx, |e, cx| {
            let snapshot = e.input.session.snapshot();
            let start = task.find("2024-03-01").unwrap();
            e.apply_host_edit(
                snapshot.revision,
                obim_native_editor::Edit::new(start..start + 10, "2024-02-29"),
                cx,
            )
            .unwrap();
        })
    });
    h.draw();
    h.update(|app, _, _| {
        assert_eq!(app.calendar_count(march), 0);
        assert_eq!(app.calendar_count(leap), 1);
    });
    h.keys("cmd-alt-t");
    h.keys("home c");
    h.update(|app, _, _| {
        assert_eq!(
            app.explorer
                .task_preferences()
                .calendar_day
                .unwrap()
                .to_string(),
            "2024-02-29"
        )
    });
    h.keys("escape home cmd-enter");
    assert!(h.text().contains("task-status: done"));
    assert_eq!(fs::read_to_string(&path).unwrap(), task);
    h.keys("cmd-alt-t cmd-z");
    assert!(h.text().contains("2024-02-29"));
    assert!(!h.text().contains("task-status: done"));
    h.update(|app, _, _| assert_eq!(app.calendar_count(leap), 1));
    h.keys("cmd-z");
    h.update(|app, _, _| {
        assert_eq!(app.calendar_count(march), 1);
        assert_eq!(app.calendar_count(leap), 0);
    });
    let other = dir.path().join("other");
    put(&other, "C.md", "Unrelated");
    let mut fresh = Host::restart(&other, &store);
    fresh.update(|app, _, _| {
        let prefs = app.explorer.task_preferences();
        assert!(prefs.calendar_day.is_none());
    });
}

#[test]
fn task_calendar_marks_only_the_configured_daily_directory_and_follows_rescheduling() {
    let (_dir, root, _store, mut h) = workspace();
    let task = put(
        &root,
        "B.md",
        "---\ntype: task\ntask-due: 2024-02-29\n---\n",
    );
    put(&root, "Days/2024-02-29.md", "Field notes");
    put(&root, "2024-03-01.md", "Outside");
    h.set_daily_folder(&root.join("Days"));
    h.keys("cmd-alt-t");
    h.keys("home c");
    h.update(|app, _, _| {
        assert!(app.has_daily_note("2024-02-29".parse().unwrap()));
        assert!(!app.has_daily_note("2024-03-01".parse().unwrap()));
    });
    h.keys("escape home e");
    h.keys("tab tab alt-down right enter enter");
    assert!(
        fs::read_to_string(task)
            .unwrap()
            .contains("task-due: 2024-03-01")
    );
    h.keys("ctrl-cmd-i right d");
    h.assert_day("2024-03-01.md", true);
    assert!(!root.join("Days/2024-03-01.md").exists());
    h.keys("ctrl-cmd-i left d");
    assert_eq!(h.text(), "Field notes");
}

#[test]
fn global_capture_ignores_both_the_visible_day_and_a_hidden_calendar_date() {
    let (_dir, root, _store, mut h) = workspace();
    h.keys("cmd-alt-t");
    h.keys("c right cmd-alt-i escape");
    h.keys("ctrl-cmd-t");
    h.keys("p l a i n enter");
    assert!(
        !fs::read_to_string(root.join("Tasks/plain.md"))
            .unwrap()
            .contains("task-due:")
    );
    h.keys("escape");
    h.open_day("2024-12-31");
    h.keys("ctrl-cmd-t");
    h.keys("e v e enter");
    assert!(
        !fs::read_to_string(root.join("Tasks/eve.md"))
            .unwrap()
            .contains("task-due:")
    );
    assert!(!root.join("2024-12-31.md").exists());
}
