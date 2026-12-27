use super::*;
use crate::standalone::menus::bindings::SHORTCUTS;
use crate::standalone::pdf::{Position, fixture};
use obim_native_editor::zoom;
use std::time::{Duration, Instant};

fn zoom_workspace() -> (tempfile::TempDir, PathBuf, PathBuf, Store, Host) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("notes");
    let config = dir.path().join("preferences");
    let store = Store::at(&config);
    put(&root, "A.md", "Start here.");
    let host = Host::restart(&root, &store);
    (dir, root, config, store, host)
}

impl Host {
    fn zoom_label(&mut self) -> Option<&'static str> {
        self.update(|app, _, cx| app.selected_command(cx).map(|row| row.0))
    }

    fn zoom_details(&mut self) -> Option<(&'static str, &'static str, String, String, bool)> {
        self.update(|app, _, cx| app.selected_command_details(cx))
    }

    fn zoom_controls(&mut self) -> (String, bool, bool, bool) {
        self.update(|app, _, _| app.zoom_controls_for_test())
    }

    fn zoom_workspace_factor(&mut self) -> f32 {
        self.update(|app, _, _| {
            assert_eq!(app.zoom, zoom::factor());
            app.zoom
        })
    }

    fn zoom_reset_workspace(&mut self) {
        self.update(|app, w, cx| app.change_zoom(1., w, cx));
        self.draw();
    }

    fn zoom_focus_editor(&mut self) {
        self.update(|app, w, cx| {
            app.editor.update(cx, |editor, cx| editor.focus(w, cx));
        });
        self.draw();
    }
}

fn zoom_saved(config: &Path) -> Option<f64> {
    let bytes = fs::read(config.join("zoom.json")).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    value["zoomFactor"].as_f64()
}

fn pdf_zoom_debug(h: &mut Host) -> String {
    h.update(|app, _, _| {
        format!(
            "{:?}",
            app.file
                .pdf
                .as_ref()
                .expect("expected an open PDF tab")
                .position
                .zoom
        )
    })
}

fn pdf_scale(h: &mut Host) -> Option<f32> {
    pdf_zoom_debug(h)
        .strip_prefix("Scale(")?
        .strip_suffix(')')?
        .parse()
        .ok()
}

fn wait_for_pdf_scale(h: &mut Host) -> f32 {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        h.draw();
        h.cx.dispatcher.advance_clock(Duration::from_millis(5));
        if let Some(scale) = pdf_scale(h) {
            return scale;
        }
        assert!(
            Instant::now() < deadline,
            "the PDF reader never became ready for zooming"
        );
        h.keys("cmd-=");
        if let Some(scale) = pdf_scale(h) {
            return scale;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn workspace_zoom_commands_step_clamp_persist_and_restore() {
    let (_dir, root, config, store, mut h) = zoom_workspace();
    h.open("A.md");
    assert_eq!(h.zoom_workspace_factor(), 1.);
    assert_eq!(zoom_saved(&config), None, "initial zoom is not rewritten");

    let initial = zoom::generation();
    h.keys("cmd-0");
    assert_eq!(h.zoom_workspace_factor(), 1.);
    assert_eq!(zoom::generation(), initial, "reset at default is a no-op");
    assert_eq!(zoom_saved(&config), None);

    h.keys("cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    assert_eq!(zoom::generation(), initial + 1);
    assert_eq!(zoom_saved(&config), Some(1.1));
    h.keys("cmd-shift-+");
    assert_eq!(h.zoom_workspace_factor(), 1.2);
    h.keys("cmd-+");
    assert_eq!(h.zoom_workspace_factor(), 1.3);
    h.keys("cmd--");
    assert_eq!(h.zoom_workspace_factor(), 1.2);
    assert_eq!(zoom_saved(&config), Some(1.2));

    h.keys("cmd-0");
    assert_eq!(h.zoom_workspace_factor(), 1.);
    assert_eq!(zoom_saved(&config), Some(1.));

    let clamped_up = zoom::generation();
    h.keys(&"cmd-= ".repeat(15));
    assert_eq!(h.zoom_workspace_factor(), 2.);
    assert_eq!(zoom::generation(), clamped_up + 10);
    assert_eq!(zoom_saved(&config), Some(2.));
    let upper = zoom::generation();
    h.keys("cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 2.);
    assert_eq!(zoom::generation(), upper);

    let clamped_down = zoom::generation();
    h.keys(&"cmd-- ".repeat(20));
    assert_eq!(h.zoom_workspace_factor(), 0.5);
    assert_eq!(zoom::generation(), clamped_down + 15);
    assert_eq!(zoom_saved(&config), Some(0.5));
    let lower = zoom::generation();
    h.keys("cmd--");
    assert_eq!(h.zoom_workspace_factor(), 0.5);
    assert_eq!(zoom::generation(), lower);

    h.persist();
    drop(h);
    let mut restored = Host::restart(&root, &store);
    assert_eq!(restored.zoom_workspace_factor(), 0.5);
    restored.open("A.md");
    restored.keys("cmd-0");
    assert_eq!(restored.zoom_workspace_factor(), 1.);
    assert_eq!(zoom_saved(&config), Some(1.));
    restored.zoom_reset_workspace();
}

#[test]
fn startup_zoom_preferences_follow_obim_config_and_fall_back_from_invalid_values() {
    let (dir, root, config, store, mut h) = zoom_workspace();
    h.open("A.md");
    drop(h);
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("config.json"), r#"{"zoomFactor": 1.36}"#).unwrap();
    let mut h = Host::restart(&root, &store);
    assert_eq!(h.zoom_workspace_factor(), 1.4);
    drop(h);

    fs::write(config.join("zoom.json"), "9").unwrap();
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| assert_eq!(app.zoom, 2.));
    drop(h);

    fs::write(config.join("zoom.json"), "1.26").unwrap();
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| assert_eq!(app.zoom, 1.3));
    drop(h);

    fs::write(
        config.join("zoom.json"),
        r#"{"zoomFactor": "not a number"}"#,
    )
    .unwrap();
    fs::remove_file(config.join("config.json")).unwrap();
    let mut h = Host::restart(&root, &store);
    assert_eq!(h.zoom_workspace_factor(), 1.);
    h.open("A.md");
    drop(h);
    drop(dir);
}

#[test]
fn settings_zoom_row_steps_to_bounds_resets_and_uses_narrow_controls() {
    let (dir, _root, config, _store, mut h) = zoom_workspace();
    h.open("A.md");
    h.keys("cmd-,");
    assert_eq!(h.zoom_label(), Some("Theme"));
    h.keys("down");
    assert_eq!(h.zoom_label(), Some("Zoom"));
    assert_eq!(
        h.zoom_controls(),
        ("100%".into(), false, false, true),
        "Reset is disabled at actual size"
    );

    h.keys("enter");
    assert_eq!(h.zoom_workspace_factor(), 1., "Enter on Zoom is a no-op");
    h.keys("right");
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    h.keys("right");
    assert_eq!(h.zoom_workspace_factor(), 1.2);
    h.keys("left");
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    h.keys("left");
    assert_eq!(h.zoom_workspace_factor(), 1.);
    h.keys("left");
    assert_eq!(h.zoom_workspace_factor(), 0.9);
    assert_eq!(h.zoom_controls(), ("90%".into(), false, false, false));
    assert_eq!(zoom_saved(&config), Some(0.9));

    h.keys("cmd-=");
    assert_eq!(
        h.zoom_workspace_factor(),
        0.9,
        "global zoom shortcuts stay blocked while Settings is open"
    );

    h.update(|app, w, cx| app.apply_zoom_setting_for_test(Some(2), w, cx));
    h.draw();
    assert_eq!(h.zoom_workspace_factor(), 1.);
    assert_eq!(h.zoom_controls(), ("100%".into(), false, false, true));

    h.keys(&"right ".repeat(15));
    assert_eq!(h.zoom_workspace_factor(), 2.);
    assert_eq!(h.zoom_controls(), ("200%".into(), false, true, false));
    let upper = zoom::generation();
    h.keys("right");
    assert_eq!(h.zoom_workspace_factor(), 2.);
    assert_eq!(zoom::generation(), upper, "Zoom in is disabled at 200%");

    h.keys(&"left ".repeat(20));
    assert_eq!(h.zoom_workspace_factor(), 0.5);
    assert_eq!(h.zoom_controls(), ("50%".into(), true, false, false));
    let lower = zoom::generation();
    h.keys("left");
    assert_eq!(h.zoom_workspace_factor(), 0.5);
    assert_eq!(zoom::generation(), lower, "Zoom out is disabled at 50%");

    h.keys("z o o m");
    assert_eq!(h.zoom_label(), Some("Zoom"));
    h.keys("cmd-f");
    assert_eq!(h.zoom_label(), Some("Zoom"));
    h.keys("enter");
    assert_eq!(h.zoom_workspace_factor(), 0.5);

    h.update(|app, w, cx| app.apply_zoom_setting_for_test(Some(2), w, cx));
    h.draw();
    for _ in 0..5 {
        h.update(|app, w, cx| app.apply_zoom_setting_for_test(Some(1), w, cx));
    }
    h.draw();
    assert_eq!(h.zoom_workspace_factor(), 1.5);
    assert_eq!(h.zoom_controls(), ("150%".into(), false, false, false));
    h.update(|app, w, _| assert!(!app.settings_narrow_for_test(w)));

    h.narrow(680.);
    h.update(|app, w, _| assert!(app.settings_narrow_for_test(w)));
    h.update(|app, w, cx| app.apply_zoom_setting_for_test(Some(2), w, cx));
    h.draw();
    assert_eq!(h.zoom_workspace_factor(), 1.);
    h.update(|app, w, _| assert!(!app.settings_narrow_for_test(w)));
    h.keys("escape");
    assert!(!h.cx.has_pending_prompt());
    drop(h);
    drop(dir);
}

#[test]
fn failed_zoom_persistence_keeps_the_current_factor_and_reports_an_error() {
    let (dir, _root, _config, store, mut h) = zoom_workspace();
    h.open("A.md");
    let blocked = dir.path().join("blocked");
    fs::write(&blocked, "not a directory").unwrap();
    h.update(|app, _, _| app.explorer.store = Store::at(&blocked));
    let before = zoom::generation();
    h.keys("cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 1.);
    assert_eq!(zoom::generation(), before);
    let (message, detail) = h.cx.pending_prompt().expect("save failure prompt");
    assert_eq!(message, "Couldn’t save zoom");
    assert!(!detail.is_empty());
    h.answer("OK");
    assert!(!h.cx.has_pending_prompt());
    h.update(|app, _, _| app.explorer.store = store);
    h.keys("cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 1.1);

    // The same failure path applies to Settings controls.
    h.keys("cmd-, cmd-f z o o m");
    h.update(|app, _, _| app.explorer.store = Store::at(&blocked));
    let before = zoom::generation();
    h.update(|app, w, cx| app.apply_zoom_setting_for_test(Some(1), w, cx));
    h.draw();
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    assert_eq!(zoom::generation(), before);
    let (message, _) = h.cx.pending_prompt().expect("settings save prompt");
    assert_eq!(message, "Couldn’t save zoom");
    h.answer("OK");
    drop(h);
    drop(dir);
}

#[test]
fn zoom_commands_and_help_are_discoverable_and_execute_workspace_zoom() {
    let (_dir, _root, _config, _store, mut h) = zoom_workspace();
    h.open("A.md");
    h.keys("cmd-shift-p z o o m space i n");
    assert_eq!(
        h.zoom_details(),
        Some((
            "Zoom in",
            "Workspace",
            "Enlarge the interface, or the PDF when focused.".into(),
            h.update(|_, w, _| w
                .highest_precedence_binding_for_action(&crate::standalone::menus::ZoomIn)
                .unwrap()
                .keystrokes()[0]
                .display(gpui::OperatingSystem::Mac)
                .to_string()),
            true,
        ))
    );
    h.keys("enter");
    assert_eq!(h.zoom_workspace_factor(), 1.1);

    h.keys("cmd-shift-p z o o m space o u t");
    let (label, group, detail, shortcut, enabled) = h.zoom_details().unwrap();
    assert_eq!(label, "Zoom out");
    assert_eq!(group, "Workspace");
    assert_eq!(detail, "Reduce the interface, or the PDF when focused.");
    assert!(!shortcut.is_empty());
    assert!(enabled);
    h.keys("enter");
    assert_eq!(h.zoom_workspace_factor(), 1.);

    h.keys("cmd-= cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 1.2);
    h.keys("cmd-shift-p r e s e t space z o o m");
    let (label, group, detail, shortcut, enabled) = h.zoom_details().unwrap();
    assert_eq!(label, "Reset zoom");
    assert_eq!(group, "Workspace");
    assert_eq!(
        detail,
        "Restore the interface or focused PDF to actual size."
    );
    assert!(!shortcut.is_empty());
    assert!(enabled);
    h.keys("enter");
    assert_eq!(h.zoom_workspace_factor(), 1.);

    h.search_shortcuts();
    h.keys("z o o m space i n");
    assert_eq!(h.zoom_label(), Some("Zoom in"));
    assert_eq!(
        h.update(|app, _, cx| app.selected_command(cx).map(|row| row.2)),
        Some(true)
    );
    let (_, group, help_detail, _, _) = h.zoom_details().unwrap();
    assert_eq!(group, "Workspace");
    assert!(
        help_detail.contains('=') && help_detail.contains('+'),
        "shortcut help lists all Zoom in bindings: {help_detail}"
    );
    h.keys("escape");

    let help = crate::standalone::help();
    assert!(
        help.contains(
            "Cmd-= or Cmd-+ zooms in, Cmd-- zooms out and Cmd-0 resets the workspace zoom."
        )
    );
    assert!(help.contains("When a PDF is focused those keys adjust its content zoom instead."));
    drop(h);
}

#[test]
fn a_shortcut_override_shadows_only_the_selected_zoom_default_key() {
    let (dir, _root, _config, store, mut h) = zoom_workspace();
    h.open("A.md");
    let focus = SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.id == "focus-mode")
        .unwrap();
    h.update(|app, _, cx| {
        app.chrome
            .bindings
            .replace(focus, Some(vec!["cmd-=".into()]), &store, cx)
            .unwrap();
    });
    h.draw();

    h.keys("cmd-=");
    h.update(|app, _, _| {
        assert!(app.chrome.focused(), "the user override owns Cmd-=");
        assert_eq!(app.zoom, 1.);
    });
    h.keys("cmd-=");
    h.update(|app, _, _| {
        assert!(!app.chrome.focused());
        assert_eq!(app.zoom, 1.);
    });
    h.keys("cmd-shift-+");
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    h.keys("cmd-+");
    assert_eq!(h.zoom_workspace_factor(), 1.2);
    h.keys("cmd--");
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    h.keys("cmd-0");
    assert_eq!(h.zoom_workspace_factor(), 1.);

    h.update(|app, _, cx| {
        app.chrome
            .bindings
            .replace(focus, None, &store, cx)
            .unwrap();
    });
    h.draw();
    h.keys("cmd-=");
    h.update(|app, _, _| {
        assert!(!app.chrome.focused());
        assert_eq!(app.zoom, 1.1);
    });
    drop(h);
    drop(dir);
}

#[test]
fn focused_pdf_owns_zoom_shortcuts_while_workspace_focus_exclusions_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("preferences"));
    put(&root, "A.md", "Start [here](Paper.PDF).\n");
    fs::write(
        root.join("Paper.PDF"),
        fixture::document("A private field guide", 3, false),
    )
    .unwrap();
    let mut h = Host::restart(&root, &store);
    h.open("Paper.PDF");
    h.tabs(&["Paper.PDF"]);

    let first = wait_for_pdf_scale(&mut h);
    assert_eq!(h.zoom_workspace_factor(), 1.);
    h.keys("cmd-=");
    let second = pdf_scale(&mut h).expect("PDF remains on a numeric zoom");
    assert!((second / first - 1.15).abs() < 0.01);
    h.keys("cmd--");
    let back = pdf_scale(&mut h).expect("PDF remains on a numeric zoom");
    assert!((second / back - 1.15).abs() < 0.01);
    assert_eq!(h.zoom_workspace_factor(), 1.);
    h.keys("cmd-0");
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    h.keys("cmd-shift-+");
    assert!(pdf_scale(&mut h).is_some());
    h.keys("cmd-0");
    h.keys("cmd-+");
    assert!(pdf_scale(&mut h).is_some());
    h.keys("cmd-0");
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    assert_eq!(zoom_saved(&dir.path().join("preferences")), None);

    // Unmodified PDF keys keep adjusting the document, not workspace zoom.
    h.keys("=");
    assert!(pdf_scale(&mut h).is_some());
    h.keys("-");
    h.keys("0");
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    assert_eq!(h.zoom_workspace_factor(), 1.);

    // Settings controls always change workspace zoom, even while a PDF is active.
    h.keys("cmd-, cmd-f z o o m");
    assert_eq!(h.zoom_label(), Some("Zoom"));
    h.update(|app, w, cx| app.apply_zoom_setting_for_test(Some(1), w, cx));
    h.draw();
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    h.update(|app, w, cx| app.apply_zoom_setting_for_test(Some(2), w, cx));
    h.draw();
    assert_eq!(h.zoom_workspace_factor(), 1.);
    h.keys("escape");
    h.zoom_focus_editor();
    assert_eq!(pdf_zoom_debug(&mut h), "Width");

    // Settings being open blocks global zoom shortcuts for both targets.
    h.keys("cmd-,");
    assert_eq!(h.zoom_label(), Some("Theme"));
    h.keys("cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 1.);
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    h.keys("escape");
    h.zoom_focus_editor();

    // Explorer focus routes to workspace zoom instead of the active PDF.
    h.keys("ctrl-cmd-e");
    h.update(|app, w, _| assert!(app.explorer.focus.is_focused(w)));
    h.keys("cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    h.zoom_reset_workspace();

    // Keyboard chrome focus (F7 tab bar) is another workspace target.
    h.keys("escape f7");
    h.update(|app, w, _| assert!(app.chrome.keyboard(w).is_some()));
    h.keys("cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    h.zoom_reset_workspace();
    h.zoom_focus_editor();

    // The task board hides the PDF from zoom routing.
    h.keys("cmd-alt-t");
    h.update(|app, _, _| assert!(app.tasks.shown));
    h.keys("cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    h.zoom_reset_workspace();
    h.keys("cmd-alt-t");
    h.zoom_focus_editor();

    // Naming a new folder leaves the PDF open but gives the field workspace focus.
    h.keys("cmd-shift-n");
    h.update(|app, _, _| assert!(app.explorer.name_field().is_some()));
    h.keys("cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    h.zoom_reset_workspace();
    h.keys("escape");
    h.update(|app, _, _| assert!(app.explorer.name_field().is_none()));
    h.zoom_focus_editor();

    // An inspector focus handle also owns the shortcut for workspace zoom.
    // A hidden inspector is blurred on the next draw, so dispatch directly
    // while the handle is focused, matching a live inspector widget.
    h.update(|app, w, cx| {
        w.focus(&app.inspector.focus, cx);
        assert!(app.inspector.focus.is_focused(w));
        app.zoom_command(crate::standalone::ZoomChange::In, w, cx);
    });
    h.draw();
    assert_eq!(h.zoom_workspace_factor(), 1.1);
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    h.zoom_reset_workspace();
    h.zoom_focus_editor();

    // Returning to the PDF restores PDF routing.
    h.keys("cmd-=");
    assert_eq!(h.zoom_workspace_factor(), 1.);
    assert!(pdf_scale(&mut h).is_some());
    h.keys("cmd-0");
    assert_eq!(pdf_zoom_debug(&mut h), "Width");
    assert_eq!(
        format!("{:?}", Position::default().zoom),
        "Width",
        "reset returns the PDF to Fit Width"
    );
    drop(h);
    drop(dir);
}
