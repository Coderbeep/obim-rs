use super::*;

impl Host {
    fn backup(&mut self, to: Option<&Path>) {
        self.update(|app, w, cx| app.backup_workspace(w, cx));
        self.cx.simulate_path_prompt_response(|options| {
            assert!(options.directories && !options.multiple && !options.files);
            to.map(|path| vec![path.to_owned()])
        });
        self.draw();
        self.update(|app, _, _| assert!(!app.busy && !app.explorer.is_mutating()));
    }
}

#[test]
fn backup_saves_split_and_parked_drafts_once_without_enabling_autosave() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("Notes");
    let store = Store::at(&base.join("config"));
    store.save_autosave(false).unwrap();
    let first = put(&root, "First.md", "Start");
    let second = put(&root, "Data.csv", "data");
    let mut h = Host::restart(&root, &store);
    h.open("First.md");
    h.keys("cmd-end a");
    h.mirror();
    h.open("Data.csv");
    h.keys("cmd-end b");
    h.backup(None);
    assert!(!h.cx.has_pending_prompt());
    h.backup(Some(&root));
    h.answer("OK");
    assert_eq!(fs::read_to_string(&first).unwrap(), "Start");
    assert_eq!(fs::read_to_string(&second).unwrap(), "data");
    h.backup(Some(&base));
    h.answer("Done");
    let backup = fs::read_dir(&base)
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().starts_with("Obim Backup "))
        .unwrap()
        .path();
    for (name, value) in [("First.md", "Starta"), ("Data.csv", "datab")] {
        assert_eq!(fs::read_to_string(backup.join(name)).unwrap(), value);
        assert_eq!(fs::read_to_string(root.join(name)).unwrap(), value);
    }
    h.update(|app, _, cx| assert!(!app.any_dirty(cx) && !app.autosave.enabled));
}

#[test]
fn changed_source_blocks_backup_preserves_draft_and_releases_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("Notes");
    let store = Store::at(&base.join("config"));
    let first = put(&root, "First.md", "Start");
    let mut h = Host::restart(&root, &store);
    h.open("First.md");
    h.keys("cmd-end x");
    fs::write(&first, "from outside").unwrap();
    h.backup(Some(&base));
    h.answer("OK");
    assert_eq!(fs::read_to_string(&first).unwrap(), "from outside");
    assert_eq!(h.text(), "Startx");
    assert!(h.update(|app, _, cx| app.any_dirty(cx)));
    assert!(
        fs::read_dir(&base)
            .unwrap()
            .flatten()
            .all(|f| !f.file_name().to_string_lossy().starts_with("Obim Backup "))
    );
}
