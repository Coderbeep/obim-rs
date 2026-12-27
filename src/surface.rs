// Native input integration follows GPUI's Apache-2.0 input example; see NOTICE.
//! Viewport-shaped native editor. Each entity owns exactly one Session.
use crate::ui::zoom::{self, px};
use crate::{find::FindResults, input::TextInput, ui::context_menu::ContextMenuExt, *};
use accesskit::{ActionData, Node, TextPosition, TextSelection};
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    ops::Range,
    rc::Rc,
    time::Duration,
};
use unicode_segmentation::UnicodeSegmentation;

mod caret;
#[cfg(target_os = "macos")]
mod core_text;
use crate::frontmatter;
mod details;
mod header;
pub use details::EnterDetails;
/// A selection command leaves publication and workspace identity checks to
/// the host. A delayed request cannot adopt the next selection.
pub struct ExtractRequested {
    pub revision: Revision,
    pub selection: Selection,
}
impl EventEmitter<ExtractRequested> for PlainTextEditor {}
mod rich;
mod scrollbar;
use crate::ui::plain;
pub use crate::ui::{ImageViewport, VerticalScrollbar};
pub use rich::images::Staged as StagedAttachments;
pub use rich::{
    FolderMatch, FolderResources, JsonAction, LocalTarget, OpenResource, PdfHover, PreviewImage,
    PrintImage, PrintMath, PrintResources, allowed_sections, clipboard_image, read_preview_image,
    read_thumbnail, render_diagram, web_link,
};

/// Presentation belongs to the mounted editor, independently of the session's text and history.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditorMode {
    Markdown,
    Source,
    PlainText,
}

const HEIGHT: f32 = plain::LINE_HEIGHT;
const CACHE_ENTRIES: usize = 256;
const CACHE_BYTES: usize = 2 * 1024 * 1024;

fn map_selection_set(
    map: &ChangeMap,
    selection: &SelectionSet,
) -> Result<SelectionSet, EditorError> {
    selection.map(|s| {
        Ok(Selection {
            anchor: map.map(s.anchor),
            head: map.map(s.head),
        })
    })
}

#[derive(Default)]
pub struct LayoutCache {
    family: Option<&'static str>,
    entries: VecDeque<(String, Pixels, Rc<ShapedLine>)>,
    bytes: usize,
    generation: u64,
    pub shapes: usize,
    pub hits: usize,
}
impl LayoutCache {
    pub fn retained_entries(&self) -> usize {
        self.entries.len()
    }
    pub fn retained_bytes(&self) -> usize {
        self.bytes
    }
    fn prepare(&mut self) -> bool {
        let generation = zoom::generation();
        if self.generation == generation {
            return false;
        }
        self.generation = generation;
        self.entries.clear();
        self.bytes = 0;
        true
    }
    // Text is fixed for this element; only measurement width can change before prepaint.
    fn measure(
        &mut self,
        text: &str,
        width: Pixels,
        system: &WindowTextSystem,
        measured: &mut Option<Rc<ShapedLine>>,
    ) -> Rc<ShapedLine> {
        if self.prepare() {
            *measured = None;
        }
        if let Some(line) = measured.as_ref().filter(|line| line.width == width) {
            return line.clone();
        }
        let line = self.shape(text, width, system);
        *measured = Some(line.clone());
        line
    }
    fn shape(&mut self, text: &str, width: Pixels, _system: &WindowTextSystem) -> Rc<ShapedLine> {
        self.prepare();
        if let Some((_, _, line)) = self
            .entries
            .iter()
            .find(|(key, w, _)| key == text && *w == width)
        {
            self.hits += 1;
            return line.clone();
        }
        let line = Rc::new(ShapedLine::new(
            text,
            width,
            self.family.unwrap_or(plain::FONT),
        ));
        self.shapes += 1;
        // shortcut: a single very long paragraph is shaped as one item; sub-line virtualization is a later measured optimization.
        if text.len() <= CACHE_BYTES {
            while self.entries.len() >= CACHE_ENTRIES || self.bytes + text.len() > CACHE_BYTES {
                if let Some((old, _, _)) = self.entries.pop_front() {
                    self.bytes -= old.len();
                } else {
                    break;
                }
            }
            self.bytes += text.len();
            self.entries
                .push_back((text.to_owned(), width, line.clone()));
        }
        line
    }
}
// Retain paragraph context for Unicode wrapping; realize only visible/caret rows.
struct ShapedLine {
    family: &'static str,
    layout: core_text::CoreLayout,
    width: Pixels,
    painted: RefCell<BTreeMap<usize, Rc<PaintedRow>>>,
}
struct PaintedRow {
    native: Rc<core_text::NativeRow>,
    glyphs: Vec<(FontId, core_text::NativeGlyph, bool)>,
}
impl ShapedLine {
    fn new(text: &str, width: Pixels, family: &'static str) -> Self {
        let base_width = zoom::base(width).max(1.);
        Self {
            family,
            layout: core_text::CoreLayout::uniform(text, base_width as f64, family)
                .expect("native paragraph layout"),
            width,
            painted: RefCell::new(BTreeMap::new()),
        }
    }
    fn size(&self, _: Pixels) -> Size<Pixels> {
        size(self.width, px(HEIGHT) * self.layout.rows().len())
    }
    fn row_index(&self, at: usize, affinity: Affinity) -> usize {
        let ranges = self.layout.rows();
        let i =
            ranges.partition_point(|r| r.end < at || (r.end == at && affinity == Affinity::Right));
        i.min(ranges.len() - 1)
    }
    fn position(&self, at: usize, affinity: Affinity) -> Option<Point<Pixels>> {
        if at > self.layout.rows().last()?.end {
            return None;
        }
        let i = self.row_index(at, affinity);
        let row = self.layout.row(i);
        Some(point(
            px(row.offset(at, affinity == Affinity::Left) as f32),
            px(HEIGHT) * i,
        ))
    }
    fn hit(&self, p: Point<Pixels>) -> TextPoint {
        let row = (zoom::base(p.y) / HEIGHT).floor().max(0.) as usize;
        let row = row.min(self.layout.rows().len() - 1);
        let (at, trailing) = self.layout.row(row).hit(zoom::base(p.x) as f64);
        TextPoint::new(
            at,
            if at == self.layout.rows()[row].start {
                Affinity::Right
            } else if at == self.layout.rows()[row].end || trailing {
                Affinity::Left
            } else {
                Affinity::Right
            },
        )
    }
    fn realize(&self, index: usize, system: &WindowTextSystem) -> Rc<PaintedRow> {
        if let Some(row) = self.painted.borrow().get(&index) {
            return row.clone();
        }
        let native = self.layout.row(index);
        let text = self.layout.row_text(index);
        let mut glyphs = Vec::new();
        if !text.is_empty() {
            // GPUI's UTF-8 CFString constructor strips a leading BOM; keep it non-leading in this font-ID probe.
            let probe = if text.starts_with('\u{feff}') {
                format!(" {text}")
            } else {
                text.to_owned()
            };
            let len = probe.len();
            let line = system
                .shape_text(
                    probe.clone().into(),
                    px(plain::FONT_SIZE),
                    &[TextRun {
                        len,
                        font: font(self.family),
                        color: rgb(plain::INK).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                    None,
                )
                .expect("native row raster fonts")
                .remove(0);
            let candidates: Vec<_> = line
                .runs()
                .iter()
                .flat_map(|run| run.glyphs.iter().map(move |g| (run.font_id, g)))
                .collect();
            let native_glyphs = native.glyphs();
            let mut fonts = BTreeMap::new();
            let primary =
                ::core_text::font::new_from_name(self.family, f64::from(plain::FONT_SIZE))
                    .expect("plain text font")
                    .postscript_name();
            fonts.insert(primary, system.resolve_font(&font(self.family)));
            if native_glyphs
                .iter()
                .any(|g| !fonts.contains_key(&g.font_postscript))
            {
                // Match font IDs in identical isolated contexts; paragraph joining can change glyph IDs.
                let reference =
                    core_text::CoreLayout::uniform(&probe, f32::MAX as f64, self.family)
                        .expect("native raster-font probe");
                assert_eq!(reference.rows().len(), 1, "font probe unexpectedly wrapped");
                for glyph in reference.row(0).glyphs() {
                    if let Some((font, _)) = candidates
                        .iter()
                        .find(|(_, g)| g.index == glyph.source && g.id.0 == glyph.id)
                        && let Some(old) = fonts.insert(glyph.font_postscript.clone(), *font)
                    {
                        assert_eq!(old, *font, "inconsistent native raster font mapping");
                    }
                }
            }
            for glyph in native_glyphs {
                let font = *fonts.get(&glyph.font_postscript).unwrap_or_else(|| {
                    panic!("no verified GPUI raster font for {}", glyph.font_postscript)
                });
                let emoji = glyph.font_postscript.contains("Emoji");
                glyphs.push((font, glyph, emoji));
            }
        }
        let row = Rc::new(PaintedRow { native, glyphs });
        let mut cache = self.painted.borrow_mut();
        if cache.len() >= 128 {
            cache.clear();
        }
        cache.insert(index, row.clone());
        row
    }
    fn paint(&self, origin: Point<Pixels>, window: &mut Window) {
        let mask = window.content_mask().bounds;
        // Include one ink-overhang row, without scanning glyphs above or below the viewport.
        let first =
            ((zoom::base(mask.top() - origin.y) / HEIGHT).floor() as isize - 1).max(0) as usize;
        let end = ((zoom::base(mask.bottom() - origin.y) / HEIGHT)
            .ceil()
            .max(0.) as usize
            + 1)
        .min(self.layout.rows().len());
        for index in first..end {
            let row = self.realize(index, window.text_system());
            let baseline = (HEIGHT - row.native.ascent() as f32 - row.native.descent() as f32) / 2.
                + row.native.ascent() as f32;
            for (font, glyph, emoji) in &row.glyphs {
                let p = origin
                    + point(
                        px(glyph.x as f32),
                        px(HEIGHT) * index + px(baseline - glyph.y as f32),
                    );
                if *emoji {
                    window
                        .paint_emoji(p, *font, GlyphId(glyph.id), px(plain::FONT_SIZE))
                        .expect("paint source emoji");
                } else {
                    window
                        .paint_glyph(
                            p,
                            *font,
                            GlyphId(glyph.id),
                            px(plain::FONT_SIZE),
                            rgb(plain::INK).into(),
                        )
                        .expect("paint source glyph");
                }
            }
        }
    }
}
fn wraps(line: &ShapedLine) -> Vec<usize> {
    line.layout.rows().iter().skip(1).map(|r| r.start).collect()
}
fn position(line: &ShapedLine, at: usize, affinity: Affinity) -> Option<Point<Pixels>> {
    line.position(at, affinity)
}
#[derive(Clone)]
struct RowGeometry {
    start: usize,
    len: usize,
    bounds: Bounds<Pixels>,
    line: Rc<ShapedLine>,
}
impl RowGeometry {
    fn position(&self, point: TextPoint) -> Option<Point<Pixels>> {
        let local = point.offset.0.checked_sub(self.start)?;
        if local > self.len {
            return None;
        }
        position(&self.line, local, point.affinity).map(|p| self.bounds.origin + p)
    }
    fn hit(&self, p: Point<Pixels>) -> TextPoint {
        let hit = self.line.hit(p - self.bounds.origin);
        TextPoint::new(self.start + hit.offset.0, hit.affinity)
    }
}
enum Content {
    Plain(RowGeometry),
    Rich(Rc<rich::RichRow>),
    Query(Box<rich::FindLine>),
}
struct VisibleRow {
    bounds: Bounds<Pixels>,
    content: Content,
}
impl VisibleRow {
    fn position(&self, point: TextPoint) -> Option<Point<Pixels>> {
        match &self.content {
            Content::Plain(row) => row.position(point),
            Content::Query(row) => row.position(point).map(|p| self.bounds.origin + p),
            Content::Rich(row) => row.position(point).map(|p| self.bounds.origin + p),
        }
    }
    fn hit(&self, p: Point<Pixels>) -> TextPoint {
        match &self.content {
            Content::Plain(row) => row.hit(p),
            Content::Query(row) => row.hit(p - self.bounds.origin),
            Content::Rich(row) => row.hit(p - self.bounds.origin),
        }
    }
}

#[derive(Default)]
struct Viewport {
    rows: BTreeMap<usize, VisibleRow>,
    bounds: Option<Bounds<Pixels>>,
    file_target: Option<Hitbox>,
    reveal: Option<TextPoint>,
}
impl Viewport {
    fn position(&self, point: TextPoint) -> Option<Point<Pixels>> {
        self.rows.values().find_map(|row| row.position(point))
    }
    fn hit(&self, p: Point<Pixels>) -> TextPoint {
        self.rows
            .values()
            .min_by(|a, b| {
                let distance = |row: &VisibleRow| {
                    if p.y < row.bounds.top() {
                        f32::from(row.bounds.top() - p.y)
                    } else if p.y >= row.bounds.bottom() {
                        f32::from(p.y - row.bounds.bottom()) + 0.001
                    } else {
                        0.
                    }
                };
                distance(a).total_cmp(&distance(b))
            })
            .map_or(TextPoint::new(0, Affinity::Right), |row| row.hit(p))
    }
}
struct LineElement {
    index: usize,
    start: usize,
    text: String,
    cache: Rc<RefCell<LayoutCache>>,
    viewport: Rc<RefCell<Viewport>>,
    selection: SelectionSet,
    matches: Vec<Range<usize>>,
    show_caret: bool,
}
impl IntoElement for LineElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for LineElement {
    type RequestLayoutState = Rc<RefCell<Option<Rc<ShapedLine>>>>;
    type PrepaintState = RowGeometry;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let measured = Rc::new(RefCell::new(None));
        let measuring = measured.clone();
        let text = self.text.clone();
        let cache = self.cache.clone();
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        (
            window.request_measured_layout(style, move |known, available, w, _| {
                let width = known.width.unwrap_or_else(|| match available.width {
                    AvailableSpace::Definite(w) => w,
                    _ => px(800.),
                });
                let line = cache.borrow_mut().measure(
                    &text,
                    width,
                    w.text_system(),
                    &mut measuring.borrow_mut(),
                );
                size(width, line.size(px(HEIGHT)).height.max(px(HEIGHT)))
            }),
            measured,
        )
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        measured: &mut Self::RequestLayoutState,
        window: &mut Window,
        _: &mut App,
    ) -> RowGeometry {
        let line = self.cache.borrow_mut().measure(
            &self.text,
            bounds.size.width,
            window.text_system(),
            &mut measured.borrow_mut(),
        );
        let row = RowGeometry {
            start: self.start,
            len: self.text.len(),
            bounds,
            line,
        };
        let mut viewport = self.viewport.borrow_mut();
        if let Some(head) = viewport.reveal
            && let Some(p) = row.position(head)
        {
            window.request_autoscroll(Bounds::new(p, size(px(2.), px(HEIGHT))));
            viewport.reveal = None;
        }
        row
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        row: &mut RowGeometry,
        window: &mut Window,
        _cx: &mut App,
    ) {
        // List can roll back prepaint during autoscroll; publish only the committed paint geometry.
        self.viewport.borrow_mut().rows.insert(
            self.index,
            VisibleRow {
                bounds: row.bounds,
                content: Content::Plain(row.clone()),
            },
        );
        for (range, color) in self
            .matches
            .iter()
            .map(|r| (r.clone(), rgba(plain::SEARCH_RGBA)))
            .chain(
                self.selection
                    .touching(&(self.start..self.start + self.text.len()))
                    .iter()
                    .map(|s| (s.bytes(), rgba(plain::SELECTION_RGBA))),
            )
        {
            if range.start >= self.start + self.text.len() || range.end <= self.start {
                continue;
            }
            let local =
                range.start.saturating_sub(self.start)..range.end.saturating_sub(self.start);
            let mask = window.content_mask().bounds;
            let first = ((zoom::base(mask.top() - row.bounds.top()) / HEIGHT).floor() as isize - 1)
                .max(0) as usize;
            let end = ((zoom::base(mask.bottom() - row.bounds.top()) / HEIGHT)
                .ceil()
                .max(0.) as usize
                + 1)
            .min(row.line.layout.rows().len());
            for index in first..end {
                let native = row.line.layout.row(index);
                if local.start >= native.range.end || local.end <= native.range.start {
                    continue;
                }
                for (a, b) in native.selection(local.clone()) {
                    window.paint_quad(fill(
                        Bounds::new(
                            row.bounds.origin + point(px(a as f32), px(HEIGHT) * index),
                            size(px((b - a) as f32), px(HEIGHT)),
                        ),
                        color,
                    ));
                }
            }
        }
        row.line.paint(row.bounds.origin, window);

        if self.show_caret {
            for s in self
                .selection
                .touching(&(self.start..self.start + self.text.len()))
            {
                if s.is_empty()
                    && let Some(p) = row.position(s.head)
                {
                    caret::paint(
                        window,
                        p,
                        HEIGHT,
                        plain::FONT_SIZE,
                        s.head == self.selection.primary().head,
                        false,
                    );
                }
            }
        }
    }
}

#[derive(Clone)]
enum LineField {
    Find(WeakEntity<PlainTextEditor>),
    Name {
        dark: Option<bool>,
        label: &'static str,
        placeholder: &'static str,
        style: SingleLineStyle,
        assist: Option<Rc<crate::input::FieldAssist>>,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum SingleLineStyle {
    Field,
    Search,
    Title { size: f32, height: f32 },
}

/// Optional key hints for hosts with customizable keyboard shortcuts.
/// Keys are the editor's original menu commands, e.g. "cmd-b".
#[derive(Default)]
pub struct EditorShortcutLabels(pub std::collections::BTreeMap<String, SharedString>);
impl Global for EditorShortcutLabels {}

pub struct PlainTextEditor {
    pub input: TextInput,
    focus: FocusHandle,
    blink: Option<Entity<caret::Blink>>,
    list: ListState,
    header: Option<header::Header>,
    scrollbar: ui::ScrollbarMonitor,
    viewport: Rc<RefCell<Viewport>>,
    pub cache: Rc<RefCell<LayoutCache>>,
    reveal: bool,
    reveal_target: Option<TextPoint>,
    preferred_x: Option<Pixels>,
    column_goals: BTreeMap<usize, Pixels>,
    additive_drag: Option<(SelectionSet, TextPoint)>,
    notified: Option<(Revision, Selection)>,
    error: String,
    drag_point: Option<Point<Pixels>>,
    autoscroll: Option<Task<()>>,
    drag_task: std::rc::Weak<()>,
    blur: Subscription,
    ax_node: Rc<RefCell<Option<(accesskit::NodeId, Revision)>>>,
    zoom_generation: u64,
    find_open: bool,
    host_handles_escape: bool,
    host_handles_files: bool,
    host_extracts_selection: bool,
    query: Option<Entity<PlainTextEditor>>,
    query_subscription: Option<Subscription>,
    field: Option<LineField>,
    find: Rc<FindResults>,
    find_over_limit: bool,
    find_prefix: usize,
    comparison: bool,
    managed_frontmatter: bool,
    details_visible: bool,
    properties: Option<(String, frontmatter::Parsed)>,
    source_editing: bool,
    selection_before_yaml: Option<SelectionSet>,
    history_selection: Option<SelectionSet>,
    _focus_subscription: Subscription,
    markdown: Option<rich::State>,
    text_menu: Option<rich::EditorMenu>,
}
impl Focusable for PlainTextEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PlainTextEditor {
    pub fn new(session: Session, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let blur = cx.on_blur(&focus, window, |s, _, cx| {
            s.blink = None;
            s.stop_drag();
            if !s.input.held() {
                s.input.session.close_history_group();
            }
            cx.notify();
        });
        let focus_subscription = cx.on_focus(&focus, window, |s, _, cx| {
            if s.sync_frontmatter() {
                s.reveal = true;
            }
            cx.notify();
        });
        cx.observe_window_activation(window, |s, w, cx| {
            if !w.is_window_active() {
                s.blink = None;
                s.stop_drag();
                s.leave_drop(cx);
                cx.notify();
            } else if s.focus.is_focused(w) {
                cx.notify();
            }
        })
        .detach();
        let lines = session.snapshot().text().len_lines();
        Self {
            input: TextInput::new(session),
            focus,
            blink: None,
            // The pinned GPUI uniform-height hint allocates a temporary whole-list vector.
            list: ListState::new(lines, ListAlignment::Top, px(52.)),
            header: None,
            scrollbar: ui::ScrollbarMonitor::default(),
            viewport: Rc::new(RefCell::new(Viewport::default())),
            cache: Rc::new(RefCell::new(LayoutCache::default())),
            reveal: false,
            reveal_target: None,
            preferred_x: None,
            column_goals: BTreeMap::new(),
            additive_drag: None,
            notified: None,
            error: String::new(),
            drag_point: None,
            autoscroll: None,
            drag_task: std::rc::Weak::new(),
            blur,
            ax_node: Rc::new(RefCell::new(None)),
            zoom_generation: zoom::generation(),
            find_open: false,
            host_handles_escape: false,
            host_handles_files: false,
            host_extracts_selection: false,
            query: None,
            query_subscription: None,
            field: None,
            find: Rc::default(),
            find_over_limit: false,
            find_prefix: 0,
            comparison: false,
            managed_frontmatter: false,
            details_visible: false,
            properties: None,
            source_editing: true,
            selection_before_yaml: None,
            history_selection: None,
            _focus_subscription: focus_subscription,
            markdown: None,
            text_menu: None,
        }
    }
    /// A comparison pane is permanently locked, with no warning or
    /// Markdown previews covering the text under review.
    pub fn comparison(
        mut session: Session,
        dark: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let _ = session.set_read_only(true);
        let mut editor = Self::markdown(session, None, window, cx);
        editor.comparison = true;
        editor.set_mode(EditorMode::PlainText, cx);
        editor.set_dark_mode(dark, cx);
        editor
    }

    pub fn properties(&self) -> Option<&frontmatter::Parsed> {
        self.properties.as_ref().map(|(_, parsed)| parsed)
    }
    fn sync_frontmatter(&mut self) -> bool {
        let snapshot = self.input.session.snapshot();
        if !self.managed_frontmatter && self.input.session.protected_prefix() == 0 {
            return false;
        }
        if self.managed_frontmatter && !rich::preview_large(&snapshot) {
            let header = frontmatter::header(snapshot.text());
            if self
                .properties
                .as_ref()
                .is_none_or(|(old, _)| *old != header)
            {
                let parsed = frontmatter::parse(&header);
                self.properties = Some((header, parsed));
            }
        } else {
            self.properties = None;
        }
        let status = self
            .properties()
            .map_or(frontmatter::Status::None, |p| p.status.clone());
        if matches!(status, frontmatter::Status::None) {
            self.source_editing = !self.managed_frontmatter;
            self.selection_before_yaml = None;
        }
        let hidden = self.managed_frontmatter
            && !self.source_editing
            && self
                .markdown
                .as_ref()
                .is_some_and(|state| state.mode == EditorMode::Markdown)
            && !rich::preview_large(&snapshot)
            && status.hidden_envelope().is_some();
        let prefix = if hidden {
            status
                .hidden_envelope()
                .map_or(0, |envelope| envelope.range.end)
        } else {
            0
        };
        let previous_prefix = self.input.session.protected_prefix();
        let previous_hidden = self
            .markdown
            .as_ref()
            .is_some_and(|state| state.hidden_frontmatter);
        if let Some(state) = self.markdown.as_mut() {
            state.set_hidden_frontmatter(hidden, &self.list);
        }
        self.input.session.set_protected_prefix(prefix);
        let selection = self.input.session.selections().clone();
        let needs_clamp = selection
            .ranges()
            .iter()
            .any(|s| s.anchor.offset.0 < prefix || s.head.offset.0 < prefix);
        if needs_clamp {
            let _ = self.input.session.select_many(snapshot.revision, selection);
        }
        needs_clamp || hidden != previous_hidden || prefix != previous_prefix
    }
    /// Host-controlled opt-in for hiding safe managed frontmatter in the
    /// live Markdown preview. Unmanaged editors keep source visible.
    pub fn set_managed_frontmatter(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.managed_frontmatter != enabled {
            self.managed_frontmatter = enabled;
            self.source_editing = !enabled;
            self.selection_before_yaml = None;
        }
        self.sync_frontmatter();
        cx.notify();
    }
    /// Toggle between editing the YAML envelope and its rendered/hidden form.
    pub fn set_frontmatter_source(&mut self, editing: bool, cx: &mut Context<Self>) {
        let snapshot = self.input.session.snapshot();
        let source = snapshot.text().to_string();
        let status = frontmatter::inspect(&source);
        let envelope = status.envelope().cloned();
        if editing {
            let Some(envelope) = envelope else {
                self.sync_frontmatter();
                cx.notify();
                return;
            };
            if self.selection_before_yaml.is_none() {
                self.selection_before_yaml = Some(self.input.session.selections().clone());
            }
            self.source_editing = true;
            self.sync_frontmatter();
            let result = self.input.session.select(
                snapshot.revision,
                Selection::caret(envelope.body_range.start),
            );
            self.preferred_x = None;
            self.finish(result, cx);
            self.sync_frontmatter();
            cx.notify();
        } else {
            if !self.source_editing || matches!(status, frontmatter::Status::None) {
                self.sync_frontmatter();
                cx.notify();
                return;
            }
            let hidden_state = matches!(
                &status,
                frontmatter::Status::Valid {
                    envelope,
                    managed: true,
                } if self.input.session.selection().start() < envelope.range.end
            );
            let saved = self.selection_before_yaml.take();
            self.source_editing = false;
            if hidden_state && let Some(saved) = saved {
                let _ = self.input.session.select_many(snapshot.revision, saved);
            }
            self.sync_frontmatter();
            self.preferred_x = None;
            self.reveal = true;
            cx.notify();
        }
    }
    pub fn frontmatter_source(&self) -> bool {
        self.source_editing
    }
    /// Replace the whole document only when the caller's source is current.
    /// The minimal single edit shares normal history, selection mapping, and
    /// invalidation/notification with host edits.
    pub fn apply_frontmatter_edit(
        &mut self,
        expected_source: &str,
        updated_source: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.input.held()
            || self.input.session.is_read_only()
            || self.input.session.is_disposed()
        {
            return false;
        }
        let before = self.input.session.snapshot();
        if before.text() != expected_source || expected_source == updated_source {
            return false;
        }
        let a = expected_source.as_bytes();
        let b = updated_source.as_bytes();
        let limit = a.len().min(b.len());
        let mut prefix = 0;
        while prefix < limit && a[prefix] == b[prefix] {
            prefix += 1;
        }
        while prefix > 0
            && (!expected_source.is_char_boundary(prefix)
                || !updated_source.is_char_boundary(prefix))
        {
            prefix -= 1;
        }
        let mut suffix = 0;
        let mut ai = expected_source[prefix..].chars().rev();
        let mut bi = updated_source[prefix..].chars().rev();
        loop {
            match (ai.next(), bi.next()) {
                (Some(left), Some(right)) if left == right => suffix += left.len_utf8(),
                _ => break,
            }
        }
        let range = prefix..expected_source.len() - suffix;
        let insert = updated_source[prefix..updated_source.len() - suffix].to_owned();
        let after_end = range.start + insert.len();
        let change = ChangedRange {
            before: ByteOffset(range.start)..ByteOffset(range.end),
            after: ByteOffset(range.start)..ByteOffset(after_end),
        };
        let map = |offset: usize| {
            ChangeMap::map_batch(
                TextPoint::new(offset, Affinity::Right),
                std::slice::from_ref(&change),
            )
            .offset
            .0
        };
        let Ok(selection_after) = self.input.session.selections().map(|s| {
            Ok(Selection {
                anchor: TextPoint::new(map(s.anchor.offset.0), s.anchor.affinity),
                head: TextPoint::new(map(s.head.offset.0), s.head.affinity),
            })
        }) else {
            return false;
        };
        let Ok(commit) = self.input.session.apply_many(Transaction {
            expected_revision: before.revision,
            edits: vec![Edit::new(range, insert)],
            selection_after,
            origin: Origin::Host,
            history_group: HistoryGroup::Isolated,
        }) else {
            return false;
        };
        let changed = commit.before_revision != commit.after_revision;
        if changed {
            self.changed(before, Ok(Some(commit)), cx);
        }
        changed
    }
    /// Reuse the find field's single-line layout, native text services and
    /// history. The surrounding host handles Return and Escape.
    pub fn name_field(
        text: &str,
        dark: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::single_line(text, "Name", "Name", dark, window, cx)
    }

    /// Editable form field with its own native text services and history.
    pub fn single_line(
        text: &str,
        label: &'static str,
        placeholder: &'static str,
        dark: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut session = Session::new("item-name".into(), text);
        let _ = session.select(Revision(0), Selection::range(0, text.len()));
        let mut editor = Self::new(session, window, cx);
        editor.field = Some(LineField::Name {
            dark,
            label,
            placeholder,
            style: SingleLineStyle::Field,
            assist: None,
        });
        editor
    }

    /// Transform committed single-line insertions, including paste. The
    /// candidate value and the returned caret use UTF-8 byte coordinates.
    /// Deletions, live IME candidates and history replay bypass this hook.
    pub fn with_field_assist(
        mut self,
        format: impl Fn(&str, usize) -> (String, usize) + 'static,
    ) -> Self {
        if let Some(LineField::Name { assist, .. }) = &mut self.field {
            *assist = Some(Rc::new(format));
        }
        self
    }

    /// Filename input embedded in a Markdown heading. It keeps the same
    /// text services, selection handling and isolated Undo as a name field.
    pub fn note_title_field(
        text: &str,
        dark: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::single_line(text, "Note title", "", dark, window, cx).with_line_style(
            SingleLineStyle::Title {
                size: 24.,
                height: 34.,
            },
        )
    }

    /// A literal, wrapping source editor with its own selection and Undo.
    /// The enclosing sheet owns navigation, file gestures and submission.
    pub fn template_source_field(
        text: &str,
        dark: Option<bool>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = Session::new("template-source".into(), text);
        let mut editor = Self::markdown(session, None, w, cx);
        editor.markdown.as_mut().unwrap().source_field = true;
        editor.set_mode(EditorMode::PlainText, cx);
        editor.set_dark_mode(dark, cx);
        editor.set_host_handles_files(true);
        editor
    }

    fn is_source_field(&self) -> bool {
        self.markdown.as_ref().is_some_and(|s| s.source_field)
    }

    /// The note name starts empty so the template can supply the default.
    pub fn template_title_field(
        dark: Option<bool>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::single_line("", "Note name", "Note name", dark, w, cx).with_line_style(
            SingleLineStyle::Title {
                size: 26.,
                height: 38.,
            },
        )
    }

    pub fn search_field(
        placeholder: &'static str,
        dark: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::single_line("", placeholder, placeholder, dark, window, cx)
            .with_line_style(SingleLineStyle::Search)
    }

    fn with_line_style(mut self, new_style: SingleLineStyle) -> Self {
        if let Some(LineField::Name { style, .. }) = &mut self.field {
            *style = new_style;
        }
        self
    }

    /// Device-local reading position in source lines. This is separate from
    /// the selections, which may be well outside the visible viewport.
    pub fn scroll_position(&self) -> (usize, f32) {
        let top = self.list.logical_scroll_top();
        (top.item_ix, zoom::base(top.offset_in_item))
    }

    /// Apply a saved position before the first frame of a restored editor.
    pub fn restore_scroll_position(&mut self, line: usize, offset: f32) {
        let last = self
            .input
            .session
            .snapshot()
            .text()
            .len_lines()
            .saturating_sub(1);
        let offset = if offset.is_finite() {
            offset.clamp(0., 4096.)
        } else {
            0.
        };
        self.list.scroll_to(ListOffset {
            item_ix: line.min(last),
            offset_in_item: px(offset),
        });
        self.reveal = false;
        self.reveal_target = None;
    }

    pub fn has_focus(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// Allow a host dialog to leave Escape to the active editor overlay.
    pub fn find_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.find_open
            && (self.has_focus(window)
                || self
                    .query
                    .as_ref()
                    .is_some_and(|q| q.read(cx).has_focus(window)))
    }

    /// Apply a sibling's changes without revealing this view's caret or
    /// enrolling a remote edit in its local history.
    pub fn receive_view_change(
        &mut self,
        change: &ViewChange,
        attachments: StagedAttachments,
        cx: &mut Context<Self>,
    ) -> Result<(), EditorError> {
        let before = self.input.session.snapshot();
        let (line, offset) = self.scroll_position();
        let byte = before
            .text()
            .line_to_byte(line.min(before.text().len_lines() - 1));
        let commit = self.input.session.receive_view_change(change)?;
        let mapped = commit.change_map.map(TextPoint::new(byte, Affinity::Right));
        let top = self
            .input
            .session
            .snapshot()
            .text()
            .byte_to_line(mapped.offset.0);
        self.input.commit_composition();
        self.stop_drag();
        self.set_staged_attachments(attachments);
        self.changed(before, Ok(Some(commit)), cx);
        self.restore_scroll_position(top, offset);
        Ok(())
    }

    pub fn repair_links(
        &mut self,
        revision: Revision,
        edits: Vec<Edit>,
        cx: &mut Context<Self>,
    ) -> Result<(), EditorError> {
        self.apply_host_batch(revision, edits, HistoryGroup::Isolated, cx)
    }

    /// Apply one revision-checked structured edit. Embedded controls may
    /// continue a group while publishing each change to saves and peers.
    pub fn apply_host_batch(
        &mut self,
        revision: Revision,
        edits: Vec<Edit>,
        group: HistoryGroup,
        cx: &mut Context<Self>,
    ) -> Result<(), EditorError> {
        if edits.is_empty() {
            return Ok(());
        }
        if self.input.marked().is_some() {
            return Err(EditorError::StaleRevision);
        }
        let before = self.input.session.snapshot();
        let commit = match group {
            HistoryGroup::Isolated => self.input.session.apply_host_edits(revision, edits)?,
            _ => self
                .input
                .session
                .apply_host_group(revision, edits, group)?,
        };
        self.changed(before, Ok(Some(commit)), cx);
        Ok(())
    }

    /// Let an enclosing view handle otherwise unused Escape presses.
    pub fn set_host_handles_escape(&mut self, enabled: bool) {
        self.host_handles_escape = enabled;
    }

    /// An embedded editor without an attachment store delegates file
    /// gestures to the enclosing document instead of staging orphan links.
    pub fn set_host_handles_files(&mut self, enabled: bool) {
        self.host_handles_files = enabled;
    }

    /// The host opts a saved workspace note into extraction independently
    /// of the lazy resource index. A first link needs no existing links.
    pub fn set_host_extracts_selection(&mut self, enabled: bool) {
        self.host_extracts_selection = enabled;
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }
    fn stop_drag(&mut self) {
        self.scrollbar.release();
        self.text_menu = None;
        if let Some(state) = self.markdown.as_mut() {
            state.interaction.clear();
        }
        self.input.dragging = false;
        self.additive_drag = None;
        self.drag_point = None;
        self.autoscroll = None;
    }
    fn finish<T>(&mut self, result: Result<T, EditorError>, cx: &mut Context<Self>) {
        self.text_menu = None;
        self.reveal_target = None;
        self.column_goals.clear();
        if let Some(state) = &mut self.markdown {
            state.interaction.clear();
            state.cells = None;
            state.set_edge(None, &self.list);
        }
        self.error = result
            .err()
            .filter(|e| *e != EditorError::ReadOnly || self.markdown.is_none())
            .map(|e| e.to_string())
            .unwrap_or_default();
        self.reveal = true;
        cx.notify();
    }
    fn changed(
        &mut self,
        before: Snapshot,
        result: Result<Option<Commit>, EditorError>,
        cx: &mut Context<Self>,
    ) {
        let history = self.history_selection.take();
        if let Ok(Some(commit)) = &result
            && commit.before_revision != commit.after_revision
        {
            let after = self.input.session.snapshot();
            if let Some(state) = self.markdown.as_mut() {
                state.map_folds(&before, commit, &after);
            }
            if commit.changed_ranges.len() == 1 && !commit.changed_ranges[0].is_empty() {
                let ranges = &commit.changed_ranges[0];
                let first = ranges.first().unwrap();
                let last = ranges.last().unwrap();
                let start = before.text().byte_to_line(first.before.start.0);
                let old_end = before.text().byte_to_line(last.before.end.0) + 1;
                let new_end = after.text().byte_to_line(last.after.end.0) + 1;
                if old_end == new_end {
                    self.list.remeasure_items(start..new_end);
                } else {
                    self.replace_lines(start..old_end, new_end - start);
                }
            } else if before.text().len_lines() != after.text().len_lines() {
                self.replace_lines(0..before.text().len_lines(), after.text().len_lines());
            } else {
                self.list.remeasure();
            }
            if let Some(state) = self.markdown.as_mut() {
                state.map_imports(&before, commit, &after, &self.list);
            }
            if history.is_some() && commit.origin != Origin::Host && !self.source_editing {
                let status = frontmatter::inspect(&after.text().to_string());
                if let frontmatter::Status::Valid {
                    envelope,
                    managed: true,
                } = status
                {
                    let head = self.input.session.selection().head.offset.0;
                    if head >= envelope.body_range.start && head < envelope.range.end {
                        self.source_editing = true;
                    }
                }
            }
            if self.source_editing {
                let source = self
                    .selection_before_yaml
                    .clone()
                    .or_else(|| history.clone());
                if let Some(source) = source
                    && let Ok(mapped) = map_selection_set(&commit.change_map, &source)
                {
                    self.selection_before_yaml = Some(mapped);
                }
            } else {
                self.selection_before_yaml = None;
            }
            self.sync_frontmatter();
        }
        self.preferred_x = None;
        self.finish(result, cx);
    }
    fn replace(&mut self, range: Option<Range<usize>>, text: &str, cx: &mut Context<Self>) {
        let before = self.input.session.snapshot();
        let assist = match &self.field {
            Some(LineField::Name { assist, .. }) => assist.as_deref(),
            _ => None,
        };
        let r = self.input.replace_assisted(range, text, assist).map(Some);
        self.changed(before, r, cx);
    }
    /// Apply one host command in the live history. The caller supplies source
    /// coordinates from the expected revision. Preserve directional selections
    /// and notify the same fold, image and layout owners as a typed change.
    pub fn apply_host_edit(
        &mut self,
        expected_revision: Revision,
        edit: Edit,
        cx: &mut Context<Self>,
    ) -> Result<(), EditorError> {
        if self.input.held() {
            return Err(EditorError::StaleRevision);
        }
        let before = self.input.session.snapshot();
        let start = edit.range.start;
        let change = ChangedRange {
            before: edit.range.clone(),
            after: start
                ..ByteOffset(
                    start
                        .0
                        .checked_add(edit.insert.len())
                        .ok_or(EditorError::Overflow)?,
                ),
        };
        let map = |p| ChangeMap::map_batch(p, std::slice::from_ref(&change));
        let selection_after = self.input.session.selections().map(|s| {
            Ok(Selection {
                anchor: map(s.anchor),
                head: map(s.head),
            })
        })?;
        let commit = self.input.session.apply_many(Transaction {
            expected_revision,
            edits: vec![edit],
            selection_after,
            origin: Origin::Host,
            history_group: HistoryGroup::Isolated,
        })?;
        self.changed(before, Ok(Some(commit)), cx);
        Ok(())
    }

    fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_drag();
        if self.find_open {
            self.close_find(window, cx);
            return;
        }
        if self.query.is_none() {
            let owner = cx.weak_entity();
            let query = cx.new(|cx| {
                let mut query = Self::new(Session::new("find-query".into(), ""), window, cx);
                query.field = Some(LineField::Find(owner));
                query
            });
            self.query_subscription = Some(cx.observe(&query, |_, _, cx| cx.notify()));
            self.query = Some(query);
        }
        let selected = self
            .input
            .session
            .snapshot()
            .text()
            .byte_slice(self.input.range())
            .to_string();
        let seed =
            (!selected.is_empty() && selected.encode_utf16().count() <= 100).then_some(selected);
        self.find_open = true;
        self.query.as_ref().unwrap().update(cx, |q, cx| {
            if let Some(seed) = seed {
                let length = q.input.session.snapshot().text().len_utf16_cu();
                q.replace(Some(0..length), &seed, cx);
            }
            let len = q.input.session.snapshot().len_bytes();
            let _ = q.input.session.select(
                q.input.session.snapshot().revision,
                Selection::range(0, len),
            );
            q.focus(window, cx);
            cx.notify();
        });
        cx.notify();
    }
    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = false;
        self.find = Rc::default();
        self.find_over_limit = false;
        self.find_prefix = 0;
        self.focus(window, cx);
        cx.notify();
    }
    fn update_find(&mut self, cx: &App) {
        let Some(query) = self.query.as_ref().map(|q| &q.read(cx).input) else {
            return;
        };
        if query.marked().is_some() {
            return;
        }
        self.find_over_limit = query.session.snapshot().text().len_utf16_cu() > 4096;
        let needle = if self.find_over_limit {
            String::new()
        } else {
            query.text()
        };
        let snapshot = self.input.session.snapshot();
        let prefix = self.input.session.protected_prefix();
        if self.find_prefix != prefix || !self.find.current(&snapshot, &needle) {
            let mut find = FindResults::default();
            find.update(&snapshot, &needle);
            if prefix > 0 {
                find.ranges.retain(|range| range.start >= prefix);
            }
            self.find = Rc::new(find);
            self.find_prefix = prefix;
        }
    }
    fn find_next(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.update_find(cx);
        if self
            .query
            .as_ref()
            .is_some_and(|q| q.read(cx).input.marked().is_some())
        {
            return;
        }
        let next = self.find.step(self.input.range(), backwards);
        if !self.find_open {
            self.find = Rc::default();
            self.find_prefix = 0;
        }
        if let Some(range) = next {
            self.input.commit_composition();
            let r = self.input.session.select(
                self.input.session.snapshot().revision,
                Selection::range(range.start, range.end),
            );
            self.finish(r, cx);
            if self.find_open
                && let Some(query) = &self.query
                && query.read(cx).focus.is_focused(window)
            {
                query.update(cx, |q, cx| {
                    let snapshot = q.input.session.snapshot();
                    let _ = q
                        .input
                        .session
                        .select(snapshot.revision, Selection::range(0, snapshot.len_bytes()));
                    cx.notify();
                });
            }
        }
    }
    fn pointer(&mut self, p: Point<Pixels>, extend: bool, cx: &mut Context<Self>) {
        let hit = self.viewport.borrow().hit(p);
        let r = if let Some((base, anchor)) = &self.additive_drag {
            let set = if anchor.offset == hit.offset {
                base.toggle(*anchor)
            } else {
                base.add(
                    Selection {
                        anchor: *anchor,
                        head: hit,
                    },
                    true,
                )
            };
            self.input
                .session
                .select_many(self.input.session.snapshot().revision, set)
        } else {
            if extend && self.drag_cells(hit, cx) {
                return;
            }
            self.input.select_point(hit, extend)
        };
        self.preferred_x = None;
        self.finish(r, cx);
        if self.input.dragging {
            self.reveal = false;
        }
    }
    fn begin_drag(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.modifiers.control {
            // Control-click belongs to the context menu, not a selection drag.
            return;
        }
        self.focus(window, cx);
        if self.finish_cell_ime(None, cx) {
            // Previous geometry belongs to the marked projection.
            cx.stop_propagation();
            return;
        }
        if self.markdown_click(e, cx) {
            if self.gripping() {
                self.start_autoscroll(e.position, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        self.additive_drag =
            (self.markdown.is_some() && e.modifiers.platform && !self.input.held()).then(|| {
                (
                    self.input.session.selections().clone(),
                    self.viewport.borrow().hit(e.position),
                )
            });
        self.pointer(e.position, e.modifiers.shift, cx);
        self.input.dragging = true;
        self.start_autoscroll(e.position, window, cx);
    }
    fn start_autoscroll(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag_point = Some(position);
        let token = Rc::new(());
        self.drag_task = Rc::downgrade(&token);
        self.autoscroll = Some(cx.spawn_in(window, async move |this, cx| {
            let _task_lifetime = token;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let keep = this
                    .update_in(cx, |s, window, cx| {
                        if !s.focus.is_focused(window) {
                            s.stop_drag();
                            return false;
                        }
                        if !s.input.dragging && !s.gripping() {
                            return false;
                        }
                        if s.gripping() {
                            s.scroll_grip(cx);
                            return true;
                        }
                        let bounds = s.viewport.borrow().bounds;
                        if let (Some(p), Some(bounds)) = (s.drag_point, bounds) {
                            if s.pan_selection(p, cx) {
                                s.pointer(p, true, cx);
                            }
                            let delta = if p.y < bounds.top() {
                                -px(HEIGHT)
                            } else if p.y > bounds.bottom() {
                                px(HEIGHT)
                            } else {
                                px(0.)
                            };
                            if delta != px(0.) {
                                if s.input.dragging {
                                    s.pointer(p, true, cx);
                                }
                                s.list.scroll_by(delta);
                                cx.notify();
                            }
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }
    fn visual_move(
        &mut self,
        down: bool,
        extend: bool,
        plain_arrow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rich_vertical(down, extend, plain_arrow, window, cx) {
            return;
        }
        let snapshot = self.input.session.snapshot();
        let head = self.input.session.selection().head;
        let index = snapshot.text().byte_to_line(head.offset.0);
        let viewport = self.viewport.borrow();
        let width = viewport.bounds.map_or(px(800.), |b| b.size.width);
        let left = viewport.bounds.map_or(px(0.), |b| b.left());
        drop(viewport);
        let build = |index| {
            let raw = snapshot.text().line(index).to_string();
            let text = raw.trim_end_matches(['\r', '\n']);
            let line = self
                .cache
                .borrow_mut()
                .shape(text, width, window.text_system());
            RowGeometry {
                start: snapshot.text().line_to_byte(index),
                len: text.len(),
                bounds: Bounds::new(point(left, px(0.)), line.size(px(HEIGHT))),
                line,
            }
        };
        let row = build(index);
        let p = row.position(head).unwrap_or(row.bounds.origin);
        let x = *self.preferred_x.get_or_insert(p.x);
        let row_count = row.line.layout.rows().len();
        let visual_row = (zoom::base(p.y) / HEIGHT).round() as usize;
        let target = if down && visual_row + 1 < row_count {
            row.hit(point(x, p.y + px(HEIGHT * 1.5)))
        } else if !down && visual_row > 0 {
            row.hit(point(x, p.y - px(HEIGHT * 0.5)))
        } else if down && index + 1 < snapshot.text().len_lines() {
            build(index + 1).hit(point(x, px(HEIGHT / 2.)))
        } else if !down && index > 0 {
            let previous = build(index - 1);
            previous.hit(point(x, previous.bounds.bottom() - px(HEIGHT / 2.)))
        } else {
            TextPoint::new(if down { snapshot.len_bytes() } else { 0 }, Affinity::Right)
        };
        let result = self.input.select_point(target, extend);
        self.finish(result, cx);
    }
    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if std::env::args().any(|a| a == "--input-trace") {
            eprintln!(
                "INPUT key={:?} marked={:?} selection={:?}",
                e.keystroke,
                self.input.marked(),
                self.input.range()
            );
        }
        let k = &e.keystroke;
        let key = k.key.as_str();
        let m = k.modifiers;
        if key == "escape" && self.hovering_files() && cx.stop_active_drag(window) {
            self.leave_drop(cx);
            cx.stop_propagation();
            return;
        }
        // The text service owns the caret and candidate selection while
        // composing. Escape cancels the mark and read-only cancels then locks.
        if (self.markdown.is_some() || self.field.is_some())
            && self.input.marked().is_some()
            && key != "escape"
            && !(m.platform && m.control && key == "r")
        {
            return;
        }
        if self.overlay_key(e, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.is_json()
            && self.has_focus(window)
            && m.shift
            && m.alt
            && !m.control
            && !m.platform
            && matches!(key, "f" | "m")
        {
            self.json_action(
                if key == "f" {
                    JsonAction::Format
                } else {
                    JsonAction::Minify
                },
                window,
                cx,
            );
            cx.stop_propagation();
            return;
        }
        if self.is_source_field() {
            if m.platform && matches!(key, "f" | "g" | "r") {
                cx.stop_propagation();
                return;
            }
            // Escape still cancels native composition and an open context menu.
            if !self.input.held()
                && (matches!(key, "escape" | "tab")
                    || (key == "enter" && (m.platform || m.alt || m.control)))
            {
                return;
            }
        }
        let naming = matches!(self.field, Some(LineField::Name { .. }));
        if naming && self.input.marked().is_none() {
            if matches!(
                self.field,
                Some(LineField::Name {
                    style: SingleLineStyle::Search,
                    ..
                })
            ) && matches!(key, "up" | "down" | "home" | "end" | "pageup" | "pagedown")
            {
                return;
            }
            if matches!(key, "escape" | "enter" | "tab") {
                return;
            }
            if m.platform && matches!(key, "f" | "g" | "r") {
                cx.stop_propagation();
                return;
            }
        }
        let find_key = key == "f3" || (m.platform && key == "g");
        if let Some(LineField::Find(owner)) = self.field.clone()
            && self.input.marked().is_none()
            && (key == "enter" || find_key || key == "escape" || (m.platform && key == "f"))
        {
            let next = key == "enter" || find_key;
            // The owner reads this query entity; release its event-handler lease first.
            window.defer(cx, move |window, cx| {
                let _ = owner.update(cx, |s, cx| {
                    if next {
                        s.find_next(m.shift, window, cx);
                    } else {
                        s.close_find(window, cx);
                    }
                });
            });
            cx.stop_propagation();
            return;
        }
        let before = self.input.session.snapshot();
        if !naming
            && (self.control_key(e, cx)
                || self.multiple_key(e, window, cx)
                || self.paste_key(e, cx)
                || self.grid_key(e, cx)
                || self.editing_key(e, window, cx)
                || self.markdown_key(e, cx))
        {
            cx.stop_propagation();
            return;
        }
        if find_key && self.query.is_some() {
            self.find_next(m.shift, window, cx);
        } else if m.platform && key == "f" {
            self.toggle_find(window, cx);
        } else if key == "escape" {
            if self.find_open {
                self.close_find(window, cx);
            } else if self.input.held() || !self.host_handles_escape {
                let r = self.input.cancel_composition();
                self.changed(before, r, cx);
            } else {
                // Leave an unused Escape to the host after Find, previews,
                // selections and text services have had first refusal.
                return;
            }
        } else if (m.platform || m.control) && key == "a" {
            let _ = self.input.select(0, false);
            let r = self.input.select(before.len_bytes(), true);
            self.finish(r, cx);
        } else if m.platform && ["c", "x", "v"].contains(&key) {
            if key == "c" || (key == "x" && !self.input.session.is_read_only()) {
                let text = before.text().byte_slice(self.input.range()).to_string();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                if key == "x" {
                    self.replace(None, "", cx);
                }
            } else if key == "v"
                && let Some(text) = cx.read_from_clipboard().and_then(|i| i.text())
            {
                self.replace(None, &text, cx);
            }
        } else if m.platform && key == "z" {
            self.input.commit_composition();
            self.history_selection = Some(self.input.session.selections().clone());
            let r = if m.shift {
                self.input.session.redo()
            } else {
                self.input.session.undo()
            };
            self.changed(before, r, cx);
        } else if m.platform && m.control && key == "r" && !self.comparison {
            // Locking the note doesn't move the caret. Preserve the reader's
            // viewport unless an edit (including IME cancellation) needs it.
            let reveal = self.reveal || self.input.marked().is_some();
            let r = self.input.cancel_composition();
            self.changed(before, r, cx);
            let r = self
                .input
                .session
                .set_read_only(!self.input.session.is_read_only());
            self.finish(r, cx);
            self.reveal = reveal;
        } else if key == "enter" {
            self.replace(None, "\n", cx);
        } else if key == "backspace" || key == "delete" {
            let r = self.input.delete(key == "delete").map(Some);
            self.changed(before, r, cx);
        } else if key == "up" || key == "down" {
            if m.platform {
                let r = self
                    .input
                    .select(if key == "down" { before.len_bytes() } else { 0 }, m.shift);
                self.preferred_x = None;
                self.finish(r, cx);
            } else {
                self.visual_move(key == "down", m.shift, !m.alt && !m.control, window, cx);
            }
        } else if ["left", "right", "home", "end"].contains(&key) {
            let right = key == "right" || key == "end";
            let at = self.input.session.selection().head.offset.0;
            let r = if m.platform || key == "home" || key == "end" {
                let line = before.text().byte_to_line(at);
                let start = before.text().line_to_byte(line);
                let text = before.text().line(line).to_string();
                let target = if self.field.is_some()
                    || m.control
                    || ((key == "home" || key == "end") && m.platform)
                {
                    TextPoint::new(if right { before.len_bytes() } else { 0 }, Affinity::Right)
                } else if let Some(target) =
                    self.rich_edge(self.input.session.selection().head, right)
                {
                    target
                } else {
                    let text = text.trim_end_matches(['\r', '\n']);
                    let width = self
                        .viewport
                        .borrow()
                        .bounds
                        .map_or(px(800.), |b| b.size.width);
                    let shaped = self
                        .cache
                        .borrow_mut()
                        .shape(text, width, window.text_system());
                    let head = self.input.session.selection().head;
                    let local = position(&shaped, at - start, head.affinity).unwrap_or_default();
                    let edge = shaped.hit(point(
                        if right { px(1e30) } else { px(-1e30) },
                        local.y + px(HEIGHT / 2.),
                    ));
                    TextPoint::new(start + edge.offset.0, edge.affinity)
                };
                self.input.select_point(target, m.shift)
            } else if m.alt {
                let line = before.text().byte_to_line(at);
                let start = before.text().line_to_byte(line);
                let text = before.text().line(line).to_string();
                let target = if right {
                    text.split_word_bound_indices()
                        .map(|(i, s)| start + i + s.len())
                        .find(|i| *i > at)
                        .unwrap_or_else(|| (at + 1).min(before.len_bytes()))
                } else {
                    text.split_word_bound_indices()
                        .map(|(i, _)| start + i)
                        .rfind(|i| *i < at)
                        .unwrap_or(at.saturating_sub(1))
                };
                self.input.select(target, m.shift)
            } else {
                self.input.move_horizontal(right, m.shift)
            };
            self.preferred_x = None;
            self.finish(r, cx);
        } else {
            return;
        }
        cx.stop_propagation();
    }
}
impl EntityInputHandler for PlainTextEditor {
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.input.session.snapshot().text().len_utf16_cu())
    }
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        !self.input.session.is_read_only()
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = self.input.from_utf16(range).and_then(|r| {
            self.input.commit_composition();
            self.input.session.select(
                self.input.session.snapshot().revision,
                Selection::range(r.start, r.end),
            )
        });
        self.finish(r, cx);
    }
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.input.from_utf16(range).ok()?;
        *actual = self.input.to_utf16(bytes.clone()).ok();
        Some(
            self.input
                .session
                .snapshot()
                .text()
                .byte_slice(bytes)
                .to_string(),
        )
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let s = self.input.session.selection();
        Some(UTF16Selection {
            range: self.input.to_utf16(self.input.range()).ok()?,
            reversed: s.head.offset < s.anchor.offset,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.input.to_utf16(self.input.marked()?).ok()
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if std::env::args().any(|a| a == "--input-trace") {
            eprintln!(
                "INPUT unmark marked={:?} selection={:?}",
                self.input.marked(),
                self.input.range()
            );
        }
        if !self.finish_cell_ime(None, cx) {
            self.input.commit_composition();
            cx.notify();
        }
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::env::args().any(|a| a == "--input-trace") {
            eprintln!(
                "INPUT replace range={range:?} text={text:?} marked={:?}",
                self.input.marked()
            );
        }
        if self.finish_cell_ime(Some((range.clone(), text)), cx) {
            return;
        }
        if range.is_none() && self.markdown_input(text, cx) {
            return;
        }
        self.replace(range, text, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::env::args().any(|a| a == "--input-trace") {
            eprintln!(
                "INPUT mark range={range:?} text={text:?} selected={selected:?} marked={:?}",
                self.input.marked()
            );
        }
        self.mark_text(range, text, selected, cx);
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let bytes = self.input.from_utf16(range).ok()?;
        let head = self.input.session.selection().head;
        let affinity = if bytes.is_empty() && head.offset.0 == bytes.start {
            head.affinity
        } else {
            Affinity::Right
        };
        let viewport = self.viewport.borrow();
        if bytes.is_empty() {
            return viewport
                .caret_bounds(TextPoint::new(bytes.start, affinity), window.scale_factor());
        }
        let start = viewport.position(TextPoint::new(bytes.start, affinity))?;
        let end = viewport
            .position(TextPoint::new(bytes.end, Affinity::Left))
            .unwrap_or(start);
        Some(Bounds::new(
            start,
            size(
                if start.y == end.y {
                    (end.x - start.x).abs().max(px(2.))
                } else {
                    px(2.)
                },
                px(HEIGHT),
            ),
        ))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.viewport.borrow().hit(point).offset.0;
        self.input.to_utf16(at..at).ok().map(|r| r.start)
    }
}
impl Render for PlainTextEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.poll_imports(cx);
        self.check_json(cx);
        self.ensure_resource_scan(cx);
        let zoom_generation = zoom::generation();
        if self.zoom_generation != zoom_generation {
            self.zoom_generation = zoom_generation;
            self.preferred_x = None;
            self.column_goals.clear();
            self.list.remeasure();
        }
        // Retain subscriptions for this mounted view's lifetime.
        let _ = &self.blur;
        if self.find_open {
            self.update_find(cx);
        }
        let snapshot = self.input.session.snapshot();
        let selection = self.input.session.selection();
        let selected = self.input.session.selections().clone();
        let head = self.reveal_target.take().unwrap_or(selection.head);
        let focus = self.focus.clone();
        let entity = cx.entity();
        let reveal = self.reveal && self.field.is_none();
        if reveal
            && let Some(state) = self.markdown.as_mut()
            && let Some(viewport) = self.viewport.borrow().bounds
        {
            state.reveal_column(&snapshot, head, viewport.size.width, &self.list);
        }
        let markdown = self.markdown.as_mut().and_then(|state| {
            state.validate_picker(
                &self.input,
                self.focus.is_focused(window),
                &self.viewport.borrow(),
            );
            state.set_search(&self.find, &self.list);
            state.frame(&self.input, &self.list, window)
        });
        self.publish_hover(cx);
        {
            let mut viewport = self.viewport.borrow_mut();
            if reveal {
                let line = snapshot.text().byte_to_line(head.offset.0);
                if !viewport.rows.contains_key(&line) {
                    let offset = if let Some(frame) = &markdown
                        && let Some(bounds) = viewport.bounds
                    {
                        frame.reveal_offscreen(head, bounds, self.list.logical_scroll_top())
                    } else {
                        None
                    };
                    self.list.scroll_to(offset.unwrap_or(ListOffset {
                        item_ix: line,
                        offset_in_item: px(0.),
                    }));
                }
            }
            viewport.rows.clear();
            viewport.reveal = self.reveal.then_some(head);
        }
        let show_caret = self.show_caret(snapshot.revision, markdown.as_ref(), window, cx);
        self.reveal = false;
        let cache = self.cache.clone();
        let viewport = self.viewport.clone();
        let matches = self.find.clone();
        let row_snapshot = snapshot.clone();
        let weak_editor = cx.weak_entity();
        let header = self.header.clone();
        let rows = list(self.list.clone(), move |index, w, cx| {
            let start = row_snapshot.text().line_to_byte(index);
            let raw = row_snapshot.text().line(index).to_string();
            let text = raw.trim_end_matches(['\r', '\n']).to_owned();
            let end = start + text.len();
            let matches = matches.intersecting(start..end).to_vec();
            let line = if let Some(frame) = &markdown {
                rich::RichElement {
                    owner: weak_editor.clone(),
                    frame: frame.clone(),
                    index,
                    viewport: viewport.clone(),
                    matches,
                    show_caret,
                }
                .into_any_element()
            } else {
                LineElement {
                    index,
                    start,
                    text,
                    cache: cache.clone(),
                    viewport: viewport.clone(),
                    selection: selected.clone(),
                    matches,
                    show_caret,
                }
                .into_any_element()
            };
            if index == 0
                && let Some(header) = &header
            {
                header.prepend(line, w, cx)
            } else {
                line
            }
        })
        .size_full();
        let rows = if self.field.is_some() {
            self.query_line(window, cx, show_caret)
        } else {
            rows.into_any_element()
        };
        let overlay_entity = entity.clone();
        let paint_entity = entity.clone();
        let overlay = canvas(
            move |bounds, w, cx| {
                overlay_entity.update(cx, |s, _| {
                    let mut view = s.viewport.borrow_mut();
                    view.bounds = Some(bounds);
                    view.file_target = s
                        .markdown
                        .as_ref()
                        .map(|_| w.insert_hitbox(bounds, HitboxBehavior::Normal));
                })
            },
            move |bounds, _, window, cx| {
                let s = paint_entity.read(cx);
                s.paint_grip(window);
                if cx.has_active_drag() {
                    s.paint_drop(window);
                }
                let focus = s.focus.clone();
                let current = (
                    s.input.session.snapshot().revision,
                    s.input.session.selection(),
                );
                let previous = s.notified;
                window.handle_input(
                    &focus,
                    ElementInputHandler::new(bounds, paint_entity.clone()),
                    cx,
                );
                if previous.is_some_and(|p| p.0 != current.0) {
                    window.notify_text_input_changed(&focus);
                } else if previous.is_some_and(|p| p.1 != current.1) {
                    window.notify_text_selection_changed(&focus);
                }
                let moving = paint_entity.clone();
                let panning = paint_entity.clone();
                window.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture
                        && panning.update(cx, |s, cx| s.scroll_table(e, cx))
                    {
                        cx.stop_propagation();
                    }
                });
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        moving.update(cx, |s, cx| {
                            if s.dragging_thumb() {
                                if e.pressed_button == Some(MouseButton::Left) {
                                    s.move_thumb(e.position.x, cx);
                                } else {
                                    s.stop_drag();
                                    cx.notify();
                                }
                            } else if s.gripping() {
                                s.grip_motion(
                                    e.position,
                                    e.pressed_button == Some(MouseButton::Left),
                                    cx,
                                );
                            } else if s.markdown.is_some() {
                                s.preview_motion(e, window, cx);
                            }
                            if s.input.dragging {
                                s.drag_point = Some(e.position);
                                s.pointer(e.position, true, cx);
                            }
                        });
                    }
                });
                let releasing = paint_entity.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                        releasing.update(cx, |s, cx| {
                            if !s.focus.is_focused(window) {
                                s.stop_drag();
                                return;
                            }
                            s.release_control(e, cx);
                            if s.input.dragging {
                                let additive = s.additive_drag.is_some();
                                s.pointer(e.position, true, cx);
                                s.stop_drag();
                                if !additive && !e.modifiers.shift && s.input.range().is_empty() {
                                    s.edit_block_preview(e.position, cx);
                                }
                                cx.notify();
                            }
                        });
                    }
                });
                paint_entity.update(cx, |s, cx| {
                    s.notified = Some(current);
                    s.update_caret_timer(window, cx);
                });
            },
        )
        .absolute()
        .inset_0();
        let readonly = self.input.session.is_read_only();
        let ax_snapshot = snapshot.clone();
        let ax_viewport = self.viewport.clone();
        let scale = window.scale_factor();
        let ax_selection = selection;
        let ax_node = self.ax_node.clone();
        let query_invalid = self.field.is_some() && snapshot.text().len_utf16_cu() > 4096;
        let (element, role, label) = match &self.field {
            Some(LineField::Name {
                style: SingleLineStyle::Search,
                label,
                ..
            }) => ("obim-workspace-search", Role::SearchInput, *label),
            Some(LineField::Name { label, .. }) => ("obim-item-name", Role::TextInput, *label),
            Some(LineField::Find(_)) => ("obim-find-query", Role::SearchInput, "Find text"),
            None if self.is_source_field() => (
                "obim-template-source",
                Role::MultilineTextInput,
                "Template source",
            ),
            None => (
                "obim-source-editor",
                Role::MultilineTextInput,
                if self.markdown.is_some() {
                    "Markdown editor"
                } else {
                    "Source editor"
                },
            ),
        };
        let mut editor = div()
            .id("literal-editor")
            .accessibility_id(element)
            .role(role)
            .aria_label(label)
            .when(!self.own_context_menu_open(), |el| el.track_focus(&focus))
            .cursor(
                if self.gripping() || self.dragging_thumb() || self.scrollbar.dragging() {
                    CursorStyle::ClosedHand
                } else {
                    CursorStyle::IBeam
                },
            )
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .a11y_synthetic_children(move |builder| {
                // Full value is materialized only when the accessibility tree is requested.
                builder
                    .parent_node()
                    .set_value(ax_snapshot.text().to_string());
                if readonly {
                    builder.parent_node().set_read_only();
                }
                if query_invalid {
                    builder.parent_node().set_invalid(accesskit::Invalid::True);
                }
                let id = builder.synthetic_node_id(0);
                *ax_node.borrow_mut() = Some((id, ax_snapshot.revision));
                let mut node = Node::new(Role::TextRun);
                node.set_value(ax_snapshot.text().to_string());
                node.set_character_lengths(
                    ax_snapshot
                        .text()
                        .chars()
                        .map(|c| c.len_utf8() as u8)
                        .collect::<Vec<_>>(),
                );
                builder.push_child(id, node);
                let convert = |point: TextPoint| TextPosition {
                    node: id,
                    character_index: ax_snapshot.text().byte_to_char(point.offset.0),
                };
                builder.parent_node().set_text_selection(TextSelection {
                    anchor: convert(ax_selection.anchor),
                    focus: convert(ax_selection.head),
                });
                // Only real visible rows provide geometry; no fabricated offscreen rectangles.
                for (index, row) in ax_viewport.borrow().rows.iter() {
                    let mut visible = Node::new(Role::Label);
                    visible.set_value(ax_snapshot.text().line(*index).to_string());
                    visible.set_bounds(accesskit::Rect::new(
                        f32::from(row.bounds.left()) as f64 * scale as f64,
                        f32::from(row.bounds.top()) as f64 * scale as f64,
                        f32::from(row.bounds.right()) as f64 * scale as f64,
                        f32::from(row.bounds.bottom()) as f64 * scale as f64,
                    ));
                    builder.push_child(builder.synthetic_node_id(index + 1), visible);
                }
            });
        let value_entity = entity.clone();
        if !readonly {
            editor = editor.on_a11y_action(AccessibleAction::SetValue, move |data, _, cx| {
                if let Some(ActionData::Value(value)) = data {
                    value_entity.update(cx, |s, cx| {
                        let length = s.input.session.snapshot().text().len_utf16_cu();
                        s.replace(Some(0..length), value, cx);
                    });
                }
            });
        }
        let selection_entity = entity.clone();
        let action_revision = snapshot.revision;
        editor = editor.on_a11y_action(AccessibleAction::SetTextSelection, move |data, _, cx| {
            let Some(ActionData::SetTextSelection(selection)) = data else {
                return;
            };
            selection_entity.update(cx, |s, cx| {
                let snapshot = s.input.session.snapshot();
                if snapshot.revision != action_revision
                    || *s.ax_node.borrow() != Some((selection.anchor.node, snapshot.revision))
                    || selection.anchor.node != selection.focus.node
                {
                    return;
                }
                let rope = snapshot.text();
                if selection.anchor.character_index > rope.len_chars()
                    || selection.focus.character_index > rope.len_chars()
                {
                    return;
                }
                let selected = Selection::range(
                    rope.char_to_byte(selection.anchor.character_index),
                    rope.char_to_byte(selection.focus.character_index),
                );
                s.input.commit_composition();
                let r = s.input.session.select(snapshot.revision, selected);
                s.finish(r, cx);
            });
        });
        let clearing_viewport = self.viewport.clone();
        let clear_geometry = canvas(
            |_, _, _| (),
            move |_, _, _, _| clearing_viewport.borrow_mut().rows.clear(),
        )
        .absolute()
        .inset_0();
        let editor = editor
            .child(clear_geometry)
            .child(rows)
            .child(overlay)
            .when(self.field.is_none(), |el| {
                el.child(self.document_scrollbar())
            })
            .when(
                self.markdown.is_some() && !self.host_handles_files,
                |editor| {
                    editor
                        .on_drag_move(cx.listener(Self::file_drag))
                        .on_drop(cx.listener(Self::drop_files))
                        .on_file_drop_exit(cx.listener(|s, _, _, cx| s.leave_drop(cx)))
                },
            )
            .on_mouse_down(MouseButton::Left, cx.listener(Self::begin_drag))
            // The title and Details fields own their own context menus.
            .on_context_menu_fallback(cx.listener(Self::context_click));
        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .font_family(plain::FONT)
            .when(self.field.is_none() && !self.is_source_field(), |root| {
                root.bg(rgb(self
                    .markdown
                    .as_ref()
                    .filter(|s| !s.large)
                    .map_or(plain::PAPER, |s| s.palette.paper)))
            })
            .text_color(rgb(self
                .markdown
                .as_ref()
                .filter(|s| !s.large)
                .map_or(plain::INK, |s| s.palette.ink)))
            .on_key_down(cx.listener(|editor, event, w, cx| {
                // Leave unhandled characters for the field's native input
                // service. The host can still explicitly route menu actions
                // such as Undo to the document from a focused Details row.
                if !editor
                    .header
                    .as_ref()
                    .is_some_and(|h| h.focus.contains_focused(w, cx))
                {
                    editor.key(event, w, cx);
                }
            }));
        if let Some(toolbar) = self.json_toolbar(cx) {
            root = root.child(toolbar);
        }
        if self.find_open {
            root = root.child(self.find_panel(window, cx));
        }
        root = root.child(editor);
        if let Some(state) = &self.markdown {
            let warning = if !self.error.is_empty() {
                Some(self.error.as_str())
            } else if self.comparison {
                None
            } else if readonly {
                Some("Read only")
            } else if state.large {
                Some("Source view for large documents")
            } else {
                None
            };
            if let Some(message) = warning {
                root = root.child(
                    div()
                        .px_3()
                        .py_1()
                        .text_sm()
                        .text_color(rgb(plain::WARNING))
                        .child(message.to_owned()),
                );
            }
        } else if self.field.is_none() {
            root = root.child(div().h(px(26.)).child(format!(
                "{} bytes, rev {}, {}, {}",
                snapshot.len_bytes(),
                snapshot.revision.0,
                if readonly {
                    "Read only"
                } else {
                    "Cmd-F find, Ctrl-Cmd-R read only"
                },
                self.error
            )));
        }
        if let Some(overlay) = self.overlays(window, cx) {
            root = root.child(overlay);
        }
        root
    }
}

/// Real-font assertions, run on process main without opening a window.
pub fn self_check() {
    core_text::self_check();
    let system = WindowTextSystem::new(std::sync::Arc::new(TextSystem::new(
        gpui_platform::current_platform(true).text_system(),
    )));
    let mut cache = LayoutCache::default();
    for (text, width) in [
        ("\u{feff}", 80.),
        ("\u{feff}אבג", 80.),
        ("العربية لا", 1.),
        ("العربية لا", 12.),
        ("\u{202b}אבג xyz words\u{202c}", 80.),
        ("abc אבג xyz", 800.),
        ("abc אבג xyz", 80.),
        ("אבגדהוזחטיכלמנסעפצקרשת", 80.),
        ("Latin العربية لا שלום end", 80.),
        ("👩‍👩‍👧‍👦 e\u{301} office", 80.),
    ] {
        let line = cache.shape(text, px(width), &system);
        let mut previous = 0;
        for (i, range) in line.layout.rows().iter().enumerate() {
            assert_eq!(range.start, previous, "non-contiguous logical wrap");
            previous = range.end;
            line.realize(i, &system);
            let native = line.layout.row(i);
            for (byte, _) in text[range.clone()].grapheme_indices(true) {
                let byte = range.start + byte;
                for affinity in [Affinity::Left, Affinity::Right] {
                    let p = line.position(byte, affinity).unwrap();
                    let hit = line.hit(p + point(px(0.), px(HEIGHT / 2.)));
                    let back = line.position(hit.offset.0, hit.affinity).unwrap();
                    assert!(
                        (p.x - back.x).abs() < px(0.1) && p.y == back.y,
                        "caret/hit visual roundtrip {text:?} byte {byte} {affinity:?}: {p:?} -> {hit:?} -> {back:?}"
                    );
                }
            }
            let intervals = native.selection(range.clone());
            assert!(!intervals.is_empty() || range.is_empty());
        }
        assert_eq!(previous, text.len());
        eprintln!(
            "Bidi diagnostic rows={:?} text={text:?}",
            line.layout.rows()
        );
    }
    let rtl = cache.shape("abc אבג xyz", px(800.), &system);
    let xs = [4, 6, 8].map(|byte| position(&rtl, byte, Affinity::Right).unwrap().x);
    assert!(xs[0] > xs[1] && xs[1] > xs[2]);
    eprintln!("RTL caret x={xs:?}");
    for (name, text) in [
        ("unbroken-100k", "x".repeat(102400)),
        ("paragraph-1m", "word paragraph ".repeat(69905) + "x"),
    ] {
        let started = std::time::Instant::now();
        let line = cache.shape(&text, px(900.), &system);
        let layout_ms = started.elapsed().as_secs_f64() * 1000.;
        let paint_start = std::time::Instant::now();
        for i in 0..line.layout.rows().len().min(29) {
            line.realize(i, &system);
        }
        eprintln!(
            "Long-line diagnostic {name} bytes={} layout_ms={layout_ms} visible_rows_ms={} rows={} retained_rows={}",
            text.len(),
            paint_start.elapsed().as_secs_f64() * 1000.,
            line.layout.rows().len(),
            line.layout.retained_rows()
        );
    }
    // An uncached paragraph must share its measured layout with prepaint in the same element.
    let mut uncached = LayoutCache::default();
    let oversized = "word paragraph ".repeat(CACHE_BYTES / 15 + 1);
    let mut measured = None;
    let first = uncached.measure(&oversized, px(900.), &system, &mut measured);
    let second = uncached.measure(&oversized, px(900.), &system, &mut measured);
    assert!(Rc::ptr_eq(&first, &second));
    assert_eq!(uncached.shapes, 1);
    assert_eq!(uncached.retained_bytes(), 0);
    let resized = uncached.measure(&oversized, px(800.), &system, &mut measured);
    assert!(!Rc::ptr_eq(&first, &resized));
    assert_eq!(resized.width, px(800.));
    let weak = Rc::downgrade(&resized);
    drop((first, second, resized, measured));
    assert!(weak.upgrade().is_none());
    let wide = cache.shape("WWW", px(800.), &system);
    let narrow = cache.shape("iii", px(800.), &system);
    assert!(wide.layout.row(0).width() > narrow.layout.row(0).width());
    let text = "A wrapped paragraph with emoji 👩‍👩‍👧‍👦 and combining e\u{301}. ".repeat(8);
    let line = cache.shape(&text, px(180.), &system);
    let boundaries = wraps(&line);
    assert!(boundaries.len() > 3);
    let at = boundaries[0];
    assert_eq!(
        position(&line, at, Affinity::Right).unwrap().y,
        position(&line, at, Affinity::Left).unwrap().y + px(HEIGHT)
    );
    let row = RowGeometry {
        start: 0,
        len: text.len(),
        bounds: Bounds::new(
            point(px(0.), px(0.)),
            size(px(180.), line.size(px(HEIGHT)).height),
        ),
        line: line.clone(),
    };
    let hit = row.hit(point(px(20.), px(HEIGHT * 1.5)));
    assert!(hit.offset.0 >= at);
    let old = cache.shapes;
    cache.shape(&text, px(180.), &system);
    assert_eq!(cache.shapes, old);
    for index in 0..1000 {
        cache.shape(&format!("line {index}"), px(180.), &system);
    }
    assert!(cache.retained_entries() <= CACHE_ENTRIES && cache.retained_bytes() <= CACHE_BYTES);
    let before = cache.shapes;
    for index in 980..1000 {
        cache.shape(&format!("line {index}"), px(180.), &system);
    }
    cache.shape("line edited", px(180.), &system);
    assert_eq!(cache.shapes - before, 1);
    let mut first = TextInput::new(Session::new("first".into(), "hello hello"));
    let second = TextInput::new(Session::new("second".into(), "other"));
    first.select(5, false).unwrap();
    first.replace(None, "!").unwrap();
    assert_eq!(second.session.selection(), Selection::caret(0));
    assert_eq!(second.text(), "other");
    let mut find = FindResults::default();
    find.update(&first.session.snapshot(), "HELLO");
    assert_eq!(find.ranges.len(), 2);
    assert_eq!(find.next(7, false), Some(0..5));
    eprintln!(
        "Main-thread self-check PASS: native Helvetica, wraps/affinity/hit, bounded cache/local edit, find, independent sessions (no windows)"
    );
}

#[cfg(test)]
mod zoom_tests {
    use super::{HEIGHT, LayoutCache, RowGeometry, ShapedLine, px, zoom};
    use crate::document::{Affinity, TextPoint};
    use gpui::{Bounds, point};
    use std::rc::Rc;

    #[test]
    fn shaped_line_wraps_and_maps_positions_in_logical_units() {
        zoom::reset();
        let text = "alpha beta gamma delta epsilon zeta eta theta";
        let width = 130.;
        let base = ShapedLine::new(text, px(width), super::plain::FONT);
        let rows = base.layout.rows().len();
        assert!(rows > 1, "test text should wrap");
        let at = text.find("gamma").unwrap();
        let base_position = base.position(at, Affinity::Left).unwrap();
        let base_hit = base.hit(point(
            gpui::px(f32::from(base_position.x) + 1.),
            gpui::px(f32::from(base_position.y) + 1.),
        ));
        assert_eq!(base_hit.offset.0, at);

        zoom::set(1.5);
        let scaled = ShapedLine::new(text, px(width), super::plain::FONT);
        assert_eq!(scaled.layout.rows(), base.layout.rows());
        let size = scaled.size(px(HEIGHT));
        assert_eq!(size.width, px(width));
        assert!((f32::from(size.height) - f32::from(px(HEIGHT)) * rows as f32).abs() < 0.01);

        let scaled_position = scaled.position(at, Affinity::Left).unwrap();
        assert!(
            (f32::from(scaled_position.x) - f32::from(px(f32::from(base_position.x)))).abs() < 0.05
        );
        assert!(
            (f32::from(scaled_position.y) - f32::from(px(f32::from(base_position.y)))).abs() < 0.05
        );
        let scaled_hit = scaled.hit(point(
            px(f32::from(base_position.x)),
            px(f32::from(base_position.y)),
        ));
        assert_eq!(scaled_hit, base_hit);

        let base_row = base.hit(point(gpui::px(25.), gpui::px(HEIGHT * 1.5)));
        let scaled_row = scaled.hit(point(px(25.), px(HEIGHT * 1.5)));
        assert_eq!(scaled_row, base_row);
        assert_ne!(base_row.offset, TextPoint::new(0, Affinity::Right).offset);

        let origin = point(px(40.), px(60.));
        let bounds = Bounds::new(origin, size);
        let row = RowGeometry {
            start: 0,
            len: text.len(),
            bounds,
            line: Rc::new(ShapedLine::new(text, px(width), super::plain::FONT)),
        };
        let positioned = row.position(TextPoint::new(at, Affinity::Left)).unwrap();
        assert_eq!(
            positioned,
            origin + row.line.position(at, Affinity::Left).unwrap()
        );
        let probe = origin + point(px(25.), px(HEIGHT * 0.5));
        let hit = row.hit(probe);
        assert_eq!(hit, row.line.hit(probe - origin));
        assert!(hit.offset.0 > 0);
        zoom::reset();
    }

    #[test]
    fn layout_cache_drops_shaped_rows_when_zoom_generation_changes() {
        zoom::reset();
        let mut cache = LayoutCache::default();
        let initial = zoom::generation();
        let _ = cache.prepare();
        assert_eq!(cache.generation, initial);
        cache.entries.push_back((
            "cached".into(),
            px(120.),
            Rc::new(ShapedLine::new("cached", px(120.), super::plain::FONT)),
        ));
        cache.bytes = 6;
        assert_eq!(cache.retained_entries(), 1);
        assert!(!cache.prepare());

        let next = if zoom::factor() == 1.5 { 1.2 } else { 1.5 };
        zoom::set(next);
        assert!(cache.prepare());
        assert_eq!(cache.retained_entries(), 0);
        assert_eq!(cache.retained_bytes(), 0);
        assert_eq!(cache.generation, zoom::generation());
        assert!(!cache.prepare());
        zoom::reset();
    }
}

#[cfg(feature = "markdown-check")]
pub mod markdown_check;
