//! Workspace zoom factor shared by the editor surface and workspace chrome.
//!
//! Values intentionally match Obim: a factor from 0.5 to 2.0 in steps of 0.1.
//! Factor 1 is the default and produces pixel-for-pixel identical geometry.
use std::cell::Cell;

use gpui::{Bounds, Pixels, Point, Size, px as gpui_px};

pub const DEFAULT_ZOOM_FACTOR: f32 = 1.0;
pub const MIN_ZOOM_FACTOR: f32 = 0.5;
pub const MAX_ZOOM_FACTOR: f32 = 2.0;
pub const ZOOM_STEP: f32 = 0.1;

thread_local! {
    static FACTOR: Cell<f32> = const { Cell::new(DEFAULT_ZOOM_FACTOR) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// Normalize a stored zoom factor the same way Obim does: reject non-finite
/// values, clamp to the supported bounds, and round to the nearest tenth.
pub fn normalize(value: f64) -> Option<f32> {
    if !value.is_finite() {
        return None;
    }
    let clamped = value.clamp(MIN_ZOOM_FACTOR as f64, MAX_ZOOM_FACTOR as f64);
    let rounded = (clamped * 10.0).round() / 10.0;
    Some(rounded as f32)
}

pub fn factor() -> f32 {
    FACTOR.with(Cell::get)
}

/// Monotonic token that changes whenever the effective factor changes. Views
/// use it to discard layout caches shaped at the previous scale.
pub fn generation() -> u64 {
    GENERATION.with(Cell::get)
}

pub fn set(factor: f32) -> f32 {
    let normalized = normalize(factor as f64).unwrap_or(DEFAULT_ZOOM_FACTOR);
    let changed = FACTOR.with(|current| {
        let previous = current.get();
        if previous != normalized {
            current.set(normalized);
            true
        } else {
            false
        }
    });
    if changed {
        GENERATION.with(|generation| generation.set(generation.get().wrapping_add(1)));
    }
    normalized
}

pub fn reset() -> f32 {
    set(DEFAULT_ZOOM_FACTOR)
}

pub fn zoom_in() -> f32 {
    set(factor() + ZOOM_STEP)
}

pub fn zoom_out() -> f32 {
    set(factor() - ZOOM_STEP)
}

/// Convert a logical (base) length into actual window pixels.
pub fn px(base: f32) -> Pixels {
    gpui_px(base * factor())
}

/// Convert an actual window pixel length into logical (base) units.
pub fn base(actual: Pixels) -> f32 {
    f32::from(actual) / factor()
}

/// Convert actual window pixels into logical units as Pixels.
pub fn base_px(actual: Pixels) -> Pixels {
    gpui_px(base(actual))
}

/// Convert a logical point expressed with base pixel types into actual pixels.
pub fn actual_point(point: Point<Pixels>) -> Point<Pixels> {
    Point {
        x: gpui_px(f32::from(point.x) * factor()),
        y: gpui_px(f32::from(point.y) * factor()),
    }
}

/// Convert an actual window-space point into logical units.
pub fn base_point(point: Point<Pixels>) -> Point<Pixels> {
    Point {
        x: base_px(point.x),
        y: base_px(point.y),
    }
}

/// Convert an actual window-space size into logical units.
pub fn base_size(size: Size<Pixels>) -> Size<Pixels> {
    Size {
        width: base_px(size.width),
        height: base_px(size.height),
    }
}

/// Convert actual window-space bounds into logical units.
pub fn base_bounds(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(base_point(bounds.origin), base_size(bounds.size))
}

/// Scale a logical dashed/solid pixel value for APIs expecting Pixels.
pub fn line(base: f32) -> Pixels {
    px(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    use gpui::{point, size};

    #[test]
    fn normalization_clamps_and_rounds_like_obim() {
        assert_eq!(normalize(1.0), Some(1.0));
        assert_eq!(normalize(1.24), Some(1.2));
        assert_eq!(normalize(1.26), Some(1.3));
        assert_eq!(normalize(0.1), Some(0.5));
        assert_eq!(normalize(9.0), Some(2.0));
        assert_eq!(normalize(f64::NAN), None);
        assert_eq!(normalize(f64::INFINITY), None);
    }

    #[test]
    fn steps_clamp_and_generation_only_advances_when_the_factor_changes() {
        reset();
        assert_eq!(factor(), DEFAULT_ZOOM_FACTOR);
        let generation = self::generation();
        assert_eq!(zoom_in(), 1.1);
        assert_eq!(self::generation(), generation + 1);
        assert_eq!(zoom_in(), 1.2);
        assert_eq!(zoom_out(), 1.1);
        assert_eq!(set(1.1), 1.1);
        assert_eq!(
            self::generation(),
            generation + 3,
            "an unchanged factor must keep layout caches valid"
        );
        for _ in 0..20 {
            zoom_in();
        }
        assert_eq!(factor(), MAX_ZOOM_FACTOR);
        for _ in 0..30 {
            zoom_out();
        }
        assert_eq!(factor(), MIN_ZOOM_FACTOR);
        assert_eq!(set(f32::NAN), DEFAULT_ZOOM_FACTOR);
        assert_eq!(factor(), DEFAULT_ZOOM_FACTOR);
        reset();
        assert_eq!(factor(), DEFAULT_ZOOM_FACTOR);
    }

    #[test]
    fn scaled_lengths_points_sizes_and_bounds_round_trip() {
        reset();
        assert_eq!(f32::from(px(10.)), 10.);
        assert_eq!(base(gpui_px(10.)), 10.);
        let generation = self::generation();
        set(1.5);
        assert_eq!(self::generation(), generation + 1);
        assert!((f32::from(px(10.)) - 15.).abs() < 1e-4);
        assert!((f32::from(line(4.)) - 6.).abs() < 1e-4);
        assert!((base(px(10.)) - 10.).abs() < 1e-2);
        assert!((f32::from(base_px(px(10.))) - 10.).abs() < 1e-2);

        let logical = point(gpui_px(12.), gpui_px(8.));
        let actual = actual_point(logical);
        assert!((f32::from(actual.x) - 18.).abs() < 1e-4);
        assert!((f32::from(actual.y) - 12.).abs() < 1e-4);
        let round_trip = base_point(actual);
        assert!((f32::from(round_trip.x) - 12.).abs() < 1e-2);
        assert!((f32::from(round_trip.y) - 8.).abs() < 1e-2);

        let size = size(gpui_px(20.), gpui_px(10.));
        let scaled = base_size(size);
        assert!((f32::from(scaled.width) - 20. / 1.5).abs() < 1e-2);
        assert!((f32::from(scaled.height) - 10. / 1.5).abs() < 1e-2);

        let bounds = Bounds::new(point(gpui_px(30.), gpui_px(60.)), size);
        let unscaled = base_bounds(bounds);
        assert!((f32::from(unscaled.origin.x) - 20.).abs() < 1e-2);
        assert!((f32::from(unscaled.origin.y) - 40.).abs() < 1e-2);
        assert!((f32::from(unscaled.size.width) - 20. / 1.5).abs() < 1e-2);
        reset();
    }
}
