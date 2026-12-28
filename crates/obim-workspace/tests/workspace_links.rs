//! Exercise the public workspace API without constructing an explorer or opening a file.
use obim_core::{Edit, Session};
use obim_workspace::{
    Changes, Kind, NewKind,
    links::{FolderMatch, Index, OpenNote, Passage, SiblingLink, plan_repair},
    paths::{companion, companion_pdf, folded, normalize_directory, numbered, selection_roots},
};
use std::{ffi::OsStr, path::Path, sync::Arc};

fn index(paths: &[&str]) -> Index {
    let mut index = Index::default();
    for path in paths {
        assert!(index.insert(Path::new(path).into()));
    }
    index
}

#[test]
fn classification_and_names_preserve_existing_extensions_and_portable_spellings() {
    assert_eq!(NewKind::Note.filename("  Café  ").unwrap(), "Café.md");
    assert_eq!(
        NewKind::Note.filename("Café.MARKDOWN").unwrap(),
        "Café.MARKDOWN"
    );
    assert_eq!(NewKind::Canvas.filename("Lab").unwrap(), "Lab.canvas");
    assert_eq!(
        Kind::PdfNotes
            .renamed(OsStr::new("One.PDF"), "Two")
            .unwrap(),
        "Two.PDF"
    );
    assert_eq!(numbered(OsStr::new("part.3.pdf"), 2), "part.3 2.pdf");
    assert_eq!(
        folded(OsStr::new("CAFÉ.md")),
        folded(OsStr::new("cafe\u{301}.md"))
    );
    assert_eq!(
        normalize_directory("Reading\\Papers/").unwrap(),
        Path::new("Reading/Papers")
    );
    assert_eq!(normalize_directory("").unwrap(), Path::new(""));
    for path in [
        "/tmp",
        "../A",
        "A//B",
        "A/./C",
        "A/CON.txt",
        ".obim",
        "A/.hidden",
        "X:drive",
    ] {
        assert!(normalize_directory(path).is_none(), "{path}");
    }
}

#[test]
fn moves_use_original_ancestors_once_and_carry_pdf_companions() {
    let mut changes = Changes::default();
    changes.record_move("Notes".into(), "Archive".into());
    changes.record_move("Archive".into(), "Library".into());
    changes.record_removal("Trash".into());
    let path = companion(Path::new("Notes/A.pdf")).join("Reflection.md");
    assert_eq!(
        changes.path(&path).unwrap().as_ref(),
        Path::new("Archive/A.pdf.notes/Reflection.md")
    );
    assert!(changes.path(Path::new("Trash/x")).is_none());
    let unchanged: Arc<Path> = Path::new("Notes 2/A.md").into();
    assert!(Arc::ptr_eq(&unchanged, &changes.map(&unchanged).unwrap()));
}

#[test]
fn lookup_rejects_escape_sequences_and_never_guesses_an_ambiguous_note() {
    let mut files = index(&[
        "Topic.md",
        "Folder/Topic.markdown",
        "Folder/attachments/a b.png",
        "a b.png",
        "Folder/a b.png",
        "Root.md",
    ]);
    let note = Path::new("Folder/Note.md");
    for invalid in ["/Root.md", "../Root.md", "Folder/../Root.md", ""] {
        assert!(!files.insert(Path::new(invalid).into()));
    }
    assert!(!files.insert(Path::new("Topic.md").into()));
    assert_eq!(
        files.lookup(note, "Topic", true, false),
        FolderMatch::Ambiguous(2)
    );
    assert_eq!(
        files.lookup(note, "Folder/Topic", true, false),
        FolderMatch::Found("Folder/Topic.markdown")
    );
    assert_eq!(
        files.lookup(note, "a%20b.png", false, true),
        FolderMatch::Found("Folder/a b.png")
    );
    assert_eq!(
        files.lookup(note, "a%20b.png", false, false),
        FolderMatch::Found("a b.png")
    );
    assert_eq!(
        files.lookup(note, "../Root.md", false, false),
        FolderMatch::Found("Root.md")
    );
    for invalid in [
        "../../Root.md",
        "%2e%2e/Root.md",
        "..%2fRoot.md",
        "//Root.md",
        "bad:Root.md",
    ] {
        assert_eq!(
            files.lookup(note, invalid, false, false),
            FolderMatch::Missing,
            "{invalid}"
        );
    }
}

#[test]
fn an_invalid_move_never_builds_a_partial_index() {
    for dest in ["B.md", "../C.md", "/C.md"] {
        let mut changes = Changes::default();
        changes.record_move("A.md".into(), dest.into());
        assert!(index(&["A.md", "B.md"]).plan_moves(&changes).is_err());
    }
    let mut changes = Changes::default();
    changes.record_removal("A.md".into());
    assert!(index(&["A.md"]).plan_moves(&changes).is_err());
}

#[test]
fn the_stored_note_and_unsaved_buffer_get_independent_repairs() {
    let mut changes = Changes::default();
    changes.record_move("Topics/Old.md".into(), "Topics/New.md".into());
    let plan = index(&["Topics/Old.md", "A.md"])
        .plan_moves(&changes)
        .unwrap();
    let source = Path::new("A.md");
    let stored = "🌙 [[Old]]\r\n";
    let dirty = "before\r\n🌙 [[Old|label]]\r\nafter";
    let saved = Session::new("saved".into(), stored).snapshot();
    let mut session = Session::new("A".into(), dirty);
    let snap = session.snapshot();
    let repair = plan_repair(
        stored,
        Some(OpenNote {
            saved: saved.text(),
            snapshot: &snap,
            read_only: false,
        }),
        |s| plan.markdown_edits(source, s),
    )
    .unwrap();
    assert_eq!(repair.stored.as_deref(), Some("🌙 [[New]]\r\n"));
    let live = repair.live.unwrap();
    assert_eq!(live.saved, "🌙 [[New]]\r\n");
    session.apply_host_edits(live.revision, live.edits).unwrap();
    assert_eq!(
        session.snapshot().text(),
        "before\r\n🌙 [[New|label]]\r\nafter"
    );
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text(), dirty);
}

#[test]
fn moving_files_respects_read_only_and_changed_disk_versions() {
    let snapshot = Session::new("A".into(), "a").snapshot();
    let open = |read_only| {
        Some(OpenNote {
            saved: snapshot.text(),
            snapshot: &snapshot,
            read_only,
        })
    };
    let edits = |_: &str| vec![Edit::new(0..1, "b")];
    assert!(plan_repair("a", open(true), edits).is_err());
    assert!(plan_repair("x", open(false), edits).is_err());
    let unchanged = plan_repair("x", open(true), |_| vec![]).unwrap();
    assert!(unchanged.live.is_none() && unchanged.stored.is_none());
    assert!(plan_repair("🌙", None, edits).is_err());
    assert!(
        plan_repair("abc", None, |_| vec![
            Edit::new(0..2, "x"),
            Edit::new(1..3, "y")
        ])
        .is_err()
    );
}

#[test]
fn drafts_only_follow_pdf_references_and_never_adopt_a_moved_note_directory() {
    let files = index(&["Topic.md", "Untitled.md", "Report.pdf", "plot.png"]);
    let draft = Path::new("");
    assert_eq!(
        files.lookup(draft, "Report.pdf", false, false),
        FolderMatch::Found("Report.pdf")
    );
    for (name, wiki, image) in [
        ("Topic", true, false),
        ("plot.png", false, true),
        ("Topic.md", false, false),
        ("Report.pdf", false, true),
    ] {
        assert_eq!(files.lookup(draft, name, wiki, image), FolderMatch::Missing);
    }
    let mut changes = Changes::default();
    changes.record_move("Untitled.md".into(), "Notes/Untitled.md".into());
    changes.record_move("Topic.md".into(), "New.md".into());
    changes.record_move("Report.pdf".into(), "Papers/Report.pdf".into());
    let plan = files.plan_moves(&changes).unwrap();
    let text = "[[Topic]] [doc](Topic.md) ![image](Report.pdf) [[Report.pdf#page=2|see here]]";
    let at = text.find("Report.pdf#page").unwrap();
    assert_eq!(
        plan.draft_edits(text),
        [Edit::new(at..at + "Report.pdf".len(), "Papers/Report.pdf")]
    );
}

#[test]
fn extraction_keeps_the_selected_bytes_and_links_the_actual_sibling_name() {
    let origin = SiblingLink::new(Path::new("Daily/Snow #1.md"), |_| false).unwrap();
    let dest = SiblingLink::new(Path::new("Daily/Moon 2.md"), |_| false).unwrap();
    let text = "---\r\nkey: yes\r\n---\r\n\r\n  Moon 🌙 [log](./Log.md).\r\n";
    let at = text.find("  Moon").unwrap();
    let passage = Passage::new(text, at..text.len(), &origin).unwrap();
    assert_eq!(passage.selected(), &text[at..]);
    assert_eq!(
        passage.text(),
        format!("From [Snow #1](./Snow%20%231.md)\r\n\r\n{}", &text[at..])
    );
    assert_eq!(
        passage.replacement(&dest).unwrap(),
        Edit::new(at + 2..text.len() - 2, "[Moon 2](./Moon%202.md)")
    );
    let other = SiblingLink::new(Path::new("Outside/Moon.md"), |_| false).unwrap();
    assert!(passage.replacement(&other).is_err());
    let (published, body) = passage.into_parts();
    assert_eq!(&published[body..], &text[at..]);
}

#[test]
fn extraction_rejects_shadowed_or_split_links_and_invalid_selections() {
    assert!(
        SiblingLink::new(Path::new("Day/A B.md"), |probe| probe
            == Path::new("Day/A%20B.md"))
        .is_err()
    );
    let origin = SiblingLink::new(Path::new("Source.md"), |_| false).unwrap();
    let dest = SiblingLink::new(Path::new("Idea.md"), |_| false).unwrap();
    let text = "---\nname: Snow\n---\n\n🌙";
    for range in [4..6, text.len() - 1..text.len(), 0..usize::MAX] {
        assert!(Passage::new(text, range, &origin).is_err());
    }
    for (text, selected) in [
        ("[log][ref]\n\n[ref]: ./Log.md", "[log][ref]"),
        ("# Log\n\n[log](#log)", "# Log"),
        ("[a label](./Log.md)", "label"),
        ("\u{60}code\u{60}", "code"),
    ] {
        let start = text.find(selected).unwrap();
        let passage = Passage::new(text, start..start + selected.len(), &origin).unwrap();
        assert!(passage.replacement(&dest).is_err(), "{text}");
    }
}

#[test]
fn suggested_titles_respect_real_names_and_note_stems_and_fail_on_incomplete_scans() {
    let entries = || {
        [
            Ok(("d/UNTITLED 1.markdown".into(), Kind::Note)),
            Ok(("d/Untitled 2".into(), Kind::Folder)),
            Ok(("d/canvas 1.canvas".into(), Kind::Canvas)),
            Ok(("d/New Folder 1.md".into(), Kind::Note)),
        ]
    };
    assert_eq!(NewKind::Note.suggest(entries()).unwrap(), "Untitled 3");
    assert_eq!(NewKind::Folder.suggest(entries()).unwrap(), "New folder 2");
    assert_eq!(NewKind::Canvas.suggest(entries()).unwrap(), "Canvas 2");
    assert_eq!(NewKind::Note.suggest([]).unwrap(), "Untitled 1");
    assert!(
        NewKind::Note
            .suggest([Err(std::io::ErrorKind::PermissionDenied.into())])
            .is_err()
    );
}

#[test]
fn a_mixed_selection_only_moves_each_file_once_regardless_of_order() {
    let items = [
        (Kind::Note, "A.pdf.notes/Quote.md", 1),
        (Kind::Note, "Unrelated.md", 2),
        (Kind::Note, "Sub/One.md", 3),
        (Kind::PdfNotes, "A.pdf", 4),
        (Kind::Folder, "Sub", 5),
        (Kind::Pdf, "A.pdf", 6),
        (Kind::Note, "Unrelated.md", 7),
        (Kind::Note, "A.pdf.notes2/Other.md", 8),
    ];
    assert_eq!(
        selection_roots(&items, |&(kind, path, _)| (kind, Path::new(path).into())),
        [items[1], items[3], items[4], items[7]]
    );
    let pdf = Path::new("Research/Paper.PDF");
    assert_eq!(companion_pdf(&companion(pdf)).as_deref(), Some(pdf));
    assert_eq!(companion_pdf(Path::new("Log.md.notes")), None);
}
