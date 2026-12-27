use obim_native_editor::{input::TextInput, *};
use std::time::{Duration, Instant};

fn setup(text: &str, ranges: &[(usize, usize)], main: usize) -> TextInput {
    let mut session = Session::new("one".into(), text);
    session
        .select_many(
            Revision(0),
            SelectionSet::new(
                ranges
                    .iter()
                    .map(|&(a, h)| Selection::range(a, h))
                    .collect(),
                main,
            )
            .unwrap(),
        )
        .unwrap();
    TextInput::new(session)
}

#[test]
fn normalization_tracks_direction_and_primary_when_merging_and_toggling() {
    let order = SelectionSet::new(
        vec![
            Selection::caret(12),
            Selection::range(0, 4),
            Selection::range(5, 2),
            Selection::range(5, 7),
            Selection::caret(12),
        ],
        0,
    )
    .unwrap();
    assert_eq!(
        order.ranges(),
        &[
            Selection::range(5, 0),
            Selection::range(5, 7),
            Selection::caret(12)
        ]
    );
    assert_eq!(order.primary_index(), 2);
    assert_eq!(order.touching(&(5..5)).len(), 2);
    assert_eq!(order.touching(&(8..11)).len(), 0);
    let set = order.toggle(TextPoint::new(1, Affinity::Right));
    assert_eq!(set.primary_index(), 1);
    let set = set.toggle(set.primary().head);
    assert!(!set.is_multiple());
    assert_eq!(set.primary(), Selection::range(5, 7));
    assert_eq!(SelectionSet::new(vec![], 0), Err(EditorError::InvalidRange));
}

#[test]
fn every_endpoint_is_validated_before_committing() {
    let mut input = setup("a🙂x", &[(0, 1), (6, 5)], 1);
    let before = input.session.selections().clone();
    let invalid = SelectionSet::new(vec![Selection::caret(2), Selection::caret(6)], 1).unwrap();
    assert_eq!(
        input.session.select_many(Revision(0), invalid.clone()),
        Err(EditorError::InvalidBoundary)
    );
    let attempt = |revision, selection_after| Transaction {
        expected_revision: Revision(revision),
        edits: vec![Edit::new(0..1, "A")],
        selection_after,
        origin: Origin::Input,
        history_group: HistoryGroup::Isolated,
    };
    assert_eq!(
        input.session.apply_many(attempt(0, invalid)).unwrap_err(),
        EditorError::InvalidBoundary
    );
    assert_eq!(
        input
            .session
            .apply_many(attempt(2, before.clone()))
            .unwrap_err(),
        EditorError::StaleRevision
    );
    assert_eq!(input.text(), "a🙂x");
    assert_eq!(input.session.selections(), &before);
    assert!(input.session.undo().unwrap().is_none());
    input.session.set_read_only(true).unwrap();
    assert_eq!(input.delete(false).unwrap_err(), EditorError::ReadOnly);
    assert_eq!(input.replace(None, "A").unwrap_err(), EditorError::ReadOnly);
    assert_eq!(input.session.selections(), &before);
    input.session.replace_document("two".into(), "new").unwrap();
    assert_eq!(input.session.selections(), &SelectionSet::default());
}

#[test]
fn unicode_typing_undo_redo_and_motion_are_per_range() {
    let mut input = setup("a🙂b e\u{301}x", &[(5, 1), (7, 10)], 1);
    let before = input.session.selections().clone();
    let now = Instant::now();
    for (i, c) in ["🪐", "k"].into_iter().enumerate() {
        input
            .type_text(c, now + Duration::from_millis(i as u64 * 40))
            .unwrap();
    }
    assert_eq!(input.text(), "a🪐kb 🪐kx");
    let typed = input.session.selections().clone();
    assert_eq!(typed.ranges(), &[Selection::caret(6), Selection::caret(13)]);
    assert_eq!(typed.primary_index(), 1);
    let undo = input.session.undo().unwrap().unwrap();
    assert_eq!(undo.selections, before);
    assert_eq!(undo.selection, before.primary());
    assert_eq!(input.text(), "a🙂b e\u{301}x");
    assert_eq!(input.session.redo().unwrap().unwrap().selections, typed);
    input.move_horizontal(false, false).unwrap();
    input.move_horizontal(false, true).unwrap();
    assert_eq!(
        input.session.selections().ranges(),
        &[Selection::range(5, 1), Selection::range(12, 8)]
    );
    input.delete(true).unwrap();
    assert_eq!(input.text(), "akb kx");
    input.session.undo().unwrap();
    assert_eq!(input.text(), "a🪐kb 🪐kx");
}

#[test]
fn repeated_ime_candidates_cancel_commit_and_explicit_replacement() {
    let mut input = setup("cat / dog", &[(3, 0), (6, 9)], 1);
    let start = input.session.selections().clone();
    input.mark(None, "ka", Some(1..2)).unwrap();
    assert_eq!(input.text(), "ka / ka");
    assert_eq!(input.marked(), Some(5..7));
    input.mark(Some(5..7), "🐈", Some(2..2)).unwrap();
    assert_eq!(input.text(), "🐈 / 🐈");
    assert_eq!(input.marked(), Some(7..11));
    assert_eq!(
        input.mark(None, "🐶", Some(1..1)).unwrap_err(),
        EditorError::InvalidBoundary
    );
    input.cancel_composition().unwrap();
    assert_eq!(input.text(), "cat / dog");
    assert_eq!(input.session.selections(), &start);
    assert!(input.session.redo().unwrap().is_none());
    input.mark(None, "neko", None).unwrap();
    input.replace(None, "猫").unwrap();
    assert_eq!(input.text(), "猫 / 猫");
    assert_eq!(
        input.session.selections().ranges(),
        &[Selection::caret(3), Selection::caret(9)]
    );
    input.session.undo().unwrap();
    assert_eq!(input.session.selections(), &start);
    input.replace(Some(4..5), "and").unwrap();
    assert_eq!(input.text(), "cat and dog");
    assert!(!input.session.selections().is_multiple());
    input.session.undo().unwrap();
    assert_eq!(input.session.selections(), &start);
}

#[test]
fn adjacent_and_colliding_deletions_are_safe() {
    let mut input = setup("a\r\nb👨‍👩‍👧‍👦", &[(0, 0), (1, 1), (3, 3), (4, 4)], 2);
    let set = input.session.selections().clone();
    input.delete(false).unwrap();
    assert_eq!(input.text(), "👨‍👩‍👧‍👦");
    assert_eq!(input.session.selections().ranges(), &[Selection::caret(0)]);
    input.session.undo().unwrap();
    assert_eq!(input.session.selections(), &set);
    input.delete(true).unwrap();
    assert_eq!(input.text(), "");
    input.session.undo().unwrap();
    assert_eq!(input.session.selections(), &set);
}

use obim_native_editor::markdown::{Clipboard, Command, DisplayLine, Markdown, execute};

#[test]
fn occurrence_search_wraps_respects_words_and_limits_bulk_selection() {
    let mut input = setup("take take taken take", &[(5, 9)], 0);
    assert_eq!(
        input.session.select_occurrence(false).unwrap(),
        Some(16..20)
    );
    assert_eq!(input.session.select_occurrence(false).unwrap(), Some(0..4));
    assert_eq!(input.session.selection(), Selection::range(5, 9));
    assert_eq!(input.session.select_occurrence(false).unwrap(), None);
    let mut input = setup("a\r\nb\na\nb", &[(0, 4)], 0);
    input.session.select_occurrence(true).unwrap();
    assert_eq!(
        input.session.selections().ranges(),
        &[Selection::range(0, 4), Selection::range(5, 8)]
    );
    let mut input = setup("aaaaaa", &[(1, 3)], 0);
    assert_eq!(input.session.select_occurrence(false).unwrap(), Some(3..5));
    let mut input = setup(&format!("a {} a", "a".repeat(100_000)), &[(0, 1)], 0);
    assert_eq!(
        input.session.select_occurrence(false).unwrap(),
        Some(100_003..100_004)
    );
    let mut input = setup(&"flag ".repeat(1001), &[(4, 0)], 0);
    assert_eq!(input.session.select_occurrence(true).unwrap(), None);
    assert_eq!(input.session.selection(), Selection::range(4, 0));
    assert!(input.session.undo().unwrap().is_none());
}

#[test]
fn one_thousand_lines_move_as_one_edit() {
    let rows = "fixed label\n".repeat(1000);
    let source = format!("before\n{rows}after");
    let mut input = setup(&source, &[(7, 12)], 0);
    input.session.select_occurrence(true).unwrap();
    assert_eq!(input.session.selections().ranges().len(), 1000);
    let original = input.session.selections().clone();
    for (down, copy) in [(true, false), (false, false), (true, true), (false, true)] {
        let doc = Markdown::parse(&input.session.snapshot());
        let commit = execute(&mut input.session, &doc, Command::MoveLine { down, copy })
            .unwrap()
            .unwrap();
        assert_eq!(commit.changed_ranges[0].len(), 1);
        assert_eq!(
            input.text(),
            if copy {
                format!("before\n{rows}{rows}after")
            } else if down {
                format!("before\nafter\n{}", rows.trim_end())
            } else {
                format!("{rows}before\nafter")
            }
        );
        let text = input.text();
        for range in input.session.selections().ranges() {
            assert_eq!(&text[range.bytes()], "fixed");
        }
        input.session.undo().unwrap();
        assert_eq!(*input.session.selections(), original);
        assert_eq!(input.text(), source);
    }
}

#[test]
fn ordered_splits_across_digit_widths_keep_each_caret_and_each_separator() {
    for sep in ["\n", "\r\n"] {
        let source = ["8. red", "9. green", "10. blue"].join(sep);
        let at = source.find("green").unwrap() + 5;
        let mut input = setup(&source, &[(6, 6), (at, at)], 1);
        let doc = Markdown::parse(&input.session.snapshot());
        execute(&mut input.session, &doc, Command::Enter).unwrap();
        let expected = ["8. red", "9. ", "10. green", "11. ", "12. blue"].join(sep);
        assert_eq!(input.text(), expected);
        assert_eq!(
            input.session.selections().ranges(),
            &[
                Selection::caret(expected.find("9. ").unwrap() + 3),
                Selection::caret(expected.find("11. ").unwrap() + 4)
            ]
        );
        input.session.undo().unwrap();
        assert_eq!(input.text(), source);
    }
}

#[test]
fn independent_selection_uses_literal_spreadsheet_fallback_and_repeats_a_whole_table() {
    let data = Clipboard {
        text: "raw".into(),
        tsv: Some("A\tB\n1\t2".into()),
        ..Default::default()
    };
    let table = data.markdown_table().unwrap();
    let mut input = setup("a \x60b\x60", &[(0, 1), (3, 4)], 0);
    let doc = Markdown::parse(&input.session.snapshot());
    execute(
        &mut input.session,
        &doc,
        Command::PasteClipboard(data.clone()),
    )
    .unwrap();
    assert_eq!(input.text(), "raw \x60raw\x60");
    let mut input = setup("a b c", &[(0, 1), (2, 3), (4, 5)], 1);
    let doc = Markdown::parse(&input.session.snapshot());
    execute(&mut input.session, &doc, Command::PasteClipboard(data)).unwrap();
    assert_eq!(input.text(), [table.as_str(); 3].join(" "));
}

#[test]
fn simultaneous_reveal_keeps_escaped_link_and_image_source_editable() {
    for src in [
        r"[a](foo\) title.md)",
        r"![a](foo\) title.png)",
        r"![a](x \(old\) file.jpg)",
        r"[a\]b](a b.md)",
    ] {
        let text = format!("{src} **word** and *hidden*");
        let doc = Markdown::parse(&Session::new("x".into(), &text).snapshot());
        let set = SelectionSet::new(
            vec![Selection::caret(1), Selection::caret(src.len() + 4)],
            1,
        )
        .unwrap();
        let view = DisplayLine::project_many(&doc, 0, 0..text.len(), &set, |_| true);
        assert_eq!(view.text, format!("{src} **word** and hidden"));
    }
}

#[test]
fn explicit_range_between_cr_and_lf_cannot_split_a_markdown_line_prefix() {
    let mut input = setup("a\r\nb", &[(2, 2), (4, 4)], 0);
    let doc = Markdown::parse(&input.session.snapshot());
    execute(&mut input.session, &doc, Command::Enter).unwrap();
    assert_eq!(input.text(), "a\r\nb\r\n");
    assert_eq!(
        input.session.selections().ranges(),
        &[Selection::caret(2), Selection::caret(6)]
    );
    input.session.undo().unwrap();
    assert_eq!(input.text(), "a\r\nb");
}
