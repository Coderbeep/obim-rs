use super::super::highlights::Line;
use super::super::{super::annotations::COLORS, highlights::Panel};
use super::*;

impl View<'_, '_> {
    pub(super) fn highlights(&self, panel: &Panel, width: f32) -> Stateful<Div> {
        let Self {
            id,
            p,
            cx,
            references,
            ..
        } = *self;
        let mut sidebar = div()
            .id("highlights-panel")
            .role(Role::Group)
            .aria_label("PDF highlights")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .bg(rgb(p.panel))
            .border_color(rgb(p.line))
            .occlude()
            .when_else(
                width > 0.,
                |el| el.w(px(width)).h_full().border_r_1(),
                |el| el.w_full().h(px(panel.top_height)).border_b_1(),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .h(px(39.))
                    .items_center()
                    .justify_between()
                    .px(px(10.))
                    .child(div().font_weight(FontWeight::MEDIUM).child("Highlights"))
                    .child(
                        self.button(
                            "pdf-close-highlights",
                            "Close highlights",
                            Action::Highlights,
                            true,
                        )
                        .child(mask(icons::CLOSE, p.muted)),
                    ),
            );
        let count = panel.notes.lines.len();
        if panel.notes.incomplete {
            sidebar = sidebar.child(
                div()
                    .px(px(11.))
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(p.muted))
                    .child("Some citations could not be loaded."),
            );
        }
        if panel.notes.geometry_limited {
            sidebar = sidebar.child(
                div()
                    .id("pdf-citation-overlay-limit")
                    .role(Role::Status)
                    .px(px(11.))
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(p.muted))
                    .child("Some selections are listed without a page overlay."),
            );
        }
        if count == 0 {
            let message = panel.error.as_deref().unwrap_or(if panel.rows.is_none() {
                "Loading highlights…"
            } else {
                "No highlights."
            });
            sidebar = sidebar.child(
                div()
                    .p(px(14.))
                    .text_color(rgb(p.muted))
                    .child(message.to_owned()),
            );
        } else {
            let app = cx.entity();
            sidebar = sidebar.child(
                div().flex_1().min_h_0().p(px(6.)).child(
                    uniform_list("pdf-highlights-list", count, move |range, _, cx| {
                        app.update(cx, |app, cx| {
                            let Some(panel) = app
                                .pdf
                                .readers
                                .get(&id)
                                .filter(|r| r.panel.open)
                                .map(|r| &r.panel)
                            else {
                                return Vec::new();
                            };
                            range
                                .filter_map(|i| {
                                    panel.notes.lines.get(i).map(|&line| {
                                        highlight_row(id, app, line, i, references, p, cx)
                                    })
                                })
                                .collect()
                        })
                    })
                    .size_full(),
                ),
            );
        }
        sidebar
    }
}

fn highlight_row(
    id: EntityId,
    app: &AppView,
    line: Line,
    i: usize,
    references: bool,
    p: Palette,
    cx: &Context<AppView>,
) -> Div {
    let reader = &app.pdf.readers[&id];
    let panel = &reader.panel;
    let mut copy_enabled = references;
    let (page, title, color, active, caption) = match line {
        Line::Stored(index) => {
            let row = &panel.rows.as_ref().unwrap()[index];
            let title = if row.title.is_empty() {
                panel
                    .notes
                    .lines
                    .get(i + 1)
                    .and_then(|next| match next {
                        Line::Note(n) => Some(panel.notes.references[*n].excerpt.as_str()),
                        _ => None,
                    })
                    .unwrap_or("Highlight")
            } else {
                row.title.as_str()
            };
            (
                row.page + 1,
                title,
                row.color,
                panel.selected == Some((row.page, row.id)),
                "Highlight",
            )
        }
        Line::Selection(index) => {
            let note = &panel.notes.references[index];
            let status = panel.notes.quote_status(note);
            copy_enabled &= status.is_none();
            let caption = status.unwrap_or_else(|| {
                if panel
                    .notes
                    .matching_quote(note)
                    .is_some_and(|q| q.ambiguous)
                {
                    "Multiple highlights"
                } else if note.focus.is_quote() {
                    "Quotation"
                } else {
                    "Selection"
                }
            });
            let passage = &reader.passage;
            let active = passage.focus.as_ref() == Some(&note.focus)
                && passage
                    .linked
                    .as_ref()
                    .is_some_and(|(page, _)| *page == note.page);
            (note.page + 1, note.excerpt.as_str(), 0, active, caption)
        }
        Line::Note(index) => return backlink(id, app, index, false, p, cx),
    };
    let color = COLORS[color]
        .1
        .iter()
        .fold(0u32, |result, c| (result << 8) | (c * 255.).round() as u32);
    let copy = format!("Copy reference to {title} on page {page}");
    div()
        .w_full()
        .min_w_0()
        .h(px(55.))
        .flex()
        .items_center()
        .gap(px(2.))
        .child(
            div()
                .id(("pdf-mark", i))
                .role(Role::Button)
                .aria_label(format!("{caption}, {title} on page {page}"))
                .tooltip(tip(format!("{caption} on page {page}\n{title}"), p))
                .overflow_hidden()
                .cursor_pointer()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(3.))
                .flex_1()
                .min_w_0()
                .h(px(51.))
                .px(px(8.))
                .rounded(px(6.))
                .when(active, |el| el.bg(rgb(p.hover)))
                .hover(move |el| el.bg(rgb(p.line)))
                .on_click(
                    cx.listener(move |app, _, w, cx| app.choose_panel_line(id, line, false, w, cx)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_color(rgb(p.muted))
                        .text_size(px(metrics::CAPTION))
                        .child(
                            div()
                                .flex_shrink_0()
                                .size(px(8.))
                                .rounded_full()
                                .bg(rgb(color)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(format!("{caption}, p. {page}")),
                        ),
                )
                .child(div().w_full().truncate().child(title.to_owned())),
        )
        .child(
            tool_button(
                ("pdf-copy-mark", i),
                copy.clone(),
                size(px(26.), px(26.)),
                p.line,
                copy_enabled,
                cx.listener(move |app, _, w, cx| app.choose_panel_line(id, line, true, w, cx)),
            )
            .tooltip(tip(copy, p))
            .rounded(px(6.))
            .child(mask(icons::COPY, p.muted).size(px(14.))),
        )
}

/// Both surfaces open the exact same occurrence. A late click cannot address
/// a different note after a buffer edit rebuilds the list.
pub(super) fn backlink(
    id: EntityId,
    app: &AppView,
    index: usize,
    compact: bool,
    p: Palette,
    cx: &Context<AppView>,
) -> Div {
    let panel = &app.pdf.readers[&id].panel;
    let refs = panel.notes.references.clone();
    let note = &refs[index];
    let (name, location) = panel.notes.label(app, index);
    let label = match &location {
        Some(location) => format!("Open {name}, {location}"),
        None => format!("Open {name}"),
    };
    let tooltip = if note.draft.is_some() {
        format!("{name}, line {}", note.line)
    } else {
        format!("{}, line {}", note.note.display(), note.line)
    };
    let excerpt: String = note.context().chars().take(160).collect();
    let height = if compact { 28. } else { 55. };
    let key = if compact {
        "pdf-popup-citation"
    } else {
        "pdf-citation"
    };
    div()
        .w_full()
        .min_w_0()
        .h(px(height))
        .pl(px(if compact { 4. } else { 14. }))
        .pr(px(2.))
        .child(
            div()
                .id((key, index))
                .h(px(height - 2.))
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(3.))
                .px(px(8.))
                .role(Role::Button)
                .aria_label(label)
                .tooltip(tip(tooltip, p))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |e| e.bg(rgb(p.line)))
                .on_click(cx.listener(move |app, _, w, cx| {
                    let Some(reader) = app.pdf.readers.get(&id) else {
                        return;
                    };
                    if reader.comment().is_some()
                        || !Arc::ptr_eq(&reader.panel.notes.references, &refs)
                    {
                        return;
                    }
                    if compact {
                        if !reader
                            .picker
                            .as_ref()
                            .and_then(|picker| reader.panel.notes.for_picker(picker))
                            .is_some_and(|group| group.contains(&index))
                        {
                            return;
                        }
                    } else if !reader.panel.open {
                        return;
                    }
                    if app.activate_column(id, w, cx) {
                        app.open_citation(refs[index].clone(), w, cx);
                    }
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(mask(icons::LINK, p.muted).size(px(12.)))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .when_some(location, |el, location| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(p.muted))
                                    .child(location),
                            )
                        }),
                )
                .when(!compact, |el| {
                    el.child(
                        div()
                            .truncate()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(p.muted))
                            .child(excerpt),
                    )
                }),
        )
}
