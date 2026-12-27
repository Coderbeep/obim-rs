//! In scoped Quick Open the field replaces file-type tabs. A virtual
//! list lets long tag sets stay usable without widening the dialog.
use super::*;
use crate::standalone::explorer::search::NoteScope;

pub(super) fn chip(
    scope: &NoteScope,
    owner: EntityId,
    width: f32,
    height: f32,
    p: Palette,
    cx: &Context<AppView>,
) -> Div {
    let current = scope.label(scope.current);
    let label = format!("{} · {current}", scope.title());
    let button = Button::Ghost
        .control("property-filter", format!("Filter notes by {label}"), p)
        .min_w_0()
        .flex_shrink(1.)
        .px(px(7.))
        .h(px(height))
        .gap(px(5.))
        .aria_keyshortcuts("Tab")
        .aria_expanded(scope.selected.is_some())
        .tooltip(tip(format!("{label}\nChange filter   Tab"), p))
        .child(
            mask(
                if scope.days() {
                    icons::CALENDAR_FRAME
                } else {
                    icons::TAG
                },
                p.label,
            )
            .size(px(14.))
            .flex_shrink_0(),
        )
        .child(div().min_w_0().truncate().child(label))
        .child(icons::Direction::Down.chevron(p.label, px(13.)))
        .on_any_mouse_down(|_, w, _| w.prevent_default())
        .on_click(cx.listener(move |app, _, w, cx| {
            app.toggle_scope_options(owner, w, cx);
        }));
    let chip = row()
        .relative()
        .min_w_0()
        .child(scope.anchor.measure())
        .max_w(px(if width < 420. {
            (width - 24.).max(0.)
        } else {
            width * 0.46
        }))
        .rounded(px(metrics::SMALL_RADIUS))
        .bg(rgb(p.selected))
        .text_size(px(metrics::BODY))
        .child(button)
        .child(
            icon_button("remove-property-filter", "Remove filter", icons::CLOSE, p)
                .size(px(height))
                .flex_shrink_0()
                .on_any_mouse_down(|_, w, _| w.prevent_default())
                .on_click(cx.listener(move |app, _, w, cx| {
                    app.apply_scope_option(owner, None, w, cx);
                })),
        );

    let Some(selected) = scope.selected else {
        return chip;
    };
    let count = scope.count() + 1;
    let host = cx.entity();
    let items = uniform_list("filter-property-values", count, move |range, _, cx| {
        host.update(cx, |app, cx| {
            let Some(scope) = app
                .explorer
                .picker
                .as_ref()
                .filter(|picker| picker.field.entity_id() == owner)
                .and_then(|picker| picker.scope.as_ref())
            else {
                return Vec::new();
            };
            let current = scope.current;
            range
                .map(|i| {
                    let clear = i == count - 1;
                    let label = if clear {
                        "Remove filter".to_owned()
                    } else {
                        scope.label(i)
                    };
                    let checked = current == i;
                    row()
                        .id(("filter-property-option", i))
                        .role(Role::ListBoxOption)
                        .w_full()
                        .aria_label(label.clone())
                        .aria_selected(checked)
                        .h(px(metrics::CONTROL))
                        .px(px(7.))
                        .gap(px(7.))
                        .rounded(px(metrics::SMALL_RADIUS))
                        .cursor_pointer()
                        .tooltip(tip(label.clone(), p))
                        .when(i == selected, |r| {
                            r.aria_active_descendant().bg(rgb(p.selected))
                        })
                        .when(i != selected, |r| r.hover(move |r| r.bg(rgb(p.hover))))
                        .when(clear, |r| r.text_color(rgb(p.label)))
                        .child(div().min_w_0().flex_1().truncate().child(label))
                        .when(checked, |r| {
                            r.child(mask(icons::CHECK, p.text).size(px(14.)))
                        })
                        .when(clear, |r| {
                            r.child(mask(icons::CLOSE, p.label).size(px(14.)))
                        })
                        .on_any_mouse_down(|_, w, _| w.prevent_default())
                        .on_click(cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            app.apply_scope_option(owner, Some(i), w, cx);
                        }))
                })
                .collect()
        })
    })
    .track_scroll(&scope.scroll)
    .size_full();
    let anchor = scope.anchor.clone();
    let card = popover(p)
        .id("property-value-options")
        .role(Role::ListBox)
        .aria_label(format!("Filter {}", scope.title()))
        .p(px(4.))
        .on_mouse_down_out(cx.listener(move |app, event: &MouseDownEvent, w, cx| {
            if !anchor.get().contains(&event.position) {
                app.toggle_scope_options(owner, w, cx);
                w.prevent_default();
                cx.stop_propagation();
            }
        }))
        .child(
            div()
                .relative()
                .size_full()
                .child(items)
                .child(VerticalScrollbar::uniform(
                    "property-values-scroll",
                    &scope.scroll,
                    p.dark(),
                )),
        );
    let height = px(10. + metrics::CONTROL * count.min(7) as f32);
    chip.child(deferred(suggestions(scope.anchor.clone(), card, height, px(70.))).with_priority(2))
}

pub(super) fn pages(
    owner: EntityId,
    previous: bool,
    next: bool,
    p: Palette,
    cx: &Context<AppView>,
) -> Div {
    use icons::Direction;
    let page = |forward: bool| {
        let (id, name, key, icon, enabled) = if forward {
            (
                "next-notes",
                "Next page of notes",
                "PageDown",
                Direction::Right,
                next,
            )
        } else {
            (
                "previous-notes",
                "Previous page of notes",
                "PageUp",
                Direction::Left,
                previous,
            )
        };
        Button::Ghost
            .action(
                id,
                name,
                enabled,
                p,
                cx.listener(move |app, _, w, cx| app.browse_scope(owner, forward, w, cx)),
            )
            .size(px(metrics::CONTROL))
            .px_0()
            .aria_keyshortcuts(key)
            .tooltip(tip(format!("{name}   {key}"), p))
            .on_any_mouse_down(|_, w, _| w.prevent_default())
            .child(icon.chevron(p.label, px(14.)))
    };
    row().flex_shrink_0().child(page(false)).child(page(true))
}
