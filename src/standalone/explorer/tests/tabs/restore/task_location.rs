use super::*;
use std::os::unix::fs::symlink;

impl Host {
    fn choose_task_location(&mut self, folder: Option<&Path>) {
        self.update(|app, w, cx| app.choose_creation_directory(CreationFolder::Task, w, cx));
        self.cx.simulate_path_prompt_response(|o| {
            assert!(o.directories && !o.files && !o.multiple);
            folder.map(|p| vec![p.to_owned()])
        });
        self.draw();
    }
}

#[test]
fn task_location_is_per_workspace_imports_nested_path_once_and_honors_explicit_root() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("Notes");
    let store = Store::at(&base.join("prefs"));
    put(&root, "A.md", "Start");
    put(
        &base,
        "prefs/config.json",
        r#"{"taskCreationDirectory":"Paper.pdf.notes\\Tasks/","dailyNoteCreationDirectory":"Journal"}"#,
    );
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| {
        assert_eq!(
            app.explorer.task_directory,
            Path::new("Paper.pdf.notes/Tasks")
        );
        assert_eq!(app.explorer.daily_directory, Path::new("Journal"));
    });
    h.keys("ctrl-cmd-t");
    assert!(!root.join("Paper.pdf.notes").exists());
    h.keys("f i r s t enter");
    assert!(root.join("Paper.pdf.notes/Tasks/first.md").is_file());
    h.choose_task_location(Some(&root));
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| assert_eq!(app.explorer.task_directory, Path::new("")));
    h.keys("ctrl-cmd-t");
    h.keys("b e t a enter");
    assert!(root.join("beta.md").is_file());
    assert!(!root.join("Tasks").exists());
    let other = base.join("Other");
    put(&other, "A.md", "Start");
    let mut other = Host::restart(&other, &store);
    other.update(|app, _, _| {
        assert_eq!(
            app.explorer.task_directory,
            Path::new("Paper.pdf.notes/Tasks")
        )
    });
}

#[test]
fn task_creation_cannot_escape_through_the_picker_or_a_replaced_or_invalid_location() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("Notes");
    let store = Store::at(&base.join("prefs"));
    let parent = root.join("Project");
    put(&parent, "A.md", "Start");
    let mut h = Host::restart(&root, &store);
    h.choose_task_location(Some(&parent));
    h.choose_task_location(None);
    h.choose_task_location(Some(&base));
    h.answer("OK");
    h.update(|app, _, _| assert_eq!(app.explorer.task_directory, Path::new("Project")));
    fs::rename(&parent, root.join("Old")).unwrap();
    symlink(&base, &parent).unwrap();
    h.keys("ctrl-cmd-t");
    h.keys("f a i l enter");
    h.update(|app, _, _| {
        assert!(app.tasks.editing());
        let folder = app.explorer.folder.as_ref().unwrap();
        for unsafe_path in [
            "../elsewhere",
            "Published/../elsewhere",
            ".obim",
            "A/.todo",
            "/tmp",
        ] {
            assert!(
                folder
                    .new_task_in(Path::new(unsafe_path), "fail", "", None)
                    .is_err()
            );
        }
    });
    assert!(!base.join("fail.md").exists());
    assert!(!root.join("Published").exists());
    assert!(!root.join("Tasks").exists());
}

#[test]
fn task_open_and_done_visibility_use_reference_defaults_then_remember_native_settings() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("Notes");
    let store = Store::at(&base.join("prefs"));
    put(&root, "A.md", "Start");
    put(
        &base,
        "prefs/config.json",
        r#"{"taskBoardOpenMode":"hover","taskBoardHideCompletedAfterDays":30}"#,
    );
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| {
        assert!(app.tasks.open_in_window());
        assert_eq!(app.tasks.hide_days(), 30);
    });
    h.keys("cmd-, cmd-f o p e n space t a s k s enter escape");
    h.keys("cmd-, cmd-f h i d e space c o m p l e t e d enter escape");
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.update(|app, _, _| {
        assert!(!app.tasks.open_in_window());
        assert_eq!(app.tasks.hide_days(), 0);
    });
}
