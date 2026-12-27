//! Render with a fixed date and disposable notes. Hit-test the actual buttons.
use super::*;
use crate::standalone::explorer::check::Check;

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("Observing plan.md"), "# Observing plan\n").unwrap();
    fs::write(root.join("2024-12-30.md"), "## Before sunset\n\nThe Moon sets at **21:40**. Start with the Orion Nebula, then move west.\n\n- [x] Pack the red torch\n- [ ] Prepare the refractor\n- [ ] Record the results in [[Observing plan]]\n").unwrap();
    let mut h = Check::new(output.clone(), 1160., 720.);
    h.choose(&root);
    h.row("Observing plan.md");
    h.update(|app, w, cx| app.open_date("2024-12-30".parse().unwrap(), w, cx));
    h.advance(160);
    h.update(|app, _, _| assert_eq!(app.file.name(), "2024-12-30.md"));
    h.capture("workspace-day.png");
    h.click(1110., 134.);
    h.update(|app, _, _| assert_eq!(app.file.name(), "2024-12-31.md"));
    h.capture("workspace-day-empty.png");
    let path = root.join("2024-12-31.md");
    assert!(!path.exists());
    h.click(1076., 134.);
    h.update(|app, _, _| assert_eq!(app.file.name(), "2024-12-30.md"));
    h.click(1110., 134.);
    h.click(820., 378.);
    h.update(|app, _, _| assert!(app.chrome.sheet_open()));
    h.key("escape");
    h.update(|app, _, _| assert!(!app.chrome.sheet_open()));
    assert!(!path.exists());
    h.click(685., 378.);
    assert_eq!(fs::read(path).unwrap(), b"");
    h.update(|app, _, cx| assert!(app.undoable_day(cx).is_some()));
    h.capture("workspace-day-created.png");
    h.click(1119., 647.);
    h.update(|app, _, cx| assert!(app.undoable_day(cx).is_none()));
    h.key("cmd-alt-left");
    h.update(|app, _, _| assert_eq!(app.file.name(), "2024-12-30.md"));
    let mut compact = Check::new(output.clone(), 390., 560.);
    compact.choose(&root);
    compact.row("Observing plan.md");
    compact.update(|app, w, cx| {
        app.appearance(Some(true), cx);
        app.open_date("2025-01-01".parse().unwrap(), w, cx);
    });
    compact.draw();
    compact.capture("workspace-day-compact.png");
    compact.click(320., 128.);
    compact.update(|app, _, _| assert_eq!(app.file.name(), "2024-12-31.md"));
    // An empty day still needs a scrollable surface on a short screen.
    let mut short = Check::new(output, 390., 320.);
    short.choose(&root);
    short.row("Observing plan.md");
    short.update(|app, w, cx| app.open_date("2025-01-02".parse().unwrap(), w, cx));
    short.draw();
    let body = short.update(|app, _, _| app.tabs.panes[0].body.get());
    let x = f32::from(body.right()) - 6.;
    short.hover(x, f32::from(body.bottom()) - 8.);
    let before = short.pixels();
    short.click(x, f32::from(body.bottom()) - 8.);
    short.capture("workspace-day-short.png");
    if let Some(before) = before {
        assert!(
            before != short.pixels().unwrap(),
            "the empty day did not scroll"
        );
    }
    assert!(!root.join("2025-01-02.md").exists());
    println!(
        "Passed adjacent days, explicit creation, Back to the original note and compact day navigation."
    );
}

#[cfg(test)]
mod tests {
    use super::{Check, fs};

    #[test]
    fn templated_daily_note_uses_the_open_day_and_never_offers_deletion_undo() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("2024-02-29.md");
        fs::write(root.join("Plan.md"), "Plan").unwrap();
        let mut h = Check::new(None, 1160., 720.);
        h.choose(&root);
        h.row("Plan.md");
        h.update(|app, w, cx| app.open_date("2024-02-29".parse().unwrap(), w, cx));
        h.draw();
        h.key("shift-enter");
        h.update(|app, _, _| assert!(app.chrome.sheet_open()));
        h.key("escape");
        assert!(!path.exists());
        h.update(|app, _, _| assert!(!app.chrome.sheet_open()));
        h.key("shift-enter");
        h.advance(160);
        h.key("enter");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("Thursday, February 29"));
        h.update(|app, _, cx| {
            assert!(!app.chrome.sheet_open());
            assert_eq!(app.file.path.as_ref(), Some(&path));
            assert_eq!(app.editor.read(cx).input.text(), text);
            assert!(!app.changed(cx));
            assert!(app.undoable_day(cx).is_none());
        });
    }

    #[test]
    fn daily_failed_create_is_retryable_and_scoped_to_one_workspace_and_visit() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("Notes");
        let other = base.join("Other");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(root.join("Plan.md"), "Plan").unwrap();
        let path = root.join("2024-12-31.md");
        let day = "2024-12-31".parse().unwrap();
        let mut h = Check::new(None, 1160., 720.);
        h.choose(&root);
        h.row("Plan.md");
        h.update(|app, w, cx| app.open_date(day, w, cx));
        h.draw();
        // A directory appearing after the visit is neither a writable file
        // nor a reason to redirect creation to another path.
        fs::create_dir(&path).unwrap();
        let first = h.update(|app, w, cx| {
            let id = app.editor.entity_id();
            app.create_daily_note(id, w, cx);
            assert!(app.day_attempt(id).unwrap().error.is_none());
            let serial = app.tabs.navigating[&id];
            app.create_daily_note(id, w, cx);
            app.adjacent_day(id, true, w, cx);
            assert_eq!(app.tabs.navigating[&id], serial);
            id
        });
        h.draw();
        h.update(|app, _, _| {
            assert!(app.day_attempt(first).unwrap().error.is_some());
            assert!(!app.busy && !app.tabs.navigating.contains_key(&first));
            assert_eq!(app.file.empty_day.as_ref(), Some(&path));
        });
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        h.choose(&other);
        h.update(|app, _, _| assert!(app.day_attempt(first).is_none()));
        h.choose(&root);
        h.update(|app, w, cx| {
            assert!(app.day_attempt(first).is_none());
            app.open_date(day, w, cx);
        });
        h.draw();
        fs::create_dir(&path).unwrap();
        h.key("enter");
        h.update(|app, w, cx| {
            let id = app.editor.entity_id();
            assert!(app.day_attempt(id).unwrap().error.is_some());
            app.adjacent_day(id, true, w, cx);
        });
        h.draw();
        fs::remove_dir(&path).unwrap();
        h.update(|app, w, cx| app.adjacent_day(app.editor.entity_id(), false, w, cx));
        h.draw();
        h.update(|app, _, _| {
            assert_eq!(app.file.empty_day.as_ref(), Some(&path));
            assert!(app.day_attempt(app.editor.entity_id()).is_none());
        });
        fs::create_dir(&path).unwrap();
        h.key("enter");
        h.update(|app, _, _| {
            assert!(
                app.day_attempt(app.editor.entity_id())
                    .unwrap()
                    .error
                    .is_some()
            );
        });
        fs::remove_dir(&path).unwrap();
        h.key("enter");
        h.update(|app, _, cx| {
            assert!(app.day_state.creation.is_none());
            assert_eq!(app.file.path.as_ref(), Some(&path));
            assert!(app.undoable_day(cx).is_some());
        });
        assert_eq!(fs::read(path).unwrap(), b"");
        assert!(!other.join("2024-12-31.md").exists());
    }

    #[test]
    fn daily_file_discovery_coalesces_events_for_other_open_days() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join("Plan.md"), "Plan").unwrap();
        let first = root.join("2025-01-01.md");
        let second = root.join("2025-01-02.md");
        let mut h = Check::new(None, 1160., 720.);
        h.choose(&root);
        h.row("Plan.md");
        for date in ["2025-01-01", "2025-01-02"] {
            h.update(|app, w, cx| app.open_date(date.parse().unwrap(), w, cx));
            h.draw();
        }
        fs::write(&second, "Retained text").unwrap();
        h.update(|app, w, cx| {
            app.check_days(&|p| p == first, w, cx);
            assert!(app.explorer.checking_days.is_some());
            app.check_days(&|p| p == second, w, cx);
            assert!(app.day_state.recheck.is_some());
        });
        h.draw();
        h.update(|app, _, cx| {
            assert!(app.explorer.checking_days.is_none());
            assert!(app.day_state.recheck.is_none());
            assert_eq!(app.file.path.as_ref(), Some(&second));
            assert_eq!(app.editor.read(cx).input.text(), "Retained text");
            assert!(app.undoable_day(cx).is_none());
        });
        assert!(!first.exists());
    }
}
