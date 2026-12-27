//! Run the renderer's public command names through real native keyboard
//! routing. Each fixture has a private temporary workspace.
use super::*;

fn paste(h: &mut Host, text: &str) {
    h.cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned())));
    h.keys("cmd-a cmd-v");
}

fn command(h: &mut Host, query: &str, expected: &str, enabled: bool) {
    paste(h, query);
    let row = h
        .update(|app, _, cx| app.selected_command_details(cx))
        .unwrap_or_else(|| panic!("missing {query}"));
    assert_eq!(row.0, expected, "query {query}");
    assert_eq!(row.4, enabled, "{row:?}");
}

#[test]
fn command_center_exposes_workspace_actions_and_markdown_insert() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Lunar");
    let mut h = Host::new();
    h.keys("cmd-shift-p");
    for name in ["Export as PDF", "Import article"] {
        command(&mut h, name, name, false);
    }
    h.keys("escape");
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-shift-p");
    for name in [
        "Search files",
        "Open settings",
        "Show keyboard shortcuts",
        "Enter focus mode",
        "New folder",
        "Open in new pane",
        "Duplicate",
        "Move to folder",
        "Rename",
        "Add bookmark",
        "Show in file manager",
        "Move to Trash",
        "New note",
        "Open today's note",
        "Export as PDF",
        "Insert Heading 1",
        "Insert Heading 2",
        "Insert Heading 3",
        "Insert Heading 4",
        "Insert Heading 5",
        "Insert Heading 6",
        "Insert Table",
        "Insert Image",
        "Insert Link",
        "Insert Bullet List",
        "Insert Numbered List",
        "Insert Task List",
        "Insert Quote",
        "Insert Code Block",
        "Insert Divider",
        "New task",
        "Open Task Board",
        "Import article",
    ] {
        command(&mut h, name, name, true);
    }
    for (query, expected) in [
        ("doi", "Import article"),
        ("print", "Export as PDF"),
        ("configure", "Open settings"),
        ("citation", "Insert Quote"),
        ("preformatted", "Insert Code Block"),
        ("media", "Insert Image"),
    ] {
        command(&mut h, query, expected, true);
    }
    h.keys("escape");
    assert_eq!(h.text(), "Lunar");
}

#[test]
fn repository_metadata_does_not_activate_source_control_actions() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Lunar");
    let metadata = put(dir.path(), ".git/HEAD", "ref: refs/heads/main\n");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    for key in ["cmd-shift-p", "cmd-,", "cmd-, cmd-f"] {
        h.keys(key);
        for command in [
            "Open version history",
            "File history",
            "Stage file",
            "Discard file changes",
            "Sync now",
        ] {
            paste(&mut h, command);
            let name = h.update(|app, _, cx| app.selected_command(cx).map(|selection| selection.0));
            assert_ne!(name, Some(command));
        }
        h.keys("escape");
    }
    assert_eq!(
        fs::read_to_string(metadata).unwrap(),
        "ref: refs/heads/main\n"
    );
    assert_eq!(h.text(), "Lunar");
}

#[test]
fn command_center_import_checks_references_and_escape_preserves_the_parent_query() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Paper.md", "draft");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Paper.md");
    h.keys("cmd-shift-p a r x i v enter");
    command(
        &mut h,
        "https://example.com/paper.pdf",
        "Import article",
        true,
    );
    h.keys("enter");
    command(
        &mut h,
        "https://arxiv.org/abs/1706.03762",
        "Import article",
        true,
    );
    command(&mut h, "10.1000/example", "Import article", true);
    h.keys("escape");
    assert_eq!(
        h.update(|app, _, cx| app.selected_command(cx)),
        Some(("Import article", "arxiv".into(), false))
    );
    h.keys("escape cmd-a q");
    assert_eq!(h.text(), "q");
    assert!(!h.cx.has_pending_prompt());
}

#[test]
fn command_center_exports_the_live_draft_and_cancellation_leaves_the_note_dirty() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", "saved");
    let dest = dir.path().join("A.pdf");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-a l i v e cmd-shift-p p r i n t enter");
    h.update(|app, _, _| assert!(app.chrome.export_open() && !app.busy));
    h.keys("enter");
    h.cx.simulate_new_path_selection(|_| None);
    h.draw();
    assert!(!dest.exists());
    h.update(|app, _, _| assert!(app.chrome.export_open() && !app.busy));
    h.keys("escape cmd-shift-p e x p o r t enter enter");
    h.cx.simulate_new_path_selection(|_| Some(dest.clone()));
    h.draw();
    h.update(|app, _, _| assert!(!app.chrome.export_open() && !app.busy));
    assert!(lopdf::Document::load(dest).unwrap().get_pages().len() == 1);
    assert_eq!(fs::read_to_string(path).unwrap(), "saved");
    assert_eq!(h.text(), "live");
    h.update(|app, _, cx| assert!(app.changed(cx)));
}
