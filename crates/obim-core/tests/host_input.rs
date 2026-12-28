//! Public editing operations exercised without a window or OS clipboard.
use obim_core::{
    Affinity, ByteOffset, Edit, EditorError, Origin, Revision, Selection, SelectionSet, Session,
    TextPoint,
    input::{Cut, LiteralInput, TableComposition, TextInput},
    markdown::{Command, Markdown, execute, execute_table_at},
};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[test]
fn literal_line_clipboard_collapses_duplicate_lines_and_preserves_crlf_and_undo() {
    let source = "one\r\ntwo\r\nlast";
    let mut session = Session::new("note".into(), source);
    let set = SelectionSet::new(
        vec![
            Selection::caret(0),
            Selection::caret(2),
            Selection::caret(7),
        ],
        2,
    )
    .unwrap();
    session.select_many(Revision(0), set.clone()).unwrap();
    let copied = session.copy_selection(None).unwrap();
    assert_eq!(copied.text, "one\ntwo");
    assert!(copied.linewise);
    let Cut::Text(cut) = copied.cut else {
        panic!("expected a plain-text cut")
    };
    session.apply_many(cut).unwrap();
    assert_eq!(session.snapshot().text(), "last");
    session.undo().unwrap().unwrap();
    assert_eq!(session.selections(), &set);
    session
        .select_many(
            session.snapshot().revision,
            SelectionSet::new(vec![Selection::caret(1), Selection::caret(6)], 1).unwrap(),
        )
        .unwrap();
    session
        .insert_literal(LiteralInput::PasteLines(&copied.text))
        .unwrap();
    assert_eq!(
        session.snapshot().text(),
        "one\r\none\r\ntwo\r\ntwo\r\nlast"
    );
    assert_eq!(session.selection(), Selection::caret(16));
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text(), source);
    assert!(!session.can_undo());
}

#[test]
fn plain_paste_distributes_lines_but_typed_line_break_reaches_every_caret() {
    let mut session = Session::new("note".into(), "a\r\nb");
    let set = SelectionSet::new(vec![Selection::caret(1), Selection::caret(4)], 1).unwrap();
    session.select_many(Revision(0), set.clone()).unwrap();
    session
        .insert_literal(LiteralInput::Paste("Ω\n🌙"))
        .unwrap();
    assert_eq!(session.snapshot().text(), "aΩ\r\nb🌙");
    session.undo().unwrap().unwrap();
    session.insert_literal(LiteralInput::LineBreak).unwrap();
    assert_eq!(session.snapshot().text(), "a\r\n\r\nb\r\n");
    session.undo().unwrap().unwrap();
    assert_eq!(session.selections(), &set);
}

#[test]
fn clipboard_decodes_a_single_cell_and_rejects_an_obsolete_index() {
    let source = "| A | B |\n| - | - |\n| a\\|b | c |";
    let mut session = Session::new("note".into(), source);
    let doc = Markdown::parse(&session.snapshot());
    session
        .select(Revision(0), Selection::caret(source.find("a\\|b").unwrap()))
        .unwrap();
    let copied = session.copy_selection(Some(&doc)).unwrap();
    assert_eq!(copied.text, "a|b");
    assert!(!copied.linewise);
    let Cut::Table(cmd) = copied.cut else {
        panic!("expected table cut")
    };
    assert_eq!(cmd, Command::DeleteLine);
    execute(&mut session, &doc, cmd).unwrap().unwrap();
    assert!(!session.snapshot().text().to_string().contains("a\\|b"));
    assert!(matches!(
        session.copy_selection(Some(&doc)),
        Err(EditorError::StaleRevision)
    ));
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text(), source);
}

#[test]
fn applying_a_table_action_preserves_the_original_ranges_for_undo() {
    let source = "intro\n\n| A | B |\n| - | - |\n| cat | dog |";
    let mut session = Session::new("note".into(), source);
    let doc = Markdown::parse(&session.snapshot());
    let original = SelectionSet::new(vec![Selection::range(2, 0), Selection::caret(4)], 1).unwrap();
    session.select_many(Revision(0), original.clone()).unwrap();
    assert!(matches!(
        execute_table_at(&mut session, &doc, 1, Command::ClearColumn),
        Err(EditorError::InvalidRange)
    ));
    let at = source.find("cat").unwrap();
    execute_table_at(&mut session, &doc, at, Command::ClearColumn)
        .unwrap()
        .unwrap();
    let result = session.snapshot().text().to_string();
    assert!(!result.contains("cat"));
    assert!(result.contains("dog"));
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text(), source);
    assert_eq!(session.selections(), &original);
    assert!(matches!(
        execute_table_at(&mut session, &doc, at, Command::ClearColumn),
        Err(EditorError::StaleRevision)
    ));
}

#[test]
fn committing_marked_text_encodes_only_cells_and_undo_restores_both_selections() {
    let source = "🌙\n\n| A | B |\n| - | - |\n| cat | dog |\n\ncat";
    let mut input = TextInput::new(Session::new("note".into(), source));
    let selections = SelectionSet::new(
        source
            .match_indices("cat")
            .map(|(i, _)| Selection::range(i + 3, i))
            .collect(),
        1,
    )
    .unwrap();
    input
        .session
        .select_many(Revision(0), selections.clone())
        .unwrap();
    let doc = Rc::new(Markdown::parse(&input.session.snapshot()));
    let mut composition = TableComposition::default();
    composition
        .mark(&mut input, Some(doc), None, "猫|⭐", None)
        .unwrap();
    assert_eq!(input.text(), source.replace("cat", "猫|⭐"));
    composition
        .mark(&mut input, None, None, "月\n森", None)
        .unwrap();
    let range = input.to_utf16(input.marked().unwrap()).unwrap();
    composition
        .finish(&mut input, Some((Some(range), "星|🌙")))
        .unwrap()
        .unwrap();
    assert!(!input.held());
    assert_eq!(
        input.text(),
        source.replacen("cat", "星\\|🌙", 1).replace("cat", "星|🌙")
    );
    input.session.undo().unwrap().unwrap();
    assert_eq!(input.text(), source);
    assert_eq!(input.session.selections(), &selections);
    assert!(!input.session.can_undo());
}

#[test]
fn marked_text_cannot_cross_sessions_with_the_same_id_and_revision() {
    let mut input = TextInput::new(Session::new("note".into(), "| a |\n| - |\n| b |"));
    input.select(2, false).unwrap();
    let doc = Rc::new(Markdown::parse(&input.session.snapshot()));
    let mut other = TextInput::new(Session::new("note".into(), ""));
    let mut composition = TableComposition::default();
    assert!(matches!(
        composition.mark(&mut other, Some(doc.clone()), None, "x", None),
        Err(EditorError::StaleRevision)
    ));
    assert!(!other.held());
    composition
        .mark(&mut input, Some(doc), None, "|", None)
        .unwrap();
    other.mark(None, "x", None).unwrap();
    assert!(composition.finish(&mut other, None).is_none());
    assert_eq!(other.text(), "x");
}

#[test]
fn protected_prefix_rejects_invalid_byte_offsets_without_changing_the_selection() {
    let mut session = Session::new("note".into(), "🌟abc");
    assert!(session.set_protected_prefix(4).unwrap());
    assert_eq!(session.selection(), Selection::caret(4));
    for n in [2, 8] {
        assert_eq!(
            session.set_protected_prefix(n),
            Err(EditorError::InvalidBoundary)
        );
        assert_eq!(session.protected_prefix(), 4);
        assert_eq!(session.selection(), Selection::caret(4));
    }
    assert!(!session.set_protected_prefix(4).unwrap());
    session.dispose();
    assert_eq!(session.set_protected_prefix(0), Err(EditorError::Disposed));
}

#[test]
fn ordinary_and_structural_keystrokes_share_one_timed_undo_group() {
    let mut input = TextInput::new(Session::new("note".into(), ""));
    let start = Instant::now();
    input.type_text("a", start).unwrap();
    let doc = Markdown::parse(&input.session.snapshot());
    input
        .type_markdown(
            &doc,
            Command::Type("b".into()),
            start + Duration::from_millis(100),
        )
        .unwrap();
    input
        .type_text("c", start + Duration::from_secs(2))
        .unwrap();
    input.session.undo().unwrap().unwrap();
    assert_eq!(input.text(), "ab");
    input.session.undo().unwrap().unwrap();
    assert_eq!(input.text(), "");
}

#[test]
fn mapping_a_deferred_attachment_honors_each_endpoints_affinity() {
    let selection = Selection {
        anchor: TextPoint::new(4, Affinity::Right),
        head: TextPoint::new(1, Affinity::Left),
    };
    let edit = Edit::new(1..1, "🌙");
    let mapped = edit.map_selections(&selection.into()).unwrap().primary();
    assert_eq!(mapped.anchor.offset, ByteOffset(8));
    assert_eq!(mapped.head, selection.head);
    let mut session = Session::new("note".into(), "abcde");
    let commit = session.apply_host_edits(Revision(0), vec![edit]).unwrap();
    assert_eq!(commit.origin, Origin::Host);
    assert_eq!(commit.change_map.map_intact(1..3), Some(5..7));
    assert_eq!(commit.change_map.map_intact(0..3), None);
}

#[cfg(feature = "frontmatter")]
#[test]
fn frontmatter_update_moves_a_left_biased_body_caret_and_rejects_stale_source() {
    use obim_core::frontmatter;

    let mut session = Session::new("note".into(), "🌿\r\nbody");
    let caret = TextPoint::new(0, Affinity::Left);
    session
        .select(
            Revision(0),
            Selection {
                anchor: caret,
                head: caret,
            },
        )
        .unwrap();
    let source = session.snapshot().text().to_string();
    let updated = frontmatter::edit(
        &source,
        None,
        Some(("title", frontmatter::Value::Text("🌙".into()))),
    )
    .unwrap();
    let commit = frontmatter::apply(&mut session, &source, &updated)
        .unwrap()
        .unwrap();
    assert_eq!(commit.origin, Origin::Host);
    assert_eq!(
        session.selection().head,
        TextPoint::new(updated.find("🌿").unwrap(), Affinity::Left)
    );
    assert!(matches!(
        frontmatter::apply(&mut session, &source, &updated),
        Err(EditorError::StaleRevision)
    ));
    assert!(
        frontmatter::apply(&mut session, &updated, &updated)
            .unwrap()
            .is_none()
    );
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text(), source.as_str());
    assert_eq!(session.selection().head, caret);
}
