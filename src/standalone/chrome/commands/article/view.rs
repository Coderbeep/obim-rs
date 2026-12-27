use super::*;

fn column() -> Div {
    ui::column().flex_shrink_0()
}

fn label(title: &'static str) -> Div {
    div().font_weight(FontWeight::MEDIUM).child(title)
}

impl Sheet {
    fn article_button(&self, choice: Choice, p: Palette, cx: &Context<AppView>) -> Stateful<Div> {
        let op = self.article.running.as_ref().map(|active| active.operation);
        if choice == Choice::Download
            && let Some(transfer) = self.article.download().cloned()
        {
            return Button::Outline
                .text("cancel-article-download", "Cancel download", p)
                .h(px(32.))
                .tooltip(tip("Cancel download (Esc)", p))
                .on_click(cx.listener(move |app, _, w, cx| {
                    app.cancel_article_download(&transfer, w, cx);
                }));
        }
        let title = match choice {
            Choice::Download if op == Some(Operation::Saving) => "Saving…",
            Choice::Download if self.article.landing.is_some() => "Retry download",
            Choice::Download => "Download PDF",
            Choice::Choose | Choice::Downloaded if op == Some(Operation::Copying) => "Importing…",
            Choice::Choose => "Choose",
            Choice::Page if op == Some(Operation::Opening) => "Opening…",
            Choice::Page => "Open article page",
            Choice::Downloaded => "Choose downloaded PDF",
            Choice::Imported => "Open PDF",
        };
        let index = choice as usize;
        let position = self.hits.iter().position(|&i| i == index);
        let active = position == Some(self.cursor);
        let enabled = self.entries[index].enabled && op.is_none();
        let field = self.field.entity_id();
        let kind = if matches!(choice, Choice::Download | Choice::Downloaded) {
            Button::Primary
        } else {
            Button::Outline
        };
        kind.action(
            ("article-button", index),
            title,
            enabled,
            p,
            cx.listener(move |app, _, w, cx| {
                if let Some(i) = position
                    && app.chrome.sheet.as_ref().is_some_and(|s| {
                        s.field.entity_id() == field && s.hits.get(i) == Some(&index)
                    })
                {
                    app.run_command(i, w, cx);
                }
            }),
        )
        .h(px(32.))
        .font_weight(FontWeight::MEDIUM)
        .child(title)
        .when(active && enabled, |el| {
            el.aria_active_descendant()
                .border_2()
                .border_color(rgb(p.ring))
        })
        .when(choice == Choice::Page, |el| {
            el.when_some(self.article.landing.as_ref(), |el, url| {
                el.tooltip(tip(url.to_string(), p))
            })
        })
    }
}

impl AppView {
    pub(in crate::standalone::chrome::commands) fn article_layer(
        &self,
        sheet: &Sheet,
        body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let size = w.viewport_size();
        let width = (zoom::base(size.width) - 32.).clamp(196., 544.);
        let height = (zoom::base(size.height) - 32.).max(120.);
        let narrow = width < 436.;
        let busy = sheet.article.running.is_some();
        let downloading = sheet.article.download();
        let owner = sheet.field.entity_id();
        let close = cx.listener(move |app, _: &ClickEvent, w, cx| {
            if app
                .chrome
                .sheet
                .as_ref()
                .is_some_and(|s| s.field.entity_id() == owner && s.article.running.is_none())
            {
                app.dismiss_commands(w, cx);
            }
        });
        let input = labeled_field(
            "article-reference",
            "DOI or arXiv article to download",
            true,
            sheet.article.error.is_some(),
            p,
        )
        .h(px(36.))
        .gap(px(7.))
        .px(px(9.))
        .when(!narrow, |el| el.flex_1())
        .when(narrow, |el| el.w_full())
        .when(busy, |el| el.opacity(0.6))
        .child(mask(icons::SEARCH, p.muted))
        .child(field_content(sheet.field.clone()))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |app, _, _, cx| {
                if let Some(s) = &mut app.chrome.sheet
                    && s.field.entity_id() == owner
                    && !busy
                {
                    s.select(0);
                    cx.notify();
                }
            }),
        );
        let card = dialog("import-article", "Import article", p)
            .w(px(width))
            .max_h(px(height))
            .overflow_y_scroll()
            .track_scroll(&sheet.article.scroll)
            .p(px(if narrow { 14. } else { 20. }))
            .text_size(px(metrics::BODY))
            .line_height(px(metrics::BODY_LINE))
            .when(busy, |el| {
                let pending = downloading.cloned();
                el.capture_key_down(cx.listener(move |app, event: &KeyDownEvent, w, cx| {
                    if event.keystroke.key == "escape" && !event.is_held
                        && let Some(transfer) = &pending
                    {
                        app.cancel_article_download(transfer, w, cx);
                    }
                    cx.stop_propagation();
                }))
            })
            .when(!busy, |el| menus::command_keys(el, &sheet.field, cx))
            .on_key_down(cx.listener(Self::command_key))
            .gap(px(16.))
            .child(column()
                .gap(px(3.))
                .child(row()
                    .gap(px(8.))
                    .child(icons::pdf_icon(px(16.)))
                    .child(div().flex_1().truncate().text_size(px(17.))
                        .font_weight(FontWeight::SEMIBOLD).child("Import article"))
                    .child(icon_action("close-import-article", "Close", icons::CLOSE, !busy, p, close)))
                .child(muted("Use a DOI or arXiv ID. Without a suffix like v2, arXiv returns the latest version.", p)))
            .child(row().flex_shrink_0()
                .gap(px(10.)).p(px(14.)).border_1().border_color(rgb(p.line)).rounded(px(10.))
                .when(narrow, |el| el.flex_col().items_start())
                .child(column().gap(px(3.)).when(!narrow, |el| el.flex_1())
                    .child(label("From your computer"))
                    .child(muted("Choose PDF files to copy into this workspace.", p)))
                .child(sheet.article_button(Choice::Choose, p, cx)))
            .child(column()
                .gap(px(7.))
                .when(downloading.is_none(), |el| el.child(label("DOI or arXiv")))
                .when(downloading.is_some(), |el| el.child(
                    ui::live_status(
                        label("Downloading PDF…").id("article-download-status")
                            .role(Role::Status).aria_label("Downloading PDF"),
                        "Downloading PDF. Press Escape to cancel.",
                    )
                ))
                .child(row().gap(px(8.)).when(narrow, |el| el.flex_col().items_start())
                    .child(input)
                    .child(sheet.article_button(Choice::Download, p, cx))))
            .when_some(sheet.article.error.as_ref(), |el, error| {
                el.child(error_message("article-error", error.clone(), p))
            })
            .when_some(sheet.article.landing.as_ref(), |el, url| {
                el.child(column().id("article-recovery").role(Role::Region)
                    .aria_label("Article download recovery")
                    .gap(px(7.)).p(px(14.)).border_1().border_color(rgb(p.line)).rounded(px(10.))
                    .child(label("PDF unavailable"))
                    .child(muted("Open the article page to download the PDF, then choose the downloaded file here. Your reference will stay in this dialog.", p))
                    .child(muted(url.domain().unwrap_or_default().to_owned(), p).truncate())
                    .child(row().flex_wrap().gap(px(8.))
                        .child(sheet.article_button(Choice::Page, p, cx))
                        .child(sheet.article_button(Choice::Downloaded, p, cx))))
            })
            .when_some(sheet.article.report.as_ref(), |el, (title, message)| {
                el.child(row().flex_shrink_0().gap(px(8.)).when(narrow, |el| el.flex_col().items_start())
                    .child(column().when(!narrow, |el| el.flex_1())
                        .child(label(title)).child(muted(message.clone(), p)))
                    .when(sheet.article.partial.is_some(), |el| el.child(sheet.article_button(Choice::Imported, p, cx))))
            })
            .when(!busy && !narrow, |el| {
                el.child(row().gap(px(6.)).text_size(px(metrics::DETAIL)).text_color(rgb(p.muted))
                    .child(keycap("tab", p)).child("Navigate")
                    .child(div().flex_1()).child(keycap("esc", p))
                    .child(if sheet.parent.is_some() {"Back"} else {"Close"}))
            });
        body.child(
            backdrop()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, w, cx| {
                        if app.chrome.sheet.as_ref().is_some_and(|s| {
                            s.field.entity_id() == owner && s.article.running.is_none()
                        }) {
                            app.dismiss_commands(w, cx);
                        }
                        cx.stop_propagation();
                    }),
                )
                .child(card),
        )
    }

    pub(in crate::standalone::chrome::commands) fn article_notice(
        &self,
        body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(notice) = self.chrome.articles.last() else {
            return body;
        };
        if self.chrome.sheet_open()
            || self.explorer.picker_open()
            || self.external.reviewing()
            || self.calendar.modal()
            || self.explorer.switching()
        {
            return body;
        }
        let id = notice.id;
        let width = (zoom::base(w.viewport_size().width) - 32.).clamp(196., 416.);
        let narrow = width < 320.;
        let daily = self.undoable_day(cx).is_some();
        let exported = self
            .chrome
            .export
            .has_notice(cx.background_executor().now());
        let bottom = 40. + 78. * (usize::from(daily) + usize::from(exported)) as f32;
        let details = notice
            .source
            .as_ref()
            .map(|src| src.path.display().to_string())
            .unwrap_or_else(|| notice.message.clone());
        let open = || {
            Button::Outline
                .text("open-imported-pdf", "Open PDF", p)
                .on_click(cx.listener(move |app, _, w, cx| app.open_imported_pdf(id, w, cx)))
        };
        body.child(
            ui::notice(
                "article-imported",
                format!("{}. {}", notice.title, notice.message),
                p,
            )
            .flex_col()
            .items_stretch()
            .right(px(16.))
            .bottom(px(bottom))
            .w(px(width))
            .p(px(12.))
            .child(
                row()
                    .gap(px(8.))
                    .when(width > 366., |el| el.child(icons::pdf_icon(px(16.))))
                    .child(notice_message(
                        notice.title,
                        muted(notice.message.clone(), p)
                            .id("article-imported-path")
                            .truncate()
                            .tooltip(tip(details, p)),
                    ))
                    .when(!narrow && notice.source.is_some(), |el| el.child(open()))
                    .child(
                        icon_button(
                            "dismiss-imported-pdf",
                            "Dismiss PDF notification",
                            icons::CLOSE,
                            p,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.chrome.articles.retain(|n| n.id != id);
                            cx.notify();
                        })),
                    ),
            )
            .when(narrow && notice.source.is_some(), |el| el.child(open())),
        )
    }
}
