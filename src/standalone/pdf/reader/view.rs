//! Native PDF toolbar and virtualized page surface. The viewport contains
//! GPUI images and geometry only; no web view or second window is involved.
mod highlights;
mod markup;
use super::super::{engine::Destination, layout::Rect};
use super::{
    input::{Action, Drag},
    *,
};
use obim_native_editor::ui::*;
// Reader controls use window pixels regardless of workspace or document zoom.
use accesskit::{Role, Toggled};
use obim_native_editor::ui::context_menu::ContextMenuExt;
use obim_native_editor::ui::icons::mask;

struct View<'a, 'b> {
    id: EntityId,
    host: &'a Host,
    references: bool,
    reader: &'a Reader,
    width: f32,
    p: Palette,
    cx: &'a Context<'b, AppView>,
}

fn place(r: Rect) -> Div {
    div()
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w))
        .h(px(r.h))
}

impl View<'_, '_> {
    fn button(
        &self,
        key: &'static str,
        label: &'static str,
        action: Action,
        enabled: bool,
    ) -> Stateful<Div> {
        let Self { id, p, cx, .. } = *self;
        let primary = matches!(action, Action::Markup(Tool::Save));
        tool_button(
            key,
            label,
            size(px(26.), px(metrics::CONTROL)),
            if primary { p.primary_hover } else { p.line },
            enabled,
            cx.listener(move |app, _, w, cx| app.pdf_action(id, action, w, cx)),
        )
        .when(primary, |el| el.bg(rgb(p.text)).text_color(rgb(p.page)))
        .tooltip(tip(label, p))
    }

    fn toolbar(&self) -> Stateful<Div> {
        let Self {
            p,
            reader,
            width,
            cx,
            id,
            ..
        } = *self;
        let info = reader.info.as_ref();
        let pages = info.map_or(0, |i| i.pages.len());
        let index = reader.layout.as_ref().map_or(0, |l| l.position().page);
        let zoom = reader.layout.as_ref().map_or(1., Layout::scale);
        let mut bar = div()
            .id("pdf-toolbar")
            .role(Role::Toolbar)
            .aria_label("PDF controls")
            .h(px(TOOLBAR))
            .flex_shrink_0()
            .w_full()
            .flex()
            .items_center()
            .px(px(7.))
            .gap(px(3.))
            .border_b_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.panel))
            .text_color(rgb(p.muted))
            .overflow_hidden();
        let ready = pages > 0;
        if info.is_some_and(|i| !i.outline.is_empty()) {
            bar = bar.child(
                self.button("outline", "Document outline", Action::Outline, true)
                    .aria_toggled(Toggled::from(reader.outline))
                    .when(reader.outline, |b| b.bg(rgb(p.line)))
                    .child(mask(icons::LIST_UNORDERED, p.muted)),
            );
        }
        let field = div()
            .id("page-number")
            .h(px(25.))
            .w(px(if pages > 999 { 55. } else { 40. }))
            .rounded(px(6.))
            .border_1()
            .bg(rgb(p.outside))
            .text_color(rgb(p.text))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden();
        let field = if let Some(editor) = &reader.page_field {
            field
                .border_color(rgb(p.ring))
                .child(editor.clone())
                .on_mouse_down_out(cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                    if let Some(reader) = app.pdf.readers.get_mut(&id)
                        && let Some(field) = reader.page_field.take()
                    {
                        if event.button == MouseButton::Left
                            && let Ok(n) = field.read(cx).input.text().trim().parse::<usize>()
                        {
                            app.pdf_jump(id, n.saturating_sub(1), cx);
                        }
                        cx.notify();
                    }
                }))
        } else {
            field
                .role(Role::Button)
                .aria_label("Page number")
                .when(ready, |b| {
                    b.aria_description(format!("Page {} of {pages}", index + 1))
                })
                .border_color(rgb(p.line))
                .on_click_if(
                    ready,
                    cx.listener(move |app, _, w, cx| app.pdf_action(id, Action::EnterPage, w, cx)),
                )
                .when(ready, |el| el.cursor_text())
                .child(if ready {
                    (index + 1).to_string()
                } else {
                    "—".into()
                })
        };
        let arrows = width >= if pages > 999 { 348. } else { 295. };
        if arrows {
            bar = bar.child(
                self.button(
                    "previous-page",
                    "Previous page",
                    Action::Page(-1),
                    index > 0,
                )
                .child(icons::Direction::Left.chevron(p.muted, px(14.))),
            );
        }
        bar = bar
            .child(field)
            .child(div().px(px(3.)).whitespace_nowrap().child(if ready {
                format!("/ {pages}")
            } else {
                "/ —".into()
            }));
        if arrows {
            bar = bar.child(
                self.button("next-page", "Next page", Action::Page(1), index + 1 < pages)
                    .child(icons::Direction::Right.chevron(p.muted, px(14.))),
            );
        }
        if width > 515. {
            bar = bar.child(
                self.button("pdf-highlights", "Highlights", Action::Highlights, ready)
                    .aria_toggled(Toggled::from(reader.panel.open))
                    .px(px(8.))
                    .text_size(px(metrics::DETAIL))
                    .when(reader.panel.open, |b| {
                        b.bg(rgb(p.line)).text_color(rgb(p.text))
                    })
                    .child("Highlights"),
            );
        }
        bar = bar.child(div().flex_1().min_w_0());
        if !reader.selection.text.is_empty() && width > 414. {
            bar = bar.child(
                self.button("copy", "Copy selected text", Action::Copy, true)
                    .child(mask(icons::COPY, p.muted)),
            );
        }
        if width > 445. {
            bar = bar
                .child(
                    self.button(
                        "zoom-out",
                        "Zoom out",
                        Action::Zoom(1. / 1.15),
                        ready && zoom > 0.25,
                    )
                    .child(mask(icons::MINUS, p.muted)),
                )
                .child(
                    self.button("zoom-in", "Zoom in", Action::Zoom(1.15), ready && zoom < 5.)
                        .child(mask(icons::PLUS, p.muted)),
                );
        }
        bar.child(
            self.button("search", "Find in PDF", Action::Search, ready)
                .aria_expanded(reader.search.is_some())
                .when(reader.search.is_some(), |b| b.bg(rgb(p.line)))
                .child(mask(icons::SEARCH, p.muted)),
        )
        .child(
            self.button("view-settings", "View settings", Action::Options, ready)
                .when(ready, |el| el.menu_trigger(&reader.options, false))
                .px(px(5.))
                .gap(px(5.))
                .when(width >= 248., |b| b.child(format!("{:.0}%", zoom * 100.)))
                .child(mask(icons::CHEVRON, p.muted).size(px(11.))),
        )
    }

    fn search(&self, find: &Find) -> Stateful<Div> {
        let p = self.p;
        let total = find.matches.len();
        let expanded = !find.query.trim().is_empty();
        let count = if total == 0 && find.scanning.is_some() {
            "Searching…".into()
        } else if total == 0 {
            "No results".into()
        } else {
            format!(
                "{} / {total}{}",
                find.active.map_or(0, |n| n + 1),
                if total == engine::MAX_MATCHES {
                    "+"
                } else {
                    ""
                }
            )
        };
        let nav = |next| {
            self.button(
                if next { "find-next" } else { "find-previous" },
                if next {
                    "Next search result"
                } else {
                    "Previous search result"
                },
                Action::Result(next),
                total > 0,
            )
            .child(
                (if next {
                    icons::Direction::Down
                } else {
                    icons::Direction::Up
                })
                .chevron(p.muted, px(13.)),
            )
        };
        let inset = if self.width < 260. { 5. } else { 12. };
        div()
            .id("pdf-find")
            .role(Role::Search)
            .aria_label("Find in PDF")
            .absolute()
            .right(px(inset))
            .top(px(self.reader.panel.top_height + 9.))
            .w(px((self.width - 2. * inset).clamp(1., 354.)))
            .flex()
            .flex_col()
            .occlude()
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.line))
            .rounded(px(9.))
            .shadow_md()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(34.))
                    .px(px(7.))
                    .gap(px(6.))
                    .when(self.width > 180., |row| {
                        row.child(mask(icons::SEARCH, p.muted).size(px(14.)))
                    })
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h(px(26.))
                            .overflow_hidden()
                            .child(find.field.clone()),
                    )
                    .child(
                        self.button("close-search", "Close search", Action::CloseSearch, true)
                            .child(mask(icons::CLOSE, p.muted)),
                    ),
            )
            .when(expanded, |panel| {
                panel.child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(32.))
                        .gap(px(2.))
                        .px(px(7.))
                        .border_t_1()
                        .border_color(rgb(p.line))
                        .child(nav(false))
                        .child(nav(true))
                        .child(div().flex_1())
                        .child(
                            div()
                                .id("pdf-find-count")
                                .role(Role::Status)
                                .aria_label(format!("Search results, {count}"))
                                .min_w_0()
                                .truncate()
                                .text_size(px(metrics::DETAIL))
                                .text_color(rgb(p.muted))
                                .child(count),
                        ),
                )
            })
    }

    fn outline(&self, width: f32) -> Stateful<Div> {
        let Self {
            id, p, cx, reader, ..
        } = *self;
        let info = reader.info.as_ref().unwrap();
        let active = reader
            .layout
            .as_ref()
            .map(|l| l.position().page)
            .unwrap_or_default();
        let selected = info.outline.iter().rposition(|s| s.page <= active);
        let rows = info.outline.iter().enumerate().map(|(i, section)| {
            let page = section.page;
            div()
                .id(("section", i))
                .role(Role::Button)
                .aria_label(section.title.clone())
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(30.))
                .pr(px(8.))
                .pl(px(8. + section.depth.min(6) as f32 * 11.))
                .rounded(px(5.))
                .when(selected == Some(i), |el| el.bg(rgb(p.line)))
                .cursor_pointer()
                .hover(move |el| el.bg(rgb(p.line)))
                .on_click(cx.listener(move |app, _, w, cx| {
                    app.pdf_action(id, Action::OutlinePage(page), w, cx)
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(section.title.clone()),
                )
                .child(div().text_color(rgb(p.muted)).child((page + 1).to_string()))
        });
        div()
            .id("pdf-outline")
            .role(Role::Group)
            .aria_label("Document outline")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .h_full()
            .bg(rgb(p.panel))
            .border_r_1()
            .border_color(rgb(p.line))
            .occlude()
            .when(width > 0., |el| el.w(px(width)))
            .when(width == 0., |el| {
                el.absolute()
                    .left_0()
                    .top_0()
                    .w(px((self.width - 30.).min(248.)))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.))
                    .h(px(39.))
                    .child(div().font_weight(FontWeight::MEDIUM).child("Outline"))
                    .child(
                        self.button("close-outline", "Close outline", Action::Outline, true)
                            .child(mask(icons::CLOSE, p.muted)),
                    ),
            )
            .child(
                div()
                    .id("outline-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(6.))
                    .children(rows),
            )
    }

    fn page(&self, layout: &Layout, index: usize) -> Div {
        let Self { reader, p, .. } = *self;
        let rect = layout.rect(index);
        let page = self.host.page_for(reader.key(layout, index));
        let mut card = place(rect).shadow_sm().bg(rgb(0xffffff)).overflow_hidden();
        if let Some(page) = page {
            card = card.child(
                img(page.image.clone())
                    .object_fit(ObjectFit::Fill)
                    .size_full(),
            );
            let frame = Rect {
                x: 0.,
                y: 0.,
                w: rect.w,
                h: rect.h,
            };
            if let Some(find) = &reader.search {
                let first = find.matches.partition_point(|m| m.page < index);
                for (i, hit) in find
                    .matches
                    .iter()
                    .enumerate()
                    .skip(first)
                    .take_while(|(_, m)| m.page == index)
                {
                    let color = if Some(i) == find.active {
                        0xff990083
                    } else {
                        0xffdf0066
                    };
                    for region in &hit.rects {
                        card = card.child(place(frame.project(*region)).bg(rgba(color)));
                    }
                }
            }
            card = self.markup(card, page, frame, index);
            for mark in reader.selection.marks.iter().filter(|m| m.page == index) {
                for region in &mark.rects {
                    card = card.child(place(frame.project(*region)).bg(rgba(0x3989ff58)));
                }
            }
            for (i, link) in page.links.iter().enumerate() {
                let label = match &link.target {
                    Destination::Page(page) => format!("Page {}", page + 1),
                    Destination::Url(url) => url.clone(),
                };
                card = card.child(
                    place(frame.project(link.area))
                        .id(("pdf-link", index * 1024 + i))
                        .role(Role::Link)
                        .aria_label(label.clone())
                        .tooltip(tip(label, p))
                        .cursor_pointer()
                        .hover(|el| el.bg(rgba(0x418cff22))),
                );
            }
        } else {
            let failed = self.host.failed.iter().any(|k| {
                k.stamp == reader.source.stamp
                    && k.access == reader.source.access
                    && k.index == index
            });
            card = card
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(0x777777))
                .child(if failed {
                    format!("Page {} couldn’t be displayed", index + 1)
                } else {
                    format!("Loading page {}…", index + 1)
                });
        }
        card
    }

    fn scrollbar(&self, layout: &Layout, vertical: bool) -> Option<Stateful<Div>> {
        let Self { id, p, cx, .. } = *self;
        let (start, length, _, _) = layout.bar(vertical)?;
        Some(
            div()
                .id(if vertical {
                    "pdf-vertical"
                } else {
                    "pdf-horizontal"
                })
                .absolute()
                .rounded(px(5.))
                .cursor_default()
                .when(vertical, |bar| {
                    bar.top(px(start)).right(px(3.)).w(px(7.)).h(px(length))
                })
                .when(!vertical, |bar| {
                    bar.left(px(start)).bottom(px(3.)).h(px(7.)).w(px(length))
                })
                .bg(p.scroll_ink(false))
                .hover(move |el| el.bg(rgb(p.ring)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                        if let Some(reader) = app.pdf.readers.get_mut(&id) {
                            let (x, y) = reader.local(event.position);
                            reader.drag = Some(Drag::Bar {
                                vertical,
                                offset: if vertical { y } else { x } - start,
                            });
                        }
                        cx.stop_propagation();
                    }),
                ),
        )
    }

    fn pages(&self, layout: &Layout) -> Stateful<Div> {
        let Self { id, reader, cx, .. } = *self;
        let mut surface = div()
            .id("pdf-pages")
            .role(Role::Group)
            .aria_label("PDF pages. Command or Control and scroll to zoom.")
            .relative()
            .min_h_0()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .when(reader.info.as_ref().is_some_and(|i| i.copy), |el| {
                el.cursor_text()
            })
            .child(reader.bounds.measure())
            .on_context_menu(cx.listener(move |app, event: &MouseDownEvent, w, cx| {
                app.show_pdf_menu(id, Some(event.position), w, cx);
            }))
            .on_scroll(cx.listener(move |app, e, _, cx| app.pdf_wheel(id, e, cx)))
            .on_pinch(cx.listener(move |app, e, _, cx| app.pdf_pinch(id, e, cx)))
            .on_mouse_move(cx.listener(move |app, e: &MouseMoveEvent, w, cx| {
                if e.pressed_button.is_some() {
                    app.pdf_drag(id, e.position, false, w, cx);
                }
            }));
        for button in [MouseButton::Left, MouseButton::Middle] {
            surface = surface
                .on_mouse_down(
                    button,
                    cx.listener(move |app, e, w, cx| app.pdf_down(id, e, w, cx)),
                )
                .on_mouse_up(
                    button,
                    cx.listener(move |app, e: &MouseUpEvent, w, cx| {
                        app.pdf_drag(id, e.position, true, w, cx)
                    }),
                )
                .on_mouse_up_out(
                    button,
                    cx.listener(move |app, e: &MouseUpEvent, w, cx| {
                        app.pdf_drag(id, e.position, true, w, cx)
                    }),
                );
        }
        surface = surface
            .children(layout.visible().map(|i| self.page(layout, i)))
            .children(self.scrollbar(layout, true))
            .children(self.scrollbar(layout, false));
        self.with_picker(surface)
    }

    fn body(&self) -> Div {
        let Self {
            reader, width, p, ..
        } = *self;
        let mut body = div()
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .bg(rgb(p.reader_canvas));
        if let Some(layout) = &reader.layout {
            let sidebar = reader.outline_width(width);
            if reader.panel.open {
                body = body
                    .when(sidebar == 0., |body| body.flex_col())
                    .child(self.highlights(&reader.panel, sidebar));
            } else if reader.outline && sidebar > 0. {
                body = body.child(self.outline(sidebar));
            }
            body = body.child(self.pages(layout));
            if reader.outline && sidebar == 0. {
                body = body.child(self.outline(sidebar));
            }
            if let Some(find) = &reader.search {
                body = body.child(self.search(find));
            }
        } else if reader.comment().is_some() {
            body = body
                .child(self.with_picker(div().id("pdf-comment-recovery").relative().size_full()));
        } else if reader.error.is_none() {
            body = body
                .items_center()
                .justify_center()
                .text_color(rgb(p.muted))
                .child("Opening PDF…");
        }
        if reader.error.is_none()
            && let Some(message) = reader.capture_status().or_else(|| reader.passage.message())
        {
            let stay = if reader.capture_status().is_some() {
                "Cancel"
            } else if reader.passage.slow || reader.passage.retry.is_some() {
                "Stay on this page"
            } else {
                "Dismiss"
            };
            body = body.child(
                div()
                    .id("pdf-passage-status")
                    .role(
                        if reader.passage.retry.is_some() || reader.passage.unverified {
                            Role::Alert
                        } else {
                            Role::Status
                        },
                    )
                    .aria_label(message.to_owned())
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(16.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .max_w(px((width - 24.).max(60.)))
                            .px(px(12.))
                            .py(px(8.))
                            .text_sm()
                            .text_color(rgb(p.text))
                            .rounded(px(8.))
                            .shadow_md()
                            .border_1()
                            .border_color(rgb(p.line))
                            .bg(rgb(p.panel))
                            .occlude()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .child(div().min_w_0().child(message.to_owned()))
                            .when(reader.passage.unverified, |el| {
                                el.child(
                                    self.button(
                                        "compare-quotation",
                                        "Find in PDF",
                                        Action::Search,
                                        true,
                                    )
                                    .bg(rgb(p.line))
                                    .px(px(8.))
                                    .child("Find in PDF"),
                                )
                            })
                            .when(reader.passage.retry.is_some(), |el| {
                                el.child(
                                    self.button(
                                        "retry-passage",
                                        "Retry link",
                                        Action::RetryPassage,
                                        true,
                                    )
                                    .bg(rgb(p.line))
                                    .px(px(8.))
                                    .child("Retry link"),
                                )
                            })
                            .child(
                                self.button("stay", stay, Action::Stay, true)
                                    .px(px(8.))
                                    .child(stay),
                            ),
                    ),
            );
        }
        if let Some(challenge) = &reader.password {
            return body.child(challenge.view(self.id, reader.info.is_some(), width, p, self.cx));
        }
        if let Some(message) = &reader.error {
            let refresh = reader.info.is_some();
            let retry = if refresh { "Retry refresh" } else { "Retry" };
            let title = if refresh {
                "Showing the last readable version"
            } else {
                "Couldn’t open PDF"
            };
            body = body.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(if refresh { 8. } else { 0. }))
                    .when(!refresh && reader.comment().is_none(), |el| el.top_0())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .max_w(px((width - 28.).min(480.)))
                            .p(px(14.))
                            .rounded(px(9.))
                            .bg(rgb(p.panel))
                            .border_1()
                            .border_color(rgb(p.line))
                            .shadow_md()
                            .occlude()
                            .child(div().font_weight(FontWeight::MEDIUM).child(title))
                            .child(
                                div()
                                    .my(px(6.))
                                    .text_color(rgb(p.muted))
                                    .child(message.clone()),
                            )
                            .child(
                                self.button(
                                    "retry",
                                    retry,
                                    Action::Retry,
                                    reader.loading.is_none(),
                                )
                                .bg(rgb(p.line))
                                .px(px(12.))
                                .child(retry),
                            ),
                    ),
            );
        }
        body
    }
}

impl AppView {
    pub(in crate::standalone) fn pdf_view(
        &self,
        id: EntityId,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(reader) = self.pdf.readers.get(&id) else {
            return div().into_any_element();
        };
        let view = View {
            id,
            host: &self.pdf,
            references: self.pdf_page_link(id, 0).is_some(),
            reader,
            width,
            p,
            cx,
        };
        div()
            .id(("pdf-reader", id.as_u64()))
            .role(Role::Group)
            .aria_label(format!("PDF viewer for {}", self.tab_file(id).name()))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .font_family(metrics::FONT)
            .text_size(px(metrics::BODY))
            .text_color(rgb(p.text))
            .track_focus(&self.tab_editor(id).focus_handle(cx))
            .key_context("PdfReader")
            .on_action(
                cx.listener(move |app, _: &super::super::ActualSize, w, cx| {
                    app.pdf_action(
                        id,
                        Action::Fit(super::super::layout::Zoom::Scale(1.)),
                        w,
                        cx,
                    );
                }),
            )
            .capture_key_down(cx.listener(Self::pdf_key))
            .child(view.toolbar())
            .child(view.body())
            .into_any_element()
    }
}
