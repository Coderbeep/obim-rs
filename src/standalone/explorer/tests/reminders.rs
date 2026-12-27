use super::super::Store;
use super::*;

const NOTE: &str = "---\ntype: task\ntask-project: Lab\n---\nObserve\n";

fn workspace(dir: &Path) -> Host {
    let store = Store::at(&dir.join("state"));
    let root = dir.join("workspace");
    put(&root, "A.md", NOTE);
    put(&root, "B.md", NOTE);
    put(&root, "Other.md", "Private");
    let mut host = Host::new();
    host.update(|app, w, cx| {
        app.explorer.configure(store.clone(), &store.layout());
        app.explorer.live = false;
        app.choose_folder(root, w, cx);
    });
    host.draw();
    host
}

#[test]
fn connect_is_explicit_and_paused_status_is_scoped_to_the_active_task() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = workspace(dir.path());
    host.open("A.md");
    host.update(|app, _, cx| assert!(app.reminder_status(cx).is_none()));
    for keys in [
        "cmd-, cmd-f r e m i n d e r s enter",
        "cmd-shift-p r e m i n d e r s enter",
    ] {
        host.keys(keys);
        assert_eq!(host.cx.pending_prompt().unwrap().0, "Apple Reminders");
        host.answer("Cancel");
        host.update(|app, _, cx| {
            assert!(app.reminder_status(cx).is_none());
            assert!(!app.tasks.linked_reminders);
        });
        if host.update(|app, _, _| app.chrome.sheet_open()) {
            host.keys("escape");
        }
    }
    host.update(|app, w, cx| {
        assert!(app.reminder_status(cx).is_none());
        app.reminder_fixture(false, w, cx);
        assert!(app.tasks.linked_reminders);
        assert!(app.reminder_status(cx).unwrap().0.contains("paused"));
    });
    host.open("Other.md");
    host.update(|app, _, cx| assert!(app.reminder_status(cx).is_none()));
    host.open("A.md");
    host.update(|app, w, cx| app.show_reminder_settings(w, cx));
    host.draw();
    let label = |host: &mut Host| host.update(|app, _, cx| app.selected_command(cx).unwrap().0);
    assert_eq!(label(&mut host), "Apple Reminders");
    host.keys("enter");
    assert_eq!(host.cx.pending_prompt().unwrap().0, "Enable two-way sync?");
    host.answer("Cancel");
    host.keys("down");
    assert_eq!(label(&mut host), "Sync notes");
    host.update(|app, _, cx| {
        let detail = app.selected_command_details(cx).unwrap().2;
        assert!(detail.contains("when sync resumes"), "{detail}");
    });
    host.keys("enter");
    host.update(|app, _, _| assert!(!app.reminder_notes_enabled()));
    host.keys("enter");
    assert_eq!(host.cx.pending_prompt().unwrap().0, "Sync task notes?");
    host.answer("Cancel");
    host.update(|app, _, _| assert!(!app.reminder_notes_enabled()));
    host.keys("down");
    assert_eq!(label(&mut host), "Disconnect workspace…");
    host.keys("enter");
    host.answer("Disconnect");
    host.keys("escape");
    host.update(|app, _, cx| {
        assert!(!app.tasks.linked_reminders);
        assert!(app.reminder_status(cx).is_none());
    });
    assert_eq!(host.text(), NOTE);
}

#[test]
fn list_selection_and_creation_return_to_the_same_settings_search_with_sync_off() {
    for (name_keys, expected) in [
        (None, "Research"),
        (Some("enter"), "Obim"),
        (Some("shift-f i e l d enter"), "Field"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut host = workspace(dir.path());
        host.open("A.md");
        host.update(|app, _, _| app.use_reminder_setup_fixture());
        host.keys("cmd-, cmd-f r e m i n d e r s enter");
        let parent = host.update(|app, _, _| app.provider_settings_id().unwrap());
        host.answer("Connect Reminders");
        host.update(|app, _, cx| {
            assert_eq!(app.selected_command(cx).unwrap().0, "Choose list");
            assert!(!app.tasks.linked_reminders);
        });
        if let Some(keys) = name_keys {
            host.keys("c r e a t e enter");
            host.update(|app, _, cx| {
                let (action, text, _) = app.selected_command(cx).unwrap();
                assert_eq!((action, text.as_str()), ("Create list", "Obim"));
            });
            host.keys(keys);
        } else {
            host.keys("r e s enter");
        }
        assert!(host.cx.pending_prompt().is_none());
        host.update(|app, _, cx| {
            assert_eq!(app.provider_settings_id(), Some(parent));
            let (label, query, _) = app.selected_command(cx).unwrap();
            assert_eq!((label, query.as_str()), ("Apple Reminders", "reminders"));
            let (_, group, detail, _, _) = app.selected_command_details(cx).unwrap();
            assert_eq!(group, "Integrations");
            assert!(
                detail.contains(expected)
                    && detail.contains("workspace")
                    && detail.contains("Paused"),
                "{detail}"
            );
            assert!(app.tasks.linked_reminders && !app.reminders.enabled());
            assert!(app.reminder_status(cx).unwrap().0.contains("paused"));
        });
        host.keys("escape");
        assert_eq!(host.text(), NOTE);
    }
}

#[test]
fn unreadable_connection_offers_local_reload_without_reconnecting_or_overwriting_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = workspace(dir.path());
    host.open("A.md");
    host.update(|app, w, cx| app.reminder_fixture(false, w, cx));
    let path = dir.path().join("state/reminders-connections.json");
    let saved = fs::read(&path).unwrap();
    fs::write(&path, "invalid").unwrap();
    host.update(|app, w, cx| {
        app.bind_reminders(w, cx);
        let (detail, attention, _) = app.reminder_status(cx).unwrap();
        assert!(attention && detail.contains("needs review"), "{detail}");
        assert!(!app.tasks.linked_reminders);
        app.show_reminder_settings(w, cx);
    });
    host.draw();
    assert!(host.cx.pending_prompt().is_none());
    host.update(|app, _, cx| {
        assert_eq!(
            app.selected_command(cx).unwrap().0,
            "Retry loading Apple Reminders"
        );
    });
    assert_eq!(fs::read_to_string(&path).unwrap(), "invalid");
    fs::write(&path, &saved).unwrap();
    host.keys("enter");
    assert!(host.cx.pending_prompt().is_none());
    host.update(|app, _, cx| {
        let (detail, attention, _) = app.reminder_status(cx).unwrap();
        assert!(!attention && detail.contains("paused"), "{detail}");
        assert!(app.tasks.linked_reminders);
        assert_eq!(app.selected_command(cx).unwrap().0, "Apple Reminders");
    });
    assert_eq!(fs::read(&path).unwrap(), saved);
    host.keys("escape");
    assert_eq!(host.text(), NOTE);
}

#[test]
fn list_picker_distinguishes_accounts_validates_titles_and_preserves_a_cancelled_search() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = workspace(dir.path());
    host.open("A.md");
    host.update(|app, w, cx| app.preview_reminder_picker(w, cx));
    host.draw();
    let selected = |h: &mut Host| h.update(|app, _, cx| app.selected_command_details(cx).unwrap());
    assert!(selected(&mut host).2.contains("On My Mac"));
    host.keys("w o r k space s h a r e d enter");
    let row = selected(&mut host);
    assert!(!row.4 && row.2.contains("Read-only") && row.2.contains("Work"));
    assert!(!host.cx.has_pending_prompt());
    host.update(|app, _, _| assert!(!app.tasks.linked_reminders));
    host.keys("cmd-a w o r k space o b s");
    assert!(selected(&mut host).2.contains("Work"));
    host.keys("cmd-a c r e a t e space w o r k enter");
    assert_eq!(selected(&mut host).0, "Create list");
    assert!(selected(&mut host).4);
    host.keys("space space enter");
    assert!(!selected(&mut host).4);
    host.keys("cmd-a shift-s h a r e d space p r o j e c t s enter");
    assert!(selected(&mut host).2.contains("already exists"));
    assert!(!selected(&mut host).4);
    host.keys("cmd-a shift-o b s e r v i n g space enter");
    assert!(selected(&mut host).2.contains("already exists"));
    assert!(!selected(&mut host).4);
    // At the same UTF-16 boundary as the desktop bridge, the name fits
    // exactly. Adding a single ASCII letter must disable creation.
    host.cx
        .update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("🌙".repeat(2048))));
    host.keys("cmd-a cmd-v");
    assert!(selected(&mut host).4);
    host.keys("x enter");
    assert!(!selected(&mut host).4);
    assert!(selected(&mut host).2.contains("4,096"));
    // The title exists on the other account only.
    host.keys("cmd-a shift-t e l e s c o p e");
    assert!(selected(&mut host).4);
    host.keys("escape");
    let row = host.update(|app, _, cx| app.selected_command(cx).unwrap());
    assert_eq!(row.1, "create work");
    host.keys("enter");
    let row = host.update(|app, _, cx| app.selected_command(cx).unwrap());
    assert_eq!((row.0, row.1.as_str()), ("Create list", "Telescope"));
    host.keys("e");
    assert_eq!(
        host.update(|app, _, cx| app.selected_command(cx).unwrap().1),
        "e"
    );
    host.keys("escape escape");
    host.update(|app, w, cx| {
        assert!(!app.chrome.sheet_open());
        assert!(!app.tasks.linked_reminders);
        assert!(app.editor.read(cx).has_focus(w));
    });
    assert!(host.cx.pending_prompt().is_none());
    assert_eq!(host.text(), NOTE);
}

#[test]
fn sync_publishes_to_all_clean_views_protects_dirty_drafts_and_honors_the_task_directory() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = workspace(dir.path());
    host.open("B.md");
    host.keys("cmd-end x cmd-t");
    host.open("A.md");
    host.keys("cmd-\\");
    host.update(|app, w, cx| {
        app.explorer.task_directory = "Planning/Actions".into();
        app.reminder_fixture(true, w, cx);
    });
    host.draw();
    let root = dir.path().join("workspace");
    let clean = fs::read_to_string(root.join("A.md")).unwrap();
    let detail = host.update(|app, _, cx| app.reminder_status(cx).map(|s| s.0));
    assert!(clean.contains("reminders-id:"), "{detail:?}");
    assert_eq!(clean, host.text());
    assert_eq!(fs::read_to_string(root.join("B.md")).unwrap(), NOTE);
    assert!(root.join("Planning/Actions/From Apple.md").exists());
    host.update(|app, _, cx| {
        assert!(!app.busy);
        let (detail, attention, _) = app.reminder_status(cx).unwrap();
        assert!(!attention && detail.contains("draft"), "{detail}");
        let mut count = 0;
        for id in app.doc_views(app.editor.entity_id()) {
            assert_eq!(app.tab_editor(id).read(cx).input.text(), clean);
            count += 1;
        }
        assert_eq!(count, 2);
        let id = app.open_note_id(Path::new("B.md")).unwrap();
        assert_eq!(app.tab_editor(id).read(cx).input.text(), format!("{NOTE}x"));
    });
}

#[test]
fn undoing_an_unsaved_edit_resumes_sync_without_a_save_or_a_provider_notification() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = workspace(dir.path());
    host.open("B.md");
    host.update(|app, _, _| app.autosave.enabled = false);
    host.keys("cmd-end x");
    host.update(|app, w, cx| app.reminder_fixture(true, w, cx));
    host.draw();
    let path = dir.path().join("workspace/B.md");
    let advance = |host: &mut Host, millis| {
        host.cx
            .dispatcher
            .advance_clock(std::time::Duration::from_millis(millis));
        host.draw();
    };
    // Allow any follow-up for the unblocked tasks to finish first.
    advance(&mut host, 1500);
    advance(&mut host, 2500);
    assert_eq!(host.text(), format!("{NOTE}x"));
    assert_eq!(fs::read_to_string(&path).unwrap(), NOTE);
    host.keys("cmd-z");
    assert_eq!(host.text(), NOTE);
    advance(&mut host, 999);
    assert_eq!(fs::read_to_string(&path).unwrap(), NOTE);
    advance(&mut host, 1);
    let paired = fs::read_to_string(&path).unwrap();
    assert!(paired.contains("reminders-id:"), "{paired}");
    assert_eq!(host.text(), paired);
}

#[test]
fn files_rename_immediately_moves_the_saved_pair_before_the_background_pass() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = workspace(dir.path());
    host.open("A.md");
    host.update(|app, w, cx| app.reminder_fixture(true, w, cx));
    host.draw();
    assert!(host.text().contains("reminders-id:"));
    host.keys("ctrl-cmd-e f2");
    host.keys("l e n s enter");
    assert_eq!(host.current().unwrap(), Path::new("lens.md"));
    let stored = dir.path().join("state/reminders-connections.json");
    let records: serde_json::Value = serde_json::from_slice(&fs::read(stored).unwrap()).unwrap();
    let pairs = records["folders"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap()["pairs"]
        .as_object()
        .unwrap();
    assert!(pairs.values().any(|pair| pair["path"] == "lens.md"));
    assert!(!pairs.values().any(|pair| pair["path"] == "A.md"));
}

#[test]
fn reusing_a_paused_desktop_checkpoint_is_optional_and_cancelling_preserves_both_stores() {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("workspace");
    put(&root, "A.md", NOTE);
    let root = root.canonicalize().unwrap();
    let store = Store::at(&temp.path().join("Obim Editor/Explorer"));
    let data = temp.path().join("obim/apple-reminders");
    let key = format!("{:x}", Sha256::digest(root.to_str().unwrap().as_bytes()));
    let record = json!({"version":3,"connection":{"sourceId":"account","calendarId":"list"},
        "engine":{"version":2,"enabled":false,"syncNotes":false,"sourceId":"account","links":{},
            "mappings":[{"project":"Inbox","calendarId":"obim-section:list:"}]}});
    let owners = json!({"version":1,"lists":[{"sourceId":"account","calendarId":"list","workspacePath":root}]});
    let checkpoint = put(&data, &format!("{key}.sections.json"), &record.to_string());
    put(&data, "list-owners.json", &owners.to_string());
    let mut host = Host::new();
    host.update(|app, w, cx| {
        app.explorer.configure(store.clone(), &store.layout());
        app.explorer.live = false;
        app.choose_folder(root, w, cx);
    });
    host.draw();
    host.open("A.md");
    host.update(|app, _, _| app.use_reminder_setup_fixture());
    for answer in ["Cancel", "Use pairings"] {
        host.keys("cmd-, cmd-f r e m i n d e r s enter");
        host.answer("Connect Reminders");
        host.keys("r e s enter");
        assert_eq!(
            host.cx.pending_prompt().unwrap().0,
            "Connect with existing pairings?"
        );
        host.answer(answer);
        assert_eq!(fs::read_to_string(&checkpoint).unwrap(), record.to_string());
        assert_eq!(host.text(), NOTE);
        host.update(|app, _, _| {
            assert_eq!(app.tasks.linked_reminders, answer == "Use pairings");
            assert!(!app.reminders.enabled());
            if app.tasks.linked_reminders {
                assert!(!app.reminder_notes_enabled());
            }
        });
        if answer == "Cancel" {
            assert!(
                !temp
                    .path()
                    .join("Obim Editor/Explorer/reminders-connections.json")
                    .exists()
            );
            if host.update(|app, _, _| app.chrome.sheet_open()) {
                host.keys("escape");
            }
        }
    }
}
