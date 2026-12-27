use super::*;
use accesskit::{Role, Toggled};
use obim_native_editor::ui::context_menu::ContextMenuExt;
use ui::*;

fn button(
    name: &'static str,
    text: &'static str,
    active: Option<bool>,
    p: Palette,
) -> Stateful<Div> {
    Button::Ghost
        .control(name, name, p)
        .tooltip(tip(name, p))
        .px(px(7.))
        .h(px(26.))
        .text_color(rgb(p.text))
        .when_some(active, |el, active| {
            el.aria_toggled(Toggled::from(active))
                .when(active, |el| el.bg(rgb(p.line)))
        })
        .child(text)
}

impl AppView {
    pub(in crate::standalone) fn preview_menu_key(
        &mut self,
        key: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = &self.file.preview else {
            return;
        };
        if key == "shift-f10" {
            let id = self.editor.entity_id();
            if let Some(pane) = self.media.images.get(&id) {
                self.show_image_menu(id, pane.bounds.get().center(), w, cx);
            } else {
                self.show_note_menu(id, None, w, cx);
            }
            return;
        }
        match preview.kind {
            Preview::Image if key == "cmd-c" => self.copy_preview(self.editor.entity_id(), cx),
            Preview::LargeText
                if matches!(key, "cmd-c" | "cmd-a" | "cmd-f" | "cmd-g" | "cmd-shift-g") =>
            {
                self.editor
                    .update(cx, |editor, cx| editor.menu_key(key, w, cx));
            }
            _ => {}
        }
    }

    pub(in crate::standalone) fn image_zoom(
        &mut self,
        change: ZoomChange,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .media
            .images
            .get(&self.editor.entity_id())
            .is_some_and(|pane| pane.expanded)
        {
            return false;
        }
        self.image_key(
            match change {
                ZoomChange::In => "+",
                ZoomChange::Out => "-",
                ZoomChange::Reset => "0",
            },
            cx,
        )
    }

    fn image_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let id = self.editor.entity_id();
        let Some(pane) = self.media.images.get_mut(&id) else {
            return false;
        };
        if pane.picture.is_none() {
            return false;
        }
        let area = pane.bounds.get();
        let size = pane.dimensions();
        let scale = pane.view.scale(size, area);
        if matches!(key, "1" | "+" | "=" | "-" | "0" | "f") {
            pane.expanded = true;
        }
        match key {
            "enter" | "space" | " " => pane.expanded = !pane.expanded,
            "escape" if pane.expanded => pane.expanded = false,
            "0" | "f" => pane.view = ImageViewport::default(),
            "1" => pane.view = ImageViewport::actual(),
            "+" | "=" | "-" => {
                let step = if key == "-" { -0.1 } else { 0.1 };
                pane.view
                    .zoom(size, area, area.center(), (scale + step).max(0.001) / scale);
            }
            "left" => pane.view.pan(size, area, point(px(40.), px(0.))),
            "right" => pane.view.pan(size, area, point(px(-40.), px(0.))),
            "up" => pane.view.pan(size, area, point(px(0.), px(40.))),
            "down" => pane.view.pan(size, area, point(px(0.), px(-40.))),
            _ => return false,
        }
        cx.notify();
        true
    }

    fn source_actions(&self, source: &Source, p: Palette, cx: &Context<Self>) -> Div {
        let reveal = source.clone();
        let open = source.clone();
        let action = |id, name, icon| {
            if source.kind == Preview::Other {
                button(name, name, None, p)
                    .border_1()
                    .border_color(rgb(p.line))
            } else {
                icon_button(id, name, icon, p)
            }
        };
        div()
            .flex()
            .flex_wrap()
            .justify_center()
            .items_center()
            .gap(px(5.))
            .child(
                action("preview-reveal", "Show in Finder", icons::FOLDER_OPEN).on_click(
                    cx.listener(move |_, _, w, cx| match reveal.validate() {
                        Ok(()) => cx.reveal_path(&reveal.path),
                        Err(error) => Self::error("Couldn’t show file", &error.to_string(), w, cx),
                    }),
                ),
            )
            .child(
                action("preview-open", "Open in default app", icons::ARROW_UP_RIGHT).on_click(
                    cx.listener(move |_, _, w, cx| match open.validate() {
                        Ok(()) => cx.open_with_system(&open.path),
                        Err(error) => Self::error("Couldn’t open file", &error.to_string(), w, cx),
                    }),
                ),
            )
    }

    pub(in crate::standalone) fn file_preview(
        &self,
        id: EntityId,
        source: &Source,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let editor = self.tab_editor(id);
        let mut page = div()
            .id(("file-preview", id.as_u64()))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(p.panel))
            .text_color(rgb(p.text))
            .font_family(metrics::FONT)
            .text_size(px(metrics::BODY));
        if source.kind == Preview::LargeText {
            let info = format!(
                "Showing the first 2 MiB of {:.1} MiB, Read-only",
                source.bytes as f64 / (1024. * 1024.)
            );
            return page
                .child(
                    div()
                        .flex()
                        .items_center()
                        .px(px(12.))
                        .py(px(8.))
                        .bg(rgb(p.outside))
                        .border_b_1()
                        .border_color(rgb(p.line))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Large-file preview"),
                                )
                                .child(
                                    div()
                                        .text_size(px(metrics::DETAIL))
                                        .text_color(rgb(p.muted))
                                        .child(info),
                                ),
                        )
                        .child(self.source_actions(source, p, cx)),
                )
                .child(div().min_h_0().flex_1().w_full().child(editor.clone()))
                .into_any_element();
        }
        page = page
            .track_focus(&editor.focus_handle(cx))
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, _, cx| {
                let m = e.keystroke.modifiers;
                if !m.platform && !m.control && !m.alt && app.image_key(&e.keystroke.key, cx) {
                    cx.stop_propagation();
                }
            }));
        let label = self.tab_file(id).name();
        if source.kind == Preview::Other {
            return page
                .items_center()
                .justify_center()
                .p(px(20.))
                .gap(px(8.))
                .role(Role::Group)
                .aria_label(format!("Preview unavailable for {label}"))
                .child(mask(source.icon(), p.muted).size(px(28.)))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Preview unavailable"),
                )
                .child(
                    div()
                        .text_color(rgb(p.muted))
                        .truncate()
                        .max_w_full()
                        .child(label),
                )
                .child(self.source_actions(source, p, cx))
                .into_any_element();
        }
        let Some(pane) = self.media.images.get(&id) else {
            return page.into_any_element();
        };
        let expanded = pane.expanded && self.editor.entity_id() == id;
        let copy = source.clone();
        let meta = pane.message.map(str::to_string).unwrap_or_else(|| {
            pane.picture.as_ref().map_or_else(
                || "Image".into(),
                |image| {
                    let size = image.image.size(0);
                    format!("{} × {}", size.width.0, size.height.0)
                },
            )
        });
        let mut toolbar = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .py(px(5.))
            .border_b_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.outside))
            .flex_shrink_0()
            .when(width >= 330., |bar| bar.child(mask(source.icon(), p.muted)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .flex_1()
                    .text_size(px(metrics::DETAIL))
                    .text_color(rgb(p.muted))
                    .child(meta),
            )
            .child(
                button(
                    "Save a copy",
                    if width > 310. { "Save a copy" } else { "Save" },
                    None,
                    p,
                )
                .on_click(
                    cx.listener(move |app, _, w, cx| app.save_image_copy(copy.clone(), w, cx)),
                ),
            )
            .child(self.source_actions(source, p, cx));
        if pane.picture.is_some() {
            toolbar = toolbar.child(
                icon_button("copy-preview", "Copy image", icons::COPY, p)
                    .on_click(cx.listener(move |app, _, _, cx| app.copy_preview(id, cx))),
            );
        }
        page = page.child(toolbar);
        if pane.picture.is_some() && !expanded {
            return page
                .child(self.image_canvas(id, pane, false, p, cx))
                .into_any_element();
        }
        let mut message = div()
            .id("image-load-status")
            .flex()
            .flex_1()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .text_color(rgb(p.muted))
            .p(px(15.))
            .text_center();
        if let Some(error) = &pane.error {
            message = message
                .role(Role::Alert)
                .child(
                    div()
                        .text_color(rgb(p.text))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Image could not be loaded"),
                )
                .child(error.clone())
                .child(button("Retry", "Retry", None, p).on_click(cx.listener(
                    move |app, _, _, cx| {
                        if let Some(pane) = app.media.images.get_mut(&id) {
                            pane.error = None;
                        }
                        cx.notify();
                    },
                )));
        } else if !expanded {
            message = message.role(Role::Status).child("Loading image…");
        }
        page.child(message).into_any_element()
    }

    pub(in crate::standalone) fn expanded_image(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let id = self.editor.entity_id();
        let pane = self.media.images.get(&id)?;
        if self.tasks.shown || !pane.expanded || pane.picture.is_none() {
            return None;
        }
        let width = zoom::base(w.viewport_size().width);
        let source = self.file.preview.as_deref()?;
        let copy = source.clone();
        let key = |name, text, key: &'static str, active| {
            button(name, text, active, p).on_click(cx.listener(move |app, _, _, cx| {
                app.image_key(key, cx);
            }))
        };
        let scale = pane.view.scale(pane.dimensions(), pane.bounds.get());
        let bar = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .flex_wrap()
            .px(px(8.))
            .py(px(5.))
            .border_b_1()
            .border_color(rgb(p.line))
            .when(width > 590., |bar| {
                bar.child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(pane.message.map_or_else(|| self.file.name(), str::to_owned)),
                )
            })
            .child(key("Fit image", "Fit", "0", Some(pane.view.is_fit())))
            .child(key(
                "Actual size",
                if width > 430. { "Actual size" } else { "1:1" },
                "1",
                Some(pane.view.is_actual()),
            ))
            .child(key("Zoom out", "−", "-", None))
            .child(
                div()
                    .w(px(46.))
                    .text_center()
                    .child(format!("{:.0}%", scale * 100.)),
            )
            .child(key("Zoom in", "+", "=", None))
            .child(
                icon_button("viewer-copy", "Copy image", icons::COPY, p)
                    .on_click(cx.listener(move |app, _, _, cx| app.copy_preview(id, cx))),
            )
            .when(width >= 560., |bar| {
                bar.child(self.source_actions(source, p, cx)).child(
                    button("Save a copy", "Save a copy", None, p).on_click(cx.listener(
                        move |app, _, w, cx| {
                            app.image_action(id, copy.clone(), ImageAction::Save, w, cx);
                        },
                    )),
                )
            })
            .when(width < 560., |bar| {
                bar.child(
                    icon_button("viewer-actions", "Image actions", icons::CHEVRON, p).on_click(
                        cx.listener(move |app, e: &ClickEvent, w, cx| {
                            app.show_image_menu(id, e.position(), w, cx);
                        }),
                    ),
                )
            })
            .child(key("Close image viewer", "Close", "escape", None));
        Some(
            backdrop()
                .bg(rgba(metrics::PREVIEW_SCRIM))
                .p(px(if width > 500. { 25. } else { 5. }))
                .child(
                    dialog("full-image", format!("Preview {}", self.file.name()), p)
                        .size_full()
                        .rounded(px(12.))
                        .text_size(px(metrics::BODY))
                        .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                            if !app.tabs.menu_open() {
                                app.image_key("escape", cx);
                            }
                        }))
                        .child(bar)
                        .child(self.image_canvas(id, pane, true, p, cx)),
                ),
        )
    }

    fn image_canvas(
        &self,
        id: EntityId,
        pane: &Pane,
        expanded: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let picture = pane.picture.as_ref().unwrap().clone();
        let dimensions = pane.dimensions();
        let view = if expanded {
            pane.view
        } else {
            ImageViewport::default()
        };
        let bounds = pane.bounds.clone();
        let host = cx.weak_entity();
        let canvas = canvas(
            |_, _, _| (),
            move |area, _, w, cx| {
                let previous = bounds.replace(area);
                if previous.size != area.size && expanded {
                    w.on_next_frame(move |_, cx| {
                        let _ = host.update(cx, |_, cx| cx.notify());
                    });
                }
                let frame = view.layout(dimensions, area);
                w.with_content_mask(Some(ContentMask { bounds: area }), |w| {
                    let index = picture.frame(w, cx.reduce_motion());
                    let _ = w.paint_image(frame, frame, px(1.).into(), picture.image, index, false);
                });
            },
        )
        .size_full();
        let surface = div()
            .id(("preview-canvas", id.as_u64()))
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(12.))
            .overflow_hidden()
            .child(canvas)
            .on_context_menu(cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                app.show_image_menu(id, e.position, w, cx);
            }));
        if !expanded {
            return surface
                .role(Role::Button)
                .aria_label(format!(
                    "Open full image viewer for {}",
                    self.tab_file(id).name()
                ))
                .tooltip(tip("Open full image viewer", p))
                .cursor_pointer()
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.editor.entity_id() == id {
                        app.return_to_editor(w, cx);
                        app.image_key("enter", cx);
                    }
                }));
        }
        surface
            .role(Role::Image)
            .aria_label(self.tab_file(id).name())
            .aria_description(
                "Use arrow keys to pan and plus or minus to zoom. Shift-F10 opens image actions.",
            )
            .cursor(CursorStyle::OpenHand)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                    if let Some(pane) = app.media.images.get_mut(&id) {
                        if e.click_count >= 2 {
                            pane.view = if pane.view.is_fit() {
                                ImageViewport::actual()
                            } else {
                                ImageViewport::default()
                            };
                        } else {
                            pane.drag = Some(e.position);
                        }
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |app, e: &MouseMoveEvent, _, cx| {
                if let Some(pane) = app.media.images.get_mut(&id) {
                    if e.pressed_button == Some(MouseButton::Left) {
                        if let Some(last) = pane.drag.replace(e.position) {
                            pane.view
                                .pan(dimensions, pane.bounds.get(), e.position - last);
                            cx.notify();
                        }
                    } else {
                        pane.drag = None;
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |app, _, _, _| {
                    if let Some(pane) = app.media.images.get_mut(&id) {
                        pane.drag = None;
                    }
                }),
            )
            .on_scroll(cx.listener(move |app, e: &ScrollEvent, _, cx| {
                let Some(pane) = app.media.images.get_mut(&id) else {
                    return;
                };
                let delta = e.delta.pixel_delta(px(16.));
                if e.modifiers.platform || e.modifiers.control {
                    let step = (f32::from(delta.y) / 40.).clamp(-1., 1.);
                    pane.view.zoom(
                        dimensions,
                        pane.bounds.get(),
                        e.position,
                        1.1_f32.powf(step),
                    );
                } else {
                    pane.view.pan(dimensions, pane.bounds.get(), delta);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(move |app, e: &PinchEvent, _, cx| {
                if let Some(pane) = app.media.images.get_mut(&id) {
                    pane.view
                        .zoom(dimensions, pane.bounds.get(), e.position, 1. + e.delta);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
    }
}
