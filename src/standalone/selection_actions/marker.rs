//! Measure after the virtual list lays out its selected rows. The bracket stays
//! in the available page gutter and never extends into the scrollbar.
use super::*;
use accesskit::Role;
use ui::{Palette, column, icons, mask, metrics, row, tip};

const QUOTE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" stroke="black" fill="none" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M6.5 8H2V3.5h4.5V8c0 3-1.5 4-3 4.5M14 8H9.5V3.5H14V8c0 3-1.5 4-3 4.5"/></svg>"#;
const EQUATION: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" stroke="black" fill="none" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><path d="M12.5 4V2.5H3l5 5.5-5 5.5h9.5V12"/></svg>"#;
const NUMBERED: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" stroke="black" fill="none" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"><path d="M7 4h8M7 8h8M7 12h8M1.5 3l1.5-1v4M1 10.5c0-2 3.5-2 3 .1-.2 1-2 1.8-3 3.4h3.5"/></svg>"#;

const BULLETS: &[u8]=br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" stroke="black" stroke-width="1.5" stroke-linecap="round"><path d="M6 4h8M6 8h8M6 12h8M2 4h.3M2 8h.3M2 12h.3"/></svg>"#;

fn presentation(action: Action) -> (&'static str, &'static [u8]) {
    match action {
        Action::NewTask => ("New task from selection…", icons::TASK),
        Action::Extract => ("Extract selection to note…", icons::FILE_PLUS),
        Action::Checklist => ("Format as list…", icons::LIST_CHECK),
        Action::NumberedList => ("Format as list…", NUMBERED),
        Action::BulletList => ("Format as list…", BULLETS),
        Action::InlineMath => ("Format as inline math…", EQUATION),
        Action::Quote => ("Format as a quotation", QUOTE),
        Action::Link => ("Insert link", icons::LINK),
        Action::Equation => ("Format as an equation", EQUATION),
    }
}

pub(super) fn bounds(editor: &PlainTextEditor, count: usize) -> Option<Bounds<Pixels>> {
    let space = editor.selection_margin(px(if count == 1 { 44. } else { 74. }))?;
    let available = space.size.width - px(metrics::SCROLLBAR_WIDTH);
    let width = (available - px(3.)).min(px(40.));
    if width < px(20.) || space.size.height < px(20.) * count {
        return None;
    }
    let gap = ((available - width) / 2.).min(px(4.));
    Some(Bounds::new(
        point(space.left() + gap, space.top()),
        size(width, space.size.height),
    ))
}

impl AppView {
    pub(in crate::standalone) fn selection_marker(
        &self,
        id: EntityId,
        p: Palette,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let offer = self.selection_actions.as_ref()?;
        if offer.prepared.actions.is_empty() || id != offer.target.editor {
            return None;
        }
        let editor = self.editor.clone();
        let paper = rgb(p.document().paper);
        let ink = p.accent;
        let buttons = offer
            .prepared
            .actions
            .iter()
            .map(|&action| {
                let target = offer.target.clone();
                let (label, icon) = presentation(action);
                let button = row()
                    .id(("selection-suggestion", action as usize))
                    .role(Role::Button)
                    .aria_label(label)
                    .tooltip(tip(label, p))
                    .cursor_pointer()
                    .block_mouse_except_scroll()
                    .justify_center()
                    .bg(paper.blend(rgb(ink).alpha(0.13)))
                    .hover(move |el| el.bg(paper.blend(rgb(ink).alpha(0.24))))
                    .active(|el| el.opacity(0.8))
                    .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.apply_selection_action(&target, action, w, cx)
                    }));
                (button, icon)
            })
            .collect::<Vec<_>>();
        Some(
            canvas(
                move |_, w, cx| {
                    let rect = bounds(editor.read(cx), buttons.len())?;
                    let width = rect.size.width;
                    let side = px(metrics::CONTROL)
                        .min(width - px(5.))
                        .min(rect.size.height / buttons.len() as f32 - px(4.));
                    let panel = column()
                        .items_center()
                        .p(px(2.))
                        .gap(px(3.))
                        .bg(paper)
                        .rounded(side * 0.4)
                        .children(buttons.into_iter().map(|(button, icon)| {
                            button
                                .size(side)
                                .rounded(side * 0.31)
                                .child(mask(icon, ink).size(side * 0.62))
                        }));
                    let mut marker = row()
                        .relative()
                        .justify_center()
                        .w(width)
                        .h(rect.size.height)
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .w(width / 2.)
                                .h_full()
                                .border_t_1()
                                .border_r_1()
                                .border_b_1()
                                .rounded_r(px(6.))
                                .border_color(rgb(ink).alpha(0.55)),
                        )
                        .child(panel)
                        .into_any_element();
                    marker.prepaint_as_root(
                        rect.origin,
                        rect.size.map(AvailableSpace::Definite),
                        w,
                        cx,
                    );
                    Some(marker)
                },
                |_, marker, w, cx| {
                    if let Some(mut marker) = marker {
                        marker.paint(w, cx);
                    }
                },
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }
}
