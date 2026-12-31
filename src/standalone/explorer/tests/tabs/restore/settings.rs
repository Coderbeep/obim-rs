use super::*;
use crate::standalone::{chrome::Layout, menus};
use gpui::OperatingSystem;

impl Host {
    fn binding(&mut self, recording: bool, error: bool, values: &[&str]) {
        self.update(|app, _, _| {
            let (active, problem, keys) = app.binding_state().expect("editing a shortcut");
            assert_eq!(recording, active, "{problem:?}");
            assert_eq!(error, problem.is_some(), "{problem:?}");
            assert_eq!(keys, values);
        });
    }
    fn settings_label(&mut self) -> Option<&'static str> {
        self.update(|app, _, cx| app.selected_command(cx).map(|row| row.0))
    }
}

#[test]
fn settings_sections_wrap_search_across_categories_and_return_focus_to_the_editor() {
    let mut h = Host::new();
    h.keys("a b c cmd-,");
    for (keys, title) in [
        ("alt-down", "New note"),
        ("alt-down", "Apple Calendar"),
        ("alt-down", "Selection actions"),
        ("alt-down", "Autosave"),
        ("alt-down", "Open tasks in"),
        ("alt-down", "Agent access"),
        ("alt-down", "Create workspace backup…"),
        ("alt-down", "Obim Editor"),
        ("alt-down", "Theme"),
        ("alt-up", "Obim Editor"),
        ("cmd-f b o l d", "Bold"),
        ("alt-down", "Theme"),
    ] {
        h.keys(keys);
        assert_eq!(h.settings_label(), Some(title), "after {keys}");
    }
    h.keys("alt-up");
    h.update(|app, _, cx| {
        let (_, group, detail, _, enabled) = app.selected_command_details(cx).unwrap();
        assert_eq!(group, "About & help");
        let (_, build) = detail.split_once("Build ").unwrap();
        assert!(enabled && build.parse::<u32>().is_ok());
    });
    h.keys("enter");
    let (heading, _) = h.cx.pending_prompt().expect("About dialog");
    assert_eq!(heading, "Obim Editor");
    h.cx.simulate_prompt_answer("OK");
    h.keys("d");
    assert_eq!(h.text(), "abcd");
}

#[test]
fn searching_for_hidden_calendar_options_opens_integrations_without_enabling_access() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "A.md", "Field notes");
    let store = Store::at(&dir.path().join("device"));
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    for query in [
        "visible calendars",
        "default destination",
        "event editing",
        "month dots",
    ] {
        h.keys("cmd-,");
        let text = query
            .chars()
            .map(|c| {
                if c == ' ' {
                    "space".to_owned()
                } else {
                    c.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        h.keys(&text);
        assert_eq!(h.settings_label(), Some("Integrations"), "{query}");
        h.keys("enter");
        assert_eq!(h.settings_label(), Some("Apple Calendar"));
        h.update(|app, _, cx| {
            assert!(app.integrations_open() && !app.calendar.enabled());
            assert!(app.selected_command(cx).unwrap().1.is_empty());
        });
        assert!(!h.cx.has_pending_prompt());
        h.keys("escape");
    }
    assert_eq!(h.text(), "Field notes");
    assert!(!dir.path().join("device/apple-calendar.json").exists());
}

#[test]
fn calendar_settings_require_readable_preferences_and_reminders_cancel_keeps_the_search() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "A.md", "Draft");
    let device = dir.path().join("device");
    let path = put(&device, "apple-calendar.json", "{broken");
    let store = Store::at(&device);
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.update(|app, _, _| app.calendar.load(&store));
    h.keys("cmd-, alt-down alt-down");
    assert_eq!(
        h.settings_label(),
        Some("Retry loading Apple Calendar preferences")
    );
    h.keys("enter");
    assert_eq!(fs::read_to_string(&path).unwrap(), "{broken");
    let repaired = r#"{"enabled":false,"visibleCalendarIds":["work"]}"#;
    fs::write(&path, repaired).unwrap();
    h.keys("enter");
    assert_eq!(h.settings_label(), Some("Apple Calendar"));
    assert_eq!(fs::read_to_string(&path).unwrap(), repaired);
    h.keys("cmd-f r e m i n d e r s enter");
    let id = h.update(|app, _, _| app.provider_settings_id().unwrap());
    assert_eq!(h.cx.pending_prompt().unwrap().0, "Apple Reminders");
    h.answer("Cancel");
    h.update(|app, _, cx| {
        assert_eq!(app.provider_settings_id(), Some(id));
        let (label, query, _) = app.selected_command(cx).unwrap();
        assert_eq!((label, query.as_str()), ("Apple Reminders", "reminders"));
        assert!(!app.tasks.linked_reminders && !app.calendar.enabled());
    });
    h.keys("escape");
    assert_eq!(h.text(), "Draft");
}

#[test]
fn reveal_workspace_from_settings_rejects_a_replaced_root() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "A.md", "Original");
    let store = Store::at(&dir.path().join("device"));
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("cmd-, cmd-f r e v e a l");
    assert_eq!(h.settings_label(), Some("Reveal workspace in Finder"));
    fs::rename(&root, dir.path().join("original")).unwrap();
    put(&root, "A.md", "Unrelated");
    h.keys("enter");
    assert_eq!(
        h.cx.pending_prompt().unwrap().0,
        "Couldn’t reveal the workspace"
    );
    h.answer("OK");
    h.keys("escape");
    assert_eq!(h.text(), "Original");
}

#[test]
fn window_buttons_have_a_durable_device_preference_and_failed_saves_keep_the_old_value() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "A.md", "unaffected");
    let config = dir.path().join("device");
    let store = Store::at(&config);
    assert!(store.window_controls_visible());
    put(&config, "config.json", r#"{"showWindowControls":false}"#);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| assert!(app.chrome.hide_window_controls));
    h.keys("cmd-, end up");
    assert_eq!(h.settings_label(), Some("macOS window controls"));
    h.keys("right escape");
    assert!(store.window_controls_visible());
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| {
        assert!(!app.chrome.hide_window_controls);
        app.explorer.store = Store::at(&root.join("A.md"));
    });
    h.keys("cmd-, end up enter");
    assert!(h.cx.has_pending_prompt());
    h.update(|app, _, _| assert!(!app.chrome.hide_window_controls));
    assert!(store.window_controls_visible());
    assert_eq!(fs::read_to_string(root.join("A.md")).unwrap(), "unaffected");
}

#[test]
fn settings_recent_workspaces_recheck_identity_protect_drafts_and_forget_only_the_record() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("primary");
    let other = dir.path().join("Observatory");
    let store = Store::at(&dir.path().join("device"));
    store.save_autosave(false).unwrap();
    let first = put(&root, "A.md", "one");
    let second = put(&other, "B.md", "two");
    let mut h = Host::restart(&other, &store);
    h.switch_to(Some(&root));
    h.open("A.md");
    h.keys("x cmd-, cmd-f o b s e r v a t o r y");
    assert_eq!(h.settings_label(), Some("Open recent workspace"));
    h.keys("enter");
    h.answer("Cancel");
    assert_eq!(h.text(), "xone");
    assert_eq!(fs::read_to_string(&first).unwrap(), "one");
    h.keys("cmd-, cmd-f o b s e r v a t o r y enter");
    h.answer("Keep Drafts and Switch");
    h.update(|app, _, _| {
        assert_eq!(
            app.explorer.root(),
            Some(other.canonicalize().unwrap().as_path())
        )
    });
    h.keys("cmd-, cmd-f p r i m a r y");
    assert_eq!(h.settings_label(), Some("Open recent workspace"));
    fs::rename(&root, dir.path().join("Archived")).unwrap();
    put(&root, "A.md", "replacement");
    h.keys("enter");
    assert!(h.cx.has_pending_prompt());
    h.answer("OK");
    h.update(|app, _, _| {
        assert_eq!(
            app.explorer.root(),
            Some(other.canonicalize().unwrap().as_path())
        )
    });
    h.keys("cmd-, alt-down alt-down alt-down alt-down end");
    assert_eq!(h.settings_label(), Some("Open recent workspace"));
    h.keys("cmd-backspace");
    assert_ne!(h.settings_label(), Some("Open recent workspace"));
    h.keys("escape");
    assert_eq!(fs::read_to_string(first).unwrap(), "replacement");
    assert_eq!(fs::read_to_string(second).unwrap(), "two");
    drop(h);
    let mut h = Host::restart(&other, &store);
    h.update(|app, _, _| assert_eq!(app.explorer.previous_roots().count(), 0));
}

#[test]
fn settings_changes_are_live_but_focus_is_temporary_and_the_query_is_isolated() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("preferences"));
    put(&root, "A.md", "one");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("cmd-,");
    assert_eq!(h.settings_label(), Some("Theme"));
    h.keys("left");
    h.update(|app, _, _| assert_eq!(app.dark, Some(true)));
    h.keys("down down right");
    h.update(|app, _, _| assert!(app.explorer.right));
    h.keys("cmd-f z e n");
    assert_eq!(h.settings_label(), Some("Focus mode layout"));
    h.keys("enter cmd-w cmd-b");
    h.update(|app, _, _| {
        assert_eq!(app.chrome.layout_choice(), Layout::ActivePane);
        assert!(!app.chrome.focused());
    });
    h.keys("escape cmd-shift-f");
    h.update(|app, _, _| assert!(app.chrome.single()));
    h.keys("cmd-, cmd-f z e n enter escape");
    h.update(|app, _, _| assert!(app.chrome.focused() && !app.chrome.single()));
    h.keys("cmd-, cmd-f z e n enter escape");
    h.update(|app, _, _| assert!(app.chrome.single()));
    assert_eq!(h.text(), "one");
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| {
        assert_eq!(app.dark, Some(true));
        assert!(app.explorer.right);
        assert!(!app.chrome.focused());
    });
    h.keys("cmd-shift-f");
    h.update(|app, _, _| assert!(app.chrome.single()));
    h.keys("cmd-shift-f cmd-shift-p s e t t i n g s enter");
    assert_eq!(h.settings_label(), Some("Theme"));
    h.keys("right escape");
    h.update(|app, _, _| assert_eq!(app.dark, None));
}

#[test]
fn changing_an_editor_key_disables_the_old_fallback_and_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("preferences"));
    put(&root, "A.md", "moon");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.keys("cmd-a cmd-, cmd-f b o l d enter");
    h.binding(false, false, &["cmd-b"]);
    h.keys("enter");
    h.binding(true, false, &["cmd-b"]);
    h.keys("ctrl-cmd-b");
    h.binding(false, false, &["ctrl-cmd-b"]);
    h.keys("escape escape cmd-b");
    assert_eq!(h.text(), "moon");
    h.keys("ctrl-cmd-b");
    assert_eq!(h.text(), "**moon**");
    h.keys("cmd-z");
    assert_eq!(h.text(), "moon");
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-a cmd-b");
    assert_eq!(h.text(), "moon");
    h.keys("ctrl-cmd-b");
    assert_eq!(h.text(), "**moon**");
    h.keys("cmd-z cmd-, cmd-f b o l d enter end enter");
    h.binding(false, false, &["cmd-b"]);
    h.keys("escape escape cmd-a cmd-b");
    assert_eq!(h.text(), "**moon**");
}

#[test]
fn recording_rejects_reserved_duplicates_and_other_actions_before_dispatch() {
    let mut h = Host::new();
    h.keys("w o r d cmd-, cmd-f n e w space n o t e enter enter");
    h.binding(true, false, &["cmd-n"]);
    for key in [
        "p", "cmd-p", "cmd-q", "cmd-s", "cmd-w", "cmd-a", "f7", "cmd-,",
    ] {
        h.keys(key);
        h.binding(true, true, &["cmd-n"]);
        assert_eq!(h.text(), "word");
    }
    h.keys("escape");
    h.binding(false, false, &["cmd-n"]);
    h.keys("down enter cmd-n");
    h.binding(true, true, &["cmd-n"]);
    h.keys("ctrl-cmd-n");
    h.binding(false, false, &["cmd-n", "ctrl-cmd-n"]);
    h.keys("backspace");
    h.binding(false, false, &["cmd-n"]);
    h.keys("home backspace");
    h.binding(false, false, &[]);
    h.keys("enter ctrl-cmd-u");
    h.binding(false, false, &["ctrl-cmd-u"]);
    h.keys("escape escape");
    assert_eq!(h.text(), "word");
}

#[test]
fn retired_shortcut_preserves_other_overrides_and_releases_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "A.md", "moon");
    let saved = r#"{"capture-today":["cmd-b"],"bold":["cmd-shift-j"],"italic":["ctrl-cmd-u"]}"#;
    let file = put(dir.path(), "shortcuts.json", saved);
    let mut h = Host::restart(&root, &Store::at(dir.path()));
    h.open("A.md");
    h.update(|app, _, _| {
        assert!(
            !menus::bindings::SHORTCUTS
                .iter()
                .any(|shortcut| shortcut.id == "capture-today")
        );
        assert_eq!(
            app.chrome.bindings.label(&menus::Bold),
            menus::bindings::display("cmd-shift-j")
        );
    });
    h.keys("cmd-a cmd-shift-j");
    assert_eq!(h.text(), "**moon**");
    h.keys("cmd-z cmd-a ctrl-cmd-u");
    assert_eq!(h.text(), "*moon*");
    h.keys("cmd-z cmd-shift-p t o d a y");
    assert_eq!(h.settings_label(), Some("Open today's note"));
    h.keys("escape");
    assert_eq!(h.text(), "moon");
    assert_eq!(fs::read_to_string(file).unwrap(), saved);
}

#[test]
fn explicit_bindings_win_over_the_control_palette_aliases() {
    let mut h = Host::new();
    h.keys("cmd-, cmd-f b o l d enter enter ctrl-p down enter ctrl-shift-p");
    h.binding(false, false, &["ctrl-p", "ctrl-shift-p"]);
    h.keys("escape escape m o o n cmd-a ctrl-p");
    assert_eq!(h.text(), "**moon**");
    h.keys("cmd-z cmd-a ctrl-shift-p");
    assert_eq!(h.text(), "**moon**");
    h.keys("cmd-shift-p");
    assert_eq!(h.settings_label(), Some("Search files"));
    // Replacing Command-Shift-P must not take over Bold's Control-Shift-P.
    h.keys("escape cmd-, cmd-f s h o w space c o m m a n d s enter enter ctrl-cmd-u");
    h.binding(false, false, &["ctrl-cmd-u"]);
    h.keys("escape escape cmd-z cmd-a ctrl-shift-p");
    assert_eq!(h.text(), "**moon**");
    assert_eq!(h.settings_label(), None);
    h.keys("ctrl-cmd-u");
    assert_eq!(h.settings_label(), Some("Search files"));
}

#[test]
fn remapped_commands_work_without_reopening_the_window_and_update_help() {
    let mut h = Host::new();
    h.keys("cmd-, cmd-f s h o w space c o m m a n d s enter");
    h.binding(false, false, &["cmd-shift-p", "ctrl-shift-p"]);
    h.keys("backspace enter ctrl-cmd-p");
    h.binding(false, false, &["ctrl-cmd-p"]);
    h.keys("escape escape cmd-shift-p ctrl-shift-p");
    assert_eq!(h.settings_label(), None);
    h.keys("ctrl-cmd-p");
    assert_eq!(h.settings_label(), Some("Search files"));
    h.search_shortcuts();
    h.keys("s h o w space c o m m a n d s");
    assert_eq!(h.settings_label(), Some("Show commands"));
    h.update(|app, w, _| {
        let key = w
            .highest_precedence_binding_for_action(&menus::CommandMenu)
            .unwrap();
        assert_eq!(
            key.keystrokes()[0].unparse(OperatingSystem::Mac),
            "ctrl-cmd-p"
        );
        assert_eq!(
            key.keystrokes()[0]
                .display(OperatingSystem::Mac)
                .to_string(),
            app.chrome.bindings.label(&menus::CommandMenu)
        );
    });
    h.keys("escape ctrl-cmd-p n e w space t a b enter");
    h.update(|app, _, _| assert_eq!(app.tabs.order().count(), 2));
}

#[test]
fn corrupt_or_unwritable_shortcut_preferences_leave_the_installed_map_intact() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::at(dir.path());
    put(
        dir.path(),
        "shortcuts.json",
        r#"{"bold":["cmd-q"],"italic":["ctrl-cmd-v"]}"#,
    );
    let mut h = Host::new();
    h.update(|app, w, cx| {
        app.load_preferences(&store, w, cx);
        app.explorer.store = Store::at(&dir.path().join("shortcuts.json"));
    });
    h.keys("m o o n cmd-a cmd-i");
    assert_eq!(h.text(), "*moon*");
    h.keys("cmd-z cmd-a cmd-, cmd-f b o l d enter enter ctrl-cmd-u");
    h.binding(true, true, &["cmd-b"]);
    h.keys("escape escape escape cmd-b");
    assert_eq!(h.text(), "**moon**");
}

#[test]
fn command_aliases_remain_searchable_work_independently_and_stop_at_eight() {
    let mut h = Host::new();
    h.keys("cmd-, cmd-f b o l d enter down enter ctrl-cmd-u");
    h.binding(false, false, &["cmd-b", "ctrl-cmd-u"]);
    h.keys("escape escape m o o n cmd-a ctrl-cmd-u");
    assert_eq!(h.text(), "**moon**");
    h.keys("cmd-z cmd-a cmd-b");
    assert_eq!(h.text(), "**moon**");
    h.keys("cmd-z");
    h.search_shortcuts();
    h.keys("c t r l - c m d - u");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.keys("escape cmd-, cmd-f b o l d enter");
    for key in ["f9", "f10", "f11", "f12", "f13", "f14"] {
        h.keys(&format!("end up enter {key}"));
    }
    let full = [
        "cmd-b",
        "ctrl-cmd-u",
        "f9",
        "f10",
        "f11",
        "f12",
        "f13",
        "f14",
    ];
    h.binding(false, false, &full);
    h.keys("end up enter escape");
    h.binding(false, false, &full);
    h.keys("end enter");
    h.binding(false, false, &["cmd-b"]);
}

#[test]
fn settings_creation_folders_keep_the_outer_query_and_restore_the_old_location_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("preferences"));
    put(&root, "Journal/A.md", "moon");
    put(&root, "Calendar/B.md", "stars");
    let mut h = Host::restart(&root, &store);
    h.open("Journal/A.md");
    h.keys("cmd-, cmd-f d a i l y enter");
    h.update(|app, _, _| {
        assert_eq!(
            app.creation_rows_for_test().unwrap(),
            ["Workspace root", "Calendar", "Journal"]
        )
    });
    h.keys("j o u r n down enter");
    h.update(|app, _, cx| {
        assert_eq!(app.selected_command(cx).unwrap().1, "daily");
        assert_eq!(app.explorer.daily_directory, Path::new("Journal"));
        assert_eq!(
            app.creation_caption_for_test(CreationFolder::Daily),
            ("Journal", None)
        );
        app.explorer.store = Store::at(&root.join("Journal/A.md"));
    });
    h.keys("enter");
    h.keys("enter");
    h.update(|app, _, _| assert!(app.creation_rows_for_test().is_some()));
    h.keys("down c a l enter");
    h.update(|app, _, _| {
        assert!(app.creation_rows_for_test().is_some());
        assert_eq!(app.explorer.daily_directory, Path::new("Journal"));
    });
    h.keys("down enter");
    h.update(|app, _, _| {
        let (caption, message) = app.creation_caption_for_test(CreationFolder::Daily);
        assert!(
            message
                .unwrap()
                .contains("Your previous folder is still selected")
        );
        assert_eq!(caption, "Journal");
        assert_eq!(app.explorer.daily_directory, Path::new("Journal"));
    });
    h.keys("escape");
    assert_eq!(h.text(), "moon");
    h.keys("cmd-, left");
    h.update(|app, _, _| assert_eq!(app.dark, None));
    assert!(h.cx.has_pending_prompt());
}

#[test]
fn settings_folder_search_groups_pdf_notes_excludes_links_and_persists_independent_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Lab");
    let store = Store::at(&dir.path().join("preferences"));
    put(&root, "Study.pdf", "fixture");
    put(&root, "Study.pdf.notes/Research/Data.md", "moon");
    put(&root, "Other/Research/Data.md", "stars");
    put(&root, "Workspace root/Log.md", "real directory");
    put(&root, ".private/Hidden.md", "hidden");
    std::os::unix::fs::symlink(root.join("Other"), root.join("Shortcut")).unwrap();
    let mut h = Host::restart(&root, &store);
    h.keys("cmd-, cmd-f n e w space t a s k s enter");
    h.update(|app, _, _| {
        assert_eq!(
            app.creation_caption_for_test(CreationFolder::Task).0,
            "Tasks (folder unavailable)"
        );
        assert_eq!(
            app.creation_rows_for_test().unwrap(),
            [
                "Workspace root",
                "Other",
                "Other/Research",
                "Study.pdf.notes",
                "Study.pdf.notes/Research",
                "./Workspace root"
            ]
        );
    });
    h.keys("z z z enter");
    h.update(|app, _, _| assert!(app.creation_rows_for_test().unwrap().is_empty()));
    h.keys("cmd-a r e s space p d f space n o t e s");
    h.update(|app, _, _| {
        assert_eq!(
            app.creation_rows_for_test().unwrap(),
            ["Study.pdf.notes/Research"]
        )
    });
    h.keys("down enter");
    h.update(|app, _, _| {
        assert_eq!(
            app.creation_caption_for_test(CreationFolder::Task),
            ("Study.pdf.notes/Research (PDF notes)", None)
        );
        assert_eq!(app.explorer.daily_directory, Path::new(""));
    });
    h.keys("enter");
    h.keys("t o p space l e v e l escape");
    h.update(|app, _, cx| {
        assert!(app.creation_rows_for_test().is_none());
        assert_eq!(app.selected_command(cx).unwrap().1, "new tasks");
    });
    h.keys("cmd-a d a i l y enter");
    h.keys("up enter");
    h.keys("escape");
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| {
        assert_eq!(app.explorer.daily_directory, Path::new("Workspace root"));
        assert_eq!(
            app.explorer.task_directory,
            Path::new("Study.pdf.notes/Research")
        );
    });
    h.keys("cmd-, cmd-f n e w space t a s k s enter");
    h.keys("l e v e l space t o p down enter");
    h.keys("escape");
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| assert_eq!(app.explorer.task_directory, Path::new("")));
    assert!(!root.join("Tasks").exists());
}

#[test]
fn settings_folder_selection_rechecks_the_directory_shown_by_the_menu() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "Lab/A.md", "original");
    let mut h = Host::restart(&root, &Store::at(&dir.path().join("preferences")));
    h.keys("cmd-, cmd-f d a i l y enter");
    h.keys("l a b down");
    fs::rename(root.join("Lab"), dir.path().join("old")).unwrap();
    put(&root, "Lab/B.md", "replacement");
    h.keys("enter");
    h.update(|app, _, _| {
        assert_eq!(app.explorer.daily_directory, Path::new(""));
        let (caption, notice) = app.creation_caption_for_test(CreationFolder::Daily);
        assert_eq!(caption, "Workspace root");
        assert!(notice.unwrap().contains("folder changed"));
    });
    h.keys("enter");
    h.keys("l a b down enter");
    h.update(|app, _, _| assert_eq!(app.explorer.daily_directory, Path::new("Lab")));
}

#[test]
fn settings_search_finds_controls_by_section_vocabulary() {
    let mut h = Host::new();
    for (keys, title) in [
        ("p a n e l s", "Sidebar placement"),
        ("s e r v e r", "Agent access"),
        ("s y s t e m space o n e", "Use local Kev"),
        ("a g e n t space t a s k", "Agent access"),
        ("p r o j e c t s", "Open tasks in"),
    ] {
        h.keys("cmd-,");
        h.keys(keys);
        assert_eq!(h.settings_label(), Some(title));
        h.keys("escape");
        assert!(!h.cx.has_pending_prompt());
    }
}

#[test]
fn agent_permissions_describe_the_selected_mode_without_starting_a_server() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Research");
    put(&root, "A.md", "Field notes");
    let mut h = Host::restart(&root, &Store::at(&dir.path().join("device")));
    h.update(|app, w, cx| app.show_agent_settings(w, cx));
    h.draw();
    h.update(|app, _, cx| {
        let (label, _, detail, _, enabled) = app.selected_command_details(cx).unwrap();
        assert_eq!(label, "Agent access");
        assert!(enabled && detail.contains("Research"));
        assert_eq!(app.agent_mode(), 0);
    });
    for (keys, mode, description) in [
        ("down", 0, "Read and edit tasks"),
        ("right", 1, "Read notes and tasks"),
        ("right", 2, "Read and edit notes and tasks"),
        ("enter", 0, "Read and edit tasks"),
        ("left", 2, "Read and edit notes and tasks"),
    ] {
        h.keys(keys);
        h.update(|app, _, cx| {
            let (label, _, detail, _, enabled) = app.selected_command_details(cx).unwrap();
            assert_eq!(label, "Permissions");
            assert!(enabled && detail.contains(description), "{detail}");
            assert_eq!(app.agent_mode(), mode);
            assert!(!app.agent_enabled());
        });
        assert!(!h.cx.has_pending_prompt());
    }
    h.keys("down");
    assert_eq!(h.settings_label(), Some("Codex"));
    h.keys("down");
    assert_eq!(h.settings_label(), Some("Manual setup"));
    h.keys("right enter");
    h.update(|app, _, cx| {
        let (_, _, detail, _, enabled) = app.selected_command_details(cx).unwrap();
        assert!(!enabled && detail.contains("Turn on Agent access"));
        assert!(!app.agent_enabled());
    });
    h.keys("down");
    assert_eq!(h.settings_label(), Some("Agent access"));
    assert!(!h.cx.has_pending_prompt());
}

#[test]
fn every_editable_default_keeps_its_native_menu_identity_and_duplicates_are_rejected() {
    use menus::bindings::{Bindings, SHORTCUTS};
    let mut h = Host::new();
    h.update(|app, _, cx| {
        let mut keys = Bindings::default();
        for entry in SHORTCUTS {
            let default = keys.values(entry).to_owned();
            match entry.id {
                "search-files" => assert_eq!(default, ["cmd-p", "ctrl-p"]),
                "action-menu" => assert_eq!(default, ["cmd-shift-p", "ctrl-shift-p"]),
                "shortcut-help" => assert_eq!(default, ["cmd-/", "cmd-shift-/"]),
                "reopen-last-closed-tab" => assert_eq!(default, ["cmd-shift-t", "alt-cmd-shift-t"]),
                "zoom-in" => assert_eq!(default.len(), 3),
                "show-backlinks" | "review-daily-notes" | "extract-selection" => {
                    assert!(default.is_empty(), "{}", entry.id)
                }
                _ => assert_eq!(default.len(), 1, "{}", entry.id),
            }
            assert_eq!(
                keys.effective_values(entry).next(),
                default.first(),
                "{}",
                entry.id
            );
            keys.replace(entry, Some(default), &app.explorer.store, cx)
                .unwrap();
            keys.replace(entry, None, &app.explorer.store, cx).unwrap();
        }
        let item = &SHORTCUTS[0];
        let before = keys.values(item).to_owned();
        for invalid in [
            "cmd-q",
            "cmd-s",
            "ctrl-alt-delete",
            "cmd-n cmd-p",
            "f25",
            "f2",
            "x",
            "shift-u",
            "ctrl-",
            "cmd-tab",
            "cmd-shift--",
            "super-q",
            "cmd-cmd-q",
            "cmd-foo",
            "cmd-shift-escape",
        ] {
            assert!(
                keys.replace(item, Some(vec![invalid.into()]), &app.explorer.store, cx)
                    .is_err(),
                "{invalid}"
            );
            assert_eq!(keys.values(item), before);
        }
        assert!(
            keys.replace(
                item,
                Some((9..18).map(|i| format!("f{i}")).collect()),
                &app.explorer.store,
                cx
            )
            .is_err()
        );
        assert_eq!(keys.values(item), before);
    });
}

#[test]
fn the_folder_picker_accepts_a_system_path_alias_but_rejects_redirects_inside_the_root() {
    let dir = tempfile::tempdir().unwrap();
    let outer = dir.path().join("real");
    let root = outer.join("notes");
    put(&root, "Days/A.md", "a");
    put(&root, ".hidden/A.md", "a");
    let alias = dir.path().join("alias");
    std::os::unix::fs::symlink(&outer, &alias).unwrap();
    std::os::unix::fs::symlink(root.join("Days"), root.join("Link")).unwrap();
    let folder = Folder::open(&root).unwrap();
    let presented = alias.join("notes");
    assert_eq!(folder.picked_directory(&presented), Some(Path::new("")));
    assert_eq!(
        folder.picked_directory(&presented.join("Days")),
        Some(Path::new("Days"))
    );
    for rejected in [
        outer,
        presented.join("Link"),
        presented.join(".hidden"),
        presented.join("Days/.."),
        presented.join("Days/A.md"),
    ] {
        assert!(folder.picked_directory(&rejected).is_none());
    }
}

#[test]
fn forgetting_one_recent_does_not_arm_its_neighbour_for_deletion_or_opening() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("First");
    let second = dir.path().join("Second");
    let current = dir.path().join("Current");
    for folder in [&first, &second, &current] {
        put(folder, "A.md", "draft");
    }
    let mut h = Host::restart(&first, &Store::at(&dir.path().join("preferences")));
    h.switch_to(Some(&second));
    h.switch_to(Some(&current));
    h.keys("cmd-, alt-down alt-down alt-down alt-down end");
    assert_eq!(h.settings_label(), Some("Open recent workspace"));
    h.keys("cmd-backspace cmd-backspace enter");
    h.update(|app, _, _| {
        assert!(app.chrome.sheet_open());
        assert_eq!(
            app.explorer.root(),
            Some(current.canonicalize().unwrap().as_path())
        );
        let mut roots = app.explorer.previous_roots();
        assert_eq!(roots.next().unwrap().path, second.canonicalize().unwrap());
        assert!(roots.next().is_none());
    });
    h.keys("end enter");
    h.update(|app, _, _| {
        assert_eq!(
            app.explorer.root(),
            Some(second.canonicalize().unwrap().as_path())
        )
    });
    assert!(first.join("A.md").is_file() && second.join("A.md").is_file());
}

#[test]
fn creation_folder_commands_open_the_same_search_and_restore_the_workspace_row() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Lab");
    let store = Store::at(&dir.path().join("preferences"));
    put(&root, "Notes/Journal/Today.md", "Start");
    put(&root, "Projects/Task.md", "Plan");
    let mut h = Host::restart(&root, &store);
    h.open("Notes/Journal/Today.md");
    h.keys("cmd-end x");
    h.keys("cmd-shift-p d a i l y space n o t e s space f o l d e r enter");
    h.keys("j o u r");
    h.update(|app, _, _| {
        assert_eq!(app.creation_rows_for_test().unwrap(), ["Notes/Journal"]);
        assert_eq!(app.explorer.daily_directory, Path::new(""));
    });
    h.keys("down enter");
    assert_eq!(h.settings_label(), Some("Daily notes"));
    h.keys("escape");
    assert_eq!(h.text(), "Startx");
    h.update(|_, w, cx| w.dispatch_action(Box::new(menus::TaskFolder), cx));
    h.draw();
    h.keys("p r o j");
    h.update(|app, _, _| {
        assert_eq!(app.creation_rows_for_test().unwrap(), ["Projects"]);
        assert_eq!(app.explorer.daily_directory, Path::new("Notes/Journal"));
        assert_eq!(app.explorer.task_directory, Path::new("Tasks"));
    });
    h.keys("escape");
    assert_eq!(h.settings_label(), Some("New tasks"));
    // Navigation must wait for the fresh background walk. A Return before
    // the rows arrive must never reuse the previous popover’s selection.
    h.keys("enter p r o j");
    h.update(|app, _, _| {
        assert_eq!(app.creation_rows_for_test().unwrap(), ["Projects"]);
        assert_eq!(app.explorer.task_directory, Path::new("Tasks"));
    });
    h.keys("down enter");
    assert_eq!(h.settings_label(), Some("New tasks"));
    h.keys("escape");
    h.update(|app, w, cx| {
        assert_eq!(app.explorer.task_directory, Path::new("Projects"));
        assert!(app.editor.read(cx).has_focus(w));
    });
    assert_eq!(h.text(), "Startx");
    assert!(!h.cx.has_pending_prompt());
}

#[test]
fn settings_search_targets_live_controls_and_clears_back_to_the_selected_section() {
    let mut h = Host::new();
    h.keys("a b c cmd-, alt-down alt-down");
    assert_eq!(h.settings_label(), Some("Apple Calendar"));
    h.keys("z o o m");
    assert_eq!(h.settings_label(), Some("Zoom"));
    h.keys("down");
    assert_eq!(h.settings_label(), Some("macOS window controls"));
    h.update(|app, _, cx| app.refresh_provider_settings(cx));
    assert_eq!(h.settings_label(), Some("macOS window controls"));
    h.keys("down");
    assert!(matches!(
        h.settings_label(),
        Some("Zoom in" | "Zoom out" | "Reset zoom")
    ));
    h.keys("cmd-a r e m i n d e r s");
    assert_eq!(h.settings_label(), Some("Apple Reminders"));
    h.keys("cmd-a x x x enter");
    assert!(h.settings_label().is_none());
    assert!(!h.cx.has_pending_prompt());
    h.keys("cmd-a backspace");
    assert_eq!(h.settings_label(), Some("Apple Calendar"));
    h.update(|app, _, _| {
        assert!(app.integrations_open());
        assert!(!app.tasks.linked_reminders && !app.calendar.enabled());
        assert_eq!(app.dark, None);
    });
    h.keys("escape");
    assert_eq!(h.text(), "abc");
}

#[test]
fn clearing_provider_search_restores_the_original_shortcuts_filter_and_navigation() {
    let mut h = Host::new();
    h.keys("cmd-, alt-down b o l d");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.keys("cmd-f c a l e n d a r");
    h.update(|app, w, cx| {
        app.show_provider_settings("Integrations", "Apple Calendar", w, cx);
        assert!(app.integrations_open());
        app.refresh_provider_settings(cx);
        assert_eq!(app.selected_command(cx).unwrap().1, "calendar");
        assert!(!app.calendar.enabled());
    });
    h.keys("cmd-a backspace");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.update(|app, _, _| assert!(!app.integrations_open()));
    h.keys("alt-up");
    assert_eq!(h.settings_label(), Some("Theme"));
    h.keys("escape");
}

#[test]
fn settings_find_selects_the_query_without_switching_modes() {
    let mut h = Host::new();
    h.keys("x cmd-, t h e m e");
    assert_eq!(h.settings_label(), Some("Theme"));
    h.keys("cmd-f cmd-f");
    assert_eq!(h.settings_label(), Some("Theme"));
    h.update(|app, _, cx| assert_eq!(app.selected_command(cx).unwrap().1, "theme"));
    h.keys("b o l d");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.keys("enter");
    h.binding(false, false, &["cmd-b"]);
    h.keys("escape");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.keys("cmd-f m o d + i");
    assert_eq!(h.settings_label(), Some("Italic"));
    h.keys("escape y");
    assert_eq!(h.text(), "xy");
}

#[test]
fn settings_shortcuts_filter_independently_and_record_without_a_second_dialog() {
    let mut h = Host::new();
    h.keys("a b c cmd-, alt-down f o r m a t t i n g");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.keys("down");
    assert_eq!(h.settings_label(), Some("Italic"));
    h.keys("cmd-a m o d + s l a s h");
    assert_eq!(h.settings_label(), Some("Show keyboard shortcuts"));
    h.keys("cmd-a m o d + m i n u s");
    assert_eq!(h.settings_label(), Some("Zoom out"));
    h.keys("cmd-a m o d + b");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.keys("cmd-f t h e m e");
    assert_eq!(h.settings_label(), Some("Theme"));
    h.keys("cmd-a backspace cmd-f");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.keys("enter cmd-w");
    h.binding(true, true, &["cmd-b"]);
    h.keys("tab");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.update(|app, _, _| assert!(app.binding_state().is_none()));
    h.keys("enter escape");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.keys("enter ctrl-cmd-u");
    assert_eq!(h.settings_label(), None);
    h.keys("cmd-a u n m a t c h e d enter");
    assert!(h.settings_label().is_none());
    h.keys("cmd-a b o l d");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.keys("escape cmd-a ctrl-cmd-u");
    assert_eq!(h.text(), "**abc**");
}

#[test]
fn settings_shortcuts_add_remove_unassign_reset_and_preserve_installed_keys_on_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.store = Store::at(dir.path()));
    h.keys("m o o n cmd-, alt-down b o l d tab tab tab enter");
    h.binding(true, false, &["cmd-b"]);
    h.keys("ctrl-cmd-u");
    let file = dir.path().join("shortcuts.json");
    let saved =
        || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved()["bold"], serde_json::json!(["cmd-b", "ctrl-cmd-u"]));
    // Focus returns to Add. Shift-Tab reaches the new key's Remove button.
    h.keys("shift-tab enter");
    assert_eq!(saved()["bold"], serde_json::json!(["cmd-b"]));
    h.keys("tab enter");
    assert_eq!(saved()["bold"], serde_json::json!([]));
    h.keys("escape cmd-, alt-down u n a s s i g n e d");
    assert_eq!(h.settings_label(), Some("Bold"));
    h.keys("enter ctrl-cmd-u");
    // Bold leaves the filtered list. The new actions with no default
    // shortcut remain available to assign.
    assert!(matches!(
        h.settings_label(),
        Some("Show backlinks" | "Review daily notes" | "Extract selection to note")
    ));
    assert_eq!(saved()["bold"], serde_json::json!(["ctrl-cmd-u"]));
    h.keys("cmd-a b o l d tab");
    h.update(|app, _, _| app.explorer.store = Store::at(&file));
    h.keys("enter");
    assert_eq!(saved()["bold"], serde_json::json!(["ctrl-cmd-u"]));
    h.keys("escape cmd-a ctrl-cmd-u");
    assert_eq!(h.text(), "**moon**");
    h.update(|app, _, _| app.explorer.store = Store::at(dir.path()));
    h.keys("cmd-z cmd-, alt-down i t a l i c enter ctrl-cmd-j");
    assert_eq!(saved()["italic"], serde_json::json!(["ctrl-cmd-j"]));
    h.keys("shift-tab enter");
    assert_eq!(saved(), serde_json::json!({}));
    h.keys("escape cmd-a cmd-b");
    assert_eq!(h.text(), "**moon**");
}

#[test]
fn settings_shortcuts_abandon_recording_on_window_deactivation() {
    let mut h = Host::new();
    h.update(|_, w, _| w.activate_window());
    h.draw();
    h.keys("cmd-, alt-down b o l d enter");
    h.binding(true, false, &["cmd-b"]);
    let other =
        h.cx.open_window(size(px(420.), px(320.)), |_, _| gpui::Empty);
    other
        .update(&mut h.cx, |_, w, _| w.activate_window())
        .unwrap();
    h.draw();
    h.update(|app, w, _| {
        assert!(!w.is_window_active());
        assert!(app.binding_state().is_none());
        w.activate_window();
    });
    h.keys("escape n o t e");
    assert_eq!(h.text(), "note");
}

#[test]
fn suggestions_are_independent_device_preferences_and_kev_requires_opt_in() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    put(&root, "A.md", "Field notes");
    let store = Store::at(&dir.path().join("device"));
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.update(|app, _, _| {
        assert!(app.decisions.tags && app.decisions.selection && !app.decisions.kev);
    });
    h.keys("cmd-, s u g g e s t e d space t a g s enter escape");
    h.update(|app, _, _| {
        assert!(!app.decisions.tags && app.decisions.selection && !app.decisions.kev);
    });
    h.keys("cmd-, s e l e c t i o n space a c t i o n s enter escape");
    h.keys("cmd-, k e v");
    assert_eq!(h.settings_label(), Some("Use local Kev"));
    h.keys("space s e r v e r enter");
    h.answer("Cancel");
    h.update(|app, _, _| assert!(!app.decisions.kev && !app.decisions.server));
    h.keys("enter");
    h.answer("Connect");
    h.keys("escape");
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| {
        assert!(!app.decisions.selection && !app.decisions.tags && app.decisions.kev);
        assert!(app.decisions.server);
    });
    h.keys("cmd-, k e v space s e r v e r enter escape");
    h.update(|app, _, _| assert!(!app.decisions.kev && !app.decisions.server));
    assert_eq!(
        fs::read_to_string(root.join("A.md")).unwrap(),
        "Field notes"
    );
}

#[test]
fn kev_removal_and_reinstall_require_confirmation_and_a_current_settings_page() {
    use crate::standalone::decisions::Installation;
    let mut h = Host::new();
    h.update(|app, _, _| app.kev_setup.installation = Installation::Current);
    h.keys("cmd-, r e m o v e space k e v enter");
    assert_eq!(
        h.cx.pending_prompt().unwrap().0,
        "Remove Kev from this Mac?"
    );
    h.answer("Cancel");
    h.update(|app, _, _| {
        assert_eq!(app.kev_setup.installation, Installation::Current);
        assert!(app.kev_setup.progress.is_none());
    });
    if crate::standalone::decisions::supported() {
        h.keys("cmd-f r e i n s t a l l space k e v enter");
        assert_eq!(h.cx.pending_prompt().unwrap().0, "Reinstall Kev?");
        h.answer("Cancel");
    }
    h.keys("cmd-f r e m o v e space k e v enter");
    // A changed installation invalidates a response to an old prompt.
    h.update(|app, _, _| app.kev_setup.installation = Installation::Missing);
    h.answer("Remove");
    h.update(|app, _, _| {
        assert!(app.kev_setup.progress.is_none() && app.kev_setup.error.is_none());
        assert!(!app.decisions.kev && !app.decisions.server);
    });
}

#[test]
fn kev_settings_keep_recovery_and_progress_visible_without_a_device_folder() {
    use crate::standalone::decisions::{self, Progress, Setup};
    if !decisions::supported() {
        return;
    }
    let mut h = Host::new();
    // A default Setup has no storage location. No operation can touch a
    // real installation or launch a download from this virtual window.
    h.update(|app, _, _| app.kev_setup = Setup::default());
    h.keys("cmd-, d o w n l o a d space k e v");
    assert_eq!(h.settings_label(), Some("Use local Kev"));
    h.update(|app, _, _| assert!(app.kev_setup.error.is_none()));
    h.keys("enter");
    h.update(|app, _, _| {
        assert!(app.kev_setup.error.is_some());
        assert!(!app.decisions.kev && !app.decisions.server);
    });
    h.keys("home");
    assert_eq!(h.settings_label(), Some("Selection actions"));
    h.update(|app, _, cx| {
        app.kev_setup.error = None;
        app.kev_setup.progress = Some(Progress {
            message: "Starting Kev…".into(),
            fraction: None,
            cancellable: false,
        });
        app.refresh_provider_settings(cx);
    });
    h.keys("end enter");
    h.update(|app, _, _| {
        assert!(app.kev_setup.progress.is_some());
        assert!(!app.decisions.kev && !app.decisions.server);
    });
    h.keys("escape cmd-, k e v");
    assert_eq!(h.settings_label(), Some("Use local Kev"));
    assert!(!h.cx.has_pending_prompt());
}
