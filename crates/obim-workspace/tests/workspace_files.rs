//! In-memory file policies must work without the desktop renderer or filesystem.
use obim_core::Session;
use obim_workspace::{
    Changes,
    attachments::{Attachment, MAX_FILES, StagedAttachments},
    bookmarks::Bookmarks,
};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

#[test]
fn existing_names_and_markdown_survive_recovery_and_deduplication() {
    let image = Attachment::image("png", b"abc".to_vec()).unwrap();
    let pdf = Attachment::file(Path::new("Guide [1].pdf"), b"abc".to_vec()).unwrap();
    assert_eq!(
        image.path(),
        "attachments/pasted-image-ba7816bf8f01cfea414140de.png"
    );
    assert_eq!(
        pdf.link(),
        r"[Guide \[1\]](./attachments/Guide--1--ba7816bf8f01cfea414140de.pdf)"
    );
    let mut staged = StagedAttachments::default();
    let text = staged.insert([&pdf, &image, &pdf]).unwrap();
    assert_eq!(text, [pdf.link(), image.link(), pdf.link()].join("\n"));
    assert_eq!(staged.paths().count(), 2);
    let note = Session::new("test".into(), &text);
    let entries = staged.referenced(&note.snapshot());
    let recovered = StagedAttachments::recover(entries).unwrap();
    assert!(Arc::ptr_eq(
        &staged.share(pdf.path()).unwrap(),
        &recovered.share(pdf.path()).unwrap()
    ));
    let updated = Session::new("test".into(), &format!("{}x\n{}", pdf.path(), image.link()));
    let kept = recovered.referenced(&updated.snapshot());
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].0, image.path());
    assert_eq!(recovered.referenced(&note.snapshot()).len(), 2);
}

#[test]
fn failed_batch_never_changes_previously_staged_files() {
    let mut staged = StagedAttachments::default();
    let old = Attachment::file(Path::new("report.pdf"), b"v1".to_vec()).unwrap();
    let new = Attachment::file(Path::new("report.pdf"), b"v2".to_vec()).unwrap();
    assert_ne!(old.path(), new.path());
    staged.insert([&old]).unwrap();
    assert!(
        staged
            .insert(std::iter::repeat_n(&new, MAX_FILES + 1))
            .is_err()
    );
    assert_eq!(staged.paths().collect::<Vec<_>>(), [old.path()]);
    staged.insert([&new]).unwrap();
    assert_eq!(staged.paths().count(), 2);
    assert!(Attachment::image("../invalid", vec![1]).is_err());
    assert!(Attachment::file(Path::new("bad\nname.pdf"), vec![1]).is_err());
}

#[test]
fn recovery_rejects_duplicate_corrupt_and_out_of_scope_entries() {
    let attachment = Attachment::file(Path::new("draft.PDF"), b"abc".to_vec()).unwrap();
    let entry = (
        attachment.path().to_owned(),
        Arc::<[u8]>::from(attachment.bytes()),
    );
    assert!(StagedAttachments::recover(vec![entry.clone(), entry.clone()]).is_err());
    for name in [
        format!("../{}", entry.0),
        entry.0.replace("attachments/", "attachments/../"),
        entry.0.replace("draft-", "draft/"),
        entry.0.replace(".PDF", ".../out"),
        entry.0.replace(".PDF", "."),
    ] {
        assert!(StagedAttachments::recover(vec![(name, entry.1.clone())]).is_err());
    }
    assert!(StagedAttachments::recover(vec![(entry.0, Arc::from(&b"xyz"[..]))]).is_err());
}

#[test]
fn bookmarks_move_once_preserving_extensions_missing_files_and_unknown_entries() {
    let original = json!({"version":4,"items":[
        {"type":"file","path":"Old/A.md","star":true},
        {"type":"folder","path":"Old","other":47},
        {"type":"file","path":"New/A.md"},
        {"type":"file","path":"Gone.md"},
        {"type":"file","path":"absent.bin"}
    ]});
    let mut bookmarks = Bookmarks::decode(Some(&serde_json::to_vec(&original).unwrap())).unwrap();
    let mut changes = Changes::default();
    changes.record_move("Old".into(), "New".into());
    changes.record_removal("Gone.md".into());
    assert!(bookmarks.remap(&changes).unwrap());
    assert!(!bookmarks.remap(&changes).unwrap());
    let encoded = bookmarks.encode().unwrap();
    assert!(encoded.ends_with(b"\n"));
    let after: Value = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(
        after,
        json!({"version":4,"items":[
            {"type":"file","path":"New/A.md","star":true},
            {"type":"folder","path":"Old","other":47},
            {"type":"file","path":"absent.bin"}
        ]})
    );
}

#[test]
fn bookmarks_distinguish_absent_and_invalid_metadata_and_skip_noops() {
    assert!(Bookmarks::decode(Some(b"{")).is_err());
    assert!(Bookmarks::decode(Some(br#"{"items":42}"#)).is_err());
    let mut bookmarks = Bookmarks::decode(None).unwrap();
    assert!(bookmarks.set(&["A.md", "A.md", "B.pdf"], true));
    assert!(!bookmarks.set(&["A.md"], true));
    assert!(!bookmarks.set(&["C.md"], false));
    assert!(bookmarks.set(&["A.md"], false));
    let bytes = bookmarks.encode().unwrap();
    let reopened = Bookmarks::decode(Some(&bytes)).unwrap();
    assert_eq!(reopened.paths().collect::<Vec<_>>(), [Path::new("B.pdf")]);
}
