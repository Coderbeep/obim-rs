//! Disposable offscreen workspace. Use the same buttons, fields, right-click
//! menu and keystrokes as a desktop session, including isolated field Undo.
use super::*;
use crate::standalone::{chrome::check::filter, explorer::check::Check};
use obim_native_editor::{Selection, surface::markdown_check::text_position};
use std::fs;

const DESIGN: &str =
    "---\nproject: Atlas\n---\n\n# Night mode\n\nKeep the control labels readable after sunset.\n";
const THOUGHT: &str = "Check the effect of red light on night vision.";

fn select(h: &mut Check, text: &str) -> Selection {
    let selection = h.update(|app, _, cx| {
        app.editor.update(cx, |ed, cx| {
            let at = ed.input.text().find(text).unwrap();
            let selection = Selection::range(at + text.len(), at);
            let session = &mut ed.input.session;
            session
                .select(session.snapshot().revision, selection)
                .unwrap();
            cx.notify();
            selection
        })
    });
    h.draw();
    selection
}

fn text(h: &mut Check) -> String {
    h.update(|app, _, cx| app.editor.read(cx).input.text())
}

fn check_origin(h: &mut Check, id: EntityId, selection: Selection) {
    h.update(|app, w, cx| {
        assert!(!app.chrome.sheet_open());
        assert_eq!(app.tabs.panes.len(), 2);
        assert!(app.changed(cx));
        assert_eq!(app.editor.entity_id(), id);
        let ed = app.editor.read(cx);
        assert!(ed.has_focus(w));
        assert_eq!(ed.input.session.selection(), selection);
        assert_eq!(ed.input.text(), format!("{DESIGN}x"));
    });
}

fn cancel_in_split() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("Design.md"), DESIGN).unwrap();
    fs::write(
        root.join("Atlas.md"),
        "# Atlas\n\n## Experiments\n\nCompare the two screens after dark.",
    )
    .unwrap();
    let mut h = Check::new(None, 1350., 780.);
    h.choose(&root);
    h.update(|_, w, _| w.activate_window());
    h.row("Atlas.md");
    h.key("cmd-\\");
    h.row("Design.md");
    h.key("cmd-down");
    h.key("x");
    let selection = select(&mut h, "control labels");
    let id = h.update(|app, _, _| app.editor.entity_id());

    h.key("cmd-shift-p");
    filter(&mut h, "extract selection");
    h.key("enter");
    h.update(|app, w, cx| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert!(sheet.kind == Kind::Extract && sheet.field.read(cx).has_focus(w));
    });
    h.key("a");
    h.key("cmd-z");
    h.update(|app, _, cx| {
        assert!(
            app.chrome
                .sheet
                .as_ref()
                .unwrap()
                .field
                .read(cx)
                .input
                .text()
                .is_empty()
        )
    });
    h.key("escape");
    check_origin(&mut h, id, selection);
    assert_eq!(fs::read_to_string(root.join("Design.md")).unwrap(), DESIGN);
}

fn click_command(h: &mut Check, command: &str) {
    // At 1260 x 760 the command button is visible in the footer.
    h.click(1045., 747.);
    filter(h, command);
    let list = h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.cursor, 0);
        sheet.scroll.0.borrow().base_handle.bounds()
    });
    h.click(list.center().x.into(), f32::from(list.top()) + 23.);
}

fn extract(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    fs::create_dir(&root).unwrap();
    let date = "2025-02-02.md";
    let journaling = format!(
        "---\nproject: Atlas # retain\n---\n\n## Field notes\n\n{THOUGHT}\n\nStay until dawn.\n"
    );
    fs::write(root.join(date), &journaling).unwrap();
    fs::write(root.join("Red light.md"), "An earlier experiment.").unwrap();
    let mut h = Check::new(output, 948., 656.);
    h.choose(&root);
    h.update(|app, w, cx| {
        w.activate_window();
        app.appearance(Some(true), cx);
    });
    h.row(date);
    h.advance(150);
    let selection = select(&mut h, THOUGHT);
    h.key("cmd-shift-p");
    filter(&mut h, "extract selection");
    h.key("enter");
    filter(&mut h, "Red light");
    h.key("escape");
    let target = root.join("Red light 1.md");
    assert!(!target.exists());
    h.update(|app, w, cx| {
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.editor.read(cx).input.session.selection(), selection);
    });
    let pos = h.update(|app, _, cx| {
        text_position(app.editor.read(cx), selection.head.offset.0 + 5).unwrap()
    });
    h.context_click(point(pos.x, pos.y + px(6.)), false);
    let item = h.update(|app, _, cx| {
        app.editor
            .read(cx)
            .menu_row("Extract selection to note…")
            .unwrap()
    });
    h.capture("knowledge-context.png");
    h.click(item.center().x.into(), item.center().y.into());
    filter(&mut h, "Red light");
    h.capture("knowledge-extract.png");
    h.click(656., 393.);
    h.update(|app, _, _| assert!(!app.chrome.sheet_open()));
    let linked = journaling.replace(THOUGHT, "[Red light 1](./Red%20light%201.md)");
    assert_eq!(text(&mut h), linked);
    assert_eq!(
        fs::read_to_string(root.join("Red light.md")).unwrap(),
        "An earlier experiment."
    );
    let note = fs::read_to_string(&target).unwrap();
    assert_eq!(note, format!("From [2025-02-02](./{date})\n\n{THOUGHT}"));
    h.capture("knowledge-linked.png");
    h.click(898., 582.);
    h.update(|app, w, cx| {
        assert_eq!(app.file.path.as_ref(), Some(&target));
        let ed = app.editor.read(cx);
        assert!(ed.has_focus(w));
        let at = note.find(THOUGHT).unwrap();
        assert_eq!(ed.input.range(), at..at);
    });
    h.capture("knowledge-promoted.png");
    h.key("ctrl-shift-tab");
    assert_eq!(text(&mut h), linked);
    h.key("cmd-z");
    assert_eq!(text(&mut h), journaling);
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.session.selection(), selection));
    assert_eq!(fs::read_to_string(&target).unwrap(), note);
    h.key("cmd-shift-z");
    assert_eq!(text(&mut h), linked);
    h.key("cmd-s");
    assert_eq!(fs::read_to_string(root.join(date)).unwrap(), linked);
    assert_eq!(
        fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|f| f.file_name().to_string_lossy().starts_with("Red light"))
            .count(),
        2
    );
}

fn compact(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    fs::create_dir(&root).unwrap();
    let day = "2025-02-02.md";
    fs::write(root.join(day), format!("{THOUGHT}\n")).unwrap();
    let mut h = Check::new(output, 390., 506.);
    h.choose(&root);
    h.update(|_, w, _| w.activate_window());
    h.row(day);
    h.advance(150);
    select(&mut h, THOUGHT);
    h.key("cmd-shift-p");
    filter(&mut h, "extract selection");
    h.key("enter");
    filter(&mut h, "Map reading");
    h.capture("knowledge-extract-compact.png");
    h.key("alt-enter");
    h.update(|app, w, cx| {
        assert!(!app.chrome.sheet_open());
        assert_eq!(app.file.path.as_ref(), Some(&root.join("Map reading.md")));
        let ed = app.editor.read(cx);
        assert!(ed.has_focus(w));
        let at = ed.input.text().find(THOUGHT).unwrap();
        assert_eq!(ed.input.range(), at..at);
    });
    h.key("ctrl-shift-tab");
    assert_eq!(text(&mut h), "[Map reading](./Map%20reading.md)\n");
    h.key("cmd-z");
    assert_eq!(text(&mut h), format!("{THOUGHT}\n"));
}

fn week_later() {
    // The second session finds the extracted note using only files on disk.
    use chrono::{Days, Local};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("Studio");
    let journal = root.join("Journal");
    fs::create_dir_all(&journal).unwrap();
    fs::write(root.join("Design.md"), DESIGN).unwrap();
    let week = Local::now().date_naive() - Days::new(7);
    let date = format!("{week}.md");
    let origin = journal.join(&date);
    let idea = journal.join("Night vision.md");
    let session = || {
        let mut h = Check::new(None, 1260., 760.);
        h.choose(&root);
        h.update(|app, w, _| {
            w.activate_window();
            app.explorer.daily_directory = "Journal".into();
        });
        h.row("Design.md");
        h
    };
    fs::write(&origin, format!("{THOUGHT}\n")).unwrap();
    let mut h = session();
    click_command(&mut h, "review daily notes");
    h.query(THOUGHT);
    h.key("enter");
    h.update(|app, _, cx| {
        assert_eq!(app.file.path.as_ref(), Some(&origin));
        let ed = app.editor.read(cx);
        assert_eq!(&ed.input.text()[ed.input.range()], THOUGHT);
    });
    h.key("cmd-shift-p");
    filter(&mut h, "extract selection");
    h.key("enter");
    filter(&mut h, "Night vision");
    h.key("enter");
    let linked = "[Night vision](./Night%20vision.md)";
    assert_eq!(text(&mut h), format!("{linked}\n"));
    assert_eq!(
        fs::read_to_string(&idea).unwrap(),
        format!("From [{week}](./{date})\n\n{THOUGHT}")
    );
    h.key("cmd-s");
    assert_eq!(fs::read_to_string(&origin).unwrap(), format!("{linked}\n"));
    drop(h);

    let mut h = session();
    h.key("cmd-p");
    h.query("effect of red light");
    h.key("enter");
    h.update(|app, _, _| assert_eq!(app.file.path.as_ref(), Some(&idea)));
    h.key("cmd-shift-p");
    filter(&mut h, "show backlinks");
    h.key("enter");
    h.advance(125);
    h.key("down");
    h.key("enter");
    h.update(|app, w, cx| {
        assert_eq!(app.file.path.as_ref(), Some(&origin));
        let ed = app.editor.read(cx);
        assert!(ed.has_focus(w));
        assert_eq!(&ed.input.text()[ed.input.range()], linked);
    });
    h.key("cmd-alt-left");
    h.update(|app, w, cx| {
        assert_eq!(app.file.path.as_ref(), Some(&idea));
        let ed = app.editor.read(cx);
        assert!(ed.has_focus(w));
        assert_eq!(&ed.input.text()[ed.input.range()], "effect of red light");
    });
}

pub(in crate::standalone::chrome::commands) fn run(output: Option<PathBuf>) {
    week_later();
    compact(output.clone());
    cancel_in_split();
    extract(output);
    println!("Passed daily review, linked-note extraction, split cancellation and Undo.");
}

#[cfg(test)]
mod tests {
    #[test]
    fn knowledge_compact_extract_opens_the_linked_note_and_preserves_undo() {
        super::compact(None);
    }

    #[test]
    fn knowledge_week_later_reviews_extracts_and_finds_the_source_after_restart() {
        super::week_later();
    }

    #[test]
    fn knowledge_extract_cancel_in_dirty_split_restores_the_original_selection() {
        super::cancel_in_split();
    }

    #[test]
    fn knowledge_extract_cancel_mouse_undo_and_save() {
        super::extract(None);
    }
}

#[cfg(test)]
mod boundaries {
    use super::{Check, PlainTextEditor, Selection, fs};

    #[test]
    fn knowledge_extraction_menu_and_command_agree_on_byte_limit() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join("Origin.md"), "short note").unwrap();
        let mut h = Check::new(None, 880., 604.);
        h.choose(&root);
        h.row("Origin.md");
        h.update(|app, _, cx| {
            let limit = PlainTextEditor::MAX_MARKDOWN_SELECTION_BYTES;
            app.editor.update(cx, |ed, _| {
                let text = "a".repeat(limit + 1);
                ed.input.replace(None, &text).unwrap();
            });
            for n in [limit - 1, limit, limit + 1] {
                app.editor.update(cx, |ed, _| {
                    let session = &mut ed.input.session;
                    session
                        .select(session.snapshot().revision, Selection::range(0, n))
                        .unwrap();
                    assert_eq!(ed.can_extract_text(), n <= limit);
                });
                assert_eq!(app.can_extract_selection(cx), n <= limit);
            }
        });
    }
}
