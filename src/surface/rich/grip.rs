//! Table grips use source lines, never transient display row ordinals.
//! Pointer movement paints a preview. Only release changes the root buffer.
use super::*;
use crate::markdown::table::{Cells, Table};

pub(super) struct Drag {
    revision: Revision,
    table: usize,
    control: Control,
    start: Point<Pixels>,
    pointer: Point<Pixels>,
    grab: Pixels,
    moved: bool,
    // Preserve the painted row when it scrolls out of the virtual list.
    source: Rc<RichRow>,
}

impl Drag {
    pub(super) fn begin(
        doc: &Markdown,
        view: &Viewport,
        control: Control,
        p: Point<Pixels>,
    ) -> Option<Self> {
        let line = match control {
            Control::Row(line) | Control::Column(line, _) => line,
            _ => return None,
        };
        let Block::Table(table) = doc.lines.get(line)?.block else {
            return None;
        };
        let visible = view.rows.get(&line)?;
        let Content::Rich(source) = &visible.content else {
            return None;
        };
        let bounds = source.grid_bounds(visible.bounds.origin)?;
        let grab = match control {
            Control::Row(_) => p.y - bounds.top(),
            Control::Column(_, col) => p.x - bounds.left() - px(source.columns()?.x(col)),
            _ => return None,
        };
        Some(Self {
            revision: doc.revision,
            table,
            control,
            start: p,
            pointer: p,
            grab,
            moved: false,
            source: source.clone(),
        })
    }

    fn motion(&mut self, p: Point<Pixels>) {
        self.pointer = p;
        self.moved |= (p.x - self.start.x).abs() > px(4.) || (p.y - self.start.y).abs() > px(4.);
    }

    // Recompute the drop slot from the current visible rows. Their heights
    // can differ because cells may wrap, contain images or use hard breaks.
    fn target(&self, view: &Viewport, table: &Table) -> Option<Control> {
        let (first, first_row, bounds) = rows(view, table).next()?;
        let p = self.pointer;
        let margin = px(32.);
        match self.control {
            Control::Row(line) => {
                if p.x < bounds.left() - margin || p.x > bounds.right() + margin {
                    return None;
                }
                let mut dest = line;
                let top = p.y - self.grab;
                let bottom = top + self.source.grid_bounds(Point::default())?.size.height;
                for (i, _, b) in rows(view, table) {
                    if i < line && top <= b.center().y {
                        return Some(Control::Row(i));
                    }
                    if i > line && bottom >= b.center().y {
                        dest = i;
                    }
                }
                Some(Control::Row(dest))
            }
            Control::Column(line, col) if first == table.lines.start => {
                let (_, _, last) = rows(view, table).next_back()?;
                if p.y < bounds.top() - margin || p.y > last.bottom() + margin {
                    return None;
                }
                let columns = first_row.columns()?;
                let x = zoom::base(p.x - bounds.left() - self.grab) + columns.width(col) * 0.5;
                Some(Control::Column(
                    line,
                    columns.column(x.clamp(0., zoom::base(bounds.size.width) - 0.01)),
                ))
            }
            _ => None,
        }
    }

    fn command(&self, view: &Viewport, doc: &Markdown) -> Option<Command> {
        let table = doc.tables.get(self.table)?;
        let dest = self.target(view, table)?;
        if self.control == dest {
            return None;
        }
        let cell = |i, c| table.content(doc, i, c).start;
        match (self.control, dest) {
            (Control::Row(a), Control::Row(b)) => Some(Command::MoveTableRow(Cells {
                anchor: cell(a, 0),
                head: cell(b, 0),
            })),
            (Control::Column(i, a), Control::Column(_, b)) => {
                Some(Command::MoveTableColumn(Cells {
                    anchor: cell(i, a),
                    head: cell(i, b),
                }))
            }
            _ => None,
        }
    }
}

fn rows<'a>(
    view: &'a Viewport,
    table: &Table,
) -> impl DoubleEndedIterator<Item = (usize, &'a RichRow, Bounds<Pixels>)> {
    view.rows
        .range(table.lines.clone())
        .filter_map(|(&i, row)| {
            let Content::Rich(r) = &row.content else {
                return None;
            };
            let b = r.grid_bounds(row.bounds.origin)?;
            view.bounds.filter(|viewport| viewport.intersects(&b))?;
            Some((i, r.as_ref(), b))
        })
}

impl PlainTextEditor {
    pub(in crate::surface) fn gripping(&self) -> bool {
        self.markdown
            .as_ref()
            .is_some_and(|s| s.interaction.grip.is_some())
    }
    pub(in crate::surface) fn scroll_grip(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.markdown.as_ref() else {
            return;
        };
        let Some(drag) = state.interaction.grip.as_ref().filter(|d| d.moved) else {
            return;
        };
        let Some(table) = state
            .doc
            .as_ref()
            .and_then(|doc| doc.tables.get(drag.table))
        else {
            return;
        };
        if matches!(drag.control, Control::Column(..)) {
            let p = drag.pointer;
            self.pan_at_edge(table.lines.start, p, cx);
            return;
        }
        let view = self.viewport.borrow();
        let Some(b) = view.bounds else { return };
        let Some((first, _, top)) = rows(&view, table).next() else {
            return;
        };
        let Some((last, _, bottom)) = rows(&view, table).next_back() else {
            return;
        };
        let p = drag.pointer;
        if p.x < top.left() - px(32.) || p.x > top.right() + px(32.) {
            return;
        }
        let delta = if p.y < b.top() + px(16.) && (first > table.lines.start || top.top() < b.top())
        {
            -px(HEIGHT)
        } else if p.y > b.bottom() - px(16.)
            && (last + 1 < table.lines.end || bottom.bottom() > b.bottom())
        {
            px(HEIGHT)
        } else {
            return;
        };
        self.list.scroll_by(delta);
        cx.notify();
    }

    pub(in crate::surface) fn grip_motion(
        &mut self,
        p: Point<Pixels>,
        down: bool,
        cx: &mut Context<Self>,
    ) {
        if !down {
            self.stop_drag();
        } else if let Some(drag) = self
            .markdown
            .as_mut()
            .and_then(|s| s.interaction.grip.as_mut())
        {
            drag.motion(p);
            self.drag_point = Some(p);
        }
        cx.notify();
    }

    pub(super) fn drop_grip(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let Some(mut drag) = state.interaction.grip.take() else {
            return;
        };
        self.autoscroll = None;
        self.drag_point = None;
        cx.notify();
        let Some(doc) = state.doc.clone() else { return };
        if state.mode != EditorMode::Markdown
            || self.input.held()
            || self.input.session.is_read_only()
            || drag.revision != doc.revision
            || !doc.matches(&self.input.session.snapshot())
        {
            return;
        }
        drag.motion(e.position);
        if !drag.moved {
            if self.viewport.borrow().control_at(e.position) == Some(drag.control) {
                self.show_options(drag.control, e.position, cx);
            }
            return;
        }
        let Some(command) = drag.command(&self.viewport.borrow(), &doc) else {
            return;
        };
        self.markdown_command(command, cx);
        // Keep the entire moved strip selected for Copy, Cut and Delete.
        self.reveal = false;
        let Some(doc) = self.structure() else { return };
        let head = self.input.range().start;
        let Some((table, line, col)) = doc.table_at(head) else {
            return;
        };
        let anchor = match drag.control {
            Control::Row(_) => table.content(&doc, line, 0).start,
            Control::Column(..) => table.content(&doc, table.lines.start, col).start,
            _ => return,
        };
        self.markdown.as_mut().unwrap().cells = Some(Cells { anchor, head });
    }
}

impl PlainTextEditor {
    pub(in crate::surface) fn paint_grip(&self, window: &mut Window) {
        let Some(state) = self.markdown.as_ref() else {
            return;
        };
        let Some(drag) = state.interaction.grip.as_ref() else {
            return;
        };
        let view = self.viewport.borrow();
        let Some(viewport) = view.bounds else { return };
        let Some(table) = state.doc.as_ref().and_then(|d| d.tables.get(drag.table)) else {
            return;
        };
        let Some(target) = drag.target(&view, table) else {
            return;
        };
        let Some((_, header, first)) = rows(&view, table).next() else {
            return;
        };
        let Some((_, _, last)) = rows(&view, table).next_back() else {
            return;
        };
        let Some(cols) = header.columns() else { return };
        let strip = Bounds::from_corners(first.origin, last.bottom_right());
        let mask = viewport.intersect(&strip);
        let painter = Preview {
            palette: state.palette,
            empty: SelectionSet::default(),
            cols: cols.clone(),
            strip,
        };
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            match (drag.control, target) {
                (Control::Row(from), Control::Row(to)) => {
                    let Some((_, _, dest)) = rows(&view, table).find(|(i, _, _)| *i == to) else {
                        return;
                    };
                    let Some(src) = drag.source.grid_bounds(Point::default()) else {
                        return;
                    };
                    // Move neighbors out of the way. Hit-testing keeps using the
                    // original measurements, so the preview never feeds back into
                    // the target calculation, even with mixed row heights.
                    if from != to {
                        let shift = if from < to {
                            -src.size.height
                        } else {
                            src.size.height
                        };
                        for (i, row, b) in rows(&view, table) {
                            if i != from && (from.min(to)..=from.max(to)).contains(&i) {
                                painter.row(row, b.top() + shift, i == table.lines.start, window);
                            }
                        }
                    }
                    let slot = if to > from {
                        dest.bottom() - src.size.height
                    } else {
                        dest.top()
                    };
                    painter.gap(Bounds::new(point(first.left(), slot), src.size), window);
                    let y = (drag.pointer.y - drag.grab)
                        .max(first.top())
                        .min(last.bottom() - src.size.height);
                    painter.row(&drag.source, y, from == table.lines.start, window);
                    let selected = Bounds::new(point(first.left(), y), src.size);
                    painter.highlight(selected, window);
                }
                (Control::Column(_, from), Control::Column(_, to)) => {
                    let width = px(cols.width(from));
                    let left = (drag.pointer.x - drag.grab)
                        .max(strip.left() + px(cols.x(0)))
                        .min(strip.left() + px(cols.x(cols.count)) - width);
                    // Preserve each neighbor's own width and wrapping as the
                    // dragged column crosses it, including a clipped neighbor.
                    let (slot, delta) = if from < to {
                        (strip.left() + px(cols.x(to + 1)) - width, -width)
                    } else {
                        (strip.left() + px(cols.x(to)), width)
                    };
                    let visible = cols.visible(zoom::base(strip.size.width));
                    let first_col = visible.start.saturating_sub(1).max(from.min(to));
                    let last_col = (visible.end + 1).min(from.max(to) + 1);
                    for (i, row, b) in rows(&view, table) {
                        let cell = |x| Bounds::new(point(x, b.top()), size(width, b.size.height));
                        for source in first_col..last_col {
                            if source == from {
                                continue;
                            }
                            let destination = Bounds::new(
                                point(strip.left() + px(cols.x(source)) + delta, b.top()),
                                size(px(cols.width(source)), b.size.height),
                            );
                            painter.background(destination, i == table.lines.start, window);
                            if let Some(part) = row.parts.get(source) {
                                part.paint(
                                    view.rows[&i].bounds.origin + point(delta, px(0.)),
                                    &painter.empty,
                                    &[],
                                    window,
                                    true,
                                );
                            }
                        }
                        painter.gap(cell(slot), window);
                        painter.background(cell(left), i == table.lines.start, window);
                        if let Some(part) = row.parts.get(from) {
                            let delta = left - strip.left() - px(cols.x(from));
                            part.paint(
                                view.rows[&i].bounds.origin + point(delta, px(0.)),
                                &painter.empty,
                                &[],
                                window,
                                true,
                            );
                        }
                    }
                    let origin = point(left, first.top());
                    painter.highlight(Bounds::new(origin, size(width, strip.size.height)), window);
                }
                _ => {}
            }
        });
    }
}

// Paint only the affected rows or columns over the grid. The same measured
// paragraphs keep wrapping, inline marks and attachment positions intact.
struct Preview {
    palette: Palette,
    empty: SelectionSet,
    cols: pan::Columns,
    strip: Bounds<Pixels>,
}

impl Preview {
    fn gap(&self, b: Bounds<Pixels>, window: &mut Window) {
        self.background(b, false, window);
        window.paint_quad(fill(b, rgb(self.palette.selected)));
    }

    fn background(&self, b: Bounds<Pixels>, header: bool, window: &mut Window) {
        let color = if header {
            self.palette.header
        } else {
            self.palette.paper
        };
        window.paint_quad(fill(b, rgb(color)));
        window.paint_quad(
            outline(b, rgb(self.palette.rule), BorderStyle::Solid).border_widths(px(0.5)),
        );
    }
    fn row(&self, row: &RichRow, y: Pixels, header: bool, window: &mut Window) {
        let Some(source) = row.grid_bounds(Point::default()) else {
            return;
        };
        let b = Bounds::new(point(self.strip.left(), y), source.size);
        self.background(b, header, window);
        for col in self.cols.visible(zoom::base(self.strip.size.width)) {
            let at = self.strip.left() + px(self.cols.x(col));
            window.paint_quad(fill(
                Bounds::new(point(at, y), size(px(1.), b.size.height)),
                rgb(self.palette.rule),
            ));
            if let Some(part) = row.parts.get(col) {
                part.paint(b.origin - source.origin, &self.empty, &[], window, true);
            }
        }
    }
    fn highlight(&self, b: Bounds<Pixels>, window: &mut Window) {
        window.paint_quad(fill(b, rgb(self.palette.ink).opacity(0.08)));
        window.paint_quad(
            outline(b, rgb(self.palette.strong), BorderStyle::Solid).border_widths(px(2.)),
        );
    }
}

#[cfg(feature = "markdown-check")]
impl Viewport {
    pub(in crate::surface) fn grip_point(
        &self,
        line: usize,
        column: Option<usize>,
    ) -> Option<Point<Pixels>> {
        let control = column.map_or(Control::Row(line), |col| Control::Column(line, col));
        self.targets()
            .find(|t| t.action == control)
            .map(|t| t.bounds.center())
    }
}
