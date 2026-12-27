//! Reserve before publishing. A completed receipt names a specific file, not
//! just its path. Follow checked saves and Files moves without guessing.
use super::{Failure, Result, schema};
use crate::standalone::{
    disk::Stamp,
    explorer::{Folder, Store},
    tasks::note::Key,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, Weak},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    input: String,
    file: Option<(Key, Stamp)>,
}

pub(super) struct Book {
    root: PathBuf,
    filename: String,
    store: Store,
    history: Mutex<History>,
}

struct History {
    version: Option<Stamp>,
    receipts: HashMap<String, Receipt>,
}

// Document saves may run on workers. A weak registration only lives while
// that workspace is open, including periods when the endpoint is disabled.
static BOOKS: Mutex<Vec<Weak<Book>>> = Mutex::new(Vec::new());
const UNKNOWN: Failure = Failure::Message(
    "The previous creation may have completed. Check list_tasks before creating another task.",
);
const UNAVAILABLE: Failure =
    Failure::Message("The creation history is unavailable. Check list_tasks before retrying.");

impl Book {
    fn filename(folder: &Folder) -> String {
        format!("task-requests-{}", Store::workspace_name(Some(folder)))
    }

    pub(super) fn open(store: &Store, folder: &Folder) -> io::Result<Arc<Self>> {
        if !store.enabled() {
            return Err(io::Error::other("Local storage is unavailable."));
        }
        let filename = Self::filename(folder);
        let mut books = BOOKS
            .lock()
            .map_err(|_| io::Error::other("Task storage unavailable."))?;
        books.retain(|book| book.strong_count() != 0);
        if let Some(existing) = books.iter().filter_map(Weak::upgrade).find(|book| {
            book.filename == filename && book.store.recovery_dir().ok() == store.recovery_dir().ok()
        }) {
            return Ok(existing);
        }
        let book = Arc::new(Self::load(store, folder, filename)?);
        books.push(Arc::downgrade(&book));
        Ok(book)
    }

    fn version(path: &Path) -> io::Result<Option<Stamp>> {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => Ok(Some(Stamp::of(&meta))),
            Ok(_) => Err(io::Error::other("Invalid task creation history.")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn read(store: &Store, filename: &str) -> io::Result<History> {
        let path = store.local_file(filename)?;
        let version = Self::version(&path)?;
        let receipts: HashMap<String, Receipt> = store.load_checked(filename)?;
        if version != Self::version(&path)? || (version.is_none() && !receipts.is_empty()) {
            return Err(io::Error::other("Task creation history changed. Retry."));
        }
        if receipts.values().any(|receipt| {
            receipt
                .file
                .as_ref()
                .is_some_and(|(path, _)| path.to_str().is_none_or(|path| !schema::valid_path(path)))
        }) {
            return Err(io::Error::other("Invalid task creation history."));
        }
        Ok(History { version, receipts })
    }

    fn load(store: &Store, folder: &Folder, filename: String) -> io::Result<Self> {
        let history = Mutex::new(Self::read(store, &filename)?);
        Ok(Self {
            root: folder.path.clone(),
            filename,
            store: store.clone(),
            history,
        })
    }

    // The registry handles windows in this process. A second running editor
    // has its own registry and may have added a reservation or saved a note.
    // Check under the same lease used for the atomic write, including the
    // second check in reserve() after validating a previously unseen request.
    fn locked(&self) -> io::Result<(File, MutexGuard<'_, History>)> {
        let mut history = self
            .history
            .lock()
            .map_err(|_| io::Error::other("Task storage unavailable."))?;
        let lease = self.store.try_lock(&format!("{}.lock", self.filename))?;
        let current = Self::version(&self.store.local_file(&self.filename)?)?;
        if current != history.version {
            if current.is_none() {
                return Err(io::Error::other("Task creation history is missing."));
            }
            *history = Self::read(&self.store, &self.filename)?;
        }
        Ok((lease, history))
    }

    fn save(&self, history: &mut History) -> io::Result<()> {
        self.store.save(&self.filename, &history.receipts)?;
        history.version = Some(
            Self::version(&self.store.local_file(&self.filename)?)?
                .ok_or_else(|| io::Error::other("Task creation history is missing."))?,
        );
        Ok(())
    }

    pub(super) fn retry(&self, request: &str, hash: &str) -> Result<Option<(Key, Stamp)>> {
        let (_lease, history) = self.locked().map_err(|_| UNAVAILABLE)?;
        let Some(receipt) = history.receipts.get(request) else {
            return Ok(None);
        };
        if receipt.input != hash {
            return Err(Failure::Message(
                "This requestId was already used with different task input.",
            ));
        }
        receipt.file.clone().map(Some).ok_or(UNKNOWN)
    }

    pub(super) fn reserve(&self, request: String, input: String) -> Result<()> {
        let (_lease, mut history) = self.locked().map_err(|_| UNAVAILABLE)?;
        if history.receipts.contains_key(&request) {
            return Err(UNKNOWN);
        }
        history
            .receipts
            .insert(request.clone(), Receipt { input, file: None });
        if self.save(&mut history).is_err() {
            history.receipts.remove(&request);
            return Err(UNAVAILABLE);
        }
        Ok(())
    }

    pub(super) fn complete(
        &self,
        request: &str,
        path: Key,
        published: &File,
        stamp: Stamp,
    ) -> Result<()> {
        if !stamp.same_file(&published.metadata().map_err(|_| UNKNOWN)?) {
            return Err(UNKNOWN);
        }
        let (_lease, mut history) = self.locked().map_err(|_| UNAVAILABLE)?;
        for receipt in history.receipts.values_mut() {
            if receipt
                .file
                .as_ref()
                .is_some_and(|(previous, _)| *previous == path)
            {
                receipt.file = None;
            }
        }
        history.receipts.get_mut(request).ok_or(UNKNOWN)?.file = Some((path, stamp));
        if self.save(&mut history).is_err() {
            history.receipts.get_mut(request).unwrap().file = None;
            return Err(UNAVAILABLE);
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "markdown-check"))]
#[test]
fn independently_cached_editors_cannot_overwrite_reservations_or_publish_twice() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    std::fs::create_dir(&root).unwrap();
    let folder = Folder::open(&root).unwrap();
    let store = Store::at(&dir.path().join("state"));
    // Bypass the in-process registry as a second editor would.
    let load = || Book::load(&store, &folder, Book::filename(&folder)).unwrap();
    let a = load();
    let b = load();
    assert!(a.retry("x", "input").unwrap().is_none());
    assert!(b.retry("x", "input").unwrap().is_none());
    let lease = a.locked().unwrap();
    assert!(b.reserve("x".into(), "input".into()).is_err());
    drop(lease);
    a.reserve("x".into(), "input".into()).unwrap();
    assert!(b.reserve("x".into(), "input".into()).is_err());
    b.reserve("y".into(), "other".into()).unwrap();
    let (path, file) = folder
        .new_task_file_in(Path::new("Tasks"), "Gate", "---\ntype: task\n---\n")
        .unwrap();
    let stamp = Stamp::of(&file.metadata().unwrap());
    a.complete("x", path.clone(), &file, stamp).unwrap();
    assert_eq!(b.retry("x", "input").unwrap(), Some((path, stamp)));
    assert!(load().retry("y", "other").is_err());
    assert_eq!(std::fs::read_dir(root.join("Tasks")).unwrap().count(), 1);
}

#[cfg(all(test, feature = "markdown-check"))]
#[test]
fn an_identical_replacement_before_receipt_completion_keeps_the_request_reserved() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    std::fs::create_dir(&root).unwrap();
    let folder = Folder::open(&root).unwrap();
    let store = Store::at(&dir.path().join("state"));
    let book = Book::open(&store, &folder).unwrap();
    book.reserve("gate".into(), "input".into()).unwrap();
    let (path, published) = folder
        .new_task_file_in(Path::new("Tasks"), "Gate", "---\ntype: task\n---\n")
        .unwrap();
    let current = root.join(path.as_ref());
    let original = dir.path().join("original.md");
    std::fs::rename(&current, &original).unwrap();
    std::fs::copy(&original, &current).unwrap();
    let replacement = Stamp::current(&current).unwrap();
    assert!(
        book.complete("gate", path, &published, replacement)
            .is_err()
    );
    drop(book);
    let reopened = Book::open(&store, &folder).unwrap();
    assert!(reopened.retry("gate", "input").is_err());
    assert!(reopened.reserve("gate".into(), "input".into()).is_err());
}

fn active_books() -> io::Result<Vec<Arc<Book>>> {
    let books = BOOKS
        .lock()
        .map_err(|_| io::Error::other("Task storage unavailable."))?;
    Ok(books.iter().filter_map(Weak::upgrade).collect())
}

/// Run on the Files worker only after committing the whole move. A rename
/// keeps its identity. Only a verified link repair can transfer an existing
/// binding to a different inode. Retry rechecks the final file in both cases.
pub(in crate::standalone) fn checked_relocation(
    folder: &Folder,
    map: impl Fn(&Key) -> Option<Key>,
    repaired: &HashMap<&Path, (Stamp, Stamp)>,
) -> io::Result<()> {
    let filename = Book::filename(folder);
    for book in active_books()?
        .into_iter()
        .filter(|b| b.filename == filename)
    {
        if !book.store.local_file(&book.filename)?.try_exists()? {
            continue;
        }
        let (_lease, mut history) = book.locked()?;
        let mut changed = false;
        for receipt in history.receipts.values_mut() {
            let Some((path, stamp)) = &receipt.file else {
                continue;
            };
            let next = map(path);
            let exchange = repaired.get(path.as_ref());
            if next.as_ref() == Some(path) && exchange.is_none() {
                continue;
            }
            // An inaccessible destination or replaced original invalidates
            // just the binding. Keep the reservation to prevent duplication.
            receipt.file = next
                .filter(|path| path.to_str().is_some_and(schema::valid_path))
                .and_then(|path| match exchange {
                    Some((old, new)) if stamp.same_identity(*old) => Some((path, *new)),
                    Some(_) => None,
                    None => Some((path, *stamp)),
                });
            changed = true;
        }
        if changed {
            book.save(&mut history)?;
        }
    }
    Ok(())
}

pub(in crate::standalone) fn checked_save(path: &Path, previous: Stamp, next: Stamp) {
    for book in active_books().unwrap_or_default() {
        let Ok(relative) = path.strip_prefix(&book.root) else {
            continue;
        };
        if !book
            .store
            .local_file(&book.filename)
            .is_ok_and(|path| path.exists())
        {
            continue;
        }
        let Ok((_lease, mut history)) = book.locked() else {
            continue;
        };
        if let Some((_, stamp)) = history
            .receipts
            .values_mut()
            .filter_map(|receipt| receipt.file.as_mut())
            .find(|(path, stamp)| path.as_ref() == relative && stamp.same_identity(previous))
        {
            *stamp = next;
            // A history write failure cannot reverse a committed note. The
            // old identity on disk will safely refuse a retry after restart.
            let _ = book.save(&mut history);
        }
    }
}
