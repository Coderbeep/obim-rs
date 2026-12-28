//! Data exchanged with the host's renderer and selection service.
use crate::{
    annotations::Highlight,
    layout::{Rect, Size},
};
use std::io;

pub struct Info {
    pub pages: Vec<Size>,
    pub copy: bool,
    pub editable: bool,
    pub outline: Vec<Section>,
}

pub struct Section {
    pub title: String,
    pub depth: usize,
    pub page: usize,
}

#[derive(Clone, Debug)]
pub enum Destination {
    Page(usize),
    Url(String),
}

pub struct Link {
    pub area: Rect,
    pub target: Destination,
}

pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub size: Size,
    pub links: Vec<Link>,
    pub highlights: Vec<Highlight>,
}

/// A zero-based page with normalized top-left crop coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub page: usize,
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub fn in_bounds(self) -> bool {
        (0. ..=1.).contains(&self.x) && (0. ..=1.).contains(&self.y)
    }
}

#[derive(Clone, Copy)]
pub enum Select {
    Word(Point),
    Line(Point),
    Range(Point, Point),
    Page(usize),
}

#[derive(Default)]
pub struct Selection {
    pub text: String,
    pub marks: Vec<Mark>,
}

#[derive(Clone, Debug)]
pub struct Mark {
    pub page: usize,
    pub rects: Vec<Rect>,
}

pub fn web_link(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    (matches!(url.scheme(), "https" | "http")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}

pub fn bitmap_dimensions(size: Size, desired: u32) -> (u32, u32) {
    // At most 24 MiB for one bitmap, including very tall pages. Both
    // dimensions fit the texture limit even at the highest custom zoom.
    let ratio = size.height as f64 / size.width as f64;
    let width = f64::from(desired.clamp(1, 4096))
        .min(4096. / ratio)
        .min((6_000_000. / ratio).sqrt())
        .floor()
        .max(1.);
    (
        width as u32,
        (width * ratio).round().clamp(1., 4096.) as u32,
    )
}

pub fn resolution(size: Size, logical: f32, factor: f32) -> u32 {
    // Quantization lets a live split resize reuse slightly larger bitmaps.
    let requested = (logical * factor / 64.).ceil().clamp(1., 64.) as u32 * 64;
    bitmap_dimensions(size, requested).0
}

pub fn check_header(bytes: &[u8]) -> io::Result<()> {
    if !bytes[..bytes.len().min(1024)]
        .windows(5)
        .any(|s| s == b"%PDF-")
    {
        return Err(io::Error::other("This file is missing its PDF header."));
    }
    Ok(())
}
