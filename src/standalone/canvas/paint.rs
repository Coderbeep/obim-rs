//! One clipped GPUI drawing surface per board. Cover the viewport with a
//! bounded dot lattice and draw indexed, visible geometry in file order.
//! Child views are reserved for the active text control and toolbar.
mod cards;
use super::*;
use assets::Asset;
use text::{Body, Line, Mark};

pub(super) const PRESETS: [(&str, &str, u32); 6] = [
    ("1", "Red", 0xd55757),
    ("2", "Orange", 0xdf8139),
    ("3", "Yellow", 0xd5a426),
    ("4", "Green", 0x42966b),
    ("5", "Cyan", 0x348eae),
    ("6", "Purple", 0x9367cf),
];

fn ink(color: Option<&str>) -> Option<u32> {
    let c = color?;
    if let Some(hex) = c.strip_prefix('#') {
        return (hex.len() == 6)
            .then(|| u32::from_str_radix(hex, 16).ok())
            .flatten();
    }
    PRESETS.iter().find(|(id, _, _)| *id == c).map(|p| p.2)
}

fn mix(bg: u32, fg: u32, percent: u32) -> u32 {
    let channel = |shift: u32| {
        ((((bg >> shift) & 255) * (100 - percent) + ((fg >> shift) & 255) * percent) / 100) << shift
    };
    channel(16) | channel(8) | channel(0)
}

pub(super) struct Frame {
    cards: Vec<usize>,
    wires: Vec<usize>,
    detailed: bool,
    can_edit: bool,
}

impl Board {
    pub(super) fn visible(&self) -> (Vec<usize>, Vec<usize>) {
        let view = self.camera.visible().expand(20. / self.camera.zoom);
        let wire_view = view.expand(96. / self.camera.zoom);
        let query = |offset: Pt| {
            (
                self.scene.cards.query(view.translated(offset)),
                self.scene.wires.query(wire_view.translated(offset)),
            )
        };
        // Query the stationary and moving parts in their original coordinates.
        // Only wires crossing the selection can change shape during a move.
        let (mut cards, mut wires) = match &self.gesture {
            Some(Gesture::Move {
                nodes,
                delta,
                crossing,
                ..
            }) if *delta != Pt::default() => {
                let (mut cards, mut wires) = query(*delta * -1.);
                if nodes.len() == self.scene.nodes.len() {
                    return (cards, wires);
                }
                let (fixed_cards, fixed_wires) = query(Pt::default());
                cards.extend(fixed_cards);
                wires.extend(fixed_wires);
                wires.extend_from_slice(crossing);
                (cards, wires)
            }
            Some(Gesture::Resize { node, .. }) => {
                let (mut cards, mut wires) = query(Pt::default());
                cards.push(*node);
                wires.extend_from_slice(&self.scene.incident[*node]);
                (cards, wires)
            }
            _ => return query(Pt::default()),
        };
        cards.sort_unstable();
        cards.dedup();
        cards.retain(|&i| self.rect(i).intersects(view));
        wires.sort_unstable();
        wires.dedup();
        wires.retain(|&i| {
            self.curve(i)
                .is_some_and(|c| c.bounds().intersects(wire_view))
        });
        (cards, wires)
    }

    pub(super) fn frame(
        &mut self,
        area: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Frame {
        self.bounds = area;
        let size = pt(
            zoom::base(area.size.width) as f64,
            zoom::base(area.size.height) as f64,
        );
        if self.camera.size != size {
            self.camera.size = size;
            if self.initial_fit && size.x > 0. && size.y > 0. && self.ready() {
                self.camera.fit(self.scene.cards.bounds(), true);
                self.initial_fit = false;
            }
            cx.on_next_frame(w, |_, _, cx| cx.notify());
        }
        if !self.initial_fit && self.gesture.is_none() {
            let current = Viewport::from(self.camera);
            if self
                .position
                .replace(current)
                .is_some_and(|old| old != current)
            {
                cx.emit(Request::ViewChanged);
            }
        }
        let (cards, wires) = self.visible();
        let detailed = self.camera.zoom >= 0.26 && cards.len() <= 500;
        if detailed {
            let keys = cards
                .iter()
                .rev()
                .filter_map(|&i| Key::of(&self.scene.nodes[i]))
                .collect();
            self.assets.request(keys, &self.scope, w, cx);
        }
        Frame {
            cards,
            wires,
            detailed,
            can_edit: self.writable(cx),
        }
    }

    pub(super) fn paint(&mut self, frame: Frame, w: &mut Window, cx: &mut App) {
        self.labels.clear();
        let area = self.bounds;
        w.with_content_mask(Some(ContentMask { bounds: area }), |w| {
            let painter = Painter {
                origin: area.origin,
                camera: self.camera,
                p: self.palette,
            };
            painter.grid(w);
            let mut first = 0;
            // Group backgrounds at the bottom of the stack sit below wires.
            for &i in &frame.cards {
                if !self.scene.nodes[i].group() {
                    break;
                }
                painter.card(self, i, &frame, w, cx);
                first += 1;
            }
            for &i in &frame.wires {
                if matches!(&self.gesture,Some(Gesture::Connect{original:Some((id,_,_)),..}) if *id==i) {
                    continue;
                }
                let Some(curve) = self.curve(i) else {
                    continue;
                };
                if !frame.detailed && (curve.0[3] - curve.0[0]).length() * self.camera.zoom < 3. {
                    continue;
                }
                let edge = &self.scene.edges[i];
                let selected = self.edge == Some(i) || self.hover == Hit::Wire(i);
                let color = if selected {
                    self.palette.accent
                } else {
                    ink(edge.color.as_deref()).unwrap_or(if self.palette.dark() {
                        0x797e88
                    } else {
                        0x939ba6
                    })
                };
                painter.wire(
                    w,
                    curve,
                    color,
                    if selected { 2.6 } else { 1.7 },
                    edge.arrows(),
                );
                if frame.detailed
                    && let Some(label) = edge.label.as_deref().filter(|s| !s.is_empty())
                    && let Some(rect) = painter.badge(w, cx, curve.at(0.5), label, color)
                {
                    self.labels.insert(i, rect);
                }
            }
            for &i in &frame.cards[first..] {
                painter.card(self, i, &frame, w, cx);
            }
            if let Some(at) = self.drop_at {
                let target = painter.bounds(Rect::centered(at, pt(328., 244.)));
                w.paint_quad(quad(
                    target,
                    px(8.),
                    rgba((self.palette.accent << 8) | 0x15),
                    px(1.5),
                    rgb(self.palette.accent),
                    BorderStyle::Dashed,
                ));
                painter.circle(w, at, 4., self.palette.accent);
            }
            if let Some(Gesture::Box { start, end, .. }) = &self.gesture {
                let rect = painter.bounds(Rect::new(*start, *end));
                w.paint_quad(quad(
                    rect,
                    px(2.),
                    rgba((self.palette.accent << 8) | 0x19),
                    px(1.),
                    rgb(self.palette.accent),
                    BorderStyle::Solid,
                ));
            }
            if let Some(Gesture::Connect {
                node,
                side,
                original,
                end,
                target,
            }) = &self.gesture
            {
                let a = self.rect(*node).anchor(*side);
                let (b, to) = target.map_or(
                    (
                        *end,
                        self.rect(*node)
                            .side_toward(self.rect(*node).center() - (*end - a)),
                    ),
                    |(j, s)| (self.rect(j).anchor(s), s),
                );
                let arrows=original.map_or([false,true],|(i,moving,_)|{
                    let mut arrows=self.scene.edges[i].arrows();
                    if moving==Endpoint::From {arrows.reverse();}
                    arrows
                });
                painter.wire(
                    w,
                    Curve::between(a, *side, b, to),
                    self.palette.accent,
                    2.,
                    arrows,
                );
                painter.circle(w, b, 5., self.palette.accent);
            }
            if frame.can_edit && self.editing.is_none() {
                if self.gesture.is_none()
                    && let Some(curve)=self.edge.and_then(|i| self.curve(i)) {
                    for at in [curve.0[0],curve.0[3]] {
                        painter.circle(w,at,5.5,self.palette.accent);
                        painter.circle(w,at,3.5,self.palette.page);
                    }
                }
                if let Some(i) = self.handles() {
                    let r = self.rect(i);
                    for corner in CORNERS {
                        let center = painter.point(r.corner(corner));
                        let b = Bounds::new(center - point(px(4.), px(4.)), size(px(8.), px(8.)));
                        w.paint_quad(quad(
                            b,
                            px(2.),
                            rgb(self.palette.page),
                            px(1.5),
                            rgb(self.palette.accent),
                            BorderStyle::Solid,
                        ));
                    }
                    for side in Side::ALL {
                        let a = r.anchor(side);
                        painter.circle(w, a, 5.5, self.palette.page);
                        painter.circle(w, a, 4., self.palette.accent);
                    }
                }
                if let Hit::Port(i, side) = self.hover {
                    painter.circle(w, self.rect(i).anchor(side), 5.5, self.palette.accent);
                }
            }
        });
    }
}

struct Painter {
    origin: Point<Pixels>,
    camera: Camera,
    p: Palette,
}

impl Painter {
    fn point(&self, world: Pt) -> Point<Pixels> {
        let p = self.camera.screen(world);
        self.origin + point(px(p.x as f32), px(p.y as f32))
    }

    fn bounds(&self, rect: Rect) -> Bounds<Pixels> {
        Bounds::from_corners(self.point(rect.min), self.point(rect.max))
    }

    fn grid(&self, w: &mut Window) {
        let (start, step) = self.camera.grid();
        let color = rgb(if self.p.dark() { 0x383c41 } else { 0xd6dade });
        let mut y = start.y;
        let radius = px(0.85);
        let diameter = radius * 2.;
        while y < self.camera.size.y {
            let mut x = start.x;
            while x < self.camera.size.x {
                let pos = self.origin + point(px(x as f32) - radius, px(y as f32) - radius);
                w.paint_quad(
                    fill(Bounds::new(pos, size(diameter, diameter)), color).corner_radii(radius),
                );
                x += step;
            }
            y += step;
        }
    }

    fn circle(&self, w: &mut Window, world: Pt, radius: f32, color: u32) {
        let r = px(radius);
        let b = Bounds::new(self.point(world) - point(r, r), size(r * 2., r * 2.));
        w.paint_quad(fill(b, rgb(color)).corner_radii(r));
    }

    fn wire(&self, w: &mut Window, curve: Curve, color: u32, width: f32, arrows: [bool; 2]) {
        let [a, b, c, d] = curve.0;
        let z = self.camera.zoom.clamp(0.45, 1.3);
        let stroke = px(width * z as f32);
        let clip = self.camera.visible().expand(20. / self.camera.zoom);
        curve.visible(clip, &mut |Curve([a, b, c, d])| {
            let mut path = PathBuilder::stroke(stroke);
            path.move_to(self.point(a));
            path.cubic_bezier_to(self.point(d), self.point(b), self.point(c));
            if let Ok(path) = path.build() {
                w.paint_path(path, rgb(color));
            }
        });
        for (at, q, arrow) in [(a, b, arrows[0]), (d, c, arrows[1])] {
            if !arrow || !clip.contains(at) {
                continue;
            }
            let delta = q - at;
            let unit = delta * (10. * z / self.camera.zoom / delta.length().max(0.001));
            let normal = pt(-unit.y, unit.x) * 0.46;
            let mut head = PathBuilder::fill();
            head.move_to(self.point(at));
            head.line_to(self.point(at + unit + normal));
            head.line_to(self.point(at + unit - normal));
            head.close();
            if let Ok(path) = head.build() {
                w.paint_path(path, rgb(color));
            }
        }
    }

    fn badge(&self, w: &mut Window, cx: &mut App, at: Pt, text: &str, color: u32) -> Option<Rect> {
        if !self
            .camera
            .visible()
            .expand(96. / self.camera.zoom)
            .contains(at)
        {
            return None;
        }
        let scale = self.camera.zoom.clamp(0.35, 1.25) as f32;
        let line = shape(w, text, 12. * scale, self.p.text, FontWeight::MEDIUM);
        let width = (line.width + px(18. * scale)).min(px(176. * scale.min(1.)));
        let height = px(23. * scale);
        let b = Bounds::new(
            self.point(at) - point(width / 2., height / 2.),
            size(width, height),
        );
        w.paint_quad(quad(
            b,
            px(6. * scale),
            rgb(self.p.page),
            px(1.),
            rgb(mix(self.p.page, color, 50)),
            BorderStyle::Solid,
        ));
        w.with_content_mask(Some(ContentMask { bounds: b }), |w| {
            let _ = line.paint(
                b.origin + point(px(9. * scale), px(0.)),
                height,
                TextAlign::Left,
                None,
                w,
                cx,
            );
        });
        Some(Rect::centered(
            at,
            pt(zoom::base(width) as f64, zoom::base(height) as f64) / self.camera.zoom,
        ))
    }
}

fn run(len: usize, color: u32, weight: FontWeight) -> TextRun {
    let mut font = font(ui::metrics::FONT);
    font.weight = weight;
    TextRun {
        len,
        font,
        color: rgb(color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

fn shape(w: &Window, text: &str, size: f32, color: u32, weight: FontWeight) -> ShapedLine {
    let text = text
        .chars()
        .take(240)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    let style = run(text.len(), color, weight);
    w.text_system()
        .shape_line(text.into(), px(size), &[style], None)
}
