//! The Mac host schedules batches, publishes one catalog per generation and
//! shares it with the editor. Search decisions belong to obim-search.
use super::Index;
use crate::standalone::explorer::{Folder, directory::NoteVersion};
use gpui::{App, Priority};
use obim_native_editor::surface::FolderResources;
use obim_search::{FILTER_BUDGET, PropertyIndex};
use std::sync::{
    Arc, OnceLock, Weak,
    atomic::{AtomicBool, Ordering as AtomicOrdering},
};

type Notes = obim_search::Notes<NoteVersion>;
type Worker = obim_search::Indexer<Folder>;
pub(in crate::standalone) type NoteFilter = obim_search::NoteFilter<NoteVersion>;

impl crate::standalone::explorer::Explorer {
    pub(in crate::standalone) fn note_filter(&self, query: Option<&str>) -> NoteFilter {
        NoteFilter::new(self.library.current(), query)
    }
}

// Each generation has a private publication cell. A cancelled worker cannot
// publish into its replacement even if a folder is reopened at the same path.
#[derive(Default)]
pub(in crate::standalone::explorer) struct Library {
    current: Arc<OnceLock<Index>>,
    publishing: Option<async_channel::Receiver<()>>,
    previous: Weak<Notes>,
    cancel: Arc<AtomicBool>,
    #[cfg(feature = "markdown-check")]
    pub(super) content_gate: Option<async_channel::Receiver<()>>,
    #[cfg(all(test, feature = "markdown-check"))]
    pub(in crate::standalone::explorer) sample: Arc<OnceLock<Sample>>,
}

impl Drop for Library {
    fn drop(&mut self) {
        self.cancel.store(true, AtomicOrdering::Relaxed);
    }
}

impl Library {
    pub(super) fn generation(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub(super) fn current(&self) -> Option<&Index> {
        self.current.get()
    }

    pub(in crate::standalone::explorer) fn properties(&self) -> PropertyIndex<'_, NoteVersion> {
        PropertyIndex::new(self.current())
    }

    // Share a directory walk already in progress. Closing the channel wakes
    // every waiter once the names are available, before any body reads.
    pub(super) fn catalog(&self) -> impl Future<Output = Option<Index>> + Send + use<> {
        let current = self.current.clone();
        let publishing = self.publishing.clone();
        async move {
            if current.get().is_none()
                && let Some(publishing) = publishing
            {
                let _ = publishing.recv().await;
            }
            current.get().cloned()
        }
    }

    /// One resolver per complete filename catalog. Building its lookup tables
    /// stays off the interaction path, even if the cached names are ready.
    /// A partial directory walk cannot prove a short wiki name is unique.
    pub(in crate::standalone::explorer) fn resource_index(
        &self,
        folder: Arc<Folder>,
    ) -> impl Future<Output = Option<Arc<dyn FolderResources>>> + Send + use<> {
        let catalog = self.catalog();
        let cancel = self.generation();
        async move {
            let catalog = catalog.await?;
            let active = || !cancel.load(AtomicOrdering::Relaxed);
            if !active() || catalog.warning().is_some() || folder.check().is_err() {
                return None;
            }
            let names = catalog.links(|| !active())?;
            active().then(|| folder.resources_from_index(names))
        }
    }

    pub(in crate::standalone::explorer) fn rebuild(&mut self, folder: Arc<Folder>, cx: &App) {
        // A second refresh can arrive before the first filename walk ends.
        // Reuse its last validated filters without pinning a retired index.
        let previous = self
            .current()
            .and_then(|i| i.notes().cloned())
            .or_else(|| self.previous.upgrade());
        *self = Self::default();
        if let Some(notes) = &previous {
            self.previous = Arc::downgrade(notes);
        }
        let (published, publishing) = async_channel::bounded(1);
        self.publishing = Some(publishing);
        let current = self.current.clone();
        let cancel = self.cancel.clone();
        let executor = cx.background_executor().clone();
        #[cfg(all(test, feature = "markdown-check"))]
        let (sample, start) = (self.sample.clone(), std::time::Instant::now());
        cx.background_executor()
            .spawn_with_priority(Priority::Low, async move {
                let Some((index, mut worker)) =
                    Worker::prepare(folder, previous.as_deref(), cancel, FILTER_BUDGET)
                else {
                    return;
                };
                drop(previous);
                let _ = current.set(index);
                drop(published);
                #[cfg(all(test, feature = "markdown-check"))]
                let mut timing = Sample::begin(start, &worker);
                // Return to the executor between small batches so interactive
                // work can run even on a single background thread.
                while !worker.pending().is_empty() && !worker.cancelled() {
                    worker = executor
                        .spawn_with_priority(Priority::Low, async move {
                            worker.batch();
                            worker
                        })
                        .await;
                    #[cfg(all(test, feature = "markdown-check"))]
                    timing.record(worker.pending().len());
                }
                #[cfg(all(test, feature = "markdown-check"))]
                let _ = sample.set(timing.finish(&worker));
            })
            .detach();
    }
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests;
#[cfg(all(test, feature = "markdown-check"))]
use tests::Sample;
