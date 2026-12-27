//! Quick edits live inside the Properties widget. The property name always
//! retains its source jump, including when a custom value cannot be edited.
use super::*;

impl AppView {
    pub(in crate::standalone) fn inspector_input_focused(&self, w: &Window, cx: &App) -> bool {
        self.details
            .draft(Site::Inspector)
            .is_some_and(|d| d.field.read(cx).has_focus(w))
    }

    pub(in crate::standalone) fn edit_inspector_property(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_inspector_value(key, None, w, cx);
    }

    pub(super) fn step_inspector_field(
        &mut self,
        backwards: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = self.inspector.adjacent_property(backwards).filter(|key| {
            self.field(key, cx).is_none_or(|f| match *key {
                "tags" => model::inspector_tags(&f.value).is_some(),
                "status" => matches!(f.value, Value::Text(_)),
                _ => false,
            })
        });
        if let Some(key) = next {
            self.edit_inspector_property(key, w, cx);
        } else if self.finish_field(w, cx) {
            // Leaving the last field restores row navigation. Never loop
            // focus in the two editors or create a missing key on blank Tab.
            w.focus(&self.inspector.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn edit_inspector_value(
        &mut self,
        key: &str,
        index: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.properties_visible() || !matches!(key, "tags" | "status") {
            return;
        }
        if let Some(d) = self.quick_draft(key)
            && matches!(&d.control, Control::Value { index: current, .. } if *current == index)
        {
            // Clicking the same value again must not discard the typed text.
            w.focus(&d.field.focus_handle(cx), cx);
            return;
        }
        // Committing a preceding edit can change the list. Never redirect a
        // click to another token that now occupies the old index.
        let expected = index.and_then(|i| self.list_item(Site::Inspector, key, i, cx).cloned());
        if self.finish_field(w, cx)
            && index.is_none_or(|i| {
                expected.is_some()
                    && self.list_item(Site::Inspector, key, i, cx) == expected.as_ref()
            })
            && self.select_inspector_property(key, w, cx)
        {
            self.start_value(Site::Inspector, key, index, String::new(), w, cx);
        }
    }

    pub(in crate::standalone) fn inspector_property_name(
        &self,
        key: &str,
        width: f32,
        p: Palette,
    ) -> Div {
        let label = match key {
            "tags" => "Tags",
            "status" => "Status",
            other => other,
        };
        let name_width = if self.explorer.current.is_some() {
            (width * 0.27).clamp(68., 96.)
        } else {
            (width * 0.245).clamp(50., 84.)
        };
        div()
            .w(px(name_width))
            .flex_shrink_0()
            .h(px(metrics::FIELD))
            .flex()
            .items_center()
            .text_color(rgb(p.label))
            .child(div().min_w_0().flex_1().truncate().child(label.to_owned()))
    }

    fn missing_property_action(
        &self,
        key: &'static str,
        selected: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let target = self.target(Site::Inspector, cx);
        let label = if key == "tags" {
            "Add tag"
        } else {
            "Set status"
        };
        ui::Button::Ghost
            .control(key, label, p)
            .aria_keyshortcuts("Enter Space")
            .h(px(metrics::FIELD + 4.))
            .w_full()
            .justify_between()
            .px(px(7.))
            .pr(px(14.))
            .text_color(rgb(p.label))
            .when(selected, |el| {
                el.aria_active_descendant().bg(rgb(p.selected))
            })
            .child(div().min_w_0().truncate().child(label))
            .child(mask(icons::PLUS, p.label).size(px(14.)).flex_shrink_0())
            .on_any_mouse_down(|_, w, _| w.prevent_default())
            .on_click(cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                if app.check_field(target, cx).is_ok() {
                    app.edit_inspector_property(key, w, cx);
                }
            }))
    }

    fn quick_draft(&self, key: &str) -> Option<&Draft> {
        self.details
            .draft(Site::Inspector)
            .filter(|d| matches!(&d.control, Control::Value { key: name, .. } if name == key))
    }

    pub(super) fn inspector_editor(
        &self,
        d: &Draft,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        ui::column()
            .id(("inspector-property-edit", d.field.entity_id().as_u64()))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .on_any_mouse_down(|_, w, _| w.prevent_default())
            .on_click(|_, _, cx| cx.stop_propagation())
            .capture_key_down(cx.listener(Self::property_key))
            .child(ui::row().w_full().child(self.input_box(d, p, cx)))
            .when_some(self.details.error(Site::Inspector), |el, msg| {
                el.child(ui::error_message("field-error", msg, p).pt(px(3.)))
            })
    }

    pub(in crate::standalone) fn inspector_property(
        &self,
        key: &str,
        value: &str,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let cell = ui::row()
            .flex_1()
            .gap(px(4.))
            .min_h(px(metrics::FIELD))
            .on_any_mouse_down(|_, w, _| w.prevent_default());
        let editable = !self.editor.read(cx).input.session.is_read_only();
        let draft = self.quick_draft(key);
        if let Some(field) = self.field(key, cx) {
            match (key, &field.value) {
                ("status", Value::Text(s)) if editable => {
                    if let Some(d) = draft {
                        return cell.child(self.inspector_editor(d, p, cx));
                    }
                    let target = self.target(Site::Inspector, cx);
                    return cell.child(
                        ui::Button::Ghost
                            .control("edit-status", "Edit status", p)
                            .aria_description(s.clone())
                            .aria_keyshortcuts("Space")
                            .w_full()
                            .h_auto()
                            .min_h(px(metrics::FIELD))
                            .py(px(4.))
                            .px(px(7.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .when(s.is_empty(), |el| el.text_color(rgb(p.label)))
                                    .child(if s.is_empty() {
                                        "Set status".to_owned()
                                    } else {
                                        s.clone()
                                    }),
                            )
                            .child(mask(icons::PENCIL, p.label).size(px(12.)).flex_shrink_0())
                            .on_click(cx.listener(move |app, _, w, cx| {
                                cx.stop_propagation();
                                if app.check_field(target, cx).is_ok() {
                                    app.edit_inspector_property("status", w, cx);
                                }
                            })),
                    );
                }
                ("tags", value) if editable && let Some(items) = model::inspector_tags(value) => {
                    return cell.child(self.item_cells(Site::Inspector, key, items, p, cx));
                }
                (_, Value::List(items)) if !items.is_empty() => {
                    return cell
                        .flex_wrap()
                        .children(items.iter().enumerate().map(|(i, item)| {
                            div()
                                .id(("property-list-value", i))
                                .tooltip(tip(item.clone(), p))
                                .max_w_full()
                                .min_w_0()
                                .py(px(2.))
                                .child(item.clone())
                        }));
                }
                _ => {}
            }
        }
        cell.child(
            div()
                .min_w_0()
                .flex_1()
                .pl(px(7.))
                .child(if value.is_empty() {
                    "Empty".into()
                } else {
                    value.to_owned()
                }),
        )
    }

    pub(in crate::standalone) fn inspector_missing_property(
        &self,
        key: &'static str,
        selected: bool,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        match self.quick_draft(key) {
            Some(d) => self.property_input_row(key, d, width, p, cx),
            None => self.missing_property_action(key, selected, p, cx),
        }
    }

    fn property_input_row(
        &self,
        key: &str,
        d: &Draft,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        row()
            .id("new-property-row")
            .px(px(7.))
            .py(px(2.))
            .items_start()
            .child(self.inspector_property_name(key, width, p))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.inspector_editor(d, p, cx)),
            )
    }

    // Only the shortest splits need a separate strip. In full-height panels
    // missing properties live in the same scrolling list as saved values.
    pub(in crate::standalone) fn inspector_property_tools(
        &self,
        additions: &[&'static str],
        selected: Option<&str>,
        available: f32,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> (Option<Stateful<Div>>, bool) {
        if self.editor.read(cx).input.session.is_read_only() {
            return (None, false);
        }
        let editing = self.details.draft(Site::Inspector);
        let tools = ui::column()
            .id("inspector-property-tools")
            .flex_shrink_0()
            .max_h(px(available))
            .overflow_y_scroll()
            .px(px(6.));
        if available < 2. * (metrics::FIELD + 4.) + 8. {
            if let Some(d) = editing
                && let Control::Value { key, .. } = &d.control
            {
                return (
                    Some(tools.child(self.property_input_row(key, d, width, p, cx))),
                    true,
                );
            }
            if additions.len() == 2
                && self
                    .editor
                    .read(cx)
                    .properties()
                    .is_some_and(|v| v.fields.is_empty())
            {
                let actions = ui::row()
                    .w_full()
                    .gap(px(4.))
                    .children(additions.iter().map(|&key| {
                        self.missing_property_action(key, selected == Some(key), p, cx)
                            .w_auto()
                            .flex_1()
                            .flex_shrink(1.)
                            .pr(px(7.))
                            .gap(px(2.))
                    }));
                return (Some(tools.child(actions)), true);
            }
        }
        let error = self
            .details
            .error(Site::Inspector)
            .filter(|_| editing.is_none());
        (
            error.map(|msg| tools.child(ui::error_message("field-error", msg, p))),
            false,
        )
    }
}
