//! Projection of lazily loaded directories into the virtual list. Identity is
//! always a path within one folder, never an index in a particular projection.
use super::directory::{Changes, Folder, Item, Kind};
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) type Listing = Result<Arc<[Item]>, String>;

pub(super) fn listing(result: io::Result<Vec<Item>>) -> Listing {
    result.map(Arc::from).map_err(|error| error.to_string())
}

pub(super) enum Row {
    Entry(Item, usize),
    Name(usize),
    Hint {
        dir: PathBuf,
        depth: usize,
        message: &'static str,
    },
}

impl Row {
    pub fn item(&self) -> Option<&Item> {
        match self {
            Self::Entry(item, _) => Some(item),
            Self::Name(_) | Self::Hint { .. } => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Tree {
    pub dirs: HashMap<PathBuf, Listing>,
    pub expanded: HashSet<PathBuf>,
    pub descending: bool,
    pub by_type: bool,
    pub rows: Vec<Row>,
    pub name_row: Option<usize>,
    positions: HashMap<Arc<Path>, usize>,
    pub focus: Option<Arc<Path>>,
    pub selected: HashSet<Arc<Path>>,
    anchor: Option<Arc<Path>>,
}

impl Tree {
    /// One worker restores the previously open branches. A collapsed ancestor
    /// prevents reads below it. A missing set means an explicit Expand All.
    pub fn load(folder: &Folder, expanded: Option<&HashSet<PathBuf>>) -> HashMap<PathBuf, Listing> {
        let mut queue = vec![PathBuf::new()];
        let mut dirs = HashMap::new();
        while let Some(dir) = queue.pop() {
            let read = listing(folder.scan(&dir));
            if let Ok(rows) = &read {
                queue.extend(
                    rows.iter()
                        .filter(|item| {
                            item.kind.branch()
                                && expanded.is_none_or(|set| set.contains(item.path.as_ref()))
                        })
                        .map(|item| item.path.to_path_buf()),
                );
            }
            dirs.insert(dir, read);
        }
        dirs
    }

    pub fn all_expanded(&self) -> bool {
        let mut found = false;
        for item in self
            .rows
            .iter()
            .filter_map(Row::item)
            .filter(|item| item.kind.branch())
        {
            if !self.expanded.contains(item.path.as_ref()) {
                return false;
            }
            found = true;
        }
        found
    }

    /// Snapshot a selected group in visible order. Context actions on an
    /// unselected row affect just that row, regardless of earlier selections.
    pub fn group(&self, item: &Item) -> Vec<Item> {
        if self.selected.len() < 2 || !self.selected.contains(&item.path) {
            return vec![item.clone()];
        }
        let mut rows = self
            .selected
            .iter()
            .filter_map(|path| self.position(path))
            .collect::<Vec<_>>();
        rows.sort_unstable();
        rows.into_iter()
            .filter_map(|i| self.rows[i].item().cloned())
            .collect()
    }

    pub fn remap(&mut self, changes: &Changes) {
        self.focus = self.focus.as_ref().and_then(|path| changes.map(path));
        self.anchor = self.anchor.as_ref().and_then(|path| changes.map(path));
        self.selected = self
            .selected
            .iter()
            .filter_map(|path| changes.map(path))
            .collect();
        self.expanded = self
            .expanded
            .iter()
            .filter_map(|path| changes.path(path).map(|p| p.into_owned()))
            .collect();
        for (_, to) in &changes.0 {
            if let Some(path) = to {
                self.expand_parents(path);
            }
        }
    }

    /// Returns only the expanded directories that still need to be read.
    pub fn project(&mut self, adding: Option<&Path>) -> Vec<PathBuf> {
        self.rows.clear();
        self.positions.clear();
        let mut missing = vec![];
        self.name_row = None;
        self.append(Path::new(""), 0, adding, &mut missing);
        if self
            .focus
            .as_ref()
            .is_some_and(|p| !self.positions.contains_key(p))
        {
            self.focus = self.focus.as_deref().and_then(|path| {
                path.ancestors()
                    .skip(1)
                    .find(|p| self.positions.contains_key(*p))
                    .map(Arc::from)
            });
        }
        self.selected.retain(|p| self.positions.contains_key(p));
        missing
    }

    fn append(
        &mut self,
        dir: &Path,
        depth: usize,
        adding: Option<&Path>,
        missing: &mut Vec<PathBuf>,
    ) {
        if adding == Some(dir) {
            self.name_row = Some(self.rows.len());
            self.rows.push(Row::Name(depth));
        }
        let message = match self.dirs.get(dir) {
            None => {
                missing.push(dir.to_owned());
                "Loading…"
            }
            Some(Err(_)) => "Couldn’t read this folder. Retry",
            Some(Ok(items)) if items.is_empty() && adding != Some(dir) => "Empty folder",
            Some(Ok(items)) => {
                let items = items.clone();
                let folders = items.partition_point(|entry| entry.kind == Kind::Folder);
                let len = items.len();
                let mut order = (0..len).collect::<Vec<_>>();
                if self.descending {
                    order[..folders].reverse();
                    order[folders..].reverse();
                }
                if self.by_type {
                    // Stable grouping preserves the natural name ordering in
                    // both directions, including ties with leading zeros.
                    order[folders..].sort_by_cached_key(|&i| items[i].sort_group(self.descending));
                }
                for index in order {
                    let item = items[index].clone();
                    self.positions.insert(item.path.clone(), self.rows.len());
                    let child = (item.kind.branch() && self.expanded.contains(item.path.as_ref()))
                        .then(|| item.path.clone());
                    self.rows.push(Row::Entry(item, depth));
                    if let Some(path) = child {
                        self.append(&path, depth + 1, adding, missing);
                    }
                }
                return;
            }
        };
        self.rows.push(Row::Hint {
            dir: dir.into(),
            depth,
            message,
        });
    }

    pub fn position(&self, path: &Path) -> Option<usize> {
        self.positions.get(path).copied()
    }

    // A PDF's on-disk path and the identity of its companion row differ.
    pub fn resource_row(&self, path: &Path) -> Option<Arc<Path>> {
        let row = self.position(path).or_else(|| {
            if Kind::file(path) != Kind::Pdf {
                return None;
            }
            self.position(&super::directory::companion(path))
                .filter(|&i| {
                    self.rows[i]
                        .item()
                        .is_some_and(|it| it.kind == Kind::PdfNotes)
                })
        })?;
        Some(self.rows[row].item()?.path.clone())
    }

    // A collapsed or unreadable branch gives no evidence that a note is gone.
    pub fn known_missing(&self, path: &Path) -> bool {
        if self.resource_row(path).is_some() {
            return false;
        }
        path.ancestors().any(|part| {
            let Some(parent) = part.parent() else {
                return false;
            };
            self.dirs.get(parent).is_some_and(|result| {
                result.as_ref().is_ok_and(|items| {
                    !items.iter().any(|item| {
                        item.path.as_ref() == part
                            || (item.kind == Kind::PdfNotes && item.physical().as_ref() == part)
                    })
                })
            })
        })
    }

    pub fn expand_parents(&mut self, path: &Path) {
        self.expanded.extend(
            path.ancestors()
                .skip(1)
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_owned),
        );
    }

    pub fn toggle(&mut self, path: &Path) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.into());
        }
    }

    pub fn select(&mut self, path: Arc<Path>, extend: bool, toggle: bool) {
        let Some(end) = self.position(&path) else {
            return;
        };
        self.focus = Some(path.clone());
        if !toggle {
            self.selected.clear();
        }
        if extend && let Some(start) = self.anchor.as_ref().and_then(|a| self.position(a)) {
            self.selected.extend(
                self.rows[start.min(end)..=start.max(end)]
                    .iter()
                    .filter_map(Row::item)
                    .map(|item| item.path.clone()),
            );
        } else {
            self.anchor = Some(path.clone());
            if !toggle || !self.selected.remove(&path) {
                self.selected.insert(path);
            }
        }
    }

    /// Keep a selected group intact, but a context click outside it selects
    /// only that row. The blank area below the tree targets the workspace.
    pub fn context_target(&mut self, target: &Item) -> bool {
        if target.path.as_os_str().is_empty() {
            self.selected.clear();
            self.focus = None;
            self.anchor = None;
            return true;
        }
        let Some(current) = self
            .position(&target.path)
            .and_then(|i| self.rows[i].item())
        else {
            return false;
        };
        if current.kind != target.kind || current.inode != target.inode {
            return false;
        }
        if self.selected.contains(&target.path) {
            self.focus = Some(target.path.clone());
        } else {
            self.select(target.path.clone(), false, false);
        }
        true
    }

    pub fn page_destination(&self, up: bool, rows: usize) -> Option<Arc<Path>> {
        let Some(at) = self.focus.as_deref().and_then(|p| self.position(p)) else {
            return self.destination(if up { "end" } else { "home" });
        };
        let next = if up {
            self.rows[..at]
                .iter()
                .rev()
                .filter_map(Row::item)
                .take(rows)
                .last()
        } else {
            self.rows[at + 1..]
                .iter()
                .filter_map(Row::item)
                .take(rows)
                .last()
        };
        next.map(|item| item.path.clone())
    }

    pub fn focused(&self) -> Option<&Item> {
        self.rows[self.position(self.focus.as_deref()?)?].item()
    }

    /// Cmd-click can leave the keyboard cursor on a deselected item. Arrow
    /// navigation keeps that cursor, but file commands act on the selection.
    pub fn selected_item(&self) -> Option<&Item> {
        self.focused()
            .filter(|item| self.selected.contains(&item.path))
            .or_else(|| {
                self.selected
                    .iter()
                    .filter_map(|path| self.position(path))
                    .min()
                    .and_then(|row| self.rows[row].item())
            })
    }

    /// Resolve a navigation key to a visible entry, skipping status rows.
    pub fn destination(&self, key: &str) -> Option<Arc<Path>> {
        let at = self.focus.as_ref().and_then(|p| self.position(p));
        let next = match key {
            "home" => self.rows.iter().find_map(Row::item),
            "end" => self.rows.iter().rev().find_map(Row::item),
            "up" => self.rows[..at.unwrap_or(self.rows.len())]
                .iter()
                .rev()
                .find_map(Row::item),
            "down" => self.rows[at.map_or(0, |i| i + 1)..]
                .iter()
                .find_map(Row::item),
            "left" => {
                let parent = self.focus.as_ref()?.parent()?;
                self.rows[self.position(parent)?].item()
            }
            "right" => self
                .rows
                .get(at? + 1)?
                .item()
                .filter(|item| item.path.parent() == self.focus.as_deref()),
            _ => None,
        };
        next.map(|item| item.path.clone())
    }
}
