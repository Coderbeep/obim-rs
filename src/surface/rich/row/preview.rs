//! Keep every source row in the GPUI list. Replacing a whole block with
//! one tall item and N zero-height items changes the scroll anchor even when
//! the total height happens to match. Instead paint the part of the same
//! picture that falls in each row. This also works when the first row is
//! above the viewport.
use super::*;
use paragraph::MATH_PADDING;

pub(super) struct Preview {
    picture: Picture,
    position: (f32, f32),
    pub(super) block: Option<usize>,
}
impl Preview {
    fn bounds(&self, at: Point<Pixels>) -> Bounds<Pixels> {
        let (x, y) = self.position;
        rect(at, x, y, self.picture.width, self.picture.height)
    }

    pub(super) fn paint(&self, row: &RichRow, at: Point<Pixels>, window: &mut Window) {
        let pic = &self.picture;
        let bounds = self.bounds(at);
        if bounds.top() >= at.y + px(row.height) || bounds.bottom() <= at.y {
            return;
        }
        let mask = ContentMask {
            bounds: rect(at, row.left, 0., row.width, row.height),
        };
        window.with_content_mask(Some(mask), |w| {
            let _ = w.paint_image(bounds, bounds, px(0.).into(), pic.image.clone(), 0, false);
        });
    }
}

enum BlockPreview {
    Equation(Picture),
    // No picture yet while the worker is preparing this diagram. Keep the
    // same space from the first draw, including when rendering fails.
    Mermaid {
        image: Option<Picture>,
        failed: bool,
        horizontal: bool,
    },
}

impl RichRow {
    #[cfg(feature = "markdown-check")]
    pub fn preview_bounds(&self, at: Point<Pixels>) -> Option<Bounds<Pixels>> {
        self.preview.as_ref().map(|p| p.bounds(at)).or_else(|| {
            self.parts
                .iter()
                .flat_map(|p| p.live_results(at))
                .next()
                .map(|(_, b)| b)
        })
    }

    #[cfg(feature = "markdown-check")]
    pub fn preview_texture(&self) -> Option<gpui::ImageId> {
        self.preview.as_ref().map(|p| p.picture.image.id)
    }

    // A very tall block should not turn pages of source into empty space.
    // Keep source rows virtualized. Attach equations to the closing row
    // and diagrams to the opening row, even while the worker is running.
    pub(in crate::surface::rich) fn separate_preview(lines: usize, bytes: usize) -> bool {
        lines > 24 || bytes > 1536
    }

    fn preview_area(&self, depth: u8) -> (f32, f32) {
        let inset = if depth > 0 {
            blocks::quote_inset(depth)
        } else {
            0.
        };
        (self.left + inset, (self.width - inset).max(1.))
    }

    fn compact_preview(&mut self, first: usize, preview: BlockPreview, depth: u8) {
        let below = matches!(preview, BlockPreview::Equation(_));
        let top = if below {
            self.height - self.bottom
        } else {
            self.top
        };
        let (left, width) = if below {
            self.preview_area(depth)
        } else {
            (self.left, self.width)
        };
        let (height, picture, message) = match preview {
            BlockPreview::Equation(image) => {
                let pic = image.fit(width - 16., 228.);
                (pic.height.ceil() + 2. * MATH_PADDING, Some(pic), None)
            }
            BlockPreview::Mermaid {
                image,
                failed,
                horizontal,
            } => {
                let h = if horizontal { 176. } else { 288. };
                let msg = if failed {
                    "Mermaid preview unavailable"
                } else {
                    "Rendering diagram…"
                };
                (h, image.map(|p| p.fit(width - 16., h - 16.)), Some(msg))
            }
        };
        if let Some(pic) = picture {
            let x = left + (width - pic.width) * 0.5;
            let y = top + (height - pic.height) * 0.5;
            self.preview = Some(Preview {
                picture: pic,
                position: (x.round(), y.round()),
                block: None,
            });
            self.controls.push(Target::new(
                Control::Block(first),
                rect(Point::default(), left, top, width, height),
            ));
        } else if let Some(message) = message {
            self.preview_message = Some((message, top + (height - 20.) * 0.5));
        }
        self.height += height;
        if !below {
            self.top += height;
            for part in &mut self.parts {
                part.y += height;
            }
        }
    }

    pub(in crate::surface::rich) fn preview_rows(
        frame: &Frame,
        index: usize,
        width: f32,
        cache: &mut Cache,
    ) -> Option<(usize, Vec<Self>)> {
        if frame.mode != EditorMode::Markdown || frame.folded(index) {
            return None;
        }
        let doc = &frame.doc;
        let (lines, preview, separate) = match doc.lines[index].block {
            Block::Equation(id) => {
                let range = &doc.spans[id].range;
                let lines = doc.line_at(range.start)..doc.line_at(range.end) + 1;
                let separate = Self::separate_preview(lines.len(), range.len());
                if separate && index + 1 != lines.end {
                    return None;
                }
                let Some(image) = cache.assets.resolve(doc, id) else {
                    if index + 1 != lines.end {
                        return None;
                    }
                    let mut row = Self::build(frame, index, width, cache);
                    row.preview_message =
                        Some(("Math preview unavailable", row.height - row.bottom));
                    row.height += 24.;
                    return Some((index, vec![row]));
                };
                (lines, BlockPreview::Equation(image), separate)
            }
            Block::Code(id) => {
                let code = &doc.code[id];
                let separate = Self::separate_preview(code.lines.len(), code.body.len());
                if separate && index != code.lines.start {
                    return None;
                }
                doc.diagram(id)?;
                let status = cache.assets.diagram(&code.body);
                let first = code.body.trim_start().lines().next().unwrap_or_default();
                let horizontal = first
                    .split_whitespace()
                    .nth(1)
                    .is_some_and(|s| matches!(s.trim_end_matches(';'), "LR" | "RL"));
                (
                    code.lines.clone(),
                    BlockPreview::Mermaid {
                        image: status.cloned().flatten(),
                        failed: status.is_some_and(Option::is_none),
                        horizontal,
                    },
                    separate,
                )
            }
            _ => return None,
        };
        let first = lines.start;
        let depth = doc.lines[first].quote_depth;
        if separate {
            let mut row = Self::build(frame, index, width, cache);
            row.compact_preview(first, preview, depth);
            return Some((index, vec![row]));
        }
        let last = lines.end - 1;
        let range = doc.lines[first].range.start..doc.lines[last].range.end;
        let editing = frame.active(&range);
        let mut rows: Vec<_> = lines.map(|i| Self::build(frame, i, width, cache)).collect();
        if rows
            .iter()
            .any(|r| r.hidden || r.error.is_some() || r.parts.is_empty())
        {
            return Some((first, rows));
        }
        let count = rows.len();
        let top = rows[0].top;
        let source_height =
            rows.iter().map(|r| r.height).sum::<f32>() - top - rows[count - 1].bottom;
        if source_height > 760. {
            let anchor = if matches!(preview, BlockPreview::Equation(_)) {
                count - 1
            } else {
                0
            };
            rows[anchor].compact_preview(first, preview, depth);
            return Some((first, rows));
        }
        let (start, area) = rows[0].preview_area(depth);

        let (image, total, x, stack) = match preview {
            BlockPreview::Equation(image) => {
                let pic = image.fit(area - 16., 260.);
                // Reserve the live result below the closing dollars even
                // when the source is hidden. Entering the block must never
                // change the height of a row or displace the next paragraph.
                let total = source_height + pic.height.ceil() + 2. * MATH_PADDING;
                let x = start + (area - pic.width) * 0.5;
                (Some(pic), total, x, true)
            }
            BlockPreview::Mermaid {
                image,
                failed,
                horizontal,
            } => {
                let min_height =
                    (count as f32 * if horizontal { 30. } else { 42. }).clamp(128., 480.);
                let total = source_height.max(min_height);
                if failed
                    && let Background::Code {
                        label: Some(text), ..
                    } = &mut rows[0].background
                {
                    *text = if area > 305. {
                        "Mermaid preview unavailable"
                    } else {
                        "No preview"
                    }
                    .into();
                }
                let image = image
                    .filter(|_| !editing)
                    .map(|p| p.fit(area - 20., total - 16.));
                let x = start + image.as_ref().map_or(0., |p| (area - p.width) * 0.5);
                (image, total, x, false)
            }
        };
        let slack = (total - source_height).max(0.);
        let mut row_top = 0.;
        for (i, row) in rows.iter_mut().enumerate() {
            // Round cumulative offsets so adjacent masks share a pixel edge
            // and the sum is identical at all display scales.
            let extra = if stack {
                if i + 1 == count { slack } else { 0. }
            } else {
                let split = |n: usize| (slack * n as f32 / count as f32).round();
                split(i + 1) - split(i)
            };
            row.height += extra;
            if !stack {
                for part in &mut row.parts {
                    part.y += (extra * 0.5).floor();
                }
            }
            if let Some(pic) = &image {
                let y = if editing && stack {
                    source_height + MATH_PADDING
                } else {
                    (total - pic.height) * 0.5
                };
                row.preview = Some(Preview {
                    picture: pic.clone(),
                    position: (x.round(), top + y.round() - row_top),
                    block: (!editing).then_some(first),
                });
                if !editing {
                    row.parts.clear();
                    row.guides.clear();
                    if matches!(row.background, Background::Code { .. }) {
                        row.background = Background::Paper;
                    }
                }
            }
            row_top += row.height;
        }
        Some((first, rows))
    }
}

impl RichRow {
    /// Inline math and images affect both line breaking and ascent. Keep
    /// the largest rendered or editable paragraph height available.
    /// The alternatives reuse the regular Core Text layout cache and
    /// never install synthetic selections in the actual editor session.
    pub(super) fn reserve_objects(&mut self, frame: &Frame, index: usize, cache: &mut Cache) {
        let doc = &frame.doc;
        let line = &doc.lines[index];
        if frame.mode != EditorMode::Markdown
            || self.hidden
            || self.error.is_some()
            || matches!(
                line.block,
                Block::Code(_) | Block::Equation(_) | Block::TableSource
            )
            || line.spans.is_empty()
            || line.spans.len() > 256
        {
            return;
        }
        for part in &mut self.parts {
            let range = part.view.source.clone();
            if range.len() > 16_384 || frame.contains_match(range.clone()) {
                continue;
            }
            let mut active = Vec::new();
            for &id in &line.spans {
                let s = &doc.spans[id];
                if matches!(s.kind, Kind::Math { .. } | Kind::Link { image: true, .. })
                    && range.start < s.range.end
                    && s.range.start < range.end
                {
                    active.push(Selection::caret(s.content.start));
                }
            }
            if active.is_empty() || active.len() > 64 {
                continue;
            }
            let mut height = part.height;
            let mut longest_row = part.row_height;
            let mut other = frame.clone();
            // A fraction can set the ascent while another expression's
            // source causes a wrap. Measure mixed states as well as both
            // endpoints. Bound the total number of extra layouts per part.
            let count = active.len();
            let all = u64::MAX >> (64 - count);
            let masks = if count <= 4 {
                (0..=all).collect::<Vec<_>>()
            } else {
                let mut masks = vec![0, all];
                masks.extend((0..count.min(14)).map(|i| 1u64 << i));
                masks
            };
            for mask in masks {
                other.reveal = if mask == 0 {
                    Selection::caret(usize::MAX).into()
                } else {
                    let ranges = active
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| (mask & (1u64 << i) != 0).then_some(*s))
                        .collect();
                    let Ok(set) = SelectionSet::new(ranges, 0) else {
                        continue;
                    };
                    set
                };
                let (view, pictures) = project(&other, index, range.clone(), part.width, cache);
                if view.text == part.view.text {
                    continue;
                }
                let format = Format {
                    hang: line.item.as_ref().map(|t| t.content),
                    ty: part.ty,
                    align: part.alignment,
                    tokens: math_tokens(&view, frame.palette),
                    pictures,
                };
                if let Ok(alternate) =
                    Paragraph::shape(view, part.x, part.y, part.width, format, &mut cache.layouts)
                {
                    height = height.max(alternate.height);
                    longest_row = longest_row.max(alternate.row_height);
                }
            }
            let slack = height - part.height;
            self.height = self.height.max(part.y + height + self.bottom);
            // Keep the text baseline on a one-line reveal. If the literal
            // wraps, preserve the first row's origin instead.
            if slack > 0. && height == longest_row {
                part.y += (slack * 0.5).floor();
            }
        }
    }
}
