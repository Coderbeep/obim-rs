//! Drive the same field menu, value popover and search results as the
//! workspace, including duplicate filenames and an out-of-scope body hit.
use crate::standalone::explorer::check::Check;
use obim_native_editor::ui::metrics;
use std::{
    fs,
    path::{Path, PathBuf},
};

impl Check {
    pub(in crate::standalone) fn scope_count(&mut self) -> Option<usize> {
        self.update(|app, _, _| app.explorer.picker.as_ref()?.scope_result_count())
    }

    pub(in crate::standalone) fn check_property_search(output: Option<PathBuf>) {
        if output.is_some() {
            review(output.clone());
            disappearing_page(output.clone());
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("Field notes");
        let source = "---\ntags: [fieldwork, optics]\n---\n# Observing plan\n\nPack the spare lens and call the lab.";
        for (path, text) in [
            ("Observing plan.md", source),
            (
                "Day/Log.md",
                "---\ntags: [fieldwork]\n---\nQuartz samples at noon.",
            ),
            (
                "Night/Log.md",
                "---\ntags: [optics]\n---\n# Spectroscopy\n\nA quartz prism splits the light into a spectrum.",
            ),
            ("Quartz.md", "A quartz crystal."),
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        for (width, dark) in [(1180., false), (330., true)] {
            let mut host = Check::new(output.clone(), width, 680.);
            host.update(|app, w, cx| {
                w.activate_window();
                app.appearance(Some(dark), cx);
            });
            host.choose(&root);
            host.row("Observing plan.md");
            if dark {
                for key in ["cmd-up", "up", "home", "down", "shift-f10", "down", "enter"] {
                    host.key(key);
                }
            } else {
                let header = host.details_row(0);
                host.click(f32::from(header.left()) + 15., header.center().y.into());
                let field = host.details_row(1);
                let x = f32::from(field.left()) + 14.;
                let y = f32::from(field.top()) + 16.;
                host.click(x, y);
                host.capture("property-search-menu.png");
                host.click(x + 40., y + 72.);
            }
            host.advance(160);
            let chip = host.update(|app, w, cx| {
                let picker = app.explorer.picker.as_ref().expect("Find notes");
                assert!(picker.field.read(cx).has_focus(w));
                assert_eq!(picker.results.len(), 3);
                let scope = picker.scope.as_ref().unwrap();
                assert_eq!(scope.title(), "tags");
                assert_eq!(scope.current, 0);
                scope.anchor.get()
            });
            assert!(!chip.is_empty());
            if dark {
                host.capture("property-search-compact-dark.png");
                for key in ["tab", "down", "down", "enter"] {
                    host.key(key);
                }
            } else {
                host.click(chip.center().x.into(), chip.center().y.into());
                let values = host.update(|app, _, _| {
                    let scope = app
                        .explorer
                        .picker
                        .as_ref()
                        .unwrap()
                        .scope
                        .as_ref()
                        .unwrap();
                    assert_eq!(scope.selected, Some(0));
                    scope.scroll.0.borrow().base_handle.bounds()
                });
                assert!(!values.is_empty() && !values.intersects(&chip));
                host.capture("property-search-values.png");
                host.click(
                    values.center().x.into(),
                    f32::from(values.top()) + 2.5 * metrics::CONTROL,
                );
            }
            host.update(|app, w, cx| {
                let picker = app.explorer.picker.as_ref().unwrap();
                assert!(picker.field.read(cx).has_focus(w));
                assert_eq!(picker.results.len(), 2);
                assert_eq!(picker.scope.as_ref().unwrap().current, 2);
            });
            host.query("qua");
            let previous = host.update(|app, _, _| {
                let picker = app.explorer.picker.as_ref().unwrap();
                (picker.bounds.get(), picker.scroll.viewport_bounds())
            });
            for key in ["r", "t", "z"] {
                host.key(key);
                host.update(|app, w, cx| {
                    let picker = app.explorer.picker.as_ref().unwrap();
                    assert!(picker.searching() && picker.field.read(cx).has_focus(w));
                    assert_eq!(picker.status(), (Some(1), "result"));
                    assert_eq!(picker.results.len(), 1);
                    let hit = &picker.results[0];
                    assert_eq!(hit.item.path.as_ref(), Path::new("Night/Log.md"));
                    assert!(!picker.current_row(0, &hit.item));
                    assert_eq!(
                        (picker.bounds.get(), picker.scroll.viewport_bounds()),
                        previous
                    );
                });
                if key == "z" && !dark {
                    host.capture("property-search-pending.png");
                }
                host.advance(100);
            }
            let result = host.update(|app, _, _| {
                let picker = app.explorer.picker.as_ref().unwrap();
                assert_eq!(picker.results.len(), 1);
                assert_eq!(
                    picker.results[0].item.path.as_ref(),
                    Path::new("Night/Log.md")
                );
                picker.scroll.viewport_bounds().center()
            });
            if dark {
                host.capture("property-search-result-compact-dark.png");
                host.key("enter");
            } else {
                host.capture("property-search-result.png");
                host.click(result.x.into(), result.y.into());
            }
            host.update(|app, w, cx| {
                let editor = app.editor.read(cx);
                assert!(editor.has_focus(w));
                assert_eq!(&editor.input.text()[editor.input.range()], "quartz");
            });
            if dark {
                host.key("cmd-alt-left");
            } else {
                host.capture("property-search-passage.png");
                let pane = host.update(|app, _, _| app.tabs.panes[0].bounds.get());
                host.click(f32::from(pane.left()) + 21., f32::from(pane.top()) + 20.);
            }
            host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), source));
        }
        assert_eq!(
            fs::read_to_string(root.join("Observing plan.md")).unwrap(),
            source
        );
    }
}

fn review(output: Option<PathBuf>) {
    use crate::standalone::chrome::check::filter;
    use chrono::{Days, Local};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("Field notes");
    let journal = root.join("Journal");
    fs::create_dir_all(&journal).unwrap();
    let today = Local::now().date_naive();
    let name = |n| format!("{}.md", today - Days::new(n));
    fs::write(root.join("Plan.md"), "# Plan\n\nReview the week.").unwrap();
    fs::write(
        root.join(name(7)),
        "This red light belongs to another project.",
    )
    .unwrap();
    for (n, line) in [
        (0, "In progress today"),
        (2, "Bring a paper sky chart on the next visit."),
        (
            4,
            "Measure the time from sunset to the first visible stars.",
        ),
        (7, "Check the effect of red light on night vision."),
        (8, "An older red light experiment."),
        (36, "Pay another visit to the ridge."),
    ] {
        fs::write(
            journal.join(name(n)),
            format!("---\nproject: Atlas\n---\n\n{line}\n"),
        )
        .unwrap();
    }
    for n in 100..158 {
        fs::write(
            journal.join(name(n)),
            format!("Observation from {n} days ago."),
        )
        .unwrap();
    }
    let mut h = Check::new(output, 1120., 690.);
    h.choose(&root);
    h.row("Plan.md");
    h.update(|app, _, _| app.explorer.daily_directory = "Journal".into());
    h.key("cmd-shift-p");
    filter(&mut h, "review daily notes");
    h.key("enter");
    h.advance(120);
    let listed = |h: &mut Check| {
        h.update(|app, w, cx| {
            let picker = app.explorer.picker.as_ref().unwrap();
            assert!(picker.field.read(cx).has_focus(w));
            picker
                .results
                .iter()
                .map(|hit| {
                    assert!(!hit.matched.excerpt().unwrap().contains("project:"));
                    hit.item.path.to_path_buf()
                })
                .collect::<Vec<_>>()
        })
    };
    let file = |n| Path::new("Journal").join(name(n));
    assert_eq!(listed(&mut h), [file(2), file(4), file(7)]);
    h.capture("knowledge-review.png");
    for key in ["tab", "down", "enter"] {
        h.key(key);
    }
    assert_eq!(listed(&mut h).len(), 4);
    for key in ["tab", "down", "enter"] {
        h.key(key);
    }
    assert_eq!(h.scope_count(), Some(63));
    assert_eq!(listed(&mut h).len(), 30);
    let buttons = h.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        let right = f32::from(picker.bounds.get().right()) - 17.;
        let y = f32::from(picker.scroll.viewport_bounds().top()) - 22.;
        (right - metrics::CONTROL / 2., y)
    });
    h.click(buttons.0, buttons.1);
    assert_eq!(listed(&mut h), (125..155).map(file).collect::<Vec<_>>());
    h.capture("knowledge-review-older.png");
    h.key("pagedown");
    assert_eq!(listed(&mut h), [file(155), file(156), file(157)]);
    h.click(buttons.0 - metrics::CONTROL, buttons.1);
    assert_eq!(listed(&mut h)[0], file(125));
    h.key("pageup");
    assert_eq!(listed(&mut h)[0], file(2));
    h.key("pagedown");
    h.query("red light");
    // Blank review sorts by date. A phrase uses Quick Open relevance.
    let mut matched = listed(&mut h);
    matched.sort();
    assert_eq!(matched, [file(8), file(7)]);
    h.key("cmd-a");
    h.key("backspace");
    h.advance(125);
    assert_eq!(listed(&mut h)[0], file(2));
    h.key("pagedown");
    for key in ["tab", "home", "enter"] {
        h.key(key);
    }
    assert_eq!(listed(&mut h), [file(2), file(4), file(7)]);
    h.query("red light");
    assert_eq!(listed(&mut h), [file(7)]);
    h.key("enter");
    h.update(|app, w, cx| {
        assert_eq!(app.explorer.current.as_deref(), Some(file(7).as_path()));
        let ed = app.editor.read(cx);
        assert!(ed.has_focus(w));
        assert_eq!(&ed.input.text()[ed.input.range()], "red light");
    });
    h.key("cmd-shift-p");
    filter(&mut h, "extract selection");
    h.key("enter");
    filter(&mut h, "Night vision");
    h.key("enter");
    let new = journal.join("Night vision.md");
    assert!(fs::read_to_string(&new).unwrap().ends_with("red light"));
    h.key("cmd-z");
    h.key("cmd-alt-left");
    h.update(|app, _, _| assert_eq!(app.file.name(), "Plan.md"));
    // Change the scope, page twice and accept before any worker publishes.
    h.update(|app, w, cx| app.review_days(w, cx));
    h.draw();
    for key in ["tab", "down", "down"] {
        h.key(key);
    }
    for key in ["enter", "pagedown", "pagedown", "enter"] {
        h.queue_key(key);
    }
    h.draw();
    h.update(|app, w, cx| {
        assert_eq!(app.explorer.current.as_deref(), Some(file(155).as_path()));
        assert!(app.editor.read(cx).has_focus(w));
    });
    assert!(!journal.join(name(1)).exists());
    assert!(!journal.join(name(3)).exists());
    println!(
        "Passed seven-day review, browsing 63 past days, global narrowing within the period, promotion, Undo and Back."
    );
}

fn disappearing_page(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Studio");
    fs::create_dir(&root).unwrap();
    for n in 1..=31 {
        fs::write(
            root.join(format!("Note {n:02}.md")),
            "---\nproject: Atlas\n---\n\nField notes.",
        )
        .unwrap();
    }
    fs::write(root.join("Plan.md"), "Keep this open.").unwrap();
    let mut h = Check::new(output, 390., 340.);
    h.choose(&root);
    h.key("cmd-p");
    h.query("Plan.md");
    h.key("enter");
    h.update(|app, w, cx| {
        assert_eq!(app.file.name(), "Plan.md");
        assert!(app.editor.read(cx).has_focus(w));
        app.appearance(Some(true), cx);
        app.pick_property("project", vec![], w, cx);
    });
    h.advance(125);
    assert_eq!(h.scope_count(), Some(31));
    h.capture("knowledge-page-compact.png");
    h.query(&" ".repeat(513));
    h.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(picker.warning.is_some());
        assert!(picker.scope_pages().is_none());
    });
    h.key("cmd-a");
    h.key("backspace");
    h.advance(120);
    assert_eq!(h.scope_count(), Some(31));
    // Don't drain the worker before deleting the entire requested page.
    h.queue_key("pagedown");
    h.queue_key("enter");
    fs::remove_file(root.join("Note 31.md")).unwrap();
    h.update(|app, w, cx| app.refresh_picker(w, cx));
    h.advance(150);
    h.update(|app, w, cx| {
        assert_eq!(app.file.name(), "Plan.md");
        let p = app
            .explorer
            .picker
            .as_ref()
            .expect("decline obsolete Return");
        assert_eq!(p.scope_result_count(), Some(30));
        assert!(p.warning.as_deref().is_some_and(|s| s.contains("changed")));
        assert!(p.field.read(cx).has_focus(w));
    });
    h.capture("knowledge-page-changed.png");
    h.key("escape");
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
}

#[cfg(test)]
mod tests {
    #[test]
    fn property_scope_will_not_activate_a_removed_page_and_warns_in_short_windows() {
        super::disappearing_page(None);
    }

    #[test]
    fn knowledge_weekly_review_uses_the_configured_days_and_never_uses_gaps() {
        super::review(None);
    }

    #[test]
    fn property_scope_visible_option_rows_accept_pointer_hits_across_their_width() {
        super::Check::check_property_search(None);
    }
}
