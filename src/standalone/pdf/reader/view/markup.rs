use super::super::super::{annotations::COLORS, geometry::Quad};
use super::*;

fn overlay(quads: Vec<Quad>, fill: u32) -> impl IntoElement {
    projected(quads, fill, true)
}

fn projected(quads: Vec<Quad>, fill: u32, outline: bool) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let mut polygon = PathBuilder::fill();
            let mut stroke = PathBuilder::stroke(px(1.35));
            for q in &quads {
                let (cx, cy) = q.center();
                let mut corners: [(f32, f32); 4] =
                    std::array::from_fn(|i| (q.0[2 * i], q.0[2 * i + 1]));
                let angle = |(x, y): (f32, f32)| (y - cy).atan2(x - cx);
                corners.sort_by(|a, b| angle(*a).total_cmp(&angle(*b)));
                for (i, (x, y)) in corners.iter().enumerate() {
                    let pt = bounds.origin + point(bounds.size.width * *x, bounds.size.height * *y);
                    for path in [&mut polygon, &mut stroke] {
                        if i == 0 {
                            path.move_to(pt);
                        } else {
                            path.line_to(pt);
                        }
                    }
                }
                polygon.close();
                stroke.close();
            }
            if let Ok(path) = polygon.build() {
                w.paint_path(path, rgba(fill));
            }
            if outline && let Ok(path) = stroke.build() {
                w.paint_path(path, rgba(0x2563ebdb));
            }
        },
    )
    .absolute()
    .inset_0()
}

impl View<'_, '_> {
    pub(super) fn markup(&self, mut card: Div, page: &Page, frame: Rect, index: usize) -> Div {
        if let Some((_, q)) = self
            .reader
            .passage
            .linked
            .as_ref()
            .filter(|(i, _)| *i == index)
        {
            card = card.child(overlay(q.clone(), 0x3989ff38));
            for region in q.iter().filter_map(|q| q.visible()) {
                card = card.child(place(frame.project(region)).cursor_pointer());
            }
        }
        if let Some(quotes) = self.reader.panel.notes.quotes.get(&index) {
            let amber: Vec<_> = quotes
                .iter()
                .filter(|q| {
                    q.stored.is_none() && self.reader.passage.focus.as_ref() != Some(&q.focus)
                })
                .flat_map(|q| q.quads.iter().copied())
                .collect();
            if !amber.is_empty() {
                for area in amber.iter().filter_map(|q| q.visible()) {
                    card = card.child(place(frame.project(area)).cursor_pointer());
                }
                card = card.child(projected(amber, 0xfacc153f, false));
            }
        }
        if let Some(hover) = self.host.hovered(self.reader, index, page) {
            card = card.child(overlay(hover.to_vec(), 0x3989ff45));
        }
        for h in &page.highlights {
            for q in &h.quads {
                if let Some(region) = q.visible() {
                    card = card.child(place(frame.project(region)).cursor_pointer());
                }
            }
        }
        if let Some(p) = self.reader.picker.as_ref().filter(|p| {
            p.page == index
                && (p.hit().is_some() || p.origin.is_some() || p.recovered())
                && !p.stale
        }) {
            card = card.child(overlay(
                p.regions().into_owned(),
                if p.preview.is_some() {
                    0x3989ff50
                } else {
                    0x3989ff12
                },
            ));
        }
        card
    }

    pub(super) fn with_picker(&self, mut surface: Stateful<Div>) -> Stateful<Div> {
        let Self {
            reader, p, cx, id, ..
        } = *self;
        let Some(picker) = &reader.picker else {
            return surface;
        };
        let (rect, viewport) = if let Some(layout) = &reader.layout {
            let Some(rect) = picker.anchor(layout) else {
                return surface;
            };
            (rect, layout.viewport())
        } else {
            // A replacement may have a PDF header but fail native decoding.
            // Keep the comment accessible while opening and in the error state.
            (
                Rect::default(),
                Size {
                    width: self.width,
                    height: 0.,
                },
            )
        };
        let saving = self.host.writing.as_ref() == Some(&reader.source);
        let editable = reader.editable() && !saving;
        if editable
            && let Some(layout) = &reader.layout
            && let Some(handles) = picker.handles(layout)
        {
            for (i, (x, y)) in handles.into_iter().enumerate() {
                let (key, label, hint) = if i == 0 {
                    (
                        "pdf-start",
                        "Resize highlight start",
                        "Drag start or use ⇧⌥← and ⇧⌥→",
                    )
                } else {
                    (
                        "pdf-end",
                        "Resize highlight end",
                        "Drag end or use ⌥← and ⌥→",
                    )
                };
                surface = surface.child(
                    place(Rect {
                        x: x - 8.,
                        y: y - 8.,
                        w: 16.,
                        h: 16.,
                    })
                    .id(key)
                    .role(Role::Button)
                    .aria_label(label)
                    .tooltip(tip(hint, p))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(10.))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(0xffffff))
                            .bg(rgb(0x2764d7))
                            .shadow_sm(),
                    ),
                );
            }
        }
        if matches!(reader.drag, Some(Drag::Resize { .. })) {
            return surface;
        }
        let hit = picker.hit();
        let comment = hit.map_or("", |h| h.comment.trim());
        let editing = picker.field.is_some();
        let overlap = picker.hits.len() > 1 && !editing;
        let width = (viewport.width - 16.).clamp(100., if editing { 344. } else { 310. });
        let compact = width < 300.;
        let small = width < 218.;
        let saved_text = !editing && !comment.is_empty();
        let read_only = !reader.editable();
        let error = picker.error.as_deref().or_else(|| {
            read_only.then_some(if hit.is_some_and(|h| h.locked) {
                "This highlight is locked. You can still copy a reference."
            } else {
                "This PDF is read-only. You can still copy a reference."
            })
        });
        let backlinks = (!editing && !picker.stale)
            .then(|| reader.panel.notes.for_picker(picker))
            .flatten();
        let link_height = backlinks.map_or(0., |links| 28. * links.len().min(4) as f32);
        let comment_height = if editing {
            137.
        } else if saved_text && read_only {
            96.
        } else if saved_text {
            33.
        } else {
            0.
        };
        let height = 42.
            + comment_height
            + if overlap { 31. } else { 0. }
            + if error.is_some() { 60. } else { 0. }
            + if small { 33. } else { 0. }
            + if backlinks.is_some() {
                link_height + 24.
            } else {
                0.
            };
        let left = rect.x.clamp(8., (viewport.width - width - 8.).max(8.));
        let offset = if hit.is_some() { 12. } else { 8. };
        let below = rect.y + rect.h + offset;
        let top = if below + height <= viewport.height - 6. {
            below
        } else {
            rect.y - height - offset
        }
        .clamp(6., (viewport.height - height - 6.).max(6.));
        let mut popup = div()
            .id("pdf-annotations")
            .role(Role::Group)
            .aria_label(if hit.is_some() {
                "PDF reference actions"
            } else {
                "PDF selection actions"
            })
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .text_size(px(metrics::DETAIL))
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(p.line))
            .shadow_md()
            .occlude()
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_context_menu(|_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation());
        let button =
            |key, label, tool, enabled| self.button(key, label, Action::Markup(tool), enabled);
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .p(px(6.))
            .gap(px(4.));
        if editing {
            row = row.child(div().px(px(4.)).font_weight(FontWeight::MEDIUM).child(
                if picker.recovered() {
                    "Recovered comment"
                } else {
                    "Comment"
                },
            ));
        } else {
            row = row.child(
                button(
                    "pdf-copy-reference",
                    "Copy reference",
                    Tool::Copy,
                    self.references && !saving,
                )
                .px(px(6.))
                .bg(rgb(p.hover))
                .gap(px(5.))
                .child(mask(icons::LINK, p.text).size(px(14.)))
                .when(!compact, |el| el.child("Copy reference")),
            );
        }
        let mut colors = div().flex().items_center().gap(px(2.));
        for (i, (name, rgb_values)) in COLORS.iter().enumerate() {
            let color = rgb_values
                .iter()
                .fold(0u32, |value, c| (value << 8) | (c * 255.).round() as u32);
            let chosen = picker.color() == Some(i);
            let label = if hit.is_none() {
                format!("Highlight in {}", name.to_lowercase())
            } else {
                format!("{name} highlight")
            };
            colors = colors.child(
                tool_button(
                    ("pdf-color", i),
                    label.clone(),
                    size(px(metrics::COMPACT), px(metrics::COMPACT)),
                    p.line,
                    editable,
                    cx.listener(move |app, _, w, cx| {
                        app.pdf_action(id, Action::Markup(Tool::Color(i)), w, cx)
                    }),
                )
                .aria_toggled(Toggled::from(chosen))
                .tooltip(tip(label, p))
                .child(
                    div()
                        .size(px(17.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(color))
                        .border_1()
                        .border_color(rgba(0x0000001c))
                        .when(chosen, |d| {
                            d.child(mask(icons::CHECK, 0x151515).size(px(12.)))
                        }),
                ),
            );
        }
        row = row.child(colors);
        if !editing {
            row = row.child(
                button(
                    "pdf-comment",
                    if comment.is_empty() {
                        "Add comment"
                    } else {
                        "Edit comment"
                    },
                    Tool::Comment,
                    editable,
                )
                .child(mask(icons::PENCIL, p.muted).size(px(15.))),
            );
        }
        popup = popup.child(row);
        if let Some(field) = &picker.field {
            popup = popup
                .child(
                    div()
                        .mx(px(7.))
                        .h(px(92.))
                        .rounded(px(5.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgb(p.ring))
                        .child(field.editor.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .justify_end()
                        .p(px(7.))
                        .child(
                            button(
                                "pdf-cancel-comment",
                                "Cancel comment",
                                Tool::Cancel,
                                !saving,
                            )
                            .px(px(8.))
                            .child("Cancel"),
                        )
                        .child(
                            button(
                                "pdf-save-comment",
                                "Save comment (⌘↵)",
                                Tool::Save,
                                editable,
                            )
                            .px(px(10.))
                            .child(if saving {
                                "Saving…"
                            } else {
                                "Save"
                            }),
                        ),
                );
        } else if saved_text {
            popup = popup.child(
                div()
                    .id("pdf-note")
                    .border_t_1()
                    .border_color(rgb(p.line))
                    .px(px(11.))
                    .py(px(8.))
                    .when_else(
                        read_only,
                        |el| {
                            el.max_h(px(96.))
                                .overflow_y_scroll()
                                .child(comment.to_string())
                        },
                        |el| {
                            el.truncate()
                                .child(comment.lines().next().unwrap_or("").to_string())
                        },
                    )
                    .when(editable, |el| {
                        el.cursor_pointer()
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.pdf_action(id, Action::Markup(Tool::Comment), w, cx)
                            }))
                    }),
            );
        }
        if let Some(links) = backlinks.cloned() {
            let app = cx.entity();
            popup = popup.child(
                div()
                    .border_t_1()
                    .border_color(rgb(p.line))
                    .py(px(4.))
                    .id("pdf-referenced-in")
                    .role(Role::Group)
                    .aria_label("Referenced in")
                    .child(
                        div()
                            .px(px(11.))
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(p.muted))
                            .child("Referenced in"),
                    )
                    .child(
                        uniform_list("pdf-popup-backlinks", links.len(), move |range, _, cx| {
                            app.update(cx, |app, cx| {
                                let Some(reader) = app.pdf.readers.get(&id) else {
                                    return Vec::new();
                                };
                                let panel = &reader.panel;
                                if !reader
                                    .picker
                                    .as_ref()
                                    .and_then(|picker| panel.notes.for_picker(picker))
                                    .is_some_and(|current| Arc::ptr_eq(current, &links))
                                {
                                    return Vec::new();
                                }
                                range
                                    .map(|i| highlights::backlink(id, app, links[i], true, p, cx))
                                    .collect()
                            })
                        })
                        .w_full()
                        .h(px(link_height)),
                    ),
            );
        }
        if overlap {
            popup = popup.child(
                div()
                    .border_t_1()
                    .border_color(rgb(p.line))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .child(
                        button(
                            "pdf-prior-highlight",
                            "Previous overlapping highlight",
                            Tool::Cycle(true),
                            !saving,
                        )
                        .child("‹"),
                    )
                    .child(format!("{} of {}", picker.active + 1, picker.hits.len()))
                    .child(
                        button(
                            "pdf-next-highlight",
                            "Next overlapping highlight",
                            Tool::Cycle(false),
                            !saving,
                        )
                        .child("›"),
                    ),
            );
        }
        if let Some(message) = error {
            popup = popup.child(
                div()
                    .px(px(10.))
                    .pb(px(8.))
                    .text_color(rgb(if picker.error.is_some() {
                        p.error
                    } else {
                        p.muted
                    }))
                    .child(message.to_owned()),
            );
        }
        #[cfg(feature = "markdown-check")]
        let popup = popup.child(picker.bounds.measure());
        surface.child(popup)
    }
}
