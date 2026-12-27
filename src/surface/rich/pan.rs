//! Horizontal offsets belong to individual tables, independent of scrolling
//! the note. All rows use the same content width and clipped column positions.
use super::*;
use crate::markdown::table::Table;

pub(super) fn page_inset(width: f32) -> f32 {
    // Match Obim's 7.5% page padding and centered 825px text measure.
    // Preserve the gutter for block handles in narrow editor splits.
    let padding = (width * 0.075).clamp(12., 48.).max(28f32.min(width * 0.1));
    ((width - 825. - scrollbar_gutter(width)) * 0.5)
        .max(padding.min(width * 0.15))
        .round()
}

pub(super) fn scrollbar_gutter(width: f32) -> f32 {
    // Reserve the right edge even as the scrollbar fades in and out.
    (width - 128.).clamp(0., 12.)
}

pub(super) fn text_width(width: f32) -> f32 {
    (width - page_inset(width) * 2. - scrollbar_gutter(width)).max(1.)
}

// A table cell has 10px on both sides and shares a one-pixel divider.
pub(super) const CELL_CHROME: f32 = 21.;

#[derive(Clone, Debug)]
pub(super) struct Columns {
    pub count: usize,
    step: f32,
    stops: Option<Rc<[f32]>>,
    pub offset: f32,
    pub limit: f32,
}

impl Cache {
    // All virtual rows, including a row measured for keyboard reveal before
    // it has been painted, use the same boundaries for a document revision.
    pub(super) fn columns(
        &mut self,
        doc: &Markdown,
        table: &Table,
        width: f32,
        offset: f32,
    ) -> Columns {
        let stops = self
            .table_stops
            .entry(table.lines.start)
            .or_insert_with(|| intrinsic_stops(doc, table, &mut self.layouts));
        Columns::new(width, table.alignments.len(), offset, stops.clone())
    }
}

// CodeMirror sizes small grids to their content. Limit measurement to simple,
// bounded tables. A wide grid or one with dynamic attachments uses the same
// wrapping and horizontal scrolling as before, independent of image loading.
fn intrinsic_stops(
    doc: &Markdown,
    table: &Table,
    layouts: &mut paragraph::Layouts,
) -> Option<Rc<[f32]>> {
    let count = table.alignments.len();
    let source_len =
        doc.lines[table.lines.end - 1].range.end - doc.lines[table.lines.start].range.start;
    if count * (table.lines.len() - 1) > 128 || source_len > 8192 {
        return None;
    }
    let mut widths = vec![36.0_f32; count];
    // Measure the idle projection, including the same inline code padding and
    // external-link glyphs as the final paragraphs. Never resize on selection.
    let inactive = Selection::caret(doc.source.len() + 1).into();
    for line in table.lines.clone().filter(|&i| i != table.delimiter()) {
        if doc.lines[line].spans.iter().any(|&id| {
            matches!(
                doc.spans[id].kind,
                crate::markdown::Kind::Math { .. }
                    | crate::markdown::Kind::Link { image: true, .. }
            )
        }) {
            return None;
        }
        for (col, width) in widths.iter_mut().enumerate() {
            let source = table.content(doc, line, col);
            if source.len() > 256 {
                return None;
            }
            if source.is_empty() {
                continue;
            }
            let view =
                DisplayLine::project_objects(doc, line, source, &inactive, true, |_, _| None);
            let format = Format {
                hang: None,
                ty: Type {
                    bold: line == table.lines.start,
                    ..Type::default()
                },
                align: Alignment::Left,
                tokens: vec![],
                pictures: vec![],
            };
            let measured = Paragraph::shape(view, 0., 0., 4096., format, layouts).ok()?;
            for i in 0..measured.layout.rows().len() {
                *width = (*width).max(measured.layout.row(i).width() as f32);
            }
        }
    }
    let mut stops = vec![0.];
    for width in widths {
        stops.push(*stops.last()? + width.ceil() + CELL_CHROME);
    }
    Some(stops.into())
}

impl Columns {
    fn new(width: f32, count: usize, offset: f32, stops: Option<Rc<[f32]>>) -> Self {
        let stops = stops.filter(|edges| edges[count] <= width);
        let step = (width / count as f32).max(width.clamp(1., 104.));
        let limit = if stops.is_some() {
            0.
        } else {
            (step * count as f32 - width).max(0.)
        };
        Self {
            count,
            step,
            stops,
            offset: offset.clamp(0., limit),
            limit,
        }
    }
    pub fn x(&self, col: usize) -> f32 {
        self.stops
            .as_ref()
            .map_or(col as f32 * self.step, |edges| edges[col])
            - self.offset
    }
    pub fn width(&self, col: usize) -> f32 {
        self.x(col + 1) - self.x(col)
    }
    pub fn column(&self, x: f32) -> usize {
        let x = x + self.offset;
        let index = if let Some(edges) = &self.stops {
            edges[1..].partition_point(|&edge| edge <= x)
        } else {
            (x / self.step).floor() as usize
        };
        index.min(self.count - 1)
    }
    pub fn visible(&self, width: f32) -> Range<usize> {
        self.column(0.)..self.column(width) + 1
    }
}

#[derive(Clone, Copy)]
pub(super) struct ThumbDrag {
    line: usize,
    start: Pixels,
    offset: f32,
    limit: f32,
    ratio: f32,
}

impl ThumbDrag {
    pub(super) fn begin(view: &Viewport, p: Point<Pixels>) -> Option<Self> {
        view.rows.iter().find_map(|(&line, visible)| {
            let Content::Rich(row) = &visible.content else {
                return None;
            };
            let thumb = row.scroll_thumb(visible.bounds.origin)?;
            if !thumb.contains(&p) {
                return None;
            }
            let columns = row.columns()?;
            let width = row.grid_bounds(visible.bounds.origin)?.size.width;
            let travel = zoom::base(width - thumb.size.width);
            (travel > 0.).then(|| Self {
                line,
                start: p.x,
                offset: columns.offset,
                limit: columns.limit,
                ratio: columns.limit / travel,
            })
        })
    }
}

impl State {
    fn pan_to(&mut self, table: &Table, x: f32, list: &ListState) -> bool {
        let start = table.lines.start;
        if (self.pans.get(&start).copied().unwrap_or_default() - x).abs() < 0.1 {
            return false;
        }
        if x == 0. {
            Rc::make_mut(&mut self.pans).remove(&start);
        } else {
            Rc::make_mut(&mut self.pans).insert(start, x);
        }
        self.cache
            .borrow_mut()
            .rows
            .retain(|i, _| !table.lines.contains(i));
        list.remeasure_items(table.lines.clone());
        true
    }
    pub(in crate::surface) fn reveal_column(
        &mut self,
        snapshot: &Snapshot,
        head: TextPoint,
        width: Pixels,
        list: &ListState,
    ) {
        if self.mode != EditorMode::Markdown {
            return;
        }
        let Some(doc) = self.synchronize(snapshot, list) else {
            return;
        };
        let Some((table, _, col)) = doc.table_at(head.offset.0) else {
            return;
        };
        let width = zoom::base(width);
        let width = text_width(width);
        let offset = self
            .pans
            .get(&table.lines.start)
            .copied()
            .unwrap_or_default();
        let columns = self.cache.borrow_mut().columns(&doc, table, width, offset);
        let left = columns.x(col);
        let right = columns.x(col + 1);
        let delta = if left < 0. {
            left
        } else {
            (right - width).max(0.)
        };
        self.pan_to(
            table,
            (columns.offset + delta).clamp(0., columns.limit),
            list,
        );
    }
}

impl PlainTextEditor {
    pub(in crate::surface) fn dragging_thumb(&self) -> bool {
        self.markdown
            .as_ref()
            .is_some_and(|s| s.interaction.thumb.is_some())
    }

    pub(in crate::surface) fn move_thumb(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let Some(drag) = state.interaction.thumb else {
            return;
        };
        let Some(doc) = state.doc.clone() else { return };
        let Some(Block::Table(id)) = doc.lines.get(drag.line).map(|l| &l.block) else {
            return;
        };
        let offset = drag.offset + zoom::base(x - drag.start) * drag.ratio;
        if state.pan_to(&doc.tables[*id], offset.clamp(0., drag.limit), &self.list) {
            self.reveal = false;
            cx.notify();
        }
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::surface) fn thumb_center(&self) -> Point<Pixels> {
        self.viewport
            .borrow()
            .rows
            .values()
            .find_map(|visible| {
                let Content::Rich(row) = &visible.content else {
                    return None;
                };
                row.scroll_thumb(visible.bounds.origin).map(|b| b.center())
            })
            .expect("no visible horizontal scroll thumb")
    }

    pub(in crate::surface) fn pan_selection(
        &mut self,
        p: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_source_mode() || self.additive_drag.is_some() {
            return false;
        }
        let Some(state) = self.markdown.as_ref() else {
            return false;
        };
        let Some(doc) = state.doc.as_ref() else {
            return false;
        };
        let anchor = state
            .cells
            .map_or(self.input.session.selection().anchor.offset.0, |s| s.anchor);
        let Some((table, _, _)) = doc.table_at(anchor) else {
            return false;
        };
        let row = self
            .viewport
            .borrow()
            .rows
            .range(table.lines.clone())
            .find_map(|(&line, v)| {
                (v.bounds.top() <= p.y && v.bounds.bottom() >= p.y).then_some(line)
            });
        row.is_some_and(|line| self.pan_at_edge(line, p, cx))
    }

    pub(super) fn pan_at_edge(
        &mut self,
        line: usize,
        p: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let direction = {
            let view = self.viewport.borrow();
            let Some(v) = view.rows.get(&line) else {
                return false;
            };
            let Content::Rich(row) = &v.content else {
                return false;
            };
            let Some(b) = row.grid_bounds(v.bounds.origin) else {
                return false;
            };
            if p.x < b.left() + px(14.) {
                -22.
            } else if p.x > b.right() - px(14.) {
                22.
            } else {
                return false;
            }
        };
        self.pan_table(line, direction, cx)
    }

    pub(in crate::surface) fn scroll_table(
        &mut self,
        event: &ScrollEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_source_mode()
            || self.input.held()
            || self
                .markdown
                .as_ref()
                .is_some_and(|s| s.interaction.menu.is_some())
        {
            return false;
        }
        let delta = event.delta.pixel_delta(px(36.));
        let dx = if delta.x.abs() >= delta.y.abs() {
            delta.x
        } else if event.modifiers.shift {
            delta.y
        } else {
            return false;
        };
        if dx == px(0.) {
            return false;
        }
        let row = self
            .viewport
            .borrow()
            .rows
            .iter()
            .find_map(|(&i, visible)| {
                let Content::Rich(row) = &visible.content else {
                    return None;
                };
                let b = row.grid_bounds(visible.bounds.origin)?;
                (event.position.x >= b.left()
                    && event.position.x <= b.right()
                    && event.position.y >= b.top() - px(16.)
                    && event.position.y <= b.bottom())
                .then_some(i)
            });
        row.is_some_and(|line| self.pan_table(line, -zoom::base(dx), cx))
    }

    pub(super) fn pan_table(&mut self, line: usize, dx: f32, cx: &mut Context<Self>) -> bool {
        let Some(state) = self.markdown.as_mut() else {
            return false;
        };
        let Some(doc) = state.doc.clone() else {
            return false;
        };
        let Some(Block::Table(id)) = doc.lines.get(line).map(|l| &l.block) else {
            return false;
        };
        let table = &doc.tables[*id];
        let Some(columns) = self.viewport.borrow().rows.get(&line).and_then(|visible| {
            let Content::Rich(row) = &visible.content else {
                return None;
            };
            row.columns()
        }) else {
            return false;
        };
        if columns.limit < 0.1 {
            return false;
        }
        let updated = state.pan_to(
            table,
            (columns.offset + dx).clamp(0., columns.limit),
            &self.list,
        );
        if updated {
            self.reveal = false;
            cx.notify();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Cache, Markdown, page_inset, scrollbar_gutter, text_width};
    use crate::Session;

    #[test]
    fn short_tables_size_columns_to_rendered_text_and_share_hit_boundaries() {
        let session = Session::new(
            "log".into(),
            "| Target | Filter | Seconds |\n| :-- | :-: | --: |\n| Pleiades | Blue | 30 |",
        );
        let doc = Markdown::parse(&session.snapshot());
        let table = &doc.tables[0];
        let mut cache = Cache::default();
        let columns = cache.columns(&doc, table, 480., 40.);
        assert_eq!(columns.limit, 0.);
        assert_eq!(columns.offset, 0.);
        assert!(columns.x(3) < 320.);
        assert!(columns.width(0) > columns.width(1));
        for col in 0..3 {
            assert_eq!(columns.column(columns.x(col)), col);
            assert_eq!(columns.column(columns.x(col + 1) - 0.1), col);
        }
        let narrow = cache.columns(&doc, table, 160., 999.);
        assert!(narrow.limit > 0.);
        assert_eq!(narrow.offset, narrow.limit);
        assert_eq!(narrow.column(159.), 2);
        assert_eq!(narrow.x(3), 160.);
        let wider = cache.columns(&doc, table, 680., narrow.offset);
        assert_eq!(columns.x(3), wider.x(3));
        assert_eq!(cache.table_stops.len(), 1);
    }

    #[test]
    fn large_or_dynamic_tables_use_the_bounded_grid() {
        let large = format!("| A | B |\n| - | - |\n{}", "| short | 1 |\n".repeat(64));
        for source in [
            large.as_str(),
            "| A | B |\n| - | - |\n| ![Map](star.png) | 2 |",
        ] {
            let session = Session::new("log".into(), source);
            let doc = Markdown::parse(&session.snapshot());
            let columns = Cache::default().columns(&doc, &doc.tables[0], 480., 0.);
            assert_eq!(columns.width(0), 240.);
            assert_eq!(columns.width(1), 240.);
        }
    }

    #[test]
    fn markdown_columns_leave_a_stable_edge_and_center_long_lines() {
        assert_eq!(page_inset(620.), 47.);
        assert_eq!(text_width(620.), 514.);
        assert_eq!(page_inset(932.), 48.);
        assert_eq!(scrollbar_gutter(620.), 12.);
        assert_eq!(scrollbar_gutter(112.), 0.);
        assert_eq!(page_inset(280.), 28.);
        for width in [96., 160., 280., 620., 932., 1280., 1600.] {
            assert_eq!(
                page_inset(width) * 2. + text_width(width) + scrollbar_gutter(width),
                width
            );
            assert!(text_width(width) > 0.);
            if width >= 932. {
                assert!((text_width(width) - 825.).abs() <= 1.);
            }
        }
    }
}
