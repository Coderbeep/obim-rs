//! File previews are read-only workspace resources. Keep their source out
//! of the writable note path and never put truncated text into a draft.
#[cfg(feature = "markdown-check")]
pub(super) mod check;
#[cfg(test)]
mod tests;
mod view;
use super::*;
use disk::Stamp;
use explorer::{Folder, Kind};
use obim_native_editor::surface::{PreviewImage, clipboard_image, read_preview_image};
use std::{
    cell::Cell,
    collections::HashMap,
    fs,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    rc::Rc,
};

pub(super) const TEXT_LIMIT: u64 = 10 * 1024 * 1024;
const PREVIEW_BYTES: u64 = 2 * 1024 * 1024;

/// Large previews and discovery of frontmatter keys must agree on the UTF-8
/// boundary. Never supply this truncated source to a writable editor.
pub(super) fn large_text_prefix(file: &fs::File) -> io::Result<String> {
    let mut bytes = vec![0; PREVIEW_BYTES as usize];
    file.take(PREVIEW_BYTES).read_exact(&mut bytes)?;
    // Never show a partial UTF-8 scalar at the truncation boundary.
    if let Err(e) = std::str::from_utf8(&bytes)
        && e.error_len().is_none()
    {
        bytes.truncate(e.valid_up_to());
    }
    String::from_utf8(bytes).map_err(|_| io::Error::other("This file is not encoded as UTF-8."))
}

pub(super) fn plain_text(path: &Path) -> bool {
    obim_native_editor::file_type::FileType::of(path).plain()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Preview {
    Image,
    LargeText,
    Other,
}

pub(super) fn preview_kind(path: &Path, bytes: u64) -> Option<Preview> {
    if canvas::drawing::native(path) {
        return Some(Preview::Image);
    }
    match Kind::file(path) {
        Kind::Pdf => None,
        Kind::Image => Some(Preview::Image),
        kind if kind == Kind::Note || plain_text(path) => {
            (bytes > TEXT_LIMIT).then_some(Preview::LargeText)
        }
        _ => Some(Preview::Other),
    }
}

pub(super) fn check_text_destination(path: &Path) -> io::Result<()> {
    if Kind::file(path) == Kind::Note || plain_text(path) {
        Ok(())
    } else {
        Err(io::Error::other(
            "Choose a Markdown, canvas or plain text filename, such as Note.md, Map.canvas or Note.txt.",
        ))
    }
}

pub(super) fn restore_cost(path: &Path, bytes: u64) -> u64 {
    match preview_kind(path, bytes) {
        Some(Preview::LargeText) => PREVIEW_BYTES,
        Some(_) => 0,
        None => bytes,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Source {
    pub path: PathBuf,
    pub parent: (u64, u64),
    pub stamp: Stamp,
    kind: Preview,
    bytes: u64,
}

fn stale() -> io::Error {
    io::Error::other("The file or its folder has changed. Reopen it from Files.")
}

impl Source {
    pub fn probe(path: PathBuf, meta: &fs::Metadata, kind: Preview) -> io::Result<Self> {
        let dir = fs::symlink_metadata(path.parent().ok_or_else(stale)?)?;
        let source = Self {
            path,
            parent: (dir.dev(), dir.ino()),
            stamp: Stamp::of(meta),
            bytes: meta.len(),
            kind,
        };
        source.validate()?;
        Ok(source)
    }

    fn validate(&self) -> io::Result<()> {
        let dir = fs::symlink_metadata(self.path.parent().ok_or_else(stale)?)?;
        if !dir.is_dir()
            || self.parent != (dir.dev(), dir.ino())
            || self.path.canonicalize()? != self.path
            || Stamp::current(&self.path) != Some(self.stamp)
        {
            return Err(stale());
        }
        Ok(())
    }

    fn open(&self) -> io::Result<fs::File> {
        let parent = self.path.parent().ok_or_else(stale)?;
        let folder = Folder::open(parent)?;
        if folder.path != parent || folder.directory_identity(Path::new(""))? != self.parent {
            return Err(stale());
        }
        let file = folder.regular(Path::new(self.path.file_name().ok_or_else(stale)?))?;
        folder.check()?;
        Ok(file)
    }

    fn load(&self) -> io::Result<(Self, PreviewImage)> {
        let file = self.open()?;
        let next = Self::probe(self.path.clone(), &file.metadata()?, self.kind)?;
        if self.parent != next.parent {
            return Err(stale());
        }
        let svg = obim_native_editor::file_type::is_svg(&self.path);
        let image = if canvas::drawing::native(&self.path) {
            canvas::drawing::read(file)?.0
        } else {
            read_preview_image(file, svg)?
        };
        next.validate()?;
        Ok((next, image))
    }

    pub fn read_prefix(&self, file: fs::File) -> io::Result<String> {
        if self.kind != Preview::LargeText {
            return Ok(String::new());
        }
        let text = large_text_prefix(&file)?;
        self.validate()?;
        Ok(text)
    }

    pub fn relocate(&mut self, path: PathBuf) -> io::Result<()> {
        let meta = fs::symlink_metadata(&path)?;
        if !self.stamp.same_revision(Stamp::of(&meta)) {
            return Err(stale());
        }
        *self = Self::probe(path, &meta, self.kind)?;
        Ok(())
    }

    fn save_copy(&self, target: &Path) -> io::Result<PathBuf> {
        let source = self.open()?;
        self.validate()?;
        if Stamp::of(&source.metadata()?) != self.stamp {
            return Err(stale());
        }
        let folder = Folder::open(target.parent().ok_or_else(stale)?)?;
        let target = folder.path.join(target.file_name().ok_or_else(stale)?);
        if target.extension().map(|e| e.to_ascii_lowercase())
            != self.path.extension().map(|e| e.to_ascii_lowercase())
        {
            return Err(io::Error::other(
                "Keep the original image extension when saving a copy.",
            ));
        }
        let mut temp = tempfile::NamedTempFile::new_in(&folder.path)?;
        if io::copy(&mut source.take(self.bytes.saturating_add(1)), &mut temp)? != self.bytes {
            return Err(stale());
        }
        temp.as_file().sync_all()?;
        self.validate()?;
        folder.check()?;
        temp.persist_noclobber(&target).map_err(|e| e.error)?;
        Ok(target)
    }

    pub fn icon(&self) -> &'static [u8] {
        match self.kind {
            Preview::Image => ui::icons::FILE_IMAGE,
            Preview::Other => ui::icons::FILE,
            Preview::LargeText => ui::icons::FILE_TEXT,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum ImageAction {
    Copy,
    Open,
    Reveal,
    Save,
}

#[derive(Default)]
pub(super) struct Previews {
    images: HashMap<EntityId, Pane>,
}

#[derive(Default)]
struct Pane {
    source: Option<Source>,
    picture: Option<PreviewImage>,
    loading: Option<Task<()>>,
    copy: Option<Task<()>>,
    error: Option<String>,
    message: Option<&'static str>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    view: ui::ImageViewport,
    drag: Option<Point<Pixels>>,
    expanded: bool,
}

impl Pane {
    fn dimensions(&self) -> Size<Pixels> {
        let size = self.picture.as_ref().unwrap().image.size(0);
        gpui::size(px(size.width.0 as f32), px(size.height.0 as f32))
    }

    fn release(&mut self, w: &mut Window) {
        self.loading = None;
        self.copy = None;
        self.expanded = false;
        self.drag = None;
        self.message = None;
        if let Some(image) = self.picture.take() {
            let _ = w.drop_image(image.image);
        }
    }
}

impl AppView {
    // Parked tabs retain their zoom and pan, but release large CPU and GPU
    // allocations. A new read always goes through the original directory.
    pub(super) fn prepare_previews(
        &mut self,
        columns: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let foreground = self.editor.entity_id();
        let visible: Vec<_> = (0..columns)
            .filter(|_| !self.tasks.board_visible())
            .filter_map(|column| {
                let id = self.pane_content(column);
                let source = self.tab_file(id).preview.as_deref()?;
                (source.kind == Preview::Image).then(|| (id, source.clone()))
            })
            .collect();
        let mut panes = std::mem::take(&mut self.media.images);
        panes.retain(|&id, pane| {
            if id != foreground {
                pane.expanded = false;
                pane.drag = None;
            }
            if !visible.iter().any(|(view, _)| *view == id) {
                pane.release(w);
            }
            self.tabs.position(id).is_some()
                && self
                    .tab_file(id)
                    .preview
                    .as_ref()
                    .is_some_and(|p| p.kind == Preview::Image)
        });
        self.media.images = panes;
        for (id, source) in visible {
            let pane = self.media.images.entry(id).or_default();
            if pane.source.as_ref() != Some(&source) {
                pane.release(w);
                pane.source = Some(source.clone());
                pane.error = None;
            }
            if pane.picture.is_none() && pane.loading.is_none() && pane.error.is_none() {
                let request = source.clone();
                let read = cx.background_executor().spawn(async move { source.load() });
                pane.loading = Some(cx.spawn_in(w, async move |app, cx| {
                    let result = read.await;
                    let _ = app.update_in(cx, |app, w, cx| {
                        if app.tabs.position(id).is_none()
                            || app.tab_file(id).preview.as_deref() != Some(&request)
                        {
                            return;
                        }
                        let Some(pane) = app.media.images.get_mut(&id) else {
                            return;
                        };
                        if pane.source.as_ref() != Some(&request) {
                            return;
                        }
                        pane.loading = None;
                        match result {
                            Ok((latest, image)) => {
                                pane.picture = Some(image);
                                if latest != request {
                                    pane.source = Some(latest.clone());
                                    let doc = if id == app.editor.entity_id() {
                                        &mut app.file
                                    } else {
                                        &mut app.tabs.parked.get_mut(&id).unwrap().file
                                    };
                                    doc.preview = Some(Box::new(latest));
                                    app.publish_file(id, w, cx);
                                }
                            }
                            Err(error) => pane.error = Some(error.to_string()),
                        }
                        cx.notify();
                    });
                }));
            }
        }
    }

    pub(super) fn refresh_previews(
        &mut self,
        matches: impl Fn(&Path) -> bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for pane in self.media.images.values_mut() {
            if let Some(source) = &pane.source
                && matches(&source.path)
                && Stamp::current(&source.path) != Some(source.stamp)
            {
                pane.release(w);
                pane.error = None;
                cx.notify();
            }
        }
    }

    pub(super) fn image_ready(&self, id: EntityId) -> bool {
        self.media
            .images
            .get(&id)
            .is_some_and(|pane| pane.picture.is_some())
    }

    pub(super) fn image_action(
        &mut self,
        id: EntityId,
        source: Source,
        action: ImageAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.entity_id() != id
            || self.tasks.shown
            || self.file.preview.as_deref() != Some(&source)
        {
            return;
        }
        // Copy the pixels currently displayed. File actions must still
        // refer to the same file and parent directory as the preview.
        if matches!(action, ImageAction::Copy) {
            self.copy_preview(id, cx);
            return;
        }
        if let Err(error) = source.validate() {
            Self::error("Image changed", &error.to_string(), w, cx);
            return;
        }
        match action {
            ImageAction::Open => cx.open_with_system(&source.path),
            ImageAction::Reveal => cx.reveal_path(&source.path),
            ImageAction::Save => self.save_image_copy(source, w, cx),
            ImageAction::Copy => unreachable!(),
        }
    }

    fn save_image_copy(&mut self, source: Source, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(name) = source.path.file_name().and_then(|n| n.to_str()) else {
            return;
        };
        let id = self.editor.entity_id();
        let dialog = cx.prompt_for_new_path(source.path.parent().unwrap(), Some(name));
        self.busy = true;
        cx.spawn_in(w, async move |app, cx| {
            let result = match dialog.await {
                Ok(Ok(Some(target))) => cx
                    .background_executor()
                    .spawn(async move { source.save_copy(&target) })
                    .await
                    .map(Some),
                Ok(Err(err)) => Err(io::Error::other(err.to_string())),
                _ => Ok(None),
            };
            let _ = app.update_in(cx, |app, w, cx| {
                app.busy = false;
                match result {
                    Ok(Some(path)) => {
                        if app.explorer.root().is_some_and(|r| path.starts_with(r)) {
                            app.rescan(false, w, cx);
                        }
                        if let Some(pane) = app.media.images.get_mut(&id) {
                            pane.message = Some("Image copy saved");
                        }
                    }
                    Ok(None) => {}
                    Err(err) => Self::error("Couldn’t save a copy", &err.to_string(), w, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn copy_preview(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let Some(pane) = self.media.images.get_mut(&id) else {
            return;
        };
        let Some(picture) = pane.picture.clone() else {
            return;
        };
        pane.message = Some("Copying…");
        let encode = cx
            .background_executor()
            .spawn(async move { clipboard_image(&picture.image) });
        pane.copy = Some(cx.spawn(async move |app, cx| {
            let result = encode.await;
            let _ = app.update(cx, |app, cx| {
                if app.editor.entity_id() != id || app.tasks.shown {
                    return;
                }
                let Some(pane) = app.media.images.get_mut(&id) else {
                    return;
                };
                pane.message = Some(if let Some(png) = result {
                    cx.write_to_clipboard(ClipboardItem::new_image(&png));
                    "Image copied"
                } else {
                    "Couldn’t copy image"
                });
                cx.notify();
            });
        }));
        cx.notify();
    }
}
