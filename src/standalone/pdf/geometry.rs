//! QuadPoints are stored in PDF user space. Hit testing and overlays use
//! fractions of the rotated crop box. Keep the four corners through both
//! transforms, including for sloping baselines and rotated pages.
use super::layout::{Rect, Size};

#[derive(Clone, Copy)]
pub(super) struct Projection {
    pub matrix: [f64; 6],
    pub size: Size,
}

impl Projection {
    pub fn view(self, q: Quad) -> Quad {
        let [a, b, c, d, tx, ty] = self.matrix;
        q.map(|x, y| {
            let (x, y) = (f64::from(x), f64::from(y));
            (
                (a * x + c * y + tx) as f32 / self.size.width,
                1. - (b * x + d * y + ty) as f32 / self.size.height,
            )
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Quad(pub [f32; 8]);

impl Quad {
    pub fn from_rect(r: Rect) -> Self {
        Self([
            r.x,
            r.y,
            r.x + r.w,
            r.y,
            r.x,
            r.y + r.h,
            r.x + r.w,
            r.y + r.h,
        ])
    }

    pub fn map(self, f: impl Fn(f32, f32) -> (f32, f32)) -> Self {
        let mut out = self;
        for xy in out.0.as_chunks_mut::<2>().0 {
            (xy[0], xy[1]) = f(xy[0], xy[1]);
        }
        out
    }

    pub fn bounds(self) -> Rect {
        let mut r = Rect {
            x: self.0[0],
            y: self.0[1],
            w: self.0[0],
            h: self.0[1],
        };
        for xy in self.0.as_chunks::<2>().0.iter().skip(1) {
            r.x = r.x.min(xy[0]);
            r.y = r.y.min(xy[1]);
            r.w = r.w.max(xy[0]);
            r.h = r.h.max(xy[1]);
        }
        r.w -= r.x;
        r.h -= r.y;
        r
    }

    pub fn visible(self) -> Option<Rect> {
        let r = self.bounds();
        let x = r.x.max(0.);
        let y = r.y.max(0.);
        let w = (r.x + r.w).min(1.) - x;
        let h = (r.y + r.h).min(1.) - y;
        (w > 0. && h > 0.).then_some(Rect { x, y, w, h })
    }

    pub fn center(self) -> (f32, f32) {
        let r = self.bounds();
        (r.x + r.w * 0.5, r.y + r.h * 0.5)
    }

    pub fn valid(self) -> bool {
        self.0
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 10_000_000.)
            && (self.cross(0, 2, 4).abs() + self.cross(0, 2, 6).abs()) > 0.
    }

    fn cross(self, i: usize, j: usize, k: usize) -> f32 {
        let q = self.0;
        (q[j] - q[i]) * (q[k + 1] - q[i + 1]) - (q[j + 1] - q[i + 1]) * (q[k] - q[i])
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        if !self.bounds().contains(x, y) {
            return false;
        }
        // Both Z-order and perimeter order occur in real PDFs. Try each
        // triangle of the convex hull, excluding degenerate triangles.
        let q = self.0;
        let edge = |i: usize, j: usize| {
            (q[j] - q[i]) * (y - q[i + 1]) - (q[j + 1] - q[i + 1]) * (x - q[i])
        };
        [(0, 2, 4), (0, 2, 6), (0, 4, 6), (2, 4, 6)]
            .into_iter()
            .any(|(i, j, k)| {
                let sign = self.cross(i, j, k);
                sign != 0.
                    && [edge(i, j), edge(j, k), edge(k, i)]
                        .iter()
                        .all(|v| v * sign >= 0.)
            })
    }

    // Only coalesce PDF.js glyphs on the same baseline. In particular,
    // a synthetic space between two columns must not paint the gutter.
    pub fn extend(&mut self, next: Self) -> bool {
        let a = self.0;
        let b = next.0;
        let height = (a[4] - a[0]).hypot(a[5] - a[1]);
        let dx = a[2] - a[0];
        let dy = a[3] - a[1];
        let width = dx.hypot(dy);
        if height == 0. || width == 0. || (b[2] - b[0]) * dx + (b[3] - b[1]) * dy <= 0. {
            return false;
        }
        let close = |i: usize, j: usize| {
            let x = b[j] - a[i];
            let y = b[j + 1] - a[i + 1];
            (x * dy - y * dx).abs() <= 0.06 * height * width && x.hypot(y) < 0.65 * height
        };
        if (b[2] - a[2]) * dx + (b[3] - a[3]) * dy > 0. && close(2, 0) && close(6, 4) {
            self.0[2..4].copy_from_slice(&b[2..4]);
            self.0[6..8].copy_from_slice(&b[6..8]);
        } else if (b[0] - a[0]) * dx + (b[1] - a[1]) * dy < 0. && close(0, 2) && close(4, 6) {
            self.0[..2].copy_from_slice(&b[..2]);
            self.0[4..6].copy_from_slice(&b[4..6]);
        } else {
            return false;
        }
        true
    }
}

pub(super) fn bounds(quads: &[Quad]) -> Option<Rect> {
    quads.iter().filter_map(|q| q.visible()).reduce(|a, b| {
        let x = a.x.min(b.x);
        let y = a.y.min(b.y);
        Rect {
            x,
            y,
            w: (a.x + a.w).max(b.x + b.w) - x,
            h: (a.y + a.h).max(b.y + b.h) - y,
        }
    })
}
