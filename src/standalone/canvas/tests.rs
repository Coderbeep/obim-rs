use super::{assets, explorer};
use std::path::Path;

#[test]
fn workspace_links_reject_traversal_symlinks_and_hidden_entries() {
    use std::{fs, os::unix::fs::symlink};
    for path in [
        "/tmp/O.md",
        "../Outside.md",
        "A/../../Outside.md",
        "A/../B.md",
        ".obim/state.json",
        ".env",
        "foo\\bar",
        "",
    ] {
        assert!(!assets::allowed(Path::new(path)), "{path}");
    }
    assert!(assets::allowed(Path::new("Notes/A note.md")));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let workspace = root.join("vault");
    fs::create_dir(&workspace).unwrap();
    fs::write(root.join("Secret.md"), "outside").unwrap();
    symlink(root.join("Secret.md"), workspace.join("Linked.md")).unwrap();
    symlink(&root, workspace.join("Escaping")).unwrap();
    let folder = explorer::Folder::open(&workspace).unwrap();
    for path in ["Linked.md", "Escaping/Secret.md"] {
        assert!(folder.regular(Path::new(path)).is_err());
    }
    let path = folder.canvas_file(root.join("Secret.md")).unwrap();
    assert_eq!(path, Path::new("Secret.md"));
    assert_eq!(
        folder.canvas_file(workspace.join("Secret.md")).unwrap(),
        path
    );
    let second = folder.canvas_file(root.join("Secret.md")).unwrap();
    assert_ne!(second, path);
    assert_eq!(
        fs::read_to_string(root.join("Secret.md")).unwrap(),
        "outside"
    );
}
