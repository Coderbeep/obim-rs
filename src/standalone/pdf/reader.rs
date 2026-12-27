//! Per-tab controls and view state. The cache and worker are shared across
//! panes, but no GPUI state or native objects are persisted with a tab.
use super::{
    File, Source, Stamp,
    annotations::Highlight,
    engine::{self, Info, Link, Mark, Raster, Selection},
    layout::{Layout, Position, SidePanel, Size},
    password::{Password, Required},
    worker::Worker,
};
use crate::standalone::{AppView, PlainTextEditor, tabs, ui::HitBox};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

#[cfg(feature = "markdown-check")]
pub(in crate::standalone) mod check;
mod excerpt;
pub(in crate::standalone) use excerpt::Excerpt;
mod highlights;
mod input;
mod markup;
pub(in crate::standalone) use markup::{CommentTarget, RecoveredComment};
mod menu;
use markup::{Picker, Tool};
mod passage;
mod password;
pub(in crate::standalone) use input::Action;
use passage::Passage;
use password::Challenge;
mod preview;
mod view;

const TOOLBAR: f32 = 42.;
const CACHE_BYTES: usize = 112 * 1024 * 1024;

#[derive(Default)]
pub(in crate::standalone) struct Host {
    readers: HashMap<EntityId, Reader>,
    parents: preview::Parents,
    worker: Worker,
    retained: Vec<Source>,
    pages: HashMap<Key, Page>,
    rendering: Option<(Key, Task<()>)>,
    generation: u64,
    failed: HashSet<Key>,
    writing: Option<Source>,
    hover: Option<passage::Hover>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Key {
    stamp: Stamp,
    access: Option<uuid::Uuid>,
    index: usize,
    width: u32,
}

struct Page {
    used: u64,
    image: Arc<RenderImage>,
    bytes: usize,
    links: Vec<Link>,
    highlights: Vec<Highlight>,
}

struct Reader {
    source: Source,
    import_stamp: Option<Stamp>,
    info: Option<Info>,
    loading: Option<Task<()>>,
    layout: Option<Layout>,
    bounds: HitBox,
    pixel_ratio: f32,
    mounted: bool,
    error: Option<String>,
    password: Option<Challenge>,
    outline: bool,
    outline_overlay: bool,
    panel: highlights::Panel,
    options: obim_native_editor::ui::context_menu::MenuTrigger,
    page_field: Option<Entity<PlainTextEditor>>,
    search: Option<Find>,
    selection: Selection,
    passage: Passage,
    picker: Option<Picker>,
    selecting: Option<Task<()>>,
    selection_action: Option<input::AfterSelection>,
    drag: Option<input::Drag>,
}

struct Find {
    field: Entity<PlainTextEditor>,
    _subscription: Subscription,
    query: String,
    matches: Vec<Mark>,
    active: Option<usize>,
    automatic: bool,
    scanning: Option<Task<()>>,
    paused: bool,
}

// Include the field identity as a new picker can start at the same revision.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::standalone) struct CommentDraft {
    pub id: uuid::Uuid,
    field: EntityId,
    revision: obim_native_editor::Revision,
    color: Option<usize>,
}

impl Host {
    // The usual resume probe follows file changes. An import's first
    // load must remain pinned, even across a watcher or password prompt.
    pub(in crate::standalone) fn expect_import(&mut self, id: EntityId, source: Source) {
        let stamp = source.stamp;
        self.readers
            .entry(id)
            .or_insert_with(|| Reader::new(source))
            .import_stamp = Some(stamp);
    }

    pub(in crate::standalone) fn draft(&self, id: EntityId, cx: &App) -> Option<CommentDraft> {
        let picker = self.readers.get(&id)?.picker.as_ref()?;
        let field = picker.field.as_ref()?;
        let input = &field.editor.read(cx).input;
        (input.marked().is_some()
            || picker.color.is_some()
            || input.session.snapshot().text() != &field.saved)
            .then(|| CommentDraft {
                id: field.id,
                field: field.editor.entity_id(),
                revision: input.session.snapshot().revision,
                color: picker.color,
            })
    }

    pub(in crate::standalone) fn discard_comment(&mut self, id: EntityId) {
        if let Some(reader) = self.readers.get_mut(&id) {
            reader.picker = None;
        }
    }
}

impl Reader {
    fn new(source: Source) -> Self {
        Self {
            source,
            import_stamp: None,
            info: None,
            loading: None,
            layout: None,
            bounds: Default::default(),
            pixel_ratio: 1.,
            mounted: false,
            error: None,
            password: None,
            outline: false,
            outline_overlay: false,
            panel: Default::default(),
            options: Default::default(),
            page_field: None,
            search: None,
            selection: Default::default(),
            passage: Default::default(),
            picker: None,
            selecting: None,
            selection_action: None,
            drag: None,
        }
    }

    fn relocate(&mut self, source: Source) {
        // A grouped move can update several independent views. Drop work
        // bound to the old path, but retain each view's controls and edits.
        let unchanged = self.source.access.is_none()
            && self.source.path != source.path
            && self.source.stamp.same_revision(source.stamp);
        self.password = None;
        self.source = source;
        self.loading = None;
        self.mounted = false;
        self.error = None;
        self.panel.invalidate();
        self.passage.cancel();
        self.drag = None;
        self.selecting = None;
        self.selection_action = None;
        if let Some(find) = &mut self.search {
            find.paused |= find.scanning.take().is_some();
        }
        if let Some(p) = &mut self.picker {
            p.preparing = None;
        }
        if !unchanged {
            self.invalidate_picker();
            self.info = None;
            self.layout = None;
            self.selection = Selection::default();
            self.passage = Passage::default();
        }
    }

    fn arrange(&mut self, viewport: Size, position: Position) {
        if let Some(layout) = &mut self.layout
            && layout.viewport == viewport
            && layout.position.zoom == position.zoom
            && layout.position.spread == position.spread
        {
            if layout.position != position {
                layout.reposition(position);
            }
        } else if let Some(info) = &self.info {
            self.layout = Some(Layout::new(&info.pages, viewport, position));
        }
    }

    fn key(&self, layout: &Layout, index: usize) -> Key {
        let size = self.info.as_ref().unwrap().pages[index];
        Key {
            stamp: self.source.stamp,
            access: self.source.access,
            index,
            width: resolution(size, layout.rect(index).w, self.pixel_ratio),
        }
    }

    fn set_sidebar(&mut self, sidebar: Option<SidePanel>) {
        self.outline = sidebar == Some(SidePanel::Outline)
            && self
                .info
                .as_ref()
                .is_some_and(|info| !info.outline.is_empty());
        if sidebar == Some(SidePanel::Highlights) {
            self.panel.open = true;
        } else if self.panel.open {
            self.panel.close();
        }
    }

    fn outline_width(&self, width: f32) -> f32 {
        if self.panel.open && width >= 600. {
            (width * 0.28).clamp(224., 294.)
        } else if self.outline && width >= 520. {
            (width * 0.24).clamp(182., 272.)
        } else {
            0.
        }
    }
}

impl Host {
    pub(in crate::standalone) fn appearance(&self, dark: Option<bool>, cx: &mut App) {
        for r in self.readers.values() {
            for field in r
                .page_field
                .iter()
                .chain(r.search.iter().map(|s| &s.field))
                .chain(r.comment())
            {
                field.update(cx, |field, cx| field.set_dark_mode(dark, cx));
            }
        }
    }

    pub(in crate::standalone) fn in_use(&self) -> bool {
        !self.readers.is_empty()
            || !self.pages.is_empty()
            || self.parents.shown.is_some()
            || !self.retained.is_empty()
    }

    fn page(&self, stamp: Stamp, index: usize, width: u32) -> Option<&Page> {
        self.page_for(Key {
            stamp,
            access: None,
            index,
            width,
        })
    }

    fn page_for(&self, key: Key) -> Option<&Page> {
        self.pages
            .iter()
            .filter(|(k, _)| k.stamp == key.stamp && k.access == key.access && k.index == key.index)
            .min_by_key(|(k, _)| k.width.abs_diff(key.width))
            .map(|(_, page)| page)
    }

    fn adopt(&mut self, key: Key, raster: Raster, w: &mut Window) {
        for reader in self
            .readers
            .values_mut()
            .filter(|r| r.source.stamp == key.stamp && r.source.access == key.access)
        {
            if let Some(info) = &mut reader.info
                && let Some(size) = info.pages.get_mut(key.index)
                && *size != raster.size
            {
                *size = raster.size;
                reader.layout = None;
            }
        }
        let bytes = raster.pixels.len();
        let image = image::RgbaImage::from_raw(raster.width, raster.height, raster.pixels)
            .expect("validated PDF bitmap stride");
        let page = Page {
            image: Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
            used: self.generation,
            bytes,
            links: raster.links,
            highlights: raster.highlights,
        };
        if let Some(old) = self.pages.insert(key, page) {
            let _ = w.drop_image(old.image);
        }
    }

    fn evict(&mut self, live: &HashSet<(Stamp, Option<uuid::Uuid>)>, w: &mut Window) {
        self.failed
            .retain(|key| live.contains(&(key.stamp, key.access)));
        self.pages.retain(|key, page| {
            if live.contains(&(key.stamp, key.access)) {
                return true;
            }
            let _ = w.drop_image(page.image.clone());
            false
        });
        let mut bytes = self.pages.values().map(|p| p.bytes).sum::<usize>();
        while bytes > CACHE_BYTES || self.pages.len() > 32 {
            let Some(key) = self
                .pages
                .iter()
                .filter(|(_, p)| p.used < self.generation)
                .min_by_key(|(_, p)| p.used)
                .map(|(key, _)| *key)
            else {
                break;
            };
            let old = self.pages.remove(&key).unwrap();
            bytes -= old.bytes;
            let _ = w.drop_image(old.image);
        }
    }
}

fn resolution(size: Size, logical: f32, factor: f32) -> u32 {
    // Quantization lets a live split resize reuse slightly larger bitmaps.
    let requested = (logical * factor / 64.).ceil().clamp(1., 64.) as u32 * 64;
    engine::bitmap_dimensions(size, requested).0
}

impl AppView {
    fn pdf_file_mut(&mut self, id: EntityId) -> Option<&mut File> {
        if id == self.editor.entity_id() {
            self.file.pdf.as_deref_mut()
        } else {
            self.tabs.parked.get_mut(&id)?.file.pdf.as_deref_mut()
        }
    }

    fn set_pdf_sidebar(
        &mut self,
        id: EntityId,
        sidebar: Option<SidePanel>,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.pdf_file_mut(id) else {
            return;
        };
        if file.position.sidebar == sidebar {
            return;
        }
        file.position.sidebar = sidebar;
        if let Some(reader) = self.pdf.readers.get_mut(&id) {
            reader.set_sidebar(sidebar);
        }
        self.schedule_workspace(cx);
        cx.notify();
    }

    pub(in crate::standalone) fn prepare_pdfs(
        &mut self,
        columns: &[f32],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let height = f32::from(w.viewport_size().height)
            - f32::from(obim_native_editor::ui::zoom::px(
                self.chrome.footer_height(),
            ))
            - if self.chrome.single() {
                0.
            } else {
                f32::from(obim_native_editor::ui::zoom::px(tabs::HEIGHT))
            }
            - if self.chrome.focused() {
                0.
            } else {
                f32::from(obim_native_editor::ui::zoom::px(
                    tabs::LOCATION_HEIGHT
                        + crate::standalone::chrome::WORKSPACE_INSET
                        + crate::standalone::chrome::bottom_inset(false),
                ))
            }
            - TOOLBAR;
        let mut visible = Vec::new();
        if !self.tasks.board_visible() {
            for (i, &width) in columns.iter().enumerate() {
                let id = self.pane_content(i);
                if let Some(file) = self.tab_file(id).pdf.as_deref() {
                    visible.push((id, width, file.clone()));
                }
            }
        }
        if let Some(hover) = &self.pdf.hover
            && (!columns
                .iter()
                .enumerate()
                .any(|(i, _)| self.pane_content(i) == hover.owner)
                || self.tasks.board_visible()
                || self.tab_file(hover.owner).resource() != hover.note.as_deref())
        {
            self.pdf.hover = None;
        }
        // Keep a parked view's Find field and results. Its pending rendering
        // is cancelled and it doesn't hold a native document open.
        let tabs = &self.tabs;
        let current = self.editor.entity_id();
        self.pdf.readers.retain(|&id, reader| {
            if id != current
                && let Some(prompt) = &reader.password
            {
                prompt.clear(cx);
            }
            if id != current && !tabs.parked.contains_key(&id) {
                return false;
            }
            if id != current {
                reader.passage.confirmation = None;
                if reader.capture_status().is_some() {
                    reader.cancel_capture();
                    reader.passage.notice =
                        Some("Capture cancelled when you left this PDF.".into());
                }
            }
            if !visible.iter().any(|(i, _, _)| *i == id) {
                if reader.mounted {
                    reader.passage.cancel();
                    reader.panel.invalidate();
                }
                reader.release_password(cx);
                reader.mounted = false;
                reader.loading = None;
                reader.selecting = None;
                reader.selection_action = None;
                if let Some(find) = &mut reader.search
                    && find.scanning.take().is_some()
                {
                    find.paused = true;
                }
                reader.drag = None;
                reader.dismiss_picker();
                reader.page_field = None;
            }
            true
        });
        self.pdf.generation += 1;
        let mut sources = Vec::new();
        let mut requests = Vec::new();
        let mut adjacent = Vec::new();
        for (id, width, file) in visible {
            let reader = self
                .pdf
                .readers
                .entry(id)
                .or_insert_with(|| Reader::new(file.source.clone()));
            if !reader.source.matches_file(&file.source) {
                reader.release_password(cx);
                reader.relocate(file.source.clone());
            }
            if !sources.contains(&reader.source) {
                sources.push(reader.source.clone());
            }
            reader.set_sidebar(file.position.sidebar);
            reader.outline_overlay = width < 520.;
            let resumed = !reader.mounted && reader.info.is_some();
            reader.mounted = true;
            if reader.info.is_none() {
                if reader.loading.is_none() && reader.error.is_none() {
                    self.load_pdf(id, w, cx);
                }
                continue;
            }
            let sidebar = reader.outline_width(width);
            // Reserve at most a header and three rows. Use the same height
            // for the raster viewport, pointer coordinates and Find.
            reader.panel.top_height = if reader.panel.open && sidebar == 0. {
                (height * 0.4).clamp(0., 217.)
            } else {
                0.
            };
            let viewport = Size {
                width: (width - sidebar).max(1.),
                height: (height - reader.panel.top_height).max(1.),
            };
            reader.pixel_ratio = w.scale_factor();
            reader.arrange(viewport, file.position);
            let layout = reader.layout.as_ref().unwrap();
            let info = reader.info.as_ref().unwrap();
            let range = layout.visible();
            for index in range.clone() {
                let rect = layout.rect(index);
                if rect.x > viewport.width || rect.x + rect.w < 0. || rect.y + rect.h < 0. {
                    continue;
                }
                let key = reader.key(layout, index);
                if let Some(page) = self.pdf.pages.get_mut(&key) {
                    page.used = self.pdf.generation;
                } else if !self.pdf.failed.contains(&key) {
                    requests.push((
                        index.abs_diff(layout.position.page),
                        key,
                        reader.source.clone(),
                    ));
                }
            }
            // Only speculate on an immediate neighbour. A document jump
            // must never queue the intervening pages.
            for index in [Some(range.end), range.start.checked_sub(1)]
                .into_iter()
                .flatten()
            {
                if index < info.pages.len() {
                    let key = reader.key(layout, index);
                    let (width, height) = engine::bitmap_dimensions(info.pages[index], key.width);
                    adjacent.push((
                        key,
                        reader.source.clone(),
                        width as usize * height as usize * 4,
                    ));
                }
            }
            // The last raster may belong to a previous edition. Probe once
            // on resume or on a new checked link in a visible split.
            let refresh = std::mem::take(&mut reader.passage.probe) || resumed;
            let pending = reader.passage.request.is_some()
                && reader.passage.locating.is_none()
                && (!reader.passage.checking_quote()
                    || (!refresh && reader.loading.is_none() && reader.error.is_none()));
            let highlights = reader.panel.pending();
            if refresh {
                if let Some(automatic) = reader
                    .search
                    .as_ref()
                    .filter(|find| find.paused)
                    .map(|find| find.automatic)
                {
                    self.pdf_search(id, automatic, w, cx);
                }
                self.load_pdf(id, w, cx);
            }
            if pending {
                self.locate_pdf_passage(id, w, cx);
            }
            if highlights {
                self.load_highlights(id, cx);
            }
            self.refresh_citations(id, cx);
        }
        let preview = self.pdf.parents.source().cloned();
        if let Some(source) = &preview {
            if !sources.contains(source) {
                sources.push(source.clone());
            }
            let key = Key {
                stamp: source.stamp,
                access: None,
                index: 0,
                width: 320,
            };
            if let Some(page) = self.pdf.pages.get_mut(&key) {
                page.used = self.pdf.generation;
            } else if !self.pdf.failed.contains(&key) {
                requests.push((0, key, source.clone()));
            }
        }
        if requests.is_empty() {
            let used = self
                .pdf
                .pages
                .values()
                .filter(|p| p.used == self.pdf.generation);
            let mut bytes = used.clone().map(|p| p.bytes).sum::<usize>();
            let mut count = used.count();
            for (key, source, cost) in adjacent {
                if count >= 32 || bytes + cost > CACHE_BYTES || self.pdf.failed.contains(&key) {
                    continue;
                }
                if let Some(page) = self.pdf.pages.get_mut(&key) {
                    if page.used == self.pdf.generation {
                        continue;
                    }
                    page.used = self.pdf.generation;
                } else {
                    requests.push((usize::MAX, key, source));
                }
                bytes += cost;
                count += 1;
            }
        }
        if sources != self.pdf.retained {
            self.pdf.worker.retain(sources.clone());
            self.pdf.retained = sources;
        }
        let live = self
            .pdf
            .readers
            .values()
            .map(|r| (r.source.stamp, r.source.access))
            .chain(preview.map(|p| (p.stamp, None)))
            .collect();
        self.pdf.evict(&live, w);
        if self
            .pdf
            .rendering
            .as_ref()
            .is_some_and(|(key, _)| requests.iter().any(|(_, k, _)| k == key))
        {
            return;
        }
        self.pdf.rendering = None;
        let Some((_, key, source)) = requests
            .into_iter()
            .min_by_key(|(distance, _, _)| *distance)
        else {
            return;
        };
        let job = self
            .pdf
            .worker
            .run(source, move |book| book.render(key.index, key.width));
        let task = cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if app
                    .pdf
                    .rendering
                    .as_ref()
                    .is_none_or(|(expected, _)| *expected != key)
                {
                    return;
                }
                app.pdf.rendering = None;
                match result {
                    Ok(raster) => app.pdf.adopt(key, raster, w),
                    Err(error)
                        if key.access.is_some() && Required::from_error(&error).is_some() =>
                    {
                        // The bounded worker can evict a protected book. Ask
                        // again rather than retaining or replaying a secret.
                        for reader in app
                            .pdf
                            .readers
                            .values_mut()
                            .filter(|r| r.source.access == key.access)
                        {
                            reader.release_password(cx);
                        }
                    }
                    Err(_) => {
                        app.pdf.failed.insert(key);
                    }
                }
                cx.notify();
            });
        });
        self.pdf.rendering = Some((key, task));
    }

    pub(in crate::standalone) fn check_pdfs(
        &mut self,
        matches: impl Fn(&Path) -> bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = self
            .pdf
            .readers
            .iter()
            .filter(|(_, r)| r.mounted && r.loading.is_none() && matches(&r.source.path))
            .map(|(&id, _)| id)
            .collect::<Vec<_>>();
        for id in ids {
            if self.pdf_file_mut(id).is_some() {
                self.load_pdf(id, w, cx);
            }
        }
    }

    fn load_pdf(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        self.open_pdf_with(id, None, w, cx);
    }

    fn open_pdf_with(
        &mut self,
        id: EntityId,
        attempt: Option<(Source, Password)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.pdf_file_mut(id) else {
            return;
        };
        let source = file.source.clone();
        let position = file.position;
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        if !reader.source.matches_file(&source) {
            return;
        }
        if self.pdf.writing.as_ref() == Some(&source) && reader.info.is_some() {
            return;
        }
        let challenge = reader
            .password
            .as_ref()
            .map(|request| request.source.clone());
        let retry = attempt.is_some() || reader.error.is_some() || reader.info.is_none();
        let viewport = reader
            .layout
            .as_ref()
            .map(|l| (l.viewport, reader.pixel_ratio));
        let probe = cx.background_executor().spawn({
            let source = source.clone();
            let import_stamp = reader.import_stamp;
            async move {
                match import_stamp {
                    Some(stamp) if stamp != source.stamp || source.validate().is_err() => Err(
                        std::io::Error::other("The imported PDF changed or is unavailable. Retry to open the current version."),
                    ),
                    Some(_) => Ok(source),
                    None => source.refresh(),
                }
            }
        });
        reader.loading = Some(cx.spawn_in(w, async move |app, cx| {
            let checked = probe.await;
            let identity = checked.as_ref().ok().cloned();
            let result = match checked {
                Ok(new) if new == source && !retry => Ok(None),
                Ok(new) if attempt.is_none() && challenge.as_ref() == Some(&new) => Ok(None),
                Ok(mut new) => {
                    // A file replacement must never receive the password
                    // that the user entered for the previous revision.
                    let password = attempt
                        .filter(|(target, _)| target == &new)
                        .map(|(_, value)| value);
                    if password.is_some() {
                        new.access = Some(uuid::Uuid::new_v4());
                    }
                    let Ok(job) = app.update(cx, |app, _| {
                        app.pdf
                            .worker
                            .run_with(new.clone(), password, None, move |book| {
                                let info = book.describe(position.page)?;
                                // Stage the replacement page before retiring a
                                // working version, including its text geometry.
                                let cover = if let Some((viewport, ratio)) = viewport {
                                    let layout = Layout::new(&info.pages, viewport, position);
                                    let index = layout.position.page;
                                    let width =
                                        resolution(info.pages[index], layout.rect(index).w, ratio);
                                    let key = Key {
                                        stamp: new.stamp,
                                        access: new.access,
                                        index,
                                        width,
                                    };
                                    Some((key, book.render(index, width)?))
                                } else {
                                    None
                                };
                                new.validate()?;
                                Ok((new, info, cover))
                            })
                    }) else {
                        return;
                    };
                    job.await.map(Some)
                }
                Err(error) => Err(error),
            };
            let _ = app.update_in(cx, |app, w, cx| {
                let Some(file) = app.pdf_file_mut(id) else {
                    return;
                };
                if file.source != source {
                    return;
                }
                let changed = match result {
                    Ok(Some((new, info, cover))) => {
                        file.source = new.clone();
                        file.source.access = None;
                        file.position.page = file.position.page.min(info.pages.len() - 1);
                        Some((new, info, cover))
                    }
                    Ok(None) => None,
                    Err(error) => {
                        if let (Some(kind), Some(target)) = (Required::from_error(&error), identity)
                        {
                            app.request_pdf_password(id, target, kind, w, cx);
                        } else if let Some(reader) = app.pdf.readers.get_mut(&id) {
                            reader.loading = None;
                            reader.password = None;
                            reader.error = Some(error.to_string());
                            cx.notify();
                        }
                        return;
                    }
                };
                let Some(reader) = app.pdf.readers.get_mut(&id) else {
                    return;
                };
                reader.loading = None;
                if reader.passage.checking_quote() {
                    cx.notify();
                }
                if let Some((new, info, cover)) = changed {
                    reader.import_stamp = None;
                    if !reader.source.matches_file(&new)
                        || reader
                            .picker
                            .as_ref()
                            .is_some_and(|p| p.page >= info.pages.len())
                    {
                        reader.invalidate_picker();
                        reader.panel.invalidate();
                        reader.passage.replaced();
                    }
                    reader.password = None;
                    reader.source = new;
                    reader.info = Some(info);
                    reader.layout = None;
                    reader.error = None;
                    reader.drag = None;
                    reader.selection = Selection::default();
                    reader.selecting = None;
                    reader.selection_action = None;
                    reader.page_field = None;
                    if reader.search.is_some() {
                        app.pdf_search(id, false, w, cx);
                    }
                    if let Some((key, raster)) = cover {
                        app.pdf.adopt(key, raster, w);
                    }
                    cx.notify();
                }
            });
        }));
    }
}
