//! The host reads authorized files and rasterizes portable drawing previews.
use obim_canvas::drawing::LIMIT;
pub(super) use obim_canvas::drawing::markdown;
pub(in crate::standalone) use obim_canvas::drawing::native;
use obim_native_editor::surface::{PreviewImage, render_diagram};
use std::{
    fs::File,
    io::{self, Read},
};

pub(in crate::standalone) fn read(file: File) -> io::Result<(PreviewImage, u32)> {
    let mut text = String::new();
    file.take((LIMIT + 1) as u64).read_to_string(&mut text)?;
    render(&text)
}

pub(super) fn render(text: &str) -> io::Result<(PreviewImage, u32)> {
    let (svg, paper) = obim_canvas::drawing::render(text).map_err(io::Error::other)?;
    render_diagram(&svg)
        .map(|image| (image, paper))
        .ok_or_else(|| io::Error::other("No supported drawing elements to preview."))
}
