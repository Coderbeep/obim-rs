//! World coordinates are doubles. Subtract the camera center before converting
//! to display pixels so dragging a long way from the origin retains precision.
use std::ops::{Add, Div, Mul, Sub};

pub(crate) const MAX_COORDINATE: f64 = 1e12;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

pub const fn pt(x: f64, y: f64) -> Pt {
    Pt { x, y }
}

impl Add for Pt {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        pt(self.x + b.x, self.y + b.y)
    }
}

impl Sub for Pt {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        pt(self.x - b.x, self.y - b.y)
    }
}

impl Mul<f64> for Pt {
    type Output = Self;
    fn mul(self, s: f64) -> Self {
        pt(self.x * s, self.y * s)
    }
}

impl Div<f64> for Pt {
    type Output = Self;
    fn div(self, s: f64) -> Self {
        pt(self.x / s, self.y / s)
    }
}

impl Pt {
    pub fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    pub fn round(self) -> Self {
        pt(self.x.round(), self.y.round())
    }

    fn dot(self, b: Self) -> f64 {
        self.x * b.x + self.y * b.y
    }

    pub(crate) fn segment_distance(self, a: Self, b: Self) -> f64 {
        let v = b - a;
        let t = (self - a).dot(v) / v.dot(v).max(f64::EPSILON);
        (self - (a + v * t.clamp(0., 1.))).length()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub min: Pt,
    pub max: Pt,
}

impl Rect {
    pub fn new(a: Pt, b: Pt) -> Self {
        Self {
            min: pt(a.x.min(b.x), a.y.min(b.y)),
            max: pt(a.x.max(b.x), a.y.max(b.y)),
        }
    }

    pub fn centered(center: Pt, size: Pt) -> Self {
        Self::new(center - size / 2., center + size / 2.)
    }

    pub fn center(self) -> Pt {
        (self.min + self.max) / 2.
    }

    pub fn size(self) -> Pt {
        self.max - self.min
    }

    pub fn translated(self, d: Pt) -> Self {
        Self::new(self.min + d, self.max + d)
    }

    pub fn expand(self, d: f64) -> Self {
        Self::new(self.min - pt(d, d), self.max + pt(d, d))
    }

    pub fn union(self, b: Self) -> Self {
        Self {
            min: pt(self.min.x.min(b.min.x), self.min.y.min(b.min.y)),
            max: pt(self.max.x.max(b.max.x), self.max.y.max(b.max.y)),
        }
    }

    pub fn intersects(self, b: Self) -> bool {
        self.min.x <= b.max.x
            && self.max.x >= b.min.x
            && self.min.y <= b.max.y
            && self.max.y >= b.min.y
    }

    pub fn contains(self, p: Pt) -> bool {
        self.min.x <= p.x && p.x <= self.max.x && self.min.y <= p.y && p.y <= self.max.y
    }

    pub fn anchor(self, side: Side) -> Pt {
        let n = side.normal();
        self.center() + pt(self.size().x * n.x, self.size().y * n.y) / 2.
    }

    pub fn side_toward(self, p: Pt) -> Side {
        let d = p - self.center();
        if d.x.abs() * self.size().y >= d.y.abs() * self.size().x {
            if d.x < 0. { Side::Left } else { Side::Right }
        } else if d.y < 0. {
            Side::Top
        } else {
            Side::Bottom
        }
    }

    pub fn corner(self, handle: Pt) -> Pt {
        pt(
            if handle.x < 0. {
                self.min.x
            } else {
                self.max.x
            },
            if handle.y < 0. {
                self.min.y
            } else {
                self.max.y
            },
        )
    }

    pub fn resized(self, handle: Pt, delta: Pt, proportional: bool) -> Self {
        let fixed = self.corner(handle * -1.);
        let mut size = self.size() + pt(delta.x * handle.x, delta.y * handle.y);
        if proportional {
            let ratio = (size.dot(self.size()) / self.size().dot(self.size()))
                .max(64. / self.size().x)
                .max(44. / self.size().y);
            size = self.size() * ratio;
        }
        let corner = fixed + pt(size.x.max(64.) * handle.x, size.y.max(44.) * handle.y);
        Self::new(fixed, corner.round())
    }
}

pub const CORNERS: [Pt; 4] = [pt(-1., -1.), pt(1., -1.), pt(1., 1.), pt(-1., 1.)];

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Top,
    Right,
    Bottom,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Left, Self::Top, Self::Right, Self::Bottom];
    pub fn normal(self) -> Pt {
        match self {
            Self::Left => pt(-1., 0.),
            Self::Top => pt(0., -1.),
            Self::Right => pt(1., 0.),
            Self::Bottom => pt(0., 1.),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Curve(pub [Pt; 4]);

impl Curve {
    pub fn between(a: Pt, from: Side, b: Pt, to: Side) -> Self {
        let reach = ((a - b).length() * 0.45).clamp(32., 320.);
        Self([a, a + from.normal() * reach, b + to.normal() * reach, b])
    }

    pub fn bounds(self) -> Rect {
        let [a, b, c, d] = self.0;
        Rect::new(a, b).union(Rect::new(c, d))
    }

    pub fn at(self, t: f64) -> Pt {
        let [a, b, c, d] = self.0;
        let s = 1. - t;
        a * (s * s * s) + b * (3. * s * s * t) + c * (3. * s * t * t) + d * (t * t * t)
    }

    fn halves(self) -> [Self; 2] {
        let [a, b, c, d] = self.0;
        let ab = (a + b) / 2.;
        let bc = (b + c) / 2.;
        let cd = (c + d) / 2.;
        let left = (ab + bc) / 2.;
        let right = (bc + cd) / 2.;
        let mid = (left + right) / 2.;
        [Self([a, ab, left, mid]), Self([mid, right, cd, d])]
    }

    /// Keep very distant endpoints out of the floating-point GPU path.
    /// The convex hull of each subdivision is a conservative rejection test.
    pub fn visible(self, clip: Rect, draw: &mut impl FnMut(Self)) {
        let bounds = self.bounds();
        if !bounds.intersects(clip) {
            return;
        }
        let size = bounds.size();
        let window = clip.size();
        if size.x.max(size.y) > window.x.max(window.y).max(1.) * 3. {
            for half in self.halves() {
                half.visible(clip, draw);
            }
        } else {
            draw(self);
        }
    }

    pub fn near(self, p: Pt, radius: f64) -> bool {
        if !self.bounds().expand(radius).contains(p) {
            return false;
        }
        let [a, b, c, d] = self.0;
        let flat = b.segment_distance(a, d).max(c.segment_distance(a, d));
        if flat <= radius.max(0.01) * 0.1 {
            p.segment_distance(a, d) <= radius
        } else {
            self.halves().iter().any(|curve| curve.near(p, radius))
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub center: Pt,
    pub zoom: f64,
    pub size: Pt,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            center: Pt::default(),
            zoom: 1.,
            size: Pt::default(),
        }
    }
}

impl Camera {
    pub fn world(self, local: Pt) -> Pt {
        self.center + (local - self.size / 2.) / self.zoom
    }

    pub fn screen(self, world: Pt) -> Pt {
        (world - self.center) * self.zoom + self.size / 2.
    }

    pub fn visible(self) -> Rect {
        Rect::centered(self.center, self.size / self.zoom)
    }

    /// Accelerate toward the viewport edge at a fixed screen speed. Outside
    /// the pane a drag must never keep scrolling behind another document.
    pub fn edge_step(self, local: Pt) -> Pt {
        if !Rect::new(Pt::default(), self.size).contains(local) {
            return Pt::default();
        }
        let axis = |position: f64, extent: f64| {
            let margin = 36_f64.min(extent / 4.).max(1.);
            let ramp = |distance: f64| (1. - distance / margin).max(0.).powi(2);
            ramp(extent - position) - ramp(position)
        };
        pt(axis(local.x, self.size.x), axis(local.y, self.size.y)) * (14. / self.zoom)
    }

    pub fn zoom_at(&mut self, local: Pt, factor: f64) {
        if factor.is_finite() && factor > 0. {
            let focus = self.world(local);
            self.zoom = (self.zoom * factor).clamp(0.001, 5.);
            self.center = self.center + (focus - self.world(local));
        }
    }

    pub fn fit(&mut self, bounds: Option<Rect>, initial: bool) {
        let Some(bounds) = bounds else {
            self.zoom = 1.;
            self.center = Pt::default();
            return;
        };
        let available = self.size - pt(96., 156.);
        self.center = bounds.center();
        self.zoom = (available.x.max(self.size.x * 0.6) / bounds.size().x.max(1.))
            .min(available.y.max(self.size.y * 0.6) / bounds.size().y.max(1.))
            .clamp(0.001, if initial { 1. } else { 2. });
    }

    /// Use a power of two lattice so every surviving dot stays at the same
    /// world location across a change in density.
    pub fn grid(self) -> (Pt, f64) {
        let scale = self.zoom * 24.;
        let step = scale * 2f64.powf((18. / scale).log2().ceil());
        let origin = self.screen(Pt::default());
        (
            pt(origin.x.rem_euclid(step), origin.y.rem_euclid(step)),
            step,
        )
    }
}

/// A packed bounding volume hierarchy. Long wires and enormous groups cost
/// one entry each. Results are returned in original JSON paint order.
#[derive(Debug, Default)]
pub struct Index {
    tree: Vec<Branch>,
    items: Vec<(Rect, usize)>,
    // JSON row -> (position in the packed array, containing leaf).
    // Missing endpoints can leave holes in the wire index.
    positions: Vec<(usize, usize)>,
    refits: usize,
}

#[derive(Debug)]
struct Branch {
    parent: Option<usize>,
    rect: Rect,
    range: std::ops::Range<usize>,
    children: Option<[usize; 2]>,
}

impl Index {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn pending(&self) -> &[(Rect, usize)] {
        &self.items[self.tree.first().map_or(0, |root| root.range.end)..]
    }

    /// Appends leave existing leaves untouched. The short tail is scanned
    /// directly until it is large enough to fold into the packed tree.
    pub(crate) fn extend(&mut self, items: impl IntoIterator<Item = (Rect, usize)>) {
        for (r, i) in items {
            if self.positions.len() <= i {
                self.positions.resize(i + 1, (usize::MAX, 0));
            }
            self.positions[i] = (self.items.len(), usize::MAX);
            self.items.push((r, i));
        }
        if self.pending().len() >= 128 {
            self.rebuild();
        }
    }

    fn rebuild(&mut self) {
        self.tree.clear();
        self.refits = 0;
        if !self.items.is_empty() {
            self.partition(0, self.items.len(), None);
        }
    }

    pub(crate) fn build(items: impl Iterator<Item = (Rect, usize)>) -> Self {
        let mut index = Self {
            items: items.collect(),
            ..Self::default()
        };
        if let Some(max) = index.items.iter().map(|(_, i)| *i).max() {
            index.positions.resize(max + 1, (usize::MAX, 0));
            index.partition(0, index.items.len(), None);
        }
        index
    }

    fn partition(&mut self, start: usize, end: usize, parent: Option<usize>) -> usize {
        let slice = &mut self.items[start..end];
        let rect = slice.iter().map(|(r, _)| *r).reduce(Rect::union).unwrap();
        let id = self.tree.len();
        self.tree.push(Branch {
            parent,
            rect,
            range: start..end,
            children: None,
        });
        if end - start > 12 {
            let x = rect.size().x >= rect.size().y;
            let key = |r: Rect| if x { r.center().x } else { r.center().y };
            let mid = (start + end) / 2;
            slice.select_nth_unstable_by(mid - start, |a, b| key(a.0).total_cmp(&key(b.0)));
            self.tree[id].children = Some([
                self.partition(start, mid, Some(id)),
                self.partition(mid, end, Some(id)),
            ]);
        } else {
            for (offset, &(_, i)) in slice.iter().enumerate() {
                self.positions[i] = (start + offset, id);
            }
        }
        id
    }

    /// Refit the leaf and its ancestors on small moves. Occasionally
    /// repartition after many moves so distant edits cannot ruin locality.
    pub(crate) fn update(&mut self, changes: &[(usize, Rect)]) {
        if changes.is_empty() {
            return;
        }
        self.refits += changes.len();
        let rebuild = self.refits >= (self.items.len() / 4).max(64);
        for &(i, rect) in changes {
            let (position, leaf) = self.positions[i];
            debug_assert_eq!(self.items[position].1, i);
            self.items[position].0 = rect;
            if rebuild || leaf == usize::MAX {
                continue;
            }
            let mut next = Some(leaf);
            while let Some(id) = next {
                let branch = &self.tree[id];
                let bounds = if let Some([a, b]) = branch.children {
                    self.tree[a].rect.union(self.tree[b].rect)
                } else {
                    self.items[branch.range.clone()]
                        .iter()
                        .map(|(r, _)| *r)
                        .reduce(Rect::union)
                        .unwrap()
                };
                if branch.rect == bounds {
                    break;
                }
                next = branch.parent;
                self.tree[id].rect = bounds;
            }
        }
        if rebuild {
            self.rebuild();
        }
    }

    pub fn bounds(&self) -> Option<Rect> {
        self.tree
            .first()
            .map(|b| b.rect)
            .into_iter()
            .chain(self.pending().iter().map(|(r, _)| *r))
            .reduce(Rect::union)
    }

    pub fn query(&self, rect: Rect) -> Vec<usize> {
        let mut out = Vec::new();
        if !self.tree.is_empty() {
            self.collect(0, rect, &mut out);
        }
        out.extend(
            self.pending()
                .iter()
                .filter_map(|(r, i)| rect.intersects(*r).then_some(*i)),
        );
        out.sort_unstable();
        out
    }

    fn collect(&self, id: usize, rect: Rect, out: &mut Vec<usize>) {
        let branch = &self.tree[id];
        if !rect.intersects(branch.rect) {
            return;
        }
        if let Some([a, b]) = branch.children {
            self.collect(a, rect, out);
            self.collect(b, rect, out);
        } else {
            out.extend(
                self.items[branch.range.clone()]
                    .iter()
                    .filter_map(|(r, i)| rect.intersects(*r).then_some(*i)),
            );
        }
    }
}
