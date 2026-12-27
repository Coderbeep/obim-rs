//! Inline note, section and image results share the menu's keyboard and
//! pointer handling. The editor keeps focus so typing refines the query.
use super::*;

pub(super) const EMPTY_HEIGHT: f32 = 154.;
const FOOTER: f32 = 37.;
const MAX_LIST: f32 = 256.;
const CARET_CLEARANCE: f32 = 32.;

pub(super) fn dimensions<A>(
    viewport: Size<Pixels>,
    anchor: Pixels,
    rows: &[MenuItem<A>],
    content: f32,
) -> (f32, f32, f32) {
    let width = (zoom::base(viewport.width) - 24.).clamp(0., 480.);
    let height = zoom::base(viewport.height);
    let at = zoom::base(anchor);
    let above = at - CARET_CLEARANCE - EDGE;
    let below = height - at - EDGE;
    let available = above.max(below).max(68.).min((height - 2. * EDGE).max(0.));
    // If dropping the hints would fit the whole list, prefer the results.
    // Otherwise reserve space above the fixed footer for complete rows.
    let fits_without_hints =
        content <= available.min(MAX_LIST + 2.) && content + FOOTER > available;
    let first = rows.first().map_or(0., |r| r.height(true)) + 2. * PAD;
    let footer = if !fits_without_hints && width >= 192. && available >= FOOTER + first {
        FOOTER
    } else {
        0.
    };
    let limit = (available - footer).min(MAX_LIST + 2.);
    let mut list = 2. * PAD;
    for row in rows {
        let next = list + row.height(true);
        if next > limit {
            break;
        }
        list = next;
    }
    (width, list.max(first).min(limit) + footer, footer)
}

pub(super) fn footer(width: f32, hint: Option<&'static str>, theme: &MenuPalette) -> Div {
    let mut bar = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap(px(12.))
        .px(px(12.))
        .h(px(FOOTER))
        .border_t_1()
        .border_color(rgb(theme.line))
        .text_size(px(metrics::DETAIL))
        .text_color(rgb(theme.muted));
    if let Some(hint) = hint.filter(|_| width >= 440.) {
        bar = bar.child(div().min_w_0().truncate().child(hint));
    }
    for (keys, title) in [("↑ ↓", "Navigate"), ("Enter", "Insert"), ("esc", "Close")] {
        if width < 292. && title == "Navigate" {
            continue;
        }
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap(px(4.))
                .child(keycap(keys, theme))
                .child(title),
        );
    }
    bar
}

pub(super) fn empty<A>(row: &MenuItem<A>, theme: &MenuPalette, width: f32) -> Stateful<Div> {
    let slim = width < 310.;
    div()
        .id("menu-empty")
        .role(Role::Label)
        .aria_label(row.full_label())
        .h(px(EMPTY_HEIGHT))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .px(px(if slim { 6. } else { 20. }))
        .gap(px(if slim { 4. } else { 8. }))
        .text_center()
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .size(px(if slim { 32. } else { 40. }))
                .rounded(px(10.))
                .mb(px(if slim { 2. } else { 8. }))
                .bg(rgb(theme.hover))
                .child(mask(row.icon.unwrap_or(icons::SEARCH), theme.text).size(px(24.))),
        )
        .child(
            div()
                .text_size(px(if slim { 15. } else { 18. }))
                .line_height(px(if slim { 20. } else { 28. }))
                .font_weight(FontWeight::MEDIUM)
                .child(row.label.clone()),
        )
        .when_some(row.detail.clone(), |el, detail| {
            el.child(
                div()
                    .text_size(px(if slim { 12. } else { 14. }))
                    .line_height(px(if slim { 16. } else { 22. }))
                    .text_color(rgb(theme.muted))
                    .child(detail),
            )
        })
}

pub(super) fn copy<A>(row: &MenuItem<A>, query: &str, theme: &MenuPalette) -> Div {
    let emphasized = |text: &SharedString| {
        if query.is_empty() {
            return StyledText::new(text.clone());
        }
        let spans = search::ranges_with(text, query, str::to_lowercase);
        search::highlighted(text.clone(), spans, theme.text)
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .min_w_0()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(emphasized(&row.label)),
                )
                .when_some(row.suggestion.as_ref(), |el, (format, _)| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .max_w(px(54.))
                            .truncate()
                            .text_size(px(metrics::DETAIL))
                            .text_color(rgb(theme.muted))
                            .child(format.to_uppercase()),
                    )
                }),
        )
        .when_some(row.detail.as_ref(), |el, detail| {
            el.child(
                div()
                    .truncate()
                    .text_size(px(metrics::DETAIL))
                    .line_height(px(18.))
                    .text_color(rgb(theme.muted))
                    .child(emphasized(detail)),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::{CARET_CLEARANCE, EDGE, FOOTER, MenuItem, dimensions};
    use gpui::{px, size};

    #[test]
    fn result_area_caps_at_256_and_keeps_a_fixed_footer() {
        super::zoom::reset();
        let rows: Vec<_> = (0..12)
            .map(|id| MenuItem::action("Atlas", id).detail("Maps"))
            .collect();
        let content = 12. * 58. + 10.;
        assert_eq!(
            dimensions(size(px(980.), px(600.)), px(160.), &rows, content),
            (480., 4. * 58. + 10. + FOOTER, FOOTER)
        );
        assert_eq!(
            dimensions(size(px(390.), px(540.)), px(300.), &rows[..1], 68.),
            (366., 68. + FOOTER, FOOTER)
        );
        let (_, height, footer) = dimensions(size(px(330.), px(330.)), px(220.), &rows, content);
        assert!(height <= 220. - CARET_CLEARANCE - EDGE);
        assert_eq!(height, 2. * 58. + 10. + FOOTER);
        assert_eq!(footer, FOOTER);
        let (width, height, footer) = dimensions(size(px(198.), px(154.)), px(70.), &rows, content);
        assert_eq!(width, 174.);
        assert_eq!(height, 68.);
        assert_eq!(footer, 0.);
    }
}
