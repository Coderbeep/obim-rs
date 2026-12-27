use obim_native_editor::{
    find::FindResults,
    input::{TextInput, grapheme_boundary},
    *,
};
use unicode_segmentation::UnicodeSegmentation;

#[test]
fn rope_graphemes_agree_with_unicode_across_chunks() {
    for text in [
        format!("{}{}x", "a".repeat(1020), "👩‍👩‍👧‍👦e\u{301}🇵🇱".repeat(80)),
        "🇵🇱".repeat(900),
        format!("x{}y", "\u{301}".repeat(2000)),
    ] {
        let rope = ropey::Rope::from_str(&text);
        let boundaries: Vec<_> = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect();
        for pair in boundaries.windows(2) {
            assert_eq!(grapheme_boundary(&rope, pair[0], true).unwrap(), pair[1]);
            assert_eq!(grapheme_boundary(&rope, pair[1], false).unwrap(), pair[0]);
        }
    }
}
#[test]
fn commits_and_find_keep_original_unicode_offsets() {
    let mut input = TextInput::new(Session::new("input".into(), "İİ Straße e\u{301} É é"));
    let mut find = FindResults::default();
    find.update(&input.session.snapshot(), "i");
    assert_eq!(find.ranges, vec![0..2, 2..4]);
    assert_eq!(find.next(2, false), Some(0..2));
    find.update(&input.session.snapshot(), "É");
    assert_eq!(find.ranges.len(), 3);
    let before = input.session.snapshot();
    let commit = input.replace(Some(0..2), "test").unwrap();
    assert_eq!(commit.before_revision, before.revision);
    assert_eq!(commit.changed_ranges[0].len(), 1);
    assert_eq!(before.text().to_string(), "İİ Straße e\u{301} É é");
    find.update(&input.session.snapshot(), "test");
    assert_eq!(find.ranges, vec![0..4]);
    input.mark(None, "marked", None).unwrap();
    assert!(input.cancel_composition().unwrap().is_some());
}

#[test]
fn find_matches_installed_codemirror_oracle_with_final_sigma_equivalence() {
    let oracle: serde_json::Value =
        serde_json::from_str(include_str!("data/find-oracle.json")).unwrap();
    for case in oracle["cases"].as_array().unwrap() {
        let source = case["source"].as_str().unwrap();
        let session = Session::new("oracle".into(), source);
        let mut find = FindResults::default();
        find.update(&session.snapshot(), case["query"].as_str().unwrap());
        let mut expected: Vec<_> = case["ranges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["from"].as_u64().unwrap() as usize..r["to"].as_u64().unwrap() as usize)
            .collect();
        // The reference search misses final sigma for σ. Native Find also
        // returns those occurrences so it agrees with Quick Open.
        if case["id"] == "greek" {
            expected.extend(source.match_indices('ς').map(|(at, c)| at..at + c.len()));
            expected.sort_by_key(|r| r.start);
        }
        assert_eq!(find.ranges, expected, "oracle case {}", case["id"]);
        assert_eq!(session.snapshot().text().to_string(), source);
    }
}

#[test]
fn find_projects_partial_expansions_and_equivalent_sigmas() {
    for (source, query, expected) in [
        ("ﬃf", "f", vec![0..3, 3..4]),
        ("ﬃf", "if", std::iter::once(0..4).collect()),
        ("ΟΣ οσ ος", "ΟΣ", vec![0..4, 5..9, 10..14]),
        ("ΟΣ οσ ος", "ος", vec![0..4, 5..9, 10..14]),
    ] {
        let session = Session::new("projection".into(), source);
        let mut find = FindResults::default();
        find.update(&session.snapshot(), query);
        assert_eq!(find.ranges, expected, "source={source:?} query={query:?}");
        assert_eq!(session.snapshot().text().to_string(), source);
    }
}

#[test]
fn find_projects_matches_across_rope_chunks() {
    let source = "a".repeat(4000);
    let session = Session::new("chunked".into(), &source);
    let snapshot = session.snapshot();
    let boundary = snapshot.text().chunks().next().unwrap().len();
    assert!(boundary > 0 && boundary < source.len());
    let mut find = FindResults::default();
    find.update(&snapshot, &source[..boundary + 1]);
    assert_eq!(find.ranges.first(), Some(&(0..boundary + 1)));
    assert_eq!(snapshot.text().to_string(), source);
}

#[test]
fn keyboard_bursts_are_undoable_without_merging_an_ime_or_selection() {
    use std::time::{Duration, Instant};
    let mut input =
        obim_native_editor::input::TextInput::new(obim_native_editor::Session::new("x".into(), ""));
    let now = Instant::now();
    for ch in ["a", "b", "🇵🇱"] {
        input.type_text(ch, now).unwrap();
    }
    input.type_text("z", now + Duration::from_secs(2)).unwrap();
    input.session.undo().unwrap();
    assert_eq!(input.text(), "ab🇵🇱");
    input.mark(None, "e\u{301}", None).unwrap();
    input.cancel_composition().unwrap();
    assert_eq!(input.text(), "ab🇵🇱");
    input.select(0, false).unwrap();
    input.type_text("x", now + Duration::from_secs(3)).unwrap();
    input.session.undo().unwrap();
    assert_eq!(input.text(), "ab🇵🇱");
    input.session.undo().unwrap();
    assert!(input.text().is_empty());
}

#[test]
fn undo_delete_restores_original_caret_or_directional_selection() {
    let source = "a👩‍🔬b";
    let end = source.len() - 1;
    for (before, right) in [
        (Selection::caret(1), true),
        (Selection::caret(end), false),
        (Selection::range(end, 1), true),
    ] {
        let mut input = TextInput::new(Session::new("source".into(), source));
        input.session.select(Revision(0), before).unwrap();
        input.delete(right).unwrap();
        assert_eq!(input.text(), "ab");
        assert_eq!(input.session.selection(), Selection::caret(1));
        input.session.undo().unwrap().unwrap();
        assert_eq!(input.text(), source);
        assert_eq!(input.session.selection(), before);
        input.session.redo().unwrap().unwrap();
        assert_eq!(input.text(), "ab");
    }
}

#[test]
fn find_normalizes_mixed_endings_preserving_original_bytes_and_selection_edges() {
    let source = Session::new("note".into(), "ab\r\ncd\nab\ncd\rab\r\ncd");
    let mut find = FindResults::default();
    for query in ["ab\ncd", "ab\r\ncd"] {
        find.update(&source.snapshot(), query);
        assert_eq!(find.ranges, vec![0..6, 7..12, 13..19]);
        assert_eq!(find.step(8..9, true), Some(0..6));
        assert_eq!(find.step(5..10, false), Some(13..19));
        assert_eq!(find.step(0..6, true), Some(13..19));
        assert_eq!(find.step(0..0, false), Some(0..6));
    }
    let different = Session::new("note".into(), "new revision zero");
    find.update(&different.snapshot(), "ab\r\ncd");
    assert!(find.ranges.is_empty());
}
