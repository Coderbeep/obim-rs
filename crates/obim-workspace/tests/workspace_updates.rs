//! Verify recovery and local edits using only portable document snapshots.
use obim_core::{Edit, Revision, Session, Snapshot};
use obim_workspace::external::{Recovery, Update, dirty, plan};
use ropey::Rope;

fn unexpected_validation(_: &str, _: &str) -> bool {
    panic!("A version taken verbatim does not require combined-document validation")
}

fn unexpected_attachment_check(_: &Snapshot) -> bool {
    panic!("A dirty or rejected version cannot become a clean baseline")
}

#[test]
fn independent_edits_keep_the_remote_baseline_and_undo_only_the_local_change() {
    let source = "alpha\r\nbeta\r\n";
    let mut note = Session::new("note".into(), source);
    let initial = note.snapshot();
    note.apply_host_edits(Revision(0), vec![Edit::new(0..5, "Α")])
        .unwrap();
    let mut peer = note.fork_view();
    let remote = "alpha\r\nΒ\r\n";
    let update = plan(
        &note.snapshot(),
        initial.text(),
        Some(&Recovery::Draft),
        Some(remote),
        |base, combined| {
            assert_eq!(base, source);
            assert_eq!(combined, "Α\r\nΒ\r\n");
            true
        },
        unexpected_attachment_check,
    );
    let Update::Accept {
        base,
        change: Some(change),
        recovery,
    } = update
    else {
        panic!("expected a merge")
    };
    assert_eq!(base, remote);
    assert_eq!(recovery, Some(Recovery::Draft));
    for view in [&mut note, &mut peer] {
        view.receive_view_change(&change).unwrap();
        assert_eq!(view.snapshot().text(), "Α\r\nΒ\r\n");
        assert!(dirty(&view.snapshot(), &base, recovery.as_ref()));
    }
    assert!(!peer.can_undo());
    note.undo().unwrap().unwrap();
    assert_eq!(note.snapshot().text(), remote);
    assert!(!dirty(&note.snapshot(), &base, recovery.as_ref()));
}

#[test]
fn conflicts_and_invalid_combined_documents_never_publish() {
    let base = Rope::from_str("A\nB");
    let local = Session::new("local".into(), "X\nB").snapshot();
    assert!(matches!(
        plan(
            &local,
            &base,
            None,
            Some("Y\nB"),
            unexpected_validation,
            unexpected_attachment_check
        ),
        Update::Conflict
    ));
    assert!(matches!(
        plan(
            &local,
            &base,
            None,
            Some("A\nY"),
            |_, _| false,
            unexpected_attachment_check
        ),
        Update::Conflict
    ));
    assert!(matches!(
        plan(
            &local,
            &base,
            Some(&Recovery::Conflict),
            Some("A\nY"),
            unexpected_validation,
            unexpected_attachment_check
        ),
        Update::Conflict
    ));
    let clean = Session::new("local".into(), "A\nB").snapshot();
    assert!(matches!(
        plan(
            &clean,
            &base,
            Some(&Recovery::Changed),
            Some("A\nY"),
            unexpected_validation,
            unexpected_attachment_check
        ),
        Update::Conflict
    ));
    assert_eq!(local.text(), "X\nB");
}

#[test]
fn equal_text_does_not_clear_unpublished_attachments() {
    let local = Session::new("local".into(), "A\nB").snapshot();
    let base = Rope::from_str("old");
    let update = plan(
        &local,
        &base,
        None,
        Some("A\nB"),
        unexpected_validation,
        |current| {
            assert!(current.text().is_instance(local.text()));
            true
        },
    );
    let Update::Accept {
        base,
        change: None,
        recovery,
    } = update
    else {
        panic!("expected only a baseline change")
    };
    assert!(base.is_instance(local.text()));
    assert_eq!(recovery, Some(Recovery::Attachments));
    assert!(dirty(&local, &base, recovery.as_ref()));
    assert!(!dirty(&local, &base, None));
}

#[test]
fn a_new_clean_version_checks_the_newly_referenced_files_and_rejects_stale_delivery() {
    let mut note = Session::new("local".into(), "A");
    let before = note.snapshot();
    let update = plan(
        &before,
        before.text(),
        None,
        Some("B"),
        unexpected_validation,
        |snapshot| {
            assert_eq!(snapshot.text(), "B");
            false
        },
    );
    let Update::Accept {
        base,
        change: Some(change),
        recovery: None,
    } = update
    else {
        panic!("expected a reload")
    };
    assert!(change.snapshot().text().is_instance(&base));
    note.apply_host_edits(before.revision, vec![Edit::new(0..1, "changed")])
        .unwrap();
    assert!(!note.can_receive_view_change(&change));
    assert!(note.receive_view_change(&change).is_err());
    assert_eq!(note.snapshot().text(), "changed");
}

#[test]
fn disappearing_and_returning_files_preserve_unresolved_drafts() {
    let note = Session::new("local".into(), "draft").snapshot();
    let base = Rope::from_str("saved");
    assert!(matches!(
        plan(
            &note,
            &base,
            None,
            None,
            unexpected_validation,
            unexpected_attachment_check
        ),
        Update::Unavailable
    ));
    assert!(matches!(
        plan(
            &note,
            &base,
            None,
            Some("saved"),
            unexpected_validation,
            unexpected_attachment_check
        ),
        Update::Ignore
    ));
    let update = plan(
        &note,
        &base,
        Some(&Recovery::Conflict),
        Some("saved"),
        unexpected_validation,
        unexpected_attachment_check,
    );
    let Update::Accept {
        base: restored,
        change: None,
        recovery: Some(Recovery::Draft),
    } = update
    else {
        panic!("keep the local draft")
    };
    assert_eq!(restored, base);
    assert!(dirty(&note, &restored, Some(&Recovery::Draft)));
}
