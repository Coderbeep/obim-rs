use super::*;
use ui::ActionExt;

// Keep keyboard focus in the native text input. A deferred child can extend
// past the scrollable header and still follows its anchor when the pane moves.
pub(super) fn popup(content: impl IntoElement, p: Palette, width: f32) -> Div {
    place_panel(
        panel(content, p, width),
        metrics::CONTROL + metrics::POPOVER_GAP,
    )
}

fn panel(content: impl IntoElement, p: Palette, width: f32) -> Div {
    ui::popover(p)
        .w(px(width))
        .flex_shrink_0()
        .p(px(4.))
        .child(content)
}

fn place_panel(content: impl IntoElement, offset: f32) -> Div {
    div().absolute().left_0().top_0().child(
        deferred(
            anchored()
                .snap_to_window_with_margin(px(metrics::VIEWPORT_INSET))
                .offset(point(px(0.), px(offset)))
                .child(content),
        )
        .with_priority(2),
    )
}

/// The same labels and locked built-in types apply to a new field and to
/// the conversion menu. Only the latter can mutate an existing value.
fn type_items(
    key: &str,
    current: Option<FieldType>,
    selected: usize,
    draft: Option<&Draft>,
    p: Palette,
    cx: &Context<AppView>,
) -> Vec<Stateful<Div>> {
    model::TYPES
        .iter()
        .copied()
        .enumerate()
        .map(|(i, (ty, label))| {
            let locked = required(key).is_some_and(|r| r != ty);
            let unchanged = draft.is_none() && current == Some(ty);
            let enabled = !locked && !unchanged;
            let item = row()
                .id(("field-type", i))
                .role(accesskit::Role::MenuItemRadio)
                .aria_toggled(if current == Some(ty) {
                    accesskit::Toggled::True
                } else {
                    accesskit::Toggled::False
                })
                .aria_label(label)
                .h(px(metrics::CONTROL))
                .px(px(7.))
                .rounded(px(metrics::SMALL_RADIUS))
                .when(i == selected && !unchanged, |r| {
                    r.aria_active_descendant().bg(rgb(p.fill))
                })
                .child(field_icon("", ty, p))
                .child(div().flex_1().child(label))
                .when(current == Some(ty), |r| {
                    r.child(mask(icons::CHECK, p.text).size(px(13.)))
                });
            let item = if let Some(d) = draft {
                item.on_click_if(
                    enabled,
                    d.listener(cx, move |app, _, w, cx| {
                        app.choose_creation_type(ty, w, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
            } else {
                item.on_click_if(
                    enabled,
                    cx.listener(move |app, _, w, cx| app.change_type(ty, false, w, cx)),
                )
            };
            item.when(enabled, |r| r.hover(move |r| r.bg(rgb(p.hover))))
                .when(unchanged, |r| r.aria_description("Current type"))
                .when(locked, |r| {
                    r.aria_description(format!("Unavailable for {key}"))
                })
        })
        .collect()
}

impl AppView {
    fn keep_tag_order<E>(&mut self, _: &E, _: &mut Window, _: &mut Context<Self>) {
        if let Some(d) = &mut self.details.draft {
            d.tags.keep_order = true;
        }
    }

    pub(super) fn creation_types(&self, d: &Draft, p: Palette, cx: &Context<Self>) -> Div {
        let text;
        let (key, current) = match &d.control {
            Control::Name { .. } => {
                text = d.field.read(cx).input.text();
                (text.trim(), d.name_kind(text.trim()))
            }
            Control::Value { key, ty, .. } => (key.as_str(), *ty),
        };
        let label = model::type_label(current);
        let help = if required(key).is_some() {
            format!("{key} requires {label}")
        } else if matches!(d.control, Control::Name { .. }) {
            format!("{label}\nChoose field type (⌥↓)")
        } else {
            format!("{label}\nChoose field type")
        };
        let trigger = view::type_button("new-field-type", help, p)
            .aria_label(format!("Field type, {label}"))
            .aria_expanded(d.type_choice.is_some())
            .bg(rgb(if d.type_choice.is_some() {
                p.fill
            } else {
                p.hover
            }))
            .child(field_icon(key, current, p))
            .on_click(d.listener(cx, |app, _, w, cx| {
                app.edit_new_name(w, cx);
                if let Some(d) = &mut app.details.draft
                    && matches!(d.control, Control::Name { .. })
                    && !d.field.read(cx).input.held()
                {
                    d.toggle_type_choice(cx);
                    cx.notify();
                }
            }));
        let mut cell = view::type_cell(trigger);
        if let Some(selected) = d.type_choice {
            let bounds = ui::HitBox::default();
            cell = cell.child(bounds.measure());
            let menu = ui::column()
                .id("creation-types")
                .role(accesskit::Role::Menu)
                .aria_label("Choose field type")
                .gap(px(2.))
                .on_mouse_down_out(d.listener(cx, move |app, e: &MouseDownEvent, _, cx| {
                    if !bounds.get().contains(&e.position) {
                        app.details.draft.as_mut().unwrap().type_choice = None;
                        cx.notify();
                    }
                }))
                .children(type_items(key, Some(current), selected, Some(d), p, cx));
            cell = cell.child(place_panel(
                panel(menu, p, 192.),
                view::ROW_HEIGHT + metrics::POPOVER_GAP,
            ));
        }
        cell
    }

    pub(super) fn input_box(&self, d: &Draft, p: Palette, cx: &Context<Self>) -> Div {
        self.input_control(d, p, cx).child(d.anchor.measure_input())
    }

    pub(super) fn input_control(&self, d: &Draft, p: Palette, cx: &Context<Self>) -> Div {
        let count = d.matches.len();
        let show = !self.explorer.picker_open()
            && !self.chrome.sheet_open()
            && !self.details.field_menu_open(cx)
            && d.type_choice.is_none()
            && !d.dismissed
            && count != 0
            && d.field.read(cx).input.marked().is_none();
        let site = d.target.site;
        let inner = if d.control.priority() {
            // A real focus target without an editable text surface. Keyboard
            // input, paste and IME cannot invent a fourth priority.
            let priority = d.field.read(cx).input.text();
            row()
                .id("priority-choice")
                .role(accesskit::Role::ComboBox)
                .aria_label(format!("Task priority, {priority}"))
                .aria_expanded(show)
                .track_focus(&d.field.focus_handle(cx))
                .h_full()
                .cursor_pointer()
                .child(div().flex_1().min_w_0().truncate().child(priority))
                .child(mask(icons::CHEVRON, p.muted).size(px(12.)))
                .on_click(d.listener(cx, |app, _, _, cx| {
                    let draft = app.details.draft.as_mut().unwrap();
                    draft.dismissed = !draft.dismissed;
                    draft.filter(cx);
                    cx.notify();
                }))
                .into_any_element()
        } else {
            ui::field_content(d.field.clone())
                .id("property-text")
                .capture_any_mouse_down(d.listener(cx, |app, event: &MouseDownEvent, _, cx| {
                    if event.button != MouseButton::Left {
                        return;
                    }
                    let draft = app.details.draft.as_mut().unwrap();
                    draft.token_selected = false;
                    draft.type_choice = None;
                    if draft.dismissed {
                        draft.dismissed = false;
                        draft.filter(cx);
                        cx.notify();
                    }
                }))
                .into_any_element()
        };
        let invalid = self.details.error(site).is_some();
        let mut control = div().relative().flex_1().min_w_0().h(px(metrics::FIELD));
        if d.control.inline_actions() {
            // Reserve the same trailing space when a match comes or goes.
            // These buttons are part of the input, never a separate toolbar.
            // Keep the header's Cancel target at the trailing edge when
            // the value gains focus and the checkmark appears.
            let actions = ui::row()
                .when(site == Site::Header, |el| el.flex_row_reverse())
                .flex_shrink_0()
                .on_any_mouse_down(|_, w, _| w.prevent_default())
                .child(self.cancel_button(d, p, cx))
                .child(self.accept_button(d, p, cx));
            control = control.child(ui::inline_field(
                d.field.focus_handle(cx),
                invalid,
                p,
                inner,
                actions,
            ));
        } else {
            control = control.child(
                ui::field_frame(p, true, invalid)
                    .size_full()
                    .px(px(6.))
                    .overflow_hidden()
                    .child(inner),
            );
        }
        if show {
            let host = cx.entity();
            let id = d.field.entity_id();
            let list = uniform_list("property-options", count, move |range, _, cx| {
                host.update(cx, |app, cx| {
                    let Some(d) = app
                        .details
                        .draft(site)
                        .filter(|d| d.field.entity_id() == id)
                    else {
                        return vec![];
                    };
                    range
                        .filter_map(|i| {
                            let index = *d.matches.get(i)?;
                            let option = d.options.get(index)?;
                            let chosen = d.selected == Some(i);
                            let suggested = d.tags.ranked.contains(&index);
                            let text = option.key.clone();
                            let name = matches!(d.control, Control::Name { .. });
                            Some(
                                row()
                                    .id(("property-option", index))
                                    .role(accesskit::Role::ListBoxOption)
                                    .aria_label(text.clone())
                                    .aria_selected(chosen)
                                    .h(px(metrics::CONTROL))
                                    .px(px(7.))
                                    .rounded(px(metrics::SMALL_RADIUS))
                                    .cursor_pointer()
                                    .when(chosen, |r| {
                                        r.aria_active_descendant().bg(rgb(p.selected))
                                    })
                                    .when(!chosen, |r| r.hover(move |r| r.bg(rgb(p.hover))))
                                    .active(move |r| r.bg(rgb(p.fill)))
                                    .when(name, |r| {
                                        r.child(field_icon(&text, option.field_type, p))
                                    })
                                    .child(div().min_w_0().flex_1().truncate().child(text.clone()))
                                    .when(suggested, |r| {
                                        r.aria_description("Suggested for this note").child(
                                            ui::row()
                                                .flex_shrink_0()
                                                .gap(px(4.))
                                                .text_size(px(metrics::CAPTION))
                                                .text_color(rgb(p.accent))
                                                .child(mask(icons::TAG, p.accent).size(px(12.)))
                                                .when(d.anchor.get().size.width >= px(180.), |r| {
                                                    r.child("Suggested")
                                                }),
                                        )
                                    })
                                    .when(name, |r| {
                                        r.child(
                                            div()
                                                .text_size(px(metrics::CAPTION))
                                                .text_color(rgb(p.muted))
                                                .child(model::type_label(option.field_type)),
                                        )
                                    })
                                    .when(!name, |r| r.tooltip(tip(text.clone(), p)))
                                    .on_click(cx.listener(move |app, _, w, cx| {
                                        cx.stop_propagation();
                                        if app.details.draft(site).is_some_and(|d| {
                                            d.field.entity_id() == id
                                                && !d.dismissed
                                                && d.matches.get(i) == Some(&index)
                                                && d.options[index].key == text
                                        }) {
                                            app.accept_field(
                                                Accept::Enter,
                                                Some(text.clone()),
                                                w,
                                                cx,
                                            );
                                        }
                                    })),
                            )
                        })
                        .collect()
                })
            })
            .track_scroll(&d.scroll)
            .size_full();
            let panel = ui::popover(p).size_full().shadow_md().p(px(4.)).child(
                div()
                    .id("options-list")
                    .relative()
                    .role(accesskit::Role::ListBox)
                    .aria_label("Suggestions")
                    .min_h_0()
                    .flex_1()
                    .when(d.tags.watch_pointer(), |list| {
                        list.on_mouse_move(d.listener(cx, Self::keep_tag_order))
                            .capture_any_mouse_down(d.listener(cx, Self::keep_tag_order))
                    })
                    .child(list)
                    .child(ui::VerticalScrollbar::uniform(
                        "property-options-scrollbar",
                        &d.scroll,
                        p.dark(),
                    )),
            );
            let card = div()
                .id("property-suggestions")
                .child(d.fade.wrap(panel, id));
            let height = |n: usize| px(8. + metrics::CONTROL * n as f32) + gpui::px(2.);
            control = control.child(
                deferred(ui::suggestions(
                    d.anchor.clone(),
                    card,
                    height(count.min(6)),
                    height(1),
                ))
                .with_priority(2),
            );
        }
        control
    }

    pub(super) fn type_menu(
        &self,
        m: &Menu,
        trigger: ui::HitBox,
        compact: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let key = m.key.clone();
        let mut list = ui::column()
            .id("field-menu")
            .role(if matches!(m.action, FieldAction::Reset(_)) {
                accesskit::Role::AlertDialog
            } else {
                accesskit::Role::Menu
            })
            .aria_label(format!("Field options for {key}"))
            .gap(px(2.))
            .on_mouse_down_out(cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                // Let the trigger toggle on click. Closing here would make
                // the same click reopen the menu on mouse up.
                if !trigger.get().contains(&event.position) {
                    app.details.menu = None;
                    cx.notify();
                }
            }));
        if let FieldAction::Reset(ty) = m.action {
            let label = model::type_label(ty);
            list = list
                .child(
                    div()
                        .p(px(8.))
                        .child(format!("Changing {key} to {label} will reset its value.")),
                )
                .child(
                    row()
                        .justify_end()
                        .child(
                            ui::Button::Ghost
                                .text("cancel-reset", "Cancel", p)
                                .on_click(cx.listener(|app, _, w, cx| {
                                    app.focus_details(app.details.cursor, w, cx);
                                })),
                        )
                        .child(
                            ui::Button::Danger
                                .text("confirm-reset", "Reset value", p)
                                .on_click(cx.listener(move |app, _, w, cx| {
                                    app.change_type(ty, true, w, cx)
                                })),
                        ),
                );
            return popup(list, p, 248.);
        }
        let open = matches!(m.action, FieldAction::Choose(_));
        let button = |id: &'static str, label: &'static str| {
            row()
                .id(id)
                .role(accesskit::Role::MenuItem)
                .aria_label(label)
                .h(px(view::ROW_HEIGHT))
                .gap(px(8.))
                .px(px(8.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |el| el.bg(rgb(p.hover)))
        };
        let open_types = |app: &mut AppView, cx: &mut Context<AppView>| {
            if let Some(menu) = &mut app.details.menu
                && matches!(
                    menu.action,
                    FieldAction::Type | FieldAction::Find | FieldAction::Delete
                )
            {
                menu.open_types();
                cx.notify();
            }
        };
        if !open || !compact {
            let choose = button("show-field-types", "Field type")
                .aria_expanded(open)
                .when(m.action == FieldAction::Type || open, |el| {
                    el.aria_active_descendant()
                })
                .when(open, |el| el.bg(rgb(p.hover)))
                .child(field_icon(&key, m.current, p))
                .child(div().flex_1().child("Field type"))
                .child(icons::Direction::Right.chevron(p.muted, px(14.)))
                .when(!compact, |el| {
                    el.on_mouse_move(cx.listener(move |app, _, _, cx| open_types(app, cx)))
                })
                .on_click(cx.listener(move |app, _, _, cx| open_types(app, cx)));
            let delete = button("remove-field", "Delete field")
                .text_color(rgb(p.error))
                .when(m.action == FieldAction::Delete, |el| {
                    el.aria_active_descendant().bg(rgb(p.hover))
                })
                .child(mask(icons::TRASH, p.muted))
                .child("Delete field")
                .on_mouse_move(cx.listener(|app, _, _, cx| {
                    if let Some(menu) = &mut app.details.menu
                        && menu.action != FieldAction::Delete
                    {
                        menu.action = FieldAction::Delete;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(|app, _, w, cx| app.delete_field(w, cx)));
            let actions = ui::column()
                .child(choose)
                .when(m.find, |actions| {
                    let target = m.target;
                    let name = key.clone();
                    actions.child(
                        button("find-property", "Find notes")
                            .aria_description(format!("Find notes with {key} in this workspace"))
                            .aria_keyshortcuts("Alt+Enter")
                            .tooltip(tip(format!("Find notes with {key}   ⌥↩"), p))
                            .when(m.action == FieldAction::Find, |el| {
                                el.aria_active_descendant().bg(rgb(p.hover))
                            })
                            .child(mask(icons::SEARCH, p.muted))
                            .child("Find notes")
                            .on_mouse_move(cx.listener(|app, _, _, cx| {
                                if let Some(menu) = &mut app.details.menu
                                    && menu.find
                                    && menu.action != FieldAction::Find
                                {
                                    menu.action = FieldAction::Find;
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.find_from_field_menu(target, &name, w, cx);
                            })),
                    )
                })
                .child(div().h(px(1.)).bg(rgb(p.line)).my(px(4.)))
                .child(delete);
            list = list
                .flex_row()
                .items_start()
                .gap(px(4.))
                .child(panel(actions, p, 146.));
        }
        if let FieldAction::Choose(selected) = m.action {
            let types = ui::column()
                .id("field-type-choices")
                .role(accesskit::Role::Menu)
                .aria_label("Field type")
                .gap(px(2.))
                .when(compact, |el| {
                    el.child(
                        button("back-to-field-menu", "Back to field options")
                            .child(mask(icons::ARROW_LEFT, p.muted).size(px(14.)))
                            .child("Field type")
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(menu) = &mut app.details.menu {
                                    menu.action = FieldAction::Type;
                                    cx.notify();
                                }
                            })),
                    )
                })
                .children(type_items(&key, Some(m.current), selected, None, p, cx));
            list = list.child(panel(types, p, 176.));
        }
        place_panel(list, view::ROW_HEIGHT + metrics::POPOVER_GAP)
    }
}
