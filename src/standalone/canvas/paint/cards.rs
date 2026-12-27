use super::*;
use obim_native_editor::surface::PreviewImage;

impl Painter {
    pub(super) fn card(
        &self,
        board: &Board,
        i: usize,
        frame: &Frame,
        w: &mut Window,
        cx: &mut App,
    ) {
        let n = &board.scene.nodes[i];
        let r = board.rect(i);
        let b = self.bounds(r);
        let z = self.camera.zoom as f32;
        let p = self.p;
        let selected = board.selected.contains(&i)
            || matches!(&board.gesture,Some(Gesture::Connect{target:Some((j,_)),..}) if *j==i);
        let hovered =
            matches!(board.hover,Hit::Card(j) | Hit::Port(j,_) | Hit::Corner(j,_) if i==j);
        let tint = ink(n.color.as_deref());
        let base = if p.dark() { 0x242629 } else { 0xffffff };
        let paper = tint.map_or(base, |color| {
            mix(base, color, if p.dark() { 14 } else { 8 })
        });
        let edge = if selected {
            p.accent
        } else if hovered {
            tint.unwrap_or(p.ring)
        } else {
            tint.unwrap_or(if p.dark() { 0x494c50 } else { 0xd6d9df })
        };
        let width = if selected {
            2.
        } else if tint.is_some() || hovered {
            1.5
        } else {
            1.
        };
        let radius = px((10. * z).clamp(0.5, 16.))
            .min(b.size.width / 2.)
            .min(b.size.height / 2.);
        if b.size.width < px(2.) || b.size.height < px(2.) {
            w.paint_quad(fill(b, rgb(edge)));
            return;
        }
        let group = n.group();
        if !group && frame.detailed {
            let shadow = BoxShadow::new(
                px(0.),
                px(2.),
                black().opacity(if p.dark() { 0.24 } else { 0.07 }),
            )
            .blur_radius(px(7.))
            .spread_radius(px(-1.));
            w.paint_drop_shadows(b, radius.into(), &[shadow]);
        }
        let bg = if group {
            rgba((tint.unwrap_or(p.ring) << 8) | if p.dark() { 0x25 } else { 0x14 })
        } else {
            rgb(paper)
        };
        let line_width = px(width).min(b.size.width / 3.).min(b.size.height / 3.);
        w.paint_quad(quad(
            b,
            radius,
            bg,
            line_width,
            rgb(edge),
            BorderStyle::Solid,
        ));
        if !frame.detailed {
            if !group && b.size.width > px(14.) && b.size.height > px(10.) {
                let mark = Bounds::new(
                    b.origin + point(px(3.), px(4.)),
                    size(b.size.width * 0.52, px(1.5)),
                );
                w.paint_quad(fill(mark, rgb(mix(paper, p.muted, 50))));
            }
            return;
        }
        let inset = b.dilate(-line_width);
        w.with_content_mask(Some(ContentMask { bounds: inset }), |w| {
            let z = z.max(0.35);
            let pad = px(16. * z);
            let origin = b.origin + point(pad, pad);
            match &n.content {
                Content::Group { label, style, .. } => {
                    if let Some(Asset::Image(image, _)) =
                        Key::of(n).as_ref().and_then(|k| board.assets.get(k))
                    {
                        self.image(w, image, inset, radius, style.as_deref().unwrap_or("cover"));
                    }
                    let name = if label.is_empty() { "Group" } else { label };
                    let line = shape(w, name, 15. * z, p.text, FontWeight::SEMIBOLD);
                    let height = px(26. * z);
                    let at = b.origin + point(px(10. * z), px(9. * z));
                    let chip = Bounds::new(at, size(line.width + px(18. * z), height));
                    w.paint_quad(fill(chip, rgb(mix(paper, edge, 15))).corner_radii(px(6. * z)));
                    let _ = line.paint(
                        at + point(px(9. * z), px(0.)),
                        height,
                        TextAlign::Left,
                        None,
                        w,
                        cx,
                    );
                }
                Content::Text(value) => {
                    if value.is_empty() {
                        let line = shape(
                            w,
                            "Double-click to edit",
                            15. * z,
                            p.muted,
                            FontWeight::NORMAL,
                        );
                        let _ = line.paint(origin, px(21. * z), TextAlign::Left, None, w, cx);
                    } else {
                        let body = n.preview.get_or_init(|| Body::preview(value, None));
                        self.body(body, b.dilate(-pad), z, w, cx);
                    }
                }
                Content::Link(url) => {
                    let domain = obim_native_editor::surface::web_link(url)
                        .and_then(|v| v.host_str().map(str::to_owned))
                        .unwrap_or_else(|| "Web link".into());
                    let line = shape(
                        w,
                        &format!("↗  {domain}"),
                        16. * z,
                        p.accent,
                        FontWeight::SEMIBOLD,
                    );
                    let _ = line.paint(origin, px(24. * z), TextAlign::Left, None, w, cx);
                    self.body(
                        &Body {
                            lines: vec![Line {
                                text: url.chars().take(350).collect(),
                                ..Default::default()
                            }],
                        },
                        Bounds::from_corners(
                            origin + point(px(0.), px(33. * z)),
                            b.bottom_right() - point(pad, pad),
                        ),
                        z * 0.87,
                        w,
                        cx,
                    );
                }
                Content::File { path, .. } => {
                    let key = Key::of(n).unwrap();
                    let preview = board.assets.get(&key);
                    if let Some(Asset::Image(image, background)) = preview {
                        if let Some(background) = background {
                            w.paint_quad(fill(inset, rgb(*background)).corner_radii(radius));
                        }
                        self.image(w, image, inset, radius, "ratio");
                        if hovered || selected {
                            let name = key.path.file_name().unwrap_or_default().to_string_lossy();
                            let caption = shape(w, &name, 12., p.text, FontWeight::MEDIUM);
                            let at = b.bottom_left() + point(px(8.), -px(32.));
                            let tag = Bounds::new(at, size(caption.width + px(14.), px(23.)));
                            w.paint_quad(
                                fill(tag, rgba((p.panel << 8) | 0xf0)).corner_radii(px(6.)),
                            );
                            let _ = caption.paint(
                                at + point(px(7.), px(0.)),
                                px(23.),
                                TextAlign::Left,
                                None,
                                w,
                                cx,
                            );
                        }
                    } else {
                        let name = if explorer::Kind::file(&key.path) == explorer::Kind::Note {
                            key.path.file_stem()
                        } else {
                            key.path.file_name()
                        };
                        let heading = name.and_then(|s| s.to_str()).unwrap_or(path);
                        let line = shape(w, heading, 15. * z, p.text, FontWeight::SEMIBOLD);
                        let _ = line.paint(origin, px(20. * z), TextAlign::Left, None, w, cx);
                        let sep = Bounds::new(
                            origin + point(px(0.), px(30. * z)),
                            size((b.size.width - pad * 2.).max(px(0.)), px(1.)),
                        );
                        w.paint_quad(fill(sep, rgb(mix(paper, edge, 50))));
                        let start = origin + point(px(0.), px(42. * z));
                        if let Some(Asset::Note(text)) = preview {
                            self.body(
                                text,
                                Bounds::from_corners(start, b.bottom_right() - point(pad, pad)),
                                z * 0.94,
                                w,
                                cx,
                            );
                        } else {
                            let (caption, color) = match preview {
                                Some(Asset::Missing(message)) => (message.as_str(), p.error),
                                Some(Asset::File) => (path.as_str(), p.muted),
                                None if board.assets.at_capacity() => {
                                    ("Zoom in to preview", p.muted)
                                }
                                _ => ("Loading…", p.muted),
                            };
                            let line = shape(w, caption, 13. * z, color, FontWeight::NORMAL);
                            let _ = line.paint(start, px(20. * z), TextAlign::Left, None, w, cx);
                        }
                    }
                }
                Content::Unknown(kind) => {
                    let line = shape(
                        w,
                        &format!("Unsupported card ({kind})"),
                        14. * z,
                        p.muted,
                        FontWeight::NORMAL,
                    );
                    let _ = line.paint(origin, px(21. * z), TextAlign::Left, None, w, cx);
                }
            }
        });
    }

    fn image(
        &self,
        w: &mut Window,
        pic: &PreviewImage,
        b: Bounds<Pixels>,
        radius: Pixels,
        style: &str,
    ) {
        let x = f32::from(b.size.width) / pic.width;
        let y = f32::from(b.size.height) / pic.height;
        if style == "repeat" {
            let scale = self.camera.zoom as f32;
            let unit = size(px(pic.width * scale), px(pic.height * scale));
            // Tile only in the clipped viewport. Very small patterns fall
            // back to a single image to bound the number of GPU commands.
            let viewport = Bounds::new(
                self.origin,
                size(px(self.camera.size.x as f32), px(self.camera.size.y as f32)),
            );
            let visible = b.intersect(&viewport);
            let nx = (f32::from(visible.size.width) / f32::from(unit.width)).ceil() as i32;
            let ny = (f32::from(visible.size.height) / f32::from(unit.height)).ceil() as i32;
            if (nx as i64 + 1) * (ny as i64 + 1) <= 512 {
                let x0 = (f32::from(visible.left() - b.left()) / f32::from(unit.width)).floor();
                let y0 = (f32::from(visible.top() - b.top()) / f32::from(unit.height)).floor();
                for i in 0..=nx {
                    for j in 0..=ny {
                        let start = b.origin
                            + point(unit.width * (x0 + i as f32), unit.height * (y0 + j as f32));
                        let tile = Bounds::new(start, unit);
                        let _ =
                            w.paint_image(tile, tile, px(0.).into(), pic.image.clone(), 0, false);
                    }
                }
                return;
            }
        }
        let ratio = if style == "cover" { x.max(y) } else { x.min(y) };
        let width = gpui::px(pic.width * ratio);
        let height = gpui::px(pic.height * ratio);
        let frame = Bounds::new(
            b.center() - point(width / 2., height / 2.),
            size(width, height),
        );
        let _ = w.paint_image(b, frame, radius.into(), pic.image.clone(), 0, false);
    }

    fn body(&self, body: &Body, b: Bounds<Pixels>, z: f32, w: &mut Window, cx: &mut App) {
        if b.size.width < px(4.) || b.size.height < px(4.) {
            return;
        }
        let mut origin = b.origin;
        w.with_content_mask(Some(ContentMask { bounds: b }), |w| {
            for line in &body.lines {
                if origin.y >= b.bottom() {
                    break;
                }
                let font_size = if line.heading {
                    19.
                } else if line.code {
                    13.
                } else {
                    15.
                };
                let height = px(font_size * z * 1.38);
                let available = f32::from(b.bottom() - origin.y);
                if available < f32::from(height)
                    || (line.heading && origin.y > b.origin.y && available < f32::from(height) * 2.)
                {
                    break;
                }
                let mut normal = run(
                    line.text.len(),
                    self.p.text,
                    if line.heading {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    },
                );
                if line.code {
                    normal.font = font("Menlo");
                }
                let mut runs = Vec::new();
                let mut start = 0;
                for (range, mark) in &line.emphasis {
                    if start < range.start {
                        runs.push(TextRun {
                            len: range.start - start,
                            ..normal.clone()
                        });
                    }
                    let mut style = normal.clone();
                    style.len = range.len();
                    match mark {
                        Mark::Bold => style.font.weight = FontWeight::SEMIBOLD,
                        Mark::Italic => style.font.style = FontStyle::Italic,
                        Mark::Code => style.font = font("Menlo"),
                        Mark::Link => style.color = rgb(self.p.accent).into(),
                    }
                    runs.push(style);
                    start = range.end;
                }
                if start < line.text.len() {
                    runs.push(TextRun {
                        len: line.text.len() - start,
                        ..normal
                    });
                }
                let limit = (available / f32::from(height)).floor().clamp(1., 60.) as usize;
                if let Ok(lines) = w.text_system().shape_text(
                    line.text.clone().into(),
                    px(font_size * z),
                    &runs,
                    Some(b.size.width),
                    Some(limit),
                ) {
                    for row in lines {
                        if origin.y >= b.bottom() {
                            break;
                        }
                        let _ = row.paint(origin, height, TextAlign::Left, None, w, cx);
                        origin.y += row.size(height).height;
                    }
                }
                origin.y += px(7. * z);
            }
        });
    }
}
