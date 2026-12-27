//! Obim's optional project manifest is independent of task Markdown.
use super::super::note::{Key, TaskNote, normalize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io,
    path::Path,
    sync::Arc,
};

pub const COLORS: [(&str, u32); 12] = [
    ("rose", 0xeb5445),
    ("amber", 0xf1a43c),
    ("yellow", 0xf8d74a),
    ("slate", 0x67cf69),
    ("teal", 0x89c0fa),
    ("blue", 0x3a83f6),
    ("indigo", 0x5d5dde),
    ("pink", 0xec5c7b),
    ("violet", 0xc984ee),
    ("beige", 0xc4a77c),
    ("gray", 0x747e86),
    ("blush", 0xe3b7b1),
];

#[derive(Debug, Clone)]
pub struct Project {
    pub name: String,
    pub color: u32,
    pub hidden: bool,
    pub configured: bool,
    pub usage: usize,
}

impl Project {
    pub fn movable(&self) -> bool {
        self.configured && !self.hidden && !self.name.eq_ignore_ascii_case("Inbox")
    }

    fn discovered(name: String) -> Self {
        Self {
            name,
            color: 0x89c0fa,
            hidden: false,
            configured: false,
            usage: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub(super) raw: Value,
    pub projects: Vec<Project>,
    pub pins: HashSet<Key>,
    pub order: Vec<Key>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            raw: json!({"projects": [], "taskOrder": []}),
            projects: vec![],
            pins: HashSet::new(),
            order: vec![],
        }
    }
}

fn valid_path(s: &str) -> bool {
    !s.contains(['\\', '\0'])
        && s.as_bytes().get(1) != Some(&b':')
        && s.split('/').all(|c| !matches!(c, "" | "." | ".."))
}

fn paths(array: &Value) -> Vec<Key> {
    let mut seen = HashSet::new();
    array
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| valid_path(s) && seen.insert(*s))
        .map(|s| Arc::from(Path::new(s)))
        .collect()
}

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OrderEdit {
    pub original: Vec<Key>,
    pub next: Vec<Key>,
}

impl OrderEdit {
    pub(in crate::standalone::tasks) fn valid_for(&self, task: &Key) -> bool {
        self.next.contains(task)
            && [&self.original, &self.next].into_iter().all(|keys| {
                let mut seen = HashSet::new();
                keys.iter()
                    .all(|key| key.to_str().is_some_and(valid_path) && seen.insert(key))
            })
    }
}

/// A task's project is its normalized name in Markdown. Keep the original
/// spelling and whether the manifest contained it when the operation began.
/// Revalidate both before touching notes and when publishing the manifest.
#[derive(Clone, Debug)]
pub struct Assignment {
    pub from: String,
    pub to: Option<String>,
    pub configured: bool,
}

impl Assignment {
    pub fn reset_inbox(&self) -> bool {
        self.to.is_none() && self.from.eq_ignore_ascii_case("Inbox")
    }

    pub fn layout(&self) -> LayoutChange {
        LayoutChange {
            project: Some(ProjectEdit::Assignments(self.clone())),
            ..Default::default()
        }
    }
}

#[derive(Clone)]
pub enum ProjectEdit {
    Create { name: String, color: u32 },
    Color { name: String, color: u32 },
    Hidden { name: String, hidden: bool },
    Reorder { name: String, target: String },
    Assignments(Assignment),
}

fn project_index(projects: &[Value], name: &str) -> io::Result<Option<usize>> {
    let name = name.to_lowercase();
    let mut matching = projects.iter().enumerate().filter(|(_, project)| {
        project["name"]
            .as_str()
            .is_some_and(|s| normalize(s).to_lowercase() == name)
    });
    let index = matching.next().map(|(i, _)| i);
    if matching.next().is_some() {
        return Err(io::Error::other(
            "Duplicate projects in .todo/taskboard.json. Check the names and retry.",
        ));
    }
    Ok(index)
}

fn project_changed() -> io::Error {
    io::Error::other("The project changed. Refresh the board and try again.")
}

impl ProjectEdit {
    fn apply(self, projects: &mut Vec<Value>) -> io::Result<()> {
        let name = match &self {
            Self::Create { name, .. }
            | Self::Color { name, .. }
            | Self::Hidden { name, .. }
            | Self::Reorder { name, .. } => normalize(name),
            Self::Assignments(change) => change.from.clone(),
        };
        if name.is_empty() || name.contains(char::is_control) {
            return Err(io::Error::other("Enter a project name."));
        }
        let existing = project_index(projects, &name)?;
        if let Self::Reorder { target, .. } = self {
            let from = existing.ok_or_else(project_changed)?;
            let to = project_index(projects, &target)?.ok_or_else(project_changed)?;
            if name.eq_ignore_ascii_case("Inbox") || target.eq_ignore_ascii_case("Inbox") {
                return Err(io::Error::other("Inbox stays first."));
            }
            let project = projects.remove(from);
            projects.insert(to, project);
            return Ok(());
        }
        if let Self::Assignments(change) = &self {
            if existing.is_some() != change.configured
                || existing.is_some_and(|index| {
                    let entry = &projects[index];
                    normalize(entry["name"].as_str().unwrap()) != name
                        || !entry["colorId"]
                            .as_str()
                            .is_some_and(|id| COLORS.iter().any(|(key, _)| *key == id.trim()))
                })
            {
                return Err(project_changed());
            }
            let Some(to) = &change.to else {
                if let Some(index) = existing {
                    projects.remove(index);
                } else if change.reset_inbox() {
                    return Err(io::Error::other(
                        "Inbox is already using its default settings.",
                    ));
                }
                return Ok(());
            };
            if to.is_empty()
                || to.contains(char::is_control)
                || normalize(to) != *to
                || project_index(projects, to)?.is_some_and(|i| Some(i) != existing)
            {
                return Err(io::Error::other("Choose a unique project name."));
            }
            if let Some(index) = existing {
                projects[index]["name"] = json!(to);
            } else {
                projects.push(json!({"name": to, "colorId": "teal"}));
            }
            return Ok(());
        }
        if existing.is_some() && matches!(self, Self::Create { .. }) {
            return Err(io::Error::other("A project with this name already exists."));
        }
        let project = match existing {
            Some(i) => &mut projects[i],
            None => {
                projects.push(json!({"name":name, "colorId":"teal"}));
                projects.last_mut().unwrap()
            }
        };
        match self {
            Self::Create { color, .. } | Self::Color { color, .. } => {
                let id = COLORS
                    .iter()
                    .find(|(_, value)| *value == color)
                    .ok_or_else(|| io::Error::other("Choose a project color."))?
                    .0;
                project["colorId"] = json!(id);
            }
            Self::Hidden { hidden: true, .. } => project["hidden"] = json!(true),
            Self::Hidden { hidden: false, .. } => {
                project.as_object_mut().unwrap().remove("hidden");
            }
            Self::Reorder { .. } | Self::Assignments(_) => unreachable!(),
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct LayoutChange {
    pub pin: Option<(Key, bool)>,
    pub order: Option<OrderEdit>,
    pub project: Option<ProjectEdit>,
}

/// One short-lived inverse for the pin removed by closing a task. A newer
/// pin list wins. Changes to projects and manual order can coexist with it.
pub struct RemovedPin {
    path: Key,
    at: usize,
    after: [u8; 32],
}

fn pin_version(pins: &[Value]) -> io::Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    Ok(Sha256::digest(serde_json::to_vec(pins)?).into())
}

impl Layout {
    pub fn removed_pin(&self, change: &LayoutChange) -> io::Result<Option<RemovedPin>> {
        let Some((path, false)) = &change.pin else {
            return Ok(None);
        };
        let Some(pins) = self.raw["pinnedTasks"].as_array() else {
            return Ok(None);
        };
        let key = serde_json::to_value(path.as_ref())?;
        let Some(at) = pins.iter().position(|v| *v == key) else {
            return Ok(None);
        };
        let remaining = pins
            .iter()
            .filter(|v| **v != key)
            .cloned()
            .collect::<Vec<_>>();
        Ok(Some(RemovedPin {
            path: path.clone(),
            at,
            after: pin_version(&remaining)?,
        }))
    }

    pub fn restore_pin(&self, pin: RemovedPin) -> io::Result<Option<Vec<u8>>> {
        if self.pins.contains(&pin.path) {
            return Ok(None);
        }
        let mut next = self.raw.clone();
        let changed = || io::Error::other("Pins changed. Pin the task again if needed.");
        let pins = next["pinnedTasks"].as_array_mut().ok_or_else(changed)?;
        if pin.at > pins.len() || pin_version(pins)? != pin.after {
            return Err(changed());
        }
        pins.insert(pin.at, serde_json::to_value(pin.path.as_ref())?);
        self.encode_change(next)
    }

    pub fn decode(source: Option<&[u8]>) -> io::Result<Self> {
        let Some(bytes) = source else {
            return Ok(Self::default());
        };
        let raw: Value = serde_json::from_slice(bytes)?;
        if !raw["projects"].is_array()
            || ["taskOrder", "pinnedTasks"]
                .iter()
                .any(|key| raw.get(*key).is_some_and(|v| !v.is_array()))
        {
            return Err(io::Error::other("Invalid task board configuration."));
        }
        let mut names = HashSet::new();
        let projects = raw["projects"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|project| {
                let name = normalize(project["name"].as_str()?);
                let id = project["colorId"].as_str()?.trim();
                let color = COLORS.iter().find(|(key, _)| *key == id)?.1;
                if name.is_empty() || !names.insert(name.to_lowercase()) {
                    return None;
                }
                Some(Project {
                    name,
                    color,
                    hidden: project["hidden"] == true,
                    configured: true,
                    usage: 0,
                })
            })
            .collect();
        Ok(Self {
            projects,
            pins: paths(&raw["pinnedTasks"]).into_iter().collect(),
            order: paths(&raw["taskOrder"]),
            raw,
        })
    }

    pub fn with_discovered(&self, tasks: &[Arc<TaskNote>]) -> Vec<Project> {
        let mut projects = self.projects.clone();
        let mut names: HashMap<_, _> = projects
            .iter()
            .enumerate()
            .map(|(index, project)| (project.name.to_lowercase(), index))
            .collect();
        // Usage always includes filtered, completed and cancelled notes, even
        // if no cards in this project are visible in the current view.
        for task in tasks {
            let name = &task.fields.project;
            let index = names.entry(name.to_lowercase()).or_insert_with(|| {
                projects.push(Project::discovered(name.clone()));
                projects.len() - 1
            });
            projects[*index].usage += 1;
        }
        projects[self.projects.len()..].sort_by_key(|p| p.name.to_lowercase());
        if projects.is_empty() {
            projects.push(Project::discovered("Inbox".into()));
        }
        projects.sort_by_key(|p| !p.name.eq_ignore_ascii_case("Inbox"));
        projects
    }

    pub fn edited(&self, change: LayoutChange) -> io::Result<Option<Vec<u8>>> {
        let mut next = self.raw.clone();
        if let Some(project) = change.project {
            project.apply(next["projects"].as_array_mut().unwrap())?;
        }
        if let Some((path, pin)) = change.pin
            && self.pins.contains(&path) != pin
        {
            let pins = next
                .as_object_mut()
                .unwrap()
                .entry("pinnedTasks")
                .or_insert(json!([]))
                .as_array_mut()
                .unwrap();
            let path = serde_json::to_value(path.as_ref())?;
            if pin {
                pins.push(path);
            } else {
                pins.retain(|p| *p != path);
            }
        }
        if let Some(OrderEdit {
            original,
            next: order,
        }) = change.order
        {
            if self.order != original {
                return Err(io::Error::other("Task order changed. Refresh and retry."));
            }
            // Unlisted notes occupy the first slots. Leave anything missing
            // from a partial scan, including inaccessible notes, in its slot.
            let seen: HashSet<_> = order.iter().collect();
            let unseen = self
                .order
                .iter()
                .filter(|path| !seen.contains(path))
                .count();
            let extra = order.len() + unseen - self.order.len();
            let mut paths = order.iter();
            let mut merged: Vec<_> = paths.by_ref().take(extra).collect();
            merged.extend(self.order.iter().map(|old| {
                if seen.contains(old) {
                    paths.next().unwrap()
                } else {
                    old
                }
            }));
            next["taskOrder"] = serde_json::to_value(merged)?;
        }
        self.encode_change(next)
    }

    /// Keep pins and manual slots attached to the note when Files moves a
    /// subtree. Leave unknown fields, malformed entries and missing notes alone.
    pub fn remap_paths(&self, map: impl Fn(&Key) -> Option<Key>) -> io::Result<Option<Vec<u8>>> {
        let mut next = self.raw.clone();
        for field in ["pinnedTasks", "taskOrder"] {
            let Some(entries) = next.get_mut(field) else {
                continue;
            };
            let mut edits = std::collections::HashMap::new();
            let mut moved = HashSet::new();
            for path in paths(entries) {
                let target = map(&path);
                if target.as_ref() == Some(&path) {
                    continue;
                }
                let replacement = target.as_deref().map(serde_json::to_value).transpose()?;
                if let Some(value) = &replacement {
                    moved.insert(value.clone());
                }
                edits.insert(serde_json::to_value(path.as_ref())?, replacement);
            }
            if edits.is_empty() {
                continue;
            }
            let mut seen = HashSet::new();
            entries.as_array_mut().unwrap().retain_mut(|entry| {
                if let Some(replacement) = edits.get(entry) {
                    let Some(value) = replacement else {
                        return false;
                    };
                    *entry = value.clone();
                }
                !moved.contains(entry) || seen.insert(entry.clone())
            });
        }
        self.encode_change(next)
    }

    fn encode_change(&self, next: Value) -> io::Result<Option<Vec<u8>>> {
        if next == self.raw {
            return Ok(None);
        }
        let mut bytes = serde_json::to_vec_pretty(&next)?;
        bytes.push(b'\n');
        Ok(Some(bytes))
    }
}
