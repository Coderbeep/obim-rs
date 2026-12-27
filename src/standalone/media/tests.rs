use super::{Document, PREVIEW_BYTES, Path, Preview, TEXT_LIMIT, fs, preview_kind, restore_cost};
use std::os::unix::fs::symlink;

#[test]
fn copies_keep_exact_original_bytes_and_reject_replacements_and_existing_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("Chart.svg");
    let bytes = include_bytes!("../../../tests/data/preview.svg");
    fs::write(&path, bytes).unwrap();
    let source = Document::load(&path, false).unwrap().0.preview.unwrap();
    let copy = root.join("Copy.svg");
    assert_eq!(source.save_copy(&copy).unwrap(), copy);
    assert_eq!(fs::read(&copy).unwrap(), bytes);
    assert!(source.save_copy(&copy).is_err());
    assert!(source.save_copy(&root.join("Misleading.png")).is_err());
    let other = root.join("Other.svg");
    fs::rename(&path, &other).unwrap();
    symlink(&other, &path).unwrap();
    assert!(source.load().is_err());
    assert!(source.save_copy(&root.join("No.svg")).is_err());
    fs::remove_file(&path).unwrap();
    fs::write(&path, b"Replacement").unwrap();
    assert!(source.save_copy(&root.join("No.svg")).is_err());
    assert!(!root.join("No.svg").exists());
    assert_eq!(fs::read(copy).unwrap(), bytes);
}

#[test]
fn truncated_large_text_never_exposes_a_partial_codepoint_or_a_writable_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("Large.txt");
    let mut bytes = vec![b'x'; PREVIEW_BYTES as usize - 1];
    bytes.extend_from_slice("🪐".as_bytes());
    fs::write(&path, &bytes).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(TEXT_LIMIT + 1)
        .unwrap();
    let (mut file, session) = Document::load(&path, false).unwrap();
    let snapshot = session.snapshot();
    assert_eq!(snapshot.text().len_bytes() as u64, PREVIEW_BYTES - 1);
    assert!(session.is_read_only() && file.path.is_none() && !file.is_text());
    assert!(file.save_with(&snapshot, None, |_| unreachable!()).is_err());
    assert!(
        file.save_with(&snapshot, Some(root.join("out.md")), |_| unreachable!())
            .is_err()
    );
    assert_eq!(fs::metadata(path).unwrap().len(), TEXT_LIMIT + 1);
    assert!(!root.join("out.md").exists());
}

#[test]
fn supported_text_extensions_and_large_file_limits_are_case_insensitive() {
    for name in [
        "file.md",
        "file.MARKDOWN",
        "file.mkd",
        "metadata.geojson",
        "manifest.webmanifest",
        "event.ics",
        "doc.xhtml",
        "text.vtt",
        "script.TS",
        "Graph.gql",
        "a.JSON",
        "f.xml",
        "Readme.txt",
    ] {
        let path = Path::new(name);
        assert_eq!(preview_kind(path, TEXT_LIMIT), None);
        assert_eq!(preview_kind(path, TEXT_LIMIT + 1), Some(Preview::LargeText));
        assert_eq!(restore_cost(path, TEXT_LIMIT + 1), PREVIEW_BYTES);
    }
    assert_eq!(
        preview_kind(Path::new("Photo.PNG"), 1),
        Some(Preview::Image)
    );
    assert_eq!(
        preview_kind(Path::new("Media.mov"), 1),
        Some(Preview::Other)
    );
    for name in ["scan.tiff", "sprite.psd", "clip.avi", "phone.HEIC"] {
        assert_eq!(preview_kind(Path::new(name), 30), Some(Preview::Other));
        assert!(super::check_text_destination(Path::new(name)).is_err());
    }
    assert_eq!(restore_cost(Path::new("A.jpg"), 30_000_000), 0);
}

#[test]
fn editable_notes_cannot_overwrite_non_text_resources_even_through_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (mut file, session) = Document::sample();
    for file_name in ["Figure.png", "Shared.PDF", "Video.mov", "Archive.zip"] {
        let path = root.join(file_name);
        assert!(Document::load(&path, true).is_err());
        fs::write(&path, b"binary").unwrap();
        let link = root.join(format!("{file_name}.md"));
        symlink(&path, &link).unwrap();
        for target in [&path, &link] {
            assert!(
                file.save_with(
                    &session.snapshot(),
                    Some(target.clone()),
                    |_| unreachable!()
                )
                .is_err()
            );
        }
        assert_eq!(fs::read(path).unwrap(), b"binary");
    }
}

#[test]
fn image_reads_can_refresh_an_atomic_replacement_but_never_a_new_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let parent = root.join("Images");
    fs::create_dir(&parent).unwrap();
    let path = parent.join("Figure.svg");
    fs::write(&path, b"bad image").unwrap();
    let source = Document::load(&path, false).unwrap().0.preview.unwrap();
    assert!(source.load().is_err());
    let bytes = include_bytes!("../../../tests/data/preview.svg");
    let new = root.join("new.svg");
    fs::write(&new, bytes).unwrap();
    fs::rename(&new, &path).unwrap();
    let (latest, _) = source.load().unwrap();
    assert_ne!(*source, latest);
    fs::rename(&parent, root.join("Old")).unwrap();
    fs::create_dir(&parent).unwrap();
    fs::write(&path, bytes).unwrap();
    assert!(latest.load().is_err());
    assert!(latest.save_copy(&root.join("copy.svg")).is_err());
}
