//! Find keeps the same platform input handler, history and IME behavior
//! as the page. Display the query on one horizontally scrolling line.
use super::*;
use ui::icons;

pub(in crate::surface) struct FindLine(Paragraph);
impl FindLine {
    pub fn caret_metrics(&self) -> (f32, f32) {
        (self.0.row_height, self.0.ty.size)
    }

    pub fn hit(&self, p: Point<Pixels>) -> TextPoint {
        self.0.hit(p)
    }
    pub fn position(&self, point: TextPoint) -> Option<Point<Pixels>> {
        let r = &self.0.view.source;
        (r.start <= point.offset.0 && point.offset.0 <= r.end).then(|| self.0.position(point))
    }
}
fn query_view(snapshot: &Snapshot, head: usize) -> DisplayLine {
    let source = snapshot.text();
    // Bound shaping work even when the complete over-limit paste remains
    // in the text field for correction or copying.
    let at = source.byte_to_char(head);
    let from = source.char_to_byte(at.saturating_sub(1024));
    let end = source.char_to_byte((at + 1024).min(source.len_chars()));
    let mut view = DisplayLine {
        source: from..end,
        text: String::new(),
        changes: vec![],
        decorations: vec![],
    };
    let text = source.byte_slice(from..end).to_string();
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '\n' | '\r') {
            let pair = c == '\r' && chars.next_if(|(_, c)| *c == '\n').is_some();
            let start = view.text.len();
            view.text.push_str("\\n");
            view.changes.push(crate::markdown::Replacement {
                source: from + i..from + i + 1 + usize::from(pair),
                display: start..view.text.len(),
                object: None,
            });
        } else {
            view.text.push(c);
        }
    }
    view
}

impl PlainTextEditor {
    fn find_palette(&self) -> Palette {
        self.markdown.as_ref().map_or(LIGHT, |s| s.palette)
    }
    pub(in crate::surface) fn query_line(
        &self,
        window: &Window,
        cx: &App,
        show_caret: bool,
    ) -> AnyElement {
        let (mut colors, placeholder, (point_size, height, title)) = match &self.field {
            Some(LineField::Name {
                dark,
                placeholder,
                style,
                ..
            }) => (
                ui::Palette::resolve(*dark, window.appearance()).document(),
                *placeholder,
                match style {
                    SingleLineStyle::Title { size, height } => (*size, *height, true),
                    SingleLineStyle::Search => (15., 24., false),
                    SingleLineStyle::Field => (ui::metrics::BODY, 24., false),
                },
            ),
            Some(LineField::Find(owner)) => (
                owner.upgrade().map_or(LIGHT, |e| e.read(cx).find_palette()),
                "Find in note…",
                (13., 24., false),
            ),
            None => unreachable!("single-line field"),
        };
        let snapshot = self.input.session.snapshot();
        let focus = self.focus.is_focused(window);
        let mut head = self.input.session.selection().head;
        let selection = if !focus && matches!(self.field, Some(LineField::Name { .. })) {
            head = TextPoint::default();
            SelectionSet::default()
        } else {
            self.input.session.selections().clone()
        };
        let viewport = self.viewport.clone();
        let composing = self.input.marked();
        let view = query_view(&snapshot, head.offset.0);
        // The focused Find input uses Obim's primary selection colors. The
        // note, filename and other single-line fields keep their own ink.
        let mut tokens = Vec::new();
        if focus && matches!(self.field, Some(LineField::Find(_))) {
            colors.selected = colors.primary;
            for part in selection
                .touching(&view.source)
                .iter()
                .filter(|s| !s.is_empty())
            {
                tokens.push((view.display_range(part.bytes()), colors.primary_fg));
            }
        }
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let empty = view.text.is_empty();
                let format = Format {
                    hang: None,
                    ty: Type {
                        size: point_size,
                        height,
                        bold: title,
                        mono: false,
                        color: colors.ink,
                        colors,
                    },
                    align: Alignment::Left,
                    tokens,
                    pictures: vec![],
                };
                let Ok(mut line) = Paragraph::shape(
                    view,
                    0.,
                    0.,
                    1_000_000.,
                    format,
                    &mut paragraph::Layouts::default(),
                ) else {
                    return;
                };
                let caret = line.position(head);
                let room = zoom::base(bounds.size.width).max(4.) - 3.;
                line.x = (room - zoom::base(caret.x)).min(0.);
                let origin = bounds.origin;
                window.with_content_mask(Some(ContentMask { bounds }), |w| {
                    if empty && !placeholder.is_empty() {
                        let face = font(ui::metrics::FONT);
                        let run = text_run(
                            placeholder.len(),
                            if title { face.bold() } else { face },
                            colors.muted,
                        );
                        let hint = w.text_system().shape_line(
                            placeholder.into(),
                            px(point_size),
                            &[run],
                            None,
                        );
                        let _ = hint.paint(
                            origin + point(px(2.), px(0.)),
                            px(height),
                            TextAlign::Left,
                            None,
                            w,
                            cx,
                        );
                    } else {
                        line.paint(origin, &selection, &[], w, true);
                    }
                    if let Some(range) = composing {
                        for b in line.text_bounds(range) {
                            w.paint_quad(fill(
                                Bounds::new(
                                    origin + point(b.left(), px(height - 3.)),
                                    size(b.size.width, px(1.)),
                                ),
                                rgb(colors.link),
                            ));
                        }
                    }
                    if show_caret && selection.all_empty() {
                        caret::paint(
                            w,
                            origin + line.position(head),
                            height,
                            point_size,
                            true,
                            colors.dark,
                        );
                    }
                });
                viewport.borrow_mut().rows.insert(
                    0,
                    VisibleRow {
                        bounds,
                        content: Content::Query(Box::new(FindLine(line))),
                    },
                );
            },
        )
        .size_full()
        .into_any_element()
    }

    pub(in crate::surface) fn find_panel(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let colors = self.find_palette();
        let width = zoom::base(
            self.viewport
                .borrow()
                .bounds
                .map_or(window.viewport_size().width, |pane| pane.size.width),
        );
        let compact = width < 196.;
        let narrow = width < 120.;
        let query = self.query.as_ref().unwrap();
        let expanded = query.read(cx).input.session.snapshot().len_bytes() > 0;
        let focused = query.read(cx).focus.is_focused(window);
        let count = self.find.ranges.len();
        let selected = self.input.range();
        let index = self
            .find
            .ranges
            .binary_search_by_key(&selected.start, |r| r.start)
            .ok()
            .filter(|&i| self.find.ranges[i] == selected);
        let label = if self.find_over_limit {
            "Use at most 4,096 characters".into()
        } else if count == 0 {
            "No results".into()
        } else {
            let which = index.map_or_else(String::new, |i| format!("{} / ", i + 1));
            let plural = if count == 1 { "" } else { "s" };
            format!("{which}{count} result{plural}")
        };
        let visible_label = if !compact {
            label.clone()
        } else if self.find_over_limit {
            "4,096 max".into()
        } else if count == 0 {
            "No results".into()
        } else {
            index.map_or_else(|| count.to_string(), |i| format!("{}/{count}", i + 1))
        };
        let target = size(
            px(if narrow { 20. } else { ui::metrics::CONTROL }),
            px(ui::metrics::COMPACT),
        );
        let mut panel = div()
            .id("find-panel")
            .role(Role::Search)
            .aria_label("Find in note")
            .w_full()
            .max_w(px(352.))
            .font_family(ui::metrics::FONT)
            .line_height(px(20.))
            .rounded(px(8.))
            .bg(rgb(colors.popover))
            .shadow(vec![
                BoxShadow::new(px(0.), px(4.), black().opacity(0.10)).blur_radius(px(16.)),
                BoxShadow::new(px(0.), px(1.), black().opacity(0.05)).blur_radius(px(3.)),
            ])
            .border_1()
            .border_color(rgb(colors.rule))
            .child(
                div()
                    .h(px(ui::metrics::FIELD))
                    .flex()
                    .items_center()
                    .pl(px(if compact { 4. } else { 11. }))
                    .pr(px(if compact { 2. } else { 7. }))
                    .gap(px(if compact { 2. } else { 8. }))
                    .rounded(px(ui::metrics::CONTROL_RADIUS))
                    .border_1()
                    .border_color(rgb(if self.find_over_limit {
                        colors.danger
                    } else if focused {
                        colors.strong
                    } else {
                        colors.popover
                    }))
                    .when(!compact, |row| {
                        row.child(ui::mask(icons::SEARCH, colors.muted).size(px(14.)))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(ui::metrics::COMPACT))
                            .overflow_hidden()
                            .child(query.clone()),
                    )
                    .child(
                        ui::tool_button(
                            "close-find",
                            "Close search",
                            target,
                            colors.code,
                            true,
                            cx.listener(|s, _, w, cx| s.close_find(w, cx)),
                        )
                        .rounded(px(8.))
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .child(ui::mask(icons::CLOSE, colors.muted).size(px(14.))),
                    ),
            );
        if expanded {
            let nav = |back: bool| {
                let (id, label, direction) = if back {
                    (
                        "find-previous",
                        "Previous search result",
                        icons::Direction::Up,
                    )
                } else {
                    ("find-next", "Next search result", icons::Direction::Down)
                };
                ui::tool_button(
                    id,
                    label,
                    target,
                    colors.code,
                    count > 0,
                    cx.listener(move |s, _, w, cx| s.find_next(back, w, cx)),
                )
                .rounded(px(8.))
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .child(direction.arrow(colors.muted, px(14.)))
            };
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(31.))
                    .gap(px(2.))
                    .px(px(if compact { 2. } else { 8. }))
                    .border_t_1()
                    .border_color(rgb(colors.rule))
                    .when(!narrow || count != 0, |r| {
                        r.child(nav(true)).child(nav(false))
                    })
                    .child(
                        div()
                            .id("find-count")
                            .role(Role::Status)
                            .aria_label(format!("Search results, {label}"))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .pr(px(if compact { 0. } else { 4. }))
                            .text_size(px(ui::metrics::DETAIL))
                            .text_color(rgb(if self.find_over_limit {
                                colors.danger
                            } else {
                                colors.muted
                            }))
                            .child(visible_label),
                    ),
            );
        }
        // CodeMirror reserves the complete results row when typing, so a
        // search jump cannot fall behind a panel whose height is changing.
        div()
            .flex()
            .flex_shrink_0()
            .justify_end()
            .w_full()
            .px(px(if compact { 2. } else { 8. }))
            .pt(px(8.))
            .child(panel)
            .into_any_element()
    }
}
