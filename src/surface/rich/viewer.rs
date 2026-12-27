//! Image preview stays in the editor window. Fit uses the canvas bounds,
//! independently of any width modifier on the inline Markdown image.
use super::*;
use objects::Picture;
use std::cell::Cell;

use ui::ImageViewport as View;

pub(super) struct Viewer {
    pub id: usize,
    picture: Picture,
    filename: String,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    view: View,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
    status: Option<&'static str>,
    _load: Option<Task<()>>,
}

impl Viewer {
    fn size(&self) -> Size<Pixels> {
        let natural = self.picture.image.size(0);
        size(px(natural.width.0 as f32), px(natural.height.0 as f32))
    }
    fn adjust(&mut self, factor: f32, at: Option<Point<Pixels>>) {
        let b = self.bounds.get();
        self.view
            .zoom(self.size(), b, at.unwrap_or_else(|| b.center()), factor);
    }
    fn pan(&mut self, delta: Point<Pixels>) {
        let b = self.bounds.get();
        self.view.pan(self.size(), b, delta);
    }
}

/// Decode from an already admitted descriptor, sharing the bounded inline
/// image pipeline and its offline SVG policy with standalone file previews.
pub fn read_preview_image(file: std::fs::File, svg: bool) -> std::io::Result<Picture> {
    let data = images::read_handle(file)?;
    let pixels = loader::decode_pixels(&data, svg).ok_or_else(|| {
        std::io::Error::other("Unsupported or damaged image. Images are limited to 16 megapixels.")
    })?;
    Ok(Picture::source(pixels, &data))
}

/// Static thumbnails use the same decoder as file previews. The longest
/// edge is capped at 1024 pixels and the board keeps only the first frame.
pub fn read_thumbnail(file: std::fs::File, svg: bool) -> std::io::Result<Picture> {
    let data = images::read_handle(file)?;
    let pixels = loader::decode_pixels(&data, svg)
        .ok_or_else(|| std::io::Error::other("Unsupported or damaged image."))?;
    let pixels = if pixels.width() > 1024 || pixels.height() > 1024 {
        pixels.thumbnail(1024, 1024)
    } else {
        pixels
    };
    Ok(Picture::full_size(pixels))
}

pub fn clipboard_image(image: &RenderImage) -> Option<gpui::Image> {
    use ::image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    let size = image.size(0);
    let mut rgba = image.as_bytes(0)?.to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let mut data = Vec::new();
    PngEncoder::new(&mut data)
        .write_image(
            &rgba,
            size.width.0 as u32,
            size.height.0 as u32,
            ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(gpui::Image::from_bytes(gpui::ImageFormat::Png, data))
}

impl PlainTextEditor {
    pub(super) fn view_image(&mut self, doc: &Markdown, id: usize, cx: &mut Context<Self>) {
        let state = self.markdown.as_mut().unwrap();
        let image = state.cache.borrow_mut().assets.resolve(doc, id);
        let Ok(path) = loader::image_path(doc, id, &state.cache.borrow().assets.directory) else {
            self.select_source(doc.spans[id].range.clone(), cx);
            return;
        };
        let Some(picture) = image else {
            if state
                .cache
                .borrow_mut()
                .assets
                .load_image(path, true, &cx.weak_entity(), cx)
            {
                state.interaction.pending_viewer = Some((doc.revision, id));
            } else {
                self.select_source(doc.spans[id].range.clone(), cx);
            }
            return;
        };
        let mut viewer = Viewer {
            id,
            picture,
            filename: path.rsplit('/').next().unwrap_or(&path).into(),
            bounds: Rc::default(),
            view: View::default(),
            drag: None,
            status: None,
            _load: None,
        };
        if let Some(digest) = viewer.picture.original {
            let cache = state.cache.borrow();
            let base = cache.assets.base.clone();
            let scope = cache.assets.directory.scope.clone();
            let staged = cache.assets.staged.share(&path);
            viewer.status = Some("Loading original…");
            let task = cx.background_executor().spawn(async move {
                loader::read_picture(
                    base.as_deref(),
                    scope.as_ref(),
                    staged.as_deref(),
                    &path,
                    Some(digest),
                )
            });
            viewer._load = Some(cx.spawn(async move |entity, cx| {
                let result = task.await;
                let _ = entity.update(cx, |editor, cx| {
                    let Some(state) = editor.markdown.as_mut() else {
                        return;
                    };
                    let Some(viewer) = &mut state.interaction.viewer else {
                        return;
                    };
                    if viewer.id != id || viewer.picture.original != Some(digest) {
                        return;
                    }
                    match result {
                        Ok(full) => {
                            state
                                .cache
                                .borrow_mut()
                                .assets
                                .viewer_image(Some(full.image.clone()));
                            viewer.picture = full;
                            viewer.status = None;
                            viewer.view = View::default();
                        }
                        Err(message) => viewer.status = Some(message),
                    }
                    cx.notify();
                });
            }));
        }
        state.interaction.viewer = Some(viewer);
        cx.notify();
    }

    pub(super) fn copy_image(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(state) = self.markdown.as_mut() else {
            return;
        };
        let Some(doc) = state
            .doc
            .as_ref()
            .filter(|d| d.matches(&self.input.session.snapshot()))
        else {
            return;
        };
        let Ok(path) = loader::image_path(doc, id, &state.cache.borrow().assets.directory) else {
            return;
        };
        let mut cache = state.cache.borrow_mut();
        let Some(picture) = state
            .interaction
            .viewer
            .as_ref()
            .filter(|v| v.id == id)
            .map(|v| v.picture.clone())
            .or_else(|| cache.assets.resolve(doc, id))
        else {
            return;
        };
        let staged = cache.assets.staged.share(&path);
        let base = cache.assets.base.clone();
        let scope = cache.assets.directory.scope.clone();
        let revision = doc.revision;
        if let Some(v) = &mut state.interaction.viewer {
            v.status = Some("Copying…");
        }
        let task = cx.background_executor().spawn(async move {
            let full = if picture.original.is_some() {
                loader::read_picture(
                    base.as_deref(),
                    scope.as_ref(),
                    staged.as_deref(),
                    &path,
                    picture.original,
                )?
            } else {
                picture
            };
            clipboard_image(&full.image).ok_or("Couldn’t copy image")
        });
        // A later click, copy, edit or blur drops this task. Never copy a
        // new version of an image that replaced the one in the menu.
        state.interaction.copy_image = Some(cx.spawn(async move |entity, cx| {
            let result = task.await;
            let _ = entity.update(cx, |editor, cx| {
                let Some(state) = &mut editor.markdown else {
                    return;
                };
                if editor.input.session.snapshot().revision != revision {
                    return;
                }
                let status = match result {
                    Ok(image) => {
                        state.copied_line = None;
                        cx.write_to_clipboard(ClipboardItem::new_image(&image));
                        "Image copied"
                    }
                    Err(message) => message,
                };
                if let Some(v) = &mut state.interaction.viewer {
                    v.status = Some(status);
                } else if status != "Image copied" {
                    editor.error = status.into();
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn viewer_mut(&mut self) -> Option<&mut Viewer> {
        self.markdown.as_mut()?.interaction.viewer.as_mut()
    }

    pub(super) fn viewer_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(viewer) = self.viewer_mut() else {
            return false;
        };
        let id = viewer.id;
        match key.key.as_str() {
            "escape" | "space" | " " => self.dismiss(cx),
            "c" if key.modifiers.platform => self.copy_image(id, cx),
            "0" | "f" => viewer.view = View::default(),
            "1" => viewer.view = View::actual(),
            "=" | "+" => viewer.adjust(1.25, None),
            "-" => viewer.adjust(0.8, None),
            _ if key.modifiers.platform => {
                self.dismiss(cx);
                return false;
            }
            "enter" | "e" => self.edit_viewer_source(cx),
            "left" => viewer.pan(point(px(36.), px(0.))),
            "right" => viewer.pan(point(px(-36.), px(0.))),
            "up" => viewer.pan(point(px(0.), px(36.))),
            "down" => viewer.pan(point(px(0.), px(-36.))),
            _ => {}
        }
        cx.notify();
        true
    }
}

impl Viewer {
    pub(super) fn element(
        &self,
        pane: Size<Pixels>,
        colors: Palette,
        cx: &Context<PlainTextEditor>,
    ) -> AnyElement {
        use crate::ui::icons::{self, mask};
        let view = self.view;
        let bounds = self.bounds.clone();
        let picture = self.picture.clone();
        let dimensions = self.size();
        // Measure the actual viewport before painting the toolbar. Even on
        // the first frame Fit can show the same ratio as the image.
        let image = canvas(
            move |area, _, _| bounds.set(area),
            move |area, _, w, cx| {
                let b = view.layout(dimensions, area);
                w.with_content_mask(Some(ContentMask { bounds: area }), |w| {
                    let index = picture.frame(w, cx.reduce_motion());
                    let _ = w.paint_image(b, b, px(0.).into(), picture.image, index, false);
                });
            },
        )
        .size_full();
        let width = zoom::base(pane.width);
        let compact = width < 600.;
        let small = width < 320.;
        let short = pane.height < px(220.);
        let button = |id: &'static str, title: &'static str, key: &'static str| {
            ui::tool_button(
                id,
                title,
                size(px(26.), px(26.)),
                colors.selected,
                true,
                cx.listener(move |editor, _, w, cx| editor.menu_key(key, w, cx)),
            )
            .px(px(if small { 4. } else { 7. }))
            .rounded(px(ui::metrics::CONTROL_RADIUS))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
        };
        let mode = |id, title, key, label: &'static str, active: bool| {
            button(id, title, key)
                .aria_toggled(accesskit::Toggled::from(active))
                .when(active, |b| b.bg(rgb(colors.selected)))
                .child(label)
        };
        let zoom_bounds = self.bounds.clone();
        let zoom = canvas(
            |_, _, _| (),
            move |slot, _, w, cx| {
                let ratio = view.scale(dimensions, zoom_bounds.get());
                let text = format!("{:.0}%", ratio * 100.);
                let run = text_run(text.len(), font(ui::metrics::FONT), colors.muted);
                let line = w
                    .text_system()
                    .shape_line(text.into(), px(12.), &[run], None);
                let _ = line.paint(
                    slot.origin,
                    slot.size.height,
                    TextAlign::Center,
                    Some(slot.size.width),
                    w,
                    cx,
                );
            },
        )
        .w(px(52.))
        .h(px(26.))
        .flex_shrink_0();
        let controls = div()
            .id("image-zoom-controls")
            .role(Role::Group)
            .aria_label("Image controls")
            .flex()
            .flex_shrink_0()
            .overflow_x_scroll()
            .max_w_full()
            .items_center()
            .gap(px(2.))
            .child(mode("image-fit", "Fit image", "0", "Fit", view.is_fit()))
            .child(mode(
                "image-actual",
                "Actual size",
                "1",
                if small { "1:1" } else { "Actual size" },
                view.is_actual(),
            ))
            .child(
                button("image-out", "Zoom out", "-").child(
                    div()
                        .w(px(11.))
                        .h(px(1.3))
                        .rounded(px(1.))
                        .bg(rgb(colors.ink)),
                ),
            )
            .when(width >= 205., |row| row.child(zoom))
            .child(
                button("image-in", "Zoom in", "=")
                    .child(mask(icons::PLUS, colors.ink).size(px(14.))),
            );
        let natural = self.picture.image.size(0);
        let meta = self.status.map_or_else(
            || format!("{} × {}", natural.width.0, natural.height.0),
            str::to_owned,
        );
        let title = div()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_1()
            .line_height(px(15.))
            .child(
                div()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.filename.clone()),
            )
            .child(div().truncate().text_color(rgb(colors.muted)).child(meta));
        let actions = div()
            .id("image-actions")
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(2.))
            .overflow_x_scroll()
            .child(
                button("copy-image", "Copy image", "cmd-c")
                    .when(!small, |b| b.child("Copy"))
                    .when(small, |b| {
                        b.child(mask(icons::COPY, colors.ink).size(px(14.)))
                    }),
            )
            .child(
                button("edit-image", "Edit image source", "e")
                    .when(!small, |b| b.child("Edit source"))
                    .when(small, |b| {
                        b.child(mask(icons::PENCIL, colors.ink).size(px(14.)))
                    }),
            );
        let close = button("close-image", "Close image preview", "escape")
            .child(mask(icons::CLOSE, colors.muted).size(px(ui::metrics::ICON)));
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(if small { 2. } else { 8. }))
            .px(px(if small { 4. } else { 10. }))
            .h(px(42.))
            .child(title);
        let mut toolbar = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(colors.rule));
        if compact {
            toolbar = toolbar
                .child(header.child(actions).child(close))
                .child(div().flex().pl(px(4.)).pb(px(5.)).child(controls));
        } else {
            toolbar = toolbar.child(
                header
                    .child(controls)
                    .child(div().w(px(1.)).h(px(18.)).bg(rgb(colors.rule)))
                    .child(actions)
                    .child(close),
            );
        }
        let body = div()
            .id("image-canvas")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .when(!view.is_fit(), |body| body.cursor(CursorStyle::OpenHand))
            .child(image)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|editor, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let Some(v) = editor.viewer_mut() else { return };
                    let bounds = v.bounds.get();
                    let shown = v.view.layout(v.size(), bounds);
                    if !shown.contains(&e.position) {
                        editor.dismiss(cx);
                    } else if e.click_count >= 2 {
                        if v.view.is_fit() {
                            v.adjust(1. / v.view.scale(v.size(), bounds), Some(e.position));
                        } else {
                            v.view = View::default();
                        }
                        cx.notify();
                    } else {
                        v.drag = Some((e.position, shown.center() - bounds.center()));
                    }
                }),
            )
            .on_mouse_move(cx.listener(|editor, e: &MouseMoveEvent, _, cx| {
                cx.stop_propagation();
                let Some(v) = editor.viewer_mut() else { return };
                if e.pressed_button != Some(MouseButton::Left) {
                    v.drag = None;
                }
                if let Some((origin, offset)) = v.drag {
                    v.view
                        .pan_to(v.size(), v.bounds.get(), offset + (e.position - origin));
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|editor, _, _, cx| {
                    if let Some(v) = editor.viewer_mut() {
                        v.drag = None;
                    }
                    cx.stop_propagation();
                }),
            )
            .on_scroll(cx.listener(|editor, e: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                let Some(v) = editor.viewer_mut() else { return };
                if e.modifiers.platform || e.modifiers.control {
                    let steps = match e.delta {
                        ScrollDelta::Pixels(p) => f32::from(p.y) / 40.,
                        ScrollDelta::Lines(p) => p.y / 3.,
                    };
                    v.adjust(1.1_f32.powf(steps.clamp(-1., 1.)), Some(e.position));
                    cx.notify();
                }
            }))
            .on_pinch(cx.listener(|editor, e: &PinchEvent, _, cx| {
                cx.stop_propagation();
                if let Some(v) = editor.viewer_mut() {
                    v.adjust(1. + e.delta, Some(e.position));
                    cx.notify();
                }
            }));
        let dialog = ui::dialog("image-viewer", format!("Preview {}", self.filename), ui::Palette::for_dark(colors.dark))
            .w(relative(if small { 1. } else { 0.96 }))
            .h(relative(if short { 1. } else { 0.92 }))
            .max_w(px(1536.))
            .max_h(px(1152.))
            .bg(rgb(colors.code))
            .text_color(rgb(colors.ink))
            .text_size(px(ui::metrics::DETAIL))
            .line_height(px(16.))
            .border_color(rgb(colors.rule))
            .rounded(px(10.))
            .child(toolbar)
            .child(body)
            .when(!short && width >= 200., |dialog| {
                dialog.child(
                    div()
                        .flex_shrink_0()
                        .border_t_1()
                        .border_color(rgb(colors.rule))
                        .py(px(6.))
                        .px(px(8.))
                        .text_center()
                        .truncate()
                        .text_color(rgb(colors.muted))
                        .child(if small {
                            "0 Fit    1 Actual size    ± Zoom"
                        } else if compact {
                            "Drag to pan. Pinch or ⌘ + wheel to zoom."
                        } else {
                            "Drag to pan at actual size. Pinch or Ctrl/⌘ + wheel to zoom. Use arrow keys to pan."
                        }),
                )
            })
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation());
        ui::backdrop()
            .bg(rgba(ui::metrics::PREVIEW_SCRIM))
            .justify_center()
            .child(dialog)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|editor, _, _, cx| {
                    editor.dismiss(cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }
}

#[cfg(feature = "markdown-check")]
impl PlainTextEditor {
    pub(in crate::surface) fn viewer_geometry(&self) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        let v = self.markdown.as_ref()?.interaction.viewer.as_ref()?;
        let b = v.bounds.get();
        Some((b, v.view.layout(v.size(), b)))
    }
}
