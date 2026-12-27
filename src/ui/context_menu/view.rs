//! Obim's compact menu surface. All geometry is in logical window pixels,
//! including menus opened from a clipped list or an embedded text field.
use super::super::{
    Palette, VerticalScrollbar,
    layout::{hint, menu_keycap as keycap},
    mask,
    theme::MenuPalette,
};
use super::*;
use accesskit::{HasPopup, Role, Toggled};

mod picker;

const EDGE: f32 = metrics::VIEWPORT_INSET;
const PAD: f32 = 5.; // one-pixel border plus four pixels of padding
const ROW: f32 = metrics::CONTROL;
const KEY_ROW: f32 = 32.;
const MAX_WIDTH: f32 = 320.;
const GUTTER: f32 = metrics::SCROLLBAR_WIDTH;
const RULE: f32 = 9.;
const OVERLAP: f32 = 2.;

fn measure(text: &str, size: f32, weight: FontWeight, w: &Window) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: Font {
            weight,
            ..font(metrics::FONT)
        },
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    zoom::base(
        w.text_system()
            .layout_line(text, px(size), &[run], None)
            .width,
    )
    .ceil()
}

impl<A> MenuItem<A> {
    fn marked(&self) -> bool {
        matches!(self.mark, Some(Mark::Radio(true) | Mark::Check(true)))
    }

    fn trailing_check(&self) -> bool {
        self.marked() && (self.icon.is_some() || self.glyph.is_some())
    }

    fn height(&self, picker: bool) -> f32 {
        match self.kind {
            Kind::Separator => RULE,
            Kind::Message if picker => picker::EMPTY_HEIGHT,
            Kind::Heading | Kind::Message => ROW,
            _ if picker && self.detail.is_some() => 58.,
            _ if picker => 40.,
            _ if self.detail.is_some() => 44.,
            _ if self.shortcut.is_some() => KEY_ROW,
            _ => ROW,
        }
    }

    fn width(&self, w: &Window) -> f32 {
        let edges = 2. * PAD + 16.;
        match self.kind {
            Kind::Separator => return 0.,
            Kind::Heading => {
                return edges + measure(&self.label, metrics::DETAIL, FontWeight::SEMIBOLD, w);
            }
            Kind::Message => {
                return edges + measure(&self.label, metrics::BODY, FontWeight::NORMAL, w);
            }
            _ => {}
        }
        let mut text = measure(&self.label, metrics::BODY, FontWeight::NORMAL, w);
        if let Some(detail) = &self.detail {
            text = text.max(measure(detail, metrics::DETAIL, FontWeight::NORMAL, w));
        }
        let mut width = edges + 24. + text;
        if self.color.is_some() {
            width += 20.;
        }
        if let Some(shortcut) = &self.shortcut {
            width +=
                20. + (8. + measure(shortcut, metrics::DETAIL, FontWeight::MEDIUM, w)).max(20.);
        }
        if self.trailing_check() {
            width += 22.;
        }
        if matches!(self.kind, Kind::Submenu(_)) {
            width += 22.;
        }
        width
    }
}

struct RowLayout {
    clipped: bool,
    narrow: bool,
}

struct Panel {
    bounds: Bounds<Pixels>,
    gutter: f32,
    footer: f32,
}

impl Panel {
    /// Nested menus overlap the triggering button by 2px, including when
    /// scrolling or a scrollbar moves that button away from the border.
    fn trigger(&self, prior: f32, offset: Pixels, height: f32) -> Bounds<Pixels> {
        Bounds::new(
            point(
                self.bounds.left() + px(PAD),
                self.bounds.top() + px(PAD + prior) + offset,
            ),
            size(
                (self.bounds.size.width - px(PAD * 2. + self.gutter)).max(px(0.)),
                px(height),
            ),
        )
    }
}

fn place(
    viewport: Size<Pixels>,
    origin: Point<Pixels>,
    placement: Placement,
    width: f32,
    height: f32,
    parent: Option<Bounds<Pixels>>,
) -> Bounds<Pixels> {
    let vw = zoom::base(viewport.width);
    let vh = zoom::base(viewport.height);
    let margin_x = EDGE.min((vw / 2. - 1.).max(0.));
    let margin_y = EDGE.min((vh / 2. - 1.).max(0.));
    let width = width.min(vw - 2. * margin_x).max(0.);
    let height = height.min(vh - 2. * margin_y).max(0.);
    let max_x = (vw - margin_x - width).max(margin_x);
    let max_y = (vh - margin_y - height).max(margin_y);
    let mut x = zoom::base(origin.x);
    let mut y = zoom::base(origin.y);
    if let Some(parent) = parent {
        let right = zoom::base(parent.right()) - OVERLAP;
        let left = zoom::base(parent.left()) + OVERLAP - width;
        // Prefer right. Flip when it fits better and slide inward if neither
        // side fits. The originating row stays reachable on small screens.
        x = if right <= max_x || right - max_x <= margin_x - left {
            right
        } else {
            left
        };
    } else if placement == Placement::End {
        x -= width;
    } else if placement == Placement::Picker && y > max_y && y >= height + 32. + margin_y {
        y -= height + 32.;
    }
    Bounds::new(
        point(px(x.clamp(margin_x, max_x)), px(y.clamp(margin_y, max_y))),
        size(px(width), px(height)),
    )
}

impl<A: Clone + 'static> ContextMenu<A> {
    fn bounds(&self, w: &Window) -> Vec<Panel> {
        let picker = self.placement == Placement::Picker;
        let viewport = w.viewport_size();
        let mut origin = self.position;
        let mut parent = None;
        let mut panels = Vec::new();
        for (depth, level) in self.levels.iter().enumerate() {
            let rows = self.rows(depth);
            let content = rows.iter().map(|row| row.height(picker)).sum::<f32>() + 2. * PAD;
            let (width, height, footer) = if picker {
                picker::dimensions(viewport, origin.y, rows, content)
            } else {
                let mut width = 2. * PAD;
                if depth == 0 {
                    width = width.max(self.min_width);
                }
                for row in rows {
                    width = width.max(row.width(w));
                    if width >= MAX_WIDTH {
                        break;
                    }
                }
                let gutter = if content > zoom::base(viewport.height) - 2. * EDGE {
                    GUTTER
                } else {
                    0.
                };
                ((width + gutter).min(MAX_WIDTH), content, 0.)
            };
            let bounds = place(viewport, origin, self.placement, width, height, parent);
            let panel = Panel {
                bounds,
                gutter: if content + footer > zoom::base(bounds.size.height) + 0.5 {
                    GUTTER
                } else {
                    0.
                },
                footer,
            };
            if let Some(i) = level.selected
                && depth + 1 < self.levels.len()
            {
                let prior = rows[..i].iter().map(|r| r.height(picker)).sum::<f32>();
                let button = panel.trigger(prior, level.scroll.offset().y, rows[i].height(picker));
                origin.y = button.top();
                parent = Some(button);
            }
            panels.push(panel);
        }
        panels
    }

    /// Render after the owner's content. While a modal menu is visible, track
    /// the owner's focus handle here instead of on the underlying control.
    /// This keeps the active row a descendant of the focused accessibility
    /// node, even though deferred panels are painted outside the view.
    pub fn render<V: MenuHost<A>>(
        &self,
        dark: bool,
        focus: &FocusHandle,
        w: &Window,
        cx: &Context<V>,
    ) -> AnyElement {
        self.render_with_palette(Palette::for_dark(dark), focus, w, cx)
    }

    /// Render using the same resolved palette as the triggering surface.
    pub fn render_with_palette<V: MenuHost<A>>(
        &self,
        palette: Palette,
        focus: &FocusHandle,
        w: &Window,
        cx: &Context<V>,
    ) -> AnyElement {
        let theme = palette.menu();
        let bounds = self.bounds(w);
        let mut overlay = div()
            .relative()
            .w(w.viewport_size().width)
            .h(w.viewport_size().height)
            .font_family(metrics::FONT)
            .text_size(px(metrics::BODY))
            .line_height(px(16.))
            .text_color(rgb(theme.text));
        for depth in 0..bounds.len() {
            let mut panel = self.panel(depth, &bounds, &theme, w, cx);
            if self.placement != Placement::Picker && depth + 1 == bounds.len() {
                panel = panel
                    .track_focus(focus)
                    .on_key_down(cx.listener(|host, event, w, cx| {
                        Self::key(host, event, w, cx);
                    }));
            }
            overlay = overlay.child(panel);
        }
        deferred(anchored().position(Point::default()).child(overlay))
            .with_priority(2)
            .into_any_element()
    }
    fn panel<V: MenuHost<A>>(
        &self,
        depth: usize,
        bounds: &[Panel],
        theme: &MenuPalette,
        w: &Window,
        cx: &Context<V>,
    ) -> Stateful<Div> {
        let level = &self.levels[depth];
        let picker = self.placement == Placement::Picker;
        let layout = &bounds[depth];
        let b = layout.bounds;
        let name = if depth == 0 {
            self.name.clone()
        } else {
            let i = self.levels[depth - 1].selected.unwrap();
            self.rows(depth - 1)[i].label.clone()
        };
        let mut panel = div()
            .id(("obim-menu", depth))
            .role(if picker { Role::ListBox } else { Role::Menu })
            .aria_label(name)
            .absolute()
            .left(b.left())
            .top(b.top())
            .w(b.size.width)
            .h(b.size.height)
            .occlude()
            .bg(rgb(theme.paper))
            .border_1()
            .border_color(rgb(theme.line))
            .rounded(px(if picker { 10. } else { 8. }))
            .flex()
            .flex_col()
            .shadow(vec![
                BoxShadow::new(px(0.), px(4.), black().opacity(theme.shadow[0]))
                    .blur_radius(px(6.))
                    .spread_radius(px(-1.)),
                BoxShadow::new(px(0.), px(2.), black().opacity(theme.shadow[1]))
                    .blur_radius(px(4.))
                    .spread_radius(px(-2.)),
            ])
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation());
        // Keep only menu rows in the scroll handle. Their indices must match
        // the immutable command list for keyboard navigation and hit tests.
        let mut list = div()
            .id("menu-rows")
            .size_full()
            .p(px(PAD - 1.))
            .pr(px(PAD - 1. + layout.gutter))
            .track_scroll(&level.scroll)
            .overflow_y_scroll()
            .on_scroll(cx.listener(move |host, _, _, cx| {
                if let Some(menu) = host.active_menu() {
                    menu.pending = None;
                    menu.levels.truncate(depth + 1);
                    cx.notify();
                }
            }));
        if depth == 0 {
            let boxes = bounds.iter().map(|p| p.bounds).collect::<Vec<_>>();
            panel = panel.on_mouse_down_out(cx.listener(move |host, e: &MouseDownEvent, w, cx| {
                if boxes.iter().any(|b| b.contains(&e.position)) {
                    return;
                }
                host.finish_menu(None, w, cx);
                cx.notify();
                // A second context click can target a different row in
                // one gesture. Never send a confirming click through.
                if !picker && e.button == MouseButton::Left && !e.modifiers.control {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }));
        }
        let width = zoom::base(b.size.width) - layout.gutter;
        let viewport = zoom::base(w.viewport_size().width);
        let narrow = viewport <= 760.;
        let constrained =
            !picker && zoom::base(b.size.width) >= MAX_WIDTH.min(viewport - 2. * EDGE) - 0.5;
        for (i, row) in self.rows(depth).iter().enumerate() {
            let clipped = constrained && row.width(w) > width + 0.5;
            if matches!(row.kind, Kind::Separator) {
                list = list.child(
                    div()
                        .h(px(RULE))
                        .py(px(4.))
                        .child(div().h(px(1.)).bg(rgb(theme.line))),
                );
            } else if matches!(row.kind, Kind::Message) && picker {
                list = list.child(picker::empty(row, theme, width));
            } else if matches!(row.kind, Kind::Heading | Kind::Message) {
                list = list.child(
                    div()
                        .id(("menu-heading", i))
                        .role(Role::Label)
                        .aria_label(row.label.clone())
                        .when(clipped, |el| {
                            let text = row.label.clone();
                            el.tooltip(hint(text, theme.paper, theme.line, theme.text))
                        })
                        .h(px(row.height(picker)))
                        .flex()
                        .items_center()
                        .px(px(8.))
                        .when(matches!(row.kind, Kind::Heading), |label| {
                            label
                                .text_size(px(metrics::DETAIL))
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .text_color(rgb(theme.muted))
                        .child(div().truncate().child(row.label.clone())),
                );
            } else {
                let layout = RowLayout { clipped, narrow };
                list = list.child(self.row(depth, i, row, theme, layout, cx));
            }
        }
        panel
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(list)
                    .when(layout.gutter > 0., |frame| {
                        frame.child(VerticalScrollbar::scroll(
                            ("menu-scrollbar", depth),
                            &level.scroll,
                            theme.dark,
                        ))
                    }),
            )
            .when(layout.footer > 0., |panel| {
                panel.child(picker::footer(
                    zoom::base(b.size.width),
                    self.picker_hint,
                    theme,
                ))
            })
    }

    fn row<V: MenuHost<A>>(
        &self,
        depth: usize,
        i: usize,
        row: &MenuItem<A>,
        theme: &MenuPalette,
        layout: RowLayout,
        cx: &Context<V>,
    ) -> Stateful<Div> {
        let picker = self.placement == Placement::Picker;
        let compact = layout.clipped && (row.shortcut.is_some() || row.compact_label.is_some());
        let selected = self.levels[depth].selected == Some(i);
        let child = matches!(row.kind, Kind::Submenu(_));
        let expanded = selected && depth + 1 < self.levels.len();
        let active = selected && !expanded;
        let checked = row.marked();
        let role = match row.mark {
            Some(Mark::Radio(_)) => Role::MenuItemRadio,
            Some(Mark::Check(_)) => Role::MenuItemCheckBox,
            None if picker => Role::ListBoxOption,
            None => Role::MenuItem,
        };
        let disabled = row.disabled;
        let danger = row.danger;
        let ink = if danger { theme.danger } else { theme.muted };
        let mut icon = div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(if picker { 20. } else { 16. }))
            .flex_shrink_0()
            .text_color(rgb(ink));
        if checked && !row.trailing_check() {
            icon = icon.child(mask(icons::CHECK, theme.text).size(px(16.)));
        } else if let Some(data) = row.icon {
            icon = icon.child(mask(data, ink).size(px(16.)));
        } else if let Some(glyph) = row.glyph {
            use icons::Direction;
            let direction = match glyph {
                "→" => Some(Direction::Right),
                "←" => Some(Direction::Left),
                "↑" => Some(Direction::Up),
                "↓" => Some(Direction::Down),
                _ => None,
            };
            icon = if let Some(direction) = direction {
                icon.child(direction.arrow(ink, px(metrics::ICON)))
            } else {
                icon.child(glyph)
            };
        }
        let title = if compact {
            row.compact_label.map(SharedString::from)
        } else {
            None
        }
        .unwrap_or_else(|| row.label.clone());
        let mut item = div()
            .id(("menu-row", i))
            .role(role)
            .aria_label(row.suggestion.as_ref().map_or_else(
                || row.full_label(),
                |(format, _)| SharedString::from(format!("{}, {format}", row.full_label())),
            ))
            .aria_selected(active)
            .when(active, |el| el.aria_active_descendant())
            .when(child, |el| el.aria_expanded(expanded))
            .when(row.mark.is_some(), |el| {
                el.aria_toggled(if checked {
                    Toggled::True
                } else {
                    Toggled::False
                })
            })
            .a11y_synthetic_children(move |builder| {
                if disabled {
                    builder.parent_node().set_disabled();
                }
                if child {
                    builder.parent_node().set_has_popup(HasPopup::Menu);
                }
            })
            .h(px(row.height(picker)))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .rounded(px(if picker { 8. } else { 6. }))
            .overflow_hidden()
            .when(layout.clipped, |el| {
                let text = row.shortcut.as_ref().map_or_else(
                    || row.full_label(),
                    |keys| SharedString::from(format!("{}   {keys}", row.full_label())),
                );
                el.tooltip(hint(text, theme.paper, theme.line, theme.text))
            })
            .when(danger, |el| el.text_color(rgb(theme.danger)))
            .when(disabled, |el| el.opacity(0.5))
            .when(selected, |el| {
                el.bg(rgb(if danger {
                    theme.danger_hover
                } else {
                    theme.hover
                }))
            })
            .child(icon)
            .child(if picker {
                picker::copy(row, &self.picker_query, theme)
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(title))
                    .when_some(row.detail.clone(), |el, detail| {
                        el.child(
                            div()
                                .truncate()
                                .text_size(px(metrics::DETAIL))
                                .line_height(px(16.))
                                .text_color(rgb(theme.muted))
                                .child(detail),
                        )
                    })
            })
            .when(picker && !layout.narrow, |el| {
                el.when_some(
                    row.suggestion.as_ref().and_then(|(_, kind)| *kind),
                    |el, kind| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(metrics::DETAIL))
                                .text_color(rgb(theme.muted))
                                .child(kind),
                        )
                    },
                )
            })
            .when(row.trailing_check(), |el| {
                el.child(mask(icons::CHECK, theme.muted).size(px(14.)))
            })
            .when_some(row.color, |el, color| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .size(px(12.))
                        .rounded_full()
                        .bg(rgb(color))
                        .border_1()
                        .border_color(rgb(theme.line).opacity(0.6)),
                )
            })
            .when_some(row.shortcut.clone(), |el, label| {
                let el = el.aria_keyshortcuts(label.clone());
                if compact {
                    return el;
                }
                el.child(keycap(label, theme).ml(px(12.)))
            })
            .when(child, |el| {
                el.child(icons::Direction::Right.chevron(theme.muted, px(14.)))
            })
            .on_mouse_move(cx.listener(move |host, _, _, cx| Self::pointer(host, depth, i, cx)));
        if !disabled {
            item = item.cursor_pointer().on_click(cx.listener(
                move |host, event: &ClickEvent, w, cx| {
                    cx.stop_propagation();
                    // Control-click is a secondary gesture, even on a menu row.
                    if event.modifiers().control {
                        return;
                    }
                    let Some(menu) = host.active_menu() else {
                        return;
                    };
                    menu.pending = None;
                    if depth < menu.levels.len() {
                        let outcome = menu.activate(depth, i, false);
                        Self::apply(host, outcome, w, cx);
                    }
                },
            ));
        }
        item
    }
}

#[cfg(test)]
mod tests {
    use super::{EDGE, GUTTER, MenuItem, OVERLAP, Panel, Placement, place};
    use gpui::{Bounds, Point, point, px, size};

    #[test]
    fn rows_fit_their_accessories_and_keep_marked_file_icons() {
        let row = || MenuItem::action("Atlas", 1);
        assert_eq!(row().height(false), 28.);
        assert_eq!(row().shortcut("⌘A").height(false), 32.);
        assert_eq!(row().detail("A/Atlas.md").height(false), 44.);
        assert_eq!(row().detail("A").height(true), 58.);
        assert_eq!(MenuItem::<usize>::message("No matches").height(true), 154.);
        assert!(!row().radio(true).trailing_check());
        assert!(
            !row()
                .icon(super::icons::FILE_TEXT)
                .checked(false)
                .trailing_check()
        );
        assert!(
            row()
                .icon(super::icons::FILE_TEXT)
                .checked(true)
                .trailing_check()
        );
    }

    #[test]
    fn child_menu_follows_the_scrolled_button_and_clears_the_scrollbar() {
        super::zoom::reset();
        let parent = Panel {
            bounds: Bounds::new(point(px(50.), px(20.)), size(px(140.), px(100.))),
            gutter: GUTTER,
            footer: 0.,
        };
        let trigger = parent.trigger(108., -px(80.), 28.);
        assert_eq!(trigger.origin, point(px(55.), px(53.)));
        assert_eq!(trigger.right(), px(173.));
        let child = place(
            size(px(620.), px(380.)),
            trigger.origin,
            Placement::Pointer,
            160.,
            110.,
            Some(trigger),
        );
        assert_eq!(child.origin, point(px(171.), px(53.)));
    }

    #[test]
    fn clamp_to_each_viewport_edge_even_for_oversized_panels() {
        for (width, height) in [(640., 400.), (130., 200.), (16., 8.)] {
            let viewport = size(px(width), px(height));
            for (x, y) in [(-90., -40.), (0., 0.), (500., 380.), (640., 409.)] {
                let b = place(
                    viewport,
                    point(px(x), px(y)),
                    Placement::Pointer,
                    320.,
                    460.,
                    None,
                );
                let safe = if width < 18. { px(0.) } else { px(8.) };
                assert!(b.left() >= safe && b.top() >= safe);
                assert!(b.right() <= viewport.width - safe && b.bottom() <= viewport.height - safe);
            }
        }
    }

    #[test]
    fn align_dropdown_and_place_children_by_available_space() {
        let v = size(px(800.), px(480.));
        let p = point(px(770.), px(25.));
        let root = place(v, p, Placement::End, 210., 320., None);
        assert_eq!(root.right(), p.x);
        let y = point(px(0.), px(444.));
        let child = place(v, y, Placement::Pointer, 164., 170., Some(root));
        assert_eq!(child.right(), root.left() + px(OVERLAP));
        assert_eq!(child.bottom(), v.height - px(EDGE));
        let left = place(v, Point::default(), Placement::Pointer, 210., 320., None);
        let right = place(v, p, Placement::Pointer, 164., 170., Some(left));
        assert_eq!(right.left(), left.right() - px(OVERLAP));
        assert_eq!(right.top(), p.y);
    }

    #[test]
    fn picker_shows_complete_results_before_its_keyboard_hints() {
        super::zoom::reset();
        let row = || MenuItem::action("Atlas", 1).detail("Maps");
        let entries = [row(), row(), row(), row(), row()];
        let viewport = size(px(344.), px(466.));
        let short = super::picker::dimensions(viewport, px(294.), &entries[..4], 242.);
        assert_eq!(short, (320., 242., 0.));
        let long = super::picker::dimensions(viewport, px(294.), &entries, 300.);
        assert_eq!(long, (320., 3. * 58. + 10. + 37., 37.));
        let tall = super::picker::dimensions(size(px(680.), px(860.)), px(20.), &entries, 300.);
        assert_eq!(tall, (480., 4. * 58. + 10. + 37., 37.));
    }

    #[test]
    fn picker_moves_above_insertion_point_when_necessary() {
        let viewport = size(px(450.), px(300.));
        let anchor = point(px(200.), px(270.));
        let b = place(viewport, anchor, Placement::Picker, 332., 180., None);
        assert_eq!(b.bottom(), anchor.y - px(32.));
    }

    #[test]
    fn placement_scales_with_workspace_zoom_and_clamps_in_actual_pixels() {
        use super::zoom;
        zoom::reset();
        zoom::set(1.5);
        let actual = |value: f32| zoom::px(value);
        let viewport = size(actual(800.), actual(480.));
        let origin = point(actual(770.), actual(25.));
        let root = place(viewport, origin, Placement::End, 210., 320., None);
        assert_eq!(root.right(), origin.x);
        assert!((f32::from(root.left()) - 840.).abs() < 0.01);
        assert!((f32::from(root.top()) - 37.5).abs() < 0.01);
        assert!((f32::from(root.size.width) - 315.).abs() < 0.01);
        assert!((f32::from(root.size.height) - 480.).abs() < 0.01);
        let child = place(
            viewport,
            point(actual(0.), actual(444.)),
            Placement::Pointer,
            164.,
            170.,
            Some(root),
        );
        assert_eq!(child.right(), root.left() + actual(OVERLAP));
        assert_eq!(child.bottom(), viewport.height - actual(EDGE));

        for (width, height) in [(640., 400.), (130., 200.), (16., 8.)] {
            let viewport = size(actual(width), actual(height));
            for (x, y) in [(-90., -40.), (0., 0.), (500., 380.), (640., 409.)] {
                let b = place(
                    viewport,
                    point(actual(x), actual(y)),
                    Placement::Pointer,
                    320.,
                    460.,
                    None,
                );
                let safe = if width < 18. { actual(0.) } else { actual(8.) };
                assert!(b.left() >= safe && b.top() >= safe);
                assert!(b.right() <= viewport.width - safe && b.bottom() <= viewport.height - safe);
                assert!(b.left() >= px(0.) && b.right() <= viewport.width);
            }
        }
        zoom::reset();
    }
}
