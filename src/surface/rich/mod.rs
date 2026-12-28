//! Native Markdown presentation for the same input, focus, history, and
//! accessibility surface used by the plain-text harness.
use super::*;
use crate::markdown::{Alignment, Block, Command, DisplayLine, Markdown};
use std::collections::BTreeSet;

mod composition;
mod controls;
mod popup;
use controls::{Control, Interaction, Target};
pub(super) use popup::Menu as EditorMenu;
mod diagram;
pub use diagram::render_diagram;
mod export;
pub use export::{PrintImage, PrintMath, PrintResources};
mod file_drop;
mod find;
pub(super) use find::FindLine;
mod folder;
mod grid;
mod grip;
mod highlight;
pub(super) mod images;
mod imports;
mod json_tools;
mod keys;
pub use json_tools::JsonAction;
mod links;
pub use folder::{FolderMatch, FolderResources};
pub use links::{LocalTarget, OpenResource, PdfHover, web_link};
mod loader;
mod multiple;
mod objects;
pub use objects::Picture as PreviewImage;
mod pan;
mod paragraph;
mod resources;
#[cfg(feature = "markdown-check")]
pub(super) use paragraph::editor_font;
pub use resources::allowed_sections;
mod paste;
use paragraph::{Format, Paragraph, Type};

mod viewer;
use crate::ui::{self, DocumentPalette as Palette};
const LIGHT: Palette = ui::Palette::LIGHT.document();
const DARK: Palette = ui::Palette::DARK.document();
pub use viewer::{clipboard_image, read_preview_image, read_thumbnail};

fn rect(at: Point<Pixels>, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(at + point(px(x), px(y)), size(px(w.max(0.)), px(h.max(0.))))
}
fn text_run(len: usize, font: Font, color: u32) -> TextRun {
    TextRun {
        len,
        font,
        color: rgb(color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}
fn label(
    text: &str,
    offset: (f32, f32),
    size: f32,
    color: u32,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let run = text_run(text.len(), font(ui::metrics::FONT), color);
    let line = window
        .text_system()
        .shape_line(text.to_string().into(), px(size), &[run], None);
    let _ = line.paint(
        at + point(px(offset.0), px(offset.1)),
        px(size + 5.),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

mod controller;
mod element;
mod row;
pub(super) use element::RichElement;
pub(super) use row::RichRow;

const PREVIEW_BYTES: usize = 2 * 1024 * 1024;
const PREVIEW_LINES: usize = 40_000;
pub(super) fn preview_large(snapshot: &Snapshot) -> bool {
    snapshot.len_bytes() > PREVIEW_BYTES || snapshot.text().len_lines() > PREVIEW_LINES
}

#[derive(Default)]
struct Cache {
    layouts: paragraph::Layouts,
    assets: objects::Assets,
    rendering: BTreeSet<(String, bool)>,
    syntax: highlight::Highlighter,
    rows: BTreeMap<usize, (Pixels, Rc<RichRow>)>,
    table_stops: BTreeMap<usize, Option<Rc<[f32]>>>,
}

pub(super) struct State {
    pub palette: Palette,
    appearance: Option<bool>,
    _subscription: Subscription,
    pub interaction: Interaction,
    reported_hover: Option<crate::markdown::PdfReference>,
    composition: crate::input::TableComposition,
    copied_line: Option<String>,
    imports: imports::Queue,
    file_hover: Option<file_drop::Hover>,
    resource_scan: Option<(resources::Scan, Task<()>)>,
    folder_notes: Vec<(
        std::sync::Arc<std::path::Path>,
        gpui::WeakEntity<PlainTextEditor>,
    )>,
    pub cells: Option<crate::markdown::table::Cells>,
    doc: Option<Rc<Markdown>>,
    cache: Rc<RefCell<Cache>>,
    folds: Rc<BTreeSet<usize>>,
    json: Option<json_tools::Tools>,
    search: Rc<FindResults>,
    pub mode: EditorMode,
    pub(super) source_field: bool,
    edge: Option<bool>,
    previous: Option<SelectionSet>,
    held: Option<SelectionSet>,
    copied: Option<(usize, Task<()>)>,
    pub large: bool,
    pub(super) hidden_frontmatter: bool,
    editable: bool,
    pans: Rc<BTreeMap<usize, f32>>,
    zoom_generation: u64,
}
impl State {
    pub(super) fn viewer_open(&self) -> bool {
        self.interaction.viewer.is_some()
    }

    #[cfg(feature = "markdown-check")]
    pub(super) fn layout_counts(&self) -> (usize, usize) {
        let cache = self.cache.borrow();
        (cache.rows.len(), cache.layouts.shapes)
    }

    pub fn new(base: Option<std::path::PathBuf>, subscription: Subscription) -> Self {
        let mut cache = Cache::default();
        cache.assets.base = base.and_then(|p| p.canonicalize().ok());
        Self {
            palette: LIGHT,
            appearance: None,
            _subscription: subscription,
            interaction: Interaction::default(),
            reported_hover: None,
            composition: Default::default(),
            copied_line: None,
            imports: imports::Queue::default(),
            file_hover: None,
            resource_scan: None,
            folder_notes: Vec::new(),
            cells: None,
            doc: None,
            cache: Rc::new(RefCell::new(cache)),
            folds: Rc::new(BTreeSet::new()),
            json: None,
            search: Rc::default(),
            mode: EditorMode::Markdown,
            source_field: false,
            edge: None,
            previous: None,
            held: None,
            copied: None,
            large: false,
            hidden_frontmatter: false,
            editable: true,
            pans: Rc::default(),
            zoom_generation: zoom::generation(),
        }
    }
    pub fn map_folds(&mut self, before: &Snapshot, commit: &Commit, after: &Snapshot) {
        if !self.pans.is_empty() {
            self.pans = Rc::new(
                self.pans
                    .iter()
                    .filter_map(|(&line, &offset)| {
                        if line >= before.text().len_lines() {
                            return None;
                        }
                        let at = before.text().line_to_byte(line);
                        let mapped = commit
                            .change_map
                            .map(TextPoint::new(at, Affinity::Left))
                            .offset
                            .0;
                        Some((after.text().byte_to_line(mapped), offset))
                    })
                    .collect(),
            );
        }
        if self.json.is_some() {
            self.folds = Rc::default();
            return;
        }
        if self.folds.is_empty() {
            return;
        }
        self.folds = Rc::new(
            self.folds
                .iter()
                .filter_map(|&line| {
                    if line >= before.text().len_lines() {
                        return None;
                    }
                    let at = before.text().line_to_byte(line);
                    let mapped = commit
                        .change_map
                        .map(TextPoint::new(at, Affinity::Right))
                        .offset
                        .0;
                    let index = after.text().byte_to_line(mapped);
                    // Deleted sections cannot transfer their fold to a different heading.
                    (before.text().line(line).to_string().trim_end()
                        == after.text().line(index).to_string().trim_end())
                    .then_some(index)
                })
                .collect(),
        );
    }
    pub fn set_edge(&mut self, edge: Option<bool>, list: &ListState) {
        if self.edge != edge {
            self.edge = edge;
            self.invalidate(list);
        }
    }
    pub fn set_search(&mut self, matches: &Rc<FindResults>, list: &ListState) {
        if !Rc::ptr_eq(&self.search, matches) {
            if !self.search.ranges.is_empty() || !matches.ranges.is_empty() {
                self.invalidate(list);
            }
            self.search = matches.clone();
        }
    }
    pub fn set_hidden_frontmatter(&mut self, hidden: bool, list: &ListState) {
        if self.hidden_frontmatter != hidden {
            self.hidden_frontmatter = hidden;
            self.invalidate(list);
        }
    }
    fn invalidate(&mut self, list: &ListState) {
        self.cache.borrow_mut().rows.clear();
        self.previous = None;
        list.remeasure_items(0..list.item_count());
    }
    fn synchronize(&mut self, snapshot: &Snapshot, list: &ListState) -> Option<Rc<Markdown>> {
        if self.doc.as_ref().is_some_and(|doc| doc.matches(snapshot)) {
            return self.doc.clone();
        }
        self.large = preview_large(snapshot);
        self.copied = None;
        self.interaction.clear();
        self.cells = None;
        if self.large {
            if self.doc.take().is_some() {
                self.invalidate(list)
            }
            return None;
        }
        let doc = Rc::new(if self.mode == EditorMode::PlainText {
            Markdown::literal(snapshot)
        } else {
            Markdown::parse(snapshot)
        });
        let mut cache = self.cache.borrow_mut();
        // Changes to fences or tables can affect lines outside the edit.
        // Invalidate measured items only. GPUI preserves its source scroll anchor.
        let mut pending: Option<Range<usize>> = None;
        for &i in cache.rows.keys().take_while(|i| **i < list.item_count()) {
            if let Some(range) = pending.as_mut()
                && range.end == i
            {
                range.end += 1;
            } else if let Some(previous) = pending.replace(i..i + 1) {
                list.remeasure_items(previous);
            }
        }
        if let Some(range) = pending {
            list.remeasure_items(range)
        }
        cache.rows.clear();
        cache.table_stops.clear();
        drop(cache);
        if !self.folds.is_empty() {
            Rc::make_mut(&mut self.folds).retain(|i| {
                *i < doc.lines.len() && matches!(doc.lines[*i].block, Block::Heading(_))
            });
        }
        self.previous = None;
        self.doc = Some(doc.clone());
        Some(doc)
    }
    pub fn frame(
        &mut self,
        input: &TextInput,
        list: &ListState,
        window: &mut Window,
    ) -> Option<Frame> {
        let generation = zoom::generation();
        if self.zoom_generation != generation {
            self.zoom_generation = generation;
            self.invalidate(list);
        }
        let snapshot = input.session.snapshot();
        if input.marked().is_none() {
            self.composition = Default::default();
        }
        let doc = self.synchronize(&snapshot, list)?;
        let editable = !input.session.is_read_only();
        if self.editable != editable {
            if !editable {
                self.imports = imports::Queue::default();
            }
            self.editable = editable;
            self.interaction.clear();
            self.invalidate(list);
        }
        let theme = ui::Palette::resolve(self.appearance, window.appearance());
        let dark = theme.dark();
        if self.palette.dark != dark {
            self.palette = theme.document();
            let mut cache = self.cache.borrow_mut();
            cache.assets.reset();
            cache.assets.dark = dark;
            cache.syntax.set_dark(dark);
            cache.rows.clear();
        }
        if self.interaction.viewer.is_none() {
            self.cache.borrow_mut().assets.viewer_image(None);
        }
        self.cache.borrow_mut().assets.finish_frame(window);
        let selection = input.session.selections().clone();
        // A newly opened note can start with a structural pipe, with byte
        // zero outside every cell. Keep a coherent grid and an editable edge.
        // An explicit exit from a borderless table may share a byte with a cell.
        let at = selection.primary().head.offset.0;
        let edge = if self.mode == EditorMode::Markdown
            && !selection.is_multiple()
            && selection.all_empty()
            && (at == 0 || at == doc.source.len())
            && matches!(doc.lines[doc.line_at(at)].block, Block::Table(_))
            && (self.edge == Some(at != 0) || doc.table_at(at).is_none())
        {
            Some(at != 0)
        } else {
            None
        };
        self.set_edge(edge, list);
        let reveal = if input.dragging {
            self.held
                .get_or_insert_with(|| self.previous.clone().unwrap_or_else(|| selection.clone()))
                .clone()
        } else {
            self.held = None;
            selection.clone()
        };
        let head = input.session.selection().head;
        if !self.folds.is_empty() && !input.dragging {
            let previous = self.folds.len();
            Rc::make_mut(&mut self.folds).retain(|i| {
                let end =
                    if let Some(data) = self.json.as_ref().and_then(json_tools::Tools::structure) {
                        let Some(&last) = data.folds.get(i) else {
                            return false;
                        };
                        last.end + 1
                    } else if let Block::Heading(id) = doc.lines[*i].block {
                        doc.headings[id].section_end
                    } else {
                        return false;
                    };
                !selection.ranges().iter().any(|s| {
                    let line = doc.line_at(s.head.offset.0);
                    line > *i && line < end
                })
            });
            if previous != self.folds.len() {
                self.invalidate(list)
            }
        }
        if self.previous.as_ref() != Some(&reveal) {
            let mut cache = self.cache.borrow_mut();
            let affected = |r: &Range<usize>| {
                let first = doc.line_at(r.start);
                let last = doc.line_at(r.end);
                let extend = |i: usize| match doc.lines[i].block {
                    Block::Heading(id) => doc.headings[id].lines.clone(),
                    Block::Code(id) => doc.code[id].lines.clone(),
                    Block::Equation(id) => {
                        doc.line_at(doc.spans[id].range.start)
                            ..doc.line_at(doc.spans[id].range.end) + 1
                    }
                    _ => i..i + 1,
                };
                let mut area = extend(first).start..extend(last).end;
                // Emphasis, links and inline code can cross source lines.
                // Refresh both delimiters when either endpoint becomes active.
                for &id in doc.lines[first].spans.iter().chain(&doc.lines[last].spans) {
                    let span = &doc.spans[id].range;
                    area.start = area.start.min(doc.line_at(span.start));
                    area.end = area.end.max(doc.line_at(span.end) + 1);
                }
                area
            };
            // Coalesce adjacent rows. Selecting hundreds of matches must
            // not repeatedly walk the entire cache or remeasure the note.
            let mut dirty = self
                .previous
                .iter()
                .chain(std::iter::once(&reveal))
                .flat_map(|set| set.ranges())
                .map(|s| affected(&s.bytes()))
                .collect::<Vec<_>>();
            dirty.sort_unstable_by_key(|r| r.start);
            let mut merged = Vec::<Range<usize>>::new();
            for area in dirty {
                if let Some(last) = merged.last_mut()
                    && area.start <= last.end
                {
                    last.end = last.end.max(area.end);
                } else {
                    merged.push(area);
                }
            }
            for area in &merged {
                list.remeasure_items(area.clone())
            }
            cache.rows.retain(|i, _| {
                let j = merged.partition_point(|r| r.end <= *i);
                merged.get(j).is_none_or(|r| r.start > *i)
            });
            self.previous = Some(reveal.clone());
        }
        let rectangle = self
            .cells
            .filter(|s| !selection.is_multiple() && s.head == head.offset.0)
            .and_then(|s| s.rectangle(&doc));
        Some(Frame {
            editable,
            pans: self.pans.clone(),
            rectangle,
            palette: self.palette,
            doc,
            cache: self.cache.clone(),
            folds: self.folds.clone(),
            json: self.json.is_some() && self.mode == EditorMode::PlainText,
            json_data: self.json.as_ref().and_then(|tools| tools.data.clone()),
            search: self.search.clone(),
            control: self.interaction.focus,
            expanded: self.interaction.menu.as_ref().and_then(|m| m.trigger),
            copied: self.copied.as_ref().map(|(i, _)| *i),
            mode: self.mode,
            source_field: self.source_field,
            edge: self.edge,
            hidden_frontmatter: self.hidden_frontmatter,
            reveal,
            selection,
            head,
        })
    }
}

#[derive(Clone)]
pub(super) struct Frame {
    editable: bool,
    pans: Rc<BTreeMap<usize, f32>>,
    rectangle: Option<crate::markdown::table::Rectangle>,
    palette: Palette,
    doc: Rc<Markdown>,
    cache: Rc<RefCell<Cache>>,
    folds: Rc<BTreeSet<usize>>,
    json: bool,
    json_data: Option<std::sync::Arc<crate::json::Analysis>>,
    search: Rc<FindResults>,
    control: Option<Control>,
    expanded: Option<Control>,
    copied: Option<usize>,
    mode: EditorMode,
    source_field: bool,
    edge: Option<bool>,
    hidden_frontmatter: bool,
    reveal: SelectionSet,
    selection: SelectionSet,
    head: TextPoint,
}
impl Frame {
    pub(super) fn accepts_caret(&self) -> bool {
        self.control.is_none() && self.rectangle.is_none()
    }

    // GPUI only prepaints visible items, so a caret just past the last
    // visible line cannot issue its own autoscroll request yet. Measure
    // backwards from that caret to preserve a screenful of context. Include
    // wrapped lines, skip collapsed rows, and ignore padding below the caret.
    pub(super) fn reveal_offscreen(
        &self,
        head: TextPoint,
        bounds: Bounds<Pixels>,
        top: ListOffset,
    ) -> Option<ListOffset> {
        let line = self.doc.line_at(head.offset.0);
        let width = zoom::base_px(bounds.size.width);
        let row = self.row(line, width);
        let caret_top = row.position(head)?.y;
        if line < top.item_ix {
            // Up into a wrapped paragraph should bring only its last
            // visual line into view, not scroll by the entire paragraph.
            let wrapped = row.part(head).is_some_and(|p| p.row_index(head) > 0);
            return Some(ListOffset {
                item_ix: line,
                offset_in_item: if wrapped { caret_top } else { px(0.) },
            });
        }
        let mut y = caret_top + px(row.caret_height(head)) - bounds.size.height;
        let mut i = line;
        while y < px(0.) && i > top.item_ix {
            i -= 1;
            y += px(self.row(i, width).height);
        }
        if i == top.item_ix && y <= top.offset_in_item {
            return Some(top);
        }
        Some(ListOffset {
            item_ix: i,
            offset_in_item: y.max(px(0.)),
        })
    }

    fn contains_match(&self, range: Range<usize>) -> bool {
        !self.search.intersecting(range).is_empty()
    }
    fn active(&self, range: &Range<usize>) -> bool {
        if self.contains_match(range.clone()) {
            return true;
        }
        if self.edge.is_some() {
            return false;
        }
        self.reveal.touches(range)
    }
    fn folded(&self, index: usize) -> bool {
        if self.json {
            return self.folds.range(..index).next_back().is_some_and(|start| {
                self.json_data
                    .as_deref()
                    .and_then(|a| a.as_ref().ok())
                    .and_then(|data| data.folds.get(start))
                    .is_some_and(|fold| index <= fold.end)
            });
        }
        self.mode == EditorMode::Markdown
            && self.folds.range(..index).rev().any(|i| {
                let Block::Heading(id) = self.doc.lines[*i].block else {
                    return false;
                };
                index < self.doc.headings[id].section_end
            })
    }
    fn row(&self, i: usize, width: Pixels) -> Rc<RichRow> {
        let mut cache = self.cache.borrow_mut();
        if let Some((w, row)) = cache.rows.get(&i)
            && *w == width
        {
            return row.clone();
        }
        if cache.rows.len() >= 256 {
            cache.rows.clear();
        }
        if let Some((first, rows)) = RichRow::preview_rows(self, i, width.into(), &mut cache) {
            for (index, mut row) in (first..).zip(rows) {
                row.build_targets(self, index);
                cache.rows.insert(index, (width, Rc::new(row)));
            }
            return cache.rows[&i].1.clone();
        }
        let mut row = RichRow::build(self, i, width.into(), &mut cache);
        row.build_targets(self, i);
        let row = Rc::new(row);
        cache.rows.insert(i, (width, row.clone()));
        row
    }
}
