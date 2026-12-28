//! PDF.js indexes count text items and UTF-16 offsets. They are independent
//! of PDFKit's reading order, byte indexes, layout, zoom and raster size.
use super::geometry::{Projection, Quad};
use crate::PdfFocus;
use std::{io, sync::Arc};

/// Zero-based text item index and UTF-16 offset in that item.
pub type Offset = (u32, u32);
/// Text, glyph ranges with PDF-space corners, then the line-break flag.
/// Each glyph range is half-open and measured in UTF-16 code units.
pub type Item = (String, Vec<(u32, u32, [f32; 8])>, bool);

/// Decode the tuple format emitted by the Obim PDF.js bridge. Other
/// extractors can supply the same ordered items directly.
pub fn decode_items(raw: &str) -> io::Result<Vec<Item>> {
    if raw.len() > MAX_TEXT_UNITS
        && (raw.len() > 3 * MAX_TEXT_UNITS || raw.encode_utf16().count() > MAX_TEXT_UNITS)
    {
        return Err(unavailable());
    }
    serde_json::from_str(raw).map_err(|_| unavailable())
}

/// Upper bound for an extracted page in UTF-16 code units.
pub const MAX_TEXT_UNITS: usize = 32 * 1024 * 1024;

struct Glyph {
    start: Offset,
    end: Offset,
    pdf: Quad,
    view: Quad,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    // Inclusive glyph indexes. Offsets in saved references are end-exclusive.
    first: usize,
    last: usize,
}

impl Span {
    pub fn first(self) -> usize {
        self.first
    }
    pub fn last(self) -> usize {
        self.last
    }
    pub fn glyph_count(self) -> usize {
        self.last - self.first + 1
    }
}

pub struct TextPage {
    origin: (Arc<()>, usize),
    // Item starts in the joined UTF-16 text, and original item lengths.
    // Synthetic line breaks belong to the quotation, never to PDF.js offsets.
    items: Vec<(usize, u32)>,
    units: Vec<u16>,
    layer: [u8; 32],
    glyphs: Vec<Glyph>,
    projection: Projection,
}

fn unavailable() -> io::Error {
    io::Error::other("The selection is unavailable on this page.")
}

impl TextPage {
    pub(crate) fn from_items(
        items: Vec<Item>,
        projection: Projection,
        origin: (Arc<()>, usize),
    ) -> io::Result<Self> {
        if items.len() > MAX_TEXT_UNITS || !projection.valid() {
            return Err(unavailable());
        }
        use sha2::{Digest, Sha256};
        let mut layer = Sha256::new();
        let mut ranges = Vec::with_capacity(items.len());
        let mut units = Vec::new();
        let mut glyphs = Vec::new();
        for (i, (text, boxes, eol)) in items.into_iter().enumerate() {
            let start = units.len();
            if text.len() > 3 * MAX_TEXT_UNITS {
                return Err(unavailable());
            }
            units.extend(text.encode_utf16());
            if units.len() > MAX_TEXT_UNITS {
                return Err(unavailable());
            }
            let len = (units.len() - start) as u32;
            ranges.push((start, len));
            layer.update(len.to_be_bytes());
            layer.update(text.as_bytes());
            layer.update([u8::from(eol)]);
            if eol {
                units.push(u16::from(b'\n'));
            }
            let mut cursor = 0;
            for (a, b, raw) in boxes {
                if a < cursor || a >= b || b > len {
                    return Err(unavailable());
                }
                cursor = b;
                let pdf = Quad(raw);
                if !pdf.valid() {
                    continue;
                }
                let view = projection.view(pdf);
                if view.valid() && view.visible().is_some() {
                    glyphs.push(Glyph {
                        start: (i as u32, a),
                        end: (i as u32, b),
                        pdf,
                        view,
                    });
                }
            }
        }
        Ok(Self {
            origin,
            items: ranges,
            units,
            layer: layer.finalize().into(),
            glyphs,
            projection,
        })
    }

    pub(crate) fn belongs_to(&self, document: &Arc<()>, page: usize) -> bool {
        self.origin.1 == page && Arc::ptr_eq(&self.origin.0, document)
    }

    /// Build a range of visible glyphs with inclusive endpoints.
    pub fn span(&self, first: usize, last: usize) -> Option<Span> {
        (first <= last && last < self.glyphs.len()).then_some(Span { first, last })
    }

    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    pub fn resolve(&self, start: Offset, end: Offset) -> Option<Span> {
        if start >= end
            || start.1 > self.items.get(start.0 as usize)?.1
            || end.1 > self.items.get(end.0 as usize)?.1
        {
            return None;
        }
        let first = self.glyphs.partition_point(|g| g.end <= start);
        let last = self
            .glyphs
            .partition_point(|g| g.start < end)
            .checked_sub(1)?;
        self.span(first, last)
    }

    pub fn quote_text(&self, span: Span) -> Option<String> {
        let start = self.glyphs.get(span.first)?.start;
        let end = self.glyphs.get(span.last)?.end;
        let at = |(item, offset): Offset| self.items[item as usize].0 + offset as usize;
        // Cropped text, missing geometry and invisible items are absent from
        // glyphs. Do not silently include them between two visible fragments.
        let mut cursor = at(start);
        for glyph in &self.glyphs[span.first..=span.last] {
            let gap = &self.units[cursor..at(glyph.start)];
            if !char::decode_utf16(gap.iter().copied()).all(|c| c.is_ok_and(char::is_whitespace)) {
                return None;
            }
            cursor = at(glyph.end);
        }
        String::from_utf16(&self.units[at(start)..at(end)]).ok()
    }

    pub(crate) fn quote_focus(&self, edition: &[u8; 32], page: usize, span: Span) -> PdfFocus {
        use sha2::{Digest, Sha256};
        let start = self.glyphs[span.first].start;
        let end = self.glyphs[span.last].end;
        let mut hash = Sha256::new();
        hash.update(b"obim-quote-v1");
        hash.update(edition);
        hash.update(self.layer);
        hash.update((page as u64).to_be_bytes());
        for n in [start.0, start.1, end.0, end.1] {
            hash.update(n.to_be_bytes());
        }
        let mut check = [0; 16];
        check.copy_from_slice(&hash.finalize()[..16]);
        PdfFocus::Quote { start, end, check }
    }

    pub fn reference(&self, span: Span) -> PdfFocus {
        if span.last >= self.glyphs.len() {
            return PdfFocus::InvalidSelection;
        }
        PdfFocus::Selection {
            start: self.glyphs[span.first].start,
            end: self.glyphs[span.last].end,
        }
    }

    pub fn quads(&self, span: Span, projected: bool) -> Vec<Quad> {
        if span.last >= self.glyphs.len() {
            return Vec::new();
        }
        let mut result: Vec<Quad> = Vec::new();
        for g in &self.glyphs[span.first..=span.last] {
            if let Some(last) = result.last_mut()
                && last.extend(g.pdf)
            {
                continue;
            }
            result.push(g.pdf);
        }
        if projected {
            for q in &mut result {
                *q = self.projection.view(*q);
            }
        }
        result
    }

    pub fn covered(&self, boxes: &[Quad]) -> Option<Span> {
        if boxes.len().saturating_mul(self.glyphs.len()) > 5_000_000 {
            return None;
        }
        let mut hits = self
            .glyphs
            .iter()
            .enumerate()
            .filter(|(_, g)| {
                let (x, y) = g.view.center();
                boxes.iter().any(|q| q.contains(x, y))
            })
            .map(|(i, _)| i);
        let first = hits.next()?;
        let mut last = first;
        for i in hits {
            // A non-contiguous annotation has no faithful selection URI.
            if i != last + 1 {
                return None;
            }
            last = i;
        }
        Some(Span { first, last })
    }

    pub fn handles(&self, span: Span) -> Option<[(f32, f32); 2]> {
        let start = self.glyphs.get(span.first)?.view.0;
        let end = self.glyphs.get(span.last)?.view.0;
        Some([(start[0], start[1]), (end[6], end[7])])
    }

    pub fn step(&self, span: Span, first: bool, back: bool) -> Span {
        if span.last >= self.glyphs.len() {
            return span;
        }
        let adjacent = |n: usize| n.saturating_add_signed(if back { -1 } else { 1 });
        if first {
            Span {
                first: adjacent(span.first).min(span.last),
                ..span
            }
        } else {
            Span {
                last: adjacent(span.last).clamp(span.first, self.glyphs.len() - 1),
                ..span
            }
        }
    }

    pub fn resize(&self, span: Span, first: bool, x: f32, y: f32) -> Span {
        if span.last >= self.glyphs.len() || !x.is_finite() || !y.is_finite() {
            return span;
        }
        let distance = |g: &Glyph| {
            let (a, b) = g.view.center();
            ((a - x) * self.projection.size.width).hypot((b - y) * self.projection.size.height)
        };
        let nearest = self
            .glyphs
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
            .map(|(i, _)| i);
        let Some(i) = nearest else {
            return span;
        };
        if first {
            Span {
                first: i.min(span.last),
                ..span
            }
        } else {
            Span {
                last: i.max(span.first),
                ..span
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Size;

    #[test]
    fn quote_fails_closed_on_unmapped_text_but_preserves_layout_whitespace() {
        let projection = Projection {
            matrix: [1., 0., 0., 1., 0., 0.],
            size: Size {
                width: 510.,
                height: 680.,
            },
        };
        let render = |gap: &str| {
            let raw = serde_json::json!([
                ["A", [[0, 1, [10, 25, 20, 25, 10, 15, 20, 15]]], true],
                [gap, [], false],
                ["B", [[0, 1, [10, 15, 20, 15, 10, 5, 20, 5]]], false]
            ]);
            let text = TextPage::from_items(
                decode_items(&raw.to_string()).unwrap(),
                projection,
                (Arc::new(()), 0),
            )
            .unwrap();
            text.quote_text(text.resolve((0, 0), (2, 1)).unwrap())
        };
        assert_eq!(render(" \t"), Some("A\n \tB".to_owned()));
        assert_eq!(render("hidden"), None);
    }
}
