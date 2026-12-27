//! One lazy, serial queue per window. It owns every PDFKit object, so a
//! background render cannot race another native call on the same document.
//! An abandoned GPUI task closes its receiver and unstarted work is skipped.
use super::{Source, engine::Book, password::Password};
use objc2::{exception, rc::autoreleasepool};
use std::{
    io,
    panic::AssertUnwindSafe,
    sync::{Arc, Mutex, mpsc},
    thread,
};

type Job = Box<dyn FnOnce(&mut Books) + Send>;

const MAX_BOOKS: usize = 4;

#[derive(Clone, Copy, Debug)]
struct Limits {
    books: usize,
    bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            books: MAX_BOOKS,
            bytes: super::MAX_BYTES,
        }
    }
}

#[derive(Default)]
pub(super) struct Worker {
    sender: Option<mpsc::Sender<Job>>,
}

#[derive(Default)]
struct Books {
    entries: Vec<(Source, Book)>,
    limits: Limits,
}

impl Books {
    #[cfg(test)]
    fn with_limits(limits: Limits) -> Self {
        Self {
            entries: Vec::new(),
            limits,
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
    }

    fn live_bytes(&self) -> u64 {
        self.entries
            .iter()
            .map(|(source, book)| source.size + book.text_snapshot_bytes())
            .sum()
    }

    /// Release cached PDF.js snapshots on least-recently-used books other than
    /// `keep` until the accounted total is at most `target`. Returns the new
    /// total. Books and their cached text pages stay alive.
    fn release_sessions_until(&mut self, keep: Option<&Source>, mut live: u64, target: u64) -> u64 {
        for (source, book) in &mut self.entries {
            if live <= target {
                break;
            }
            if keep.is_some_and(|keep| keep == source) {
                continue;
            }
            live -= book.release_text_session();
        }
        live
    }

    fn evict_until(&mut self, keep: Option<&Source>, mut live: u64, target: u64) -> u64 {
        while live > target {
            let Some(index) = self
                .entries
                .iter()
                .position(|(source, _)| keep.is_none_or(|keep| keep != source))
            else {
                break;
            };
            let (source, book) = self.entries.remove(index);
            live -= source.size + book.text_snapshot_bytes();
        }
        live
    }

    /// Keep accounted source bytes plus retained JS snapshots within the
    /// budget. Release idle snapshots first, then evict old books. Never evict
    /// or release the active book; one large active document may exceed the
    /// budget until another book replaces it.
    fn trim(&mut self, keep: Option<&Source>) {
        let live = self.live_bytes();
        if live <= self.limits.bytes {
            return;
        }
        let live = self.release_sessions_until(keep, live, self.limits.bytes);
        self.evict_until(keep, live, self.limits.bytes);
    }

    /// Make room for the snapshot a text miss on `source` will create. Cached
    /// reads and books that already retain a session need no reservation.
    fn reserve_text(&mut self, source: &Source, expected: u64) {
        if expected == 0 {
            return;
        }
        let live = self.live_bytes();
        if live.saturating_add(expected) <= self.limits.bytes {
            return;
        }
        let target = self.limits.bytes.saturating_sub(expected);
        let live = self.release_sessions_until(Some(source), live, target);
        self.evict_until(Some(source), live, target);
    }

    fn get(&mut self, source: Source) -> io::Result<&Book> {
        self.get_with(source, None)
    }

    fn get_with(&mut self, source: Source, password: Option<Password>) -> io::Result<&Book> {
        if password.is_some()
            && (source.access.is_none() || self.entries.iter().any(|(key, _)| key == &source))
        {
            return Err(super::invalid());
        }
        if let Some(i) = self.entries.iter().position(|(key, _)| key == &source) {
            let item = self.entries.remove(i);
            self.entries.push(item);
        } else {
            if source.size > self.limits.bytes {
                return Err(super::invalid());
            }
            // Keep the four-book cap. Drop the least-recently-used book whole
            // rather than releasing snapshots on surviving documents.
            while self.entries.len() >= self.limits.books.max(1) {
                self.entries.remove(0);
            }
            // Retained JS snapshots count toward the same budget as source
            // bytes. Release idle sessions before dropping another document.
            let live = self.live_bytes();
            let target = self.limits.bytes - source.size;
            let live = if live > target {
                self.release_sessions_until(None, live, target)
            } else {
                live
            };
            self.evict_until(None, live, target);
            let book = match password {
                None => Book::open(&source)?,
                Some(password) => Book::open_with(&source, Some(password))?,
            };
            self.entries.push((source, book));
        }
        Ok(&self.entries.last().unwrap().1)
    }

    /// Run one job against the active book and enforce the memory invariant
    /// after it completes, including jobs that create a text session without
    /// the optional pre-read reservation.
    fn execute<T>(
        &mut self,
        source: &Source,
        text_page: Option<usize>,
        f: impl FnOnce(&Book) -> io::Result<T>,
    ) -> io::Result<T> {
        self.get(source.clone())?;
        if let Some(page) = text_page {
            let expected = {
                let (_, book) = self.entries.last().unwrap();
                if book.needs_text_snapshot(page) {
                    source.size
                } else {
                    0
                }
            };
            self.reserve_text(source, expected);
        }
        let result = {
            let (_, book) = self.entries.last().unwrap();
            f(book)
        };
        self.trim(Some(source));
        result
    }

    fn retain(&mut self, sources: &[Source]) {
        self.entries.retain(|(source, _)| sources.contains(source));
    }
}

fn closed() -> io::Error {
    io::Error::other("The PDF worker stopped. Retry to reopen the document.")
}

impl Worker {
    fn start(&mut self) -> io::Result<&mpsc::Sender<Job>> {
        if self.sender.is_none() {
            let (send, receive) = mpsc::channel::<Job>();
            thread::Builder::new()
                .name("Obim PDF".into())
                .spawn(move || {
                    let mut books = Books::default();
                    for job in receive {
                        autoreleasepool(|_| {
                            // The native exception boundary in run() handles
                            // PDFKit. Keep an unexpected Rust parser panic
                            // from stranding every queued tab as well.
                            if std::panic::catch_unwind(AssertUnwindSafe(|| job(&mut books)))
                                .is_err()
                            {
                                books.clear();
                            }
                        });
                    }
                    autoreleasepool(|_| drop(books));
                })?;
            self.sender = Some(send);
        }
        Ok(self.sender.as_ref().unwrap())
    }

    pub fn run<T: Send + 'static, F: FnOnce(&Book) -> io::Result<T> + Send + 'static>(
        &mut self,
        source: Source,
        f: F,
    ) -> impl Future<Output = io::Result<T>> + use<T, F> {
        self.run_job(source, None, f)
    }

    /// A job whose first text lookup is `page`. The worker reserves room for
    /// its source snapshot before running only when the page is uncached.
    pub fn run_text<T: Send + 'static, F: FnOnce(&Book) -> io::Result<T> + Send + 'static>(
        &mut self,
        source: Source,
        page: usize,
        f: F,
    ) -> impl Future<Output = io::Result<T>> + use<T, F> {
        self.run_job(source, Some(page), f)
    }

    pub(in crate::standalone::pdf) fn run_job<
        T: Send + 'static,
        F: FnOnce(&Book) -> io::Result<T> + Send + 'static,
    >(
        &mut self,
        source: Source,
        text_page: Option<usize>,
        f: F,
    ) -> impl Future<Output = io::Result<T>> + use<T, F> {
        self.run_with(source, None, text_page, f)
    }

    pub(super) fn run_with<
        T: Send + 'static,
        F: FnOnce(&Book) -> io::Result<T> + Send + 'static,
    >(
        &mut self,
        source: Source,
        password: Option<Password>,
        text_page: Option<usize>,
        f: F,
    ) -> impl Future<Output = io::Result<T>> + use<T, F> {
        // The waiting reader owns the entry until the worker takes it. If
        // the reader closes while this job is queued, its bytes are cleared
        // immediately, even when another document is still rendering.
        let pending = password.map(|p| Arc::new(Mutex::new(Some(p))));
        let delivery = pending.as_ref().map(Arc::downgrade);
        let (send, receive) = async_channel::bounded(1);
        let job: Job = Box::new(move |books| {
            if send.is_closed() {
                return;
            }
            let result = exception::catch(AssertUnwindSafe(|| {
                if send.is_closed() {
                    return Err(closed());
                }
                if let Some(delivery) = delivery {
                    let pending = delivery.upgrade().ok_or_else(closed)?;
                    let password = pending
                        .lock()
                        .map_err(|_| closed())?
                        .take()
                        .ok_or_else(closed)?;
                    books.get_with(source.clone(), Some(password))?;
                }
                books.execute(&source, text_page, |book| {
                    if send.is_closed() {
                        return Err(closed());
                    }
                    f(book)
                })
            }))
            .unwrap_or_else(|_| {
                // A native exception leaves the state of the parser unknown.
                books.clear();
                Err(io::Error::other("PDFKit couldn’t process this document."))
            });
            let _ = send.try_send(result);
        });
        let queued = self
            .start()
            .and_then(|sender| sender.send(job).map_err(|_| closed()));
        if queued.is_err() {
            self.sender = None;
        }
        async move {
            queued?;
            let result = receive.recv().await.map_err(|_| closed())?;
            drop(pending);
            result
        }
    }

    pub fn retain(&mut self, sources: Vec<Source>) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(Box::new(move |books| books.retain(&sources)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::standalone::pdf::{fixture, text::sessions_created};
    use objc2::rc::autoreleasepool;
    use std::fs;

    fn source(dir: &tempfile::TempDir, name: &str, pages: usize) -> Source {
        let path = dir.path().canonicalize().unwrap().join(name);
        fs::write(&path, fixture::document("A clear night", pages, false)).unwrap();
        Source::probe(path.clone(), fs::File::open(&path).unwrap()).unwrap()
    }

    fn snapshot(books: &Books, source: &Source) -> u64 {
        books
            .entries
            .iter()
            .find(|(key, _)| key == source)
            .map(|(_, book)| book.text_snapshot_bytes())
            .unwrap()
    }

    fn has_book(books: &Books, source: &Source) -> bool {
        books.entries.iter().any(|(key, _)| key == source)
    }

    fn read(books: &mut Books, source: &Source, page: usize) -> io::Result<()> {
        books
            .execute(source, Some(page), |book| book.text(page).map(|_| ()))
            .map(|_| ())
    }

    #[test]
    fn snapshot_budget_releases_lru_sessions_and_reuses_cached_pages() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            source(&dir, "A.pdf", 6),
            source(&dir, "B.pdf", 6),
            source(&dir, "C.pdf", 6),
        );
        let s = a.size;
        assert_eq!((b.size, c.size), (s, s));
        autoreleasepool(|_| {
            let before = sessions_created();
            // Room for two source copies plus their snapshots, plus one source
            // copy: A+B fit with sessions, C only fits after an idle release.
            let mut books = Books::with_limits(Limits {
                books: 4,
                bytes: 5 * s,
            });
            read(&mut books, &a, 0).unwrap();
            read(&mut books, &b, 0).unwrap();
            assert_eq!(sessions_created() - before, 2);
            assert_eq!(books.live_bytes(), 4 * s);
            assert_eq!((snapshot(&books, &a), snapshot(&books, &b)), (s, s));

            // Re-reading a cached page in a session that already exists does
            // not release another snapshot.
            read(&mut books, &a, 0).unwrap();
            assert_eq!(sessions_created() - before, 2);
            assert_eq!(snapshot(&books, &b), s);

            // C's uncached text read reserves its snapshot by releasing the
            // least-recently-used idle session (B), not a whole book.
            read(&mut books, &c, 0).unwrap();
            assert_eq!(sessions_created() - before, 3);
            assert_eq!(books.live_bytes(), 5 * s);
            assert_eq!(books.entries.len(), 3);
            assert!(has_book(&books, &a) && has_book(&books, &b) && has_book(&books, &c));
            assert_eq!(
                (
                    snapshot(&books, &a),
                    snapshot(&books, &b),
                    snapshot(&books, &c)
                ),
                (s, 0, s)
            );

            // A cached page on a book whose session was released needs no new
            // session and causes no session churn.
            read(&mut books, &b, 0).unwrap();
            assert_eq!(sessions_created() - before, 3);
            assert_eq!(books.live_bytes(), 5 * s);
            assert_eq!(
                (
                    snapshot(&books, &a),
                    snapshot(&books, &b),
                    snapshot(&books, &c)
                ),
                (s, 0, s)
            );

            // An uncached page reopens B lazily and releases the next LRU
            // session (A), while keeping C's active snapshot.
            read(&mut books, &b, 3).unwrap();
            assert_eq!(sessions_created() - before, 4);
            assert_eq!(books.live_bytes(), 5 * s);
            assert_eq!(
                (
                    snapshot(&books, &a),
                    snapshot(&books, &b),
                    snapshot(&books, &c)
                ),
                (0, s, s)
            );
            assert!(books.entries.len() == 3);
        });
    }

    #[test]
    fn budget_evicts_old_books_only_after_idle_sessions_are_released() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            source(&dir, "A.pdf", 6),
            source(&dir, "B.pdf", 6),
            source(&dir, "C.pdf", 6),
        );
        let s = a.size;
        autoreleasepool(|_| {
            let before = sessions_created();
            let mut books = Books::with_limits(Limits {
                books: 4,
                bytes: 3 * s,
            });
            read(&mut books, &a, 0).unwrap();
            read(&mut books, &b, 0).unwrap();
            assert_eq!(sessions_created() - before, 2);
            assert_eq!(books.live_bytes(), 3 * s);
            assert_eq!((snapshot(&books, &a), snapshot(&books, &b)), (0, s));

            // Admitting C counts B's snapshot and releases it instead of
            // evicting a book.
            assert!(books.get(c.clone()).is_ok());
            assert_eq!(books.entries.len(), 3);
            assert_eq!(
                (
                    snapshot(&books, &a),
                    snapshot(&books, &b),
                    snapshot(&books, &c)
                ),
                (0, 0, 0)
            );

            // A non-text job (no pre-read reservation) that still reads text
            // is still trimmed after completion. With no idle snapshots left,
            // the least-recently-used book (A) is evicted; active C stays.
            books
                .execute(&c, None, |book| book.text(0).map(|_| ()))
                .unwrap();
            assert_eq!(sessions_created() - before, 3);
            assert_eq!(books.live_bytes(), 3 * s);
            assert!(!has_book(&books, &a));
            assert!(has_book(&books, &b) && has_book(&books, &c));
            assert_eq!((snapshot(&books, &b), snapshot(&books, &c)), (0, s));

            // B needs a new session. C is idle, so release C's snapshot to
            // make room and preserve the active B and surviving C book.
            read(&mut books, &b, 3).unwrap();
            assert_eq!(sessions_created() - before, 4);
            assert_eq!(books.live_bytes(), 3 * s);
            assert!(has_book(&books, &b) && has_book(&books, &c));
            assert_eq!((snapshot(&books, &b), snapshot(&books, &c)), (s, 0));
        });
    }

    #[test]
    fn large_active_document_retains_session_and_retain_drops_old_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (source(&dir, "A.pdf", 6), source(&dir, "B.pdf", 6));
        let s = a.size;
        autoreleasepool(|_| {
            let before = sessions_created();
            // A single document larger than half the budget still opens. Its
            // active text session may exceed the snapshot budget while active.
            let mut books = Books::with_limits(Limits {
                books: 4,
                bytes: s + 1,
            });
            read(&mut books, &a, 0).unwrap();
            assert_eq!(books.live_bytes(), 2 * s);
            assert_eq!(snapshot(&books, &a), s);
            read(&mut books, &a, 0).unwrap();
            assert_eq!(sessions_created() - before, 1);
            assert!(has_book(&books, &a));

            // Switching documents still counts the old snapshot and evicts
            // the old book when both source copies cannot fit.
            assert!(books.get(b.clone()).is_ok());
            assert_eq!(books.entries.len(), 1);
            assert!(!has_book(&books, &a) && has_book(&books, &b));
            assert_eq!(books.live_bytes(), s);

            // A source larger than the whole simulated budget is rejected.
            let tiny = books.limits.bytes;
            assert!(
                Books::with_limits(Limits {
                    books: 4,
                    bytes: tiny,
                })
                .get(source(&dir, "Big.pdf", 20))
                .is_err()
            );

            // retain() drops removed books with their snapshots and leaves
            // surviving sessions intact for reuse.
            let (a, b) = (source(&dir, "A2.pdf", 6), source(&dir, "B2.pdf", 6));
            let s = a.size;
            let mut books = Books::with_limits(Limits {
                books: 4,
                bytes: 10 * s,
            });
            let before = sessions_created();
            read(&mut books, &a, 0).unwrap();
            read(&mut books, &b, 0).unwrap();
            assert_eq!(sessions_created() - before, 2);
            books.retain(std::slice::from_ref(&b));
            assert_eq!(books.entries.len(), 1);
            assert!(!has_book(&books, &a) && has_book(&books, &b));
            assert_eq!(books.live_bytes(), 2 * s);
            read(&mut books, &b, 3).unwrap();
            assert_eq!(sessions_created() - before, 2);
            assert_eq!(snapshot(&books, &b), s);
        });
    }
}
