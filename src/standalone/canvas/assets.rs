//! Resolve paths from the admitted vault, or from the canvas's original
//! directory when opened independently. A board never grants access to a
//! parent directory. Only visible cards enqueue bounded background work.
use super::{Board, Content, Node, drawing, text::Body};
use crate::standalone::{
    disk::{Document, Stamp},
    explorer::{Folder, Kind},
    media,
};
use gpui::{Context, Task, Window};
use obim_native_editor::{
    Snapshot,
    file_type::{is_image_attachment, is_svg},
    surface::{PreviewImage, read_thumbnail},
};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

const CONCURRENCY: usize = 3;
const MAX_ENTRIES: usize = 96;
const MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone)]
pub(super) enum Scope {
    Workspace(Arc<Folder>),
    Local(PathBuf, Option<(u64, u64)>),
}

impl Scope {
    pub fn new(file: &Document, root: Option<&Arc<Folder>>) -> Self {
        let path = file.path.as_deref().expect("canvas has a file path");
        if let Some(root) = root.filter(|f| path.starts_with(&f.path)) {
            Self::Workspace(root.clone())
        } else {
            Self::Local(path.parent().unwrap().to_owned(), file.parent_id)
        }
    }

    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Workspace(a), Self::Workspace(b)) => Arc::ptr_eq(a, b),
            (Self::Local(a, id), Self::Local(b, other)) => a == b && id == other,
            _ => false,
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Workspace(root) => &root.path,
            Self::Local(path, _) => path,
        }
    }

    pub fn open(&self) -> io::Result<Arc<Folder>> {
        match self {
            Self::Workspace(root) => {
                root.check()?;
                Ok(root.clone())
            }
            Self::Local(path, id) => {
                let folder = Folder::open(path)?;
                if folder.path != *path || Some((folder.device(), folder.inode())) != *id {
                    return Err(io::Error::other(
                        "The canvas folder changed. Reopen the board.",
                    ));
                }
                Ok(Arc::new(folder))
            }
        }
    }
}

pub(super) fn allowed(path: &Path) -> bool {
    path.file_name().is_some()
        && path
            .to_str()
            .is_some_and(|s| !s.contains(['\\', '\0']) && !s.ends_with('/'))
        && path.components().all(
            |c| matches!(c, Component::Normal(name) if !name.as_encoded_bytes().starts_with(b".")),
        )
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) struct Key {
    pub path: PathBuf,
    pub fragment: Option<String>,
}

impl Key {
    pub fn of(node: &Node) -> Option<Self> {
        Some(Self {
            path: node.file()?.into(),
            fragment: match &node.content {
                Content::File { subpath, .. } => subpath.clone(),
                _ => None,
            },
        })
    }

    fn load(&self, root: &Scope, draft: Option<&Snapshot>) -> io::Result<(Stamp, Asset)> {
        if !allowed(&self.path) {
            return Err(io::Error::other("Outside this workspace"));
        }
        let folder = root.open()?;
        let file = folder.regular(&self.path)?;
        let stamp = Stamp::of(&file.metadata()?);
        let asset = if drawing::native(&self.path) {
            let (image, paper) = drawing::read(file)?;
            Asset::Image(image, Some(paper))
        } else if is_image_attachment(&self.path) {
            Asset::Image(read_thumbnail(file, is_svg(&self.path))?, None)
        } else if Kind::file(&self.path) == Kind::Note
            || media::plain_text(&self.path) && Kind::file(&self.path) != Kind::Canvas
        {
            let text = if let Some(snapshot) = draft {
                snapshot.text().to_string()
            } else {
                let mut text = String::new();
                file.take(media::TEXT_LIMIT + 1).read_to_string(&mut text)?;
                text
            };
            if text.len() as u64 > media::TEXT_LIMIT {
                return Err(io::Error::other("File too large to preview"));
            }
            if drawing::markdown(&self.path)
                || (text.contains("excalidraw-plugin:") && text.contains("## Drawing"))
            {
                let (image, paper) = drawing::render(&text)?;
                Asset::Image(image, Some(paper))
            } else {
                Asset::Note(Body::preview(&text, self.fragment.as_deref()))
            }
        } else {
            Asset::File
        };
        folder.check()?;
        if Stamp::of(&folder.regular(&self.path)?.metadata()?) != stamp {
            return Err(io::Error::other("File changed while loading"));
        }
        Ok((stamp, asset))
    }
}

pub(super) enum Asset {
    Image(PreviewImage, Option<u32>),
    Note(Body),
    File,
    Missing(String),
}

struct Cached {
    stamp: Option<Stamp>,
    asset: Asset,
    age: u64,
    bytes: usize,
}

pub(super) type Drafts = HashMap<PathBuf, Snapshot>;

#[derive(Default)]
pub(super) struct Cache {
    entries: HashMap<Key, Cached>,
    loading: HashMap<Key, Task<()>>,
    drafts: Drafts,
    age: u64,
    bytes: usize,
}

impl Cache {
    pub fn get(&self, key: &Key) -> Option<&Asset> {
        self.entries.get(key).map(|a| &a.asset)
    }

    pub fn at_capacity(&self) -> bool {
        self.loading.is_empty() && (self.bytes >= MAX_BYTES || self.entries.len() >= MAX_ENTRIES)
    }

    pub fn clear(&mut self, w: &mut Window) {
        self.loading.clear();
        self.drafts.clear();
        self.bytes = 0;
        for (_, entry) in self.entries.drain() {
            if let Asset::Image(picture, _) = entry.asset {
                let _ = w.drop_image(picture.image);
            }
        }
    }

    fn evict(&mut self, key: &Key, w: &mut Window) {
        self.loading.remove(key);
        if let Some(entry) = self.entries.remove(key) {
            self.bytes -= entry.bytes;
            if let Asset::Image(picture, _) = entry.asset {
                let _ = w.drop_image(picture.image);
            }
        }
    }

    pub fn drafts(&mut self, drafts: Drafts, w: &mut Window) {
        let changed: Vec<_> = self
            .entries
            .keys()
            .chain(self.loading.keys())
            .filter(
                |key| match (self.drafts.get(&key.path), drafts.get(&key.path)) {
                    (Some(a), Some(b)) => !a.text().is_instance(b.text()),
                    (None, None) => false,
                    _ => true,
                },
            )
            .cloned()
            .collect();
        for key in changed {
            self.evict(&key, w);
        }
        self.drafts = drafts;
    }

    pub fn refresh(
        &mut self,
        root: &Path,
        matches: &impl Fn(&Path) -> bool,
        w: &mut Window,
    ) -> bool {
        let stale: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(key, entry)| {
                if !allowed(&key.path) {
                    return None;
                }
                let path = root.join(&key.path);
                (matches(&path) && (entry.stamp.is_none() || Stamp::current(&path) != entry.stamp))
                    .then(|| key.clone())
            })
            .collect();
        for key in &stale {
            self.evict(key, w);
        }
        !stale.is_empty()
    }

    pub fn request(
        &mut self,
        visible: Vec<Key>,
        scope: &Scope,
        w: &mut Window,
        cx: &mut Context<Board>,
    ) {
        self.age = self.age.wrapping_add(1);
        let mut wanted = HashSet::new();
        let mut queue = Vec::new();
        for key in visible {
            if !wanted.insert(key.clone()) {
                continue;
            }
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.age = self.age;
            } else if !self.loading.contains_key(&key) {
                queue.push(key);
            }
            if wanted.len() == MAX_ENTRIES {
                break;
            }
        }
        while self.entries.len() + self.loading.len() + queue.len().min(CONCURRENCY) > MAX_ENTRIES
            || self.bytes >= MAX_BYTES
        {
            let Some(key) = self
                .entries
                .iter()
                .filter(|(_, entry)| entry.age != self.age)
                .min_by_key(|(_, entry)| entry.age)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.evict(&key, w);
        }
        if self.bytes >= MAX_BYTES {
            return;
        }
        let capacity = CONCURRENCY
            .saturating_sub(self.loading.len())
            .min(MAX_ENTRIES.saturating_sub(self.entries.len() + self.loading.len()));
        for key in queue.into_iter().take(capacity) {
            let request = key.clone();
            let scope = scope.clone();
            let draft = self.drafts.get(&key.path).cloned();
            let read = cx
                .background_executor()
                .spawn(async move { request.load(&scope, draft.as_ref()) });
            let receipt = key.clone();
            self.loading.insert(
                key,
                cx.spawn(async move |entity, cx| {
                    let result = read.await;
                    let _ = entity.update(cx, |board, cx| {
                        let cache = &mut board.assets;
                        cache.loading.remove(&receipt);
                        let (stamp, asset) = match result {
                            Ok((stamp, asset)) => (Some(stamp), asset),
                            Err(error) => (
                                None,
                                Asset::Missing(if error.kind() == io::ErrorKind::NotFound {
                                    "File not found".into()
                                } else {
                                    error.to_string()
                                }),
                            ),
                        };
                        let bytes = match &asset {
                            Asset::Image(image, _) => {
                                image.image.as_bytes(0).map_or(0, <[u8]>::len)
                            }
                            _ => 0,
                        };
                        cache.bytes += bytes;
                        cache.entries.insert(
                            receipt,
                            Cached {
                                stamp,
                                asset,
                                age: cache.age,
                                bytes,
                            },
                        );
                        cx.notify();
                    });
                }),
            );
        }
    }
}
