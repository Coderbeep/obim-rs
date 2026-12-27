//! PDF.js indexes count text items and UTF-16 offsets. They are independent
//! of PDFKit's reading order, byte indexes, layout, zoom and raster size.
mod bridge;
use super::geometry::{Projection, Quad};
pub(super) use bridge::Session;
#[cfg(test)]
pub(super) use bridge::sessions_created;
use obim_native_editor::markdown::PdfFocus;
use std::io;

type Offset = (u32, u32);
type Item = (String, Vec<(u32, u32, [f32; 8])>, bool);

struct Glyph {
    start: Offset,
    end: Offset,
    pdf: Quad,
    view: Quad,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    // Inclusive glyph indexes. Offsets in saved references are end-exclusive.
    pub first: usize,
    pub last: usize,
}

pub(super) struct TextPage {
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
    #[cfg(test)]
    pub fn extract(bytes: &[u8], page: usize, projection: Projection) -> io::Result<Self> {
        Self::parse(&bridge::page(bytes, page)?, projection)
    }

    pub(super) fn parse(raw: &str, projection: Projection) -> io::Result<Self> {
        let items: Vec<Item> = serde_json::from_str(raw).map_err(|_| unavailable())?;
        use sha2::{Digest, Sha256};
        let mut layer = Sha256::new();
        let mut ranges = Vec::with_capacity(items.len());
        let mut units = Vec::new();
        let mut glyphs = Vec::new();
        for (i, (text, boxes, eol)) in items.into_iter().enumerate() {
            let start = units.len();
            units.extend(text.encode_utf16());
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
                if view.visible().is_some() {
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
            items: ranges,
            units,
            layer: layer.finalize().into(),
            glyphs,
            projection,
        })
    }

    pub(super) fn glyph_count(&self) -> usize {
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
        (first <= last).then_some(Span { first, last })
    }

    pub(super) fn quote_text(&self, span: Span) -> Option<String> {
        let start = self.glyphs[span.first].start;
        let end = self.glyphs[span.last].end;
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

    pub(super) fn quote_focus(&self, edition: &[u8; 32], page: usize, span: Span) -> PdfFocus {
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
        PdfFocus::Selection {
            start: self.glyphs[span.first].start,
            end: self.glyphs[span.last].end,
        }
    }

    pub fn quads(&self, span: Span, projected: bool) -> Vec<Quad> {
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

    pub fn handles(&self, span: Span) -> [(f32, f32); 2] {
        let start = self.glyphs[span.first].view.0;
        let end = self.glyphs[span.last].view.0;
        [(start[0], start[1]), (end[6], end[7])]
    }

    pub fn step(&self, span: Span, first: bool, back: bool) -> Span {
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
    use super::super::{fixture, layout::Size};
    use super::*;
    use lopdf::{Document, Stream, dictionary};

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
            let text = TextPage::parse(&raw.to_string(), projection).unwrap();
            text.quote_text(text.resolve((0, 0), (2, 1)).unwrap())
        };
        assert_eq!(render(" \t"), Some("A\n \tB".to_owned()));
        assert_eq!(render("hidden"), None);
    }

    #[test]
    fn text_run_indexes_keep_marked_content_ligatures_supplementary_characters_and_bidi() {
        let bytes = fixture::document("Unicode", 1, false);
        let mut doc = Document::load_mem(&bytes).unwrap();
        let cmap = br#"
/CIDInit /ProcSet findresource begin
12 dict begin
begincmap
/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def
/CMapName /Obim-UTF16 def
/CMapType 2 def
1 begincodespacerange
<00> <ff>
endcodespacerange
6 beginbfchar
<41> <D83DDE00>
<42> <FB03>
<43> <03C0>
<44> <05D0>
<45> <05D1>
<46> <05D2>
endbfchar
endcmap
CMapName currentdict /CMap defineresource pop
end end"#;
        let unicode = doc.add_object(Stream::new(dictionary! {}, cmap.to_vec()));
        doc.get_dictionary_mut((3, 0))
            .unwrap()
            .set("ToUnicode", unicode);
        let content = b"/Span BMC BT /F1 14 Tf 46 615 Td (ABC) Tj 0 -22 Td (DEF) Tj ET EMC";
        doc.set_object((11, 0), Stream::new(dictionary! {}, content.to_vec()));
        doc.compress();
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let items: Vec<Item> = serde_json::from_str(&bridge::page(&bytes, 0).unwrap()).unwrap();
        let texts = items.iter().map(|(s, _, _)| s.as_str()).collect::<Vec<_>>();
        assert_eq!(texts[0], "😀ffiπ", "{texts:?}");
        assert_eq!(
            items[0]
                .1
                .iter()
                .map(|(a, b, _)| (*a, *b))
                .collect::<Vec<_>>(),
            vec![(0, 2), (2, 5), (5, 6)]
        );
        let (_, rtl, _) = items.iter().find(|(s, _, _)| s == "גבא").unwrap();
        assert_eq!(rtl.len(), 3);
        assert!(rtl[0].2[0] > rtl[2].2[0]);
        let projection = Projection {
            matrix: [1., 0., 0., 1., 0., 0.],
            size: Size {
                width: 510.,
                height: 680.,
            },
        };
        let text = TextPage::extract(&bytes, 0, projection).unwrap();
        let range = text.resolve((0, 2), (0, 5)).unwrap();
        assert_eq!(range.first, range.last);
        assert_eq!(text.quote_text(range).as_deref(), Some("ffi"));
        let region = text.quads(range, true);
        assert_eq!(text.covered(&region), Some(range));
        assert_eq!(
            text.reference(range),
            PdfFocus::Selection {
                start: (0, 2),
                end: (0, 5)
            }
        );
        assert!(text.resolve((0, 0), (0, 7)).is_none());
    }
}
