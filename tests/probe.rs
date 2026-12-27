use obim_native_editor::{probe::Probe, *};
fn probe(text: &str) -> Probe {
    Probe::new(Session::new(DocumentId::from("probe"), text))
}
#[test]
fn repeated_composition_commit_is_one_history_item() {
    let mut p = probe("abc");
    p.select(1, false).unwrap();
    p.mark(None, "n", Some(1..1)).unwrap();
    p.mark(None, "日本", Some(2..2)).unwrap();
    assert_eq!(p.text(), "a日本bc");
    p.replace(None, "日本語").unwrap();
    assert_eq!(p.text(), "a日本語bc");
    p.session.undo().unwrap();
    assert_eq!(p.text(), "abc");
    assert_eq!(p.session.selection(), Selection::caret(1));
}
#[test]
fn cancel_restores_source_and_reversed_selection_without_undoing_prior_typing() {
    let mut p = probe("abc");
    p.replace(None, "X").unwrap();
    p.select(3, false).unwrap();
    p.select(1, true).unwrap();
    p.mark(None, "語", None).unwrap();
    p.mark(None, "言語", None).unwrap();
    p.cancel_composition().unwrap();
    assert_eq!(p.text(), "Xabc");
    assert_eq!(p.session.selection(), Selection::range(3, 1));
    p.session.undo().unwrap();
    assert_eq!(p.text(), "abc");
}
#[test]
fn invalid_surrogate_range_and_relative_selection_are_atomic() {
    let mut p = probe("a😀b");
    let before = p.session.snapshot();
    assert!(p.replace(Some(2..3), "x").is_err());
    assert!(p.mark(Some(1..3), "😀", Some(1..1)).is_err());
    assert_eq!(p.text(), "a😀b");
    assert_eq!(p.session.snapshot().revision, before.revision);
    assert!(p.marked().is_none());
    assert_eq!(p.from_utf16(1..3).unwrap(), 1..5);
}
#[test]
fn grapheme_navigation_crosses_rope_chunks() {
    let prefix = "a".repeat(2000);
    let text = format!("{prefix}e\u{301}👩‍👩‍👧‍👦");
    let mut p = probe(&text);
    p.select(text.len(), false).unwrap();
    p.delete(false).unwrap();
    assert_eq!(p.text(), format!("{prefix}e\u{301}"));
    p.delete(false).unwrap();
    assert_eq!(p.text(), prefix);
    p.session.undo().unwrap();
    assert_eq!(p.text(), format!("{prefix}e\u{301}"));
}
#[test]
fn readonly_rejects_mark_and_delete_without_selection_change() {
    let mut p = probe("abc");
    p.select(1, false).unwrap();
    p.session.set_read_only(true).unwrap();
    assert!(p.mark(None, "x", None).is_err());
    assert!(p.delete(false).is_err());
    assert_eq!(p.text(), "abc");
    assert_eq!(p.session.selection(), Selection::caret(1));
    assert!(!p.held());
}
#[test]
fn object_interiors_map_to_affine_source_boundaries() {
    let object = obim_native_editor::probe::ObjectSpan { source: 7..24 };
    assert_eq!(
        object.source_boundary(TextPoint::new(12, Affinity::Left)),
        7
    );
    assert_eq!(
        object.source_boundary(TextPoint::new(12, Affinity::Right)),
        24
    );
    assert_eq!(
        object.source_boundary(TextPoint::new(7, Affinity::Right)),
        7
    );
    assert_eq!(
        object.source_boundary(TextPoint::new(24, Affinity::Left)),
        24
    );
    assert_eq!(object.hit(false), 7);
    assert_eq!(object.hit(true), 24);
}
#[test]
fn same_marked_text_with_selection_updates_keeps_one_group() {
    let mut p = probe("abc");
    p.select(1, false).unwrap();
    p.mark(None, "日本", Some(2..2)).unwrap();
    p.mark(None, "日本", Some(0..1)).unwrap();
    p.mark(None, "日本語", Some(3..3)).unwrap();
    p.replace(None, "日本語").unwrap();
    p.session.undo().unwrap();
    assert_eq!(p.text(), "abc");
}
#[test]
fn cancel_cannot_be_redone() {
    let mut p = probe("abc");
    p.mark(None, "語", None).unwrap();
    p.cancel_composition().unwrap();
    assert!(p.session.redo().unwrap().is_none());
    assert_eq!(p.text(), "abc");
}
#[test]
fn initially_unchanged_mark_preserves_original_undo_selection() {
    let mut p = probe("abc");
    p.select(2, false).unwrap();
    p.select(0, true).unwrap();
    p.mark(None, "ab", Some(1..1)).unwrap();
    p.mark(None, "語", None).unwrap();
    p.replace(None, "語").unwrap();
    p.session.undo().unwrap();
    assert_eq!(p.text(), "abc");
    assert_eq!(p.session.selection(), Selection::range(2, 0));
}
#[test]
fn unchanged_final_commit_records_final_redo_selection() {
    let mut p = probe("abc");
    p.mark(None, "日本", Some(0..0)).unwrap();
    p.replace(None, "日本").unwrap();
    p.session.undo().unwrap();
    p.session.redo().unwrap();
    assert_eq!(p.text(), "日本abc");
    assert_eq!(p.session.selection(), Selection::caret(6));
}
#[test]
fn wrap_boundary_affinity_and_pointer_selection_are_preserved() {
    use obim_native_editor::probe::downstream_wrap_row;
    assert_eq!(downstream_wrap_row(5, Affinity::Right, &[5, 10]), Some(1));
    assert_eq!(downstream_wrap_row(10, Affinity::Right, &[5, 10]), Some(2));
    assert_eq!(downstream_wrap_row(5, Affinity::Left, &[5, 10]), None);
    assert_eq!(downstream_wrap_row(6, Affinity::Right, &[5, 10]), None);
    let mut p = probe("abcdefghijk");
    let head = TextPoint::new(5, Affinity::Left);
    p.select_point(head, false).unwrap();
    assert_eq!(p.session.selection().head, head);
}

#[test]
fn accessibility_scalar_positions_roundtrip_without_utf16_or_grapheme_confusion() {
    use obim_native_editor::probe::{byte_to_scalar_index, scalar_index_to_byte};
    for text in ["", "ascii", "a😀e\u{301}日本\n"] {
        let boundaries: Vec<_> = text
            .char_indices()
            .map(|(byte, _)| byte)
            .chain(std::iter::once(text.len()))
            .collect();
        for (scalar, byte) in boundaries.iter().copied().enumerate() {
            assert_eq!(scalar_index_to_byte(text, scalar), Ok(byte));
            assert_eq!(byte_to_scalar_index(text, byte), Ok(scalar));
        }
        assert_eq!(
            scalar_index_to_byte(text, boundaries.len()),
            Err(EditorError::InvalidBoundary)
        );
        assert_eq!(
            byte_to_scalar_index(text, text.len() + 1),
            Err(EditorError::InvalidBoundary)
        );
    }
    let mut p = probe("a😀e\u{301}日本\n");
    let text = p.text();
    let selection = Selection::range(
        scalar_index_to_byte(&text, 7).unwrap(),
        scalar_index_to_byte(&text, 2).unwrap(),
    );
    p.session
        .select(p.session.snapshot().revision, selection)
        .unwrap();
    assert_eq!(p.session.selection(), Selection::range(text.len(), 5));
    assert_eq!(
        byte_to_scalar_index(&text, selection.anchor.offset.0),
        Ok(7)
    );
    assert_eq!(byte_to_scalar_index(&text, selection.head.offset.0), Ok(2));
    assert_eq!(p.to_utf16(5..5).unwrap(), 3..3);
    for byte in [2, 3, 4, 7, 9] {
        assert_eq!(
            byte_to_scalar_index(&text, byte),
            Err(EditorError::InvalidBoundary)
        );
    }
}

#[test]
fn accessibility_selection_validation_and_whole_value_replace_use_session_history() {
    use obim_native_editor::probe::scalar_index_to_byte;
    let mut p = probe("a😀日本\n");
    p.select(p.text().len(), false).unwrap();
    p.select(1, true).unwrap();
    let before = p.session.snapshot();
    let selection = p.session.selection();
    let select = |p: &mut Probe, anchor, head| -> Result<(), EditorError> {
        let text = p.text();
        let selection = Selection::range(
            scalar_index_to_byte(&text, anchor)?,
            scalar_index_to_byte(&text, head)?,
        );
        p.session.select(p.session.snapshot().revision, selection)
    };
    assert_eq!(
        select(&mut p, 2, usize::MAX),
        Err(EditorError::InvalidBoundary)
    );
    assert_eq!(
        select(&mut p, usize::MAX, 2),
        Err(EditorError::InvalidBoundary)
    );
    assert_eq!(p.session.selection(), selection);
    assert_eq!(p.session.snapshot().revision, before.revision);
    assert_eq!(p.text(), before.text().to_string());

    let whole = 0..p.text().encode_utf16().count();
    p.replace(Some(whole.clone()), "語😀\n").unwrap();
    assert_eq!(p.text(), "語😀\n");
    assert_eq!(p.session.selection(), Selection::caret("語😀\n".len()));
    p.session.undo().unwrap();
    assert_eq!(p.text(), before.text().to_string());
    assert_eq!(p.session.selection(), selection);
    p.session.set_read_only(true).unwrap();
    let revision = p.session.snapshot().revision;
    assert_eq!(
        p.replace(Some(whole), "blocked").unwrap_err(),
        EditorError::ReadOnly
    );
    assert_eq!(p.text(), before.text().to_string());
    assert_eq!(p.session.selection(), selection);
    assert_eq!(p.session.snapshot().revision, revision);
}

#[test]
fn synthetic_objects_rescan_after_unicode_prefix_edits_and_malformed_deletion() {
    use obim_native_editor::probe::{SyntheticObjectKind, synthetic_objects};
    let mut p = probe("前 [[inline source]]\n[[block source\nsecond line]] 後");
    let initial = synthetic_objects(&p.text());
    assert_eq!(initial.len(), 2);
    assert_eq!(initial[0].kind, SyntheticObjectKind::Inline);
    assert_eq!(initial[1].kind, SyntheticObjectKind::Block);
    assert_eq!(&p.text()[initial[0].source.clone()], "[[inline source]]");
    assert_eq!(
        &p.text()[initial[1].source.clone()],
        "[[block source\nsecond line]]"
    );
    p.replace(Some(0..0), "😀e\u{301}").unwrap();
    let shifted = synthetic_objects(&p.text());
    for (old, new) in initial.iter().zip(&shifted) {
        assert_eq!(
            new.source,
            old.source.start + "😀e\u{301}".len()..old.source.end + "😀e\u{301}".len()
        );
    }
    let close = shifted[0].source.end - 1;
    let close_utf16 = p.to_utf16(close..close + 1).unwrap();
    p.replace(Some(close_utf16), "").unwrap();
    let rescanned = synthetic_objects(&p.text());
    assert_eq!(rescanned.len(), 1);
    assert_eq!(rescanned[0].kind, SyntheticObjectKind::Block);
    assert_eq!(
        &p.text()[rescanned[0].source.clone()],
        "[[block source\nsecond line]]"
    );
    p.session.undo().unwrap();
    assert_eq!(synthetic_objects(&p.text()), shifted);
}

#[test]
fn synthetic_objects_keep_unclosed_unknown_and_nested_markers_literal() {
    use obim_native_editor::probe::synthetic_objects;
    for text in [
        "",
        "[[inline missing",
        "[[block missing\n",
        "[[unknown source]]",
        "[[inline]]",
    ] {
        assert!(synthetic_objects(text).is_empty(), "{text}");
    }
    let text = "[[inline broken [[block valid]] tail]] [[inline next]]";
    let objects = synthetic_objects(text);
    assert_eq!(objects.len(), 2);
    assert_eq!(&text[objects[0].source.clone()], "[[block valid]]");
    assert_eq!(&text[objects[1].source.clone()], "[[inline next]]");
    assert!(objects[0].source.end <= objects[1].source.start);
}
