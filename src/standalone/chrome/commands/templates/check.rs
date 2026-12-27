//! Exercise the real picker, typed data, editor history and file creation.
use crate::standalone::explorer::check::Check;
use std::fs;
use std::path::PathBuf;

fn result(h: &mut Check) -> String {
    h.advance(120);
    h.update(|app, _, _| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        d.preview
            .as_ref()
            .expect("preview ready")
            .result
            .as_ref()
            .unwrap()
            .text
            .clone()
    })
}

impl super::AppView {
    /// Called by the PDF journey with a real, mapped reader selection.
    pub(in crate::standalone) fn check_pdf_template(h: &mut Check) {
        let (owner, excerpt, root, clipboard) = h.update(|app, w, cx| {
            assert!(app.editor.read(cx).has_focus(w));
            (
                app.editor.entity_id(),
                app.pdf_excerpt().expect("ready PDF selection"),
                app.explorer.root().unwrap().to_owned(),
                cx.read_from_clipboard().and_then(|item| item.text()),
            )
        });
        let path = root.join(format!("{}.notes", excerpt.path));
        let original = fs::read(&excerpt.source.path).unwrap();
        assert!(!path.exists());
        h.key("ctrl-cmd-n");
        let text = result(h);
        assert!(text.contains(&format!("{}\n\n{}", excerpt.quote, excerpt.reference)));
        assert!(text.contains("## My take") && text.contains("## Limitations"));
        h.key("alt-2");
        h.update(|app, w, cx| {
            let sheet = app.chrome.sheet.as_ref().unwrap();
            let d = sheet.templates.as_ref().unwrap();
            assert!(sheet.field.read(cx).has_focus(w));
            assert!(d.pane == super::Pane::Json);
            assert_eq!(d.selected().unwrap().title, "Reading notes");
            let raw = &d.preview.as_ref().unwrap().raw.text;
            let vars: serde_json::Value = serde_json::from_str(raw).unwrap();
            assert_eq!(vars["new_note"], true);
            assert_eq!(vars["title"], "Reading notes");
            assert_eq!(vars["selection"], excerpt.selection);
            assert_eq!(vars["file"]["path"], excerpt.path);
            assert!(vars["properties"].as_object().unwrap().is_empty());
            assert!(vars["data"].is_null());
            assert_eq!(vars["pdf"]["page"], excerpt.page);
            assert_eq!(vars["pdf"]["reference"], excerpt.reference);
            assert_eq!(vars["pdf"]["quote"], excerpt.quote);
            assert!(!raw.contains(root.to_str().unwrap()));
        });
        h.capture("pdf-reading-json.png");
        h.key("escape");
        h.key("escape");
        h.update(|app, w, cx| {
            assert!(!app.chrome.sheet_open());
            assert!(app.editor.read(cx).has_focus(w));
            assert!(app.pdf_excerpt().as_ref() == Some(&excerpt));
        });
        assert!(!path.exists());

        h.key("ctrl-cmd-n");
        assert_eq!(result(h), text);
        // Losing a picker without changing tab, path, or editor revision must
        // invalidate the frozen selection. A second Return is also harmless.
        h.update(|app, _, cx| {
            app.pdf.discard_comment(owner);
            assert!(app.pdf_excerpt().is_none());
            cx.notify();
        });
        h.key("enter");
        h.key("enter");
        h.advance(160);
        h.update(|app, _, cx| {
            let sheet = app.chrome.sheet.as_ref().unwrap();
            assert!(!sheet.template_current(app, cx));
            assert_eq!(
                sheet.templates.as_ref().unwrap().stale_message(),
                super::STALE_PDF
            );
        });
        h.capture("pdf-reading-stale.png");
        h.key("escape");
        h.update(|app, w, cx| {
            assert!(!app.chrome.sheet_open());
            assert_eq!(app.editor.entity_id(), owner);
            assert!(app.editor.read(cx).has_focus(w));
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                clipboard
            );
        });
        assert!(!path.exists());
        assert_eq!(fs::read(&excerpt.source.path).unwrap(), original);
    }
}

pub(in crate::standalone::chrome::commands) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    fs::create_dir_all(root.join("Templates")).unwrap();
    let text = "---\nauthor: Jules\n---\n# Observations\n\nStarlight\n\n- [ ] Check the lens\n";
    fs::write(root.join("Observations.md"), text).unwrap();
    fs::write(
        root.join("Templates/Excerpt.knap.md"),
        "> {{ selection }}\n\n— {{ properties.author }}",
    )
    .unwrap();
    let mut h = Check::new(output.clone(), 1120., 720.);
    h.choose(&root);
    h.row("Observations.md");
    h.advance(180);
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            let at = text.find("Starlight").unwrap();
            let session = &mut editor.input.session;
            session
                .select(
                    session.snapshot().revision,
                    obim_native_editor::Selection::range(at, at + 9),
                )
                .unwrap();
            cx.notify();
        });
    });
    h.key("cmd-alt-k");
    assert!(result(&mut h).contains("> Starlight"));
    h.capture("templates-selection.png");
    let anchor = h.update(|app, _, _| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        assert_eq!(d.visible(), super::SUMMARY);
        assert!(d.hits.len() > d.visible());
        d.trigger.bottom_right()
    });
    h.click(f32::from(anchor.x) - 14., f32::from(anchor.y) - 18.);
    h.update(|app, _, _| {
        assert!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .templates
                .as_ref()
                .unwrap()
                .menu
                .is_some()
        )
    });
    h.capture("templates-actions.png");
    h.key("escape");
    h.update(|app, _, _| {
        assert!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .templates
                .as_ref()
                .unwrap()
                .menu
                .is_none()
        )
    });
    h.key("alt-2");
    h.update(|app, _, _| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        assert!(d.pane == super::Pane::Json);
        let vars: serde_json::Value =
            serde_json::from_str(&d.preview.as_ref().unwrap().raw.text).unwrap();
        assert_eq!(vars["selection"], "Starlight");
        assert_eq!(vars["properties"]["author"], "Jules");
    });
    h.capture("templates-json.png");
    h.key("enter");
    h.update(|app, _, _| {
        assert!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .templates
                .as_ref()
                .unwrap()
                .copied
                .is_some()
        )
    });
    h.key("escape");
    h.update(|app, _, cx| assert!(app.chrome.sheet_open() && !app.changed(cx)));
    super::super::check::filter(&mut h, "excerpt");
    let rendered = result(&mut h);
    assert_eq!(rendered, "> Starlight\n\n— Jules");
    h.key("enter");
    h.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.text(),
            text.replace("Starlight", &rendered)
        )
    });
    h.key("cmd-z");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), text));
    h.key("ctrl-cmd-n");
    super::super::check::filter(&mut h, "project");
    h.key("tab");
    h.update(|app, w, cx| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        d.name.update(cx, |field, cx| {
            assert!(field.has_focus(w));
            field.input.replace(None, "Sky atlas").unwrap();
            cx.notify();
        });
    });
    h.draw();
    let rendered = result(&mut h);
    assert!(rendered.contains("# Sky atlas"));
    h.capture("templates-project.png");
    h.key("enter");
    assert_eq!(
        fs::read_to_string(root.join("Sky atlas.md")).unwrap(),
        rendered
    );
    assert_eq!(
        fs::read_to_string(root.join("Observations.md")).unwrap(),
        text
    );
    let example = "# {{ title }}\n\n## Observations\n\nFour stars stand out in the first frame. A longer exposure reveals the faint outer wings of the nebula.\n\n## Next clear night\n\n- [ ] Try a wider lens\n- [ ] Compare the two exposures\n- [ ] Add the best frame to the log\n";
    fs::write(root.join("Templates/Field report.knap.md"), example).unwrap();
    // Open a second window on the same fixtures, with a different library.
    let mut study = Check::new(output.clone(), 1120., 720.);
    study.update(|app, _, _| {
        app.explorer.store = super::explorer::Store::at(&dir.path().join("Preferences"))
    });
    study.choose(&root);
    study.row("Observations.md");
    study.advance(180);
    study.key("ctrl-cmd-n");
    result(&mut study);
    study.key("down");
    result(&mut study);
    study.click(437., 131.);
    study.update(|app, w, cx| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        assert_eq!(d.selected().unwrap().title, "Field report");
        d.name.update(cx, |field, cx| {
            assert!(field.has_focus(w));
            field.input.replace(None, "Orion study").unwrap();
            cx.notify();
        });
    });
    study.draw();
    assert!(result(&mut study).starts_with("# Orion study"));
    study.key("tab");
    study.capture("templates-new.png");
    study.key("f10");
    study.key("down");
    study.key("down");
    study.key("right");
    study.key("down");
    study.key("down");
    study.capture("templates-icons.png");
    study.key("enter");
    study.update(|app, _, _| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        assert!(d.menu.is_none());
        assert_eq!(d.item_icon(d.selected().unwrap()), super::icons::CALENDAR);
    });
    study.click(103., 325.);
    study.update(|app, _, _| {
        assert!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .templates
                .as_ref()
                .unwrap()
                .expanded
        )
    });
    study.key("alt-enter");
    result(&mut study);
    study.capture("templates-source.png");
    let trigger = study.update(|app, _, _| {
        app.chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap()
            .trigger
            .bottom_right()
    });
    study.click(f32::from(trigger.x) - 18., f32::from(trigger.y) - 16.);
    study.update(|app, _, _| {
        assert!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .templates
                .as_ref()
                .unwrap()
                .menu
                .is_some()
        )
    });
    study.capture("templates-variables.png");
    study.key("down");
    study.key("enter");
    study.update(|app, w, cx| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        let editor = d.draft.as_ref().unwrap().editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(editor.input.text(), format!("{{{{ date }}}}{example}"));
    });
    study.key("cmd-z");
    assert!(result(&mut study).starts_with("# Orion study"));
    study.key("alt-2");
    study.capture("templates-edit-json.png");
    study.key("alt-1");
    study.click(530., 64.);
    study.update(|app, _, _| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        assert!(d.draft.as_ref().unwrap().single);
    });
    study.capture("templates-expanded.png");
    study.key("escape");
    study.key("escape");
    assert!(!root.join("Orion study.md").exists());
    study.update(|app, _, cx| app.appearance(Some(true), cx));
    study.key("ctrl-cmd-n");
    super::super::check::filter(&mut study, "field report");
    result(&mut study);
    study.update(|app, _, _| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        assert_eq!(d.item_icon(d.selected().unwrap()), super::icons::CALENDAR);
    });
    study.key("alt-enter");
    result(&mut study);
    study.capture("templates-dark.png");
    let mut small = Check::new(output.clone(), 390., 560.);
    small.choose(&root);
    small.row("Observations.md");
    small.update(|app, _, cx| app.appearance(Some(true), cx));
    small.key("cmd-alt-k");
    result(&mut small);
    small.click(74., 25.);
    small.update(|app, _, _| {
        assert!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .templates
                .as_ref()
                .unwrap()
                .browsing
        )
    });
    small.capture("templates-library.png");
    super::super::check::filter(&mut small, "meeting");
    result(&mut small);
    small.key("enter");
    small.update(|app, _, cx| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        assert!(!d.browsing && !app.changed(cx));
        assert_eq!(d.selected().unwrap().title, "Meeting notes");
    });
    small.capture("templates-compact.png");
    small.key("cmd-f");
    small.update(|app, _, _| {
        assert!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .templates
                .as_ref()
                .unwrap()
                .browsing
        );
    });
    small.key("escape");
    small.key("f10");
    small.key("down");
    small.key("down");
    small.key("enter");
    assert!(result(&mut small).starts_with("# Meeting notes"));
    small.key("tab");
    small.update(|app, w, cx| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        d.name.update(cx, |field, cx| {
            assert!(field.has_focus(w));
            field.input.replace(None, "Orion study").unwrap();
            cx.notify();
        });
    });
    small.draw();
    assert!(result(&mut small).starts_with("# Orion study"));
    small.key("tab");
    small.key("escape");
    small.capture("templates-compact-new.png");
    small.key("alt-enter");
    result(&mut small);
    small.capture("templates-compact-edit.png");
    small.key("alt-2");
    small.capture("templates-compact-json.png");
    small.key("escape");
    small.key("escape");
    small.update(|app, _, cx| assert!(!app.chrome.sheet_open() && !app.changed(cx)));
    let mut short = Check::new(output, 390., 320.);
    short.choose(&root);
    short.row("Observations.md");
    short.update(|app, w, cx| app.open_date("2026-03-19".parse().unwrap(), w, cx));
    short.draw();
    short.key("shift-enter");
    assert!(result(&mut short).contains("Thursday, March 19"));
    short.capture("templates-daily.png");
    short.key("pagedown");
    short.update(|app, _, _| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        assert_eq!(d.cursor, 0);
        assert!(d.scroll.offset().y < super::px(0.));
    });
    short.key("escape");
    assert!(!root.join("2026-03-19.md").exists());
}

#[cfg(test)]
#[test]
fn templates_picker_inserts_undoes_creates_and_cancels() {
    run(None);
}

#[cfg(test)]
#[test]
fn template_preview_stays_bound_to_the_original_selection_and_rejects_bad_source() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("Page.md"), "A page").unwrap();
    fs::write(root.join("Broken.knap.md"), "Title\n{% if open %}").unwrap();
    let mut h = Check::new(None, 900., 610.);
    h.choose(&root);
    h.row("Page.md");
    h.advance(160);
    h.key("cmd-shift-p");
    super::super::check::filter(&mut h, "insert template");
    h.key("enter");
    super::super::check::filter(&mut h, "broken");
    h.advance(130);
    h.update(|app, _, _| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        assert!(
            d.preview
                .as_ref()
                .unwrap()
                .result
                .as_ref()
                .err()
                .unwrap()
                .contains("Line ")
        );
    });
    h.key("enter");
    h.update(|app, _, cx| {
        assert!(app.chrome.sheet_open());
        assert_eq!(app.editor.read(cx).input.text(), "A page");
    });
    h.key("escape");
    h.key("cmd-alt-k");
    super::super::check::filter(&mut h, "meeting");
    result(&mut h);
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            let session = &mut editor.input.session;
            session
                .select(
                    session.snapshot().revision,
                    obim_native_editor::Selection::range(0, 3),
                )
                .unwrap();
            cx.notify();
        });
    });
    h.key("enter");
    h.update(|app, _, cx| {
        assert!(app.chrome.sheet_open());
        assert_eq!(app.editor.read(cx).input.text(), "A page");
    });
    h.key("escape");
}

#[cfg(test)]
fn edit_source(h: &mut Check, text: &str) {
    h.update(|app, _, cx| {
        let dr = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap()
            .draft
            .as_ref()
            .expect("template editor");
        dr.editor.update(cx, |field, cx| {
            let before = field.input.session.snapshot();
            field
                .apply_host_edit(
                    before.revision,
                    obim_native_editor::Edit::new(0..before.len_bytes(), text),
                    cx,
                )
                .unwrap();
        });
    });
    h.draw();
}

#[cfg(test)]
#[test]
fn template_customize_preserves_suffix_and_previews_the_live_draft() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("Study.md"), "A page").unwrap();
    let mut h = Check::new(None, 940., 620.);
    h.choose(&root);
    h.row("Study.md");
    h.advance(160);
    h.key("cmd-alt-k");
    super::super::check::filter(&mut h, "meeting");
    result(&mut h);
    h.key("alt-enter");
    h.update(|app, w, cx| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        let field = d.draft.as_ref().unwrap().name.as_ref().unwrap();
        field.update(cx, |field, cx| {
            assert!(field.has_focus(w));
            assert_eq!(field.input.text(), "Meeting notes copy");
            field.input.replace(None, "Field report").unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.key("enter");
    h.key("enter");
    h.update(|app, w, cx| {
        let dr = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap()
            .draft
            .as_ref()
            .unwrap();
        assert!(dr.editor.read(cx).has_focus(w));
        assert!(dr.changed(cx));
        assert_eq!(app.editor.read(cx).input.text(), "A page");
    });
    h.key("cmd-z");
    assert!(result(&mut h).contains("### Decisions"));
    h.key("cmd-s");
    h.advance(180);
    let path = root.join("Field report.knap.md");
    let source = fs::read_to_string(&path).unwrap();
    assert!(source.contains("### Decisions"));
    h.update(|app, _, cx| {
        let d = app
            .chrome
            .sheet
            .as_ref()
            .unwrap()
            .templates
            .as_ref()
            .unwrap();
        assert!(d.draft.is_none());
        assert_eq!(d.selected().unwrap().title, "Field report");
        assert_eq!(app.editor.read(cx).input.text(), "A page");
    });
    h.key("alt-enter");
    edit_source(&mut h, "Observing {{ title }}");
    assert_eq!(result(&mut h), "Observing Study");
    h.key("alt-2");
    h.key("alt-1");
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    h.key("cmd-s");
    h.advance(180);
    assert_eq!(fs::read_to_string(&path).unwrap(), "Observing {{ title }}");
    h.key("escape");
    h.row("Field report.knap.md");
    h.advance(180);
    h.key("cmd-a");
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            assert_eq!(editor.mode(), super::EditorMode::Source);
            editor.insert_markdown("Live {{ title }}".into(), cx);
        })
    });
    h.draw();
    h.key("ctrl-cmd-n");
    assert_eq!(result(&mut h), "Live Field report");
    h.key("alt-enter");
    edit_source(&mut h, "Changed {{ title }}");
    assert_eq!(result(&mut h), "Changed Field report");
    h.key("cmd-s");
    h.advance(150);
    h.key("escape");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), "Changed {{ title }}"));
    h.key("cmd-z");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), "Live {{ title }}"));
    assert_eq!(fs::read_to_string(root.join("Study.md")).unwrap(), "A page");
}

#[cfg(test)]
#[test]
fn template_library_can_create_a_blank_template_without_changing_the_open_note() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("Study.md"), "A page").unwrap();
    let mut h = Check::new(None, 1120., 720.);
    h.choose(&root);
    h.row("Study.md");
    h.advance(160);
    h.key("ctrl-cmd-n");
    result(&mut h);
    h.click(103., 655.);
    assert_eq!(result(&mut h).trim(), "# Untitled");
    let path = root.join("Untitled.knap.md");
    assert!(!path.exists());
    edit_source(&mut h, "{{ title }}\n{% if missing %}");
    h.advance(160);
    h.key("cmd-s");
    assert!(!path.exists());
    h.key("escape");
    h.update(|app, _, _| {
        assert!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .templates
                .as_ref()
                .unwrap()
                .draft
                .as_ref()
                .unwrap()
                .discard
        );
    });
    h.key("escape");
    edit_source(&mut h, "# {{ title }}\n\n{{ date }}");
    // Press Save while the render is still coalescing keystrokes.
    h.key("cmd-s");
    h.advance(160);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "# {{ title }}\n\n{{ date }}"
    );
    h.update(|app, _, cx| {
        assert!(app.chrome.sheet_open());
        assert!(!app.editing_template());
        assert_eq!(app.editor.read(cx).input.text(), "A page");
    });
    assert_eq!(fs::read_to_string(root.join("Study.md")).unwrap(), "A page");
}

#[cfg(test)]
#[test]
fn template_without_workspace_only_inserts_on_explicit_confirmation() {
    let mut h = Check::new(None, 680., 480.);
    let before = h.update(|app, _, cx| app.editor.read(cx).input.text());
    h.key("cmd-alt-k");
    result(&mut h);
    h.key("alt-enter");
    edit_source(&mut h, "One-off text");
    assert_eq!(result(&mut h), "One-off text");
    h.key("cmd-s");
    h.update(|app, _, cx| {
        assert!(app.editing_template());
        assert_eq!(app.editor.read(cx).input.text(), before);
    });
    h.key("cmd-enter");
    h.update(|app, _, cx| {
        assert!(!app.chrome.sheet_open());
        assert!(app.editor.read(cx).input.text().contains("One-off text"));
    });
    h.key("cmd-z");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), before));
}
