//! Decorations are in logical editor coordinates. The Core Text line owns
//! the advances, including the space for checkboxes and outgoing link icons.
use super::*;

pub(super) fn checkbox(w: &mut Window, p: Point<Pixels>, checked: bool, colors: Palette) {
    let bounds = rect(p, 0., 0., BODY_SIZE, BODY_SIZE);
    if checked {
        w.paint_quad(fill(bounds, rgb(colors.primary)).corner_radii(px(4.)));
        let at = |x: f32, y: f32| p + point(px(x * BODY_SIZE / 16.), px(y * BODY_SIZE / 16.));
        let mut path = PathBuilder::stroke(px(1.9 * BODY_SIZE / 16.));
        path.move_to(at(4.1, 8.1));
        path.line_to(at(6.45, 10.45));
        path.line_to(at(11.9, 4.85));
        if let Ok(path) = path.build() {
            w.paint_path(path, rgb(colors.primary_fg));
        }
    } else {
        if bounds.contains(&w.mouse_position()) {
            w.paint_quad(fill(bounds, rgba((colors.ink << 8) | 0x0d)).corner_radii(px(4.)));
        }
        w.paint_quad(
            outline(bounds, rgb(colors.strong), BorderStyle::Solid)
                .corner_radii(px(4.))
                .border_widths(px(1.)),
        );
    }
}

pub(super) fn external_link(w: &mut Window, p: Point<Pixels>, size: f32, color: u32) {
    let at = |x: f32, y: f32| p + point(px(x * size / 24.), px(y * size / 24.));
    let mut path = PathBuilder::stroke(px(size / 12.));
    path.move_to(at(10., 5.));
    path.line_to(at(8., 5.));
    path.curve_to(at(5., 8.), at(5., 5.));
    path.line_to(at(5., 16.));
    path.curve_to(at(8., 19.), at(5., 19.));
    path.line_to(at(16., 19.));
    path.curve_to(at(19., 16.), at(19., 19.));
    path.line_to(at(19., 14.));
    path.move_to(at(15., 4.));
    path.line_to(at(20., 4.));
    path.line_to(at(20., 9.));
    path.move_to(at(20., 4.));
    path.line_to(at(13., 11.));
    if let Ok(path) = path.build() {
        w.paint_path(path, rgba((color << 8) | 0xb3));
    }
}

pub(super) fn link_rule(
    w: &mut Window,
    start: Point<Pixels>,
    width: f32,
    style: Mark,
    colors: Palette,
) {
    if width <= 0. {
        return;
    }
    let hovered = rect(start, 0., -BODY_SIZE, width, BODY_SIZE + 2.).contains(&w.mouse_position());
    let (ink, opacity) = match style {
        Mark::Unresolved => (colors.muted, 0xa6),
        Mark::Ambiguous => (colors.warning, 0x99),
        _ => (colors.link, 0x61),
    };
    let color = rgba((ink << 8) | if hovered { 0xff } else { opacity });
    if !matches!(style, Mark::Unresolved | Mark::Ambiguous) {
        w.paint_quad(fill(rect(start, 0., 0., width, 1.), color));
        return;
    }
    let mut path = PathBuilder::stroke(px(1.));
    path.move_to(start);
    if style == Mark::Unresolved {
        path = path.dash_array(&[px(1.5), px(2.)]);
        path.line_to(start + point(px(width), px(0.)));
    } else {
        let mut x = 0.;
        let mut sign = 1.;
        while x < width {
            let end = (x + 3.).min(width);
            path.curve_to(
                start + point(px(end), px(0.)),
                start + point(px((x + end) / 2.), px(sign * 1.6)),
            );
            sign = -sign;
            x = end;
        }
    }
    if let Ok(path) = path.build() {
        w.paint_path(path, color);
    }
}

pub(super) fn search_match(w: &mut Window, bounds: Bounds<Pixels>, (paper, border): (u32, u32)) {
    w.paint_quad(fill(bounds, rgb(paper)).corner_radii(px(3.)));
    w.paint_quad(
        outline(bounds, rgb(border), BorderStyle::Solid)
            .corner_radii(px(3.))
            .border_widths(px(1.)),
    );
}
