//! Exercise compact and regular Settings with an in-memory connection.
//! No provider, authorization, system watcher or live workspace is used.
use super::*;
use crate::standalone::explorer::check::Check;
use std::{fs, path::PathBuf};

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Observatory");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("Study.md"),
        "---\ntype: task\ntask-title: Study\ntask-project: Lab\n---\nCompare the two readings.\n",
    )
    .unwrap();
    for (width, height, dark) in [(1280., 760., false), (390., 620., true)] {
        let mut h = Check::new(output.clone(), width, height);
        h.choose(&root);
        h.update(|app, w, cx| {
            app.appearance(Some(dark), cx);
            app.request_note(std::path::Path::new("Study.md").into(), true, w, cx);
        });
        h.draw();
        h.update(|app, _, cx| {
            app.reminders.preview_paused_list(true);
            app.tasks.linked_reminders = true;
            let state = app.reminders.connection.as_mut().unwrap();
            state.enabled = true;
            state.last_sync = Some("2026-12-24 09:43".into());
            state.sections.insert("section-a".into(), "Lab".into());
            let (detail, attention, icon) = app.reminder_status(cx).unwrap();
            assert!(detail.contains("09:43") && !attention && icon == icons::CHECK);
        });
        h.draw();
        if !dark {
            h.capture("reminders-task-footer.png");
        }
        h.update(|app, w, cx| app.show_reminder_settings(w, cx));
        h.draw();
        h.update(|app, _, cx| {
            assert!(app.integrations_open());
            assert!(app.reminder_summary().unwrap().synced);
            assert!(
                app.reminder_settings()
                    .iter()
                    .any(|(action, _, _)| *action == ReminderAction::Sync)
            );
            assert!(app.reminders.watcher.is_none() && app.reminders.debounce.is_none());
            assert!(app.reminder_status(cx).is_some());
        });
        h.capture(if dark {
            "reminders-sync-compact.png"
        } else {
            "reminders-sync.png"
        });
        h.update(|app, _, cx| {
            app.reminders.queued = true;
            app.refresh_provider_settings(cx);
            let summary = app.reminder_summary().unwrap();
            assert!(!summary.synced && summary.status == "Waiting to sync");
            let (detail, attention, icon) = app.reminder_status(cx).unwrap();
            assert_eq!(detail, summary.detail);
            assert!(!attention && icon == icons::CLOCK);
        });
        h.draw();
        h.capture(if dark {
            "reminders-waiting-compact.png"
        } else {
            "reminders-waiting.png"
        });
        h.update(|app, _, cx| {
            app.reminders.queued = false;
            app.reminders.waiting = true;
            app.refresh_provider_settings(cx);
            let summary = app.reminder_summary().unwrap();
            assert!(!summary.synced && summary.detail.contains("Drafts"));
            assert_eq!(summary.status, "Waiting for saved changes");
        });
        h.capture(if dark {
            "reminders-drafts-compact.png"
        } else {
            "reminders-drafts.png"
        });
        h.update(|app, _, cx| {
            app.reminders.waiting = false;
            app.reminders.missing_sections = true;
            app.reminders.error =
                Some("The “Lab” section is missing. Your tasks are still in Obim.".into());
            app.refresh_provider_settings(cx);
            let actions = app.reminder_settings();
            for recovery in [ReminderAction::ReviewSections, ReminderAction::Retry] {
                assert!(actions.iter().any(|(action, _, _)| *action == recovery));
            }
            assert!(app.reminder_status(cx).unwrap().1);
        });
        h.draw();
        h.capture(if dark {
            "reminders-recovery-compact.png"
        } else {
            "reminders-recovery.png"
        });
        h.key("escape");
        h.update(|app, _, _| {
            assert!(app.reminders.watcher.is_none() && app.reminders.debounce.is_none());
        });
    }
}
