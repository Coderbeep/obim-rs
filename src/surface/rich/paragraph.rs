mod decorations;
use decorations::{checkbox, external_link, link_rule, search_match};

use super::highlight::Tokens;
use super::objects::Picture;
use super::*;
use crate::markdown::{Alignment, Style as Mark};
use crate::surface::core_text::{Attachment, CoreLayout, Face, NativeRow};

// Match Electron's editor font for both Core Text measurement and GPUI painting.
pub(in crate::surface) fn editor_font() -> &'static str {
    static FAMILY: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    FAMILY.get_or_init(|| {
        ["Cascadia Mono", "Cascadia Code"]
            .into_iter()
            .find(|&family| {
                ::core_text::font::new_from_name(family, 15.)
                    .is_ok_and(|f| f.family_name() == family)
            })
            .unwrap_or("Menlo")
    })
}

pub(super) const BODY_SIZE: f32 = 15.;
pub(super) const LEADING: f32 = 1.65;
pub(super) const MATH_PADDING: f32 = 9.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Type {
    pub colors: Palette,
    pub size: f32,
    pub height: f32,
    pub bold: bool,
    pub mono: bool,
    pub color: u32,
}
impl Default for Type {
    fn default() -> Self {
        Self {
            colors: LIGHT,
            size: BODY_SIZE,
            height: BODY_SIZE * LEADING,
            bold: false,
            mono: true,
            color: LIGHT.ink,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ink {
    bold: bool,
    italic: bool,
    mono: bool,
    color: u32,
    strike: bool,
    link: Option<Mark>,
    callout: bool,
}
impl Ink {
    fn new(base: Type) -> Self {
        Self {
            bold: base.bold,
            italic: false,
            mono: base.mono,
            color: base.color,
            strike: false,
            link: None,
            callout: false,
        }
    }
    fn mark(&mut self, mark: Mark, colors: Palette) {
        match mark {
            Mark::Bold => self.bold = true,
            Mark::Italic => self.italic = true,
            Mark::Code => self.color = colors.ink,
            Mark::Math => self.color = colors.math,
            Mark::Link | Mark::Unresolved | Mark::Ambiguous => {
                self.color = if mark == Mark::Unresolved {
                    colors.muted
                } else {
                    colors.link
                };
                self.link = Some(mark);
            }
            Mark::Destination => self.color = colors.link,
            Mark::Callout => {
                self.callout = true;
                self.color = colors.ink;
                self.bold = true
            }
            Mark::Marker => {
                self.color = colors.marker;
                self.italic = false;
            }
            Mark::Strike => self.strike = true,
            Mark::Bullet => self.color = colors.muted,
            Mark::Task(_) | Mark::PdfReference | Mark::LinkPreview { .. } => {}
        }
    }
    fn name(self) -> &'static str {
        if self.mono {
            editor_font()
        } else {
            ".AppleSystemUIFont"
        }
    }
    fn font(self) -> Font {
        let mut f = font(if self.mono {
            editor_font()
        } else {
            ui::metrics::FONT
        });
        if self.bold {
            f = f.bold()
        }
        if self.italic {
            f = f.italic()
        }
        f
    }
    fn size(self, base: Type) -> f32 {
        if self.callout {
            base.size * 0.82
        } else {
            base.size
        }
    }
}

fn has_padding(text: &str) -> bool {
    text.starts_with("\u{fffc}\u{2060}") && text.ends_with("\u{2060}\u{fffc}")
}

// Core Text can split a code span into padding, fallback fonts and bidi
// runs. Join only touching or overlapping pieces in visual order.
fn join_code_runs(mut runs: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    runs.retain(|(left, right)| left < right);
    runs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    runs.dedup_by(|next, previous| {
        if next.0 > previous.1 {
            return false;
        }
        previous.1 = previous.1.max(next.1);
        true
    });
    runs
}

fn runs(view: &DisplayLine, ty: Type, tokens: &Tokens) -> Vec<(Range<usize>, Ink)> {
    let mut breaks = vec![0, view.text.len()];
    for mark in &view.decorations {
        breaks.extend([mark.display.start, mark.display.end]);
    }
    for (r, _) in tokens {
        breaks.extend([r.start, r.end]);
    }
    breaks.sort_unstable();
    breaks.dedup();
    let mut output: Vec<(Range<usize>, Ink)> = Vec::new();
    for pair in breaks.windows(2) {
        let range = pair[0]..pair[1];
        if range.is_empty() || range.end > view.text.len() {
            continue;
        }
        let mut ink = Ink::new(ty);
        for dec in &view.decorations {
            if dec.display.contains(&range.start) {
                ink.mark(dec.style, ty.colors)
            }
        }
        let token = tokens.partition_point(|(r, _)| r.end <= range.start);
        if let Some((r, color)) = tokens.get(token)
            && r.contains(&range.start)
        {
            ink.color = *color
        }
        if let Some(last) = output.last_mut()
            && last.1 == ink
        {
            last.0.end = range.end
        } else {
            output.push((range, ink))
        }
    }
    output
}

#[derive(Clone)]
enum Object {
    Picture(Picture),
    Task(bool),
}
impl Object {
    fn width(&self) -> f32 {
        match self {
            Self::Picture(p) => p.width + 4.,
            Self::Task(_) => BODY_SIZE + 3.,
        }
    }
    fn height(&self) -> f32 {
        match self {
            Self::Picture(p) => p.height + 6.,
            Self::Task(_) => BODY_SIZE,
        }
    }
}

// Source offsets move on every preceding edit. Cache only the native shape,
// keyed by its display text, width, font runs and attachment advances. A new
// DisplayLine supplies the current revision's hit map on every reuse.
struct LayoutEntry {
    prefix: usize,
    text: String,
    width: f32,
    faces: Vec<Face>,
    slots: Vec<Attachment>,
    shape: Rc<CoreLayout>,
}

#[derive(Default)]
pub(super) struct Layouts {
    entries: VecDeque<LayoutEntry>,
    bytes: usize,
    #[cfg(feature = "markdown-check")]
    pub(super) shapes: usize,
}
impl Layouts {
    fn shape(
        &mut self,
        text: &str,
        width: f32,
        prefix: usize,
        faces: Vec<Face>,
        slots: Vec<Attachment>,
    ) -> Result<Rc<CoreLayout>, String> {
        if let Some(entry) = self.entries.iter().rev().find(|e| {
            e.prefix == prefix
                && e.text == text
                && e.faces == faces
                && e.slots == slots
                // Reuse a measured cell after its column changes width as
                // long as the original single line still fits. Alignment
                // belongs to Paragraph, not the cached Core Text shape.
                && (e.width == width || (prefix == 0
                    && e.shape.rows().len() == 1
                    && e.shape.row(0).width() <= f64::from(width)))
        }) {
            return Ok(entry.shape.clone());
        }
        let shape = Rc::new(CoreLayout::styled(
            text,
            width as f64,
            editor_font(),
            &faces,
            &slots,
            prefix,
        )?);
        #[cfg(feature = "markdown-check")]
        {
            self.shapes += 1;
        }
        if text.len() <= 65536 {
            while self.entries.len() >= CACHE_ENTRIES || self.bytes + text.len() > CACHE_BYTES {
                let Some(old) = self.entries.pop_front() else {
                    break;
                };
                self.bytes -= old.text.len();
            }
            self.bytes += text.len();
            self.entries.push_back(LayoutEntry {
                prefix,
                text: text.into(),
                width,
                faces,
                slots,
                shape: shape.clone(),
            });
        }
        Ok(shape)
    }
}

pub(super) struct Paragraph {
    pub view: DisplayLine,
    pub x: f32,
    pub y: f32,
    pub height: f32,
    pub row_height: f32,
    pub layout: Rc<CoreLayout>,
    pub(super) width: f32,
    pub(super) ty: Type,
    pub(super) alignment: Alignment,
    runs: Vec<(Range<usize>, Ink)>,
    objects: Vec<(Range<usize>, Object)>,
    live_math: Vec<Picture>,
}

pub(super) struct Format {
    pub hang: Option<usize>,
    pub ty: Type,
    pub align: Alignment,
    pub tokens: Tokens,
    pub pictures: Vec<(usize, Picture)>,
}

impl Paragraph {
    pub fn shape(
        view: DisplayLine,
        x: f32,
        y: f32,
        width: f32,
        format: Format,
        layouts: &mut Layouts,
    ) -> Result<Self, String> {
        let Format {
            hang,
            ty,
            align,
            tokens,
            pictures,
        } = format;
        let width = width.max(1.);
        let runs = runs(&view, ty, &tokens);
        let faces = runs
            .iter()
            .map(|(r, style)| Face {
                range: r.clone(),
                name: style.name(),
                size: style.size(ty) as f64,
                bold: style.bold,
                italic: style.italic,
            })
            .collect::<Vec<_>>();
        let mut objects = vec![];
        let mut live_math = vec![];
        for change in &view.changes {
            if let Some(id) = change.object
                && let Some((_, pic)) = pictures.iter().find(|p| p.0 == id)
            {
                if change.source.is_empty() {
                    // A live display equation has no text advance. Its
                    // result belongs below this paragraph or table cell.
                    live_math.push(pic.clone());
                } else {
                    objects.push((change.display.clone(), Object::Picture(pic.clone())));
                }
            }
        }
        for mark in &view.decorations {
            if let Mark::Task(done) = mark.style {
                objects.push((mark.display.clone(), Object::Task(done)))
            }
        }
        let mut slots = objects
            .iter()
            .map(|(range, object)| Attachment {
                at: range.start,
                width: object.width() as f64,
            })
            .collect::<Vec<_>>();
        for mark in &view.decorations {
            let (before, after) = match mark.style {
                Mark::PdfReference => (1.65, 0.35),
                Mark::LinkPreview { external } => (0.08, if external { 0.94 } else { 0.08 }),
                Mark::Code if has_padding(&view.text[mark.display.clone()]) => (0.3, 0.3),
                _ => continue,
            };
            slots.push(Attachment {
                at: mark.display.start,
                width: f64::from(ty.size * before),
            });
            slots.push(Attachment {
                at: mark.display.end - '\u{fffc}'.len_utf8(),
                width: f64::from(ty.size * after),
            });
        }
        let prefix = hang.map_or(0, |at| view.to_display(at, Affinity::Right));
        let layout = layouts.shape(&view.text, width, prefix, faces, slots)?;
        let row_height = objects
            .iter()
            .fold(ty.height, |h, (_, o)| h.max(o.height()))
            .ceil();
        let height = row_height * layout.rows().len() as f32
            + live_math
                .iter()
                .map(|pic| pic.height.ceil() + 2. * MATH_PADDING)
                .sum::<f32>();
        Ok(Self {
            view,
            x,
            y,
            width,
            ty,
            alignment: align,
            height,
            row_height,
            layout,
            runs,
            objects,
            live_math,
        })
    }
    pub(super) fn live_results(
        &self,
        origin: Point<Pixels>,
    ) -> impl Iterator<Item = (&Picture, Bounds<Pixels>)> {
        let mut y = self.top(self.layout.rows().len()) + MATH_PADDING;
        self.live_math.iter().map(move |pic| {
            let x = self.x + (self.width - pic.width) * 0.5;
            let bounds = rect(origin, x.round(), y.round(), pic.width, pic.height);
            y += pic.height.ceil() + 2. * MATH_PADDING;
            (pic, bounds)
        })
    }

    fn left(&self, row: usize) -> f32 {
        match self.alignment {
            Alignment::Center | Alignment::Right => {
                let gap = (self.width - self.layout.row(row).width() as f32).max(0.);
                self.x
                    + if self.alignment == Alignment::Right {
                        gap
                    } else {
                        gap * 0.5
                    }
            }
            _ => {
                self.x
                    + if row > 0 {
                        self.layout.continuation
                    } else {
                        0.
                    }
            }
        }
    }
    fn top(&self, row: usize) -> f32 {
        self.y + self.row_height * row as f32
    }
    pub fn row_index(&self, pos: TextPoint) -> usize {
        let at = self.view.to_display(pos.offset.0, pos.affinity);
        let rows = self.layout.rows();
        rows.partition_point(|r| r.end < at || (r.end == at && pos.affinity == Affinity::Right))
            .min(rows.len() - 1)
    }
    /// Vertical span of the selected visual lines, relative to the list item.
    pub(super) fn selection_span(&self, range: Range<usize>) -> Option<Range<f32>> {
        if range.start >= self.view.source.end || range.end <= self.view.source.start {
            return None;
        }
        let display = self.view.display_range(range);
        if display.is_empty() {
            return None;
        }
        let rows = self.layout.rows();
        let first = rows.partition_point(|r| r.end <= display.start);
        let end = rows.partition_point(|r| r.start < display.end);
        (first < end).then(|| self.top(first)..self.top(end))
    }

    pub fn position(&self, pos: TextPoint) -> Point<Pixels> {
        let row = self.row_index(pos);
        let index = self.view.to_display(pos.offset.0, pos.affinity);
        let offset = self
            .layout
            .row(row)
            .offset(index, pos.affinity == Affinity::Left) as f32;
        point(px(self.left(row) + offset), px(self.top(row)))
    }
    fn visual_row(&self, y: f32) -> usize {
        (((y - self.y) / self.row_height).floor().max(0.) as usize)
            .min(self.layout.rows().len() - 1)
    }
    pub fn hit(&self, p: Point<Pixels>) -> TextPoint {
        let row = self.visual_row(zoom::base(p.y));
        let x = zoom::base(p.x) - self.left(row);
        let native = self.layout.row(row);
        let (at, trailing) = native.hit(x.clamp(-100000., 100000.) as f64);
        let affinity = if at == native.range.start {
            Affinity::Right
        } else if trailing || at == native.range.end {
            Affinity::Left
        } else {
            Affinity::Right
        };
        let byte = self.view.to_source(at, affinity);
        TextPoint::new(byte, affinity)
    }
    /// One target per visual run, including separately shaped bidi runs.
    pub fn text_bounds(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let display = self.view.display_range(range);
        if display.is_empty() {
            return vec![];
        }
        let rows = self.layout.rows();
        let start = rows.partition_point(|r| r.end <= display.start);
        let mut boxes = Vec::new();
        for (i, row) in rows.iter().enumerate().skip(start) {
            if row.start >= display.end {
                break;
            }
            let hit = display.start.max(row.start)..display.end.min(row.end);
            for (l, r) in self.layout.row(i).selection(hit) {
                boxes.push(Bounds::new(
                    point(px(self.left(i) + l as f32), px(self.top(i))),
                    size(px((r - l) as f32), px(self.row_height)),
                ));
            }
        }
        boxes
    }
    pub fn task_bounds(&self) -> Option<Bounds<Pixels>> {
        let (range, _) = self
            .objects
            .iter()
            .find(|(_, obj)| matches!(obj, Object::Task(_)))?;
        let source = self.view.to_source(range.start, Affinity::Right);
        let pos = self.position(TextPoint::new(source, Affinity::Right));
        Some(Bounds::new(
            pos + point(px(0.), px((self.row_height - 20.) * 0.5)),
            size(px(20.), px(20.)),
        ))
    }

    fn inline_code_intervals(&self, row: &NativeRow) -> impl Iterator<Item = (f64, f64)> {
        self.view
            .decorations
            .iter()
            .filter(|mark| mark.style == Mark::Code)
            .flat_map(move |mark| {
                let r = &mark.display;
                let visible = r.start.max(row.range.start)..r.end.min(row.range.end);
                if visible.is_empty() {
                    return Vec::new();
                }
                join_code_runs(row.selection(visible))
            })
    }

    pub fn paint(
        &self,
        origin: Point<Pixels>,
        selection: &SelectionSet,
        matches: &[Range<usize>],
        window: &mut Window,
        reduce_motion: bool,
    ) {
        let mask = window.content_mask().bounds;
        for (pic, bounds) in self.live_results(origin) {
            if mask.intersects(&bounds) {
                let _ = window.paint_image(
                    bounds,
                    bounds,
                    px(0.).into(),
                    pic.image.clone(),
                    pic.frame(window, reduce_motion),
                    false,
                );
            }
        }
        let first = self.visual_row(zoom::base(mask.top() - origin.y));
        let end = self.visual_row(zoom::base(mask.bottom() - origin.y)) + 1;
        for i in first..end {
            let native = self.layout.row(i);
            let top = origin + point(px(self.left(i)), px(self.top(i)));
            let height = self.row_height;
            let baseline = (height - native.ascent() as f32 - native.descent() as f32) * 0.5
                + native.ascent() as f32;
            for mark in self
                .view
                .decorations
                .iter()
                .filter(|m| m.style == Mark::PdfReference)
            {
                let r = &mark.display;
                let visible = r.start.max(native.range.start)..r.end.min(native.range.end);
                if visible.is_empty() {
                    continue;
                }
                let size = self.ty.size;
                let color = self.ty.colors.link;
                for (left, right) in native.selection(visible) {
                    let bounds = rect(
                        top,
                        left as f32,
                        (height - size * 1.3) / 2.,
                        (right - left) as f32,
                        size * 1.3,
                    );
                    let alpha = if bounds.contains(&window.mouse_position()) {
                        31
                    } else {
                        15
                    };
                    window
                        .paint_quad(fill(bounds, rgba((color << 8) | alpha)).corner_radii(px(4.)));
                }
                if native.range.contains(&r.start) {
                    let x = native.offset(r.start, false) as f32 + 0.35 * size;
                    pdf_book(
                        window,
                        top + point(px(x), px(baseline - size * 0.85)),
                        size,
                        color,
                    );
                }
            }
            for mark in self
                .view
                .decorations
                .iter()
                .filter(|mark| mark.style == Mark::LinkPreview { external: true })
            {
                let slot = mark.display.end - '\u{fffc}'.len_utf8();
                if native.range.contains(&slot) {
                    let x = native.offset(slot, false) as f32 + 0.18 * self.ty.size;
                    external_link(
                        window,
                        top + point(px(x), px(baseline - self.ty.size * 0.70)),
                        self.ty.size * 0.68,
                        self.ty.colors.link,
                    );
                }
            }
            for (left, right) in self.inline_code_intervals(&native) {
                let bounds = rect(
                    top,
                    left as f32,
                    (height - self.ty.size - 4.) / 2.,
                    (right - left) as f32,
                    self.ty.size + 4.,
                );
                let corners = Corners::all(px(6.)).clamp_radii_for_quad_size(bounds.size);
                window.paint_quad(
                    fill(bounds, rgb(self.ty.colors.inline_code)).corner_radii(corners),
                );
            }
            let mut probe = Vec::new();
            for (r, style) in &self.runs {
                let segment = r.start.max(native.range.start)..r.end.min(native.range.end);
                if segment.is_empty() {
                    continue;
                }
                if style.strike || style.link.is_some() {
                    for (left, right) in native.selection(segment.clone()) {
                        let x = left as f32;
                        let w = (right - left) as f32;
                        if style.strike {
                            window.paint_quad(fill(
                                rect(top, x, height * 0.55 - 0.75, w, 1.5),
                                rgba((style.color << 8) | 0xad),
                            ))
                        }
                        if let Some(link) = style.link {
                            let at = top + point(px(x), px(baseline + self.ty.size * 0.16));
                            link_rule(window, at, w, link, self.ty.colors);
                        }
                    }
                }
                probe.push(text_run(segment.len(), style.font(), style.color));
            }
            // Keep the current Find result distinguishable when Find owns
            // the keyboard and its match is also the primary selection.
            for s in selection.touching(&self.view.source) {
                if s.is_empty() {
                    continue;
                }
                for (a, b) in native.selection(self.view.display_range(s.bytes())) {
                    window.paint_quad(fill(
                        rect(top, a as f32, 0., (b - a) as f32, height),
                        rgb(self.ty.colors.selected),
                    ));
                }
            }
            for range in matches {
                if range.is_empty()
                    || range.start >= self.view.source.end
                    || range.end <= self.view.source.start
                {
                    continue;
                }
                let colors = if *range == selection.primary().bytes() {
                    self.ty.colors.search_current
                } else {
                    self.ty.colors.search
                };
                for (a, b) in native.selection(self.view.display_range(range.clone())) {
                    let h = (self.ty.size * 1.4).min(height);
                    let bounds = rect(
                        top,
                        a as f32 - 0.9,
                        (height - h) / 2.,
                        (b - a) as f32 + 1.8,
                        h,
                    );
                    search_match(window, bounds, colors);
                }
            }
            if !native.range.is_empty() {
                // Use a GPUI font probe only to resolve fallback faces (including
                // emoji). Glyph IDs and origins come from the same CoreText row
                // used for hit testing, hence no independent line breaking.
                let mut sample = self.layout.row_text(i).replace('\n', " ");
                let shift = usize::from(sample.starts_with('\u{feff}'));
                if shift > 0 {
                    sample.insert(0, ' ');
                    probe[0].len += 1
                }
                let reference =
                    window
                        .text_system()
                        .shape_line(sample.into(), px(self.ty.size), &probe, None);
                let mut fonts = BTreeMap::new();
                for run in &reference.runs {
                    for glyph in &run.glyphs {
                        fonts.insert(glyph.index, run.font_id);
                    }
                }
                for glyph in native.glyphs() {
                    let at = glyph.source;
                    if at >= self.view.text.len()
                        || self.view.text[at..].starts_with(['\u{fffc}', '\n', '\t'])
                    {
                        continue;
                    }
                    let j = self.runs.partition_point(|(range, _)| range.end <= at);
                    let Some((_, style)) = self.runs.get(j) else {
                        continue;
                    };
                    let font = if glyph.font_family == style.name() {
                        window.text_system().resolve_font(&style.font())
                    } else {
                        fonts
                            .get(&(at.saturating_sub(native.range.start) + shift))
                            .copied()
                            .unwrap_or_else(|| window.text_system().resolve_font(&style.font()))
                    };
                    let pos = top + point(px(glyph.x as f32), px(baseline - glyph.y as f32));
                    if glyph.font_postscript.contains("Emoji") {
                        let _ = window.paint_emoji(
                            pos,
                            font,
                            GlyphId(glyph.id),
                            px(style.size(self.ty)),
                        );
                    } else {
                        let _ = window.paint_glyph(
                            pos,
                            font,
                            GlyphId(glyph.id),
                            px(style.size(self.ty)),
                            rgb(style.color)
                                .opacity(if style.strike { 0.68 } else { 1. })
                                .into(),
                        );
                    }
                }
            }
            for (r, obj) in &self.objects {
                if !native.range.contains(&r.start) {
                    continue;
                }
                let x = native.offset(r.start, false) as f32;
                match obj {
                    Object::Picture(pic) => {
                        let bounds = rect(
                            top,
                            x + 2.,
                            (height - pic.height) * 0.5,
                            pic.width,
                            pic.height,
                        );
                        let _ = window.paint_image(
                            bounds,
                            bounds,
                            px(0.).into(),
                            pic.image.clone(),
                            pic.frame(window, reduce_motion),
                            false,
                        );
                    }
                    Object::Task(done) => checkbox(
                        window,
                        top + point(px(x), px((height - BODY_SIZE) * 0.5)),
                        *done,
                        self.ty.colors,
                    ),
                }
            }
        }
    }
}

// Obim IconPdfResearch, in the same 16-unit coordinates as the link CSS.
fn pdf_book(window: &mut Window, origin: Point<Pixels>, size: f32, color: u32) {
    let point_at = |x: f32, y: f32| origin + point(px(x * size / 16.), px(y * size / 16.));
    let mut path = PathBuilder::stroke(px(1.25 * size / 16.));
    path.move_to(point_at(13.5, 15.));
    path.line_to(point_at(4., 15.));
    path.curve_to(point_at(2.5, 13.5), point_at(2.5, 15.));
    path.curve_to(point_at(4., 12.), point_at(2.5, 12.));
    path.line_to(point_at(13.5, 12.));
    path.line_to(point_at(13.5, 1.5));
    path.line_to(point_at(4., 1.5));
    path.curve_to(point_at(2.5, 3.), point_at(2.5, 1.5));
    path.line_to(point_at(2.5, 13.5));
    path.move_to(point_at(8., 1.5));
    path.line_to(point_at(8., 7.5));
    path.line_to(point_at(9.5, 6.5));
    path.line_to(point_at(11., 7.5));
    path.line_to(point_at(11., 1.5));
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(color));
    }
}

#[cfg(test)]
mod tests;
