use super::*;
use gpui::ClipboardItem;
use obim_native_editor::{Selection, Session};

fn note(text: &str) -> Host {
    let mut h = Host::new();
    h.update(|app, w, cx| {
        let session = Session::new("Details".into(), text);
        app.present((Document::blank().0, session), None, false, w, cx);
    });
    h.draw();
    h
}

fn edit(h: &mut Host, key: Option<&str>) {
    h.update(|app, w, cx| app.edit_property(key, w, cx));
    h.draw();
}

fn paste(h: &mut Host, s: &str) {
    h.cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(s.to_owned())));
    h.keys("cmd-v");
}

fn field_text(h: &mut Host) -> String {
    h.update(|app, w, cx| {
        let input = app.property_controls(cx).0.upgrade().unwrap();
        assert!(input.read(cx).has_focus(w));
        input.read(cx).input.text()
    })
}

fn source(h: &mut Host, editing: bool) {
    h.update(|app, w, cx| {
        app.editor.update(cx, |e, cx| {
            e.set_frontmatter_source(editing, cx);
            e.focus(w, cx);
        });
    });
    h.draw();
}

#[test]
fn details_field_history_clipboard_and_shortcuts_never_change_the_note() {
    let original = "---\nstatus: Open\n---\nBody";
    let mut h = note(original);
    edit(&mut h, Some("status"));
    h.keys("x cmd-z");
    assert_eq!(field_text(&mut h), "Open");
    h.keys("cmd-shift-z");
    assert_eq!(field_text(&mut h), "x");
    h.keys("cmd-a cmd-c cmd-x cmd-v cmd-b cmd-shift-k");
    assert_eq!(field_text(&mut h), "x");
    assert_eq!(h.text(), original);
    h.keys("cmd-a");
    paste(&mut h, "Done");
    assert_eq!(field_text(&mut h), "Done");
    h.keys("enter");
    assert_eq!(h.text(), original.replace("Open", "\"Done\""));
    h.keys("cmd-z");
    assert_eq!(h.text(), original);
}

#[test]
fn details_opening_fence_and_complete_paste_are_distinct() {
    let mut h = note("");
    h.keys("- - -");
    assert_eq!(h.text(), "---\n---\n");
    assert_eq!(field_text(&mut h), "");
    h.keys("t a g s tab a enter");
    assert_eq!(h.text(), "---\ntags: [\"a\"]\n---\n");
    let mut h = note("Body");
    let header = "---\n# keep\n'status': Draft\n---\n";
    paste(&mut h, header);
    assert_eq!(h.text(), format!("{header}Body"));
    h.update(|app, w, cx| {
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(
            app.editor.read(cx).input.session.protected_prefix(),
            header.len()
        );
    });
    h.keys("cmd-z");
    assert_eq!(h.text(), "Body");
    let mut h = note("\r\nBody");
    h.keys("- - -");
    assert_eq!(h.text(), "---\r\n---\r\nBody");
}

#[test]
fn details_empty_yaml_makes_space_on_the_first_input_only() {
    for newline in ["\n", "\r\n"] {
        let original = format!("---{newline}---{newline}Body");
        let mut h = note(&original);
        source(&mut h, true);
        assert_eq!(h.text(), original);
        h.keys("x");
        assert_eq!(h.text(), format!("---{newline}x{newline}---{newline}Body"));
        h.keys("cmd-z");
        assert_eq!(h.text(), original);
        h.keys("enter");
        assert_eq!(h.text(), format!("---{newline}{newline}---{newline}Body"));
        h.keys("cmd-z");
        paste(&mut h, "title: Maps\n");
        assert_eq!(
            h.text(),
            format!("---{newline}title: Maps{newline}---{newline}Body")
        );
        h.keys("x");
        assert!(h.text().contains("Mapsx"));
        source(&mut h, false);
        assert_eq!(
            h.update(|app, _, cx| app.editor.read(cx).input.range().start),
            h.text().find("Body").unwrap()
        );
    }
}

#[test]
fn details_up_requires_a_single_caret_on_the_first_visual_line() {
    let mut h = note("---\nstatus: open\n---\n\nbody");
    h.keys("cmd-end up");
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    h.keys("up");
    h.update(|app, w, cx| assert!(!app.editor.read(cx).has_focus(w)));
    h.keys("up enter");
    assert_eq!(field_text(&mut h), "open");
    h.keys("escape escape");
    let mut h = note(&"wrapped text ".repeat(120));
    h.keys("cmd-end up");
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    h.keys("cmd-up shift-right up");
    h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    h.keys("cmd-up right up");
    assert_eq!(field_text(&mut h), "");
}

#[test]
fn details_tags_commit_atomically_and_keep_a_pending_add_while_editing() {
    let mut h = note("---\ntags: [desk, sea]\n---\nBody");
    edit(&mut h, Some("tags"));
    paste(&mut h, "two, words");
    h.keys("enter");
    assert_eq!(
        h.text(),
        "---\ntags: [\"desk\", \"sea\", \"two, words\"]\n---\nBody"
    );
    h.keys("s u n home left");
    assert_eq!(field_text(&mut h), "two, words");
    h.keys("x enter");
    assert_eq!(field_text(&mut h), "sun");
    h.keys("enter backspace");
    assert_eq!(h.text(), "---\ntags: [\"desk\", \"sea\", \"x\"]\n---\nBody");
    h.keys("s e a enter");
    assert_eq!(field_text(&mut h), "sea");
    h.keys("escape");
    assert_eq!(h.text(), "---\ntags: [\"desk\", \"sea\", \"x\"]\n---\nBody");
}

#[test]
fn details_suggestion_navigation_respects_literal_input_and_escape() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "---\ncolor: cream\n---\nBody");
    put(dir.path(), "B.md", "---\ncolor: blue\n---\nBody");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    edit(&mut h, Some("color"));
    h.keys("b escape l");
    assert_eq!(field_text(&mut h), "bl");
    h.keys("enter");
    assert!(h.text().contains("color: \"bl\""));
    edit(&mut h, Some("color"));
    h.keys("b l u down enter");
    assert!(h.text().contains("color: \"blue\""));
    edit(&mut h, None);
    h.keys("c o l o r tab");
    assert_eq!(field_text(&mut h), "color");
    h.keys("cmd-a t y p e enter");
    assert_eq!(field_text(&mut h), "type");
    assert!(!h.text().contains("type:"));
}

#[test]
fn task_link_keys_cannot_be_suggested_or_added_as_generic_properties() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Body");
    put(
        dir.path(),
        "B.md",
        "---\ntype: task\nobim-task-id: own\ntask-depends-on: [other]\nowner: Ada\n---\n",
    );
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    edit(&mut h, None);
    let options = h.update(|app, _, _| app.property_suggestions());
    assert!(options.iter().any(|name| name == "owner"));
    for key in ["obim-task-id", "task-depends-on"] {
        assert!(!options.iter().any(|name| name == key));
        h.keys("cmd-a");
        paste(&mut h, key);
        h.keys("enter");
        assert_eq!(field_text(&mut h), key);
        assert_eq!(h.text(), "Body");
    }
}

#[test]
fn task_link_keys_are_skipped_by_row_actions_but_available_in_edit_yaml() {
    let src = "---\ntype: task\nobim-task-id: broken\na: one\ntask-depends-on: [other]\nb: two\n---\nBody";
    let mut h = note(src);
    for key in ["obim-task-id", "task-depends-on"] {
        edit(&mut h, Some(key));
        h.update(|app, _, _| assert!(!app.details.has_pending_input()));
    }
    h.keys("up home down shift-f10 down enter");
    let after = src.replace("a: one\n", "");
    assert_eq!(h.text(), after);
    h.keys("left");
    assert_eq!(field_text(&mut h), "b");
    h.keys("escape escape");
    h.update(|app, w, cx| app.set_details_yaml(true, w, cx));
    h.draw();
    h.keys("cmd-a");
    let repaired = after.replace("broken", "8f31ae74-16a7-4a2d-b6f3-20f1ea4ec03b");
    paste(&mut h, &repaired);
    h.update(|app, w, cx| app.set_details_yaml(false, w, cx));
    assert_eq!(h.text(), repaired);
}

#[test]
fn details_priority_opens_on_saved_value_and_project_clear_removes_key() {
    let src = "---\ntype: Task\ntask-priority: medium\ntask-project: Lab\n---\nBody";
    let mut h = note(src);
    edit(&mut h, Some("task-priority"));
    h.keys("down enter");
    assert_eq!(h.text(), src.replace("medium", "\"low\""));
    edit(&mut h, Some("task-project"));
    h.keys("backspace enter");
    assert_eq!(
        h.text(),
        src.replace("medium", "\"low\"")
            .replace("task-project: Lab\n", "")
    );
    h.keys("cmd-z cmd-z");
    assert_eq!(h.text(), src);
}

#[test]
fn details_inspector_edits_status_and_tags_and_keeps_source_jumps() {
    let src = "---\nstatus: Draft # note\ntags: []\nother: {nested: value}\n---\nBody";
    let mut h = note(src);
    h.keys("ctrl-cmd-i right right right home space");
    assert_eq!(field_text(&mut h), "Draft");
    h.keys("d o n e enter");
    assert_eq!(h.text(), src.replace("Draft", "\"done\""));
    h.keys("down space");
    assert_eq!(field_text(&mut h), "");
    h.keys("s k y enter");
    assert_eq!(
        h.text(),
        src.replace("Draft", "\"done\"").replace("[]", "[\"sky\"]")
    );
    h.keys("cmd-z cmd-z");
    assert_eq!(h.text(), src);
    h.keys("home enter");
    h.update(|app, w, cx| {
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(
            app.editor.read(cx).input.range().start,
            src.find("status").unwrap()
        );
    });
}

#[test]
fn details_inspector_accepts_a_scalar_tag_without_rewriting_until_commit() {
    let src = "---\ntags: Red # keep\nother: {nested: value}\n---\nBody";
    let mut h = note(src);
    h.keys("ctrl-cmd-i right right right home space");
    assert_eq!(field_text(&mut h), "");
    h.update(|app, _, _| assert!(!app.property_suggestions().iter().any(|s| s == "Red")));
    h.keys("escape");
    assert_eq!(h.text(), src);
    h.keys("space");
    paste(&mut h, "  Star    Chart  ");
    h.keys("enter");
    assert_eq!(h.text(), src.replace("Red", r#"["Red", "Star Chart"]"#));
    h.keys("cmd-z");
    assert_eq!(h.text(), src);
    let mut h = note("---\ntags: {nested: value}\n---\nBody");
    let original = h.text();
    h.keys("ctrl-cmd-i right right right home space");
    h.update(|app, w, cx| assert!(!app.inspector_input_focused(w, cx)));
    assert_eq!(h.text(), original);
}

#[test]
fn details_new_list_and_first_item_share_one_undo() {
    let mut h = note("Body");
    h.keys("up t a g s enter");
    assert_eq!(h.text(), "Body");
    assert_eq!(field_text(&mut h), "");
    h.keys("o r i o n");
    assert_eq!(h.text(), "Body");
    h.keys("enter");
    assert_eq!(h.text(), "---\ntags: [\"orion\"]\n---\nBody");
    assert_eq!(field_text(&mut h), "");
    h.keys("cmd-z");
    assert_eq!(h.text(), "Body");
}

#[test]
fn details_new_fields_accept_changed_values_on_blur_and_drop_untouched_defaults() {
    for (keys, expected) in [
        ("up x enter h i", "---\nx: \"hi\"\n---\nBody"),
        ("up x enter h i shift-tab", "---\nx: \"hi\"\n---\nBody"),
        ("up x enter h i shift-tab y", "---\ny: \"hi\"\n---\nBody"),
        ("up t a g s enter s u n", "---\ntags: [\"sun\"]\n---\nBody"),
        ("up x alt-down home down down down enter", "Body"),
        ("up t a g s enter", "Body"),
    ] {
        let mut h = active_note("Body");
        h.keys(keys);
        assert_eq!(h.text(), "Body");
        h.update(|app, w, cx| app.return_to_editor(w, cx));
        h.draw();
        assert_eq!(h.text(), expected, "{keys}");
        h.update(|app, w, cx| assert!(app.editor.read(cx).has_focus(w)));
    }
}

#[test]
fn details_choosing_date_first_opens_the_calendar_after_naming() {
    let mut h = note("Body");
    h.keys("up alt-down home down enter");
    assert_eq!(field_text(&mut h), "");
    h.keys("d u e enter");
    let day = field_text(&mut h).parse::<chrono::NaiveDate>().unwrap();
    assert_eq!(h.text(), "Body");
    h.keys("right enter");
    assert_eq!(
        h.text(),
        format!("---\ndue: {}\n---\nBody", day.succ_opt().unwrap())
    );
    h.keys("cmd-z");
    assert_eq!(h.text(), "Body");
}

#[test]
fn details_backtracking_keeps_a_timestamp_or_priority_in_the_picker() {
    let mut h = note("Body");
    h.keys("up x alt-down home down down enter");
    let date = field_text(&mut h)[..10]
        .parse::<chrono::NaiveDate>()
        .unwrap();
    h.keys("right tab cmd-a");
    paste(&mut h, "01:02:03");
    h.keys("shift-tab shift-tab");
    assert_eq!(field_text(&mut h), "x");
    assert_eq!(h.text(), "Body");
    h.keys("w h e n enter enter");
    assert_eq!(
        h.text(),
        format!(
            "---\nwhen: {}T01:02:03\n---\nBody",
            date.succ_opt().unwrap()
        )
    );
    let mut h = note("Body");
    h.keys("up x enter h i g h shift-tab t a s k - p r i o r i t y tab enter");
    assert_eq!(h.text(), "---\ntask-priority: \"high\"\n---\nBody");
}

#[test]
fn details_type_picker_is_local_keyboard_accessible_and_obeys_builtins() {
    let mut h = note("Body");
    h.keys("up s c o r e alt-down home down down down enter");
    assert_eq!(h.text(), "Body");
    assert_eq!(field_text(&mut h), "0");
    h.keys("4 2 enter");
    assert_eq!(h.text(), "---\nscore: 42\n---\nBody");
    h.keys("cmd-z");
    assert_eq!(h.text(), "Body");
    let mut h = note("Body");
    h.keys("up t a g s alt-down end enter enter");
    assert_eq!(h.text(), "---\ntags: []\n---\nBody");
    let mut h = note("Body");
    h.keys("up x alt-down home escape enter");
    assert_eq!(h.text(), "Body");
    h.keys("enter");
    assert_eq!(h.text(), "---\nx: \"\"\n---\nBody");
}

#[test]
fn details_read_only_or_stale_inspector_actions_do_not_write() {
    let mut h = note("Body");
    h.keys("ctrl-cmd-r ctrl-cmd-i right right right");
    h.update(|app, w, cx| app.edit_inspector_property("status", w, cx));
    h.keys("enter");
    assert_eq!(h.text(), "Body");
    h.keys("escape ctrl-cmd-r ctrl-cmd-i");
    h.update(|app, w, cx| app.edit_inspector_property("tags", w, cx));
    h.draw();
    h.keys("r e d");
    assert_eq!(field_text(&mut h), "red");
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let s = e.input.session.snapshot();
            e.apply_host_edit(s.revision, obim_native_editor::Edit::new(0..0, "!"), cx)
                .unwrap();
        })
    });
    h.keys("enter");
    assert_eq!(h.text(), "!Body");
}

#[test]
fn details_inspector_missing_fields_respect_existing_names() {
    let src = "---\n' Tags ': [sky, sky]\n---\nBody";
    let mut h = active_note(src);
    h.keys("ctrl-cmd-i right right right up enter d o n e enter");
    assert_eq!(
        h.text(),
        "---\n' Tags ': [sky, sky]\nstatus: \"done\"\n---\nBody"
    );
    h.keys("cmd-z");
    assert_eq!(h.text(), src);

    let src = "---\nTags: [sky, sky]\nStatus: Draft\n---\nBody";
    let mut h = active_note(src);
    h.keys("ctrl-cmd-i right right right up enter");
    assert!(h.update(|app, w, _| app.inspector.focus.is_focused(w)));
    assert_eq!(h.text(), src);
}

#[test]
fn details_inspector_rejected_and_composing_drafts_block_field_handoff() {
    let original = "---\nstatus: Draft\n---\nBody";
    let mut h = active_note(original);
    h.keys("ctrl-cmd-i right right right up enter");
    paste(&mut h, "  ");
    edit(&mut h, Some("status"));
    assert_eq!(field_text(&mut h), "  ");
    assert!(h.update(|app, w, cx| app.inspector_input_focused(w, cx)));
    h.keys("cmd-a");
    let field = h.update(|app, _, cx| app.property_controls(cx).0.upgrade().unwrap());
    h.update(|_, _, cx| {
        field.update(cx, |e, cx| {
            e.input.mark(None, "東京", Some(2..2)).unwrap();
            cx.notify();
        });
    });
    h.draw();
    edit(&mut h, Some("status"));
    h.update(|app, w, cx| {
        assert!(app.inspector_input_focused(w, cx));
        field.update(cx, |e, cx| {
            assert!(e.input.marked().is_some());
            e.input.commit_composition();
            cx.notify();
        });
    });
    assert_eq!(h.text(), original);
    h.draw();
    edit(&mut h, Some("status"));
    assert_eq!(field_text(&mut h), "Draft");
    assert_eq!(h.text(), "---\nstatus: Draft\ntags: [\"東京\"]\n---\nBody");
}

#[test]
fn details_inspector_stale_draft_does_not_trap_header_focus_after_unmount() {
    let src = "---\nstatus: Draft\n---\nBody";
    // An inactive window keeps the draft parked instead of firing passive blur.
    let mut h = note(src);
    h.keys("ctrl-cmd-i right right right up enter r e d");
    assert_eq!(field_text(&mut h), "red");
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            let s = e.input.session.snapshot();
            let end = src.len();
            e.apply_host_edit(s.revision, obim_native_editor::Edit::new(end..end, "!"), cx)
                .unwrap();
        });
    });
    h.draw();
    edit(&mut h, Some("status"));
    assert_eq!(field_text(&mut h), "red");
    assert!(h.update(|app, w, cx| app.inspector_input_focused(w, cx)));
    h.update(|app, w, cx| app.toggle_inspector(false, w, cx));
    h.draw();
    edit(&mut h, Some("status"));
    assert_eq!(field_text(&mut h), "Draft");
    assert!(!h.update(|app, w, cx| app.inspector_input_focused(w, cx)));
    assert_eq!(h.text(), format!("{src}!"));
}

#[test]
fn details_done_restores_a_backward_selection_mapped_over_source_edits() {
    let src = "---\ntitle: Plan\n---\nBody";
    let mut h = note(src);
    h.update(|app, _, cx| {
        app.editor.update(cx, |e, _| {
            let snap = e.input.session.snapshot();
            e.input
                .session
                .select(snap.revision, Selection::range(src.len(), src.len() - 3))
                .unwrap();
        })
    });
    source(&mut h, true);
    h.keys("end s");
    source(&mut h, false);
    h.update(|app, _, cx| {
        let sel = app.editor.read(cx).input.session.selection();
        assert_eq!(sel.anchor.offset.0, src.len() + 1);
        assert_eq!(sel.head.offset.0, src.len() - 2);
    });
    h.keys("cmd-z");
    h.update(|app, _, cx| assert!(app.editor.read(cx).frontmatter_source()));
}

#[test]
fn details_calendar_respects_month_boundaries_and_retains_authored_time() {
    let src = "---\ndate: 2024-01-31\nwhen: 2024-02-29T00:00:00.500+01:00 # keep\n---\nBody";
    let mut h = note(src);
    edit(&mut h, Some("date"));
    h.keys("alt-down pagedown enter");
    assert_eq!(h.text(), src.replace("2024-01-31", "2024-02-29"));
    h.keys("cmd-z");
    edit(&mut h, Some("when"));
    h.keys("alt-down right enter");
    assert_eq!(h.text(), src.replace("2024-02-29", "2024-03-01"));
    h.keys("cmd-z");
    edit(&mut h, Some("when"));
    h.keys("alt-down up escape escape");
    assert_eq!(h.text(), src);
}

#[test]
fn details_field_menu_conversions_confirm_only_when_information_would_be_lost() {
    let src = "---\ntype: Note\nscale: 1e3 # keep\nstatus: draft\n---\nBody";
    let mut h = note(src);
    h.keys("up home down shift-f10 right down down enter");
    assert_eq!(h.text(), src.replace("1e3", "\"1e3\""));
    h.keys("shift-f10 right up up enter");
    assert_eq!(h.text(), src.replace("1e3", "\"1e3\""));
    h.keys("escape");
    assert_eq!(h.text(), src.replace("1e3", "\"1e3\""));
    h.keys("shift-f10 right up up enter enter");
    assert_eq!(h.text(), src.replace("1e3", "0"));
    h.keys("cmd-z cmd-z");
    assert_eq!(h.text(), src);
}

#[test]
fn details_field_menu_deletion_focus_and_inline_rename_preserve_type() {
    let src = "---\ntype: Note\na: one\nb: two\n---\nBody";
    let mut h = note(src);
    h.keys("up home down shift-f10 down enter");
    let without_a = src.replace("a: one\n", "");
    assert_eq!(h.text(), without_a);
    h.keys("left");
    assert_eq!(field_text(&mut h), "b");
    h.keys("n a m e enter");
    assert_eq!(h.text(), without_a.replace("b:", "name:"));
    h.keys("shift-f10 down enter");
    assert_eq!(h.text(), "---\ntype: Note\n---\nBody");
    h.keys("enter");
    assert_eq!(field_text(&mut h), "");
}

#[test]
fn details_checkbox_and_field_default_update_the_owning_view() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Body");
    put(
        dir.path(),
        "B.md",
        "---\nreviewed: true\nvisits: 1\n---\nExample",
    );
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("up r e v i e w e d enter");
    assert_eq!(h.text(), "---\nreviewed: false\n---\nBody");
    h.keys("space");
    assert_eq!(h.text(), "---\nreviewed: true\n---\nBody");
    h.keys("down enter v i s i t s enter");
    assert_eq!(field_text(&mut h), "0");
    h.keys("4 2 enter");
    assert_eq!(h.text(), "---\nreviewed: true\nvisits: 42\n---\nBody");
}

#[test]
fn details_new_property_with_an_incompatible_builtin_name_cannot_change_existing_yaml() {
    let src = "---\nlabel: blue # keep\n---\nBody";
    let mut h = note(src);
    h.keys("up up left t a g s enter");
    assert_eq!(field_text(&mut h), "tags");
    assert_eq!(h.text(), src);
    h.keys("cmd-a c o l o r enter");
    assert_eq!(h.text(), src.replace("label", "color"));
}

#[test]
fn details_preserve_native_text_navigation_and_only_cross_at_an_empty_boundary() {
    let source = "---\nstatus: Draft\n---\nBody";
    let mut h = note(source);
    let at = |h: &mut Host| {
        h.update(|app, _, cx| {
            app.property_controls(cx)
                .0
                .upgrade()
                .unwrap()
                .read(cx)
                .input
                .range()
        })
    };
    edit(&mut h, Some("status"));
    h.keys("home");
    assert_eq!(at(&mut h), 0..0);
    h.keys("left");
    assert_eq!(field_text(&mut h), "status");
    assert_eq!(at(&mut h), 6..6);
    h.keys("right");
    assert_eq!(field_text(&mut h), "Draft");
    assert_eq!(at(&mut h), 0..0);
    h.keys("shift-right left");
    assert_eq!(field_text(&mut h), "Draft");
    // The current value alone no longer opens a suggestions menu.
    h.keys("escape down");
    h.keys("enter t a home");
    assert_eq!(at(&mut h), 0..0);
    h.keys("end");
    assert_eq!(at(&mut h), 2..2);
    assert_eq!(h.text(), source);
}

#[test]
fn details_dismissed_name_hint_is_text_and_manual_type_changes_stay_local() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Body");
    let other = put(dir.path(), "B.md", "---\nscore: 9\n---\nB");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("up s c o r e escape enter");
    assert_eq!(field_text(&mut h), "");
    assert_eq!(h.text(), "Body");
    h.keys("f i v e enter");
    assert_eq!(h.text(), "---\nscore: \"five\"\n---\nBody");
    assert_eq!(fs::read_to_string(other).unwrap(), "---\nscore: 9\n---\nB");
}

#[test]
fn details_picking_a_workspace_name_opens_its_value_and_allows_backtracking() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Body");
    put(dir.path(), "B.md", "---\nscore: 9\n---\nB");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("up s c down enter");
    assert_eq!(field_text(&mut h), "0");
    assert_eq!(h.text(), "Body");
    h.keys("4 2 shift-tab");
    assert_eq!(field_text(&mut h), "score");
    h.keys("p o i n t s tab");
    assert_eq!(field_text(&mut h), "42");
    assert_eq!(h.text(), "Body");
    h.keys("enter");
    assert_eq!(h.text(), "---\npoints: 42\n---\nBody");
    h.keys("cmd-z");
    assert_eq!(h.text(), "Body");
    edit(&mut h, None);
    h.keys("s c down enter 3 escape");
    assert_eq!(h.text(), "Body");
}

#[test]
fn details_an_empty_tag_input_never_undoes_an_unrelated_note_edit() {
    let mut h = note("---\ntags: [sun]\n---\nBody");
    h.keys("cmd-end x");
    let saved = h.text();
    edit(&mut h, Some("tags"));
    h.keys("cmd-z");
    assert_eq!(h.text(), saved);
    assert_eq!(field_text(&mut h), "");
    h.keys("b l u e home left x escape");
    assert_eq!(field_text(&mut h), "blue");
    assert_eq!(h.text(), saved);
    h.keys("enter");
    assert!(h.text().contains("\"blue\""));
    h.keys("cmd-z");
    assert_eq!(h.text(), saved);
    h.keys("ctrl-cmd-i right right right");
    h.update(|app, w, cx| app.edit_inspector_property("tags", w, cx));
    h.draw();
    h.keys("cmd-z");
    assert_eq!(field_text(&mut h), "");
    assert_eq!(h.text(), saved);
}

#[test]
fn details_quick_open_cancel_returns_the_draft_and_regular_blur_still_commits() {
    let dir = tempfile::tempdir().unwrap();
    let original = "---\ncolor: blue\n---\nBody";
    let path = put(dir.path(), "A.md", original);
    let mut h = Host::new();
    // GPUI only delivers blur callbacks to active virtual windows.
    h.update(|_, w, _| w.activate_window());
    h.draw();
    assert!(h.update(|_, w, _| w.is_window_active()));
    h.choose(dir.path());
    h.open("A.md");
    edit(&mut h, Some("color"));
    h.keys("r e d cmd-p");
    h.keys("b l u e");
    h.search_delay();
    assert_eq!(h.matches(), ["A.md"]);
    h.keys("escape");
    assert_eq!(field_text(&mut h), "red");
    h.keys("cmd-shift-p");
    h.keys("cmd-p");
    h.keys("escape");
    assert_eq!(field_text(&mut h), "red");
    assert_eq!(h.text(), original);
    h.update(|app, w, cx| app.return_to_editor(w, cx));
    h.draw();
    assert_eq!(h.text(), original.replace("blue", "\"red\""));
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

fn active_note(text: &str) -> Host {
    let mut h = note(text);
    h.update(|_, w, _| w.activate_window());
    h.draw();
    assert!(h.update(|_, w, _| w.is_window_active()));
    h
}

#[test]
fn details_priority_is_a_closed_choice_with_local_escape_and_reopen() {
    let src = "---\ntask-priority: medium\n---\nBody";
    let mut h = active_note(src);
    edit(&mut h, Some("task-priority"));
    h.keys("a b c");
    paste(&mut h, "unexpected");
    assert_eq!(field_text(&mut h), "medium");
    h.keys("up escape enter escape space escape down");
    assert_eq!(field_text(&mut h), "medium");
    assert_eq!(h.text(), src);
    h.keys("down enter");
    assert_eq!(h.text(), src.replace("medium", "\"low\""));
    h.keys("cmd-z");
    assert_eq!(h.text(), src);
}

#[test]
fn details_number_arrows_and_undo_stay_in_the_input_and_keep_original_spelling() {
    let src = "---\nweight: 1e3 # keep\ncount: 1.25\n---\nBody";
    let mut h = active_note(src);
    edit(&mut h, Some("weight"));
    assert_eq!(field_text(&mut h), "1e3");
    h.keys("home left up");
    assert_eq!(field_text(&mut h), "1001");
    assert_eq!(h.text(), src);
    h.keys("cmd-z");
    assert_eq!(field_text(&mut h), "1e3");
    h.keys("enter");
    assert_eq!(h.text(), src);
    edit(&mut h, Some("count"));
    h.keys("down");
    assert_eq!(field_text(&mut h), "0.25");
    h.keys("enter");
    assert_eq!(h.text(), src.replace("1.25", "0.25"));
    h.keys("cmd-z");
    assert_eq!(h.text(), src);
    edit(&mut h, Some("count"));
    h.keys("backspace enter");
    assert_eq!(field_text(&mut h), "");
    h.keys("escape");
    assert_eq!(h.text(), src);
    edit(&mut h, Some("count"));
    paste(&mut h, "0.1");
    h.keys("up down");
    assert_eq!(field_text(&mut h), "0.1");
    h.keys("enter");
    assert_eq!(h.text(), src.replace("1.25", "0.1"));
}

#[test]
fn details_deleting_a_keyboard_selected_tag_preserves_the_pending_add() {
    let src = "---\ntags: [sun, sea, wind]\n---\nBody";
    let mut h = active_note(src);
    edit(&mut h, Some("tags"));
    h.keys("s k y home left left");
    assert_eq!(field_text(&mut h), "sea");
    h.keys("delete");
    assert_eq!(field_text(&mut h), "sky");
    assert_eq!(
        h.text(),
        src.replace("[sun, sea, wind]", "[\"sun\", \"wind\"]")
    );
    h.keys("enter");
    assert_eq!(
        h.text(),
        src.replace("[sun, sea, wind]", "[\"sun\", \"wind\", \"sky\"]")
    );
    h.keys("cmd-z cmd-z");
    assert_eq!(h.text(), src);
}

#[test]
fn details_moving_across_a_checkbox_does_not_toggle_it() {
    let src = "---\nready: false\n---\nBody";
    let mut h = active_note(src);
    h.keys("up up right");
    assert_eq!(h.text(), src);
    h.keys("space");
    assert_eq!(h.text(), src.replace("false", "true"));
}

#[test]
fn details_dismissed_suggestions_stay_quiet_after_more_typing() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "---\ncolor: cream\n---\nBody");
    put(dir.path(), "B.md", "---\ncolor: blue\n---\nOther");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    edit(&mut h, Some("color"));
    h.keys("b escape l escape down enter");
    assert_eq!(field_text(&mut h), "");
    assert_eq!(h.text(), "---\ncolor: cream\n---\nBody");
}

#[test]
fn details_date_and_time_apply_once_including_an_authored_offset() {
    for (separator, zone) in [
        ("T", ".500+01:00"),
        (" ", "Z"),
        ("t", ""),
        ("T", ".001 -07:00"),
    ] {
        let stamp = format!("2024-02-29{separator}17:26:38{zone}");
        let src = format!("---\nobserved: {stamp} # keep\n---\nBody");
        let mut h = active_note(&src);
        edit(&mut h, Some("observed"));
        h.keys("alt-down right tab cmd-a");
        paste(&mut h, "00:00:00");
        assert_eq!(h.text(), src);
        h.keys("cmd-z cmd-shift-z");
        assert_eq!(h.text(), src);
        h.keys("enter");
        assert_eq!(
            h.text(),
            src.replace(&stamp, &format!("2024-03-01{separator}00:00:00{zone}"))
        );
        h.keys("cmd-z");
        assert_eq!(h.text(), src);
    }
}

#[test]
fn details_invalid_time_waits_for_correction_and_escape_discards_the_calendar() {
    let source = "---\nstart: 2026-03-31T12:34:56Z\n---\nSome text";
    let mut h = active_note(source);
    edit(&mut h, Some("start"));
    h.keys("end right left");
    assert_eq!(field_text(&mut h), "2026-03-31T12:34:56Z");
    h.keys("right enter pagedown tab cmd-a");
    paste(&mut h, "25:90:80");
    h.keys("enter");
    assert_eq!(h.text(), source);
    h.keys("escape");
    assert_eq!(field_text(&mut h), "2026-03-31T12:34:56Z");
    assert_eq!(h.text(), source);
    h.keys("alt-down pagedown tab cmd-a");
    paste(&mut h, "00:07:62");
    h.keys("enter cmd-a");
    paste(&mut h, "00:07:09");
    assert_eq!(h.text(), source);
    h.keys("enter");
    assert_eq!(h.text(), source.replace("03-31T12:34:56", "04-30T00:07:09"));
}

#[test]
fn details_an_invalid_day_can_be_corrected_in_place() {
    let original = "---\nstart: 2024-02-29\n---\nBody";
    let mut h = active_note(original);
    edit(&mut h, Some("start"));
    paste(&mut h, "2025-02-29");
    h.keys("enter");
    assert_eq!(field_text(&mut h), "2025-02-29");
    assert_eq!(h.text(), original);
    h.keys("cmd-a");
    paste(&mut h, "2025-02-28");
    h.keys("enter");
    assert_eq!(h.text(), original.replace("2024-02-29", "2025-02-28"));
}

#[test]
fn details_properties_keyboard_creates_missing_fields_and_follows_the_new_row() {
    let mut h = active_note("Body");
    h.keys("ctrl-cmd-i right right right down right space");
    assert!(h.update(|app, w, cx| app.inspector_input_focused(w, cx)));
    assert_eq!(field_text(&mut h), "");
    h.keys("d r a f t enter");
    assert_eq!(h.text(), "---\nstatus: \"draft\"\n---\nBody");
    h.keys("space");
    assert!(h.update(|app, w, cx| app.inspector_input_focused(w, cx)));
    assert_eq!(field_text(&mut h), "draft");
    h.keys("enter");
    assert!(h.update(|app, w, _| app.inspector.focus.is_focused(w)));
    h.keys("up enter");
    assert_eq!(field_text(&mut h), "");
    h.keys("s k y enter");
    let expected = "---\nstatus: \"draft\"\ntags: [\"sky\"]\n---\nBody";
    assert_eq!(h.text(), expected);
    h.keys("enter");
    h.update(|app, w, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w) && editor.frontmatter_source());
        assert_eq!(editor.input.range().start, expected.find("tags").unwrap());
    });
    h.keys("cmd-z cmd-z");
    assert_eq!(h.text(), "Body");
}

#[test]
fn details_inspector_missing_field_controls_follow_visibility_and_permissions() {
    for (source, keys) in [
        ("Body", "ctrl-cmd-r ctrl-cmd-i right right right down space"),
        (
            "---\na: [\n---\nBody",
            "ctrl-cmd-i right right right end enter",
        ),
        (
            "---\na: 1\na: 2\n---\nBody",
            "ctrl-cmd-i right right right down space",
        ),
    ] {
        let mut h = active_note(source);
        h.keys(keys);
        assert!(h.update(|app, w, _| app.inspector.focus.is_focused(w)));
        assert_eq!(h.text(), source);
    }
    let mut h = active_note("---\nname: unchanged\n---\nBody");
    h.keys("ctrl-cmd-i right right right down up right left enter");
    h.keys("b l u e escape");
    assert_eq!(h.text(), "---\nname: unchanged\n---\nBody");
    // Down passes the status action before reaching the first saved field.
    h.keys("down down enter");
    h.update(|app, w, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w) && editor.frontmatter_source());
        assert_eq!(editor.input.range().start, 4);
    });
}

#[test]
fn details_source_shortcut_returns_keyboard_focus_to_the_editor() {
    let src = "---\ncity: Paris\n---\nBody";
    let mut h = active_note(src);
    h.keys("up up ctrl-cmd-/");
    assert!(h.update(|app, w, cx| app.editor.read(cx).has_focus(w)));
    h.keys("cmd-end x");
    assert_eq!(h.text(), format!("{src}x"));
    h.keys("cmd-z ctrl-cmd-/");
    assert_eq!(h.text(), src);
}

#[test]
fn details_quick_open_and_commands_suspend_a_pending_clock_edit() {
    let dir = tempfile::tempdir().unwrap();
    let src = "---\nstart: 2026-12-31T23:59:59.45Z\n---\nBody";
    put(dir.path(), "A.md", src);
    let mut h = Host::new();
    h.update(|_, w, _| w.activate_window());
    h.draw();
    h.choose(dir.path());
    h.open("A.md");
    edit(&mut h, Some("start"));
    h.keys("alt-down right tab cmd-a");
    paste(&mut h, "00:00:00");
    h.keys("cmd-p");
    assert!(h.update(|app, _, _| app.explorer.picker_open()));
    h.keys("escape cmd-shift-p");
    assert!(h.update(|app, _, _| app.chrome.sheet_open()));
    h.keys("escape");
    assert_eq!(h.text(), src);
    h.keys("end backspace 1 enter");
    assert_eq!(
        h.text(),
        src.replace("2026-12-31T23:59:59", "2027-01-01T00:00:01")
    );
    h.keys("cmd-z");
    assert_eq!(h.text(), src);
}

#[test]
fn details_rejected_date_survives_moves_to_a_different_control() {
    let source = "---\nstart: 2026-03-31\ncolor: red\n---\nBody";
    let mut h = active_note(source);
    edit(&mut h, Some("start"));
    paste(&mut h, "2026-04-31");
    h.keys("enter");
    for key in [Some("color"), None] {
        edit(&mut h, key);
        assert_eq!(field_text(&mut h), "2026-04-31");
        assert_eq!(h.text(), source);
    }
    h.keys("down");
    assert_eq!(field_text(&mut h), "2026-04-31");
    h.keys("cmd-a");
    paste(&mut h, "2026-04-30");
    edit(&mut h, Some("color"));
    assert_eq!(field_text(&mut h), "red");
    assert_eq!(h.text(), source.replace("03-31", "04-30"));
}

#[test]
fn property_scope_opens_from_field_menu_chooses_one_tag_and_returns_to_row() {
    let dir = tempfile::tempdir().unwrap();
    let source = "---\ntags: [field, prism]\n---\nOriginal selection";
    let path = put(dir.path(), "A.md", source);
    put(
        dir.path(),
        "Night/B.md",
        "---\ntags: [PRISM]\n---\nA shard of quartz",
    );
    put(
        dir.path(),
        "Day/B.md",
        "---\ntags: [field]\n---\nAnother quartz",
    );
    put(dir.path(), "Quartz.md", "prism");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-up up home down shift-f10 down enter");
    assert_eq!(h.matches(), ["A.md", "Day/B.md", "Night/B.md"]);
    h.keys("tab down down enter");
    assert_eq!(h.matches(), ["A.md", "Night/B.md"]);
    h.keys("q u a r t z");
    h.search_delay();
    assert_eq!(h.matches(), ["Night/B.md"]);
    h.keys("tab escape");
    assert_eq!(h.matches(), ["Night/B.md"]);
    h.keys("escape");
    assert_eq!(h.current().as_deref(), Some(Path::new("A.md")));
    assert_eq!(h.text(), source);
    h.keys("shift-f10 alt-enter");
    assert_eq!(
        h.matches().len(),
        3,
        "Escape should return to the same field"
    );
    h.keys("tab down down enter q u a r t z enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("Night/B.md")));
    h.update(|app, w, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(&editor.input.text()[editor.input.range()], "quartz");
    });
    h.keys("cmd-alt-left");
    assert_eq!(h.current().as_deref(), Some(Path::new("A.md")));
    assert_eq!(h.text(), source);
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn property_scope_yaml_excerpt_visits_the_matched_field_and_rechecks_it() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "---\nproject: Atlas\n---\nBody");
    let target = "---\nproject: Atlas\ntopic: Quartz\n---\nA different subject.";
    let path = put(dir.path(), "B.md", target);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    let query = "ctrl-cmd-i right right right down alt-enter q u a r t z";
    h.keys(query);
    h.search_delay();
    h.keys("enter");
    h.update(|app, w, cx| {
        let ed = app.editor.read(cx);
        assert!(ed.has_focus(w) && ed.frontmatter_source());
        assert_eq!(&ed.input.text()[ed.input.range()], "Quartz");
    });
    h.keys("cmd-alt-left");
    assert_eq!(h.current().unwrap(), Path::new("A.md"));
    h.keys("ctrl-cmd-i down alt-enter q u a r t z");
    h.search_delay();
    assert_eq!(h.matches(), ["B.md"]);
    fs::write(&path, target.replace("Quartz", "Sand")).unwrap();
    h.keys("enter");
    h.answer("OK");
    assert_eq!(h.current().unwrap(), Path::new("A.md"));
}

#[test]
fn property_scope_inspector_uses_typed_values_and_preserves_input_when_removed() {
    let dir = tempfile::tempdir().unwrap();
    let source = "---\nreviewed: false\n---\nBody";
    put(dir.path(), "A.md", source);
    put(dir.path(), "B.md", "---\nreviewed: false\n---\nQuartz");
    put(dir.path(), "C.md", "---\nreviewed: \"false\"\n---\nQuartz");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("ctrl-cmd-i right right right down alt-enter");
    assert_eq!(h.matches(), ["A.md", "B.md"]);
    h.keys("tab home enter");
    assert_eq!(h.matches(), ["A.md", "B.md", "C.md"]);
    h.keys("q u a r t z");
    h.search_delay();
    assert_eq!(h.matches().len(), 2);
    h.keys("tab end enter");
    h.search_delay();
    h.update(|app, _, cx| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(picker.scope.is_none());
        assert_eq!(picker.field.read(cx).input.text(), "quartz");
    });
    h.keys("escape");
    h.update(|app, w, _| assert!(app.inspector.focus.is_focused(w)));
    h.keys("alt-enter backspace");
    h.update(|app, _, _| assert!(app.explorer.picker.as_ref().unwrap().scope.is_none()));
    h.keys("escape escape");
    assert_eq!(h.text(), source);
}

#[test]
fn property_scope_property_only_opens_the_exact_key_and_leaves_other_editors_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "---\nproject: Survey\n---\nBody");
    let target = "---\nlabel: project\n'project': Survey\n---\nOther";
    put(dir.path(), "B.md", target);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-up up home down alt-enter");
    assert_eq!(h.matches(), ["A.md", "B.md"]);
    h.keys("down cmd-enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("B.md")));
    h.update(|app, w, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.frontmatter_source() && editor.has_focus(w));
        assert_eq!(
            editor.input.range().start,
            target.find("'project'").unwrap()
        );
    });
    h.keys("ctrl-tab");
    assert_eq!(h.current().as_deref(), Some(Path::new("A.md")));
    h.update(|app, _, cx| assert!(!app.editor.read(cx).frontmatter_source()));
}

#[test]
fn property_scope_preview_keeps_the_chosen_path_and_rechecks_edits_before_opening() {
    for changed in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nproject: Survey\n---\nOrigin";
        put(dir.path(), "A.md", original);
        let target = put(
            dir.path(),
            "Sky.md",
            "---\nproject: Survey\n---\nThe sky turned blue",
        );
        put(dir.path(), "Silky.md", "---\nproject: Survey\n---\nOther");
        let mut h = Host::new();
        h.update(|app, _, _| app.explorer.live = false);
        h.choose(dir.path());
        h.open("A.md");
        h.keys("cmd-up up home down alt-enter");
        let gate = h.update(|app, _, _| app.explorer.library.hold_next_content());
        h.keys("s k y");
        h.search_delay();
        assert_eq!(h.matches(), ["Sky.md", "Silky.md"]);
        h.keys("enter down");
        assert_eq!(h.current().as_deref(), Some(Path::new("A.md")));
        if changed {
            fs::write(&target, "---\nproject: Other\n---\nThe sky turned blue").unwrap();
        }
        drop(gate);
        h.draw();
        if changed {
            h.answer("OK");
            assert_eq!(h.current().as_deref(), Some(Path::new("A.md")));
            assert_eq!(h.text(), original);
        } else {
            assert_eq!(h.current().as_deref(), Some(Path::new("Sky.md")));
            h.update(|app, w, cx| {
                let editor = app.editor.read(cx);
                assert!(editor.has_focus(w));
                assert_eq!(&editor.input.text()[editor.input.range()], "sky");
            });
        }
    }
}
