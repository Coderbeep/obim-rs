use super::*;
use crate::standalone::explorer::search::{Match, OpenMode};

fn assert_yaml(h: &mut Host, shown: bool) {
    h.update(|app, w, cx| {
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w));
        assert_eq!(editor.frontmatter_source(), shown);
        assert_eq!(editor.input.session.protected_prefix() == 0, shown);
    });
}

#[test]
fn yaml_only_opens_at_the_match_and_find_can_select_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = "---\r\ncolor: Vermilion\r\n---\r\nbody";
    put(dir.path(), "A.md", source);
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-p v e r");
    h.search_delay();
    assert_eq!(h.matches(), ["A.md"]);
    h.keys("m i l i o n");
    h.search_delay();
    assert_eq!(h.matches(), ["A.md"]);
    h.update(|app, _, _| {
        let hit = &app.explorer.picker.as_ref().unwrap().results[0];
        assert!(matches!(&hit.matched, Match::Yaml(s) if s == "--- color: Vermilion ---"));
    });
    h.keys("enter");
    assert_yaml(&mut h, true);
    let range = |h: &mut Host| h.update(|app, _, cx| app.editor.read(cx).input.range());
    let at = source.find("Vermilion").unwrap();
    assert_eq!(range(&mut h), at..at);
    h.keys("cmd-f v e r m i l i o n enter");
    assert_eq!(&source[range(&mut h)], "Vermilion");
    h.keys("escape ctrl-cmd-/ cmd-f cmd-a v e r m i l i o n enter");
    assert_eq!(&source[range(&mut h)], "Vermilion");
    assert!(!h.update(|app, _, cx| app.changed(cx)));
}

#[test]
fn body_and_direct_name_matches_keep_the_header_hidden() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "---\ncolor: blue\n---\nBlue sky");
    put(dir.path(), "Green.md", "---\ncolor: green\n---\nSky");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-p b l u e");
    h.search_delay();
    h.update(|app, _, _| {
        let hit = &app.explorer.picker.as_ref().unwrap().results[0];
        assert!(matches!(&hit.matched, Match::Content(s) if s == "Blue sky"));
    });
    h.keys("enter");
    assert_yaml(&mut h, false);
    h.keys("cmd-p g r e e n");
    h.search_delay();
    h.update(|app, _, _| {
        let hit = &app.explorer.picker.as_ref().unwrap().results[0];
        assert!(matches!(&hit.matched, Match::Both(_)));
    });
    h.keys("enter");
    assert_eq!(h.current().unwrap(), Path::new("Green.md"));
    assert_yaml(&mut h, false);
}

#[test]
fn queued_option_return_reveals_saved_and_live_headers_without_losing_details() {
    let dir = tempfile::tempdir().unwrap();
    let source = "---\ncolor: blue\n---\nbody";
    let a = put(dir.path(), "A.md", source);
    put(dir.path(), "B.md", "other");
    let mut h = Host::new();
    h.update(|_, w, _| w.activate_window());
    h.draw();
    h.choose(dir.path());
    h.open("B.md");
    h.keys("x cmd-p b l u e alt-enter");
    h.tabs(&["B.md", "A.md"]);
    assert_yaml(&mut h, true);
    h.update(|app, w, cx| app.set_details_yaml(false, w, cx));
    h.update(|app, w, cx| app.edit_property(Some("color"), w, cx));
    h.draw();
    h.keys("p u r p l e enter");
    h.update(|app, w, cx| app.edit_property(Some("color"), w, cx));
    h.draw();
    h.keys("r e d ctrl-tab");
    assert_eq!(h.text(), "xother");
    h.keys("cmd-p p u r p l e alt-enter");
    h.tabs(&["B.md", "A.md"]);
    assert_yaml(&mut h, true);
    h.update(|app, w, cx| app.set_details_yaml(false, w, cx));
    h.draw();
    h.keys("enter");
    assert_eq!(h.text(), source.replace("blue", "\"red\""));
    assert_eq!(fs::read_to_string(a).unwrap(), source);
}

#[test]
fn a_parked_form_cannot_overwrite_a_manual_yaml_edit() {
    let dir = tempfile::tempdir().unwrap();
    let source = "---\ncolor: blue\n---\nbody";
    put(dir.path(), "A.md", source);
    let mut h = Host::new();
    h.update(|_, w, _| w.activate_window());
    h.draw();
    h.choose(dir.path());
    h.open("A.md");
    h.update(|app, w, cx| app.edit_property(Some("color"), w, cx));
    h.draw();
    h.keys("r e d cmd-p b l u e enter");
    assert_yaml(&mut h, true);
    h.keys("x");
    h.update(|app, w, cx| app.set_details_yaml(false, w, cx));
    h.draw();
    h.keys("enter");
    assert_eq!(h.text(), source.replace("blue", "xblue"));
}

#[test]
fn reopening_rechecks_the_destination_after_a_save_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let path = put(dir.path(), "A.md", "---\ncolor: blue\n---\nbody");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("escape x cmd-p b l u e enter");
    fs::write(path, "---\ncolor: blue\n---\nblue sky").unwrap();
    h.answer("Discard");
    assert_eq!(h.current().unwrap(), Path::new("A.md"));
    assert_yaml(&mut h, false);
}

#[test]
fn a_delayed_yaml_open_reveals_only_the_originating_view() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "---\ncolor: green\n---\nfirst");
    put(dir.path(), "B.md", "second");
    put(dir.path(), "C.md", "---\ncolor: blue\n---\nthird");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.another("B.md");
    h.keys("cmd-p b l u e");
    h.search_delay();
    h.update(|app, w, cx| {
        app.activate_hit(0, OpenMode::Current, w, cx);
        assert!(app.explorer.pending.is_some());
        app.cycle_tab(true, w, cx);
    });
    h.draw();
    h.tabs(&["A.md", "C.md"]);
    assert_yaml(&mut h, false);
    h.keys("ctrl-tab");
    assert_yaml(&mut h, true);
}

#[test]
fn already_visible_source_keeps_its_mode_and_jumps_to_the_header() {
    let dir = tempfile::tempdir().unwrap();
    let first = "---\ncolor: blue\n---\nbody";
    let large = format!("---\ncolor: purple\n---\n{}", "\n".repeat(40_001));
    put(dir.path(), "A.md", first);
    put(dir.path(), "B.md", &large);
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("ctrl-cmd-/ cmd-end cmd-p b l u e enter");
    h.update(|app, _, cx| {
        let view = app.editor.read(cx);
        assert!(view.is_source_mode());
        assert!(!view.frontmatter_source());
        assert_eq!(view.input.range().start, first.find("blue").unwrap());
    });
    h.keys("cmd-p p u r p l e enter");
    h.update(|app, _, cx| {
        let view = app.editor.read(cx);
        assert!(view.properties().is_none());
        assert!(!view.frontmatter_source());
        assert_eq!(view.input.range().start, large.find("purple").unwrap());
    });
}

#[test]
fn find_selects_the_same_greek_word_as_quick_open() {
    let dir = tempfile::tempdir().unwrap();
    let source = "A ΟΔΟΣ B";
    put(dir.path(), "A.md", source);
    let mut h = Host::new();
    h.choose(dir.path());
    for query in ["ΟΔΟΣ", "οδος"] {
        h.cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(query.to_owned())));
        h.keys("cmd-p cmd-a cmd-v");
        h.search_delay();
        assert_eq!(h.matches(), ["A.md"]);
        h.keys("enter");
        h.keys("cmd-f cmd-a cmd-v enter");
        let range = h.update(|app, _, cx| app.editor.read(cx).input.range());
        assert_eq!(&source[range], "ΟΔΟΣ");
        h.keys("escape");
    }
}

#[test]
fn quick_open_new_tab_modifiers_leave_the_active_draft_untouched() {
    for (key, pending) in [
        ("cmd-enter", true),
        ("ctrl-enter", false),
        ("alt-enter", false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let original = put(dir.path(), "Draft.md", "body");
        put(dir.path(), "Sky.md", "blue");
        let mut h = Host::new();
        h.choose(dir.path());
        h.open("Draft.md");
        h.keys("x cmd-p s k y");
        if !pending {
            h.search_delay();
        }
        h.keys(key);
        assert!(!h.cx.has_pending_prompt(), "{key}");
        h.tabs(&["Draft.md", "Sky.md"]);
        assert_eq!(h.text(), "blue");
        h.keys("ctrl-tab");
        assert_eq!(h.text(), "xbody");
        assert_eq!(fs::read_to_string(original).unwrap(), "body");
    }
}

#[test]
fn quick_open_navigation_stops_at_each_end_and_pages_five_rows() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..13 {
        put(dir.path(), &format!("Chart {i}.md"), "map");
    }
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-p c h a r t");
    h.search_delay();
    assert_eq!(h.matches().len(), 13);
    for (keys, expected) in [
        ("up", 0),
        ("pagedown", 5),
        ("pagedown", 10),
        ("pagedown down", 12),
        ("pageup", 7),
        ("home", 0),
        ("end", 12),
    ] {
        h.keys(keys);
        h.update(|app, _, _| {
            assert_eq!(
                app.explorer.picker.as_ref().unwrap().cursor,
                expected,
                "{keys}"
            )
        });
    }
    h.keys("cmd-a c h a pagedown enter");
    assert_eq!(h.current().unwrap(), Path::new("Chart 5.md"));
}

#[test]
fn recent_filters_reach_the_completed_checkbox_and_return_to_search() {
    use crate::standalone::explorer::search::{Filter, ToolbarTarget};
    let dir = tempfile::tempdir().unwrap();
    put(
        dir.path(),
        "Plan.md",
        "---\ntype: task\ntask-status: done\n---\nBody",
    );
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("Plan.md");
    h.keys("cmd-p tab");
    let target = |h: &mut Host| h.update(|app, _, _| app.explorer.picker.as_ref().unwrap().toolbar);
    assert_eq!(target(&mut h), Some(ToolbarTarget::Category(Filter::Notes)));
    h.keys("tab");
    assert_eq!(
        target(&mut h),
        Some(ToolbarTarget::Category(Filter::Images))
    );
    h.keys("tab");
    assert_eq!(target(&mut h), Some(ToolbarTarget::Category(Filter::Pdfs)));
    h.keys("tab");
    assert_eq!(target(&mut h), Some(ToolbarTarget::HideCompleted));
    h.keys("space");
    h.update(|app, w, cx| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(picker.toolbar.is_none() && picker.hide_done);
        assert!(picker.results.is_empty());
        assert_eq!(picker.filter, Filter::Notes);
        assert!(picker.field.read(cx).has_focus(w));
        assert!(picker.empty_copy().1.contains("Completed tasks are hidden"));
    });
    h.keys("shift-tab");
    assert_eq!(target(&mut h), Some(ToolbarTarget::Category(Filter::All)));
    h.keys("shift-tab");
    assert_eq!(target(&mut h), None);
    h.keys("ctrl-shift-h");
    assert_eq!(h.matches(), ["Plan.md"]);
    h.keys("tab p l a n");
    h.search_delay();
    assert_eq!(target(&mut h), None);
    assert_eq!(h.matches(), ["Plan.md"]);
}

#[test]
fn quick_open_weights_titles_and_highlights_the_visible_filename_page() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "archive/Project plan.md", "agenda");
    put(dir.path(), "projects/Notes.md", "memo");
    put(dir.path(), "A.md", "the proj schedule");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-p p r o j");
    h.search_delay();
    assert_eq!(
        h.matches(),
        ["archive/Project plan.md", "projects/Notes.md", "A.md"]
    );
    h.keys("cmd-a p l n space a r c h");
    h.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert_eq!(
            picker.match_ranges("Project plan"),
            vec![0..1, 9..10, 11..12]
        );
        assert_eq!(picker.match_ranges("archive").first(), Some(&(0..4)));
        assert!(picker.searching());
    });
    h.search_delay();
    assert_eq!(h.matches(), ["archive/Project plan.md"]);
    h.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert_eq!(
            picker.match_ranges("Project plan"),
            vec![0..1, 9..10, 11..12]
        );
        assert_eq!(picker.match_ranges("archive").first(), Some(&(0..4)));
    });
    h.keys("enter");
    assert_eq!(h.current().unwrap(), Path::new("archive/Project plan.md"));
}

#[test]
fn quick_open_completed_titles_cannot_crowd_out_the_first_visible_page() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..34 {
        put(
            dir.path(),
            &format!("Plan {i:02}.md"),
            "---\ntype: task\ntask-status: done\n---\nFinished",
        );
    }
    put(dir.path(), "Project/Planning.md", "agenda");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-p p l a n");
    h.search_delay();
    assert_eq!(h.matches().len(), 30);
    assert_eq!(h.matches()[0], "Plan 00.md");
    h.keys("ctrl-shift-h");
    assert_eq!(h.matches(), ["Project/Planning.md"]);
}

#[test]
fn explicit_new_tab_search_creates_a_fresh_view_of_a_live_draft() {
    for key in ["cmd-enter", "ctrl-enter"] {
        let dir = tempfile::tempdir().unwrap();
        let file = put(dir.path(), "A.md", "body");
        let mut h = Host::new();
        h.choose(dir.path());
        h.open("A.md");
        h.keys("x");
        let original = h.update(|app, _, _| app.editor.entity_id());
        h.keys("cmd-p x b o d y");
        if key == "ctrl-enter" {
            h.search_delay();
        }
        h.keys(key);
        h.tabs(&["A.md", "A.md"]);
        assert_ne!(original, h.update(|app, _, _| app.editor.entity_id()));
        assert_eq!(h.text(), "xbody");
        h.keys("cmd-end y ctrl-tab");
        assert_eq!(original, h.update(|app, _, _| app.editor.entity_id()));
        assert_eq!(h.text(), "xbodyy");
        assert_eq!(fs::read_to_string(file).unwrap(), "body");
    }
}

#[test]
fn quick_open_publishes_filenames_before_the_content_debounce_and_keeps_selection() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Star.md", "sky");
    put(dir.path(), "Sky.md", "atmosphere");
    put(dir.path(), "Silky.md", "luminous");
    let mut h = Host::new();
    h.choose(dir.path());
    let advance = |h: &mut Host, ms| {
        h.cx.dispatcher
            .advance_clock(std::time::Duration::from_millis(ms));
        h.draw();
    };
    h.keys("cmd-p s k y");
    assert_eq!(
        h.matches(),
        ["Sky.md", "Silky.md"],
        "warm names need no timer"
    );
    assert_eq!(h.search_status(), "Searching contents");
    h.keys("down");
    advance(&mut h, 89);
    assert_eq!(h.matches(), ["Sky.md", "Silky.md"]);
    advance(&mut h, 2);
    assert_eq!(h.matches(), ["Sky.md", "Star.md", "Silky.md"]);
    assert_eq!(h.search_status(), "3 results");
    h.update(|app, _, _| assert_eq!(app.explorer.picker.as_ref().unwrap().cursor, 2));
    h.keys("enter");
    assert_eq!(h.text(), "luminous");
}

#[test]
fn quick_open_polaris_stays_visible_during_each_content_search_with_and_without_a_property() {
    const TARGET: &str = "Tasks/Check telescope alignment.md";
    for scoped in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        put(
            dir.path(),
            TARGET,
            "---\ntype: task\ntask-project: Inbox\ntask-status: open\n---\nCompare against Polaris.",
        );
        put(
            dir.path(),
            "A.md",
            "---\ntask-project: Inbox\n---\nThe polar sky",
        );
        put(dir.path(), "B.md", "---\ntask-project: Other\n---\nSky");
        let mut h = Host::new();
        h.choose(dir.path());
        h.open("A.md");
        if scoped {
            h.keys("cmd-up up home down alt-enter");
            assert_eq!(h.matches(), ["A.md", TARGET]);
        } else {
            h.keys("ctrl-p");
        }
        h.keys("p o l");
        h.search_delay();
        for key in ["a", "r", "i", "s", "backspace", "s"] {
            let before = h.matches();
            assert!(before.iter().any(|name| name == TARGET));
            let bounds = h.result_bounds();
            let status = h.search_status();
            h.keys(key);
            assert_eq!(
                h.matches(),
                before,
                "rows vanished at {key}, scoped={scoped}"
            );
            assert_eq!(h.result_bounds(), bounds);
            assert_eq!(h.search_status(), status, "count flicker at {key}");
            h.update(|app, w, cx| {
                let picker = app.explorer.picker.as_ref().unwrap();
                assert!(picker.searching() && picker.field.read(cx).has_focus(w));
                for (i, hit) in picker.results.iter().enumerate() {
                    assert!(!picker.current_row(i, &hit.item));
                }
            });
            h.search_delay();
        }
        assert_eq!(h.matches(), [TARGET]);
        h.keys("enter");
        assert_eq!(h.current().as_deref(), Some(Path::new(TARGET)));
        h.update(|app, _, cx| {
            let input = &app.editor.read(cx).input;
            assert_eq!(&input.text()[input.range()], "Polaris");
        });
    }
}

#[test]
fn quick_open_mixed_and_empty_results_do_not_flash_while_refining_a_query() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Polaris.md", "Polaris is the north star");
    put(dir.path(), "Log.md", "Align with Polaris");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("ctrl-p p o l");
    h.search_delay();
    for key in ["a", "r", "i", "s"] {
        let bounds = h.result_bounds();
        h.keys(key);
        assert_eq!(h.matches(), ["Polaris.md", "Log.md"]);
        assert_eq!(h.result_bounds(), bounds);
        assert_eq!(h.search_status(), "2 results");
        h.update(|app, _, _| {
            let p = app.explorer.picker.as_ref().unwrap();
            assert!(p.searching() && !p.rows_ready());
            assert!(p.results.iter().all(|h| h.matched.excerpt().is_some()));
        });
        h.search_delay();
    }
    h.keys("z");
    h.search_delay();
    assert_eq!(h.search_status(), "0 results");
    let gate = h.update(|app, _, _| app.explorer.library.hold_next_content());
    h.keys("z");
    h.search_delay();
    assert_eq!(h.search_status(), "0 results");
    h.search_delay();
    assert_eq!(h.search_status(), "Searching contents");
    drop(gate);
    h.draw();
    assert_eq!(h.search_status(), "0 results");
}

#[test]
fn quick_open_fuzzy_names_do_not_displace_a_passage_while_refining_it() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "Polaris");
    put(dir.path(), "P-o-l-a-r-i-s.md", "another star");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("ctrl-p p o l");
    h.search_delay();
    assert_eq!(h.matches(), ["A.md", "P-o-l-a-r-i-s.md"]);
    let gate = h.update(|app, _, _| app.explorer.library.hold_next_content());
    h.keys("a");
    h.search_delay();
    assert_eq!(h.matches(), ["A.md", "P-o-l-a-r-i-s.md"]);
    assert_eq!(h.search_status(), "2 results");
    h.search_delay();
    assert_eq!(h.search_status(), "Searching contents");
    assert_eq!(h.matches(), ["A.md", "P-o-l-a-r-i-s.md"]);
    h.keys("down enter");
    assert!(h.current().is_none());
    drop(gate);
    h.draw();
    assert_eq!(h.text(), "another star");
}

#[test]
fn quick_open_retained_rows_cannot_steal_a_new_query_or_its_return() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "The last planet");
    put(dir.path(), "B.md", "Look for Polaris");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("ctrl-p p l a n");
    h.search_delay();
    assert_eq!(h.matches(), ["A.md"]);
    let gate = h.update(|app, _, _| app.explorer.library.hold_next_content());
    h.keys("cmd-a p o l");
    h.search_delay();
    assert_eq!(h.matches(), ["A.md"]);
    h.update(|app, w, cx| app.activate_hit(0, OpenMode::Current, w, cx));
    assert!(h.current().is_none());
    h.keys("enter");
    assert!(h.current().is_none());
    h.keys("a r i s");
    drop(gate);
    h.draw();
    assert!(h.current().is_none());
    h.keys("enter");
    assert_eq!(h.current().as_deref(), Some(Path::new("B.md")));
}

#[test]
fn quick_open_return_during_an_empty_filename_page_expedites_the_content_match() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Star.md", "sky");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-p s k y");
    h.cx.dispatcher
        .advance_clock(std::time::Duration::from_millis(40));
    h.draw();
    assert!(h.matches().is_empty());
    assert_eq!(h.search_status(), "Searching contents");
    h.keys("enter");
    assert_eq!(h.text(), "sky");
}

fn search_while_reading(h: &mut Host) -> async_channel::Sender<()> {
    let gate = h.update(|app, _, _| app.explorer.library.hold_next_content());
    h.keys("cmd-p s k y");
    h.search_delay();
    h.cx.dispatcher
        .advance_clock(std::time::Duration::from_millis(150));
    h.draw();
    assert_eq!(h.search_status(), "Searching contents");
    assert_eq!(h.matches(), ["Sky.md", "Silky.md"]);
    gate
}

#[test]
fn quick_open_filenames_accept_input_while_contents_are_pending_and_survive_reranking() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Star.md", "sky");
    put(dir.path(), "Sky.md", "atmosphere");
    put(dir.path(), "Silky.md", "luminous");
    let mut h = Host::new();
    h.choose(dir.path());
    let gate = search_while_reading(&mut h);
    h.keys("down");
    drop(gate);
    h.draw();
    assert_eq!(h.matches(), ["Sky.md", "Star.md", "Silky.md"]);
    h.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert_eq!(
            picker.cursor, 2,
            "keep the chosen file, even if its rank changes"
        );
    });
    h.keys("enter");
    assert_eq!(h.text(), "luminous");

    let gate = search_while_reading(&mut h);
    h.keys("cmd-enter");
    h.tabs(&["Silky.md", "Sky.md"]);
    assert_eq!(h.text(), "atmosphere");
    h.keys("cmd-p s t a r");
    h.search_delay();
    drop(gate);
    h.draw();
    assert_eq!(
        h.matches(),
        ["Star.md"],
        "an old completion cannot replace a new page"
    );
    assert_eq!(h.text(), "atmosphere");
}

#[test]
fn quick_open_never_uses_an_incomplete_page_for_already_queued_navigation() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Sky.md", "atmosphere");
    put(dir.path(), "Star.md", "sky");
    put(dir.path(), "Silky.md", "luminous");
    let mut h = Host::new();
    h.choose(dir.path());
    let gate = h.update(|app, _, _| app.explorer.library.hold_next_content());
    h.keys("cmd-p s k y down enter");
    h.cx.dispatcher
        .advance_clock(std::time::Duration::from_millis(190));
    h.draw();
    assert!(h.current().is_none());
    assert!(h.matches().is_empty());
    drop(gate);
    h.draw();
    assert_eq!(h.text(), "sky");
}

#[test]
fn refresh_keeps_queued_quick_open_navigation_but_never_substitutes_another_file() {
    for changed in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let chosen = put(dir.path(), "Silky.md", "luminous");
        put(dir.path(), "Sky.md", "atmosphere");
        put(dir.path(), "Star.md", "sky");
        let mut h = Host::new();
        h.update(|app, _, _| app.explorer.live = false);
        h.choose(dir.path());
        let gate = search_while_reading(&mut h);
        h.keys("down");
        if changed {
            fs::rename(&chosen, dir.path().join("Old.md")).unwrap();
            fs::write(&chosen, "replacement").unwrap();
        }
        h.update(|app, w, cx| {
            app.refresh_picker(w, cx);
            app.open_picker_selection(OpenMode::Current, w, cx);
            app.refresh_picker(w, cx);
        });
        drop(gate);
        h.draw();
        if changed {
            assert!(h.current().is_none());
            h.update(|app, _, _| {
                let picker = app.explorer.picker.as_ref().unwrap();
                assert!(!picker.searching());
                assert!(picker.warning.as_deref().unwrap().contains("changed"));
            });
            h.keys("home enter");
            assert_eq!(h.text(), "atmosphere");
        } else {
            assert_eq!(h.text(), "luminous");
        }
    }
}

#[test]
fn a_refresh_before_the_first_quick_open_page_keeps_navigation_and_return() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Sky.md", "atmosphere");
    put(dir.path(), "Star.md", "sky");
    put(dir.path(), "Silky.md", "luminous");
    let mut h = Host::new();
    h.choose(dir.path());
    let gate = h.update(|app, _, _| app.explorer.library.hold_next_content());
    h.keys("cmd-p s k y down enter");
    h.update(|app, w, cx| app.refresh_picker(w, cx));
    drop(gate);
    h.draw();
    assert_eq!(h.text(), "sky");
}

#[test]
fn recent_files_reject_a_replacement_at_the_same_path_during_a_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let note = put(dir.path(), "Log.md", "old");
    let mut h = Host::new();
    h.update(|app, _, _| app.explorer.live = false);
    h.choose(dir.path());
    h.open("Log.md");
    h.keys("cmd-t");
    assert!(h.current().is_none());
    h.keys("cmd-p");
    assert_eq!(h.matches(), ["Log.md"]);
    fs::rename(&note, dir.path().join("Old.md")).unwrap();
    fs::write(&note, "new").unwrap();
    h.update(|app, w, cx| {
        app.refresh_picker(w, cx);
        app.open_picker_selection(OpenMode::Current, w, cx);
    });
    h.draw();
    assert!(h.current().is_none());
    h.update(|app, _, _| {
        let picker = app.explorer.picker.as_ref().unwrap();
        assert!(picker.warning.as_deref().unwrap().contains("changed"));
    });
}

#[test]
fn quick_open_weights_filename_preview_before_promoting_literal_paths_in_the_merge() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "S-ky.md", "short name");
    put(dir.path(), "Sky/Time.md", "literal path");
    put(dir.path(), "Stars.md", "sky");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-p s k y");
    assert_eq!(h.matches(), ["S-ky.md", "Sky/Time.md"]);
    h.keys("down");
    h.search_delay();
    assert_eq!(h.matches(), ["Sky/Time.md", "Stars.md", "S-ky.md"]);
    h.update(|app, _, _| assert_eq!(app.explorer.picker.as_ref().unwrap().cursor, 0));
    h.keys("enter");
    assert_eq!(h.text(), "literal path");
}

#[test]
fn quick_open_uses_utf16_length_for_starting_content_search() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "Atlas.md", "See 🌃x here");
    let mut h = Host::new();
    h.choose(dir.path());
    h.keys("cmd-p");
    h.cx.simulate_input(h.window.into(), "🌃");
    h.draw();
    assert_eq!(h.search_status(), "0 results");
    h.keys("x");
    assert!(h.update(|app, _, _| app.explorer.picker.as_ref().unwrap().searching()));
    assert_eq!(h.search_status(), "0 results");
    h.search_delay();
    assert_eq!(h.matches(), ["Atlas.md"]);
}
