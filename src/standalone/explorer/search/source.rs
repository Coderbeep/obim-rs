//! Adapt the admitted directory to the portable search engine. All actual
//! reads still go through descriptor-relative, no-follow workspace operations.
use crate::standalone::{
    explorer::{Folder, Item, directory::NoteVersion, tasks},
    filename_lowercase, media,
};
use obim_search::{FilenameOrder, MAX_NOTE, Source, Status};
use std::{
    cmp::Ordering,
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::Path,
    sync::LazyLock,
};

#[cfg(test)]
thread_local! {
    // Keep the I/O probe local to the query thread, separate from indexing.
    pub(super) static SOURCE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn read_text(file: &File) -> Option<String> {
    if file.metadata().ok()?.len() > MAX_NOTE {
        return None;
    }
    let mut text = String::new();
    file.take(MAX_NOTE + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= MAX_NOTE && !text.contains('\0')).then_some(text)
}

impl obim_search::NoteVersion for NoteVersion {
    fn size(&self) -> u64 {
        self.size as u64
    }
}

impl Source for Folder {
    type Version = NoteVersion;

    fn root_identity(&self) -> (u64, u64) {
        (self.device(), self.inode())
    }

    fn is_current(&self) -> bool {
        self.check().is_ok()
    }

    fn directory_identity(&self, directory: &Path) -> Option<(u64, u64)> {
        self.directory_identity(directory).ok()
    }

    fn file_id(&self, path: &Path) -> Option<u64> {
        self.file_inode(path)
    }

    fn walk_for_search(
        &self,
        visit: impl FnMut(Item, Option<NoteVersion>) -> bool,
    ) -> io::Result<()> {
        self.walk_for_search(visit)
    }

    fn walk_names(&self, visit: impl FnMut(Item) -> bool) -> io::Result<()> {
        self.walk(visit)
    }

    fn read_note(&self, path: &Path, expected: Option<u64>) -> Option<String> {
        #[cfg(test)]
        SOURCE_READS.set(SOURCE_READS.get() + 1);
        let file = self.regular(path).ok()?;
        if let Some(inode) = expected
            && file.metadata().ok()?.ino() != inode
        {
            return None;
        }
        read_text(&file)
    }

    fn read_version(&self, path: &Path, version: NoteVersion) -> Option<String> {
        let file = self.regular(path).ok()?;
        // A preview can contribute header keys, but never full-text matches,
        // task state, citations or values from a partial document.
        let preview = version.size as u64 > MAX_NOTE;
        let text = if preview {
            use std::os::unix::fs::FileExt;
            let mut first = [0; 3];
            file.read_exact_at(&mut first, 0).ok()?;
            if &first == b"---" {
                media::large_text_prefix(&file).ok()?
            } else {
                String::new()
            }
        } else {
            read_text(&file)?
        };
        version.matches(&file).then_some(text)
    }

    fn saved_status(&self, path: &Path) -> Status {
        tasks::saved(self, path)
    }

    fn filename_lowercase(&self, text: &str) -> String {
        filename_lowercase(text)
    }

    fn compare_paths(&self, a: &Path, b: &Path) -> Ordering {
        static ORDER: LazyLock<FilenameOrder> = LazyLock::new(|| {
            #[cfg(target_os = "macos")]
            {
                let locale = objc2_foundation::NSLocale::currentLocale().localeIdentifier();
                FilenameOrder::new(&locale.to_string())
            }
            #[cfg(not(target_os = "macos"))]
            FilenameOrder::new("en")
        });
        ORDER.compare(a, b)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn search_highlighting_keeps_original_byte_offsets() {
        assert_eq!(
            obim_native_editor::ui::search::ranges("🌌 sky", "sky").as_slice(),
            std::slice::from_ref(&(5..8))
        );
    }
}
