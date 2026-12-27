mod context;
use super::*;

impl Host {
    fn status(&mut self, label: &str, words: Option<usize>) {
        self.update(|app, _, cx| assert_eq!(app.read_status(cx), (label, words)));
    }

    fn selection_in_commands(&mut self) -> Option<(&'static str, String, bool)> {
        self.update(|app, _, cx| app.selected_command(cx))
    }

    fn in_commands(&mut self) -> bool {
        self.update(|app, _, _| app.chrome.sheet_open())
    }
}

#[test]
fn footer_counts_coalesce_drafts_and_never_publish_the_previous_tab_or_board() {
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        "A.md",
        "# Moon\n\n[one](https://two.example)\n\n~~~\ncode here\n~~~",
    );
    put(dir.path(), "B.md", "Other");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.status("Saved", None);
    h.persist();
    h.status("Saved", Some(2));
    h.keys("x space y space");
    h.status("Unsaved", Some(2));
    h.another("B.md");
    h.status("Saved", None);
    h.persist();
    h.status("Saved", Some(1));
    h.keys("ctrl-tab");
    h.persist();
    h.status("Unsaved", Some(4));
    h.keys("cmd-s");
    h.status("Saved", Some(4));
    h.keys("cmd-alt-t");
    h.persist();
    h.status("Saved", None);
    h.keys("cmd-alt-t");
    h.persist();
    h.status("Saved", Some(4));
}

#[test]
fn commands_rank_phrases_route_typing_and_execute_markdown_in_the_original_selection() {
    let mut h = Host::new();
    h.keys("m o o n cmd-a cmd-shift-p");
    assert_eq!(
        h.selection_in_commands(),
        Some(("Search files", "".into(), false))
    );
    h.keys("i n s e r t space h e a d i n g space 2");
    let result = Some(("Insert Heading 2", "insert heading 2".into(), false));
    assert_eq!(h.selection_in_commands(), result);
    h.keys("cmd-t cmd-b cmd-shift-t cmd-w");
    assert_eq!(h.text(), "moon");
    assert_eq!(h.selection_in_commands(), result);
    h.keys("cmd-a z z z z");
    assert!(h.in_commands());
    assert_eq!(h.selection_in_commands(), None);
    h.keys("enter cmd-z");
    assert!(h.in_commands());
    assert_eq!(h.text(), "moon");
    h.keys("cmd-a h 2 enter");
    assert!(!h.in_commands());
    assert_eq!(h.text(), "## moon");
    h.keys("cmd-z");
    assert_eq!(h.text(), "moon");
    h.keys("cmd-shift-p n e w space t a b enter");
    h.update(|app, _, _| assert_eq!(app.tabs.order().count(), 2));
}

#[test]
fn command_picker_switches_with_search_and_help_and_restores_focus() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-p cmd-shift-p");
    assert!(h.in_commands());
    h.update(|app, _, _| assert!(app.explorer.picker.is_none()));
    h.keys("down up");
    assert_eq!(h.selection_in_commands().unwrap().0, "Search files");
    h.search_shortcuts();
    h.keys("b o l d");
    assert_eq!(
        h.selection_in_commands(),
        Some(("Bold", "bold".into(), true))
    );
    h.keys("enter");
    assert!(h.in_commands());
    h.keys("escape");
    h.update(|app, w, _| assert!(app.explorer.focus.is_focused(w)));
    h.keys("cmd-shift-p cmd-p");
    assert!(!h.in_commands());
    h.update(|app, _, _| assert!(app.explorer.picker.is_some()));
    h.keys("escape cmd-shift-p cmd-shift-p");
    assert!(!h.in_commands());
    h.update(|app, w, _| assert!(app.explorer.focus.is_focused(w)));
}

#[test]
fn file_commands_use_the_note_not_the_files_selection_and_move_has_a_return_path() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    put(dir.path(), "B.md", "two");
    put(dir.path(), "Other/C.md", "three");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("ctrl-cmd-e end cmd-shift-p b o o k m a r k enter");
    h.update(|app, _, _| assert_eq!(app.explorer.bookmarks[0].as_ref(), Path::new("A.md")));
    h.keys("cmd-shift-p m o v e space t o space f o l d e r enter");
    h.update(|app, _, _| {
        assert_eq!(
            app.explorer.picker.as_ref().unwrap().moving[0]
                .path
                .as_ref(),
            Path::new("A.md")
        )
    });
    h.keys("escape");
    assert_eq!(
        h.selection_in_commands(),
        Some(("Move to folder", "move to folder".into(), false))
    );
    h.keys("enter x backspace");
    assert!(!h.in_commands());
    h.keys("backspace");
    assert!(h.in_commands());
    h.keys("cmd-a r e n a m e enter");
    assert_eq!(h.name().as_deref(), Some("A"));
    h.keys("escape");
    assert_eq!(h.text(), "one");
}

#[test]
fn nested_move_preserves_keyboard_focus_and_temporary_files_until_both_sheets_close() {
    use crate::standalone::chrome::Edge;
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-shift-f ctrl-cmd-e cmd-shift-p m o v e space t o space f o l d e r enter");
    h.update(|app, _, _| assert!(app.explorer.picker.is_some()));
    h.keys("escape escape");
    h.update(|app, w, _| {
        assert_eq!(app.chrome.edge(), Some(Edge::Files));
        assert!(app.explorer.focus.is_focused(w));
    });
    h.keys("escape x");
    assert_eq!(h.text(), "xone");
    h.keys("f7 cmd-shift-p m o v e space t o space f o l d e r enter backspace escape");
    h.update(|app, w, _| {
        assert_eq!(
            app.chrome.keyboard(w),
            Some(crate::standalone::chrome::KeyTarget::Tabs)
        );
    });
    h.keys("escape y");
    assert_eq!(h.text(), "xyone");
}

#[test]
fn disabled_markdown_commands_cannot_change_read_only_notes_plain_text_or_the_board() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    for setup in [
        "ctrl-cmd-r",
        "ctrl-cmd-r cmd-shift-p p l a i n space t e x t enter",
        "cmd-alt-t",
    ] {
        h.keys(setup);
        h.keys("cmd-shift-p i n s e r t space h e a d i n g space 1 enter");
        assert_eq!(h.selection_in_commands().unwrap().0, "Insert Heading 1");
        assert_eq!(h.text(), "one");
        h.keys("escape");
    }
    h.update(|app, _, _| assert!(app.tasks.shown));
}

#[test]
fn keyboard_tabs_follow_their_own_pane_wrap_and_never_type_in_a_background_note() {
    use crate::standalone::chrome::KeyTarget;
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    put(dir.path(), "B.md", "two");
    put(dir.path(), "C.md", "three");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.another("B.md");
    h.mirror();
    h.another("C.md");
    h.keys("f7 home");
    assert_eq!(h.text(), "two");
    h.keys("right");
    assert_eq!(h.text(), "three");
    h.keys("right");
    assert_eq!(h.text(), "two");
    h.keys("left cmd-a cmd-b x");
    assert_eq!(h.text(), "three");
    h.keys("tab home");
    assert_eq!(h.text(), "one");
    h.keys("end");
    assert_eq!(h.text(), "two");
    h.keys("cmd-shift-p escape");
    h.update(|app, w, _| assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Tabs)));
    h.keys("shift-tab enter x");
    assert_eq!(h.text(), "xthree");
    h.keys("cmd-alt-t f7 right");
    assert_eq!(h.text(), "one");
    h.keys("home");
    h.update(|app, _, _| assert!(app.tasks.shown));
    h.keys("end escape");
    h.update(|app, w, cx| assert!(!app.tasks.shown && app.editor.read(cx).has_focus(w)));
}

#[test]
fn keyboard_splitters_resize_one_pair_reset_and_recover_focus_after_a_window_shrinks() {
    use crate::standalone::chrome::KeyTarget;
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    let mut h = Host::new();
    h.cx.simulate_window_resize(h.window.into(), size(px(1520.), px(760.)));
    h.choose(dir.path());
    h.open("A.md");
    h.mirror();
    h.keys("cmd-alt-i f8");
    h.update(|app, w, _| assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Files)));
    h.keys("right right");
    h.update(|app, _, _| assert_eq!(app.explorer.width, 320.));
    h.keys("home");
    h.update(|app, _, _| assert_eq!(app.explorer.width, 220.));
    h.keys("enter tab");
    let width = h.update(|app, w, _| {
        assert_eq!(app.explorer.width, 300.);
        assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Pair(0)));
        f32::from(app.tabs.panes[0].bounds.get().size.width)
    });
    h.keys("left");
    h.update(|app, _, _| assert_eq!(app.tabs.panes[0].bounds.get().size.width, px(width - 10.)));
    h.keys("end");
    h.update(|app, _, _| assert!(app.tabs.panes[0].bounds.get().size.width > px(width)));
    h.keys("enter tab left");
    h.update(|app, w, _| {
        assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Inspector));
        assert_eq!(app.inspector.width(), Some(330.));
    });
    h.keys("end");
    h.update(|app, _, _| assert_eq!(app.inspector.width(), Some(520.)));
    h.keys("enter shift-tab");
    h.update(|app, w, _| {
        assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Pair(0)));
        assert_eq!(app.inspector.width(), Some(320.));
        assert_eq!(app.tabs.panes[0].bounds.get().size.width, px(width));
    });
    h.cx.simulate_window_resize(h.window.into(), size(px(380.), px(580.)));
    h.draw();
    h.update(|app, w, _| assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Pair(0))));
    h.cx.simulate_window_resize(h.window.into(), size(px(320.), px(580.)));
    h.draw();
    h.update(|app, w, _| assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Pair(0))));
    // The rail takes 40 px. Two 64 px headers and a divider still fit at 169.
    h.cx.simulate_window_resize(h.window.into(), size(px(169.), px(580.)));
    h.draw();
    h.update(|app, w, _| {
        assert!(!app.tabs.combined());
        assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Pair(0)));
    });
    h.cx.simulate_window_resize(h.window.into(), size(px(168.), px(580.)));
    h.draw();
    h.update(|app, w, cx| {
        assert!(app.tabs.combined());
        assert!(app.chrome.keyboard(w).is_none());
        assert!(app.editor.read(cx).has_focus(w));
    });
}

mod shortcut_search;
