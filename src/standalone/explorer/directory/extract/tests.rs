use super::*;
use obim_native_editor::surface::FolderMatch;
use std::{fs, os::unix::fs::symlink, sync::Arc};

const ORIGIN: &str = "Daily/Snow #1.md";

fn request(folder: &Folder, text: &str, phrase: &str, title: &str) -> Extraction {
    let source = PathBuf::from(ORIGIN);
    let at = text.find(phrase).unwrap();
    let (doc, _) = folder.read_note(&source).unwrap();
    Extraction {
        source,
        parent: doc.parent_id.unwrap(),
        selection: at..at + phrase.len(),
        snapshot: Session::new("working".into(), text).snapshot(),
        saved: doc.saved,
        staged: Default::default(),
        title: title.into(),
        reserved: HashSet::new(),
    }
}

fn origin(text: &str) -> (tempfile::TempDir, Arc<Folder>) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().canonicalize().unwrap();
    fs::create_dir(path.join("Daily")).unwrap();
    fs::write(path.join(ORIGIN), text).unwrap();
    let folder = Arc::new(Folder::open(&path).unwrap());
    (tmp, folder)
}

#[test]
fn knowledge_extract_publishes_exact_selected_bytes_and_resolves_both_actual_names() {
    let (_tmp, folder) = origin("on disk");
    let title = "星光 #2 (A) [red] & 15%";
    let passage = "  Moonrise at **8**.\r\n\r\nSee [log](./Log.md).\r\n";
    let text = format!("---\r\nproject: Atlas # keep\r\n---\r\n\r\n{passage}\r\nAfter.");
    let mut input = request(&folder, &text, passage, title);
    input
        .reserved
        .insert(format!("{title} 1.md").to_lowercase());
    let first = folder.path.join(format!("Daily/{title}.md"));
    fs::write(&first, "keep").unwrap();
    let result = input.publish(&folder).unwrap();
    let actual = format!("Daily/{title} 2.md");
    assert_eq!(result.path, Path::new(&actual));
    assert_eq!(fs::read_to_string(first).unwrap(), "keep");
    assert_eq!(
        fs::read_to_string(folder.path.join(ORIGIN)).unwrap(),
        "on disk"
    );
    let published = fs::read_to_string(folder.path.join(&actual)).unwrap();
    assert!(published.ends_with(passage));
    assert!(published.starts_with("From [Snow #1](./Snow%20%231.md)\r\n\r\n"));
    let edit = result.edit.unwrap();
    let mut after = text.clone();
    after.replace_range(edit.range.start.0..edit.range.end.0, &edit.insert);
    assert!(after.starts_with("---\r\nproject: Atlas # keep\r\n---\r\n\r\n  ["));
    assert!(after.ends_with("\r\n\r\nAfter."));
    fs::write(folder.path.join(format!("{title} 2.md")), "root").unwrap();
    fs::write(folder.path.join("Snow #1.md"), "root").unwrap();
    let lookup = folder.resource_index(|| false).unwrap();
    for (source, content, expected) in [
        (ORIGIN, after, actual.as_str()),
        (&actual, published, ORIGIN),
    ] {
        let mut matched = false;
        links::rendered_links(&content, |link| {
            assert_eq!(
                lookup.lookup(Path::new(source), link.destination, false, false),
                FolderMatch::Found(expected)
            );
            matched = true;
            false
        });
        assert!(matched);
    }
}

#[test]
fn knowledge_extract_rejects_non_rendered_targets_before_creating_a_file() {
    for (content, selection) in [
        ("---\ntag: sample\n---\n\nBody", "sample"),
        ("---\ntag: sample\n", "sample"),
        ("~~~md\nsample\n~~~", "sample"),
        ("\u{60}sample\u{60}", "sample"),
        ("<!-- sample -->", "sample"),
        ("[sample](Else.md)", "sample"),
        ("[[Else|sample]]", "sample"),
        ("![sample](Photo.jpg)", "sample"),
        ("[Read][REF]\n\n[ref]: ./Experiment.md", "[Read][REF]"),
        (
            "[Read][ref]\n\n[ref]: ./Experiment.md",
            "[ref]: ./Experiment.md",
        ),
        ("![Sky][ref]\n\n[ref]: ./Sky.png", "![Sky][ref]"),
        ("[ref]\n\n[ref]: ./Sky.md", "[ref]"),
        ("# Agenda\n\n[Details](#agenda)", "[Details](#agenda)"),
        ("# Agenda\n\n[[#Agenda]]", "# Agenda"),
        ("# Night walk\n\n[Details](#night-walk)", "walk"),
        (
            "# Night walk\n\n[Details](#night-walk)",
            "Night walk\n\n[Details](#night-walk)",
        ),
        ("# Night\n\n# Night\n\n[Later](#night-1)", "# Night"),
        (
            "# Night\n\n# Night\n\n[Later](#night-1)",
            "# Night\n\n[Later](#night-1)",
        ),
        ("  \n", "  "),
    ] {
        let (_tmp, folder) = origin(content);
        assert!(
            request(&folder, content, selection, "Idea")
                .publish(&folder)
                .is_err(),
            "{content}"
        );
        assert_eq!(fs::read_dir(folder.path.join("Daily")).unwrap().count(), 1);
    }
}

#[test]
fn knowledge_extract_refuses_replaced_parent_conflicting_disk_and_shadowed_paths() {
    let (_tmp, folder) = origin("original");
    let root = &folder.path;
    let input = || request(&folder, "idea", "idea", "Idea");
    let stale = input();
    fs::write(root.join(ORIGIN), "edited elsewhere").unwrap();
    assert!(stale.publish(&folder).is_err());
    let stale = input();
    fs::rename(root.join("Daily"), root.join("old")).unwrap();
    fs::create_dir(root.join("Daily")).unwrap();
    fs::write(root.join(ORIGIN), "edited elsewhere").unwrap();
    assert!(stale.publish(&folder).is_err());
    fs::write(root.join("Daily/Snow%20%231.md"), "literal").unwrap();
    assert!(input().publish(&folder).is_err());
    let stale = input();
    fs::rename(root.join("Daily"), root.join("other")).unwrap();
    symlink("old", root.join("Daily")).unwrap();
    assert!(stale.publish(&folder).is_err());
    for name in ["other", "old"] {
        assert!(!root.join(name).join("Idea.md").exists());
    }
}

#[test]
fn knowledge_extract_keeps_local_pairs_and_avoids_breaking_an_existing_wiki_name() {
    let source = "# Agenda\n\n[Details](#agenda) with [Read][ref]\n\n[ref]: ./Experiment.md";
    let (_tmp, folder) = origin(source);
    fs::create_dir(folder.path.join("Projects")).unwrap();
    fs::write(folder.path.join("Projects/Idea.markdown"), "important").unwrap();
    let result = request(&folder, source, source, "Idea")
        .publish(&folder)
        .unwrap();
    assert_eq!(result.path, Path::new("Daily/Idea 1.md"));
    assert!(result.edit.unwrap().insert.contains("./Idea%201.md"));
    assert!(
        fs::read_to_string(folder.path.join(result.path))
            .unwrap()
            .ends_with(source)
    );
    let lookup = folder.resource_index(|| false).unwrap();
    assert_eq!(
        lookup.lookup(Path::new(ORIGIN), "Idea", true, false),
        FolderMatch::Found("Projects/Idea.markdown")
    );
}

#[test]
fn knowledge_extract_requires_real_selected_attachments_and_ignores_unrelated_ones() {
    use sha2::{Digest, Sha256};
    let (_tmp, folder) = origin("original");
    let bytes: Arc<[u8]> = Arc::from(b"synthetic attachment".as_slice());
    let suffix = format!("{:x}", Sha256::digest(&bytes));
    let name = format!("attachments/sky-{}.png", &suffix[..24]);
    let staged = StagedAttachments::recover(vec![(name.clone(), bytes.clone())]).unwrap();
    let syntax = format!("![sky]({name})");
    let text = format!("First thought\n\n{syntax}");
    let action = |selection: &str| {
        let mut input = request(&folder, &text, selection, "Sky");
        input.staged = staged.clone();
        input.publish(&folder)
    };
    assert!(action(&syntax).is_err());
    let path = folder.path.join("Daily").join(name);
    assert!(!path.exists());
    fs::create_dir(path.parent().unwrap()).unwrap();
    fs::write(&path, "other file").unwrap();
    assert!(action(&syntax).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "other file");
    assert!(!folder.path.join("Daily/Sky.md").exists());
    assert!(action("First thought").unwrap().edit.is_some());
    fs::write(&path, &bytes).unwrap();
    let note = action(&syntax).unwrap();
    assert!(note.edit.is_some());
    assert!(
        fs::read_to_string(folder.path.join(note.path))
            .unwrap()
            .ends_with(&syntax)
    );
}

#[test]
fn knowledge_extract_keeps_local_anchors_at_adjusted_positions() {
    let source = "# First\n\n[First](#first)\n\n# Night walk\n\n[Details](#night-walk)\n\n# Later\n\n[Later](#later)";
    let (_tmp, folder) = origin(source);
    let note = request(
        &folder,
        source,
        "\n\n# Night walk\n\n[Details](#night-walk)\n\n",
        "Sky",
    )
    .publish(&folder)
    .unwrap();
    assert!(note.edit.is_some());
}
