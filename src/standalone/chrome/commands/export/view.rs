//! The first page is a thumbnail of the real PDF painter. In narrow windows
//! the preview shares the options pane so both stay readable.
use super::{
    controls::{Field, ROWS, narrow},
    *,
};

fn column() -> Div {
    ui::column().min_h_0()
}

fn segments(
    field: Field,
    current: f64,
    enabled: bool,
    p: Palette,
    cx: &Context<AppView>,
) -> Stateful<Div> {
    ui::segments(("pdf-segments", field as usize), field.label(), p)
        .w_full()
        .h(px(31.))
        .p(px(2.))
        .children(field.choices().iter().enumerate().map(|(i, &choice)| {
            ui::segment_action(
                ("pdf-choice", i),
                choice,
                current == i as f64,
                enabled,
                p,
                cx.listener(move |app, _, w, cx| app.set_export_option(field, i as f64, w, cx)),
            )
            .flex_1()
            .h_full()
            .child(choice)
        }))
}

fn scale(dialog: &Dialog, enabled: bool, p: Palette, cx: &Context<AppView>) -> Div {
    let value = dialog.options.scale_percent;
    let fraction = relative((value as f32 - 50.) / 100.);
    let reset = Button::Ghost
        .action(
            "pdf-reset",
            "Reset",
            enabled,
            p,
            cx.listener(|app, _, w, cx| app.set_export_option(Field::Scale, 100., w, cx)),
        )
        .px(px(4.))
        .text_size(px(metrics::DETAIL))
        .tooltip(tip("Reset scale to 100%   R", p))
        .aria_keyshortcuts("R")
        // Reset also selects the scale row for subsequent arrow keys.
        .when(enabled && value == 100., |el| el.opacity(0.55))
        .child("Reset");
    #[cfg(feature = "markdown-check")]
    let reset = reset.relative().child(dialog.controls.reset.measure());
    row()
        .w_full()
        .gap(px(7.))
        .child(
            row()
                .id("pdf-scale")
                .role(Role::Slider)
                .aria_label("PDF content scale")
                .aria_numeric_value(value)
                .aria_min_numeric_value(50.)
                .aria_max_numeric_value(150.)
                .aria_numeric_value_step(5.)
                .aria_value(format!("{value:.0}%"))
                .flex_1()
                .h(px(metrics::FIELD))
                .mx(px(7.))
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(4.))
                        .bg(rgb(p.line))
                        .rounded_full()
                        .child(dialog.controls.bar.measure())
                        .child(div().h_full().w(fraction).rounded_full().bg(rgb(p.text)))
                        .child(
                            div()
                                .absolute()
                                .left(fraction)
                                .top(px(-5.))
                                .ml(px(-7.))
                                .size(px(14.))
                                .rounded_full()
                                .bg(rgb(p.page))
                                .border_1()
                                .border_color(rgb(p.ring))
                                .shadow_sm(),
                        ),
                )
                .when(enabled, |el| {
                    el.cursor_pointer().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, e: &MouseDownEvent, w, cx| {
                            app.scale_export(e.position.x, w, cx);
                            cx.stop_propagation();
                        }),
                    )
                })
                .when(!enabled, |el| {
                    el.opacity(0.45)
                        .a11y_synthetic_children(|b| b.parent_node().set_disabled())
                }),
        )
        .child(
            div()
                .w(px(37.))
                .text_right()
                .text_size(px(metrics::DETAIL))
                .when(!enabled, |el| el.opacity(0.45))
                .child(format!("{value:.0}%")),
        )
        .child(reset)
}

fn number(field: Field, value: f64, enabled: bool, p: Palette, cx: &Context<AppView>) -> Div {
    let step = |down: bool| {
        let title = if down { "Decrease" } else { "Increase" };
        let next = if down { value - 1. } else { value + 1. };
        Button::Ghost
            .action(
                if down { "pdf-less" } else { "pdf-more" },
                format!("{title} {}", field.label()),
                enabled,
                p,
                cx.listener(move |app, _, w, cx| app.set_export_option(field, next, w, cx)),
            )
            .px(px(0.))
            .w(px(28.))
            .h(px(26.))
            .child(if down { "−" } else { "+" })
    };
    row().justify_end().w_full().child(
        row()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.page))
            .h(px(31.))
            .px(px(2.))
            .gap(px(2.))
            .child(step(true))
            .child(
                row()
                    .id("pdf-number")
                    .w(px(61.))
                    .justify_center()
                    .role(Role::SpinButton)
                    .aria_label(field.label())
                    .aria_numeric_value(value)
                    .aria_numeric_value_step(1.)
                    .gap(px(4.))
                    .on_click_if(
                        enabled,
                        cx.listener(move |app, _, w, cx| {
                            app.set_export_option(field, value, w, cx)
                        }),
                    )
                    .child(format!("{value}"))
                    .child(muted("mm", p)),
            )
            .child(step(false)),
    )
}

fn include_title(on: bool, enabled: bool, p: Palette, cx: &Context<AppView>) -> Div {
    row().justify_end().w_full().child(
        switch("pdf-title", "Include note title", on, true, p).on_click_if(
            enabled,
            cx.listener(move |app, _, w, cx| {
                app.set_export_option(Field::Title, f64::from(!on), w, cx)
            }),
        ),
    )
}

fn options(
    dialog: &Dialog,
    idle: bool,
    width: f32,
    height: f32,
    p: Palette,
    cx: &Context<AppView>,
) -> Stateful<Div> {
    let mut form = column()
        .id("pdf-options")
        .w(px(width))
        .h_full()
        .overflow_y_scroll()
        .track_scroll(&dialog.controls.scroll);
    let stacked = width < 325.;
    let dense = height < 490.;
    for field in ROWS {
        let heading = match field {
            Field::Paper => Some("Page layout"),
            Field::Theme => Some("Appearance"),
            Field::Margin => Some("Spacing and content"),
            _ => None,
        };
        let value = field.value(dialog.options);
        let enabled = idle && field.enabled(dialog.options);
        let widget = match field {
            Field::Scale => scale(dialog, enabled, p, cx).into_any_element(),
            Field::Margin | Field::Gap => number(field, value, enabled, p, cx).into_any_element(),
            Field::Title => {
                include_title(dialog.options.include_title, enabled, p, cx).into_any_element()
            }
            _ => segments(field, value, enabled, p, cx).into_any_element(),
        };
        let selected = dialog.controls.row == Some(field);
        form = form.child(
            column()
                .flex_shrink_0()
                .gap(px(3.))
                .when_some(heading, |el, title| {
                    el.child(
                        div()
                            .mx(px(8.))
                            .when(field != Field::Paper, |el| {
                                el.mt(px(if dense { 5. } else { 9. }))
                                    .pt(px(if dense { 7. } else { 12. }))
                                    .border_t_1()
                                    .border_color(rgb(p.line))
                            })
                            .pb(px(3.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                })
                .child(
                    row()
                        .id(("pdf-option", field as usize))
                        .when(stacked, |el| el.flex_col().items_start().gap(px(3.)))
                        .py(px(if dense { 3. } else { 6. }))
                        .px(px(7.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if selected { rgb(p.ring) } else { rgba(0) })
                        .child(
                            div()
                                .id("pdf-option-name")
                                .tooltip(tip(field.help(), p))
                                .when(!enabled, |el| el.opacity(0.45))
                                .when(!stacked, |el| el.flex_1())
                                .child(field.label()),
                        )
                        .child(
                            div()
                                .w(px(if stacked {
                                    width - 18.
                                } else {
                                    (width - 125.).min(232.)
                                }))
                                .child(widget),
                        ),
                ),
        );
    }
    form
}

fn preview(dialog: &Dialog, width: f32, height: f32, p: Palette) -> Div {
    let options = dialog.options;
    let dark = options.dark(p.dark());
    let (page_width, page_height) = options.size_mm();
    let ratio = (page_width / page_height) as f32;
    let h = ((width - 32.).min(330.) / ratio).min((height - 82.).clamp(50., 430.));
    let current = &dialog.preview;
    let summary = format!(
        "{:.0}%    {}    {} {}",
        options.scale_percent,
        if dark { "Dark" } else { "Light" },
        options.columns,
        if options.columns == 1 {
            "column"
        } else {
            "columns"
        }
    );
    column()
        .w(px(width))
        .h_full()
        .rounded(px(10.))
        .bg(rgb(p.outside))
        .border_1()
        .border_color(rgb(p.line))
        .p(px(13.))
        .gap(px(8.))
        .child(
            row()
                .justify_between()
                .child(div().font_weight(FontWeight::MEDIUM).child("First page"))
                .child(muted(
                    if current.job.is_some() {
                        "Preparing preview…"
                    } else {
                        "Live preview"
                    },
                    p,
                )),
        )
        .child(
            row()
                .flex_1()
                .justify_center()
                .when_some(current.error.as_ref(), |el, error| {
                    el.child(error_message("pdf-preview-error", error.clone(), p))
                })
                .when(current.error.is_none(), |el| {
                    el.child(
                        div()
                            .w(px(h * ratio))
                            .h(px(h))
                            .shadow_md()
                            .bg(rgb(render::paper(dark)))
                            .when_some(current.image.as_ref(), |el, image| {
                                el.child(
                                    img(image.clone())
                                        .size_full()
                                        .object_fit(ObjectFit::Contain),
                                )
                            }),
                    )
                }),
        )
        .child(muted(summary, p).text_center().truncate())
}

impl AppView {
    pub(in crate::standalone::chrome::commands) fn export_layer(
        &self,
        body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(dialog) = &self.chrome.export.dialog else {
            return self.export_notice(body, p, w, cx);
        };
        let idle = !self.busy;
        let compact = narrow(w);
        let viewport = w.viewport_size();
        let width =
            (zoom::base(viewport.width) - 32.).clamp(220., if compact { 480. } else { 858. });
        let height = (zoom::base(viewport.height) - 32.).clamp(180., 656.);
        let error = if !dialog.current(self, cx) {
            Some("The active note changed. Close this dialog and export it again.")
        } else {
            dialog.error.as_deref()
        };
        let inner = width - 42.;
        let left = if compact {
            inner
        } else {
            (inner * 0.52).min(425.)
        };
        let right = if compact { inner } else { inner - left - 18. };
        let middle = (height - 126. - if error.is_some() { 36. } else { 0. }).max(50.);
        let mut card = ui::dialog("pdf-export", "Export note to PDF", p)
            .track_focus(&dialog.focus)
            .when(self.busy, |el| {
                el.a11y_synthetic_children(|b| b.parent_node().set_busy())
            })
            .w(px(width))
            .p(px(20.))
            .gap(px(13.))
            .text_size(px(metrics::BODY))
            .line_height(px(metrics::BODY_LINE))
            .on_action(cx.listener(|app, _: &menus::BlankLine, w, cx| app.confirm_export(w, cx)))
            .on_key_down(cx.listener(Self::export_key))
            .child(
                row()
                    .flex_shrink_0()
                    .h(px(28.))
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Export note to PDF"),
                    )
                    .when(compact, |el| {
                        let label = if dialog.controls.preview {
                            "Options"
                        } else {
                            "Preview"
                        };
                        el.child(
                            Button::Ghost
                                .action(
                                    "pdf-toggle",
                                    label,
                                    idle,
                                    p,
                                    cx.listener(|app, _, _, cx| app.switch_export_preview(cx)),
                                )
                                .tooltip(tip("Switch between options and preview   P", p))
                                .child(label),
                        )
                    })
                    .child(icon_action(
                        "pdf-close",
                        "Close",
                        icons::CLOSE,
                        idle,
                        p,
                        cx.listener(|app, _, w, cx| app.close_export(w, cx)),
                    )),
            )
            .child(
                row()
                    .gap(px(18.))
                    .h(px(middle))
                    .flex_shrink_0()
                    .when(!compact || !dialog.controls.preview, |el| {
                        el.child(options(dialog, idle, left, middle, p, cx))
                    })
                    .when(!compact || dialog.controls.preview, |el| {
                        el.child(
                            preview(dialog, right, middle, p).when(self.busy, |el| el.opacity(0.6)),
                        )
                    }),
            );
        if let Some(message) = error {
            card = card.child(
                error_message("pdf-error", message.to_owned(), p)
                    .tooltip(tip(message.to_owned(), p))
                    .truncate(),
            );
        }
        let cancel = Button::Ghost
            .action(
                "pdf-cancel",
                "Cancel",
                idle,
                p,
                cx.listener(|app, _, w, cx| app.close_export(w, cx)),
            )
            .child("Cancel");
        let confirm = Button::Primary
            .action(
                "pdf-confirm",
                "Export PDF",
                idle && dialog.current(self, cx),
                p,
                cx.listener(|app, _, w, cx| app.confirm_export(w, cx)),
            )
            .px(px(14.))
            .child(if self.busy {
                "Exporting…"
            } else {
                "Export PDF"
            });
        body.child(
            backdrop()
                .justify_center()
                .child(
                    card.child(
                        row()
                            .flex_shrink_0()
                            .gap(px(8.))
                            .justify_end()
                            .when(width > 475., |el| {
                                el.child(
                                    muted(format!("{}.pdf", dialog.title), p)
                                        .flex_1()
                                        .truncate(),
                                )
                            })
                            .child(cancel)
                            .child(confirm),
                    ),
                )
                .when(dialog.controls.dragging, |el| {
                    el.on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, w, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            app.scale_export(event.position.x, w, cx);
                        } else {
                            app.finish_scale(cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|app, _, _, cx| app.finish_scale(cx)),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|app, _, _, cx| app.finish_scale(cx)),
                    )
                }),
        )
    }

    fn export_notice(&self, body: Div, p: Palette, w: &Window, cx: &Context<Self>) -> Div {
        let Some(notice) = &self.chrome.export.notice else {
            return body;
        };
        if self.chrome.sheet_open()
            || self.explorer.picker_open()
            || self.external.reviewing()
            || self.calendar.modal()
            || notice.expires <= cx.background_executor().now()
        {
            return body;
        }
        let id = notice.id;
        let width = (zoom::base(w.viewport_size().width) - 32.).clamp(200., 382.);
        let path = &notice.source.path;
        body.child(
            ui::notice("pdf-exported", "PDF exported", p)
                .right(px(16.))
                .bottom(px(if self.undoable_day(cx).is_some() {
                    118.
                } else {
                    40.
                }))
                .w(px(width))
                .child(notice_message(
                    "PDF exported",
                    muted(
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string(),
                        p,
                    )
                    .id("pdf-exported-path")
                    .truncate()
                    .tooltip(tip(path.display().to_string(), p)),
                ))
                .child(
                    Button::Outline
                        .text("pdf-open", "Open", p)
                        .on_click(cx.listener(move |app, _, w, cx| {
                            match app
                                .chrome
                                .export
                                .take_open_url(id, cx.background_executor().now())
                            {
                                Ok(url) => cx.open_url(url.as_str()),
                                Err(e) => Self::error("Couldn’t open PDF", &e.to_string(), w, cx),
                            }
                            cx.notify();
                        })),
                )
                .child(
                    icon_button("pdf-dismiss", "Dismiss PDF notification", icons::CLOSE, p)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.chrome.export.notice.take_if(|n| n.id == id);
                            cx.notify();
                        })),
                ),
        )
    }
}
