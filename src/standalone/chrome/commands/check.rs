//! Exercise the real footer and command surfaces through the host's virtual
//! window. Check pane bounds, including while temporary edge panels are open.
use super::*;
use crate::standalone::explorer::check::Check;

pub(in crate::standalone) fn filter(h: &mut Check, text: &str) {
    h.update(|app, _, cx| {
        app.chrome
            .sheet
            .as_ref()
            .unwrap()
            .field
            .update(cx, |field, cx| {
                field.input.replace(None, text).unwrap();
                cx.notify();
            });
    });
    h.draw();
}

fn settings_point(h: &mut Check, nav: bool, index: usize, from_right: Option<f32>) -> (f32, f32) {
    h.draw();
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        let scroll = if nav {
            &sheet.nav_scroll
        } else {
            &sheet.settings_scroll
        };
        let row = scroll.bounds_for_item(index).expect("Settings item");
        let offset = scroll.offset();
        let x = from_right.map_or_else(|| row.center().x, |dx| row.right() - px(dx));
        let y = if nav && row.size.height <= px(34.) {
            row.center().y
        } else {
            row.bottom() - px(if nav { 16. } else { 31. })
        };
        let at = point(x + offset.x, y + offset.y);
        assert!(
            scroll.bounds().contains(&at),
            "invisible settings target {index} at {at:?}"
        );
        (f32::from(at.x), f32::from(at.y))
    })
}

fn settings_click(h: &mut Check, nav: bool, index: usize, from_right: Option<f32>) {
    let (x, y) = settings_point(h, nav, index, from_right);
    h.click(x, y);
}

fn settings_frame(h: &mut Check, name: &str, width: f32, height: f32, margin: f32) {
    h.capture_checked(name, |frame| {
        let scale = frame.width() as f32 / width;
        let sample = |x: f32, y: f32| frame.get_pixel((x * scale) as u32, (y * scale) as u32);
        let x = margin.max((width - 1152.) / 2.);
        let y = margin.max((height - 800.) / 2.);
        // All four corner pixels should show the dimmed workspace. The
        // navigation rail touches the left edge, or the top when compact.
        for (left, dx) in [(x, 1.), (width - x, -1.)] {
            for (top, dy) in [(y, 1.), (height - y, -1.)] {
                let corner = sample(left + 1.5 * dx, top + 1.5 * dy);
                let inside = sample(left + 12. * dx, top + 12. * dy);
                // Compare with the local fill, since the dimmed workspace
                // behind the dialog varies with theme and open panes.
                assert_ne!(corner, inside, "{name} square corner {left}, {top}");
            }
        }
    });
}

fn passive_settings_rows(h: &mut Check) {
    let initial = h.update(|app, _, _| {
        (
            app.dark,
            app.zoom,
            app.explorer.right,
            app.chrome.hide_window_controls,
            app.chrome.layout,
        )
    });
    h.key("down");
    for i in [0, 2, 3, 4, 1] {
        let (x, y) = settings_point(h, false, i, None);
        h.hover(x, y);
        h.click(x, y);
        h.update(|app, _, _| {
            assert_eq!(
                app.chrome.sheet.as_ref().unwrap().cursor,
                1,
                "mouse moved keyboard selection to {i}"
            );
            assert!(
                initial
                    == (
                        app.dark,
                        app.zoom,
                        app.explorer.right,
                        app.chrome.hide_window_controls,
                        app.chrome.layout
                    ),
                "row {i} changed a preference"
            );
        });
    }
    h.key("home");
}

fn bounds(h: &mut Check) -> Vec<Bounds<Pixels>> {
    h.update(|app, _, _| {
        app.tabs
            .panes
            .iter()
            .map(|pane| pane.bounds.get())
            .collect()
    })
}

fn creation_menus(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Observatory");
    for folder in [
        "Archive",
        "Images",
        "Reading/Sky atlas.pdf.notes/Research",
        "Sketches",
        "Tasks",
    ] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    std::fs::write(root.join("Reading/Sky atlas.pdf"), "fixture").unwrap();
    std::fs::write(root.join("Journal.md"), "Night sky").unwrap();
    let mut h = Check::new(output.clone(), 1120., 760.);
    h.choose(&root);
    h.row("Journal.md");
    h.key("cmd-,");
    settings_click(&mut h, true, 4, None);
    settings_click(&mut h, false, 2, Some(41.));
    h.draw();
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        let menu = sheet
            .folder_menu
            .as_ref()
            .expect("Daily notes directory menu");
        assert_eq!(menu.visible_rows().len(), 8);
        let b = menu.list_bounds();
        assert!(b.top() > px(0.) && b.bottom() < px(760.));
    });
    h.capture("workspace-folder-menu.png");
    for letter in ["p", "d", "f", "space", "r", "e", "s"] {
        h.key(letter);
    }
    let at = h.update(|app, _, _| {
        let menu = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .folder_menu
            .as_ref()
            .unwrap();
        assert_eq!(
            menu.visible_rows(),
            ["Reading/Sky atlas.pdf.notes/Research"]
        );
        // Even the empty trailing space belongs to this short folder name.
        let bounds = menu.list_bounds();
        point(bounds.right() - px(16.), bounds.center().y)
    });
    h.capture("workspace-folder-search.png");
    h.click(at.x.into(), at.y.into());
    h.update(|app, _, _| {
        assert_eq!(
            app.explorer.daily_directory,
            Path::new("Reading/Sky atlas.pdf.notes/Research")
        );
        assert!(app.chrome.sheet.as_ref().unwrap().folder_menu.is_none());
    });
    h.capture("workspace-folder-chosen.png");
    settings_click(&mut h, false, 3, Some(40.));
    h.click(10., 10.);
    h.update(|app, _, _| assert!(app.chrome.sheet.as_ref().unwrap().folder_menu.is_none()));
    h.key("enter");
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.entries[sheet.hits[sheet.cursor]].label, "New tasks");
        assert!(sheet.folder_menu.is_some());
    });
    h.key("escape");
    h.key("escape");

    let mut small = Check::new(output, 390., 420.);
    small.choose(&root);
    small.row("Journal.md");
    small.key("cmd-,");
    small.key("cmd-f");
    filter(&mut small, "new tasks");
    small.key("enter");
    small.draw();
    small.key("up");
    small.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        let rect = sheet.folder_menu.as_ref().unwrap().list_bounds();
        assert!(rect.left() >= px(8.) && rect.right() <= px(382.) && rect.bottom() <= px(412.));
    });
    small.capture("workspace-folder-compact.png");
    small.key("escape");
    small.update(|app, w, cx| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.field.read(cx).input.text(), "new tasks");
        assert!(sheet.field.read(cx).has_focus(w));
    });
    small.key("escape");
    small.key("cmd-shift-p");
    filter(&mut small, "task creation folder");
    small.key("enter");
    small.draw();
    small.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.section, "Workspace");
        let menu = sheet.folder_menu.as_ref().expect("task folder menu");
        assert_eq!(sheet.entries[sheet.hits[sheet.cursor]].label, "New tasks");
        let rect = menu.list_bounds();
        assert!(rect.left() >= px(8.) && rect.right() <= px(382.) && rect.bottom() <= px(412.));
    });
    small.capture("workspace-task-folder-command.png");
    small.key("escape");
    small.key("escape");
}

fn keyboard_settings(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Check::new(output.clone(), 1110., 770.);
    h.update(|app, _, _| app.explorer.store = explorer::Store::at(dir.path()));
    h.key("cmd-,");
    settings_click(&mut h, true, 1, None);
    h.update(|app, w, cx| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.hits.len(), menus::bindings::SHORTCUTS.len());
        assert!(sheet.shortcut_field_focused(w, cx));
    });
    let first = settings_point(&mut h, false, 0, None);
    let next = settings_point(&mut h, false, 1, None);
    h.hover(next.0, next.1);
    h.click(next.0, next.1);
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.cursor, 0);
        assert!(
            sheet.binding.is_none(),
            "only a shortcut button may start recording"
        );
    });
    h.capture_checked("workspace-keyboard-settings.png", |frame| {
        let scale = frame.width() as f32 / 1110.;
        let middle = |(x, y): (f32, f32)| frame.get_pixel((x * scale) as u32, (y * scale) as u32);
        assert_eq!(middle(first), middle(next), "no full-row highlight");
    });
    for key in ["b", "o", "l", "d"] {
        h.key(key);
    }
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.hits.len(), 1);
        assert_eq!(sheet.key_target().unwrap().label, "Bold");
    });
    settings_click(&mut h, false, 0, Some(14.));
    h.key("cmd-s");
    h.update(|app, _, _| assert!(app.chrome.sheet.as_ref().unwrap().binding.is_some()));
    h.capture("workspace-keyboard-recording.png");
    h.key("ctrl-cmd-u");
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert!(sheet.binding.is_none());
        assert_eq!(
            sheet.key_target().unwrap().shortcuts,
            ["cmd-b", "ctrl-cmd-u"]
        );
    });
    h.capture("workspace-keyboard-search.png");
    h.key("escape");

    let mut small = Check::new(output, 360., 510.);
    small.update(|app, _, cx| app.appearance(Some(true), cx));
    for key in ["cmd-,", "alt-down", "z", "o", "o", "m"] {
        small.key(key);
    }
    small.capture("workspace-keyboard-compact.png");
    small.key("shift-tab");
    small.key("enter");
    small.update(|app, _, _| assert!(app.chrome.shortcut_card && !app.chrome.sheet_open()));
}

pub(in crate::standalone) fn run(output: Option<PathBuf>, root: &Path, plan: &str) {
    compose::check::run(output.clone());
    crate::standalone::reminders::check::run(output.clone());
    keyboard_settings(output.clone());
    settings::kev::check(output.clone());
    templates::check::run(output.clone());
    creation_menus(output.clone());
    export::check::run(output.clone());
    let mut h = Check::new(output.clone(), 1260., 760.);
    h.choose(root);
    h.row(plan);
    h.advance(160);
    h.click(20., 710.);
    h.update(|app, _, _| {
        assert!(
            app.chrome
                .sheet
                .as_ref()
                .is_some_and(|sheet| sheet.kind == Kind::Settings),
            "rail settings"
        )
    });
    settings_frame(&mut h, "workspace-settings.png", 1260., 760., 24.);
    passive_settings_rows(&mut h);
    filter(&mut h, "zoom");
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        let groups: Vec<_> = sheet.hits.iter().map(|&i| sheet.entries[i].group).collect();
        assert_eq!(
            groups,
            [
                "Appearance",
                "Appearance",
                "Shortcuts",
                "Shortcuts",
                "Shortcuts"
            ]
        );
        assert_eq!(sheet.key_target().unwrap().label, "Zoom");
    });
    h.capture("workspace-settings-results.png");
    h.key("cmd-a");
    filter(&mut h, "autosave");
    let initial = h.update(|app, _, _| app.autosave.enabled);
    settings_click(&mut h, false, 0, None);
    h.update(|app, _, _| assert_eq!(app.autosave.enabled, initial));
    settings_click(&mut h, false, 0, Some(13.));
    h.update(|app, _, _| assert_ne!(app.autosave.enabled, initial));
    settings_click(&mut h, false, 0, Some(13.));
    h.update(|app, _, _| assert_eq!(app.autosave.enabled, initial));
    h.key("cmd-f");
    filter(&mut h, "unmatched query");
    h.update(|app, _, _| assert!(app.chrome.sheet.as_ref().unwrap().hits.is_empty()));
    h.capture("workspace-settings-empty.png");
    h.key("cmd-f");
    filter(&mut h, "visible calendars");
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.key_target().unwrap().label, "Integrations");
        assert!(!app.calendar.enabled());
    });
    h.capture("workspace-settings-related.png");
    h.key("cmd-f");
    filter(&mut h, "unmatched query");
    // All sections remain reachable even with no matches.

    for (index, section) in [
        (1, "Shortcuts"),
        (2, "Integrations"),
        (3, "Suggestions"),
        (4, "Workspace"),
        (5, "Task Board"),
        (6, "Obim MCP"),
        (7, "Backup & export"),
        (8, "About & help"),
        (0, "Appearance"),
    ] {
        settings_click(&mut h, true, index, None);
        h.update(|app, _, _| {
            let sheet = app.chrome.sheet.as_ref().unwrap();
            assert_eq!(sheet.section, section);
            assert!(!sheet.hits.is_empty());
            assert!(
                sheet
                    .hits
                    .iter()
                    .all(|&i| sheet.entries[i].group == section)
            );
        });
        match section {
            "Suggestions" => h.capture("workspace-settings-suggestions.png"),
            "Task Board" => h.capture("workspace-settings-tasks.png"),
            "Workspace" => {
                let initial = h.update(|app, _, _| app.autosave.enabled);
                settings_click(&mut h, false, 0, None);
                h.update(|app, _, _| assert_eq!(app.autosave.enabled, initial));
                settings_click(&mut h, false, 0, Some(13.));
                h.update(|app, _, _| assert_ne!(app.autosave.enabled, initial));
                settings_click(&mut h, false, 0, Some(13.));
                h.update(|app, _, _| assert_eq!(app.autosave.enabled, initial));
                h.capture("workspace-settings-folders.png");
            }
            "Obim MCP" => {
                h.capture("workspace-settings-mcp.png");
                settings_click(&mut h, false, 3, Some(30.));
                h.update(|app, _, _| assert!(!app.agent_enabled()));
            }
            "Integrations" => {
                h.update(|app, _, cx| {
                    let sheet = app.chrome.sheet.as_ref().unwrap();
                    assert!(
                        sheet
                            .hits
                            .iter()
                            .any(|&i| { sheet.entries[i].label == "Hide completed tasks after" })
                    );
                    app.reminders.preview_paused_list(true);
                    app.tasks.linked_reminders = true;
                    app.refresh_provider_settings(cx);
                });
                h.draw();
                h.capture("workspace-settings-integrations.png");
                h.update(|app, _, cx| {
                    assert_eq!(app.reminder_summary().unwrap().status, "Paused");
                    app.reminders.preview_interrupted_export();
                    app.refresh_provider_settings(cx);
                });
                h.draw();
                let notes = h.update(|app, _, _| {
                    let summary = app.reminder_summary().unwrap();
                    assert_eq!(summary.status, "Needs attention");
                    assert!(summary.issue.unwrap().contains("already exist"));
                    let sheet = app.chrome.sheet.as_ref().unwrap();
                    let row = sheet
                        .hits
                        .iter()
                        .position(|&i| sheet.entries[i].label == "Sync notes")
                        .unwrap();
                    assert!(!sheet.entries[sheet.hits[row]].enabled);
                    assert!(app.reminder_notes_enabled());
                    row
                });
                h.capture("reminders-settings-attention.png");
                settings_click(&mut h, false, notes, Some(27.));
                h.update(|app, _, cx| {
                    assert!(app.reminder_notes_enabled());
                    assert!(app.chrome.sheet.is_some());
                    app.reminders.preview_paused_list(false);
                    app.tasks.linked_reminders = false;
                    app.refresh_provider_settings(cx);
                });
                h.draw();
                h.update(|app, w, cx| app.preview_reminder_picker(w, cx));
                h.draw();
                h.capture("reminders-choose-list.png");
                h.key("end");
                h.key("enter");
                h.capture("reminders-suggested-name.png");
                for letter in "o b s e r v a t o r y".split_whitespace() {
                    h.key(letter);
                }
                h.capture("reminders-new-list.png");
                h.key("escape");
                h.key("escape");
                h.update(|app, _, _| {
                    assert!(
                        app.chrome
                            .sheet
                            .as_ref()
                            .is_some_and(|s| s.kind == Kind::Settings)
                    )
                });
            }
            _ => {}
        }
    }
    settings_click(&mut h, false, 0, Some(34.));
    h.update(|app, _, _| assert_eq!(app.dark, Some(true)));
    h.hover(380., 271.);
    settings_frame(&mut h, "workspace-settings-dark.png", 1260., 760., 24.);
    filter(&mut h, "workspace");
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.section, "Appearance");
        assert!(sheet.searching_settings());
        assert!(
            sheet
                .hits
                .iter()
                .any(|&i| sheet.entries[i].label == "Autosave")
        );
        assert!(sheet.hits.iter().all(|&i| !matches!(
            sheet.entries[i].run,
            Run::Setting(settings::Setting::Section(_))
        )));
    });
    h.capture("workspace-settings-search-workspace.png");
    h.key("cmd-f");
    filter(&mut h, "zoom");
    h.capture("workspace-settings-results-dark.png");
    h.key("cmd-f");
    filter(&mut h, "Control+P");
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        let entry = sheet.key_target().unwrap();
        assert_eq!(entry.label, "Search files");
        assert_eq!(entry.shortcuts, ["cmd-p", "ctrl-p"]);
    });
    h.capture("workspace-settings-shortcut-alias.png");
    h.key("cmd-a");
    filter(&mut h, "bold");
    h.update(|app, _, _| {
        assert_eq!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .key_target()
                .unwrap()
                .label,
            "Bold"
        )
    });
    h.capture("workspace-settings-search.png");
    settings_click(&mut h, false, 0, None);
    h.update(|app, _, _| assert!(app.chrome.sheet.as_ref().unwrap().binding.is_none()));
    settings_click(&mut h, false, 0, Some(21.));
    h.update(|app, _, _| assert!(app.chrome.sheet.as_ref().unwrap().binding.is_some()));
    h.key("down");
    h.key("enter");
    h.key("cmd-s");
    h.capture("workspace-shortcut-conflict.png");
    h.key("ctrl-cmd-b");
    h.update(|app, _, _| {
        let bold = menus::bindings::SHORTCUTS
            .iter()
            .find(|item| item.id == "bold")
            .unwrap();
        assert_eq!(app.chrome.bindings.values(bold), ["cmd-b", "ctrl-cmd-b"])
    });
    h.capture("workspace-shortcut-edit.png");
    h.key("end");
    h.key("enter");
    h.key("escape");
    h.key("escape");
    h.update(|app, _, cx| {
        assert!(!app.chrome.sheet_open());
        app.appearance(Some(false), cx);
    });
    h.key("ctrl-p");
    h.capture("workspace-quick-open.png");
    h.key("escape");
    h.click(1045., 747.);
    h.update(|app, _, _| assert!(app.chrome.sheet_open(), "footer should open Commands"));
    h.capture("workspace-commands.png");
    h.key("up");
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.cursor, 0);
        let mut sections = (0..sheet.hits.len())
            .map(|i| sheet.group_at(i))
            .collect::<Vec<_>>();
        sections.dedup();
        assert!(
            sections.starts_with(&["Workspace", "Files", "Notes", "Insert", "Tasks"]),
            "{sections:?}"
        );
    });
    h.key("pagedown");
    h.update(|app, _, _| assert_eq!(app.chrome.sheet.as_ref().unwrap().cursor, 5));
    h.key("end");
    h.key("down");
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.cursor, sheet.hits.len() - 1);
        let list = sheet.groups.as_ref().unwrap();
        let bounds = list
            .bounds_for_item(sheet.cursor)
            .expect("last command visible");
        assert!(
            bounds.top() >= list.viewport_bounds().top()
                && bounds.bottom() <= list.viewport_bounds().bottom()
        );
    });
    h.key("home");
    filter(&mut h, "move to folder");
    h.key("enter");
    h.update(|app, _, _| assert!(app.explorer.picker_open()));
    h.capture("command-move-destination.png");
    h.click(350., 119.);
    h.update(|app, _, cx| {
        assert_eq!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .field
                .read(cx)
                .input
                .text(),
            "move to folder"
        )
    });
    h.click(936., 119.);
    h.update(|app, w, cx| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert!(sheet.field.read(cx).input.text().is_empty() && sheet.field.read(cx).has_focus(w));
        assert!(sheet.groups.is_some() && sheet.cursor == 0);
    });
    filter(&mut h, "open in new pane");
    h.click(899., 176.);
    h.update(|app, _, _| assert_eq!(app.tabs.panes.len(), 2));
    h.row("Atlas.md");
    h.advance(160);
    h.capture("workspace-status.png");
    h.key("cmd-shift-p");
    h.update(|app, _, _| assert_eq!(app.chrome.sheet.as_ref().unwrap().recent_count, 1));
    h.capture("command-center-recent.png");
    filter(&mut h, "import article");
    h.key("enter");
    filter(&mut h, "https://arxiv.org/abs/2501.12345v2");
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert!(sheet.kind == Kind::Article && sheet.entries[0].enabled);
    });
    h.capture("command-center-import.png");
    article::check_download(&mut h, "article-download.png");
    h.key("escape");
    h.update(|app, _, cx| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.field.read(cx).input.text(), "import article");
    });
    h.key("cmd-a");
    filter(&mut h, "bold");
    h.capture("command-center-shortcut.png");
    h.click(894., 178.);
    h.update(|app, _, _| assert!(app.chrome.sheet.as_ref().unwrap().binding.is_some()));
    h.key("escape");
    h.key("escape");
    h.key("f7");
    h.capture("workspace-tab-keys.png");
    h.key("f8");
    h.key("tab");
    h.key("left");
    h.capture("workspace-resize.png");
    h.key("enter");
    h.key("escape");
    h.click(1222., 747.);
    h.update(|app, w, cx| {
        assert!(app.chrome.shortcut_card && !app.chrome.sheet_open());
        assert!(app.editor.read(cx).has_focus(w));
    });
    h.capture("workspace-shortcut-card.png");
    h.click(803., 721.);
    h.update(|app, _, _| assert!(app.chrome.sheet.as_ref().unwrap().kind == Kind::Help));
    filter(&mut h, "heading");
    h.capture("workspace-shortcuts.png");
    h.click(150., 237.);
    h.update(|app, _, _| assert!(!app.chrome.sheet_open()));
    let left = bounds(&mut h)[0];
    h.click(f32::from(left.left()) + 64., 20.);
    h.key("cmd-shift-p");
    filter(&mut h, "focus all panes");
    h.key("enter");
    h.update(|app, _, _| {
        assert!(app.chrome.focused() && !app.chrome.single());
        assert_eq!(app.file.name(), plan);
    });
    let expanded = bounds(&mut h);
    assert_eq!(expanded[0].left(), px(0.));
    assert_eq!(expanded[1].right(), px(1260.));
    h.capture("focus-all.png");
    h.hover(8., 260.);
    h.update(|app, _, _| assert_eq!(app.chrome.edge(), Some(Edge::Files)));
    assert_eq!(bounds(&mut h), expanded);
    h.capture("focus-files.png");
    h.hover(1255., 320.);
    h.update(|app, _, _| assert!(app.inspector.visible));
    assert_eq!(bounds(&mut h), expanded);
    h.capture("focus-inspector.png");
    h.hover(605., 290.);
    h.advance(200);
    h.update(|app, _, _| assert_eq!(app.chrome.edge(), None));
    h.update(|app, _, cx| app.appearance(Some(true), cx));
    h.key("cmd-shift-p");
    filter(&mut h, "focus");
    h.capture("workspace-commands-dark.png");
    filter(&mut h, " active pane");
    h.key("enter");
    h.update(|app, _, _| assert!(app.chrome.single()));
    assert_eq!(bounds(&mut h)[0].size, size(px(1260.), px(760.)));
    h.hover(610., 750.);
    h.capture("focus-active.png");
    h.key("cmd-shift-f");
    h.update(|app, _, _| assert!(!app.chrome.focused() && app.explorer.shown));
    assert_eq!(bounds(&mut h)[0], left);
    h.key("cmd-shift-p");
    filter(&mut h, "swap sidebar sides");
    h.key("enter");
    h.update(|app, _, _| assert!(app.explorer.right));
    h.click(20., 20.);
    h.advance(160);
    let mirrored = bounds(&mut h);
    assert_eq!(mirrored[0].left(), px(320.));
    assert_eq!(mirrored[1].right(), px(920.));
    h.capture("workspace-mirrored.png");
    h.drag(point(px(316.), px(332.)), point(px(346.), px(332.)));
    assert_eq!(bounds(&mut h)[0].left(), px(350.));
    h.drag(point(px(924.), px(332.)), point(px(894.), px(332.)));
    assert_eq!(bounds(&mut h)[1].right(), px(890.));
    h.click(950., 28.);
    let at = h.menu_center("Switch workspace…");
    assert!(at.x > px(850.));
    h.key("escape");
    let y = h.row_y("Equipment.md");
    h.click(1060., y);
    h.update(|app, _, _| assert_eq!(app.file.name(), "Equipment.md"));
    let toolbar_left = bounds(&mut h)[0].left();
    h.click(f32::from(toolbar_left) + 20., 28.);
    h.click(1240., 28.);
    h.update(|app, _, _| assert!(!app.explorer.shown && !app.inspector.visible));
    let mut small = Check::new(output, 390., 560.);
    small.choose(root);
    small.row("Equipment.md");
    small.key("cmd-,");
    settings_frame(&mut small, "workspace-settings-compact.png", 390., 560., 8.);
    let (x, y) = small.update(|app, _, _| {
        let row = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .settings_scroll
            .bounds_for_item(0)
            .unwrap();
        (f32::from(row.left()), f32::from(row.bottom()))
    });
    small.click(x + 24., y - 56.);
    small.update(|app, _, _| assert_eq!(app.dark, Some(false)));
    small.click(x + 186., y - 26.);
    small.update(|app, _, _| assert_eq!(app.dark, Some(true)));
    settings_frame(
        &mut small,
        "workspace-settings-compact-dark.png",
        390.,
        560.,
        8.,
    );
    small.update(|app, w, cx| app.show_agent_settings(w, cx));
    small.key("end");
    small.capture("workspace-settings-mcp-compact-dark.png");
    small.update(|app, w, cx| app.select_settings_section("Appearance", w, cx));
    small.draw();
    small.click(x + 110., y - 26.);
    small.update(|app, _, _| assert_eq!(app.dark, Some(false)));
    filter(&mut small, "zoom");
    small.capture("workspace-settings-results-compact.png");
    small.key("end");
    small.capture("workspace-settings-results-compact-end.png");
    small.click(321., 40.); // Clear search, next to Close.
    small.update(|app, w, cx| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.section, "Appearance");
        assert!(!sheet.searching_settings());
        assert!(sheet.field.read(cx).has_focus(w));
        assert!(sheet.field.read(cx).input.text().is_empty());
        assert_eq!(sheet.key_target().unwrap().label, "Theme");
    });
    settings_click(&mut small, true, 1, None);
    small.update(|app, _, _| assert_eq!(app.chrome.sheet.as_ref().unwrap().section, "Shortcuts"));
    small.key("alt-down");
    small
        .update(|app, _, _| assert_eq!(app.chrome.sheet.as_ref().unwrap().section, "Integrations"));
    small.capture("workspace-settings-integrations-compact.png");
    small.update(|app, w, cx| app.preview_reminder_picker(w, cx));
    small.draw();
    small.capture("reminders-choose-list-compact.png");
    small.key("end");
    small.capture("reminders-choose-list-end-compact.png");
    small.update(|app, _, _| {
        let picker = app.chrome.sheet.as_ref().unwrap();
        assert!(picker.scroll.0.borrow().base_handle.offset().y < px(0.));
    });
    small.key("enter");
    small.capture("reminders-new-list-compact.png");
    small.key("escape");
    small.key("escape");
    small.update(|app, _, _| assert!(app.integrations_open()));
    small.key("alt-up");
    settings_click(&mut small, true, 0, None);
    small.update(|app, _, _| assert_eq!(app.chrome.sheet.as_ref().unwrap().section, "Appearance"));
    small.key("escape");
    small.key("cmd-shift-p");
    filter(&mut small, "insert");
    small.capture("workspace-commands-compact.png");
    small.key("escape");
    small.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    small.update(|app, _, cx| app.appearance(Some(true), cx));
    small.update(|app, w, cx| app.show_sheet(Kind::Article, w, cx));
    filter(&mut small, "arXiv:2501.12345v2");
    article::check_download(&mut small, "article-download-compact-dark.png");
    small.key("escape");
    small.key("cmd-shift-/");
    small.capture("workspace-shortcut-card-compact.png");
    small.click(344., 70.);
    small.update(|app, w, cx| {
        assert!(!app.chrome.shortcut_card && !app.chrome.sheet_open());
        assert!(app.editor.read(cx).has_focus(w));
    });
    println!(
        "Passed footer actions, command and help sheets, both focus layouts, temporary sidebars and restored geometry."
    );
}

#[cfg(test)]
mod tests {
    use super::{Check, settings_click};
    use crate::standalone::explorer;

    #[test]
    fn reminders_notes_respond_to_both_the_row_and_switch() {
        for from_right in [None, Some(13.)] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("Workspace");
            std::fs::create_dir(&root).unwrap();
            let mut h = Check::new(None, 1020., 670.);
            h.update(|app, _, _| {
                app.explorer.store = explorer::Store::at(&dir.path().join("state"));
            });
            h.choose(&root.canonicalize().unwrap());
            h.update(|app, w, cx| {
                app.reminder_fixture(false, w, cx);
                app.show_reminder_settings(w, cx);
            });
            h.draw();
            let notes = h.update(|app, _, _| {
                assert!(app.reminder_notes_enabled());
                let sheet = app.chrome.sheet.as_ref().unwrap();
                sheet
                    .hits
                    .iter()
                    .position(|&i| sheet.entries[i].label == "Sync notes")
                    .unwrap()
            });
            settings_click(&mut h, false, notes, from_right);
            h.update(|app, _, _| {
                assert!(!app.reminder_notes_enabled());
                assert!(app.integrations_open());
                assert!(!app.reminders.enabled());
            });
        }
    }
}
