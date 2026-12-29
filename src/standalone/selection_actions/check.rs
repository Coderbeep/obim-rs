//! Exercise the real margin controls in a virtual workspace, without a model server.
use super::*;
use explorer::check::Check;
use std::fs;

const TASK: &str = "Send the observation log by Friday.";
const LINES: &str = "Check battery levels\nPack the telescope";
const NOTE: &str = "# Field notes\n\nSend the observation log by Friday.\n\nCheck battery levels\nPack the telescope\n";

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
        assert_eq!(offer.actions, expected);
        let rect = marker::bounds(app.editor.read(cx), expected.len()).unwrap();
        let body = app.tabs.panes[0].body.get();
        assert!(rect.right() <= body.right() - px(ui::metrics::SCROLLBAR_WIDTH));
        point(rect.center().x, rect.center().y - px(15.))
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
    let at = first(&mut host, &[Action::Checklist, Action::NumberedList]);
    host.capture("selection-lists-dark.png");
    let old = host.update(|app, _, _| app.selection_actions.as_ref().unwrap().target.clone());
    host.click(at.x.into(), at.y.into());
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
        app.decisions.selection = false;
        cx.notify();
    });
    host.draw();
    select(&mut host, TASK);
    host.update(|app, _, _| assert!(app.selection_actions.is_none()));
}
