//! Fit, pan and cursor-anchored zoom for image previews. Use window pixels
//! for the natural size, viewport and pointer position. Image decoding,
//! painting and gestures belong to the host.
use gpui::{Bounds, Pixels, Point, Size, point, px, size};

/// Default fits without upscaling. Actual size uses the supplied dimensions.
#[derive(Clone, Copy, Default)]
pub struct ImageViewport {
    scale: Option<f32>,
    offset: Point<Pixels>,
}

impl ImageViewport {
    pub fn is_fit(self) -> bool {
        self.scale.is_none()
    }
    pub fn is_actual(self) -> bool {
        self.scale == Some(1.)
    }

    pub fn actual() -> Self {
        Self {
            scale: Some(1.),
            ..Self::default()
        }
    }
    pub fn pan(&mut self, image: Size<Pixels>, bounds: Bounds<Pixels>, delta: Point<Pixels>) {
        self.pan_to(
            image,
            bounds,
            self.layout(image, bounds).center() - bounds.center() + delta,
        );
    }

    /// Set a drag's absolute offset relative to the center of the viewport.
    pub fn pan_to(&mut self, image: Size<Pixels>, bounds: Bounds<Pixels>, offset: Point<Pixels>) {
        self.offset = offset;
        self.offset = self.layout(image, bounds).center() - bounds.center();
    }
    fn fit(image: Size<Pixels>, bounds: Bounds<Pixels>) -> f32 {
        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
            return 1.;
        }
        (bounds.size.width / image.width)
            .min(bounds.size.height / image.height)
            .min(1.)
    }
    pub fn scale(self, image: Size<Pixels>, bounds: Bounds<Pixels>) -> f32 {
        self.scale.unwrap_or_else(|| Self::fit(image, bounds))
    }
    pub fn layout(self, image: Size<Pixels>, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let scale = self.scale(image, bounds);
        let size = size(image.width * scale, image.height * scale);
        let clamp = |v: Pixels, w: Pixels, available: Pixels| {
            let limit = ((w - available) * 0.5).max(px(0.));
            v.clamp(-limit, limit)
        };
        let offset = point(
            clamp(self.offset.x, size.width, bounds.size.width),
            clamp(self.offset.y, size.height, bounds.size.height),
        );
        Bounds::new(
            bounds.center() + offset - point(size.width * 0.5, size.height * 0.5),
            size,
        )
    }
    pub fn zoom(
        &mut self,
        image: Size<Pixels>,
        bounds: Bounds<Pixels>,
        at: Point<Pixels>,
        factor: f32,
    ) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        let old = self.scale(image, bounds);
        let new = (old * factor).clamp(Self::fit(image, bounds).min(0.1), 8.);
        let delta = at - self.layout(image, bounds).center();
        self.scale = Some(new);
        self.pan_to(
            image,
            bounds,
            at - bounds.center() - point(delta.x * (new / old), delta.y * (new / old)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::ImageViewport as View;
    use gpui::{Bounds, point, px, size};
    #[test]
    fn tiny_fit_survives_zooming_out_without_jumping_in() {
        let image = size(px(5000.), px(500.));
        let viewport = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(130.)));
        let mut v = View::default();
        for factor in [f32::NAN, -1., 0., 0.9] {
            v.zoom(image, viewport, viewport.center(), factor);
            assert_eq!(v.layout(image, viewport).size.width, px(200.));
        }
    }

    #[test]
    fn fit_and_zoom_anchor_the_cursor_and_clamp_pan() {
        let image = size(px(1600.), px(900.));
        let viewport = Bounds::new(point(px(60.), px(90.)), size(px(800.), px(450.)));
        let mut v = View::default();
        assert_eq!(v.layout(image, viewport), viewport);
        assert_eq!(View::fit(size(px(100.), px(100.)), viewport), 1.);
        let at = viewport.center() + point(px(100.), px(-60.));
        v.zoom(image, viewport, at, 1.1);
        let shown = v.layout(image, viewport);
        assert!((shown.size.width - px(880.)).abs() < px(0.01));
        let before = at - viewport.origin;
        let after = at - shown.origin;
        assert!((before.x * 1.1 - after.x).abs() < px(0.01));
        assert!((before.y * 1.1 - after.y).abs() < px(0.01));
        v.zoom(image, viewport, at, 1000.);
        assert_eq!(v.scale, Some(8.));
        v.offset = point(px(100000.), px(-100000.));
        let shown = v.layout(image, viewport);
        assert_eq!(shown.left(), viewport.left());
        assert_eq!(shown.bottom(), viewport.bottom());
        v.zoom(image, viewport, at, 0.00001);
        assert_eq!(v.scale, Some(0.1));
        assert_eq!(v.layout(image, viewport).center(), viewport.center());
    }
}
