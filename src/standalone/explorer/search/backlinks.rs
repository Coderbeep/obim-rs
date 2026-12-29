//! Run shared backlink discovery against the current editor generation.
use super::{AppView, Kind};
use gpui::App;
use obim_search::ReferenceTarget;
use std::{path::Path, sync::Arc};

pub(in crate::standalone) use super::references::ReferenceVersion as BacklinkVersion;
pub(in crate::standalone) use obim_search::{Backlink, BacklinkScan};

impl AppView {
    pub(in crate::standalone) fn backlinks(
        &self,
        target: &Path,
        previous: Option<(&BacklinkVersion, &Arc<[Backlink]>)>,
        cx: &App,
    ) -> Option<(
        BacklinkVersion,
        impl Future<Output = Option<BacklinkScan>> + Send + use<>,
    )> {
        let folder = self.explorer.folder.clone()?;
        let path: Arc<Path> = target.strip_prefix(&folder.path).ok()?.into();
        if Kind::file(&path) != Kind::Note {
            return None;
        }
        let parent = self.file.parent_id?;
        let catalog = self.explorer.library.catalog();
        let (version, sources) =
            BacklinkVersion::begin(self, ReferenceTarget::Note(path.clone()), previous, cx);
        Some((version, async move {
            let catalog = catalog.await?;
            if sources.cancelled() {
                return None;
            }
            if folder.directory_identity(path.parent()?).ok()? != parent {
                return None;
            }
            sources.backlinks(folder, &catalog)
        }))
    }
}
