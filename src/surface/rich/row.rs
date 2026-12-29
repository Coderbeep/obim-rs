use super::*;
use crate::markdown::Kind;
use objects::Picture;
mod blocks;
mod preview;
use preview::Preview;

// The reference scroller leaves 12rem below the last editable line.
const PAGE_BOTTOM: f32 = 192.;
const TABLE_MARGIN: f32 = 16.;

#[derive(Default)]
enum Background {
    #[default]
    Paper,
    Code {
        label: Option<String>,
        number: Option<(usize, f32)>,
        concealed: bool,
        first: bool,
        last: bool,
    },
    Table {
        columns: pan::Columns,
        header: bool,
        last: bool,
    },
    Rule,
    Meta,
}

pub(in crate::surface) struct RichRow {
    range: Range<usize>,
    left: f32,
    width: f32,
    top: f32,
    bottom: f32,
    pub height: f32,
    background: Background,
    quote: Option<blocks::Quote>,
    pub(super) parts: Vec<Paragraph>,
    pub(super) controls: Vec<Target>,
    fold: Option<bool>,
    guides: Vec<f32>,
    preview: Option<Preview>,
    preview_message: Option<(&'static str, f32)>,
    edge: Option<(usize, Point<Pixels>)>,
    pub hidden: bool,
    pub error: Option<String>,
}
impl RichRow {
    pub(super) fn build(frame: &Frame, index: usize, width: f32, cache: &mut Cache) -> Self {
        let doc = &frame.doc;
        let line = &doc.lines[index];
        let left = if frame.source_field {
            12.
        } else if frame.json {
            32.
        } else {
            pan::page_inset(width)
        };
        let metadata = matches!(line.block, Block::Metadata);
        let hidden_frontmatter = frame.hidden_frontmatter && metadata;
        let virtual_body = hidden_frontmatter
            && index + 1 == doc.lines.len()
            && doc
                .frontmatter
                .as_ref()
                .is_some_and(|range| range.end == doc.source.len())
            && !doc.source.ends_with(['\n', '\r']);
        let first_visible = virtual_body
            || (frame.hidden_frontmatter
                && !metadata
                && (index == 0 || matches!(doc.lines[index - 1].block, Block::Metadata)));
        let top = if frame.source_field && index == 0 {
            10.
        } else if frame.json && index == 0 {
            14.
        } else if index == 0 || first_visible {
            20.
        } else {
            0.
        };
        let bottom = if index + 1 == doc.lines.len() {
            if frame.source_field { 10. } else { PAGE_BOTTOM }
        } else {
            0.
        };
        let mut row = Self {
            range: line.range.clone(),
            left,
            width: if frame.json || frame.source_field {
                (width - left * 2.).max(1.)
            } else {
                pan::text_width(width)
            },
            top,
            bottom,
            height: 0.,
            background: Background::Paper,
            quote: None,
            parts: Vec::new(),
            controls: vec![],
            fold: None,
            guides: vec![],
            preview: None,
            preview_message: None,
            edge: None,
            hidden: false,
            error: None,
        };
        if hidden_frontmatter && !virtual_body {
            row.hidden = true;
            row.height = 0.;
            return row;
        }
        if virtual_body {
            let at = doc.frontmatter.as_ref().unwrap().end;
            row.range = at..at;
            let source = DisplayLine::literal(doc, at..at);
            let format = Format {
                hang: None,
                ty: Type {
                    colors: frame.palette,
                    color: frame.palette.ink,
                    ..Type::default()
                },
                align: Alignment::Left,
                tokens: vec![],
                pictures: vec![],
            };
            if let Ok(part) = Paragraph::shape(
                source,
                row.left,
                row.top,
                row.width,
                format,
                &mut cache.layouts,
            ) {
                row.parts.push(part);
            }
            let text = row.parts.iter().map(|p| p.y + p.height).fold(0., f32::max);
            row.height = row.height.max(text + row.bottom);
            if frame.edge == Some(true) && index + 1 == doc.lines.len() {
                row.edge = Some((doc.source.len(), row.margin_caret(true)));
            }
            return row;
        }
        if frame.edge == Some(false) && index == 0 {
            // Use existing page margins. Moving between the outside caret and
            // the first cell must not shift the table under the pointer.
            row.edge = Some((0, row.margin_caret(false)));
        }
        if frame.folded(index) {
            row.hidden = true;
            return row;
        }
        if let Err(message) = row.layout(frame, index, cache) {
            row.error = Some(message);
            row.parts.clear();
            row.background = Background::Paper;
            row.quote = None;
            row.preview = None;
            let source = DisplayLine::literal(doc, line.range.clone());
            if let Ok(p) = Paragraph::shape(
                source,
                left,
                top,
                row.width,
                Format {
                    hang: None,
                    ty: Type {
                        colors: frame.palette,
                        color: frame.palette.ink,
                        ..Type::default()
                    },
                    tokens: vec![],
                    align: Alignment::Left,
                    pictures: vec![],
                },
                &mut cache.layouts,
            ) {
                row.parts.push(p);
            }
        }
        row.reserve_objects(frame, index, cache);
        let text = row.parts.iter().map(|p| p.y + p.height).fold(0., f32::max);
        row.height = row.height.max(text + row.bottom);
        if frame.edge == Some(true) && index + 1 == doc.lines.len() {
            row.edge = Some((doc.source.len(), row.margin_caret(true)));
        }
        if row.hidden {
            row.height = 0.
        }
        row
    }

    fn layout(&mut self, frame: &Frame, index: usize, cache: &mut Cache) -> Result<(), String> {
        let doc = &frame.doc;
        let line = &doc.lines[index];
        let active = frame.active(&self.range);
        let mut ty = Type {
            colors: frame.palette,
            color: frame.palette.ink,
            ..Type::default()
        };
        let mut y = self.top;
        let mut x = self.left;
        let mut width = self.width;
        let mut literal = frame.mode != EditorMode::Markdown || line.spans.len() > 256;
        let mut tokens = vec![];
        if frame.source_field {
            ty.size = 13.;
            ty.height = 20.;
            tokens = highlight::template(doc.text(index), frame.palette);
        } else if frame.json {
            tokens = json_tools::tokens(doc.text(index), frame.palette);
            if frame
                .json_data
                .as_deref()
                .and_then(|a| a.as_ref().ok())
                .is_some_and(|data| data.folds.contains_key(&index))
            {
                self.fold = Some(frame.folds.contains(&index));
            }
        } else if frame.mode == EditorMode::Source {
            tokens = cache.syntax.tokens(doc, index);
        } else if frame.mode == EditorMode::Markdown {
            if line.quote.is_some() {
                let depth = line.quote_depth;
                let inset = blocks::quote_inset(depth);
                // A quote can span many source lines. Give only the outside
                // rows rounded ends, even if an adjacent row is offscreen.
                let continues = |i: usize| {
                    doc.lines.get(i).is_some_and(|other| {
                        other.quote.is_some() && other.callout_owner == line.callout_owner
                    })
                };
                let first = index == 0 || !continues(index - 1);
                let last = !continues(index + 1);
                self.quote = Some(blocks::Quote { depth, first, last });
                if first && line.callout_owner.is_some() {
                    y += 6.;
                }
                if last && line.callout_owner.is_some() {
                    self.bottom += 6.;
                }
                x += inset;
                width -= inset + 9.;
                ty.color = frame.palette.quote_text;
            }
            match line.block {
                Block::Heading(id) => {
                    let heading = &doc.headings[id];
                    if heading.lines.end - 1 == index && heading.underline.is_some() {
                        // Keep the row and its hit target even while the
                        // underline is hidden. Arrow keys can reveal it.
                        ty.color = frame.palette.marker;
                    } else {
                        ty.size *= [1.8, 1.6, 1.42, 1.26, 1.125, 1.][heading.level as usize - 1];
                        ty.bold = true;
                        ty.color = frame.palette.title;
                        ty.height = ty.size * paragraph::LEADING;
                        if heading.section_end > heading.lines.end && index == heading.lines.start {
                            self.fold = Some(frame.folds.contains(&index));
                            // Align heading text with the body. Only borrow
                            // space for the toggle in a very narrow pane.
                            let extra = (26. - x).max(0.);
                            x += extra;
                            width -= extra;
                        }
                    }
                }
                Block::Rule if !active => {
                    self.background = Background::Rule;
                    self.height = self.top + 25. + self.bottom;
                    return Ok(());
                }
                Block::Metadata => {
                    self.background = Background::Meta;
                    x += 14.;
                    width -= 28.;
                    ty.color = frame.palette.muted;
                    literal = true;
                    tokens = cache.syntax.tokens(doc, index);
                }
                Block::Code(id) => {
                    let code = &doc.code[id];
                    let first = index == code.lines.start;
                    let last = index + 1 == code.lines.end;
                    let opening = code.fenced && first;
                    let closing = code.closed && last;
                    let active = frame.active(
                        &(doc.lines[code.lines.start].range.start
                            ..doc.lines[code.lines.end - 1].range.end),
                    );
                    let body_start = code.lines.start + usize::from(code.fenced);
                    if self.quote.is_none() {
                        x -= blocks::LINE_PADDING;
                    }
                    let number = (!opening && !closing).then(|| {
                        let gutter =
                            (code.lines.end - body_start).to_string().len() as f32 * 7.5 + 8.;
                        // A narrow split may not have enough outer margin. Keep
                        // the full number visible without clipping the source.
                        let edge = self.left - blocks::LINE_PADDING;
                        let inset = (gutter - edge).max(0.);
                        x += inset;
                        (index - body_start + 1, edge + inset - 8.)
                    });
                    let label =
                        (opening && !active).then(|| code.language.chars().take(64).collect());
                    self.background = Background::Code {
                        label,
                        number,
                        concealed: !active && (opening || closing),
                        first,
                        last,
                    };
                    // Measure the exact same source, including wrapped info
                    // strings and quote prefixes, on both sides of a reveal.
                    // Only the paint pass substitutes the idle toolbar.
                    x += 7.;
                    width = self.width - (x - self.left) - 7.;
                    ty.color = if number.is_some() {
                        frame.palette.ink
                    } else {
                        frame.palette.marker
                    };
                    literal = true;
                    tokens = cache.syntax.tokens(doc, index);
                }
                Block::TableSource => literal = true,
                Block::Table(id) => {
                    let table = &doc.tables[id];
                    let searching = frame.contains_match(
                        doc.lines[table.lines.start].range.start
                            ..doc.lines[table.lines.end - 1].range.end,
                    );
                    let columns = cache.columns(
                        doc,
                        table,
                        width,
                        frame
                            .pans
                            .get(&table.lines.start)
                            .copied()
                            .unwrap_or_default(),
                    );
                    if index == table.delimiter() && !searching && !active {
                        // A header-only table may end the note. Preserve its
                        // bottom margin for the virtual caret below the grid.
                        self.hidden = index + 1 < doc.lines.len();
                        return Ok(());
                    }
                    if let Some(cells) = table.cells(index)
                        && !searching
                        && (!active
                            || frame.reveal.touching(&line.range).iter().all(|s| {
                                cells
                                    .iter()
                                    .any(|c| c.start <= s.start() && s.end() <= c.end)
                            }))
                    {
                        let header = index == table.lines.start;
                        // Keep the outside column grips out of the editable text.
                        // The space stays put when the document becomes read-only.
                        if header {
                            self.top += TABLE_MARGIN;
                            y += TABLE_MARGIN;
                        }
                        self.width = self.width.min(columns.x(columns.count));
                        self.background = Background::Table {
                            columns: columns.clone(),
                            header,
                            last: index == table.last_row(),
                        };
                        ty.bold = header;
                        ty.height = ty.size * 1.5;
                        ty.color = frame.palette.ink;
                        for (col, cell) in cells.iter().enumerate() {
                            let available = (columns.width(col) - pan::CELL_CHROME).max(1.);
                            let mut content = table.content(doc, index, col);
                            for s in frame.reveal.touching(cell) {
                                if cell.start <= s.start() && s.end() <= cell.end {
                                    content.start = content.start.min(s.start());
                                    content.end = content.end.max(s.end());
                                }
                            }
                            let (view, pictures) = if !preview_cell(doc, index, &content) {
                                (DisplayLine::literal(doc, content), vec![])
                            } else {
                                project(frame, index, content, available, cache)
                            };
                            let format = Format {
                                hang: None,
                                ty,
                                align: table.alignments[col],
                                tokens: math_tokens(&view, frame.palette),
                                pictures,
                            };
                            self.parts.push(Paragraph::shape(
                                view,
                                x + columns.x(col) + 11.,
                                y + 8.,
                                available,
                                format,
                                &mut cache.layouts,
                            )?);
                        }
                        self.bottom += 7.;
                        if index == table.last_row() {
                            self.bottom += TABLE_MARGIN;
                        }
                        return Ok(());
                    }
                    literal = true;
                }
                Block::Equation(_) => {
                    literal = true;
                    tokens = highlight::math(doc.text(index), 0, frame.palette);
                    ty.color = frame.palette.math;
                }
                _ => {}
            }
        }
        let (view, pictures) = if literal {
            (DisplayLine::literal(doc, self.range.clone()), vec![])
        } else {
            project(frame, index, self.range.clone(), width, cache)
        };
        if !literal {
            // A continued image or equation still owns a keyboard row.
            // Keep its height even when the visible glyph is on an earlier row.
            tokens = math_tokens(&view, frame.palette);
        }
        let item = line.item.as_ref().filter(|_| !literal);
        let hang = item.map(|item| item.content);
        let format = Format {
            hang,
            ty,
            align: Alignment::Left,
            tokens,
            pictures,
        };
        let paragraph = Paragraph::shape(view, x, y, width, format, &mut cache.layouts)?;
        if let Some(item) = item {
            // Derive list guides from the shaped indentation. A fixed
            // character width drifts into the text in proportional fonts.
            let prefix = |i: usize| {
                let row = &doc.lines[i];
                row.quote.as_ref().map_or(row.range.start, |q| {
                    let end = q.start + doc.source[q.clone()].rfind('>').unwrap() + 1;
                    end + usize::from(doc.source[end..q.end].starts_with([' ', '\t']))
                })
            };
            let marker_x =
                |at| zoom::base(paragraph.position(TextPoint::new(at, Affinity::Right)).x);
            let start = prefix(index);
            let marker = marker_x(item.marker.start);
            let mut parent = item.parent;
            for _ in 0..16 {
                let Some(i) = parent else { break };
                let Some(outer) = &doc.lines[i].item else {
                    break;
                };
                let spaces = outer.marker.start.saturating_sub(prefix(i));
                let left = marker_x((start + spaces).min(item.marker.start));
                if left + 2. < marker && left < x + width * 0.6 {
                    self.guides
                        .push(left + ((marker - left) * 0.5).min(ty.size * 0.5));
                }
                parent = outer.parent;
            }
        }
        self.parts.push(paragraph);
        Ok(())
    }

    pub(super) fn selection_margin(
        &self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let span = self
            .parts
            .iter()
            .filter_map(|part| part.selection_span(range.clone()))
            .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))?;
        // Use the entire column, even for short lines and individual cells.
        let right = if self.grid() {
            let width = zoom::base(bounds.size.width);
            bounds.right() - px(PlainTextEditor::markdown_end_inset(width))
        } else {
            bounds.left() + px(self.left + self.width)
        };
        Some(Bounds::from_corners(
            point(right, bounds.top() + px(span.start)),
            point(bounds.right(), bounds.top() + px(span.end)),
        ))
    }

    pub(super) fn margin_caret(&self, below: bool) -> Point<Pixels> {
        let y = if below {
            self.height - self.bottom + 16.
        } else {
            2.
        };
        point(px(self.left), px(y))
    }

    pub fn position(&self, pos: TextPoint) -> Option<Point<Pixels>> {
        if self.hidden || pos.offset.0 < self.range.start || pos.offset.0 > self.range.end {
            return None;
        }
        if let Some((at, caret)) = self.edge
            && pos.offset.0 == at
        {
            return Some(caret);
        }
        let part = self.part(pos)?;
        Some(part.position(pos))
    }
    pub(in crate::surface) fn caret_metrics(&self, pos: TextPoint) -> (f32, f32) {
        if self.edge.is_some_and(|(at, _)| at == pos.offset.0) {
            return (HEIGHT, paragraph::BODY_SIZE);
        }
        self.part(pos)
            .map_or((HEIGHT, paragraph::BODY_SIZE), |part| {
                (part.row_height, part.ty.size)
            })
    }

    pub(super) fn part(&self, pos: TextPoint) -> Option<&Paragraph> {
        self.parts
            .iter()
            .find(|p| p.view.source.start <= pos.offset.0 && pos.offset.0 <= p.view.source.end)
    }
    fn nearest(&self, x: f32) -> Option<&Paragraph> {
        let n = self.parts.len();
        if n == 0 {
            return None;
        }
        let col = self.columns().map_or(0, |cols| {
            cols.column((x - self.left).clamp(0., (self.width - 0.01).max(0.)))
        });
        self.parts.get(col)
    }
    pub fn hit(&self, p: Point<Pixels>) -> TextPoint {
        self.nearest(zoom::base(p.x))
            .map(|part| part.hit(p))
            .unwrap_or_else(|| TextPoint::new(self.range.start, Affinity::Right))
    }
    #[cfg(feature = "markdown-check")]
    pub fn first_visible_text(&self) -> &str {
        if self.concealed_fence() || self.parts.is_empty() {
            ""
        } else {
            &self.parts[0].view.text
        }
    }
    fn concealed_fence(&self) -> bool {
        matches!(
            self.background,
            Background::Code {
                concealed: true,
                ..
            }
        )
    }
    pub fn grid(&self) -> bool {
        matches!(self.background, Background::Table { .. })
    }
    pub(super) fn columns(&self) -> Option<pan::Columns> {
        if let Background::Table { columns, .. } = &self.background {
            Some(columns.clone())
        } else {
            None
        }
    }
    pub(super) fn grid_bounds(&self, origin: Point<Pixels>) -> Option<Bounds<Pixels>> {
        self.grid()
            .then(|| rect(origin, self.left, self.top, self.width, self.body_height()))
    }
    // Keep the entire hit area within the last row's bottom padding.
    // One geometry drives drawing, the cursor and pointer capture.
    pub(super) fn scroll_thumb(&self, origin: Point<Pixels>) -> Option<Bounds<Pixels>> {
        let Background::Table {
            ref columns,
            last: true,
            ..
        } = self.background
        else {
            return None;
        };
        if columns.limit < 0.1 || self.width <= 20. {
            return None;
        }
        let width = (self.width * self.width / (columns.limit + self.width)).max(20.);
        let x = columns.offset / columns.limit * (self.width - width);
        Some(rect(
            origin,
            self.left + x,
            self.top + self.body_height() - 6.,
            width,
            6.,
        ))
    }
    fn body_height(&self) -> f32 {
        let margin = if matches!(self.background, Background::Table { last: true, .. }) {
            TABLE_MARGIN
        } else {
            0.
        };
        self.height
            - self.top
            - margin
            - if self.bottom >= PAGE_BOTTOM {
                PAGE_BOTTOM
            } else {
                0.
            }
    }
    pub fn preview_start(&self) -> Option<usize> {
        self.preview.as_ref().and_then(|p| p.block)
    }
    pub fn block_preview(&self) -> bool {
        self.preview_start().is_some()
    }
    #[cfg(feature = "markdown-check")]
    pub fn live_preview(&self) -> bool {
        !self.parts.is_empty()
            && (self.preview.is_some()
                || self.parts.iter().any(|part| {
                    part.view
                        .changes
                        .iter()
                        .any(|r| r.source.is_empty() && r.object.is_some())
                }))
    }
    pub fn copy_bounds(&self) -> Option<Bounds<Pixels>> {
        if self.width < 40. || !matches!(self.background, Background::Code { label: Some(_), .. }) {
            return None;
        }
        Some(Bounds::new(
            point(px(self.left + self.width - 29.), px(self.top + 1.)),
            size(px(24.), px(24.)),
        ))
    }
    pub(super) fn build_targets(&mut self, frame: &Frame, index: usize) {
        if self.hidden || (frame.mode != EditorMode::Markdown && !frame.json) {
            return;
        }
        let doc = &frame.doc;
        let line = &doc.lines[index];
        let h = self.body_height();
        let origin = Point::default();
        if let Some(collapsed) = self.fold {
            let bounds = if !frame.json
                && let Some(part) = self.parts.first()
            {
                let left = (part.x - 37.).max(0.);
                rect(
                    origin,
                    left,
                    part.y + part.row_height * 0.5 - 12.,
                    part.x - left - 3.,
                    24.,
                )
            } else {
                rect(origin, self.left - 26., self.top, 26., h)
            };
            self.controls
                .push(Target::new(Control::Fold(index), bounds));
            if !frame.json
                && collapsed
                && let Some(marker) = self.fold_marker()
            {
                self.controls
                    .push(Target::new(Control::Fold(index), marker));
            }
        }
        if frame.json {
            return;
        }
        if let Some(bounds) = self.copy_bounds() {
            self.controls
                .push(Target::new(Control::Copy(index), bounds));
        }
        if let Background::Table {
            ref columns,
            header,
            ..
        } = self.background
            && frame.editable
        {
            if header {
                for col in columns.visible(self.width) {
                    let start = columns.x(col).max(0.);
                    let end = columns.x(col + 1).min(self.width);
                    if end - start < 20. {
                        continue;
                    }
                    self.controls.push(Target::new(
                        Control::Column(index, col),
                        rect(
                            origin,
                            self.left + start + 1.,
                            self.top - 16.,
                            end - start - 2.,
                            16.,
                        ),
                    ));
                }
            }
            self.controls.push(Target::new(
                Control::Row(index),
                rect(origin, self.left - 18., self.top + 1., 18., h - 2.),
            ));
        }
        if self.block_preview() || matches!(self.background, Background::Rule) {
            // Keep selection drags across these large controls available.
            self.controls.push(Target::new(
                Control::Block(self.preview_start().unwrap_or(index)),
                rect(origin, self.left, self.top, self.width, h),
            ));
        }
        if line.spans.len() > 512 {
            return;
        }
        let clip = self.grid_bounds(origin);
        let base = self.controls.len();
        let visible = self.visible_parts();
        for part in &self.parts[visible] {
            if let Some(bounds) = part.task_bounds() {
                self.controls
                    .push(Target::new(Control::Task(index), bounds));
            }
            if let Some(callout) = &line.callout
                && !frame.active(&self.range)
            {
                for bounds in part.text_bounds(callout.clone()) {
                    self.controls
                        .push(Target::new(Control::Callout(index), bounds));
                }
            }
            for &id in &line.spans {
                let span = &doc.spans[id];
                if span.range.end <= part.view.source.start
                    || span.range.start >= part.view.source.end
                {
                    continue;
                }
                let (action, range) = match &span.kind {
                    Kind::Link {
                        image: false,
                        target,
                        destination,
                        ..
                    } if target.closed && !destination.is_empty() => {
                        let action = if frame.active(&span.range)
                            || doc.line_at(span.range.start) != doc.line_at(span.range.end)
                        {
                            Control::RawLink(id)
                        } else {
                            Control::Link(id)
                        };
                        if matches!(action, Control::RawLink(_)) && span.content != target.inner {
                            for bounds in part.text_bounds(target.inner.clone()) {
                                self.controls.push(Target::new(action, bounds));
                            }
                        }
                        (
                            action,
                            if matches!(action, Control::Link(_)) {
                                // Include any rendered icon and padding. Ordinary
                                // link delimiters still have zero display width.
                                span.range.clone()
                            } else {
                                span.content.clone()
                            },
                        )
                    }
                    Kind::Math { .. } | Kind::Link { image: true, .. }
                        if part
                            .view
                            .changes
                            .iter()
                            .any(|c| !c.source.is_empty() && c.object == Some(id)) =>
                    {
                        let action = if matches!(span.kind, Kind::Math { .. }) {
                            Control::Math(id)
                        } else {
                            Control::Image(id)
                        };
                        (action, span.range.clone())
                    }
                    _ => continue,
                };
                for bounds in part.text_bounds(range) {
                    self.controls.push(Target::new(action, bounds));
                }
            }
        }
        if let Some(b) = clip {
            for target in &mut self.controls[base..] {
                target.bounds = target.bounds.intersect(&b);
            }
            self.controls
                .retain(|t| t.bounds.size.width > px(0.) && t.bounds.size.height > px(0.));
        }
    }

    fn visible_parts(&self) -> Range<usize> {
        self.columns()
            .map_or(0..self.parts.len(), |cols| cols.visible(self.width))
    }
    pub fn adjacent(&self, pos: TextPoint, x: Pixels, down: bool) -> Option<TextPoint> {
        let part = self.part(pos)?;
        let row = part.row_index(pos);
        let index = if down { row + 1 } else { row.checked_sub(1)? };
        if index >= part.layout.rows().len() {
            return None;
        }
        Some(part.hit(point(
            x,
            px(part.y + part.row_height * (index as f32 + 0.5)),
        )))
    }
    pub fn edge(&self, pos: TextPoint, end: bool) -> Option<TextPoint> {
        let part = self.part(pos)?;
        let r = &part.layout.rows()[part.row_index(pos)];
        let (at, a) = if end {
            (r.end, Affinity::Left)
        } else {
            (r.start, Affinity::Right)
        };
        Some(TextPoint::new(part.view.to_source(at, a), a))
    }
    pub fn caret_height(&self, point: TextPoint) -> f32 {
        self.part(point).map_or(HEIGHT, |part| part.row_height)
    }
}

fn math_tokens(view: &DisplayLine, palette: Palette) -> highlight::Tokens {
    let mut tokens = Vec::new();
    for decoration in &view.decorations {
        if decoration.style == crate::markdown::Style::Math {
            let range = &decoration.display;
            tokens.extend(highlight::math(
                &view.text[range.clone()],
                range.start,
                palette,
            ));
        }
    }
    tokens.sort_unstable_by_key(|(r, _)| r.start);
    tokens
}

fn preview_cell(doc: &Markdown, line: usize, range: &Range<usize>) -> bool {
    if range.len() > 16_384 && doc.source[range.clone()].encode_utf16().count() > 16_384 {
        return false;
    }
    let mut count = 0;
    let mut math = 0;
    for &id in &doc.lines[line].spans {
        let span = &doc.spans[id];
        if span.range.start < range.end && range.start < span.range.end {
            count += 1;
            math += usize::from(matches!(span.kind, Kind::Math { .. }));
            if count > 512 || math > 64 {
                return false;
            }
        }
    }
    true
}

fn project(
    frame: &Frame,
    index: usize,
    range: Range<usize>,
    width: f32,
    cache: &mut Cache,
) -> (DisplayLine, Vec<(usize, Picture)>) {
    let mut pictures = Vec::new();
    let doc = &frame.doc;
    let line = &doc.lines[index];
    let mut view = DisplayLine::project_objects(
        doc,
        index,
        range.clone(),
        &frame.reveal,
        true,
        |id, live| {
            let span = &doc.spans[id];
            if frame.contains_match(span.range.clone()) {
                return None;
            }
            let Some(pic) = cache.assets.resolve(doc, id) else {
                if matches!(span.kind, Kind::Link { image: true, .. }) {
                    let (message, style) = cache.assets.image_message(doc, id);
                    return Some((message.into(), Some(style)));
                }
                return None;
            };
            let max_height = if matches!(span.kind, Kind::Math { .. }) {
                86.
            } else {
                let start = line.item.as_ref().map_or_else(
                    || line.quote.as_ref().map_or(range.start, |q| q.end),
                    |t| t.content,
                );
                let standalone = span.range.start >= start
                    && doc.source[start..span.range.start].trim().is_empty()
                    && (span.range.end >= range.end
                        || doc.source[span.range.end..range.end].trim().is_empty());
                if standalone { 360. } else { 74. }
            };
            if live || span.range.start >= range.start {
                pictures.push((id, pic.fit(width - 6., max_height)));
            }
            Some(("\u{fffc}".into(), None))
        },
    );
    for &id in &line.spans {
        let span = &doc.spans[id];
        let Kind::Link {
            image: false,
            destination,
            wiki,
            target,
        } = &span.kind
        else {
            continue;
        };
        if !target.closed
            || destination.is_empty()
            || span.range.end <= range.start
            || span.range.start >= range.end
        {
            continue;
        }
        if let Some(style) = cache.assets.link_style(destination, *wiki) {
            let raw = frame.active(&span.range)
                || span.range.start < range.start
                || span.range.end > range.end;
            if raw && span.content != target.inner {
                view.decorations.push(crate::markdown::Decoration {
                    display: view.display_range(target.inner.clone()),
                    style,
                });
            }
            view.decorations.push(crate::markdown::Decoration {
                display: view.display_range(if raw {
                    span.content.clone()
                } else {
                    doc.link_label(span)
                }),
                style,
            });
        }
    }
    // Search for syntax or object contents must reveal the underlying
    // characters. Ordinary prose matches keep all unrelated styling.
    if frame.contains_match(range.clone())
        && view
            .changes
            .iter()
            .any(|c| frame.contains_match(c.source.clone()))
    {
        return (DisplayLine::literal(&frame.doc, range), vec![]);
    }
    (view, pictures)
}

impl RichRow {
    pub fn paint(
        &self,
        bounds: Bounds<Pixels>,
        frame: &Frame,
        show_caret: bool,
        matches: &[Range<usize>],
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.hidden {
            return;
        }
        let at = bounds.origin;
        let (left, w, y, h) = (self.left, self.width, self.top, self.body_height());
        self.paint_block(bounds, frame, window, cx);
        match &self.background {
            Background::Code { .. } | Background::Paper => {}
            Background::Meta => {
                window.paint_quad(fill(rect(at, left, y, w, h), rgb(frame.palette.code)))
            }
            Background::Rule => {
                let inset = self
                    .quote
                    .as_ref()
                    .map_or(0., |q| blocks::quote_inset(q.depth));
                window.paint_quad(fill(
                    rect(at, left + inset, y + (h - 2.) / 2., w - inset - 4., 2.),
                    rgb(frame.palette.rule),
                ));
            }
            Background::Table {
                columns,
                header,
                last,
            } => {
                let border = rgb(frame.palette.rule);
                if *header {
                    window.paint_quad(fill(rect(at, left, y, w, h), rgb(frame.palette.header)));
                }
                window.paint_quad(fill(rect(at, left, y, w, 1.), border));
                if *last {
                    window.paint_quad(fill(rect(at, left, y + h - 1., w, 1.), border))
                }
                let visible = columns.visible(w);
                for i in visible.start..=visible.end {
                    let x = columns.x(i).clamp(0., w - 1.);
                    window.paint_quad(fill(rect(at, left + x, y, 1., h), border));
                }
                if let Some(r) = frame.rectangle {
                    let i = frame.doc.line_at(self.range.start);
                    if (r.top..=r.bottom).contains(&i)
                        && columns.x(r.right + 1) > 0.
                        && columns.x(r.left) < w
                    {
                        let start = columns.x(r.left).max(0.);
                        let origin = left + start;
                        let extent = columns.x(r.right + 1).min(w) - start;
                        let border = rgb(frame.palette.strong);
                        if i == r.top {
                            window.paint_quad(fill(rect(at, origin, y, extent, 2.), border));
                        }
                        if i == r.bottom {
                            window
                                .paint_quad(fill(rect(at, origin, y + h - 2., extent, 2.), border));
                        }
                        for xx in [origin, origin + extent - 2.] {
                            window.paint_quad(fill(rect(at, xx, y, 2., h), border));
                        }
                    }
                }
                if let Some(mut thumb) = self.scroll_thumb(at) {
                    thumb.origin.y += px(1.);
                    thumb.size.height -= px(2.);
                    window.paint_quad(fill(thumb, rgb(frame.palette.marker)).corner_radii(px(2.)));
                }
            }
        }
        for &guide in &self.guides {
            window.paint_quad(fill(
                rect(at, guide, y, 1., h),
                rgb(frame.palette.ink).opacity(0.18),
            ));
        }
        if !frame.json && self.fold.is_some() {
            self.paint_heading(at, frame, window, cx);
        } else if let Some(collapsed) = self.fold {
            let middle = self
                .parts
                .first()
                .map_or(y + 16., |p| p.y + p.row_height / 2.);
            if collapsed
                && let Some(fold) = frame
                    .json_data
                    .as_deref()
                    .and_then(|d| d.as_ref().ok())
                    .and_then(|data| data.folds.get(&frame.doc.line_at(self.range.start)))
                && let Some(part) = self.parts.last()
            {
                let end = part.position(TextPoint::new(self.range.end, Affinity::Right));
                label(
                    fold.marker,
                    (0., 0.),
                    15.,
                    frame.palette.link,
                    at + end,
                    window,
                    cx,
                );
            }
            blocks::paint_disclosure(
                at + point(px(left - 15.), px(middle)),
                collapsed,
                if collapsed {
                    frame.palette.link
                } else {
                    frame.palette.muted
                },
                window,
                cx,
            );
        }
        if let Some(preview) = &self.preview {
            preview.paint(self, at, window);
        }
        if let Some((text, y)) = self.preview_message {
            let text = if self.width < 225. {
                "No preview"
            } else {
                text
            };
            label(
                text,
                (self.left + 6., y + 2.),
                12.,
                frame.palette.muted,
                at,
                window,
                cx,
            );
        }
        let grid = self.grid_bounds(at);
        if !self.concealed_fence() {
            window.with_content_mask(grid.map(|bounds| ContentMask { bounds }), |window| {
                for part in &self.parts[self.visible_parts()] {
                    part.paint(at, &frame.selection, matches, window, cx.reduce_motion());
                }
            });
        }
        for target in &self.controls {
            target.paint(at, frame, window);
        }
        if let Some(error) = frame.json_data.as_deref().and_then(|a| a.as_ref().err())
            && (self.range.start..=self.range.end).contains(&error.offset)
            && let Some(part) = self.parts.first()
        {
            let origin = at + part.position(TextPoint::new(error.offset, Affinity::Right));
            let mut wave = PathBuilder::stroke(px(1.3));
            wave.move_to(origin + point(px(0.), px(part.row_height - 2.)));
            for i in 1..=6 {
                wave.line_to(
                    origin
                        + point(
                            px(i as f32 * 1.5),
                            px(part.row_height - if i % 2 == 0 { 2. } else { 4. }),
                        ),
                );
            }
            if let Ok(path) = wave.build() {
                window.paint_path(path, rgb(frame.palette.danger));
            }
        }
        if show_caret {
            for s in frame.selection.touching(&self.range) {
                if s.is_empty()
                    && let Some(p) = self.position(s.head)
                    && (self.edge.is_some() || grid.is_none_or(|b| b.contains(&(at + p))))
                {
                    let (height, size) = self.caret_metrics(s.head);
                    caret::paint(
                        window,
                        at + p,
                        height,
                        size,
                        s.head == frame.head,
                        frame.palette.dark,
                    );
                }
            }
        }
        if self.error.is_some() {
            window.paint_quad(fill(
                rect(at, left - 8., y, 2., h),
                rgb(frame.palette.warning),
            ))
        }
    }
}
