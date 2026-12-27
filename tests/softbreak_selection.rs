//! Shift+Enter (SoftBreak) with a non-empty selection. The local reference
//! handler declines the range, but CodeMirror's keymap then runs default
//! `insertNewlineAndIndent` for the same key. These cases pin that final
//! gesture behavior: the selection is replaced by a newline and the line's
//! leading indentation, while empty carets keep the list-aware soft break.
//! Coordinates here are bytes.
use obim_native_editor::{
    EditorError, Selection, SelectionSet, Session,
    markdown::{Command::*, Markdown, execute},
};

#[test]
fn soft_break_replaces_nonempty_body_selections_like_newline_and_indent() {
    for (src, selection, expected, caret) in [
        ("- alpha", Selection::range(2, 7), "- \n", 3),
        ("- alpha", Selection::range(7, 2), "- \n", 3),
        ("- [ ] task", Selection::range(6, 10), "- [ ] \n", 7),
        ("- [x] done", Selection::range(6, 10), "- [x] \n", 7),
        ("1. item", Selection::range(3, 7), "1. \n", 4),
        ("hello world", Selection::range(6, 11), "hello \n", 7),
        ("hello world   ", Selection::range(6, 11), "hello \n", 7),
        (
            "> quoted paragraph",
            Selection::range(2, 8),
            "> \nparagraph",
            3,
        ),
        (
            "```\ncode fence\n```",
            Selection::range(4, 14),
            "```\n\n\n```",
            5,
        ),
        ("- a\n- b", Selection::range(0, 7), "\n", 1),
        ("  indented", Selection::range(2, 10), "\n  ", 3),
        ("\tindented", Selection::range(1, 9), "\n    ", 5),
    ] {
        let mut session = Session::new("softbreak".into(), src);
        let doc = Markdown::parse(&session.snapshot());
        session.select(doc.revision, selection).unwrap();

        let commit = execute(&mut session, &doc, SoftBreak).unwrap().unwrap();

        assert_eq!(session.snapshot().text().to_string(), expected, "{src:?}");
        assert_eq!(session.selection(), Selection::caret(caret), "{src:?}");
        assert_eq!(commit.selection, Selection::caret(caret), "{src:?}");
        session.undo().unwrap().unwrap();
        assert_eq!(session.snapshot().text().to_string(), src, "{src:?}");
        assert_eq!(session.selection(), selection, "{src:?}");
        session.redo().unwrap().unwrap();
        assert_eq!(session.snapshot().text().to_string(), expected, "{src:?}");
        assert_eq!(session.selection(), Selection::caret(caret), "{src:?}");
    }
}

#[test]
fn soft_break_nonempty_selection_preserves_earlier_history_and_read_only_no_ops() {
    let mut session = Session::new("softbreak".into(), "- alpha");
    let doc = Markdown::parse(&session.snapshot());
    session.select(doc.revision, Selection::caret(7)).unwrap();
    execute(&mut session, &doc, Type("!".into())).unwrap();

    let doc = Markdown::parse(&session.snapshot());
    let selection = Selection::range(2, 7);
    session.select(doc.revision, selection).unwrap();
    let commit = execute(&mut session, &doc, SoftBreak).unwrap();

    assert!(commit.is_some());
    assert_eq!(session.snapshot().text().to_string(), "- \n!");
    assert_eq!(session.selection(), Selection::caret(3));
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text().to_string(), "- alpha!");
    assert_eq!(session.selection(), selection);
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text().to_string(), "- alpha");

    let mut session = Session::new("softbreak".into(), "- alpha");
    session.set_read_only(true).unwrap();
    let doc = Markdown::parse(&session.snapshot());
    let selection = Selection::range(2, 7);
    session.select(doc.revision, selection).unwrap();
    assert_eq!(
        execute(&mut session, &doc, SoftBreak).unwrap_err(),
        EditorError::ReadOnly
    );
    assert_eq!(session.snapshot().text().to_string(), "- alpha");
    assert_eq!(session.selection(), selection);
    assert!(!session.can_undo());

    let doc = Markdown::parse(&session.snapshot());
    session.select(doc.revision, Selection::caret(7)).unwrap();
    assert_eq!(
        execute(&mut session, &doc, SoftBreak).unwrap_err(),
        EditorError::ReadOnly
    );
}

#[test]
fn soft_break_empty_carets_keep_existing_indentation() {
    for (src, expected) in [
        ("- Some text", "- Some text\n  "),
        ("1. Some text", "1. Some text\n   "),
        ("- [ ] task", "- [ ] task\n      "),
        ("> - item", "> - item\n>   "),
        ("hello", "hello\n"),
        ("```\ncode", "```\ncode\n"),
        ("  indented", "  indented\n  "),
    ] {
        let mut session = Session::new("softbreak".into(), src);
        let doc = Markdown::parse(&session.snapshot());
        session
            .select(doc.revision, Selection::caret(src.len()))
            .unwrap();
        let commit = execute(&mut session, &doc, SoftBreak).unwrap().unwrap();
        assert_eq!(session.snapshot().text().to_string(), expected, "{src:?}");
        assert_eq!(
            session.selection(),
            Selection::caret(expected.len()),
            "{src:?}"
        );
        assert_eq!(
            commit.selection,
            Selection::caret(expected.len()),
            "{src:?}"
        );
    }
}

#[test]
fn soft_break_multi_range_matches_reference_newline_fallback_for_nonempty_ranges() {
    for (src, ranges, expected, after) in [
        (
            "abc\ndef",
            vec![[0, 3], [7, 4]],
            "\n\n\n",
            vec![[1, 1], [3, 3]],
        ),
        (
            "  first\n    second",
            vec![[7, 2], [12, 18]],
            "\n  \n    \n    ",
            vec![[3, 3], [13, 13]],
        ),
        (
            "- apple\n- pear",
            vec![[2, 7], [14, 10]],
            "- \n\n- \n",
            vec![[3, 3], [7, 7]],
        ),
        (
            "- one\n- two",
            vec![[2, 5], [11, 11]],
            "- \n\n- two\n",
            vec![[3, 3], [10, 10]],
        ),
        (
            "abc\ndef\nghi",
            vec![[3, 0], [8, 11]],
            "\n\ndef\n\n",
            vec![[1, 1], [7, 7]],
        ),
    ] {
        let before = SelectionSet::new(
            ranges
                .iter()
                .map(|&[a, h]| Selection::range(a, h))
                .collect(),
            1,
        )
        .unwrap();
        let mut session = Session::new("softbreak".into(), src);
        let doc = Markdown::parse(&session.snapshot());
        session.select_many(doc.revision, before.clone()).unwrap();

        let commit = execute(&mut session, &doc, SoftBreak).unwrap();

        assert!(commit.is_some(), "{src:?}");
        assert_eq!(session.snapshot().text().to_string(), expected, "{src:?}");
        let actual = session.selections();
        assert_eq!(actual.primary_index(), 1, "{src:?}");
        assert_eq!(
            actual
                .ranges()
                .iter()
                .map(|s| [s.anchor.offset.0, s.head.offset.0])
                .collect::<Vec<_>>(),
            after,
            "{src:?}"
        );
        session.undo().unwrap().unwrap();
        assert_eq!(session.snapshot().text().to_string(), src, "{src:?}");
        assert_eq!(session.selections(), &before, "{src:?}");
        session.redo().unwrap().unwrap();
        assert_eq!(session.snapshot().text().to_string(), expected, "{src:?}");
        assert_eq!(
            session
                .selections()
                .ranges()
                .iter()
                .map(|s| [s.anchor.offset.0, s.head.offset.0])
                .collect::<Vec<_>>(),
            after,
            "{src:?}"
        );
    }
}

#[test]
fn soft_break_multi_range_empty_carets_are_unchanged() {
    for (src, ranges, expected, after) in [
        (
            "- a\n- b",
            vec![[3, 3], [7, 7]],
            "- a\n  \n- b\n  ",
            vec![[6, 6], [13, 13]],
        ),
        (
            "- [x] read\n- [ ] write",
            vec![[10, 10], [22, 22]],
            "- [x] read\n      \n- [ ] write\n      ",
            vec![[17, 17], [36, 36]],
        ),
    ] {
        let before = SelectionSet::new(
            ranges
                .iter()
                .map(|&[a, h]| Selection::range(a, h))
                .collect(),
            1,
        )
        .unwrap();
        let mut session = Session::new("softbreak".into(), src);
        let doc = Markdown::parse(&session.snapshot());
        session.select_many(doc.revision, before.clone()).unwrap();

        assert!(execute(&mut session, &doc, SoftBreak).unwrap().is_some());

        assert_eq!(session.snapshot().text().to_string(), expected);
        let actual = session.selections();
        assert_eq!(actual.primary_index(), 1);
        assert_eq!(
            actual
                .ranges()
                .iter()
                .map(|s| [s.anchor.offset.0, s.head.offset.0])
                .collect::<Vec<_>>(),
            after
        );
        session.undo().unwrap().unwrap();
        assert_eq!(session.snapshot().text().to_string(), src);
        assert_eq!(session.selections(), &before);
    }
}

#[test]
fn soft_break_whole_table_cell_selection_becomes_empty() {
    for (src, needle, expected) in [
        ("| A |\n| - |\n| a |", "a", "| A |\n| - |\n|   |"),
        (
            "| A     |\n| ----- |\n| alpha |",
            "alpha",
            "| A |\n| - |\n|   |",
        ),
        ("| A |\n| - |\n| a b |", "a b", "| A |\n| - |\n|   |"),
        (
            "| A        |\n| -------- |\n| al<br>pha |",
            "al<br>pha",
            "| A |\n| - |\n|   |",
        ),
        ("| A |\n| - |\n|  a  |", "a", "| A |\n| - |\n|   |"),
        (
            "| A | B |\n| - | - |\n| a | b |",
            "a",
            "| A | B |\n| - | - |\n|   | b |",
        ),
        ("| A |\r\n| - |\r\n| a |", "a", "| A |\r\n| - |\r\n|   |"),
    ] {
        let at = src.find(needle).unwrap();
        for selection in [
            Selection::range(at, at + needle.len()),
            Selection::range(at + needle.len(), at),
        ] {
            let mut session = Session::new("softbreak".into(), src);
            let doc = Markdown::parse(&session.snapshot());
            session.select(doc.revision, selection).unwrap();

            let commit = execute(&mut session, &doc, SoftBreak).unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), expected, "{src:?}");
            let caret = expected.rfind('\n').unwrap() + 1 + 2;
            assert_eq!(session.selection(), Selection::caret(caret), "{src:?}");
            assert_eq!(commit.selection, Selection::caret(caret), "{src:?}");
            session.undo().unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), src, "{src:?}");
            assert_eq!(session.selection(), selection, "{src:?}");
            session.redo().unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), expected, "{src:?}");
            assert_eq!(session.selection(), Selection::caret(caret), "{src:?}");
        }
    }
}

#[test]
fn soft_break_whole_table_cell_selection_is_read_only_no_op() {
    let src = "| A |\n| - |\n| a |";
    let at = src.find('a').unwrap();
    let selection = Selection::range(at, at + 1);
    let mut session = Session::new("softbreak".into(), src);
    let doc = Markdown::parse(&session.snapshot());
    session.select(doc.revision, selection).unwrap();
    session.set_read_only(true).unwrap();

    assert_eq!(
        execute(&mut session, &doc, SoftBreak).unwrap_err(),
        EditorError::ReadOnly
    );
    assert_eq!(session.snapshot().text().to_string(), src);
    assert_eq!(session.selection(), selection);
    assert!(!session.can_undo());
}

#[test]
fn soft_break_preserves_table_cell_partial_selection_caret_and_enter_behavior() {
    // Partial selections keep the existing newline replacement behavior.
    for (src, needle, range, expected) in [
        (
            "| A     |\n| ----- |\n| alpha |",
            "alpha",
            (0, 2),
            "| A       |\n| ------- |\n| <br>pha |",
        ),
        (
            "| A     |\n| ----- |\n| alpha |",
            "alpha",
            (2, 5),
            "| A      |\n| ------ |\n| al<br> |",
        ),
        (
            "| A        |\n| -------- |\n| al<br>pha |",
            "al<br>pha",
            (0, 2),
            "| A           |\n| ----------- |\n| <br><br>pha |",
        ),
        (
            "| A |\n| - |\n| a b |",
            "a b",
            (0, 1),
            "| A      |\n| ------ |\n| <br> b |",
        ),
    ] {
        let at = src.find(needle).unwrap();
        let selection = Selection::range(at + range.0, at + range.1);
        let mut session = Session::new("softbreak".into(), src);
        let doc = Markdown::parse(&session.snapshot());
        session.select(doc.revision, selection).unwrap();

        assert!(execute(&mut session, &doc, SoftBreak).unwrap().is_some());
        assert_eq!(session.snapshot().text().to_string(), expected, "{src:?}");
        let caret = expected.find("<br>").unwrap() + 4;
        assert_eq!(session.selection(), Selection::caret(caret), "{src:?}");
        session.undo().unwrap().unwrap();
        assert_eq!(session.snapshot().text().to_string(), src, "{src:?}");
        assert_eq!(session.selection(), selection, "{src:?}");
    }

    // Empty carets keep the existing newline insertion behavior.
    for (src, offset, expected) in [
        ("| A |\n| - |\n| a |", 0, "| A     |\n| ----- |\n| <br>a |"),
        ("| A |\n| - |\n| a |", 1, "| A     |\n| ----- |\n| a<br> |"),
        (
            "| A     |\n| ----- |\n| alpha |",
            2,
            "| A         |\n| --------- |\n| al<br>pha |",
        ),
        (
            "| A        |\n| -------- |\n| al<br>pha |",
            2,
            "| A             |\n| ------------- |\n| al<br><br>pha |",
        ),
        ("| A |\n| - |\n|   |", 0, "| A    |\n| ---- |\n| <br> |"),
    ] {
        let cell_start = src.rfind('\n').unwrap() + 1 + 2;
        let selection = Selection::caret(cell_start + offset);
        let mut session = Session::new("softbreak".into(), src);
        let doc = Markdown::parse(&session.snapshot());
        session.select(doc.revision, selection).unwrap();

        assert!(execute(&mut session, &doc, SoftBreak).unwrap().is_some());
        assert_eq!(session.snapshot().text().to_string(), expected, "{src:?}");
        let caret = expected.find("<br>").unwrap() + 4;
        assert_eq!(session.selection(), Selection::caret(caret), "{src:?}");
        session.undo().unwrap().unwrap();
        assert_eq!(session.snapshot().text().to_string(), src, "{src:?}");
        assert_eq!(session.selection(), selection, "{src:?}");
    }

    // Regular Enter still adds a row after the active cell.
    let src = "| A |\n| - |\n| a |";
    let at = src.find('a').unwrap();
    let selection = Selection::range(at, at + 1);
    let mut session = Session::new("softbreak".into(), src);
    let doc = Markdown::parse(&session.snapshot());
    session.select(doc.revision, selection).unwrap();
    assert!(execute(&mut session, &doc, Enter).unwrap().is_some());
    let expected = "| A |\n| - |\n| a |\n|   |";
    assert_eq!(session.snapshot().text().to_string(), expected);
    assert_eq!(session.selection(), Selection::caret(20));
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text().to_string(), src);
    assert_eq!(session.selection(), selection);

    // Multiple cell selections keep the existing multi-range newline path.
    let src = "| A | B |\n| - | - |\n| a | b |";
    let a = src.find('a').unwrap();
    let b = src.find('b').unwrap();
    let before = SelectionSet::new(
        vec![Selection::range(a, a + 1), Selection::range(b, b + 1)],
        1,
    )
    .unwrap();
    let mut session = Session::new("softbreak".into(), src);
    let doc = Markdown::parse(&session.snapshot());
    session.select_many(doc.revision, before.clone()).unwrap();

    assert!(execute(&mut session, &doc, SoftBreak).unwrap().is_some());
    let expected = "| A | B |\n| - | - |\n| <br> | <br> |";
    assert_eq!(session.snapshot().text().to_string(), expected);
    let carets = expected
        .match_indices("<br>")
        .map(|(at, _)| at + 4)
        .collect::<Vec<_>>();
    assert_eq!(
        session
            .selections()
            .ranges()
            .iter()
            .map(|s| s.head.offset.0)
            .collect::<Vec<_>>(),
        carets
    );
    assert!(session.selections().ranges().iter().all(|s| s.is_empty()));
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text().to_string(), src);
    assert_eq!(session.selections(), &before);
}
