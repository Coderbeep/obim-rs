//! A visual index generated from the same data the controls paint.
use super::*;

const COLUMNS: usize = 5;
const CELL: f32 = 190.;
const ROW: f32 = 29.;
const EDGE: f32 = 24.;
const HEADER: f32 = 46.;

struct Masks {
    palette: Palette,
    bounds: Vec<HitBox>,
}

impl Render for Masks {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let rows = icons::ALL.len().div_ceil(COLUMNS);
        let title = ui::row()
            .h(px(HEADER))
            .items_start()
            .child(
                div()
                    .text_size(px(20.))
                    .line_height(px(25.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Obim icons"),
            )
            .child(div().flex_1())
            .child(ui::muted(format!("{} masks", icons::ALL.len()), p));
        let grid = ui::row()
            .items_start()
            .children(icons::ALL.chunks(rows).enumerate().map(|(col, group)| {
                ui::column()
                    .w(px(CELL))
                    .children(group.iter().enumerate().map(|(i, &(name, data))| {
                        ui::row()
                            .h(px(ROW))
                            .gap(px(10.))
                            .child(
                                div()
                                    .relative()
                                    .size(px(metrics::ICON))
                                    .child(ui::mask(data, p.text))
                                    .child(self.bounds[col * rows + i].measure()),
                            )
                            .child(
                                div()
                                    .font_family("Menlo")
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(p.label))
                                    .child(name),
                            )
                    }))
            }));
        ui::body(p)
            .size_full()
            .p(px(EDGE))
            .bg(rgb(p.panel))
            .child(title)
            .child(grid)
    }
}

pub(super) fn check(output: Option<&Path>) {
    let mut cx = context(output.is_some());
    let rows = icons::ALL.len().div_ceil(COLUMNS);
    let view = size(
        px(CELL * COLUMNS as f32 + 2. * EDGE),
        px(ROW * rows as f32 + HEADER + 2. * EDGE),
    );
    for (mode, palette) in [("light", Palette::LIGHT), ("dark", Palette::DARK)] {
        let window = cx
            .open_window(view, |w, cx| {
                w.set_scale_factor(2.);
                cx.new(|_| Masks {
                    palette,
                    bounds: (0..icons::ALL.len()).map(|_| HitBox::default()).collect(),
                })
            })
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        cx.run_until_parked();
        let bounds = window
            .update(&mut cx, |catalog, _, _| {
                catalog.bounds.iter().map(HitBox::get).collect::<Vec<_>>()
            })
            .unwrap();
        let frame = output.map(|dir| {
            let frame = cx.capture_screenshot(window.into()).unwrap();
            frame
                .save(dir.join(format!("ui-icons-{mode}.png")))
                .unwrap();
            frame
        });
        for (&(name, _), b) in icons::ALL.iter().zip(bounds) {
            assert!(
                b.size.width >= px(metrics::ICON) && b.size.height >= px(metrics::ICON),
                "{name}"
            );
            assert!(
                b.right() <= view.width && b.bottom() <= view.height,
                "clipped {name}"
            );
            if let Some(frame) = &frame {
                // Check the glyph itself, excluding its text label.
                let at = |d: Pixels| (f32::from(d) * 2.).round() as u32;
                let bg = frame.get_pixel(0, 0);
                assert!((at(b.top())..at(b.bottom())).any(|y|
                    (at(b.left())..at(b.right())).any(|x| frame.get_pixel(x, y) != bg)
                ), "blank mask {name} in {mode}");
            }
        }
    }
}
