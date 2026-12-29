//! Exercise the real margin controls in a virtual workspace, without a model server.
use super::*;
use explorer::check::Check;
use std::fs;

const TASK: &str = "Send the observation log by Friday.";
const LINES: &str = "Check battery levels\nPack the telescope";
const NOTE: &str = "# Field notes\n\nSend the observation log by Friday.\n\nCheck battery levels\nPack the telescope\n\nx² + y² = r²\n";

fn select(host: &mut Check, text: &str) {
    let at = NOTE.find(text).unwrap();
    host.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            editor.go_to_offset(at, cx);
            editor.input.select(at + text.len(), true).unwrap();
            cx.notify();
        });
    });
    host.draw();
    host.advance(260);
}

fn first(host: &mut Check, expected: &[Action]) -> Point<Pixels> {
    host.update(|app, _, cx| {
        let offer = app.selection_actions.as_ref().unwrap();
        assert_eq!(offer.prepared.actions, expected);
        let rect = marker::bounds(app.editor.read(cx), expected.len()).unwrap();
        let body = app.tabs.panes[0].body.get();
        assert!(rect.right() <= body.right() - px(ui::metrics::SCROLLBAR_WIDTH));
        point(
            rect.center().x,
            rect.center().y - px(if expected.len() > 1 { 15. } else { 0. }),
        )
    })
}

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap().join("Observatory");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("Plan.md"), NOTE).unwrap();
    let mut host = Check::new(output, 980., 650.);
    host.update(|app, w, _| {
        app.decisions.selection = true;
        app.decisions.kev = false;
        w.activate_window();
    });
    host.choose(&folder);
    host.row("Plan.md");
    select(&mut host, TASK);
    let at = first(&mut host, &[Action::NewTask, Action::Checklist]);
    host.capture("selection-task.png");
    host.click(at.x.into(), at.y.into());
    host.update(|app, _, _| assert!(app.tasks.editing() && app.selection_actions.is_none()));
    host.key("cmd-c");
    host.update(|_, _, cx| assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), TASK));
    host.key("escape");

    host.update(|app, _, cx| app.appearance(Some(true), cx));
    select(&mut host, LINES);
    let at = first(&mut host, &[Action::Checklist]);
    host.capture("selection-lists-dark.png");
    let old = host.update(|app, _, _| app.selection_actions.as_ref().unwrap().target.clone());
    host.click(at.x.into(), at.y.into());
    host.capture("selection-list-preview.png");
    host.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
        assert_eq!(
            app.selection_actions.as_ref().unwrap().preview,
            Some(Action::Checklist)
        );
    });
    host.key("left");
    host.update(|app, _, cx| {
        assert_eq!(
            app.selection_actions.as_ref().unwrap().preview,
            Some(Action::NumberedList)
        );
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
    });
    host.key("right");
    host.key("enter");
    host.update(|app, _, cx| {
        let checklist = "- [ ] Check battery levels\n- [ ] Pack the telescope";
        assert_eq!(
            app.editor.read(cx).input.text(),
            NOTE.replace(LINES, checklist)
        );
    });
    host.key("cmd-z");
    host.advance(260);
    host.update(|app, w, cx| {
        // A callback from the previous revision must not act on restored text.
        app.apply_selection_action(&old, Action::Checklist, w, cx);
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
    });
    host.update(|app, _, cx| app.appearance(Some(false), cx));
    let equation = "x² + y² = r²";
    select(&mut host, equation);
    let at = first(&mut host, &[Action::Equation]);
    host.click(at.x.into(), at.y.into());
    host.capture("selection-math-preview.png");
    host.key("escape");
    host.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
        assert!(app.selection_actions.as_ref().unwrap().preview.is_none());
    });
    host.click(at.x.into(), at.y.into());
    host.key("enter");
    host.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.text(),
            NOTE.replace(equation, "$$\nx^{2} + y^{2} = r^{2}\n$$")
        )
    });
    host.key("cmd-z");
    host.update(|app, _, cx| {
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
        app.decisions.selection = false;
        cx.notify();
    });
    host.draw();
    select(&mut host, TASK);
    host.update(|app, _, _| assert!(app.selection_actions.is_none()));
}

// The regular UI suite is offline. The opt-in benchmark also goes through
// actual selection observation, background delivery, mouse hit testing and
// the editable New Task dialog with a commitment missed by the lexical rule.
#[cfg(test)]
pub(in crate::standalone) fn live_kev(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap();
    let line = "Anna has to finish the draft by Friday.";
    fs::write(folder.join("Follow-up.md"), line).unwrap();
    let mut host = Check::new(output, 980., 650.);
    host.choose(&folder);
    host.row("Follow-up.md");
    host.update(|app, w, cx| {
        app.decisions.kev = true;
        w.activate_window();
        app.editor.update(cx, |editor, cx| {
            editor.go_to_offset(0, cx);
            editor.input.select(line.len(), true).unwrap();
            cx.notify();
        });
    });
    host.draw();
    host.advance(300);
    let at = first(&mut host, &[Action::NewTask, Action::Checklist]);
    host.capture("kev-task.png");
    host.click(at.x.into(), at.y.into());
    host.update(|app, _, cx| {
        assert!(app.tasks.editing());
        assert_eq!(app.editor.read(cx).input.text(), line);
    });
    host.key("cmd-c");
    host.update(|_, _, cx| assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), line));
    host.key("escape");
}
