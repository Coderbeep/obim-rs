use super::*;
use accesskit::Role;
use obim_native_editor::ui::*;

const CHOICES: [Choice; 4] = [Choice::Later, Choice::Copy, Choice::Disk, Choice::Keep];

impl Review {
    fn step(&mut self, forward: bool, cx: &mut App) {
        let n = self.hunks.len();
        if n > 1 {
            self.show((self.current + if forward { 1 } else { n - 1 }) % n, cx);
        }
    }

    fn cycle(&mut self, back: bool, w: &mut Window, cx: &mut App) {
        let at = self
            .editors
            .iter()
            .position(|e| {
                let e = e.read(cx);
                e.has_focus(w) || e.find_has_focus(w, cx)
            })
            .or_else(|| {
                CHOICES
                    .iter()
                    .position(|&c| Some(c) == self.selected)
                    .map(|i| i + 2)
            });
        let n = 2 + CHOICES.len();
        let next = if back {
            (at.unwrap_or(0) + n - 1) % n
        } else {
            at.map_or(0, |i| (i + 1) % n)
        };
        if let Some(editor) = self.editors.get(next) {
            self.selected = None;
            editor.update(cx, |editor, cx| editor.focus(w, cx));
        } else {
            self.selected = Some(CHOICES[next - 2]);
            w.focus(&self.focus, cx);
        }
    }

    fn pane(&self, index: usize, p: Palette, short: bool) -> Stateful<Div> {
        let editor = &self.editors[index];
        let title = ["Your edits", "Version on disk"][index];
        let mut row = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .h(px(if short { 22. } else { 34. }))
            .px(px(if short { 7. } else { 12. }))
            .gap(px(7.))
            .border_b_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.panel))
            .child(
                div()
                    .size(px(7.))
                    .rounded_full()
                    .bg(rgb([p.accent, p.archive][index])),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            );
        if let Some(hint) = &self.hunks[self.current][index].hint {
            row = row.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(hint.clone()),
            );
        }
        menus::review_keys(div(), editor)
            .id(("review-side", index))
            .role(Role::Group)
            .aria_label(title)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.page))
            .child(row)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(editor.clone()),
            )
    }
}

impl AppView {
    fn review_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.external.review.as_mut() else {
            return;
        };
        if r.waiting {
            cx.stop_propagation();
            return;
        }
        let k = &event.keystroke;
        if r.editors.iter().any(|e| e.read(cx).context_menu_open(cx)) {
            return;
        }
        let focused = r.focus.is_focused(w);
        match k.key.as_str() {
            "escape" if !r.editors.iter().any(|e| e.read(cx).find_has_focus(w, cx)) => {
                self.resolve_review(Choice::Later, w, cx)
            }
            "tab" => r.cycle(k.modifiers.shift, w, cx),
            "left" | "right" if focused && !k.modifiers.platform => r.step(k.key == "right", cx),
            "enter" | "space" if focused => {
                if let Some(choice) = r.selected {
                    self.resolve_review(choice, w, cx)
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(in crate::standalone) fn review_layer(
        &self,
        body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(r) = &self.external.review else {
            return body;
        };
        let viewport = w.viewport_size();
        let width = zoom::base(viewport.width);
        let height = zoom::base(viewport.height);
        let narrow = width < 610.;
        let short = height < 400.;
        let small = narrow || short;
        let outside = if small { 6. } else { 24. };
        let gap = if small { 6. } else { 14. };
        let title = if r.updated {
            "File changed again"
        } else if narrow {
            "Review changes"
        } else {
            "Review external changes"
        };
        let arrow = |forward: bool| {
            let (id, label) = if forward {
                ("review-next", "Next change  →")
            } else {
                ("review-prev", "Previous change  ←")
            };
            arrow_button(
                id,
                label,
                forward,
                !r.waiting,
                p,
                cx.listener(move |app, _, _, cx| {
                    if let Some(r) = app.external.review.as_mut().filter(|r| !r.waiting) {
                        r.step(forward, cx);
                        cx.notify();
                    }
                }),
            )
            .size(px(26.))
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(if small { 4. } else { 10. }))
            .flex_shrink_0()
            .h(px(if short { 26. } else { 32. }))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(if narrow { 14. } else { 16. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(if r.updated { p.error } else { p.text }))
                    .child(title),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(p.muted))
                    .child(r.file.name()),
            )
            .when(r.hunks.len() > 1, |el| {
                el.child(arrow(false))
                    .child(div().text_color(rgb(p.muted)).child(format!(
                        "{} / {}",
                        r.current + 1,
                        r.hunks.len()
                    )))
                    .child(arrow(true))
            });
        let mut footer = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(if narrow { 4. } else { 8. }));
        for choice in CHOICES {
            let (id, label, compact, hint) = match choice {
                Choice::Later => (
                    "review-later",
                    "Decide later",
                    "Later",
                    "Keep both versions for now  Esc",
                ),
                Choice::Copy => (
                    "review-copy",
                    "Save a copy",
                    "Save copy",
                    "Save your edits beside the original and reload the original",
                ),
                Choice::Disk => (
                    "review-disk",
                    "Use disk version…",
                    "Use disk…",
                    "Discard your edits and reload every pane",
                ),
                Choice::Keep => (
                    "review-keep",
                    "Keep my edits…",
                    "Keep mine…",
                    "Replace the reviewed file with your edits",
                ),
            };
            let selected = r.selected == Some(choice) && r.focus.is_focused(w);
            if choice == Choice::Copy {
                footer = footer.child(div().flex_1());
            }
            footer = footer.child(
                Button::Outline
                    .action(
                        id,
                        label,
                        !r.waiting,
                        p,
                        cx.listener(move |app, _, w, cx| app.resolve_review(choice, w, cx)),
                    )
                    .tooltip(tip(hint, p))
                    .h(px(if small { 26. } else { 31. }))
                    .px(px(if narrow { 5. } else { 12. }))
                    .border_color(rgb(if selected {
                        p.accent
                    } else if choice == Choice::Later {
                        p.panel
                    } else {
                        p.line
                    }))
                    .bg(rgb(if selected {
                        p.fill
                    } else if choice == Choice::Later {
                        p.panel
                    } else {
                        p.page
                    }))
                    .child(if narrow { compact } else { label }),
            );
        }
        let card = dialog("review", "Review external changes", p)
            .track_focus(&r.focus)
            .capture_key_down(cx.listener(Self::review_key))
            .w(px((width - outside * 2.).min(1040.)))
            .h(px((height - outside * 2.).min(720.)))
            .p(px(if small { 8. } else { 18. }))
            .gap(px(gap))
            .text_size(px(if narrow {
                metrics::DETAIL
            } else {
                metrics::BODY
            }))
            .child(header)
            .child(
                div()
                    .flex()
                    .when(narrow && !short, |el| el.flex_col())
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .gap(px(gap))
                    .child(r.pane(0, p, short))
                    .child(r.pane(1, p, short)),
            )
            .child(footer);
        body.child(backdrop().justify_center().child(card))
    }
}
