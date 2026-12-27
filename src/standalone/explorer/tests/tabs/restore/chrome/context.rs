use super::*;

// Exercise the real sheet, including filtering, the disabled Enter guard
// and focus handoff to the registered native menu action.
fn select(h: &mut Host, label: &str, enabled: bool) {
    let keys = label
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c == ' ' {
                "space".into()
            } else {
                c.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    h.keys(&format!("cmd-shift-p {keys}"));
    let selected = h.update(|app, _, cx| {
        app.selected_command_details(cx)
            .map(|(name, _, _, _, active)| (name, active))
    });
    assert_eq!(selected, Some((label, enabled)));
    if !enabled {
        h.keys("enter");
        assert!(h.in_commands(), "{label}");
        h.keys("escape");
    }
}

#[test]
fn task_board_find_uses_the_board_search_and_leaves_the_note_alone() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "draft");
    put(dir.path(), "B.md", "---\ntype: task\n---\n- [ ] red\n");
    put(dir.path(), "C.md", "---\ntype: task\n---\n- [ ] green\n");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-alt-t");
    select(&mut h, "Find tasks", true);
    h.keys("enter g r e e n");
    assert_eq!(h.text(), "draft");
    h.keys("enter enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("C.md")));
}

#[test]
fn table_commands_follow_the_cell_and_use_the_editors_undo_history() {
    let dir = tempfile::tempdir().unwrap();
    let source = "Notes\n\n| Name | Qty |\n| --- | --- |\n| Blue | 10 |\n| Red | 20 |\n";
    let path = put(dir.path(), "Table.md", source);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Table.md");
    let at = source.find("Blue").unwrap();
    h.update(|app, _, cx| app.editor.update(cx, |e, cx| e.go_to_offset(at, cx)));
    h.draw();
    select(&mut h, "Move column left", false);
    select(&mut h, "Move row down", true);
    h.keys("enter");
    let moved = h.text();
    assert!(moved.find("Blue").unwrap() > moved.find("Red").unwrap());
    assert_eq!(fs::read_to_string(path).unwrap(), source);
    select(&mut h, "Move row down", false);
    select(&mut h, "Undo", true);
    h.keys("enter");
    assert_eq!(h.text(), source);
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.range(), at..at));
    select(&mut h, "Redo", true);
    h.keys("enter");
    assert_eq!(h.text(), moved);
    h.keys("ctrl-cmd-r");
    select(&mut h, "Delete table", false);
    assert_eq!(h.text(), moved);
}

#[test]
fn plain_text_and_source_only_offer_supported_editor_actions() {
    let mut h = Host::new();
    select(&mut h, "Undo", false);
    select(&mut h, "Redo", false);
    select(&mut h, "Use plain text", true);
    h.keys("enter");
    for label in [
        "Toggle Markdown source",
        "Copy code block",
        "Next heading",
        "Focus preview controls",
    ] {
        select(&mut h, label, false);
    }
    select(&mut h, "Use Markdown", true);
    h.keys("enter ctrl-cmd-/");
    select(&mut h, "Focus preview controls", false);
    select(&mut h, "Toggle Markdown source", true);
    h.keys("enter");
    assert_eq!(
        h.update(|app, _, cx| app.editor.read(cx).mode()),
        EditorMode::Markdown
    );
}

#[test]
fn cycle_and_reopen_require_another_tab_or_a_closed_file() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    put(dir.path(), "B.md", "two");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    select(&mut h, "Next tab", false);
    select(&mut h, "Reopen closed tab", false);
    h.another("B.md");
    select(&mut h, "Previous tab", true);
    h.keys("enter");
    assert_eq!(h.text(), "one");
    h.keys("cmd-w");
    select(&mut h, "Reopen closed tab", true);
    h.keys("enter");
    assert_eq!(h.text(), "one");
    select(&mut h, "Reopen closed tab", false);
}
