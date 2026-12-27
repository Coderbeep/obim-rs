use super::*;
use accesskit::Role;
use obim_native_editor::ui::context_menu::ContextMenuExt;

pub(super) const ROW_HEIGHT: f32 = 32.;
const FIELD_GAP: f32 = 5.;

pub(super) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: Palette,
) -> Stateful<Div> {
    ui::Button::Ghost
        .text(id, label, p)
        .flex_shrink(1.)
        .rounded(px(metrics::SMALL_RADIUS))
        .px(px(7.))
        .h_auto()
        .py(px(4.))
        .truncate()
}

// The input and its error must stay together when the header scrolls.
// Keep a single scroll child per field so row indices stay stable.
fn with_error(line: impl IntoElement, message: Option<&'static str>, p: Palette) -> AnyElement {
    let Some(message) = message else {
        return line.into_any_element();
    };
    ui::column()
        .flex_shrink_0()
        .w_full()
        .child(line)
        .child(ui::error_message("field-error", message, p).px(px(6.)))
        .into_any_element()
}

pub(super) fn row() -> Div {
    ui::row().flex_shrink_0().gap(px(FIELD_GAP)).w_full()
}
pub(super) fn pill(p: Palette) -> Div {
    ui::row()
        .gap(px(4.))
        .rounded(px(6.))
        .text_size(px(metrics::DETAIL))
        .line_height(px(17.))
        .bg(rgb(p.hover))
        .text_color(rgb(p.text))
        .px(px(7.))
        .py(px(2.))
}
fn field_mask(key: &str, ty: FieldType) -> &'static [u8] {
    match (key, ty) {
        ("tags", _) => icons::TAG,
        ("task-priority", _) => icons::FLAG,
        ("task-due", _) | (_, FieldType::Date | FieldType::DateTime) => icons::CALENDAR,
        (_, FieldType::Boolean) => icons::CHECKBOX,
        (_, FieldType::Number) => icons::HASH,
        (_, FieldType::List) => icons::LIST_UNORDERED,
        (_, FieldType::Unsupported) => icons::CODE,
        (_, FieldType::Text) => icons::PARAGRAPH,
    }
}

pub(super) fn field_icon(key: &str, ty: FieldType, p: Palette) -> Svg {
    mask(field_mask(key, ty), p.muted)
}

pub(super) fn field_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: Palette,
) -> Stateful<Div> {
    let label = label.into();
    ui::Button::Ghost
        .control(id, label.clone(), p)
        .tooltip(tip(label, p))
        .size(px(metrics::COMPACT))
        .px_0()
        .rounded(px(metrics::SMALL_RADIUS))
}

// Saved fields and both stages of creation use the same columns. Only
// the contents of a cell should change when it gains or loses focus.
struct PropertyRow {
    line: Div,
    name: Div,
    value: Div,
    stacked: bool,
    value_width: f32,
}

fn property_row(column: f32) -> PropertyRow {
    let stacked = column <= 352.;
    let name_width = (column * 0.27).clamp(128., 176.) + 6.;
    let gap = 12.;
    let indent = if column > 256. { 30. } else { 6. };
    PropertyRow {
        line: row()
            .items_start()
            .gap(px(gap))
            .when(stacked, |el| el.flex_col().gap_0().pb(px(4.)))
            .min_h(px(ROW_HEIGHT))
            .rounded(px(metrics::CONTROL_RADIUS)),
        name: row().gap_0().when(!stacked, |el| el.w(px(name_width))),
        value: row()
            .min_h(px(ROW_HEIGHT))
            .when(!stacked, |el| el.w_auto().flex_1().flex_shrink(1.))
            .when(stacked, |el| el.pl(px(indent)))
            .when(column < 152., |el| el.flex_wrap()),
        stacked,
        value_width: column - if stacked { indent } else { name_width + gap },
    }
}

// Reserve space for the calendar and both actions even when they are
// hidden, keeping the trigger in place when editing starts or ends.
fn date_width(len: usize, available: f32) -> Pixels {
    let preferred: f32 = match len {
        10 => 95.,
        11..=19 => 175.,
        _ => 245.,
    };
    let buttons = metrics::CONTROL + 2. * metrics::COMPACT + 3. * FIELD_GAP;
    px(preferred.min((available - buttons).max(60.)))
}

pub(super) fn type_button(id: &'static str, help: String, p: Palette) -> Stateful<Div> {
    field_button(id, help, p)
        .relative()
        .size(px(ROW_HEIGHT))
        .rounded(px(8.))
}

pub(super) fn type_cell(trigger: Stateful<Div>) -> Div {
    div().relative().flex_shrink_0().ml(px(-2.)).child(trigger)
}

fn name_button(id: &'static str, key: &str, p: Palette) -> Stateful<Div> {
    button(id, key.to_owned(), p)
        .justify_start()
        .py(px(5.))
        .font_weight(FontWeight::MEDIUM)
        .flex_1()
        .min_w_0()
        .text_color(rgb(p.label))
}

fn summary(
    fields: &[&Property],
    warnings_only: bool,
    tags: &[&str],
    column: f32,
    p: Palette,
) -> Div {
    let mut line = row().w_auto().flex_shrink(1.).overflow_hidden();
    let warnings: Vec<_> = fields
        .iter()
        .filter_map(|f| model::warning(f).map(|w| format!("{} ({w})", f.key)))
        .collect();
    if let Some(message) = warnings.first() {
        let n = warnings.len() - 1;
        line = line.child(
            pill(p)
                .id("details-warnings")
                .tooltip(tip(warnings.join("\n"), p))
                .text_color(rgb(p.error))
                .child(div().truncate().child(if n == 0 {
                    message.clone()
                } else {
                    format!("{message} +{n}")
                })),
        );
    }
    if warnings_only {
        return line;
    }
    if let Some(v) = fields.iter().find_map(|f| match (&*f.key, &f.value) {
        ("status" | "task-status", Value::Text(s)) if !s.trim().is_empty() => Some(s),
        _ => None,
    }) {
        line = line.child(
            div()
                .id("details-summary-status")
                .tooltip(tip(v.clone(), p))
                .min_w_0()
                .truncate()
                .text_color(rgb(p.text))
                .child(v.clone()),
        );
    }
    if !tags.is_empty() {
        // Keep the summary to one row, even for long lists in a split pane.
        let visible = tags.len().min((column / 88.).floor() as usize);
        line = line.children(tags[..visible].iter().map(|&tag| {
            pill(p)
                .bg(rgb(p.fill))
                .child(div().min_w_0().truncate().child(tag.to_owned()))
        }));
        if visible < tags.len() {
            line = line.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(metrics::DETAIL))
                    .child(format!("+{}", tags.len() - visible)),
            );
        }
    }
    line
}

impl AppView {
    pub(in crate::standalone) fn note_details(
        &self,
        id: EntityId,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let editor = self.tab_editor(id).read(cx);
        if self.chrome.focused() || editor.mode() != EditorMode::Markdown {
            return None;
        }
        let parsed = editor.properties()?;
        let source = editor.frontmatter_source();
        let active = id == self.editor.entity_id();
        let empty = matches!(parsed.status, Status::None);
        let editable = empty || parsed.status.hidden_envelope().is_some();
        let fields: Vec<_> = model::header_fields(&parsed.fields).collect();
        let expanded = editable && active && self.details.expanded && !source;
        let show_yaml =
            source || (expanded && !empty) || (!editable && parsed.status.envelope().is_some());
        // A 64 px pane still fits two accessible buttons on the header.
        let start = PlainTextEditor::markdown_page_inset(width);
        let end = PlainTextEditor::markdown_end_inset(width);
        let column = (width - start - end).max(0.);
        let gutter = end - start;
        let compact = column < if show_yaml { 194. } else { 128. };
        let focus = self
            .details
            .focus
            .as_ref()
            .filter(|_| active && !source && editable);
        let cursor = focus
            .filter(|f| f.is_focused(w))
            .map(|_| self.details.cursor);
        let mut pane = ui::body(p)
            .id(("note-details", id.as_u64()))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .max_h(w.viewport_size().height * 0.46)
            .overflow_y_scroll()
            .bg(rgb(p.document().paper))
            // The disclosure has 6px of padding. Align its 14px icon box
            // with the title and the first character of the document.
            .pl(px((start - 6.).max(0.)))
            .pr(px(if compact { 4. } else { end - gutter - 6. }))
            .py(px(2.))
            .when(active, |e| e.track_scroll(&self.details.scroll))
            .when_some(focus, |e, handle| e.track_focus(handle))
            // Let child inputs take focus, but keep the focusable header
            // from blurring a draft before a row button handles its click.
            .when(active && self.details.draft.is_some(), |e| {
                e.on_any_mouse_down(|_, w, _| w.prevent_default())
            })
            .capture_key_down(cx.listener(Self::property_key));
        let mut header = row()
            .h(px(ROW_HEIGHT))
            .when(expanded, |el| el.mb(px(4.)))
            .text_color(rgb(p.muted))
            .when(width < 86., |header| header.gap(px(2.)));
        if !editable {
            let message = match parsed.status {
                Status::Invalid { envelope: None } => "Note properties are incomplete or too large",
                Status::Invalid { .. } => "Fix the note properties in YAML",
                _ => "Edit custom properties in YAML",
            };
            header = header.child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(matches!(parsed.status, Status::Invalid { .. }), |r| {
                        r.text_color(rgb(p.error))
                    })
                    .child(message),
            );
        } else if !source {
            let add = fields.is_empty();
            let warnings_only = expanded || (active && self.properties_visible());
            let tags = match fields.iter().find(|f| f.key == "tags").map(|f| &f.value) {
                Some(Value::List(items)) if !warnings_only && !compact => items
                    .iter()
                    .map(String::as_str)
                    .filter(|tag| !tag.trim().is_empty())
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            };
            let title = match (add, expanded) {
                (true, false) => "Add properties",
                (true, true) => "Hide properties",
                _ => "Properties",
            };
            header = header.child(
                ui::Button::Ghost
                    .control(
                        "details-toggle",
                        if expanded {
                            "Hide note properties"
                        } else {
                            "Show note properties"
                        },
                        p,
                    )
                    .aria_expanded(expanded)
                    .flex_1()
                    .min_w_0()
                    .justify_start()
                    .max_w_full()
                    .gap(px(4.))
                    .font_weight(FontWeight::MEDIUM)
                    .px(px(6.))
                    .when(expanded, |e| e.text_color(rgb(p.text)))
                    .when(cursor == Some(0), |e| {
                        e.bg(rgb(p.hover)).text_color(rgb(p.text))
                    })
                    .when(tags.is_empty(), |el| {
                        el.child(if add && !expanded {
                            mask(icons::PLUS, p.muted).size(px(14.))
                        } else {
                            icons::Direction::disclosure(expanded).chevron(p.muted, px(14.))
                        })
                        .when(compact, |el| el.tooltip(tip(title, p)))
                        .when(!compact, |el| el.child(div().flex_shrink_0().child(title)))
                    })
                    .when(!tags.is_empty(), |el| {
                        el.tooltip(tip(format!("Show note properties\n{}", tags.join(", ")), p))
                    })
                    .when(!add && !compact, |row| {
                        row.child(summary(&fields, warnings_only, &tags, column, p))
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if id == app.editor.entity_id() {
                            app.toggle_details(false, w, cx);
                        }
                    })),
            );
        } else if !compact {
            header = header
                .child(mask(icons::CODE, p.muted).size(px(14.)))
                .child("Properties");
        }
        if show_yaml {
            let title = if source {
                "Done editing YAML"
            } else {
                "Edit YAML"
            };
            let yaml = field_button("details-yaml", title, p)
                .h(px(metrics::CONTROL))
                .gap(px(6.))
                .text_size(px(metrics::DETAIL))
                .font_weight(FontWeight::MEDIUM)
                .when(!compact, |el| el.w_auto().px(px(6.)))
                .child(
                    mask(
                        if compact && source {
                            icons::CHECK
                        } else {
                            icons::CODE
                        },
                        p.muted,
                    )
                    .size(px(14.)),
                )
                .when(!compact, |el| {
                    el.child(if source { "Done" } else { "Edit YAML" })
                });
            header = header
                .when(!editable || source, |el| el.child(div().flex_1()))
                .child(yaml.on_click(cx.listener(move |app, _, w, cx| {
                    if id != app.editor.entity_id() {
                        return;
                    }
                    app.set_details_yaml(!source, w, cx);
                })));
        }
        let clock = self.details.draft(Site::Header).and_then(Draft::time_input);
        let message = self
            .details
            .error(Site::Header)
            .filter(|_| active && !source && clock.is_none());
        let error_at = if expanded {
            self.details.cursor.min(fields.len() + 1)
        } else {
            0
        };
        let error = |pos| message.filter(|_| pos == error_at);
        pane = pane.child(with_error(header, error(0), p));
        if expanded {
            for (i, field) in fields.iter().enumerate() {
                let pos = i + 1;
                let line = self.detail_row(field, pos, cursor == Some(pos), column, p, cx);
                pane = pane.child(with_error(line, error(pos), p));
            }
            let pos = fields.len() + 1;
            let add = if let Some(d) = self
                .details
                .draft(Site::Header)
                .filter(|d| d.control.row().is_none())
            {
                self.adding_row(d, column, p, cx)
            } else {
                let add = field_button("details-add", "Add field", p)
                    .group("add-field")
                    .h(px(metrics::CONTROL))
                    .w_auto()
                    .px(px(6.))
                    .gap(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(
                        mask(icons::PLUS, p.muted)
                            .group_hover("add-field", move |el| el.text_color(rgb(p.text))),
                    )
                    .when(width >= 126., |el| el.child("Add field"));
                row().min_h(px(ROW_HEIGHT)).child(
                    add.text_color(rgb(p.muted))
                        .when(cursor == Some(pos), |r| {
                            r.bg(rgb(p.fill)).text_color(rgb(p.text))
                        })
                        .on_click(cx.listener(|app, _, w, cx| app.edit_property(None, w, cx))),
                )
            };
            pane = pane.child(with_error(add, error(pos), p));
        }
        Some(
            div()
                .relative()
                .w_full()
                .flex_shrink_0()
                // Keep the nested Details track clear of the document track.
                .pr(px(gutter))
                .child(pane)
                .when(active, |host| {
                    host.child(ui::VerticalScrollbar::scroll(
                        "details-scrollbar",
                        &self.details.scroll,
                        p.dark(),
                    ))
                }),
        )
    }

    fn detail_row(
        &self,
        field: &Property,
        pos: usize,
        focused: bool,
        column: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let key = field.key.clone();
        let ty = kind(&field.value);
        let draft = self
            .details
            .draft(Site::Header)
            .filter(|d| d.control.row() == Some(&key));
        let menu = self.details.menu.as_ref().filter(|m| m.key == key);
        let layout = property_row(column);
        let highlight = focused || draft.is_some() || menu.is_some();
        let line = layout
            .line
            .id(("property-row", pos))
            .group("property-row")
            .when(focused && menu.is_none(), |r| r.bg(rgb(p.hover)));
        let name = key.clone();
        let context_name = key.clone();
        let action = type_button(
            "property-type",
            format!("Field options for {key}   ⇧F10\n{}", model::type_label(ty)),
            p,
        )
        .aria_keyshortcuts("Shift+F10")
        .aria_expanded(menu.is_some())
        .when(highlight, |el| el.bg(rgb(p.hover)))
        .group_hover("property-row", move |el| el.bg(rgb(p.hover)))
        .child(
            mask(
                field_mask(&key, ty),
                if highlight { p.text } else { p.label },
            )
            .group_hover("property-row", move |el| el.text_color(rgb(p.text))),
        )
        .on_context_menu(cx.listener(move |app, _, w, cx| app.field_menu(&context_name, w, cx)))
        .on_click(cx.listener(move |app, _, w, cx| app.field_menu(&name, w, cx)));
        let mut left = layout.name.child(type_cell(action).when_some(menu, |r, m| {
            let trigger = ui::HitBox::default();
            r.child(trigger.measure())
                .child(self.type_menu(m, trigger, layout.stacked, p, cx))
        }));
        if let Some(d) = draft.filter(|d| matches!(d.control, Control::Name { .. })) {
            left = left.child(self.input_box(d, p, cx));
        } else {
            let name = key.clone();
            left = left.child(
                name_button("property-name", &key, p)
                    .tooltip(tip(format!("Rename {key}"), p))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.finish_field(w, cx) {
                            app.start_name(Some(&name), w, cx);
                        }
                    })),
            );
        }
        let date_width = match &field.value {
            Value::Date(raw) if model::warning(field).is_none() => {
                Some(date_width(raw.len(), layout.value_width))
            }
            _ => None,
        };
        let mut value = layout.value;
        if let Value::List(items) = &field.value
            && required(&key).is_none_or(|t| t == ty)
        {
            value = value.child(self.item_cells(Site::Header, &key, items, p, cx));
        } else if let Some(d) = draft.filter(|d| matches!(d.control, Control::Value { .. })) {
            value = value
                .child(
                    self.input_box(d, p, cx)
                        .when_some(date_width, |el, width| el.flex_initial().w(width)),
                )
                .children(self.calendar_button(d, p, cx));
        } else {
            let label = format!("Edit {key}");
            let mut cell = if let Value::Boolean(checked) = &field.value {
                ui::checkbox_row("property-value", label, *checked, p)
                    .px(px(7.))
                    .flex_none()
            } else {
                let value = self.scalar_text(field, cx);
                ui::Button::Ghost
                    .control("property-value", label, p)
                    .flex_1()
                    .justify_start()
                    .px(px(7.))
                    .gap(px(6.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .when(value.is_empty(), |e| e.text_color(rgb(p.muted)))
                            .child(if value.is_empty() {
                                "Empty".into()
                            } else {
                                value.clone()
                            }),
                    )
                    .tooltip(tip(value, p))
                    .when(key == "task-priority", |e| {
                        e.child(mask(icons::CHEVRON, p.muted).size(px(11.)))
                    })
            }
            .h_auto()
            .min_h(px(metrics::CONTROL));
            if let Some(message) = model::warning(field) {
                cell = cell.child(
                    div()
                        .text_size(px(metrics::DETAIL))
                        .truncate()
                        .text_color(rgb(p.error))
                        .child(message),
                );
            }
            let date = if let (Value::Date(raw), Some(width)) = (&field.value, date_width) {
                cell = cell.flex_initial().w(width);
                Some(self.date_trigger(&key, raw, p, cx))
            } else {
                None
            };
            value = value
                .child(cell.on_click(
                    cx.listener(move |app, _, w, cx| app.edit_property(Some(&key), w, cx)),
                ))
                .children(date);
        }
        if let Some(d) = draft.filter(|d| !d.control.inline_actions()) {
            value = value
                .child(self.accept_button(d, p, cx))
                .child(self.cancel_button(d, p, cx));
        }
        line.child(left).child(value)
    }

    pub(super) fn accept_button(&self, d: &Draft, p: Palette, cx: &Context<Self>) -> Stateful<Div> {
        let label = match &d.control {
            Control::Value {
                key, index: None, ..
            } if key == "tags" => "Add tag",
            Control::Value { key, .. } if key == "tags" => "Save tag",
            Control::Value { key, .. } if key == "status" => "Save status",
            Control::Value {
                ty: FieldType::List,
                index: None,
                ..
            } => "Add item",
            Control::Value { .. } => "Save value",
            Control::Name { .. } => "Save name",
        };
        field_button("accept-field", label, p)
            .aria_keyshortcuts("Enter")
            .child(mask(icons::CHECK, p.accent).size(px(14.)))
            .on_click(d.apply_control(cx))
    }

    pub(super) fn cancel_button(&self, d: &Draft, p: Palette, cx: &Context<Self>) -> Stateful<Div> {
        let site = d.target.site;
        field_button("cancel-field", "Cancel", p)
            .aria_keyshortcuts("Escape")
            .child(mask(icons::CLOSE, p.label).size(px(13.)))
            .on_click(d.listener(cx, move |app, _, w, cx| match site {
                Site::Header => app.cancel_header_field(w, cx),
                Site::Inspector => app.leave_details(w, cx),
            }))
    }

    fn adding_row(&self, d: &Draft, column: f32, p: Palette, cx: &Context<Self>) -> Div {
        let layout = property_row(column);
        let mut line = layout.line;
        let name = layout.name.child(self.creation_types(d, p, cx));
        let value = layout.value;
        let (name, value) = match &d.control {
            Control::Name { resume, .. } => {
                let key = d.field.read(cx).input.text();
                let ty = d.name_kind(key.trim());
                let label = match ty {
                    FieldType::Boolean => "Create checkbox",
                    FieldType::Date | FieldType::DateTime => "Choose date",
                    FieldType::List if key.trim() == "tags" => "Tag",
                    FieldType::List => "First item",
                    _ => "Value",
                };
                let preview = resume.as_ref().filter(|(old, _)| *old == ty);
                let next =
                    ui::Button::Ghost
                        .control("new-field-value", label, p)
                        .aria_keyshortcuts("Enter Tab")
                        .flex_1()
                        .min_w_0()
                        .justify_start()
                        .h_full()
                        .px(px(6.))
                        .text_color(rgb(if preview.is_some() { p.text } else { p.muted }))
                        .child(div().min_w_0().truncate().child(
                            preview.map_or_else(|| label.to_owned(), |(_, text)| text.clone()),
                        ))
                        .on_click(d.apply_control(cx));
                // Keep both cells clickable when the value sits below the name.
                let input = if layout.stacked {
                    line = line.relative().child(d.anchor.measure_input());
                    self.input_control(d, p, cx)
                } else {
                    self.input_box(d, p, cx)
                };
                let preview = ui::field_frame(p, false, false)
                    .flex_1()
                    .pr(px(2.))
                    .child(next)
                    .child(self.cancel_button(d, p, cx));
                (name.child(input), value.child(preview))
            }
            Control::Value { key, .. } => {
                let back = name_button("new-field-name", key, p)
                    .aria_label("Edit field name")
                    .aria_keyshortcuts("Shift+Tab")
                    .tooltip(tip(format!("Edit {key}   ⇧Tab"), p))
                    .on_click(d.listener(cx, |app, _, w, cx| app.edit_new_name(w, cx)));
                let input = self
                    .input_box(d, p, cx)
                    .when(d.calendar_button.is_some(), |el| {
                        el.flex_initial()
                            .w(date_width(d.original.len(), layout.value_width))
                    });
                let value = value
                    .child(input)
                    .children(self.calendar_button(d, p, cx))
                    .when(!d.control.inline_actions(), |el| {
                        el.when(!d.control.priority() && d.calendar.is_none(), |el| {
                            el.child(self.accept_button(d, p, cx))
                        })
                        .child(self.cancel_button(d, p, cx))
                    });
                (name.child(back), value)
            }
        };
        line.child(name).child(value)
    }

    /// One token for the header and the inspector. Clicking the word edits
    /// that occurrence. The separate remove control never submits a draft.
    fn property_token(
        &self,
        site: Site,
        key: &str,
        index: usize,
        item: &str,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let target = self.target(site, cx);
        let name = key.to_owned();
        let remove = name.clone();
        let bounds = ui::HitBox::default();
        pill(p)
            .id(("property-token", index))
            .max_w_full()
            .min_w_0()
            .h(px(metrics::COMPACT))
            .p_0()
            .gap_0()
            .bg(rgb(p.fill))
            .child(
                div()
                    .id(("edit-item", index))
                    .relative()
                    .role(Role::Button)
                    .aria_label(format!("Edit {item}"))
                    .tooltip(tip(item.to_owned(), p))
                    .cursor_pointer()
                    .h_full()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .pl(px(7.))
                    .pr(px(2.))
                    .rounded(px(metrics::SMALL_RADIUS))
                    .hover(move |el| el.bg(rgb(p.selected)))
                    .child(div().relative().min_w_0().truncate().child(bounds.measure()).child(item.to_owned()))
                    .on_click(cx.listener(move |app, event: &ClickEvent, w, cx| {
                        cx.stop_propagation();
                        if app.check_field(target, cx).is_err() {
                            return;
                        }
                        match site {
                            Site::Header => app.edit_item(&name, Some(index), w, cx),
                            Site::Inspector => app.edit_inspector_value(&name, Some(index), w, cx),
                        }
                        if let Some(at) = event.mouse_position()
                            && let Some(d) = app.details.draft(site)
                            && matches!(&d.control, Control::Value { key, index: Some(i), .. } if key == &name && *i == index) {
                            let mut run = w.text_style().to_run(d.original.len());
                            run.font = font(metrics::FONT);
                            let line = w.text_system().shape_line(d.original.clone().into(), px(metrics::DETAIL), &[run], None);
                            let offset = line.closest_index_for_x(at.x - bounds.get().left());
                            d.field.update(cx, |e, cx| {
                                let _ = e.input.select(offset, false);
                                cx.notify();
                            });
                        }
                    })),
            )
            .child(
                field_button(("remove-item", index), format!("Remove {item}"), p)
                    .h_full()
                    .w(px(21.))
                    .child(mask(icons::CLOSE, p.label).size(px(10.)))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        cx.stop_propagation();
                        app.remove_item(target, &remove, index, w, cx)
                    })),
            )
    }

    pub(super) fn item_cells(
        &self,
        site: Site,
        key: &str,
        items: &[String],
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        if self.editor.read(cx).input.session.is_read_only() {
            return ui::row()
                .flex_1()
                .py(px(4.))
                .px(px(6.))
                .child(div().min_w_0().child(items.join(", ")));
        }
        let mut cells = ui::row()
            .flex_1()
            .flex_wrap()
            .gap(px(4.))
            .when(site == Site::Header, |el| {
                el.py(px((ROW_HEIGHT - metrics::FIELD) / 2.))
            });
        let edit = self.details.draft(site).and_then(|d| match &d.control {
            Control::Value {
                key: name, index, ..
            } if name == key => Some((*index, d)),
            _ => None,
        });
        let input = |d: &Draft| match site {
            Site::Header => self.input_box(d, p, cx).into_any_element(),
            Site::Inspector => self.inspector_editor(d, p, cx).into_any_element(),
        };
        let slot = || ui::row().max_w_full().flex_1();
        let editor = |d: &Draft| slot().min_w(px(106.)).child(input(d));
        for (index, item) in items.iter().enumerate() {
            if let Some((Some(i), d)) = edit
                && i == index
            {
                cells = cells.child(editor(d));
            } else {
                cells = cells.child(self.property_token(site, key, index, item, p, cx));
            }
        }
        // Use the rest of the line as one hit area. Only an open editor
        // requires room for a caret and both actions.
        if let Some((index, d)) = edit {
            return match index {
                None => cells.child(editor(d)),
                Some(_) => cells,
            };
        }
        let name = key.to_owned();
        let target = self.target(site, cx);
        let label = if key == "tags" { "Add tag" } else { "Add item" };
        let add = ui::Button::Ghost
            .control("add-item", label, p)
            .w_full()
            .h(px(metrics::FIELD))
            .justify_start()
            .px(px(7.))
            .text_color(rgb(p.label))
            .tooltip(tip(label, p))
            .child(mask(icons::PLUS, p.label).size(px(14.)).flex_shrink_0())
            .when(items.is_empty() && site == Site::Header, |el| {
                el.child(label)
            })
            .when(site == Site::Inspector, |el| el.aria_keyshortcuts("Space"))
            .on_click(cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                if app.check_field(target, cx).is_ok() {
                    match site {
                        Site::Header => app.edit_item(&name, None, w, cx),
                        Site::Inspector => app.edit_inspector_property("tags", w, cx),
                    }
                }
            }));
        cells.child(slot().min_w(px(metrics::FIELD)).child(add))
    }
}

#[cfg(test)]
mod tests {
    use super::{FieldType::*, field_mask, icons};

    #[test]
    fn details_use_field_symbols_independently_of_editor_formatting() {
        for (key, ty, expected) in [
            ("status", Text, icons::PARAGRAPH),
            ("task-project", Text, icons::PARAGRAPH),
            ("exposures", Number, icons::HASH),
            ("reviewed", Boolean, icons::CHECKBOX),
            ("locations", List, icons::LIST_UNORDERED),
            ("observed", Date, icons::CALENDAR),
            ("started", DateTime, icons::CALENDAR),
            ("task-due", Text, icons::CALENDAR),
            ("tags", List, icons::TAG),
            ("task-priority", Text, icons::FLAG),
            ("other", Unsupported, icons::CODE),
        ] {
            assert!(field_mask(key, ty) == expected, "{key}");
        }
        assert!(field_mask("", Text) != icons::TEXT);
    }
}
