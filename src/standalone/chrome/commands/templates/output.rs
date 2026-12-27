//! Commit a reviewed render to the selection, or publish a complete file and
//! open it in a separate tab. Neither path touches the system clipboard.
use super::*;

/// A preview records the complete selection and the destination it showed.
/// Only the worker touches the filesystem, both here and during publication.
pub(super) struct Companion {
    pub excerpt: pdf::Excerpt,
    pub parent: PathBuf,
    identity: Option<(u64, u64)>,
}

impl Companion {
    pub(super) fn prepare(
        folder: Option<&explorer::Folder>,
        excerpt: pdf::Excerpt,
    ) -> Result<Arc<Self>, String> {
        let folder = folder.ok_or("Reopen the workspace and select the PDF passage again.")?;
        let (parent, identity) = folder
            .pdf_note_directory(&excerpt.source)
            .map_err(|_| "Check the PDF and its notes folder in Files, then reopen Templates.")?;
        Ok(Arc::new(Self {
            excerpt,
            parent,
            identity,
        }))
    }
}

pub(super) fn validate_title(title: &str) -> Result<(), String> {
    NewKind::Note
        .filename(title)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

impl AppView {
    pub(in crate::standalone) fn can_insert_template(&self, cx: &App) -> bool {
        let editor = self.editor.read(cx);
        self.can_change_tab(cx)
            && !self.tasks.shown
            && self.file.is_text()
            && self
                .file
                .path
                .as_deref()
                .is_none_or(|path| explorer::Kind::file(path) == explorer::Kind::Note)
            && !self.external.reviewing()
            && !self.explorer.switching()
            && self.explorer.opening.is_none()
            && editor.can_insert_markdown()
            && editor.input.range().len() <= super::context::MAX_SELECTION_BYTES
    }

    pub(in crate::standalone) fn can_create_template_note(&self, cx: &App) -> bool {
        self.can_change_tab(cx)
            && !self.external.reviewing()
            && !self.explorer.switching()
            && self.explorer.opening.is_none()
            && self.explorer.folder.is_some()
            && !self.editor.read(cx).importing_files()
    }

    pub(super) fn insert_template(&mut self, text: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.can_insert_template(cx) && !text.trim().is_empty() {
            self.return_to_editor(w, cx);
            self.editor
                .update(cx, |editor, cx| editor.insert_markdown(text, cx));
        }
    }

    pub(super) fn new_template_note(
        &mut self,
        title: &str,
        text: String,
        companion: Option<Arc<Companion>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_create_template_note(cx) {
            return;
        }
        let folder = self.explorer.folder.clone().unwrap();
        let parent = companion.as_ref().map_or_else(
            || self.explorer.destination(w),
            |target| target.parent.clone(),
        );
        let name = title.to_owned();
        let reserved = self.reserved_note_names(&folder.path.join(&parent));

        self.explorer.cancel_open();
        let generation = self.explorer.note_id;
        let editor = self.editor.entity_id();
        let revision = self.editor.read(cx).input.session.snapshot().revision;
        self.busy = true;
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let limit = text.len() as u64;
            let (path, inode) = match companion {
                Some(target) => folder.create_pdf_markdown(
                    &target.excerpt.source,
                    target.identity,
                    &name,
                    text,
                    &reserved,
                ),
                None => folder.create_markdown(&parent, &name, text, &reserved),
            }?;
            let note = folder.read_bounded_note(&path, Some(inode), limit);
            Ok::<_, std::io::Error>(note)
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                cx.notify();
                match result {
                    Ok(Ok(note))
                        if app.explorer.note_id == generation
                            && app.editor.entity_id() == editor
                            && app.editor.read(cx).input.session.snapshot().revision
                                == revision
                            && app.can_create_template_note(cx)
                            && !app.chrome.sheet_open() =>
                    {
                        app.add_tab(note, true, w, cx);
                        return;
                    }
                    Ok(Ok(_)) => (),
                    Ok(Err(error)) => Self::error(
                        "Created the note but couldn’t open it",
                        &error.to_string(),
                        w,
                        cx,
                    ),
                    Err(error) => {
                        Self::error("Couldn’t create the note", &error.to_string(), w, cx)
                    }
                }
                app.rescan(false, w, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "markdown-check")]
    use super::{AppView, Arc, Document, Session, TestAppContext, TestDispatcher, menus, size};
    use super::{Path, explorer, pdf, validate_title};
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn template_creation_reserves_open_drafts_and_never_replaces_files_or_links() {
        let temp = tempfile::tempdir().unwrap();
        let folder = explorer::Folder::open(temp.path()).unwrap();
        let root = Path::new("");
        let source = "# {{ title }}\n";
        let reserved = ["reading.md".into()].into_iter().collect();
        for bad in ["../bad", ".hidden", "", "NUL", "a/b", "a:b"] {
            assert!(validate_title(bad).is_err());
            assert!(
                folder
                    .create_markdown(root, bad, source.into(), &reserved)
                    .is_err()
            );
        }
        let existing = temp.path().join("Reading 1.md");
        fs::write(&existing, "keep").unwrap();
        symlink(&existing, temp.path().join("Reading 2.md")).unwrap();
        let (created, inode) = folder
            .create_markdown(root, "Reading", source.into(), &reserved)
            .unwrap();
        assert_eq!(created, Path::new("Reading 3.md"));
        assert!(
            folder
                .read_bounded_note(&created, Some(inode), 1024)
                .is_ok()
        );
        assert_eq!(fs::read_to_string(existing).unwrap(), "keep");
        assert_eq!(
            fs::read_to_string(folder.path.join(created)).unwrap(),
            source
        );
        let create = || {
            folder
                .create_markdown(root, "Untitled.knap.md", source.into(), &reserved)
                .unwrap()
        };
        assert_eq!(create().0, Path::new("Untitled.knap.md"));
        assert_eq!(create().0, Path::new("Untitled 2.knap.md"));
    }

    fn pdf_source(folder: &explorer::Folder, name: &str) -> pdf::Source {
        let file = folder.regular(Path::new(name)).unwrap();
        pdf::Source::probe(folder.path.join(name), file).unwrap()
    }

    #[test]
    fn reading_note_preview_is_read_only_and_companions_reserve_live_drafts() {
        let temp = tempfile::tempdir().unwrap();
        let folder = explorer::Folder::open(temp.path()).unwrap();
        let bytes = pdf::fixture::document("Signal", 2, false);
        for dir in ["A", "B"] {
            fs::create_dir(folder.path.join(dir)).unwrap();
            fs::write(folder.path.join(dir).join("Paper.pdf"), &bytes).unwrap();
        }
        let source = pdf_source(&folder, "A/Paper.pdf");
        let (parent, initial) = folder.pdf_note_directory(&source).unwrap();
        assert_eq!(parent, Path::new("A/Paper.pdf.notes"));
        assert!(initial.is_none() && !folder.path.join(&parent).exists());
        let reserved = ["reading notes.md".into()].into_iter().collect();
        let create = |id, body: &str| {
            folder.create_pdf_markdown(&source, id, "Reading notes", body.into(), &reserved)
        };
        let draft = "---\nauthor: edited\n---\n\n> Signal\n";
        let (first, inode) = create(initial, draft).unwrap();
        assert_eq!(first, parent.join("Reading notes 1.md"));
        assert!(folder.read_bounded_note(&first, Some(inode), 1024).is_ok());
        let (_, current) = folder.pdf_note_directory(&source).unwrap();
        assert!(current.is_some());
        assert!(create(initial, "Stale retry").is_err());
        let second = create(current, "> A different passage").unwrap().0;
        assert_eq!(second, parent.join("Reading notes 2.md"));
        assert_eq!(fs::read_to_string(folder.path.join(first)).unwrap(), draft);
        assert!(!folder.path.join("B/Paper.pdf.notes").exists());
        assert_eq!(fs::read(&source.path).unwrap(), bytes);
    }

    #[test]
    fn reading_note_refuses_replaced_companions_symlinks_and_in_place_revisions() {
        let temp = tempfile::tempdir().unwrap();
        let folder = explorer::Folder::open(temp.path()).unwrap();
        let path = folder.path.join("Study.pdf");
        let notes = folder.path.join("Study.pdf.notes");
        let old = folder.path.join("old");
        fs::write(&path, pdf::fixture::document("First", 1, false)).unwrap();
        fs::create_dir(&notes).unwrap();
        let source = pdf_source(&folder, "Study.pdf");
        let (_, previous) = folder.pdf_note_directory(&source).unwrap();
        let create = || {
            folder.create_pdf_markdown(
                &source,
                previous,
                "Claim",
                "My claim".into(),
                &Default::default(),
            )
        };
        fs::rename(&notes, &old).unwrap();
        fs::create_dir(&notes).unwrap();
        assert!(create().is_err());
        assert_eq!(fs::read_dir(&notes).unwrap().count(), 0);
        fs::remove_dir(&notes).unwrap();
        symlink(&old, &notes).unwrap();
        assert!(folder.pdf_note_directory(&source).is_err());
        assert!(create().is_err());
        fs::remove_file(&notes).unwrap();
        fs::rename(&old, &notes).unwrap();

        // The source is edited in place, keeping the very same inode.
        fs::write(&path, pdf::fixture::document("Revised", 2, false)).unwrap();
        assert!(source.stamp.same_file(&fs::metadata(&path).unwrap()));
        assert!(create().is_err());
        assert_eq!(fs::read_dir(&notes).unwrap().count(), 0);
    }

    #[cfg(feature = "markdown-check")]
    #[test]
    fn insert_template_is_one_undo_step_and_a_new_note_preserves_the_draft() {
        use obim_native_editor::Selection;
        let temp = tempfile::tempdir().unwrap();
        let mut cx = TestAppContext::build_with_text_system(
            TestDispatcher::new(73),
            None,
            Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        cx.update(menus::install);
        let original = "A ☀\r\n";
        let selected = Selection::range("A ☀".len(), 2);
        let window = cx.open_window(size(gpui::px(860.), gpui::px(620.)), |w, cx| {
            let mut session = Session::new("Insert".into(), original);
            session
                .select(session.snapshot().revision, selected)
                .unwrap();
            AppView::new((Document::blank().0, session), w, cx)
        });
        let previous = window
            .update(&mut cx, |app, w, cx| {
                assert!(!app.can_create_template_note(cx));
                app.explorer.folder = Some(Arc::new(explorer::Folder::open(temp.path()).unwrap()));
                assert!(app.can_insert_template(cx));
                app.insert_template("🌌\nB".into(), w, cx);
                app.editor.update(cx, |editor, cx| {
                    assert_eq!(editor.input.text(), "A 🌌\r\nB\r\n");
                    editor.menu_key("cmd-z", w, cx);
                    assert_eq!(editor.input.text(), original);
                    assert_eq!(editor.input.session.selection(), selected);
                    editor.input.session.set_read_only(true).unwrap();
                    cx.notify();
                });
                assert!(!app.can_insert_template(cx));
                app.insert_template("changed".into(), w, cx);
                assert_eq!(app.editor.read(cx).input.text(), original);
                app.new_template_note("Field report", "# Field report".into(), None, w, cx);
                app.editor.clone()
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(&mut cx, |app, _, cx| {
                assert_eq!(app.editor.read(cx).input.text(), "# Field report");
                assert_eq!(previous.read(cx).input.text(), original);
                assert_eq!(
                    app.file.path.as_deref(),
                    Some(
                        temp.path()
                            .join("Field report.md")
                            .canonicalize()
                            .unwrap()
                            .as_path()
                    )
                );
            })
            .unwrap();
        cx.quit();
    }
}
