//! Coordinates sent to the reader are fractions of the rotated crop box.
//! They are independent of Retina scale, zoom and pane width.
use crate::{
    MAX_PAGES, Point,
    geometry::{self, Quad},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Position {
    pub page: usize,
    pub x: f32,
    pub y: Option<f32>,
    pub zoom: Zoom,
    pub spread: Spread,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<SidePanel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidePanel {
    Outline,
    Highlights,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Zoom {
    #[default]
    Width,
    Page,
    Scale(f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Spread {
    #[default]
    Single,
    Odd,
    Even,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

const GAP: f32 = 12.;
const MARGIN: f32 = 16.;

impl Default for Position {
    fn default() -> Self {
        Self {
            page: 0,
            x: 0.5,
            y: None,
            zoom: Zoom::Width,
            spread: Spread::Single,
            sidebar: None,
        }
    }
}

impl Position {
    /// An explicit page jump is top aligned. Manual scrolling stores a
    /// normalized anchor under the viewport center, including inter-page gaps.
    pub fn jump(&mut self, index: usize) {
        self.page = index;
        self.y = None;
        self.x = 0.5;
    }
}

impl Size {
    /// A finite, renderable PDF page in points, after cropping and rotation.
    pub fn valid(self) -> bool {
        [self.width, self.height]
            .iter()
            .all(|v| (1.0..=100_000.).contains(v))
            && (0.01..=100.).contains(&(self.width / self.height))
    }
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x <= self.x + self.w && y <= self.y + self.h
    }
    pub fn project(self, area: Rect) -> Self {
        Self {
            x: self.x + self.w * area.x,
            y: self.y + self.h * area.y,
            w: self.w * area.w,
            h: self.h * area.h,
        }
    }
}

struct Placement {
    // Relative to the horizontal center of the document. Use doubles for
    // cumulative heights, so long technical books retain subpixel scrolling.
    x: f32,
    y: f64,
    width: f32,
    height: f32,
    scale: f32,
}

pub struct Layout {
    pages: Vec<Placement>,
    viewport: Size,
    width: f32,
    height: f64,
    x: f32,
    y: f64,
    position: Position,
}

impl Layout {
    /// Build a measured layout. Zero-sized views can occur before a host
    /// finishes measuring a pane, so the caller may need to defer layout.
    pub fn new(sizes: &[Size], viewport: Size, mut position: Position) -> Option<Self> {
        if sizes.is_empty()
            || sizes.len() > MAX_PAGES
            || !sizes.iter().all(|s| s.valid())
            || ![viewport.width, viewport.height]
                .iter()
                .all(|v| v.is_finite() && *v > 0.)
            || matches!(position.zoom, Zoom::Scale(v) if !v.is_finite())
        {
            return None;
        }
        position.page = position.page.min(sizes.len() - 1);
        let mut pages = Vec::with_capacity(sizes.len());
        let mut y = f64::from(MARGIN);
        let mut width = viewport.width;
        while pages.len() < sizes.len() {
            let first = pages.len();
            let pair = match position.spread {
                Spread::Single => false,
                Spread::Odd => true,
                Spread::Even => first != 0,
            } && first + 1 < sizes.len();
            let row = &sizes[first..=first + usize::from(pair)];
            let gap = if pair { GAP } else { 0. };
            let w = row.iter().map(|s| s.width).sum::<f32>();
            let h = row.iter().map(|s| s.height).fold(0., f32::max);
            let fit = (viewport.width - 2. * MARGIN - gap) / w;
            let scale = match position.zoom {
                Zoom::Width => fit,
                Zoom::Page => fit.min((viewport.height - 2. * MARGIN) / h),
                Zoom::Scale(value) => value,
            }
            .clamp(0.25, 5.);
            let row_width = w * scale + gap;
            let mut x = -row_width / 2.;
            width = width.max(row_width + 2. * MARGIN);
            for size in row {
                pages.push(Placement {
                    x,
                    y,
                    width: size.width * scale,
                    height: size.height * scale,
                    scale,
                });
                x += size.width * scale + gap;
            }
            y += f64::from(h * scale + GAP);
        }
        let height = (y + f64::from(MARGIN - GAP)).max(f64::from(viewport.height));
        let mut result = Self {
            pages,
            viewport,
            width,
            height,
            x: 0.,
            y: 0.,
            position,
        };
        result.reposition(position);
        Some(result)
    }

    pub fn viewport(&self) -> Size {
        self.viewport
    }

    pub fn x(&self) -> f32 {
        self.x
    }

    pub fn y(&self) -> f64 {
        self.y
    }

    pub fn position(&self) -> Position {
        self.position
    }

    /// Scrolling and page jumps leave all the measured page rectangles
    /// unchanged. Keep those allocations and only move the viewport.
    pub fn reposition(&mut self, mut position: Position) {
        // Zoom and spread changes require new measurements.
        position.zoom = self.position.zoom;
        position.spread = self.position.spread;
        if !position.x.is_finite() {
            position.x = 0.5;
        }
        position.y = position.y.filter(|y| y.is_finite());
        position.page = position.page.min(self.pages.len() - 1);
        let current = &self.pages[position.page];
        let x = self.width * position.x.clamp(0., 1.) - self.viewport.width / 2.;
        let y = match position.y {
            None => current.y - f64::from(MARGIN),
            Some(ratio) => {
                current.y
                    + f64::from(ratio.clamp(-32., 32.) * current.height - self.viewport.height / 2.)
            }
        };
        (self.x, self.y) = self.clamp(x, y);
        self.position = position;
    }

    fn clamp(&self, x: f32, y: f64) -> (f32, f64) {
        (
            x.clamp(0., (self.width - self.viewport.width).max(0.)),
            y.clamp(0., (self.height - f64::from(self.viewport.height)).max(0.)),
        )
    }

    pub fn scale(&self) -> f32 {
        self.pages[self.position.page].scale
    }

    /// Get a rectangle for a known page, for example an index from `visible`.
    /// Use `page_rect` when dealing with an untrusted page number.
    pub fn rect(&self, index: usize) -> Rect {
        let p = &self.pages[index];
        Rect {
            x: self.width / 2. + p.x - self.x,
            y: (p.y - self.y) as f32,
            w: p.width,
            h: p.height,
        }
    }

    pub fn page_rect(&self, index: usize) -> Option<Rect> {
        (index < self.pages.len()).then(|| self.rect(index))
    }

    /// Convert viewport points to normalized coordinates. Use strict hits
    /// for new strokes and allow clamping for a continuing selection.
    pub fn hit(&self, x: f32, y: f32, strict: bool) -> Option<Point> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let page = self.nearest(x, y);
        let rect = self.rect(page);
        if strict && !rect.contains(x, y) {
            return None;
        }
        Some(Point {
            page,
            x: ((x - rect.x) / rect.w).clamp(0., 1.),
            y: ((y - rect.y) / rect.h).clamp(0., 1.),
        })
    }

    /// Position a page-local point in the viewport, including offscreen pages.
    pub fn viewport_point(&self, point: Point) -> Option<(f32, f32)> {
        let r = self.page_rect(point.page)?;
        if !point.in_bounds() {
            return None;
        }
        Some((r.x + r.w * point.x, r.y + r.h * point.y))
    }

    /// Binary search by row tops rather than page bottoms. The second page
    /// in a spread may be much shorter than the first.
    pub fn visible(&self) -> std::ops::Range<usize> {
        let first = self
            .pages
            .partition_point(|p| p.y < self.y)
            .saturating_sub(2);
        let last = self
            .pages
            .partition_point(|p| p.y < self.y + f64::from(self.viewport.height));
        let mut visible = first..last.min(self.pages.len());
        while !visible.is_empty() {
            let r = self.rect(visible.start);
            if r.y + r.h >= 0. {
                break;
            }
            visible.start += 1;
        }
        visible
    }

    pub fn nearest(&self, x: f32, y: f32) -> usize {
        let start = self.pages.partition_point(|p| p.y <= self.y + f64::from(y));
        let mut best = self.position.page;
        let mut distance = f32::INFINITY;
        for index in start.saturating_sub(2)..(start + 2).min(self.pages.len()) {
            let rect = self.rect(index);
            let dx = x - x.clamp(rect.x, rect.x + rect.w);
            let dy = y - y.clamp(rect.y, rect.y + rect.h);
            let d = dx * dx + dy * dy;
            if d < distance || (d == distance && index == self.position.page) {
                best = index;
                distance = d;
            }
        }
        best
    }

    pub fn scroll(&self, dx: f32, dy: f64) -> Position {
        if !dx.is_finite() || !dy.is_finite() {
            return self.position;
        }
        let (x, y) = self.clamp(self.x + dx, self.y + dy);
        if x == self.x && y == self.y {
            return self.position;
        }
        let page = self.nearest(
            x - self.x + self.viewport.width / 2.,
            (y - self.y) as f32 + self.viewport.height / 2.,
        );
        self.anchor(page, x, y)
    }

    fn anchor(&self, page: usize, x: f32, y: f64) -> Position {
        let p = &self.pages[page];
        Position {
            page,
            x: (x + self.viewport.width / 2.) / self.width,
            y: Some(((y - p.y) + f64::from(self.viewport.height / 2.)) as f32 / p.height),
            ..self.position
        }
    }

    pub fn reveal(&self, page: usize, mark: Rect) -> Position {
        let Some(p) = self.pages.get(page) else {
            return self.position;
        };
        if ![mark.x, mark.y, mark.w, mark.h]
            .iter()
            .all(|v| v.is_finite())
        {
            return self.position;
        }
        let (x, y) = self.clamp(
            self.width / 2. + p.x + (mark.x + mark.w / 2.) * p.width - self.viewport.width / 2.,
            p.y + f64::from((mark.y + mark.h / 2.) * p.height - self.viewport.height * 0.42),
        );
        self.anchor(page, x, y)
    }

    /// Center the whole passage when it fits. On a long or wide passage
    /// start at its first visible line so a reader can continue in order.
    pub fn reveal_passage(&self, index: usize, quads: &[Quad]) -> Option<Position> {
        let mut region = geometry::bounds(quads)?;
        let page = self.page_rect(index)?;
        if region.h * page.h > self.viewport.height * 0.8 || region.w * page.w > self.viewport.width
        {
            region = quads.iter().find_map(|q| q.visible())?;
        }
        Some(self.reveal(index, region))
    }

    pub fn zoom_at(&self, sizes: &[Size], zoom: Zoom, x: f32, y: f32) -> Position {
        let page = self.nearest(x, y);
        let old = self.rect(page);
        if !x.is_finite() || !y.is_finite() || sizes.len() != self.pages.len() {
            return self.position;
        }
        let Some(next) = Self::new(
            sizes,
            self.viewport,
            Position {
                zoom,
                ..self.position
            },
        ) else {
            return self.position;
        };
        let p = &next.pages[page];
        let (x, y) = next.clamp(
            next.width / 2. + p.x + (x - old.x) / old.w * p.width - x,
            p.y + f64::from((y - old.y) / old.h * p.height - y),
        );
        next.anchor(self.position.page, x, y)
    }
}

impl Layout {
    pub fn bar(&self, vertical: bool) -> Option<(f32, f32, f32, f64)> {
        let (track, total, at) = if vertical {
            (self.viewport.height, self.height, self.y)
        } else {
            (
                self.viewport.width,
                f64::from(self.width),
                f64::from(self.x),
            )
        };
        if total <= f64::from(track) + 0.01 || track <= 28. {
            return None;
        }
        let length = (track * track / total as f32).max(28.).min(track - 1.);
        let offset = (at / (total - f64::from(track))) as f32 * (track - length);
        Some((offset, length, track, total))
    }
}
