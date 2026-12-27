//! Device-local state. The Electron session file also contains tabs and dirty
//! draft recovery, so it remains owned entirely by Electron.
use super::{CreationFolder, Explorer, Folder, Kind, Sections, locations::normalize_directory};
use crate::standalone::{inspector::Settings as InspectorSettings, tasks::board::Preferences};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs, io,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) const RECENT_LIMIT: usize = 100;

/// A missing store keeps virtual windows and isolated editor hosts ephemeral.
#[derive(Clone, Default)]
pub(in crate::standalone) struct Store(Option<PathBuf>);

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(in crate::standalone) struct Layout {
    pub folder: Option<PathBuf>,
    inode: Option<u64>,
    pub shown: bool,
    pub explorer_right: bool,
    pub width: f32,
    by_type: bool,
    descending: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            folder: None,
            inode: None,
            shown: true,
            explorer_right: false,
            width: 300.,
            by_type: false,
            descending: false,
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct FolderState {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    hide_done: bool,
    // Missing is an older session. An explicit empty string selects the root.
    daily_directory: Option<PathBuf>,
    task_directory: Option<PathBuf>,
    paths: Vec<PathBuf>,
    sections: Sections,
    expanded: Vec<PathBuf>,
}

pub(super) struct Restored {
    pub hide_done: bool,
    pub daily_directory: PathBuf,
    pub task_directory: PathBuf,
    pub paths: Vec<Arc<Path>>,
    pub sections: Sections,
    pub expanded: HashSet<PathBuf>,
}

impl Store {
    const LIMIT: u64 = 2 * 1024 * 1024;

    pub(in crate::standalone) fn calendar_receipts(&self) -> Option<PathBuf> {
        self.0
            .as_ref()
            .map(|dir| dir.join("apple-calendar").join("create-attempts"))
    }

    pub fn native() -> Self {
        Self(
            std::env::home_dir()
                .map(|home| home.join("Library/Application Support/Obim Editor/Explorer")),
        )
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn at(dir: &Path) -> Self {
        Self(Some(dir.into()))
    }

    fn key(folder: &Folder) -> String {
        Self::device_file("recent", folder)
    }

    fn device_file(prefix: &str, folder: &Folder) -> String {
        let mut hash = Sha256::new();
        hash.update(folder.path.as_os_str().as_encoded_bytes());
        hash.update(folder.inode().to_le_bytes());
        format!("{prefix}-{:x}.json", hash.finalize())
    }

    pub(in crate::standalone) fn recovery_dir(&self) -> io::Result<PathBuf> {
        self.0
            .as_ref()
            .map(|base| base.join("Recovery"))
            .ok_or_else(|| io::Error::other("Local recovery storage is unavailable."))
    }

    pub(in crate::standalone) fn reminders_dir(&self) -> Option<&Path> {
        self.0.as_deref()
    }

    pub(in crate::standalone) fn enabled(&self) -> bool {
        self.0.is_some()
    }

    pub(in crate::standalone) fn local_file(&self, name: &str) -> io::Result<PathBuf> {
        self.0
            .as_ref()
            .map(|dir| dir.join(name))
            .ok_or_else(|| io::Error::other("Local storage is unavailable."))
    }

    // Lock a separate, stable file. The data file can be replaced atomically.
    // Never block a GPUI event waiting for another process.
    pub(in crate::standalone) fn try_lock(&self, name: &str) -> io::Result<fs::File> {
        use rustix::fs::{Mode, OFlags, open};
        let file = self.local_file(name)?;
        fs::create_dir_all(
            file.parent()
                .ok_or_else(|| io::Error::other("Invalid settings path."))?,
        )?;
        let flags =
            OFlags::RDWR | OFlags::CREATE | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW;
        let file = fs::File::from(open(file, flags, Mode::RUSR | Mode::WUSR)?);
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("Invalid local lock file."));
        }
        file.try_lock().map_err(io::Error::other)?;
        Ok(file)
    }

    pub(in crate::standalone) fn workspace_name(folder: Option<&Folder>) -> String {
        match folder {
            Some(folder) => Self::device_file("workspace", folder),
            None => "workspace.json".into(),
        }
    }

    pub(in crate::standalone) fn load<T: serde::de::DeserializeOwned + Default>(
        &self,
        name: &str,
    ) -> T {
        self.load_checked(name).unwrap_or_default()
    }

    /// Creation receipts cannot silently treat invalid or inaccessible
    /// existing data as an empty history.
    pub(in crate::standalone) fn load_checked<T: serde::de::DeserializeOwned + Default>(
        &self,
        name: &str,
    ) -> io::Result<T> {
        self.load_checked_with_limit(name, Self::LIMIT)
    }

    pub(in crate::standalone) fn load_checked_with_limit<
        T: serde::de::DeserializeOwned + Default,
    >(
        &self,
        name: &str,
        limit: u64,
    ) -> io::Result<T> {
        use rustix::fs::{Mode, OFlags, open};
        let Some(base) = &self.0 else {
            return Ok(T::default());
        };
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let file = match open(base.join(name), flags, Mode::empty()) {
            Ok(file) => fs::File::from(file),
            Err(rustix::io::Errno::NOENT) => return Ok(T::default()),
            Err(e) => return Err(e.into()),
        };
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > limit {
            return Err(io::Error::other("Invalid local preferences file."));
        }
        Ok(serde_json::from_reader(io::BufReader::new(
            file.take(limit),
        ))?)
    }

    pub(in crate::standalone) fn save(&self, name: &str, data: &impl Serialize) -> io::Result<()> {
        self.save_with_limit(name, data, Self::LIMIT)
    }

    pub(in crate::standalone) fn save_with_limit(
        &self,
        name: &str,
        data: &impl Serialize,
        limit: u64,
    ) -> io::Result<()> {
        let Some(dir) = &self.0 else { return Ok(()) };
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        {
            let mut out = io::BufWriter::new(file.as_file_mut());
            serde_json::to_writer(&mut out, data)?;
            out.flush()?;
        }
        // Never replace a readable session with one the next launch rejects.
        if file.as_file().metadata()?.len() > limit {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                format!("Local data exceeds {} MiB.", limit / (1024 * 1024)),
            ));
        }
        file.persist(dir.join(name)).map_err(|e| e.error)?;
        Ok(())
    }

    pub fn inspector(&self) -> InspectorSettings {
        self.load::<InspectorSettings>("inspector.json").validated()
    }

    pub fn layout(&self) -> Layout {
        let mut layout = self.load::<Layout>("layout.json");
        layout.width = layout.width.clamp(220., 520.);
        layout.folder = layout.folder.filter(|path| {
            path.is_absolute()
                && fs::symlink_metadata(path)
                    .is_ok_and(|m| m.is_dir() && layout.inode == Some(m.ino()))
        });
        layout
    }

    pub(in crate::standalone) fn window_controls_visible(&self) -> bool {
        self.load::<Option<bool>>("window-controls.json")
            .or_else(|| {
                self.load::<serde_json::Value>("config.json")
                    .get("showWindowControls")?
                    .as_bool()
            })
            .unwrap_or(true)
    }

    pub fn autosave(&self) -> bool {
        // Match Obim for a missing preference. A damaged or unreadable
        // preference must not silently turn a previous opt-out back on.
        #[derive(Deserialize)]
        struct Autosave(bool);
        impl Default for Autosave {
            fn default() -> Self {
                Self(true)
            }
        }
        self.0.is_some()
            && self
                .load_checked::<Autosave>("autosave.json")
                .is_ok_and(|v| v.0)
    }

    pub fn save_autosave(&self, enabled: bool) -> io::Result<()> {
        self.save("autosave.json", &enabled)
    }

    fn stored_zoom(value: &serde_json::Value) -> Option<f32> {
        let raw = match value {
            serde_json::Value::Number(number) => number.as_f64()?,
            serde_json::Value::Object(map) => map.get("zoomFactor")?.as_f64()?,
            _ => return None,
        };
        obim_native_editor::ui::zoom::normalize(raw)
    }

    pub fn zoom(&self) -> f32 {
        let local: serde_json::Value = self.load("zoom.json");
        if let Some(factor) = Self::stored_zoom(&local) {
            return factor;
        }
        // Read Obim's config.json shape as well, so an existing workspace
        // preference carries over when both apps share a preference folder.
        let legacy: serde_json::Value = self.load("config.json");
        Self::stored_zoom(&legacy).unwrap_or(obim_native_editor::ui::zoom::DEFAULT_ZOOM_FACTOR)
    }

    pub fn save_zoom(&self, factor: f32) -> io::Result<()> {
        let factor = obim_native_editor::ui::zoom::normalize(factor as f64)
            .unwrap_or(obim_native_editor::ui::zoom::DEFAULT_ZOOM_FACTOR);
        // Keep the JSON decimal clean (1.3, not the f32 expansion) so Obim and
        // a later launch read the same rounded factor.
        let stored = (f64::from(factor) * 10.).round() / 10.;
        self.save("zoom.json", &serde_json::json!({ "zoomFactor": stored }))
    }

    /// Import Obim's setting once, before this workspace has a native choice.
    /// Never apply the production profile's folder to a different workspace.
    fn workspace_preference(&self, folder: &Folder, key: &str) -> Option<serde_json::Value> {
        let mut config = self.load::<serde_json::Value>("config.json");
        if config.get(key).is_none() {
            let base = self.0.as_ref()?;
            if !base.ends_with("Obim Editor/Explorer") {
                return None;
            }
            let obim = Store(Some(base.parent()?.parent()?.join("obim")));
            config = obim.load("config.json");
            let path = Path::new(config.get("mainDirectory")?.as_str()?);
            if !path.is_absolute() || path.canonicalize().ok()? != folder.path {
                return None;
            }
        }
        config.get(key).cloned()
    }

    fn obim_creation_directory(&self, folder: &Folder, kind: CreationFolder) -> Option<PathBuf> {
        normalize_directory(
            self.workspace_preference(folder, kind.config_key())?
                .as_str()?,
        )
    }

    pub(super) fn session(&self, folder: &Folder) -> Restored {
        let mut seen = HashSet::new();
        let data = self.load::<FolderState>(&Self::key(folder));
        let paths = data
            .paths
            .into_iter()
            .filter(|path| {
                Kind::file(path).opens() && seen.insert(path.clone()) && folder.contains_file(path)
            })
            .take(RECENT_LIMIT)
            .map(Arc::from)
            .collect();
        // These are only hints. Tree::load traverses admitted children and
        // never opens a path supplied directly by the preferences file.
        let expanded = data.expanded.into_iter().filter(|path| {
            !path.as_os_str().is_empty() && path.components().all(|part|
                matches!(part, std::path::Component::Normal(name) if !name.as_encoded_bytes().starts_with(b".")))
        }).collect();
        Restored {
            hide_done: data.hide_done,
            daily_directory: data
                .daily_directory
                .or_else(|| self.obim_creation_directory(folder, CreationFolder::Daily))
                .unwrap_or_else(|| CreationFolder::Daily.default_path()),
            task_directory: data
                .task_directory
                .or_else(|| self.obim_creation_directory(folder, CreationFolder::Task))
                .unwrap_or_else(|| CreationFolder::Task.default_path()),
            paths,
            sections: data.sections.validated(),
            expanded,
        }
    }
}

impl Explorer {
    pub(in crate::standalone) fn save_inspector(
        &self,
        settings: &InspectorSettings,
    ) -> io::Result<()> {
        self.store.save("inspector.json", settings)
    }

    pub(in crate::standalone) fn task_preferences(&self) -> Preferences {
        let Some(root) = &self.folder else {
            return Preferences::default();
        };
        if let Some(prefs) = self
            .store
            .load::<Option<Preferences>>(&format!("tasks-{}", Store::key(root)))
        {
            return prefs;
        }
        let hover = self
            .store
            .workspace_preference(root, "taskBoardOpenMode")
            .is_some_and(|value| value == "hover");
        let hide_days = self
            .store
            .workspace_preference(root, "taskBoardHideCompletedAfterDays")
            .and_then(|value| value.as_u64())
            .filter(|value| matches!(value, 0 | 1 | 7 | 30))
            .unwrap_or_default();
        Preferences {
            hover,
            hide_days,
            ..Default::default()
        }
    }

    pub(in crate::standalone) fn save_task_preferences(
        &self,
        prefs: &Preferences,
    ) -> io::Result<()> {
        if let Some(root) = &self.folder {
            self.store
                .save(&format!("tasks-{}", Store::key(root)), prefs)?;
        }
        Ok(())
    }

    pub(in crate::standalone) fn configure(&mut self, store: Store, layout: &Layout) {
        self.width = layout.width;
        self.right = layout.explorer_right;
        self.tree.by_type = layout.by_type;
        self.tree.descending = layout.descending;
        self.store = store;
        self.live = true;
    }

    pub(super) fn remember_layout(&mut self) {
        let mut layout = if let Some(folder) = &self.folder {
            Layout {
                folder: Some(folder.path.clone()),
                inode: Some(folder.inode()),
                ..Layout::default()
            }
        } else {
            self.store.layout()
        };
        layout.shown = self.shown;
        layout.explorer_right = self.right;
        layout.width = self.width;
        layout.by_type = self.tree.by_type;
        layout.descending = self.tree.descending;
        self.layout_error = self
            .store
            .save("layout.json", &layout)
            .err()
            .map(|error| format!("Couldn’t save sidebar preferences. {error}"));
    }

    pub(super) fn expand_files(&mut self) {
        if !self.sections.files {
            self.sections.files = true;
            self.remember_session();
        }
    }

    pub(in crate::standalone) fn remember_session(&mut self) {
        let Some(folder) = &self.folder else { return };
        if self.store.0.is_none() {
            return;
        }
        // Very large expanded trees must not make Recent or section sizes
        // unreadable. Keep ancestors before descendants within the 2 MiB file.
        let mut expanded = self
            .tree
            .expanded
            .iter()
            .filter(|p| p.to_str().is_some())
            .collect::<Vec<_>>();
        expanded.sort_unstable();
        let mut budget = 1024 * 1024usize;
        let expanded = expanded
            .into_iter()
            .take_while(|path| {
                let size = path.as_os_str().len() + 3;
                if size > budget {
                    return false;
                }
                budget -= size;
                true
            })
            .cloned()
            .collect();
        let data = FolderState {
            hide_done: self.hide_done,
            daily_directory: Some(self.daily_directory.clone()),
            task_directory: Some(self.task_directory.clone()),
            expanded,
            sections: self.sections,
            paths: self
                .recent
                .iter()
                .filter(|path| path.to_str().is_some())
                .map(|path| path.to_path_buf())
                .collect(),
        };
        self.storage_error = self
            .store
            .save(&Store::key(folder), &data)
            .err()
            .map(|error| format!("Couldn’t save recent files and workspace preferences. {error}"));
    }
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests {
    use super::{FolderState, Store};
    use obim_native_editor::ui::zoom::DEFAULT_ZOOM_FACTOR;

    #[test]
    fn quick_open_folder_preferences_default_to_showing_completed_tasks() {
        let legacy: FolderState = serde_json::from_str(r#"{"paths":["Example.md"]}"#).unwrap();
        assert!(!legacy.hide_done);
        assert_eq!(legacy.paths, [std::path::PathBuf::from("Example.md")]);
    }

    fn write(store: &Store, name: &str, contents: &str) {
        let dir = store.0.as_ref().expect("temporary store");
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), contents).unwrap();
    }

    #[test]
    fn stored_zoom_normalizes_clamps_and_rounds_both_json_shapes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        assert_eq!(store.zoom(), DEFAULT_ZOOM_FACTOR);

        store.save_zoom(1.26).unwrap();
        assert_eq!(store.zoom(), 1.3);
        let saved: serde_json::Value = store.load("zoom.json");
        assert_eq!(saved["zoomFactor"].as_f64(), Some(1.3));

        for (raw, expected) in [
            ("0.2", 0.5),
            ("0.5", 0.5),
            ("2.0", 2.0),
            ("9", 2.0),
            (r#"{"zoomFactor": 1.14}"#, 1.1),
            (r#"{"zoomFactor": 1.16}"#, 1.2),
            (r#"{"zoomFactor": 0.01}"#, 0.5),
            (r#"{"zoomFactor": 12}"#, 2.0),
            (r#"{"zoomFactor": "large"}"#, 1.0),
            (r#"{"other": 1.5}"#, 1.0),
            ("null", 1.0),
            ("{broken", 1.0),
        ] {
            write(&store, "zoom.json", raw);
            assert_eq!(store.zoom(), expected, "{raw}");
        }
    }

    #[test]
    fn stored_zoom_reads_obim_config_and_ignores_a_bad_local_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        write(&store, "config.json", r#"{"zoomFactor": 1.34}"#);
        assert_eq!(store.zoom(), 1.3);
        write(&store, "zoom.json", r#"{"zoomFactor": "invalid"}"#);
        assert_eq!(store.zoom(), 1.3);
        write(&store, "zoom.json", "1.64");
        assert_eq!(store.zoom(), 1.6, "a valid local preference wins");
        write(&store, "zoom.json", "null");
        write(&store, "config.json", "not json");
        assert_eq!(store.zoom(), DEFAULT_ZOOM_FACTOR);
        assert_eq!(Store::default().zoom(), DEFAULT_ZOOM_FACTOR);
        assert!(Store::default().save_zoom(1.5).is_ok());
    }
}
