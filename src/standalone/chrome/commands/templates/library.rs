//! Discover names from Quick Open. Only the selected template needs its text.
use super::*;
use obim_native_editor::Snapshot;
use std::collections::BTreeMap;

pub(super) const LIMIT: usize = 256 * 1024;
const TOO_LARGE: &str = "Templates can be up to 256 KiB.";
const CHANGED: &str = "The template changed or is unavailable. Reopen it or save a copy.";

#[derive(Clone, Debug)]
pub(super) struct Template {
    pub path: Arc<Path>,
    pub title: String,
    pub inode: Option<u64>,
}

fn templates(
    mut indexed: BTreeMap<Arc<Path>, Option<u64>>,
    open: Vec<Arc<Path>>,
    active: Option<&Path>,
) -> Vec<Template> {
    // A just-created or renamed template may not be in the catalog yet.
    for path in open {
        indexed.entry(path).or_default();
    }
    let mut list: Vec<_> = indexed
        .into_iter()
        .filter_map(|(path, inode)| {
            let title = knap::template_title(&path)?.to_owned();
            Some(Template { path, title, inode })
        })
        .collect();
    // BTreeMap order disambiguates equal titles by workspace path.
    list.sort_by_cached_key(|t| {
        (
            active != Some(t.path.as_ref()),
            filename_lowercase(&t.title),
        )
    });
    list
}

impl Template {
    fn source(&self, folder: &explorer::Folder, draft: Option<Snapshot>) -> Result<String, String> {
        let snapshot = match draft {
            Some(snapshot) => snapshot,
            None => {
                let (_, session) = folder
                    .read_bounded_note(&self.path, self.inode, LIMIT as u64)
                    .map_err(|error| format!("Couldn’t open {}. {error}", self.path.display()))?;
                session.snapshot()
            }
        };
        if snapshot.len_bytes() > LIMIT {
            return Err(TOO_LARGE.into());
        }
        let mut source = snapshot.text().to_string();
        if source.contains('\0') {
            return Err("Choose a plain text template.".into());
        }
        // A file encoding marker must never be pasted into a note's body.
        if source.starts_with('\u{feff}') {
            source.remove(0);
        }
        Ok(source)
    }
}

/// Validate the entire input before interpreting a pasted filename as a stem.
/// The controller checks this same workspace-relative path for open drafts.
pub(super) fn new_path(name: &str) -> Result<PathBuf, String> {
    let name = NewKind::Folder.filename(name).map_err(|e| e.to_string())?;
    let stem = knap::template_title(Path::new(&name)).unwrap_or(&name);
    NewKind::Note
        .filename(&format!("{stem}.knap.md"))
        .map(PathBuf::from)
        .map_err(|e| e.to_string())
}

/// Restore the encoding marker omitted by the preview. If an editor returned
/// LF only, keep the original file's uniform endings. Preserve mixed input.
pub(super) fn file_text(previous: &str, text: &str) -> Result<String, String> {
    if text.len() > LIMIT {
        return Err(TOO_LARGE.into());
    }
    if text.contains('\0') {
        return Err("Choose a plain text template.".into());
    }
    let mut next = if !text.contains('\r') && previous.contains('\r') {
        if !previous.contains('\n') {
            text.replace('\n', "\r")
        } else if previous.split("\r\n").all(|s| !s.contains(['\n', '\r'])) {
            text.replace('\n', "\r\n")
        } else {
            text.to_owned()
        }
    } else {
        text.to_owned()
    };
    if previous.starts_with('\u{feff}') && !next.starts_with('\u{feff}') {
        next.insert(0, '\u{feff}');
    }
    if next.len() > LIMIT {
        return Err(TOO_LARGE.into());
    }
    Ok(next)
}

fn version(
    folder: &explorer::Folder,
    path: &Path,
    expected: Option<u64>,
) -> Result<(Document, disk::Version), String> {
    let metadata = folder
        .regular(path)
        .and_then(|file| file.metadata())
        .map_err(|_| CHANGED)?;
    let stamp = disk::Stamp::of(&metadata);
    if expected.is_some_and(|inode| inode != stamp.inode()) {
        return Err(CHANGED.into());
    }
    let (doc, input) = folder
        .read_bounded_note(path, Some(stamp.inode()), LIMIT as u64)
        .map_err(|_| CHANGED)?;
    if disk::Stamp::current(&folder.path.join(path)) != Some(stamp) {
        return Err(CHANGED.into());
    }
    let text = input.snapshot().text().to_string();
    Ok((doc, disk::Version { stamp, text }))
}

/// Background save for a closed file. A copy always uses exclusive creation,
/// even if the requested name happens to match the original.
pub(super) fn save(
    folder: &explorer::Folder,
    existing: Option<&Template>,
    original: &str,
    name: &str,
    text: &str,
) -> Result<Template, String> {
    let (path, written) = if let Some(template) = existing {
        if name != template.title || knap::template_title(&template.path) != Some(name) {
            return Err("Save a copy to use another template name.".into());
        }
        let inode = template.inode.ok_or(CHANGED)?;
        let (mut file, disk) = version(folder, &template.path, Some(inode))?;
        if disk.text != original && disk.text.strip_prefix('\u{feff}') != Some(original) {
            return Err(CHANGED.into());
        }
        let next = file_text(&disk.text, text)?;
        if next == disk.text {
            return Ok(template.clone());
        }
        let snapshot = Session::new("template".into(), &next).snapshot();
        file.save_reviewed(&snapshot, &disk, |_| folder.check())
            .map_err(|e| e.to_string())?;
        (template.path.clone(), next)
    } else {
        let path = new_path(name)?;
        let next = file_text(original, text)?;
        folder.create_markdown_at(&path, &next).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                format!("“{}” already exists. Choose another name.", path.display())
            } else {
                error.to_string()
            }
        })?;
        (Arc::<Path>::from(path), next)
    };
    // Both publish paths install a new inode. Bind the next edit to the
    // verified result, never to a stale catalog entry.
    let (_, saved) = version(folder, &path, None)?;
    if saved.text != written {
        return Err(CHANGED.into());
    }
    Ok(Template {
        title: knap::template_title(&path).ok_or(CHANGED)?.to_owned(),
        path,
        inode: Some(saved.stamp.inode()),
    })
}

impl AppView {
    pub(super) fn workspace_templates(&self) -> impl Future<Output = Vec<Template>> + Send + use<> {
        let indexed = self.explorer.indexed_note_paths(knap::is_template);
        let open = self.workspace_notes().map(|(path, _)| path).collect();
        let active = self.explorer.current.clone();
        async move { templates(indexed.await, open, active.as_deref()) }
    }

    pub(super) fn template_source(
        &self,
        template: &Template,
        cx: &App,
    ) -> impl FnOnce() -> Result<String, String> + Send + use<> {
        let folder = self.explorer.folder.clone();
        let draft = self
            .open_note_id(&template.path)
            .filter(|&id| self.tab_file(id).is_text())
            .map(|id| self.tab_editor(id).read(cx).input.session.snapshot());
        let template = template.clone();
        move || {
            let folder = folder.ok_or("Open a workspace to use this template.")?;
            template.source(&folder, draft)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Arc, BTreeMap, LIMIT, Path, Session, Template, explorer, file_text, new_path, save,
        templates,
    };
    use std::{
        fs,
        os::unix::fs::{MetadataExt, symlink},
    };

    #[test]
    fn inline_creation_uses_one_exact_safe_name_and_never_clobbers_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let folder = explorer::Folder::open(dir.path()).unwrap();
        for bad in ["", "../Escape", "sub/file.knap.md", ".hidden", "A:", "NUL"] {
            assert!(new_path(bad).is_err());
        }
        assert!(new_path(&"x".repeat(250)).is_err());
        let day = save(&folder, None, "", " Day ", "{{ date }}").unwrap();
        assert_eq!(&*day.path, Path::new("Day.knap.md"));
        assert_eq!(day.title, "Day");
        assert_eq!(day.source(&folder, None).unwrap(), "{{ date }}");
        assert!(save(&folder, None, "", "Day.knap.md", "other").is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        let link = dir.path().join("Alias.knap.md");
        symlink(&day.path, &link).unwrap();
        assert!(save(&folder, None, "", "Alias", "other").is_err());
        assert!(link.is_symlink());
        assert_eq!(day.source(&folder, None).unwrap(), "{{ date }}");
    }

    #[test]
    fn inline_update_preserves_encoding_and_refreshes_the_nested_file_identity() {
        let dir = tempfile::tempdir().unwrap();
        let folder = explorer::Folder::open(dir.path()).unwrap();
        fs::create_dir(dir.path().join("Work")).unwrap();
        let relative = Path::new("Work/Day.KNAP.MD");
        let path = dir.path().join(relative);
        fs::write(&path, "\u{feff}{{ date }}\r\n").unwrap();
        let day = Template {
            path: relative.into(),
            title: "Day".into(),
            inode: Some(fs::metadata(&path).unwrap().ino()),
        };
        let original = day.source(&folder, None).unwrap();
        let saved = save(&folder, Some(&day), &original, "Day", "# {{ title }}\n").unwrap();
        assert_eq!(saved.path, day.path);
        assert_eq!(saved.inode, Some(fs::metadata(&path).unwrap().ino()));
        assert_eq!(saved.source(&folder, None).unwrap(), "# {{ title }}\r\n");
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "\u{feff}# {{ title }}\r\n"
        );
        let mixed = "\u{feff}A\r\nB\n";
        assert_eq!(file_text(mixed, mixed).unwrap(), mixed);
        assert!(file_text("", "binary\0").is_err());
        assert!(file_text("\u{feff}", &"a".repeat(LIMIT)).is_err());
    }

    #[test]
    fn inline_update_rejects_external_edits_and_replacements_even_with_matching_text() {
        let dir = tempfile::tempdir().unwrap();
        let folder = explorer::Folder::open(dir.path()).unwrap();
        let day = save(&folder, None, "", "Day", "old").unwrap();
        let path = dir.path().join(&day.path);
        let update = || save(&folder, Some(&day), "old", "Day", "new");
        fs::write(&path, "other").unwrap();
        assert!(update().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "other");
        let moved = dir.path().join("Moved.md");
        fs::rename(&path, &moved).unwrap();
        fs::write(&path, "old").unwrap();
        assert!(update().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        fs::remove_file(&path).unwrap();
        fs::write(&moved, "old").unwrap();
        symlink(&moved, &path).unwrap();
        assert!(update().is_err());
        assert!(path.is_symlink());
        assert_eq!(fs::read_to_string(moved).unwrap(), "old");
    }

    #[test]
    fn includes_new_templates_and_prioritizes_active_without_conflating_names() {
        let path = |name: &str| Arc::<Path>::from(Path::new(name));
        let indexed = BTreeMap::from([
            (path("Reading/Excerpt.knap.md"), Some(1)),
            (path("Work/Excerpt.KNAP.MD"), Some(2)),
            (path("会议.knap.md"), Some(3)),
        ]);
        let list = templates(
            indexed,
            vec![
                path("Reading/Excerpt.knap.md"),
                path("New.knap.md"),
                path("a.md"),
                path("Not.knap.md.bak"),
                path(".private.knap.md"),
                path("🦊.md"),
            ],
            Some(Path::new("New.knap.md")),
        );
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].title, "New");
        assert_eq!(list[1].title, "Excerpt");
        assert_eq!(list[1].inode, Some(1));
        assert_eq!(list[2].inode, Some(2));
        assert_eq!(list[3].title, "会议");
    }

    #[test]
    fn selected_source_prefers_the_live_revision_and_rejects_replaced_or_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = explorer::Folder::open(dir.path()).unwrap();
        let path = dir.path().join("Day.knap.md");
        fs::write(&path, "\u{feff}{{ date }}").unwrap();
        let mut template = Template {
            path: Path::new("Day.knap.md").into(),
            title: "Day".into(),
            inode: Some(fs::metadata(&path).unwrap().ino()),
        };
        let draft = Session::new("draft".into(), "{{ title }}").snapshot();
        assert_eq!(
            template.source(&folder, Some(draft)).unwrap(),
            "{{ title }}"
        );
        assert_eq!(template.source(&folder, None).unwrap(), "{{ date }}");
        fs::rename(&path, dir.path().join("Moved.md")).unwrap();
        fs::write(&path, "other").unwrap();
        assert!(template.source(&folder, None).is_err());
        template.inode = None;
        fs::write(&path, vec![b'x'; LIMIT + 1]).unwrap();
        assert!(template.source(&folder, None).is_err());
        fs::remove_file(&path).unwrap();
        symlink(dir.path().join("Moved.md"), &path).unwrap();
        assert!(template.source(&folder, None).is_err());
    }
}
