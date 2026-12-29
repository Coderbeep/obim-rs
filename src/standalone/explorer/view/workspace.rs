//! Compose the workspace in paint order. Switching sidebar sides reverses
//! the outer rows only. Editor columns and their tab strips keep their order.
use super::*;
use obim_native_editor::surface::PlainTextEditor;

impl AppView {
    pub(in crate::standalone) fn workspace(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::resolve(self.dark, w.appearance());
        let layout = self.panes(w);
        self.prepare_pdf_parents(w, cx);
        let grid = self.tabs.grid(
            layout.content,
            self.tasks.board_visible() || self.chrome.single(),
            self.explorer.pane_drop.filter(|_| cx.has_active_drag()),
        );
        let columns = &grid.widths;
        self.prepare_previews(columns.len(), w, cx);
        self.prepare_canvases(columns.len(), w, cx);
        if self.pdf.in_use()
            || (0..columns.len()).any(|i| self.tab_file(self.pane_content(i)).pdf.is_some())
        {
            let widths: Vec<f32> = columns
                .iter()
                .map(|&width| f32::from(zoom::px(width)))
                .collect();
            self.prepare_pdfs(&widths, w, cx);
        }
        let body = menus::handlers(
            div()
                .relative()
                .flex()
                .flex_col()
                .size_full()
                .overflow_hidden(),
            cx,
        )
        .child(self.workspace_row(layout, &grid, p, w, cx));
        let body = self.workspace_edges(body, layout, p, w, cx);
        self.workspace_overlays(body, p, w, cx)
    }

    fn workspace_row(
        &self,
        layout: Panes,
        grid: &tabs::PaneGrid,
        p: Palette,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = &self.explorer;
        let mut body = div()
            .relative()
            .flex()
            .when(panel.right, |row| row.flex_row_reverse())
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .when(!self.chrome.focused(), |row| {
                row.child(self.rail(panel.visible(w), p, cx))
            });
        if layout.files > 0. {
            body = body.child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .h_full()
                    .w(px(layout.files))
                    .child(self.panel(p, w, cx))
                    .child(
                        self.keyboard_target(
                            KeyTarget::Files,
                            div()
                                .id("explorer-divider")
                                .role(Role::Splitter)
                                .aria_orientation(accesskit::Orientation::Vertical)
                                .aria_label("Resize Files")
                                .aria_value(format!("{:.0} pixels", layout.files))
                                .tooltip(tip(
                                    "Drag to resize. Double-click to reset. Press F8 for keyboard controls.",
                                    p,
                                ))
                                .absolute()
                                .top_0()
                                .when(panel.right, |d| d.left_0())
                                .when(!panel.right, |d| d.right_0())
                                .w(px(FRAME))
                                .h_full()
                                .cursor(CursorStyle::ResizeLeftRight)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|app, event: &MouseDownEvent, _, cx| {
                                        if event.click_count == 2 {
                                            app.explorer.width = 300.;
                                            app.explorer.remember_layout();
                                        } else {
                                            app.explorer.resize_origin = Some(app.explorer.width);
                                        }
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                ),
                            p,
                            cx,
                        ),
                    ),
            );
        }
        body = body
            .bg(rgb(p.outside))
            .when(layout.files_gap > 0., |row| {
                row.child(div().flex_shrink_0().w(px(layout.files_gap)))
            })
            .child(self.workspace_page(layout, grid, p, w, cx))
            .when(layout.inspector_gap > 0., |row| {
                row.child(div().flex_shrink_0().w(px(layout.inspector_gap)))
            });
        if !self.chrome.focused() && layout.inspector > 0. {
            // The dock is a sibling of the entire workspace, including the tab
            // strip. A floating inspector leaves its toolbar toggle reachable.
            let offset = if layout.overlay {
                FRAME + tabs::HEIGHT
            } else {
                0.
            };
            let available = zoom::base(w.viewport_size().height)
                - crate::standalone::chrome::STATUS_HEIGHT
                - offset;
            body = body.child(
                self.inspector_view(layout.inspector, available, layout.overlay, p, w, cx)
                    .when(layout.overlay, |panel| {
                        panel.top(px(offset)).h(px(available.max(0.)))
                    }),
            );
        }
        if let Some(target) = panel.pane_drop
            && !self.tasks.shown
            && cx.has_active_drag()
            && let Some(marker) = self.tabs.file_drop_marker(target, p)
        {
            body = body.child(marker);
        }
        if layout.compact && panel.visible(w) {
            body = body.child(
                div()
                    .absolute()
                    .inset_0()
                    .when(panel.right, |el| el.right(px(RAIL)))
                    .when(!panel.right, |el| el.left(px(RAIL)))
                    .occlude()
                    .child(self.panel(p, w, cx)),
            );
        }
        body
    }

    fn workspace_page(
        &self,
        layout: Panes,
        grid: &tabs::PaneGrid,
        p: Palette,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let columns = &grid.widths;
        let mut headers = div()
            .flex()
            .flex_shrink_0()
            .w_full()
            .h(px(tabs::HEIGHT))
            .pl(px(grid.leading))
            .bg(rgb(p.outside));
        let mut content = div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            // The split preview reserves space outside the editor papers.
            // Paint through the gap beneath its translucent marker.
            .bg(rgb(p.outside))
            // The new outer gutter isn't inside any editor's hitbox.
            .on_drop(cx.listener(|app, drag: &drag::FilesDrag, w, cx| {
                app.pane_file_drop(drag, w, cx);
            }))
            .child(self.tabs.pane_area.measure())
            .when(grid.leading > 0., |row| {
                row.child(div().flex_shrink_0().w(px(grid.leading)))
            });
        let mut dividers = Vec::new();
        let mut edge = grid.leading;
        for (i, &width) in columns.iter().enumerate() {
            let id = self.pane_content(i);
            if i > 0 {
                let gap = grid.gap(i);
                headers = headers.child(div().flex_shrink_0().w(px(gap)).h_full().bg(rgb(p.line)));
                content = content.child(div().flex_shrink_0().w(px(gap)));
                dividers.push(self.pane_divider(i - 1, edge + gap / 2., p, cx).on_drop(
                    cx.listener(move |app, drag: &drag::FilesDrag, w, cx| {
                        app.pane_file_drop(drag, w, cx);
                    }),
                ));
                edge += gap;
            }
            edge += width;
            headers = headers.child(
                self.workspace_toolbar(i, width, p, cx)
                    .drag_over::<drag::FilesDrag>(move |bar, drag, _, _| {
                        if drag.single_resource() {
                            bar.bg(rgb(p.hover)).border_color(rgb(p.ring))
                        } else {
                            bar
                        }
                    })
                    .on_drop(cx.listener(move |app, drag: &drag::FilesDrag, w, cx| {
                        app.toolbar_drop(id, drag, w, cx)
                    })),
            );
            if self.tasks.board_visible() {
                content = content.child(self.task_board(layout.content, p, w, cx));
            } else {
                content = content.child(self.editor_column(id, i, width, p, w, cx));
            }
        }
        let page = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .when(!self.chrome.single(), |page| page.child(headers))
            .child(content.children(dividers))
            .when(!self.chrome.focused(), |page| {
                page.child(workspace_frame(p))
            });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .when(!self.chrome.focused(), |outer| {
                outer.pt(px(FRAME)).pb(px(bottom_inset(false)))
            })
            .child(page)
    }

    fn editor_column(
        &self,
        id: EntityId,
        i: usize,
        width: f32,
        p: Palette,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(("editor-file-drop", id.as_u64()))
            .relative()
            .flex_shrink_0()
            .w(px(width))
            .h_full()
            .overflow_hidden()
            .capture_any_mouse_down(cx.listener(move |app, _, w, cx| {
                if !app.activate_column(id, w, cx) {
                    cx.stop_propagation()
                }
            }))
            .on_drag_move(
                cx.listener(move |app, event: &DragMoveEvent<drag::FilesDrag>, w, cx| {
                    app.preview_editor_drop(id, event, w, cx)
                }),
            )
            .on_drop(cx.listener(move |app, drag: &drag::FilesDrag, w, cx| {
                app.editor_drop(id, drag, w, cx)
            }))
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::title_key))
            .child(self.tabs.panes[i].bounds.measure())
            .when(!self.chrome.focused(), |pane| {
                pane.child(self.note_header(id, i, width, p, cx))
            })
            .when(self.chrome.single(), |pane| {
                pane.items_center()
                    .bg(rgb(PlainTextEditor::markdown_paper(p.dark())))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.tabs.panes[i].body.measure())
                    // Keep the focused page centered at its reading width.
                    .when(
                        self.chrome.single()
                            && self.tab_file(id).is_text()
                            && !self.tab_file(id).is_canvas(),
                        |col| col.max_w(px(696.)),
                    )
                    .child(if let Some(board) = self.canvas_view(id) {
                        board
                    } else if self.tab_file(id).pdf.is_some() {
                        self.pdf_view(id, f32::from(zoom::px(width)), p, cx)
                    } else if let Some(source) = &self.tab_file(id).preview {
                        self.file_preview(id, source, width, p, cx)
                    } else {
                        self.workspace_item(id, width, p, w, cx)
                    })
                    .children(self.selection_marker(id, p, cx))
                    .children(self.selection_preview(id, p, w, cx))
                    .capture_key_down(cx.listener(Self::preview_key)),
            )
    }

    fn workspace_edges(
        &self,
        mut body: Div,
        layout: Panes,
        p: Palette,
        w: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let panel = &self.explorer;
        body = self.focus_events(body, cx);
        if self.chrome.focused() {
            body = match self.chrome.edge() {
                Some(Edge::Files) => body.child(
                    div()
                        .absolute()
                        .when(panel.right, |el| el.right_0().flex_row_reverse())
                        .when(!panel.right, |el| el.left_0())
                        .top_0()
                        .h_full()
                        .w(px(self.focus_files_width(w)))
                        .flex()
                        .bg(rgb(p.outside))
                        .occlude()
                        .shadow_md()
                        .child(self.rail(true, p, cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .child(self.panel(p, w, cx)),
                        ),
                ),
                Some(Edge::Inspector) if layout.inspector > 0. => body.child(self.inspector_view(
                    layout.inspector,
                    zoom::base(w.viewport_size().height),
                    true,
                    p,
                    w,
                    cx,
                )),
                Some(Edge::Bottom) => body.child(
                    self.status_bar(p, w, cx)
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .border_t_1()
                        .border_color(rgb(p.line))
                        .occlude(),
                ),
                _ => body,
            };
        } else {
            body = body.child(self.status_bar(p, w, cx));
        }
        body
    }

    fn workspace_overlays(
        &self,
        mut body: Div,
        p: Palette,
        w: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let panel = &self.explorer;
        body = body.children(self.shortcut_card(p, w, cx));
        body = body.children(self.day_notice(p, w, cx));
        body = body.children(self.task_window(p, w, cx));
        body = body.children(self.expanded_image(p, w, cx));
        body = self.task_overlays(body, p, w, cx);
        if let Some(menu) = &panel.menu {
            body = body.child(menu.render_with_palette(p, &panel.focus, w, cx));
        }
        if let Some(picker) = &panel.picker {
            body = body.child(self.picker_view(picker, p, w, cx));
        }
        if let Some(message) = panel
            .mutating
            .or_else(|| panel.switching.as_ref().map(|_| "Switching workspace…"))
        {
            body = body.child(
                backdrop()
                    .bg(transparent_black())
                    .when_some(panel.switching.as_ref(), |el, focus| el.track_focus(focus))
                    .justify_center()
                    .items_end()
                    .pb(px(24.))
                    .child(
                        notice("workspace-operation", message, p)
                            .relative()
                            .rounded(px(9.))
                            .px(px(14.))
                            .py(px(8.))
                            .child(message),
                    ),
            );
        }
        body = self.tab_overlays(body, p, w, cx);
        if self.inspector.arranging() {
            body = body.child(self.widget_drag_layer(p, w, cx));
        }
        if self.inspector.resizing() {
            body = body.child(self.inspector_drag(cx));
        }
        if panel.section_drag.is_some() {
            body = body.child(self.resizing_sections(cx));
        }
        if panel.resize_origin.is_some() {
            body = body.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, w, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            let max = app.panes(w).files_max;
                            app.explorer.width = (app.distance_to_files_edge(event.position.x, w)
                                - RAIL
                                + FRAME / 2.)
                                .clamp(MIN_WIDTH, max);
                        } else {
                            app.explorer.resize_origin = None;
                            app.explorer.remember_layout();
                        }
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|app, event: &MouseUpEvent, w, cx| {
                            if let Some(width) = app.explorer.resize_origin.take()
                                && app.distance_to_files_edge(event.position.x, w)
                                    < RAIL + MIN_WIDTH - FRAME
                            {
                                app.explorer.width = width;
                                app.explorer.shown = false;
                                app.return_to_editor(w, cx);
                            }
                            app.explorer.remember_layout();
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|app, _, _, cx| {
                            app.explorer.resize_origin = None;
                            app.explorer.remember_layout();
                            cx.notify();
                        }),
                    ),
            );
        }
        let body = self.command_layer(body, p, w, cx);
        let body = self.calendar_layer(body, p, w, cx);
        self.review_layer(body, p, w, cx)
    }
}

/// GPUI clips children to rectangles, including the canvases used for text
/// and PDF pages. Cover just the four outside corners in one final paint pass.
/// The shared outline doesn't create a hitbox or cover internal split edges.
fn workspace_frame(p: Palette) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let r = px(18.)
                .min(bounds.size.width / 2.)
                .min(bounds.size.height / 2.);
            if r <= px(0.) {
                return;
            }
            for (x, sx) in [(bounds.left(), 1.), (bounds.right(), -1.)] {
                for (y, sy) in [(bounds.top(), 1.), (bounds.bottom(), -1.)] {
                    let at = |dx: f32, dy: f32| point(x + r * (dx * sx), y + r * (dy * sy));
                    let mut mask = PathBuilder::fill();
                    mask.move_to(at(0., 0.));
                    mask.line_to(at(1., 0.));
                    // Cubic approximation of a quarter circle.
                    mask.cubic_bezier_to(at(0., 1.), at(0.447715, 0.), at(0., 0.447715));
                    mask.close();
                    if let Ok(path) = mask.build() {
                        w.paint_path(path, rgb(p.outside));
                    }
                }
            }
            w.paint_quad(
                outline(bounds, rgb(p.line), BorderStyle::Solid)
                    .corner_radii(r)
                    .border_widths(px(1.)),
            );
        },
    )
    .absolute()
    .inset_0()
}
