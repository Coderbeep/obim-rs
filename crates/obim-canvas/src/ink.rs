//! Freehand input in canvas coordinates, independent of JSON Canvas storage.
//!
//! Use one [StrokeBuilder] per contact. Convert each sample to world
//! coordinates using the camera at capture time. Append measured samples
//! once, including any coalesced input, and replace predictions on each
//! update. Drop the builder to cancel. A finished stroke has no predictions.
//!
//! ```
//! use obim_canvas::{geometry::{Camera, pt}, ink::{Sample, StrokeBuilder}};
//! use std::time::Duration;
//!
//! let camera = Camera::default();
//! let mut pen = StrokeBuilder::default();
//! let mut start = Sample::new(camera.world(pt(20.5, 33.25)), Duration::ZERO);
//! start.pressure = Some(0.35);
//! pen.extend(&[start], &[])?;
//! let stroke = pen.finish().unwrap();
//! assert_eq!(stroke.samples(), &[start]);
//! # Ok::<(), obim_canvas::ink::InkError>(())
//! ```
use crate::geometry::{MAX_COORDINATE, Pt, Rect};
use std::{f64::consts::FRAC_PI_2, fmt, ops::Range, time::Duration};

/// Stylus angles in radians. Measure altitude from the drawing plane
/// and azimuth from positive x towards positive y in canvas coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tilt {
    pub altitude: f64,
    pub azimuth: f64,
}

/// A high precision point, independent of pixel density and board snapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub position: Pt,
    /// Elapsed time since contact began. Consecutive samples may share a timestamp.
    pub elapsed: Duration,
    /// Normalized to 0..=1 by the host. None means unavailable, distinct from zero.
    pub pressure: Option<f64>,
    pub tilt: Option<Tilt>,
}

impl Sample {
    pub fn new(position: Pt, elapsed: Duration) -> Self {
        Self {
            position,
            elapsed,
            pressure: None,
            tilt: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InkError {
    InvalidPosition,
    InvalidPressure,
    InvalidTilt,
    OutOfOrder,
    UnknownSample,
}

impl fmt::Display for InkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPosition => "Stroke point outside canvas coordinates.",
            Self::InvalidPressure => "Pressure must be between zero and one.",
            Self::InvalidTilt => "Invalid stylus angles.",
            Self::OutOfOrder => "Stroke samples must be in time order.",
            Self::UnknownSample => "No measured sample at that index.",
        })
    }
}
impl std::error::Error for InkError {}

fn validate_sensors(pressure: Option<f64>, tilt: Option<Tilt>) -> Result<(), InkError> {
    if pressure.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
        return Err(InkError::InvalidPressure);
    }
    if tilt.is_some_and(|t| !(0.0..=FRAC_PI_2).contains(&t.altitude) || !t.azimuth.is_finite()) {
        return Err(InkError::InvalidTilt);
    }
    Ok(())
}

fn correct(
    samples: &mut [Sample],
    index: usize,
    pressure: Option<f64>,
    tilt: Option<Tilt>,
) -> Result<(), InkError> {
    let point = samples.get_mut(index).ok_or(InkError::UnknownSample)?;
    validate_sensors(pressure, tilt)?;
    point.pressure = pressure;
    point.tilt = tilt;
    Ok(())
}

/// In-progress contact. The host can render the speculative tail separately.
#[derive(Debug, Default)]
pub struct StrokeBuilder {
    measured: Vec<Sample>,
    predicted: Vec<Sample>,
}

impl StrokeBuilder {
    pub fn measured(&self) -> &[Sample] {
        &self.measured
    }
    pub fn predicted(&self) -> &[Sample] {
        &self.predicted
    }

    /// Append new measurements and replace the entire prediction tail.
    /// The returned range identifies the appended measurements for later
    /// sensor corrections. An invalid batch leaves both slices unchanged.
    pub fn extend(
        &mut self,
        measured: &[Sample],
        predicted: &[Sample],
    ) -> Result<Range<usize>, InkError> {
        let mut last = self.measured.last().map_or(Duration::ZERO, |s| s.elapsed);
        for sample in measured.iter().chain(predicted) {
            let p = sample.position;
            if !p.x.is_finite()
                || !p.y.is_finite()
                || p.x.abs() > MAX_COORDINATE
                || p.y.abs() > MAX_COORDINATE
            {
                return Err(InkError::InvalidPosition);
            }
            if sample.elapsed < last {
                return Err(InkError::OutOfOrder);
            }
            validate_sensors(sample.pressure, sample.tilt)?;
            last = sample.elapsed;
        }
        let start = self.measured.len();
        self.measured.extend_from_slice(measured);
        self.predicted.clear();
        self.predicted.extend_from_slice(predicted);
        Ok(start..self.measured.len())
    }

    /// Replace both sensor values at a measured index. Position and time stay fixed.
    pub fn correct(
        &mut self,
        index: usize,
        pressure: Option<f64>,
        tilt: Option<Tilt>,
    ) -> Result<(), InkError> {
        correct(&mut self.measured, index, pressure, tilt)
    }

    /// Preserve taps as dots. A contact with only predictions produces no ink.
    pub fn finish(self) -> Option<Stroke> {
        let bounds = self
            .measured
            .iter()
            .map(|s| Rect::new(s.position, s.position))
            .reduce(Rect::union)?;
        Some(Stroke {
            samples: self.measured,
            bounds,
        })
    }
}

/// A completed centerline. Brush shape, rendering and persistence belong to
/// the consuming drawing system.
#[derive(Clone, Debug)]
pub struct Stroke {
    samples: Vec<Sample>,
    bounds: Rect,
}

impl Stroke {
    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    /// Centerline bounds before adding any brush width.
    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    /// Some input systems report refined pressure or tilt after pen-up.
    pub fn correct(
        &mut self,
        index: usize,
        pressure: Option<f64>,
        tilt: Option<Tilt>,
    ) -> Result<(), InkError> {
        correct(&mut self.samples, index, pressure, tilt)
    }

    /// Test the centerline including dots and the spaces between samples.
    /// Supply the combined brush and eraser radius in world units.
    pub fn hit_test(&self, point: Pt, radius: f64) -> bool {
        if !radius.is_finite() || radius < 0. || !self.bounds.expand(radius).contains(point) {
            return false;
        }
        if self.samples.len() == 1 {
            return (point - self.samples[0].position).length() <= radius;
        }
        self.samples
            .windows(2)
            .any(|s| point.segment_distance(s[0].position, s[1].position) <= radius)
    }
}
