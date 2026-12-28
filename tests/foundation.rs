use obim_native_editor::*;

#[test]
fn native_and_core_hosts_share_sessions_commands_and_view_changes() {
    let mut native = obim_native_editor::session::Session::new("shared".into(), "Café");
    let mut peer: obim_core::Session = native.fork_view();
    native.share_view(true);
    native.select(Revision(0), Selection::range(5, 0)).unwrap();
    let doc = markdown::Markdown::parse(&native.snapshot());
    obim_core::markdown::execute(&mut native, &doc, markdown::Command::Bold)
        .unwrap()
        .unwrap();
    let change: obim_core::ViewChange = native.take_view_change().unwrap();
    let commit: Commit = peer.receive_view_change(&change).unwrap();
    assert_eq!(commit.after_revision, native.snapshot().revision);
    assert_eq!(peer.snapshot().text(), "**Café**");
    assert!(peer.snapshot().text().is_instance(native.snapshot().text()));
    assert!(!peer.can_undo());
    native.undo().unwrap().unwrap();
    peer.receive_view_change(&native.take_view_change().unwrap())
        .unwrap();
    assert_eq!(peer.snapshot().text(), "Café");
}

fn session(text: &str) -> Session {
    Session::new("test".into(), text)
}
fn text(s: &Session) -> String {
    s.snapshot().text().to_string()
}
fn tx(
    s: &Session,
    edits: Vec<Edit>,
    selection_after: Selection,
    group: HistoryGroup,
) -> Transaction {
    Transaction {
        expected_revision: s.snapshot().revision,
        edits,
        selection_after,
        origin: Origin::Input,
        history_group: group,
    }
}
fn edit(s: &mut Session, range: std::ops::Range<usize>, insert: &str) -> Commit {
    s.apply(tx(
        s,
        vec![Edit::new(range.clone(), insert)],
        Selection::caret(range.start + insert.len()),
        HistoryGroup::Isolated,
    ))
    .unwrap()
}
#[test]
fn empty_eof_multiline_reversed_and_snapshot() {
    let mut s = session("");
    let old = s.snapshot();
    edit(&mut s, 0..0, "a\r\n中\né");
    let snapshot = s.snapshot();
    let len = snapshot.len_bytes();
    s.select(snapshot.revision, Selection::range(len, 0))
        .unwrap();
    let before = s.selection();
    let c = s
        .apply(tx(
            &s,
            vec![
                Edit::new(0..1, "x"),
                Edit::new(1..3, "\n"),
                Edit::new(len..len, "!"),
            ],
            Selection::range(len, 0),
            HistoryGroup::Isolated,
        ))
        .unwrap();
    assert_eq!(text(&s), "x\n中\né!");
    assert!(c.after_revision > c.before_revision);
    s.undo().unwrap().unwrap();
    assert_eq!(s.selection(), before);
    assert_eq!(text(&s), snapshot.text().to_string());
    assert_eq!(old.text().to_string(), "");
}
#[test]
fn invalid_requests_are_atomic_and_do_not_split_groups() {
    let mut s = session("éabc");
    let group = HistoryGroup::Continue(GroupId(1));
    s.apply(tx(
        &s,
        vec![Edit::new(5..5, "x")],
        Selection::caret(6),
        group,
    ))
    .unwrap();
    let before = s.snapshot();
    let selection = s.selection();
    let cases = vec![
        vec![Edit::new(1..2, "x")],
        vec![Edit::new(0..3, "x"), Edit::new(2..4, "y")],
        vec![Edit::new(2..2, "x"), Edit::new(2..2, "y")],
        vec![Edit::new(0..2, "x"), Edit::new(2..2, "y")],
        vec![Edit::new(6..7, "x")],
        vec![Edit::new(std::ops::Range { start: 4, end: 3 }, "x")],
    ];
    for edits in cases {
        assert!(s.apply(tx(&s, edits, selection, group)).is_err());
        assert_eq!(s.snapshot().revision, before.revision);
        assert_eq!(text(&s), before.text().to_string());
        assert_eq!(s.selection(), selection);
    }
    assert!(
        s.apply(tx(
            &s,
            vec![Edit::new(6..6, "z")],
            Selection::caret(100),
            group
        ))
        .is_err()
    );
    let mut stale = tx(&s, vec![], selection, group);
    stale.expected_revision = Revision(0);
    assert_eq!(s.apply(stale).unwrap_err(), EditorError::StaleRevision);
    s.apply(tx(
        &s,
        vec![Edit::new(6..6, "y")],
        Selection::caret(7),
        group,
    ))
    .unwrap();
    s.undo().unwrap();
    assert_eq!(text(&s), "éabc");
}
#[test]
fn mapping_affinity_and_adjacent_boundaries() {
    let mut s = session("abcdef");
    let c = s
        .apply(tx(
            &s,
            vec![
                Edit::new(1..3, "XYZ"),
                Edit::new(3..4, "Q"),
                Edit::new(5..5, "++"),
            ],
            Selection::caret(0),
            HistoryGroup::Isolated,
        ))
        .unwrap();
    for (offset, left, right) in [
        (0, 0, 0),
        (1, 1, 4),
        (2, 1, 4),
        (3, 4, 4),
        (4, 5, 5),
        (5, 6, 8),
        (6, 9, 9),
    ] {
        assert_eq!(
            c.change_map
                .map(TextPoint::new(offset, Affinity::Left))
                .offset,
            ByteOffset(left)
        );
        assert_eq!(
            c.change_map
                .map(TextPoint::new(offset, Affinity::Right))
                .offset,
            ByteOffset(right)
        );
    }
    assert_eq!(text(&s), "aXYZQe++f");
    s.undo().unwrap();
    assert_eq!(text(&s), "abcdef");
    s.redo().unwrap();
    assert_eq!(text(&s), "aXYZQe++f");
    let mut s = session("abcd");
    s.apply(tx(
        &s,
        vec![Edit::new(0..1, ""), Edit::new(1..2, "")],
        Selection::caret(0),
        HistoryGroup::Isolated,
    ))
    .unwrap();
    s.undo().unwrap();
    assert_eq!(text(&s), "abcd");
}
#[test]
fn utf16_is_explicit_and_preserves_all_characters() {
    let s = session("😀e\u{301}中文\r\n終");
    let snap = s.snapshot();
    let mut bytes = 0;
    let mut units = 0;
    for ch in snap.text().chars() {
        assert_eq!(
            snap.byte_to_utf16(ByteOffset(bytes)).unwrap(),
            Utf16Offset(units)
        );
        assert_eq!(
            snap.utf16_to_byte(Utf16Offset(units)).unwrap(),
            ByteOffset(bytes)
        );
        if ch.len_utf16() == 2 {
            assert!(snap.utf16_to_byte(Utf16Offset(units + 1)).is_err());
        }
        for interior in 1..ch.len_utf8() {
            assert!(snap.byte_to_utf16(ByteOffset(bytes + interior)).is_err());
        }
        bytes += ch.len_utf8();
        units += ch.len_utf16();
    }
    assert_eq!(
        snap.utf16_to_byte(Utf16Offset(units)).unwrap(),
        ByteOffset(bytes)
    );
    assert!(snap.utf16_to_byte(Utf16Offset(units + 1)).is_err());
}
#[test]
fn grouped_history_navigation_readonly_and_redo() {
    let mut s = session("abc");
    let group = HistoryGroup::Continue(GroupId(2));
    s.select(Revision(0), Selection::range(3, 1)).unwrap();
    s.apply(tx(
        &s,
        vec![Edit::new(1..3, "x")],
        Selection::caret(2),
        group,
    ))
    .unwrap();
    s.apply(tx(
        &s,
        vec![Edit::new(2..2, "😀")],
        Selection::caret(6),
        group,
    ))
    .unwrap();
    let final_selection = s.selection();
    s.undo().unwrap();
    assert_eq!(text(&s), "abc");
    assert_eq!(s.selection(), Selection::range(3, 1));
    let revision = s.snapshot().revision;
    s.apply(tx(
        &s,
        vec![Edit::new(0..1, "a")],
        Selection::caret(0),
        group,
    ))
    .unwrap();
    assert_eq!(s.snapshot().revision, revision);
    s.set_read_only(true).unwrap();
    assert_eq!(s.redo().unwrap_err(), EditorError::ReadOnly);
    assert_eq!(s.undo().unwrap_err(), EditorError::ReadOnly);
    assert_eq!(
        s.apply(tx(&s, vec![], Selection::caret(0), group))
            .unwrap_err(),
        EditorError::ReadOnly
    );
    s.select(revision, Selection::caret(1)).unwrap();
    s.set_read_only(false).unwrap();
    s.redo().unwrap();
    assert_eq!(text(&s), "ax😀");
    assert_eq!(s.selection(), final_selection);
    s.undo().unwrap();
    edit(&mut s, 0..0, "new");
    assert!(s.redo().unwrap().is_none());
    s.apply(tx(
        &s,
        vec![Edit::new(0..0, "1")],
        Selection::caret(1),
        group,
    ))
    .unwrap();
    s.select(s.snapshot().revision, Selection::caret(1))
        .unwrap();
    s.apply(tx(
        &s,
        vec![Edit::new(1..1, "2")],
        Selection::caret(2),
        group,
    ))
    .unwrap();
    s.undo().unwrap();
    assert!(text(&s).starts_with("1new"));
}
#[test]
fn host_identity_lifetime_events_and_disposal() {
    let mut host = MemoryHost::new("one".into(), "old.md", "abc");
    let token = host.session().lifetime_token();
    let other = session("abc");
    assert!(!other.accepts(&token));
    host.mark_saved("disk-etag".into()).unwrap();
    host.apply(tx(
        host.session(),
        vec![Edit::new(3..3, "!")],
        Selection::caret(4),
        HistoryGroup::Isolated,
    ))
    .unwrap();
    let snapshot = host.session().snapshot();
    host.rename("new.md").unwrap();
    assert!(host.session().accepts(&token));
    assert_eq!(host.saved_disk_version(), Some("disk-etag"));
    host.undo().unwrap();
    assert_eq!(text(host.session()), "abc");
    host.replace_document("two".into(), "other").unwrap();
    assert!(!host.session().accepts(&token));
    assert!(host.undo().unwrap().is_none());
    assert_eq!(host.saved_disk_version(), None);
    assert!(host.session().snapshot().revision > snapshot.revision);
    let token = host.session().lifetime_token();
    let retained = host.session().snapshot();
    host.dispose();
    assert!(!host.session().accepts(&token));
    assert_eq!(
        host.select(retained.revision, Selection::caret(0)),
        Err(EditorError::Disposed)
    );
    assert_eq!(
        host.replace_document("three".into(), ""),
        Err(EditorError::Disposed)
    );
    assert_eq!(host.rename("x"), Err(EditorError::Disposed));
    assert_eq!(retained.text().to_string(), "other");
    assert_eq!(snapshot.text().to_string(), "abc!");
    let events = host.drain_events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, HostEvent::Content { .. }))
    );
    assert!(matches!(events.last(), Some(HostEvent::Disposed)));
}
#[test]
fn seeded_edits_match_string_oracle_and_history() {
    let mut seed = 0x81de_u64;
    let mut random = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize
    };
    let mut s = session("α\r\n😀終");
    let mut oracle = text(&s);
    let mut states = Vec::new();
    let inserts = ["", "é", "😀", "\r\n", "中", "e\u{301}", "x"];
    for _ in 0..400 {
        let positions: Vec<_> = oracle
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(oracle.len()))
            .collect();
        let a = positions[random() % positions.len()];
        let b = positions[random() % positions.len()];
        let range = a.min(b)..a.max(b);
        let insert = inserts[random() % inserts.len()];
        let old = oracle.clone();
        let before_selection = s.selection();
        oracle.replace_range(range.clone(), insert);
        let c = edit(&mut s, range, insert);
        assert_eq!(text(&s), oracle);
        if old != oracle {
            states.push((old, before_selection, oracle.clone(), s.selection()));
            assert!(c.after_revision > c.before_revision);
        }
    }
    for previous in states.iter().rev() {
        s.undo().unwrap().unwrap();
        assert_eq!(text(&s), previous.0);
        assert_eq!(s.selection(), previous.1);
    }
    assert!(s.undo().unwrap().is_none());
    for next in states.iter() {
        s.redo().unwrap().unwrap();
        assert_eq!(text(&s), next.2);
        assert_eq!(s.selection(), next.3);
    }
}

#[test]
fn portable_reference_fixtures() {
    use serde::Deserialize;
    #[derive(Deserialize)]
    struct Corpus {
        format_version: u32,
        reference_commit: String,
        cases: Vec<Case>,
    }
    #[derive(Deserialize)]
    struct Case {
        name: String,
        classification: String,
        source_test: String,
        coordinate_unit: String,
        input: String,
        selection: [usize; 2],
        actions: Vec<Action>,
    }
    #[derive(Deserialize)]
    struct Action {
        kind: String,
        from: Option<usize>,
        to: Option<usize>,
        insert: Option<String>,
        selection_after: Option<[usize; 2]>,
        expected_source: String,
        expected_selection: Option<[usize; 2]>,
    }
    fn selection(s: &Snapshot, pair: [usize; 2]) -> Selection {
        Selection::range(
            s.utf16_to_byte(Utf16Offset(pair[0])).unwrap().0,
            s.utf16_to_byte(Utf16Offset(pair[1])).unwrap().0,
        )
    }
    let corpus: Corpus = serde_json::from_str(include_str!("data/source-history.json")).unwrap();
    assert_eq!(corpus.format_version, 1);
    assert_eq!(
        corpus.reference_commit,
        "612224567f8121eec39d11373bbf19c544caa04e"
    );
    for case in corpus.cases {
        assert!(["baseline", "new_safety"].contains(&case.classification.as_str()));
        assert!(!case.source_test.is_empty());
        assert_eq!(case.coordinate_unit, "utf16");
        let mut s = session(&case.input);
        s.select(Revision(0), selection(&s.snapshot(), case.selection))
            .unwrap();
        for action in case.actions {
            match action.kind.as_str() {
                "edit" => {
                    let snap = s.snapshot();
                    let from = snap
                        .utf16_to_byte(Utf16Offset(action.from.unwrap()))
                        .unwrap()
                        .0;
                    let to = snap
                        .utf16_to_byte(Utf16Offset(action.to.unwrap()))
                        .unwrap()
                        .0;
                    let insert = action.insert.unwrap();
                    let after = action.expected_source.clone();
                    // Validate the fixture's source independently of the rope implementation.
                    let mut oracle = text(&s);
                    oracle.replace_range(from..to, &insert);
                    assert_eq!(oracle, after, "{}", case.name);
                    let result_snap = Session::new("fixture-result".into(), &after).snapshot();
                    let after_selection = action
                        .selection_after
                        .map(|pair| selection(&result_snap, pair))
                        .unwrap_or(Selection::caret(from + insert.len()));
                    s.apply(tx(
                        &s,
                        vec![Edit::new(from..to, insert)],
                        after_selection,
                        HistoryGroup::Isolated,
                    ))
                    .unwrap();
                }
                "undo" => {
                    s.undo().unwrap().unwrap();
                }
                "redo" => {
                    s.redo().unwrap().unwrap();
                }
                other => panic!("unknown fixture action {other}"),
            }
            assert_eq!(text(&s), action.expected_source, "{}", case.name);
            if let Some(pair) = action.expected_selection {
                assert_eq!(
                    s.selection(),
                    selection(&s.snapshot(), pair),
                    "{}",
                    case.name
                );
            }
        }
    }
}

#[test]
fn cancel_only_the_active_history_group() {
    let mut s = session("abc");
    edit(&mut s, 0..0, "X");
    s.select(s.snapshot().revision, Selection::range(3, 1))
        .unwrap();
    let before = s.selection();
    let group = GroupId(99);
    // Initial no-op marked update creates no history entry to cancel.
    s.apply(tx(
        &s,
        vec![Edit::new(1..3, "ab")],
        Selection::caret(3),
        HistoryGroup::Continue(group),
    ))
    .unwrap();
    assert!(s.cancel_history_group(group).unwrap().is_none());
    s.select(s.snapshot().revision, before).unwrap();
    s.apply(tx(
        &s,
        vec![Edit::new(1..3, "中")],
        Selection::caret(4),
        HistoryGroup::Continue(group),
    ))
    .unwrap();
    let revision = s.snapshot().revision;
    assert!(s.cancel_history_group(GroupId(100)).unwrap().is_none());
    assert_eq!(s.snapshot().revision, revision);
    // Same marked text with a new relative selection must keep composition grouped.
    s.apply(tx(
        &s,
        vec![Edit::new(1..4, "中")],
        Selection::caret(1),
        HistoryGroup::Continue(group),
    ))
    .unwrap();
    s.apply(tx(
        &s,
        vec![Edit::new(1..4, "日本")],
        Selection::caret(7),
        HistoryGroup::Continue(group),
    ))
    .unwrap();
    let commit = s.cancel_history_group(group).unwrap().unwrap();
    assert!(commit.after_revision > commit.before_revision);
    assert_eq!(text(&s), "Xabc");
    assert_eq!(s.selection(), before);
    assert!(s.redo().unwrap().is_none());
    s.undo().unwrap();
    assert_eq!(text(&s), "abc");
    s.apply(tx(
        &s,
        vec![Edit::new(0..0, "z")],
        Selection::caret(1),
        HistoryGroup::Continue(group),
    ))
    .unwrap();
    s.set_read_only(true).unwrap();
    assert_eq!(
        s.cancel_history_group(group).unwrap_err(),
        EditorError::ReadOnly
    );
    s.set_read_only(false).unwrap();
    assert!(s.cancel_history_group(group).unwrap().is_none());
    edit(&mut s, 0..0, "q");
    let snapshot = s.snapshot();
    assert!(s.cancel_history_group(group).unwrap().is_none());
    assert_eq!(text(&s), snapshot.text().to_string());
}

#[test]
fn workspace_cancellation_is_distinct_from_document_and_save_versions() {
    let mut host = MemoryHost::new("id".into(), "path", "source");
    let other = MemoryHost::new("id".into(), "path", "source");
    let workspace = host.workspace_token();
    let lifetime = host.session().lifetime_token();
    let revision = host.session().snapshot().revision;
    assert!(!other.accepts_workspace(&workspace));
    host.mark_saved("saved".into()).unwrap();
    host.invalidate_workspace().unwrap();
    assert!(!host.accepts_workspace(&workspace));
    assert!(host.session().accepts(&lifetime));
    assert_eq!(host.session().snapshot().revision, revision);
    assert_eq!(host.saved_disk_version(), Some("saved"));
    let workspace = host.workspace_token();
    host.replace_document("new".into(), "other").unwrap();
    assert!(host.accepts_workspace(&workspace));
    assert!(!host.session().accepts(&lifetime));
    host.dispose();
    assert!(!host.accepts_workspace(&workspace));
    assert_eq!(host.invalidate_workspace(), Err(EditorError::Disposed));
}

#[test]
fn grouped_noop_commit_updates_redo_selection() {
    let mut s = session("abc");
    let group = HistoryGroup::Continue(GroupId(17));
    s.apply(tx(
        &s,
        vec![Edit::new(0..0, "日本")],
        Selection::caret(0),
        group,
    ))
    .unwrap();
    let revision = s.snapshot().revision;
    s.apply(tx(
        &s,
        vec![Edit::new(0..6, "日本")],
        Selection::caret(6),
        group,
    ))
    .unwrap();
    assert_eq!(s.snapshot().revision, revision);
    s.close_history_group();
    s.undo().unwrap().unwrap();
    assert_eq!(text(&s), "abc");
    assert_eq!(s.selection(), Selection::caret(0));
    s.redo().unwrap().unwrap();
    assert_eq!(text(&s), "日本abc");
    assert_eq!(s.selection(), Selection::caret(6));
}

#[test]
fn grouped_initial_noop_retains_reversed_original_selection() {
    let mut s = session("abc");
    let original = Selection::range(2, 0);
    s.select(s.snapshot().revision, original).unwrap();
    let group = HistoryGroup::Continue(GroupId(18));
    s.apply(tx(
        &s,
        vec![Edit::new(0..2, "ab")],
        Selection::caret(1),
        group,
    ))
    .unwrap();
    assert_eq!(s.snapshot().revision, Revision(0));
    // Rejection cannot discard the original selection seed.
    assert!(
        s.apply(tx(
            &s,
            vec![Edit::new(0..2, "語")],
            Selection::caret(1),
            group
        ))
        .is_err()
    );
    s.apply(tx(
        &s,
        vec![Edit::new(0..2, "語")],
        Selection::caret(3),
        group,
    ))
    .unwrap();
    s.apply(tx(
        &s,
        vec![Edit::new(0..3, "語")],
        Selection::caret(0),
        group,
    ))
    .unwrap();
    s.close_history_group();
    s.undo().unwrap().unwrap();
    assert_eq!(text(&s), "abc");
    assert_eq!(s.selection(), original);
    s.redo().unwrap().unwrap();
    assert_eq!(text(&s), "語c");
    assert_eq!(s.selection(), Selection::caret(0));
}

#[test]
fn explicit_navigation_closes_pending_group_selection_seed() {
    let mut s = session("abc");
    let group = HistoryGroup::Continue(GroupId(19));
    s.select(Revision(0), Selection::range(2, 0)).unwrap();
    s.apply(tx(
        &s,
        vec![Edit::new(0..2, "ab")],
        Selection::caret(1),
        group,
    ))
    .unwrap();
    s.select(Revision(0), Selection::caret(3)).unwrap();
    s.apply(tx(
        &s,
        vec![Edit::new(3..3, "!")],
        Selection::caret(4),
        group,
    ))
    .unwrap();
    s.undo().unwrap().unwrap();
    assert_eq!(text(&s), "abc");
    assert_eq!(s.selection(), Selection::caret(3));
}
