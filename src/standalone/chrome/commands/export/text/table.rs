//! Place table rows as measured CoreText runs so each cell retains
//! selectable text, emphasis and links. Oversized rows can span pages.
use super::{
    Flow, Style, Text,
    graphics::{self, Mark, color, rect},
};
use core_foundation::base::CFRange;
use core_graphics::{context::CGContext, geometry::CGSize, path::CGPath};
use pulldown_cmark::Alignment;
use std::{io, ptr::null, rc::Rc};

#[derive(Default)]
pub(super) struct Table {
    alignment: Vec<Alignment>,
    column: usize,
    outer: Option<Text>,
    cells: Vec<Flow>,
    padding: f64,
    width: f64,
}

impl Table {
    pub fn new(alignment: Vec<Alignment>, width: f64, scale: f64) -> Self {
        let per_cell = width / alignment.len().max(1) as f64;
        let padding = (5. * scale).min(per_cell * 0.1);
        // Very wide tables in narrow columns still need a readable fallback.
        let width = if per_cell - 2. * padding < 20. * scale {
            0.
        } else {
            per_cell
        };
        Self {
            alignment,
            width,
            padding,
            ..Self::default()
        }
    }

    pub fn inside(&self) -> bool {
        self.outer.is_some()
    }

    pub fn image_limit(&self, mut max: CGSize) -> CGSize {
        if self.inside() {
            max.width = self.width - 2. * self.padding;
            max.height *= 0.65;
        }
        max
    }

    pub fn begin(&mut self, text: &mut Text, style: Style) {
        if self.width == 0. {
            if self.column > 0 {
                text.push(" │ ", style);
            }
        } else {
            let outer = std::mem::take(text);
            text.media_bytes = outer.media_bytes;
            text.alignment = self.alignment.get(self.column).copied();
            self.outer = Some(outer);
        }
        self.column += 1;
    }

    pub fn end(&mut self, text: &mut Text, scale: f64, dark: bool) -> io::Result<()> {
        if let Some(mut outer) = self.outer.take() {
            outer.media_bytes = text.media_bytes;
            let cell = std::mem::replace(text, outer);
            self.cells.push(cell.finish(scale * 0.92, dark)?);
        }
        Ok(())
    }

    pub fn finish(
        &mut self,
        text: &mut Text,
        header: bool,
        max: CGSize,
        scale: f64,
    ) -> io::Result<()> {
        self.column = 0;
        if self.cells.is_empty() {
            text.space(1);
            return Ok(());
        }
        let cells = Rc::new(std::mem::take(&mut self.cells));
        let mut offsets = vec![0; cells.len()];
        let limit = CGSize::new(
            self.width - 2. * self.padding,
            max.height - 2. * self.padding - 2.,
        );
        loop {
            let mut height = 16. * scale;
            let mut complete = true;
            let mut ranges = Vec::with_capacity(cells.len());
            for (flow, offset) in cells.iter().zip(&mut offsets) {
                if *offset == flow.length {
                    ranges.push(CFRange::init(*offset, 0));
                    continue;
                }
                let (size, range) = flow.layout.suggest_frame_size_with_constraints(
                    CFRange::init(*offset, 0),
                    null(),
                    limit,
                );
                if range.location != *offset || range.length == 0 {
                    return Err(io::Error::other(
                        "A table cell does not fit. Try fewer columns.",
                    ));
                }
                height = height.max(size.height.ceil() + 2.);
                *offset += range.length;
                complete &= *offset == flow.length;
                ranges.push(range);
            }
            text.space(1);
            text.push("\u{fffc}", Default::default());
            text.mark(
                text.length - 1,
                Mark::Table(Row {
                    cells: cells.clone(),
                    ranges,
                    header,
                    size: CGSize::new(max.width, height + 2. * self.padding),
                    padding: self.padding,
                }),
            );
            text.space(1);
            if complete {
                return Ok(());
            }
        }
    }
}

pub(in super::super) struct Row {
    cells: Rc<Vec<Flow>>,
    ranges: Vec<CFRange>,
    header: bool,
    pub size: CGSize,
    padding: f64,
}

impl Row {
    pub fn paint(&self, context: &CGContext, x: f64, y: f64, dark: bool) {
        let height = self.size.height;
        let width = self.size.width / self.cells.len() as f64;
        let padding = self.padding;
        context.save();
        if self.header {
            context.set_fill_color(&color(if dark { 0x303030 } else { 0xf3f3f3 }));
            context.fill_rect(rect(x, y, self.size.width, height));
        }
        let line = if dark { 0.306 } else { 0.847 };
        context.set_rgb_stroke_color(line, line, line, 1.);
        for (index, (cell, range)) in self.cells.iter().zip(&self.ranges).enumerate() {
            let left = x + index as f64 * width;
            context.stroke_rect_with_width(rect(left, y, width, height), 0.65);
            if range.length > 0 {
                let area = rect(
                    left + padding,
                    y + padding,
                    width - 2. * padding,
                    height - 2. * padding,
                );
                let frame = cell
                    .layout
                    .create_frame(*range, &CGPath::from_rect(area, None));
                context.save();
                graphics::draw(context, &frame, area, &cell.marks, dark);
                context.restore();
            }
        }
        context.restore();
    }
}
