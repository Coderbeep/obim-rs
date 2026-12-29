use super::*;
use obim_workspace::links::pdf_mentions;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::sync::Arc;
use tempfile::TempDir;

struct Vault {
    _temp: TempDir,
    folder: Folder,
}
impl Vault {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let folder = Folder::open(temp.path()).unwrap();
        Self {
            _temp: temp,
            folder,
        }
    }
    fn put(&self, path: &str, data: &str) -> PathBuf {
        let path = self.folder.path.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }
    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path.join(path)).unwrap()
    }
    fn item(&self, path: &str) -> Item {
        let path = Path::new(path);
        self.folder
            .scan(path.parent().unwrap())
            .unwrap()
            .into_iter()
            .find(|row| row.physical().as_ref() == path)
            .unwrap()
    }
    fn rename(&self, from: &str, name: &str) -> io::Result<Mutation> {
        self.folder
            .relocate(&[self.item(from)], Destination::Rename(name.into()), None)
    }
    fn move_to(&self, items: &[&str], dest: &str) -> io::Result<Mutation> {
        let items = items.iter().map(|name| self.item(name)).collect::<Vec<_>>();
        let target = Destination::Into {
            parent: dest.into(),
            inode: None,
        };
        self.folder.relocate(&items, target, None)
    }
}

#[test]
fn rename_preserves_extension_text_bytes_and_bookmark_metadata() {
    let v = Vault::new();
    v.put("Old.markdown", "[[Old]]");
    let inbound = v.put(
        "Source.MD",
        "\u{feff}[[Old#Section|label]]\r\n\n[link](Old.markdown)\r\n",
    );
    fs::set_permissions(&inbound, fs::Permissions::from_mode(0o640)).unwrap();
    v.put(".obim/bookmarks.json",r#"{"color":"red","items":[{"type":"file","path":"Old.markdown","other":1},{"type":"heading","path":"Old.markdown"},{"type":"file","path":"stale.md"}]}"#);
    v.put(".hidden/hidden.md", "[[Old]]");
    let result = v.rename("Old.markdown", "  Notes 2  ").unwrap();
    assert_eq!(
        result
            .changes
            .map(&Arc::from(Path::new("Old.markdown")))
            .unwrap()
            .as_ref(),
        Path::new("Notes 2.markdown")
    );
    assert_eq!(v.read("Notes 2.markdown"), "[[Notes 2]]");
    assert_eq!(
        v.read("Source.MD"),
        "\u{feff}[[Notes 2#Section|label]]\r\n\n[link](Notes%202.markdown)\r\n"
    );
    assert_eq!(v.read(".hidden/hidden.md"), "[[Old]]");
    assert_eq!(
        inbound.metadata().unwrap().permissions().mode() & 0o777,
        0o640
    );
    let meta: serde_json::Value = serde_json::from_str(&v.read(".obim/bookmarks.json")).unwrap();
    assert_eq!(meta["color"], "red");
    assert_eq!(meta["items"][0]["other"], 1);
    assert_eq!(meta["items"][0]["path"], "Notes 2.markdown");
    assert_eq!(meta["items"][1]["path"], "Old.markdown");
    assert_eq!(meta["items"][2]["path"], "stale.md");
    assert!(v.rename("Notes 2.markdown", "Another.markdown").is_ok());
    assert_eq!(v.read("Another.markdown"), "[[Another]]");
}

#[test]
fn case_only_rename_no_clobber_and_invalid_names() {
    let v = Vault::new();
    v.put("Old.md", "Original");
    v.put("Other.md", "Separate");
    for name in [
        "Other",
        "..",
        "",
        "sub/file",
        "  .hidden",
        "../outside",
        "two\nlines",
        "C:stuff",
        "a\\b",
    ] {
        assert!(v.rename("Old.md", name).is_err(), "{name}");
        assert_eq!(v.read("Old.md"), "Original");
        assert_eq!(v.read("Other.md"), "Separate");
    }
    v.rename("Old.md", "old").unwrap();
    assert!(
        v.folder
            .scan(Path::new(""))
            .unwrap()
            .iter()
            .any(|i| i.path.as_ref() == Path::new("old.md"))
    );
    assert_eq!(v.read("old.md"), "Original");
}

#[test]
fn move_only_roots_number_collisions_and_rewrite_in_both_directions() {
    let v = Vault::new();
    v.put("A/Name.md", "a");
    v.put("B/Name.md", "b");
    v.put("Dest/Name.md", "keep");
    v.put("C/Nested/child.md", "[z](../../Z.md)");
    v.put("Z.md", "[child](C/Nested/child.md)");
    v.put("Outside/Nested.md", "Distinct");
    let result = v
        .move_to(
            &[
                "A/Name.md",
                "B/Name.md",
                "C/Nested/child.md",
                "C",
                "Dest/Name.md",
            ],
            "Dest",
        )
        .unwrap();
    assert_eq!(result.changes.destinations().count(), 3);
    assert_eq!(v.read("Dest/Name.md"), "keep");
    assert_eq!(v.read("Dest/Name 1.md"), "a");
    assert_eq!(v.read("Dest/Name 2.md"), "b");
    assert_eq!(v.read("Dest/C/Nested/child.md"), "[z](../../../Z.md)");
    assert_eq!(v.read("Z.md"), "[child](Dest/C/Nested/child.md)");
    assert!(v.move_to(&["Dest"], "Dest/C/Nested").is_err());
    assert!(v.move_to(&["Dest/C"], "Dest/C").is_err());
    assert_eq!(
        result
            .changes
            .path(Path::new("C/Nested/child.md"))
            .unwrap()
            .as_ref(),
        Path::new("Dest/C/Nested/child.md")
    );
    assert_eq!(
        result.changes.path(Path::new("C-other")).unwrap().as_ref(),
        Path::new("C-other")
    );
}

#[test]
fn pdf_and_hidden_empty_companion_follow_file_and_avoid_unrelated_notes() {
    let v = Vault::new();
    v.put("A.pdf", "pdf bytes");
    v.put("A.pdf.notes/One.md", "[[A.pdf#page=1]]");
    v.put("Dest/A.pdf.notes/Keep.md", "leave");
    v.put("B.pdf", "other");
    v.put("B.pdf.notes/.DS_Store", "");
    v.put(
        "Link.md",
        "[A](A.pdf#page=1&annotation=123R) [[A.pdf#page=1|hello]]",
    );
    v.move_to(&["A.pdf", "A.pdf.notes/One.md", "B.pdf"], "Dest")
        .unwrap();
    assert_eq!(v.read("Dest/A 1.pdf"), "pdf bytes");
    assert_eq!(
        v.read("Dest/A 1.pdf.notes/One.md"),
        "[[Dest/A 1.pdf#page=1]]"
    );
    assert_eq!(v.read("Dest/A.pdf.notes/Keep.md"), "leave");
    assert_eq!(
        v.read("Link.md"),
        "[A](Dest/A%201.pdf#page=1&annotation=123R) [[Dest/A 1.pdf#page=1|hello]]"
    );
    assert_eq!(v.read("Dest/B.pdf.notes/.DS_Store"), "");
    v.rename("Dest/A 1.pdf", "New").unwrap();
    assert_eq!(
        v.read("Dest/New.pdf.notes/One.md"),
        "[[Dest/New.pdf#page=1]]"
    );
    assert!(v.move_to(&["Dest/New.pdf"], "Dest/New.pdf.notes").is_err());
}

#[test]
fn stale_rows_swapped_destinations_and_links_never_escape_root() {
    let v = Vault::new();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("private.md"), "[[Old]]").unwrap();
    let note = v.put("Old.md", "hello");
    let item = v.item("Old.md");
    let original = v.put("Dest/x", "x");
    let into = Destination::Into {
        parent: "Dest".into(),
        inode: v.item("Dest").inode,
    };
    fs::rename(original.parent().unwrap(), v.folder.path.join("Renamed")).unwrap();
    fs::create_dir(v.folder.path.join("Dest")).unwrap();
    assert!(
        v.folder
            .relocate(std::slice::from_ref(&item), into, None)
            .is_err()
    );
    fs::rename(&note, v.folder.path.join("Previously.md")).unwrap();
    v.put("Old.md", "replacement");
    assert!(
        v.folder
            .relocate(&[item], Destination::Rename("Moved".into()), None)
            .is_err()
    );
    symlink(outside.path(), v.folder.path.join("There")).unwrap();
    symlink(
        outside.path().join("private.md"),
        v.folder.path.join("external.md"),
    )
    .unwrap();
    assert!(v.move_to(&["Old.md"], "There").is_err());
    assert!(v.rename("Old.md", "external").is_err());
    assert!(v.move_to(&["Old.md"], "../").is_err());
    v.rename("Old.md", "RenamedNote").unwrap();
    assert_eq!(v.read("RenamedNote.md"), "replacement");
    assert_eq!(
        fs::read_to_string(outside.path().join("private.md")).unwrap(),
        "[[Old]]"
    );
}

#[test]
fn failing_bookmark_commit_restores_original_inodes_content_and_paths() {
    let v = Vault::new();
    let src = v.put("Old.md", "[[Old]]");
    let inbound = v.put("Read me.md", "[old](Old.md)");
    let a = src.metadata().unwrap().ino();
    let b = inbound.metadata().unwrap().ino();
    v.put(".obim/bookmarks.json", "invalid metadata");
    assert!(v.rename("Old.md", "After").is_err());
    assert_eq!(v.read("Read me.md"), "[old](Old.md)");
    assert_eq!(v.read("Old.md"), "[[Old]]");
    assert_eq!(src.metadata().unwrap().ino(), a);
    assert_eq!(inbound.metadata().unwrap().ino(), b);
    assert_eq!(v.folder.scan(Path::new("")).unwrap().len(), 2);
    assert_eq!(v.read(".obim/bookmarks.json"), "invalid metadata");
}

#[test]
fn stale_link_snapshot_and_read_only_notes_abort_without_overwriting() {
    let v = Vault::new();
    v.put("Old.md", "hello");
    let inbound = v.put("a.md", "[[Old]]");
    let mut changes = Changes::default();
    changes.record_move("Old.md".into(), "Next.md".into());
    let batch = links::prepare(&v.folder, &changes, None).unwrap();
    fs::write(&inbound, "external").unwrap();
    assert!(batch.notes[0].publish(&v.folder).is_err());
    assert_eq!(v.read("a.md"), "external");
    fs::write(&inbound, "[[Old]]").unwrap();
    fs::set_permissions(&inbound, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(v.rename("Old.md", "Next").is_err());
    assert_eq!(v.read("Old.md"), "hello");
    assert_eq!(v.read("a.md"), "[[Old]]");
}

#[test]
fn canvas_creation_is_exclusive_and_can_reopen_as_a_writable_board() {
    let v = Vault::new();
    let (to, name) = v.folder.prepare(Path::new(""), NewKind::Canvas).unwrap();
    assert_eq!(name, "Canvas 1");
    let path = v.folder.create(&to, NewKind::Canvas, &name).unwrap();
    assert_eq!(path, Path::new("Canvas 1.canvas"));
    let (file, session) = v.folder.read_resource(&path, None).unwrap();
    assert!(file.is_canvas() && file.is_text() && !session.is_read_only());
    assert_eq!(session.snapshot().text(), crate::standalone::canvas::EMPTY);
    assert!(
        v.folder
            .create(&to, NewKind::Canvas, "Canvas 1.canvas")
            .is_err()
    );
    assert_eq!(
        v.folder.prepare(Path::new(""), NewKind::Canvas).unwrap().1,
        "Canvas 2"
    );
    let renamed = v.item("Canvas 1.canvas").renamed("Layout").unwrap();
    assert_eq!(renamed, "Layout.canvas");
    assert_eq!(
        NewKind::Canvas.filename("Layout.CANVAS").unwrap(),
        "Layout.CANVAS"
    );
}

#[test]
fn canvas_moves_apply_to_closed_files_and_open_drafts_without_touching_card_text() {
    let v = Vault::new();
    let saved = r#"{"nodes":[{"id":"a","type":"file","file":"Old.md","x":1,"y":1,"width":200,"height":120},{"id":"b","type":"text","text":"Old.md","x":301,"y":1,"width":280,"height":120}]}"#;
    let draft = saved.replace("\"x\":1,", "\"x\":226,");
    let expected = saved.replace("\"file\":\"Old.md\"", "\"file\":\"Fresh.md\"");
    v.put("Old.md", "Notes");
    v.put("Open.canvas", saved);
    v.put("Boards/Closed.CANVAS", saved);
    v.put("Invalid.canvas", "{\"nodes\":[");
    let active = Active {
        read_only: false,
        key: NoteKey::File(Path::new("Open.canvas").into()),
        saved: saved.into(),
        snapshot: Session::new("doc".into(), &draft).snapshot(),
    };
    let mutation = v
        .folder
        .relocate(
            &[v.item("Old.md")],
            Destination::Rename("Fresh".into()),
            Some(active),
        )
        .unwrap();
    assert_eq!(v.read("Open.canvas"), expected);
    assert_eq!(v.read("Boards/Closed.CANVAS"), expected);
    assert_eq!(v.read("Invalid.canvas"), "{\"nodes\":[");
    let open = &mutation.active[&NoteKey::File(Path::new("Open.canvas").into())];
    assert_eq!(open.saved, expected.as_str());
    let mut patched = draft;
    for edit in open.edits.iter().rev() {
        patched.replace_range(edit.range.start.0..edit.range.end.0, &edit.insert);
    }
    assert_eq!(patched, expected.replace("\"x\":1,", "\"x\":226,"));
}

#[test]
fn quote_moves_keep_edited_aliases_when_switching_to_encoded_markdown() {
    use obim_native_editor::markdown::{PdfFocus, PdfReference};
    let v = Vault::new();
    v.put("Field/Report.pdf", "paper");
    let focus = PdfFocus::Quote {
        start: (0, 0),
        end: (0, 8),
        check: [0xab; 16],
    };
    let original = PdfReference::passage_link("Field/Report.pdf", 1, Some(&focus)).unwrap();
    let alias = original.replace("Field/Report, p. 1", "Field result");
    v.put("Claim.md", &format!("{original}\n\n{alias}"));
    v.rename("Field/Report.pdf", "Study %% revision").unwrap();
    let path: Arc<Path> = Path::new("Field/Study %% revision.pdf").into();
    let target = PdfReference::passage_link(path.to_str().unwrap(), 1, Some(&focus)).unwrap();
    let next = v.read("Claim.md");
    assert!(next.starts_with(&target), "{next}");
    assert!(
        next.contains("[Field result](Field/Study%20%25%25%20revision.pdf#"),
        "{next}"
    );
    let mut found = 0;
    pdf_mentions(&next, Path::new("Claim.md"), path, |hit| {
        assert_eq!(hit.reference.focus.as_ref(), Some(&focus));
        found += 1;
        true
    });
    assert_eq!(found, 2, "{next}");
}

#[test]
fn untitled_draft_repairs_only_workspace_pdf_links_by_id() {
    let v = Vault::new();
    v.put("Old.pdf", "paper");
    v.put("Old.pdf.notes/Reading.md", "metadata");
    v.put("Untitled.md", "not the draft");
    let id = uuid::Uuid::new_v4();
    let draft = "---\r\nkey: Old.pdf\r\n---\r\n[[Old.pdf#page=2&selection=0,0,1,2&obim-quote=0123456789abcdef0123456789abcdef|a label]]\r\n![image](Old.pdf)\r\n";
    let active = Active {
        read_only: false,
        key: NoteKey::Draft(id),
        saved: "".into(),
        snapshot: Session::new("draft".into(), draft).snapshot(),
    };
    let mutation = v
        .folder
        .relocate(
            &[v.item("Old.pdf")],
            Destination::Rename("Revised.pdf".into()),
            Some(active),
        )
        .unwrap();
    let changed = &mutation.active[&NoteKey::Draft(id)];
    assert_eq!(changed.edits.len(), 1);
    let at = draft.find("[[Old.pdf").unwrap() + 2;
    assert_eq!(
        changed.edits[0],
        obim_native_editor::Edit::new(at..at + 7, "Revised.pdf")
    );
    assert_eq!(v.read("Untitled.md"), "not the draft");
    assert_eq!(v.read("Revised.pdf.notes/Reading.md"), "metadata");
}

#[test]
fn draft_and_saved_text_relocate_independently() {
    let v = Vault::new();
    v.put("Old.md", "old");
    v.put("Current.md", "[[Old]]");
    let active = Active {
        read_only: false,
        key: NoteKey::File(Path::new("Current.md").into()),
        saved: "[[Old]]".into(),
        snapshot: Session::new("doc".into(), "draft [[Old#test]]!").snapshot(),
    };
    let mutation = v
        .folder
        .relocate(
            &[v.item("Old.md")],
            Destination::Rename("New note".into()),
            Some(active),
        )
        .unwrap();
    assert_eq!(v.read("Current.md"), "[[New note]]");
    let active = &mutation.active[&NoteKey::File(Path::new("Current.md").into())];
    assert_eq!(active.saved, "[[New note]]");
    assert_eq!(active.edits.len(), 1);
    assert_eq!(
        active.edits[0],
        obim_native_editor::Edit::new(8..11, "New note")
    );
}

#[test]
fn trash_capture_rejects_replaced_item_and_tracks_only_completed_removals() {
    let v = Vault::new();
    let bin = tempfile::tempdir().unwrap();
    let old = v.put("A.md", "old");
    v.put("B.md", "keep");
    v.put("C/C.md", "nested");
    v.put(
        ".obim/bookmarks.json",
        r#"{"items":[{"type":"file","path":"B.md"},{"type":"file","path":"C/C.md"}]}"#,
    );
    let plan = v.folder.prepare_trash(&[v.item("A.md")]).unwrap();
    fs::rename(old, v.folder.path.join("Original.md")).unwrap();
    v.put("A.md", "replacement");
    assert!(
        v.folder
            .trash_with(plan, |_, _| panic!("stale selection"))
            .is_err()
    );
    let plan = v
        .folder
        .prepare_trash(&[v.item("B.md"), v.item("C"), v.item("C/C.md")])
        .unwrap();
    let result = v
        .folder
        .trash_with(plan, |path, dir| {
            if !dir {
                return Err(io::Error::other("denied"));
            }
            let dst = bin.path().join("C");
            fs::rename(path, &dst)?;
            Ok(Some(dst))
        })
        .unwrap();
    assert!(result.warning.unwrap().contains("denied"));
    let mut expected = Changes::default();
    expected.record_removal("C".into());
    assert_eq!(result.changes, expected);
    assert_eq!(v.read("A.md"), "replacement");
    assert_eq!(v.read("B.md"), "keep");
    assert_eq!(
        v.folder.bookmarks().unwrap(),
        vec![Arc::<Path>::from(Path::new("B.md"))]
    );
    assert!(!v.read(".obim/bookmarks.json").contains("C/C.md"));
}

#[test]
fn trash_pdf_failure_puts_the_pdf_back_without_overwriting() {
    let v = Vault::new();
    let bin = tempfile::tempdir().unwrap();
    v.put("Paper.pdf", "contents");
    v.put("Paper.pdf.notes/X.md", "companion");
    let plan = v.folder.prepare_trash(&[v.item("Paper.pdf")]).unwrap();
    let result = v.folder.trash_with(plan, |path, dir| {
        if dir {
            return Err(io::Error::other("can’t move folder"));
        }
        let dst = bin.path().join("Paper.pdf");
        fs::rename(path, &dst)?;
        Ok(Some(dst))
    });
    assert!(result.is_err());
    assert_eq!(v.read("Paper.pdf"), "contents");
    assert_eq!(v.read("Paper.pdf.notes/X.md"), "companion");
}

fn into(parent: &str) -> Destination {
    Destination::Into {
        parent: parent.into(),
        inode: None,
    }
}

#[test]
fn copies_are_exclusive_and_safe_under_concurrent_name_collisions() {
    let v = Vault::new();
    v.put("Note.md", "original");
    v.put("Note 1.md", "unrelated");
    let file = v.item("Note.md");
    std::thread::scope(|s| {
        let jobs = (0..4)
            .map(|_| {
                s.spawn(|| {
                    v.folder
                        .copy(Transfer::Internal(vec![file.clone()]), into(""))
                        .unwrap()
                })
            })
            .collect::<Vec<_>>();
        let mut paths = jobs
            .into_iter()
            .map(|job| job.join().unwrap().paths[0].clone())
            .collect::<Vec<_>>();
        paths.sort();
        assert_eq!(
            paths,
            (2..=5)
                .map(|i| PathBuf::from(format!("Note {i}.md")))
                .collect::<Vec<_>>()
        );
    });
    assert_eq!(v.read("Note 1.md"), "unrelated");
    for i in 2..=5 {
        assert_eq!(v.read(&format!("Note {i}.md")), "original");
    }
    assert_eq!(v.folder.scan(Path::new("")).unwrap().len(), 6);
}

#[test]
fn recursive_import_filters_metadata_duplicates_and_children_and_reports_partial_failure() {
    let external = Vault::new();
    let v = Vault::new();
    let leaf = external.put("Demo/sub/leaf.md", "test");
    external.put("Demo/.DS_Store", "ignored");
    let valid = external.folder.path.join("Demo");
    let bad = external.folder.path.join("Bad");
    external.put("Bad/ordinary.md", "not published");
    symlink(&leaf, bad.join("link.md")).unwrap();
    let input = Transfer::External(vec![leaf, valid.clone(), valid, bad]);
    let copied = v.folder.copy(input, into("")).unwrap();
    assert_eq!(copied.paths, vec![PathBuf::from("Demo")]);
    assert_eq!(copied.errors.len(), 1);
    assert!(copied.errors[0].contains("Symbolic links"));
    assert_eq!(v.read("Demo/sub/leaf.md"), "test");
    assert!(!v.folder.path.join("Demo/.DS_Store").exists());
    assert_eq!(fs::read_dir(&v.folder.path).unwrap().count(), 1);
    assert!(
        v.folder
            .copy(Transfer::Internal(vec![v.item("Demo")]), into("Demo/sub"))
            .is_err()
    );
    assert_eq!(
        fs::read_dir(v.folder.path.join("Demo/sub"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn external_attachment_requires_only_regular_notes_and_keeps_the_originals() {
    let external = Vault::new();
    let v = Vault::new();
    v.put("Guide.pdf", "pdf bytes");
    let note = external.put("A.md", "contents");
    let other = external.put("B.png", "other");
    let pdf = Destination::Attach(v.item("Guide.pdf"));
    assert!(
        v.folder
            .copy(Transfer::External(vec![note.clone(), other]), pdf.clone())
            .is_err()
    );
    assert!(!v.folder.path.join("Guide.pdf.notes").exists());
    v.folder
        .copy(Transfer::External(vec![note.clone()]), pdf)
        .unwrap();
    assert_eq!(v.read("Guide.pdf.notes/A.md"), "contents");
    assert_eq!(fs::read_to_string(note).unwrap(), "contents");
    let row = v.item("Guide.pdf");
    assert_eq!(row.kind, Kind::PdfNotes);
    v.put("A.md", "workspace");
    v.folder
        .relocate(&[v.item("A.md")], Destination::Attach(row), None)
        .unwrap();
    assert_eq!(v.read("Guide.pdf.notes/A 1.md"), "workspace");
    assert!(!v.folder.path.join("A.md").exists());
}

#[test]
fn invalid_portable_names_and_hidden_metadata_cannot_be_published() {
    let v = Vault::new();
    for bad in [
        "CON",
        "prn.md",
        "aux",
        "LPT3.txt",
        "trailing.",
        "COM¹",
        "a|b",
        "a?",
        "a*",
        "a\"b",
        "a<",
        "a>",
    ] {
        assert!(NewKind::Note.filename(bad).is_err(), "{bad}");
        assert!(
            v.folder
                .copy(Transfer::Images(vec![(bad.to_owned(), vec![1])]), into(""))
                .is_err(),
            "{bad}"
        );
    }
    for bad in [".obim", "../outside", "a/b", " x.png"] {
        assert!(
            v.folder
                .copy(Transfer::Images(vec![(bad.to_owned(), vec![1])]), into(""))
                .is_err()
        );
    }
    assert!(v.folder.scan(Path::new("")).unwrap().is_empty());
}

#[test]
fn adding_a_note_rejects_replaced_pdfs_and_replaced_or_new_companions() {
    let vault = Vault::new();
    let root = &vault.folder.path;
    let owner = vault.put("Test.pdf", "first");
    let prepared = || {
        vault
            .folder
            .prepare_pdf_note(vault.item("Test.pdf"))
            .unwrap()
            .0
    };
    let create = |target: &Target| vault.folder.create(target, NewKind::Note, "Summary");
    let target = prepared();
    fs::rename(&owner, root.join("first.pdf")).unwrap();
    vault.put("Test.pdf", "second");
    assert!(create(&target).is_err());
    assert!(!root.join("Test.pdf.notes").exists());
    let target = prepared();
    let notes = root.join("Test.pdf.notes");
    fs::create_dir(&notes).unwrap();
    assert!(create(&target).is_err());
    let target = prepared();
    fs::rename(&notes, root.join("elsewhere")).unwrap();
    symlink(root.join("elsewhere"), &notes).unwrap();
    assert!(create(&target).is_err());
    assert!(fs::read_dir(&notes).unwrap().next().is_none());
}

#[test]
fn replacing_a_companion_while_a_pdf_is_selected_rejects_all_group_actions() {
    for existing in [false, true] {
        let v = Vault::new();
        let root = &v.folder.path;
        v.put("Paper.pdf", "pdf");
        if existing {
            v.put("Paper.pdf.notes/Before.md", "original");
        }
        let row = v.item("Paper.pdf");
        if existing {
            fs::rename(root.join("Paper.pdf.notes"), root.join("Original")).unwrap();
        }
        v.put("Paper.pdf.notes/Other.md", "foreign");
        let selected = std::slice::from_ref(&row);
        assert!(v.folder.prepare_trash(selected).is_err());
        assert!(v.folder.prepare_pdf_note(row.clone()).is_err());
        assert!(
            v.folder
                .relocate(selected, Destination::Rename("Changed".into()), None)
                .is_err()
        );
        assert_eq!(v.read("Paper.pdf"), "pdf");
        assert_eq!(v.read("Paper.pdf.notes/Other.md"), "foreign");
        assert!(!root.join("Changed.pdf").exists());
    }
}

#[test]
fn rollback_never_installs_a_swapped_backup_or_replaces_a_newer_edit() {
    for edit_backup in [false, true] {
        let v = Vault::new();
        let note = v.put("Incoming.md", "original");
        let update = replace::Replacement {
            from: "Incoming.md".into(),
            to: "Incoming.md".into(),
            inode: note.metadata().unwrap().ino(),
            previous: "original".into(),
            content: "repaired".into(),
        };
        let published = update.publish(&v.folder).unwrap();
        let backup = fs::read_dir(&v.folder.path)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| path != &note)
            .unwrap();
        if edit_backup {
            fs::rename(&backup, v.folder.path.join("saved-original")).unwrap();
            fs::write(&backup, "unrelated").unwrap();
        } else {
            fs::write(&note, "external").unwrap();
        }
        assert!(published.restore().is_err());
        assert_eq!(
            v.read("Incoming.md"),
            if edit_backup { "repaired" } else { "external" }
        );
        assert_eq!(
            fs::read_to_string(&backup).unwrap(),
            if edit_backup { "unrelated" } else { "original" }
        );
    }
}

#[test]
fn task_paths_follow_folder_moves_renames_and_only_successful_trash_actions() {
    let v = Vault::new();
    v.put("Tasks/A.md", "---\ntype: task\n---\n");
    v.put("Tasks/B.md", "---\ntype: task\n---\n");
    v.put("Archive/Other.md", "other");
    let config=v.put(".todo/taskboard.json",r#"{"projects":[{"name":"Sky","colorId":"rose"}],"extra":{"custom":true},"taskOrder":["Tasks/B.md","missing.md","Tasks/A.md",42],"pinnedTasks":["Tasks/A.md","Tasks/B.md"]}"#);
    let read = || serde_json::from_slice::<serde_json::Value>(&fs::read(&config).unwrap()).unwrap();
    v.move_to(&["Tasks"], "Archive").unwrap();
    v.rename("Archive/Tasks/B.md", "Gamma").unwrap();
    assert_eq!(
        read()["taskOrder"],
        serde_json::json!([
            "Archive/Tasks/Gamma.md",
            "missing.md",
            "Archive/Tasks/A.md",
            42
        ])
    );
    assert_eq!(
        read()["pinnedTasks"],
        serde_json::json!(["Archive/Tasks/A.md", "Archive/Tasks/Gamma.md"])
    );
    let plan = v
        .folder
        .prepare_trash(&[
            v.item("Archive/Tasks/A.md"),
            v.item("Archive/Tasks/Gamma.md"),
        ])
        .unwrap();
    let trash = tempfile::tempdir().unwrap();
    let result = v
        .folder
        .trash_with(plan, |path, _| {
            if path.ends_with("Gamma.md") {
                return Err(io::Error::other("Fixture denied"));
            }
            fs::rename(path, trash.path().join("a"))?;
            Ok(None)
        })
        .unwrap();
    assert!(result.warning.is_some());
    let after = read();
    assert_eq!(after["projects"][0]["colorId"], "rose");
    assert_eq!(after["extra"]["custom"], true);
    assert_eq!(
        after["taskOrder"],
        serde_json::json!(["Archive/Tasks/Gamma.md", "missing.md", 42])
    );
    assert_eq!(
        after["pinnedTasks"],
        serde_json::json!(["Archive/Tasks/Gamma.md"])
    );
}

#[test]
fn invalid_task_config_is_preserved_and_explorer_reports_the_completed_move() {
    let v = Vault::new();
    v.put("A.md", "---\ntype: task\n---\n");
    v.put(".todo/taskboard.json", "not valid");
    let outcome = v.rename("A.md", "B").unwrap();
    assert!(outcome.warning.unwrap().contains("task pins"));
    assert!(v.folder.path.join("B.md").is_file());
    assert_eq!(v.read(".todo/taskboard.json"), "not valid");
}
