//! Decorations around the projected source. Consecutive rows paint one
//! continuous surface, even when the start of the block is offscreen.
use super::*;
use ui::{icons, metrics};

pub(super) struct Quote {
    pub depth: u8,
    pub first: bool,
    pub last: bool,
}

// Preserve the existing text origins, including nested quotes.
pub(super) const LINE_PADDING: f32 = 6.;
const QUOTE_INSET: f32 = 3.;

pub(super) fn quote_inset(depth: u8) -> f32 {
    QUOTE_INSET + 12. + f32::from(depth.saturating_sub(1)) * 6.75
}

fn block_fill(
    mut bounds: Bounds<Pixels>,
    row_bottom: Pixels,
    first: bool,
    last: bool,
    color: u32,
) -> PaintQuad {
    // GPUI rounds measured list items up to device pixels. End each
    // interior fill at the actual next row origin, not the text height.
    // Keep the final row clear of the document's bottom margin.
    if !last {
        bounds.size.height = (row_bottom - bounds.top()).max(px(0.));
    }
    let radius = px(8.);
    let top = if first { radius } else { px(0.) };
    let bottom = if last { radius } else { px(0.) };
    let corners = Corners {
        top_left: top,
        top_right: top,
        bottom_left: bottom,
        bottom_right: bottom,
    };
    fill(bounds, rgb(color)).corner_radii(corners.clamp_radii_for_quad_size(bounds.size))
}

pub(super) fn paint_disclosure(
    at: Point<Pixels>,
    collapsed: bool,
    color: u32,
    window: &mut Window,
    cx: &mut App,
) {
    let transform = if collapsed {
        let scale = window.scale_factor();
        TransformationMatrix::unit()
            .translate(at.scale(scale))
            .rotate(radians(-std::f32::consts::FRAC_PI_2))
            .translate(at.scale(-scale))
    } else {
        TransformationMatrix::unit()
    };
    let _ = window.paint_svg(
        rect(at, -6., -6., 12., 12.),
        "obim-editor-fold".into(),
        Some(icons::CHEVRON),
        transform,
        rgb(color).into(),
        cx,
    );
}

impl RichRow {
    pub(super) fn fold_marker(&self) -> Option<Bounds<Pixels>> {
        let part = self.parts.first()?;
        let end = part.position(TextPoint::new(self.range.end, Affinity::Right));
        let x = zoom::base(end.x) + 2.;
        let y = zoom::base(end.y) + (part.row_height - 20.) / 2.;
        (x + 20. <= self.left + self.width).then(|| rect(Point::default(), x, y, 20., 20.))
    }

    pub(super) fn paint_heading(
        &self,
        at: Point<Pixels>,
        frame: &Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        // The first fold target is the gutter control. A collapsed heading
        // may also have an ellipsis target at the end of its text.
        let Some(target) = self
            .controls
            .iter()
            .find(|t| matches!(t.action, Control::Fold(_)))
        else {
            return;
        };
        let toggle = Bounds::new(at + target.bounds.origin, target.bounds.size);
        let hot = toggle.contains(&window.mouse_position());
        if hot {
            window.paint_quad(
                fill(toggle, rgb(frame.palette.ink).opacity(0.07))
                    .corner_radii(px(metrics::SMALL_RADIUS)),
            );
        }
        let color = if hot || frame.control == Some(target.action) {
            frame.palette.ink
        } else {
            frame.palette.muted
        };
        let collapsed = self.fold == Some(true);
        paint_disclosure(toggle.center(), collapsed, color, window, cx);
        if collapsed && let Some(marker) = self.fold_marker() {
            label(
                "…",
                (4., -0.5),
                16.,
                frame.palette.marker,
                at + marker.origin,
                window,
                cx,
            );
        }
    }

    pub(super) fn paint_block(
        &self,
        row: Bounds<Pixels>,
        frame: &Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let at = row.origin;
        let palette = frame.palette;
        // A quoted code block shares the enclosing quote's surface.
        let (inset, first, last, color) = match (&self.quote, &self.background) {
            (Some(q), _) => (QUOTE_INSET, q.first, q.last, palette.quote),
            (_, Background::Code { first, last, .. }) => {
                (-LINE_PADDING, *first, *last, palette.code)
            }
            _ => return,
        };
        let bounds = rect(
            at,
            self.left + inset,
            self.top,
            self.width - inset + 2.,
            self.body_height(),
        );
        window.paint_quad(block_fill(bounds, row.bottom(), first, last, color));
        let Background::Code { label, number, .. } = &self.background else {
            return;
        };
        if let Some((n, right)) = number {
            let text = n.to_string();
            let run = text_run(text.len(), font(paragraph::editor_font()), palette.muted);
            let line = window
                .text_system()
                .shape_line(text.into(), px(12.), &[run], None);
            let origin = at + point(px(*right) - line.width, px(self.top));
            let _ = line.paint(
                origin,
                px(paragraph::BODY_SIZE * paragraph::LEADING),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        let (Some(text), Some(mut copy)) = (label, self.copy_bounds()) else {
            return;
        };
        copy.origin += at;
        let copied = frame.copied == Some(self.range.start);
        let hot = copy.contains(&window.mouse_position());
        if hot {
            window.paint_quad(fill(copy, rgb(palette.ink).opacity(0.07)).corner_radii(px(6.)));
        }
        let (key, pixels, color) = if copied {
            ("obim-code-check", icons::CHECK, palette.success)
        } else {
            (
                "obim-code-copy",
                icons::COPY,
                if hot { palette.ink } else { palette.muted },
            )
        };
        let _ = window.paint_svg(
            copy.dilate(-px(4.)),
            key.into(),
            Some(pixels),
            Default::default(),
            rgb(color).into(),
            cx,
        );
        // Reserve the entire copy target, then fit the language in the
        // remaining space without cutting through the last glyph.
        let trailing = copy.left() - px(12.);
        let available = trailing - bounds.left() - px(8.);
        if text.is_empty() || available <= px(0.) {
            return;
        }
        let face = font(paragraph::editor_font());
        let runs = [text_run(text.len(), face.clone(), palette.muted)];
        let (text, runs) = cx
            .text_system()
            .line_wrapper(face, px(metrics::BODY))
            .truncate_line(
                text.clone().into(),
                available,
                "…",
                &runs,
                TruncateFrom::End,
            );
        let line = window
            .text_system()
            .shape_line(text, px(metrics::BODY), &runs, None);
        if line.width <= available {
            let origin = point(trailing - line.width, copy.top());
            let _ = line.paint(origin, copy.size.height, TextAlign::Left, None, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Corners, DARK, LIGHT, PAGE_BOTTOM, Point, block_fill, px, rect};

    #[test]
    fn block_rows_join_at_measured_edges_when_partly_scrolled() {
        // A 12.5px text line can occupy a 13px list item on a 1x display.
        // The middle row is partially visible, the opening row is offscreen.
        let row = |y, first, last| {
            let bounds = rect(Point::default(), 4., y, 120., 12.5);
            let margin = if last { PAGE_BOTTOM } else { 0. };
            block_fill(bounds, px(y + 13. + margin), first, last, LIGHT.code)
        };
        let first = row(-16.5, true, false);
        let middle = row(-3.5, false, false);
        let last = row(9.5, false, true);
        assert_eq!(first.bounds.bottom(), middle.bounds.top());
        assert_eq!(middle.bounds.bottom(), last.bounds.top());
        assert_eq!(last.bounds.bottom(), px(22.));
        assert!(first.corner_radii.top_left > px(0.));
        assert_eq!(first.corner_radii.bottom_left, px(0.));
        assert_eq!(middle.corner_radii, Corners::all(px(0.)));
        assert_eq!(last.corner_radii.top_right, px(0.));
        assert!(last.corner_radii.bottom_right > px(0.));
    }

    #[test]
    fn single_row_caps_fit_narrow_blocks() {
        let bounds = rect(Point::default(), 0., 0., 9., 25.);
        let quad = block_fill(bounds, bounds.bottom(), true, true, DARK.quote);
        assert_eq!(quad.corner_radii, Corners::all(px(4.5)));
        assert_eq!(quad.bounds, bounds);
    }
}
