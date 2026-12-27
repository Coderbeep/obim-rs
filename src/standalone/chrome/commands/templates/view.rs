//! The library stays beside the document when it fits. On a narrow window
//! the switcher replaces the preview with the same search and result rows.
use super::*;

pub(super) fn compact(w: &Window) -> bool {
    zoom::base(w.viewport_size().width) < 634.
}

fn note_folder(path: &Path, p: Palette) -> Stateful<Div> {
    let path = path.display().to_string();
    let label = format!("Create note in {path}");
    row()
        .id("template-note-folder")
        .role(Role::Group)
        .aria_label(label.clone())
        .w_full()
        .gap(px(6.))
        .child(mask(icons::FOLDER, p.label).size(px(14.)))
        .child(muted(path, p).min_w_0().text_ellipsis_middle().truncate())
        .tooltip(tip(label, p))
}

fn skeleton(p: Palette) -> Div {
    let line = |width: f32, height: f32| {
        div()
            .bg(rgb(p.fill))
            .rounded(px(5.))
            .w(relative(width))
            .h(px(height))
    };
    column()
        .w_full()
        .gap(px(12.))
        .pt(px(6.))
        .child(line(0.44, 23.))
        .child(line(0.27, 15.).mt(px(12.)))
        .child(line(0.92, 12.))
        .child(line(0.65, 12.))
}

impl Dialog {
    fn choice(
        &self,
        index: usize,
        owner: EntityId,
        p: Palette,
        compact: bool,
        cx: &Context<AppView>,
    ) -> Stateful<Div> {
        let id = self.hits[index];
        let item = &self.items[id];
        let selected = self.cursor == index;
        let glyph = mask(
            self.item_icon(item),
            if selected { p.accent } else { p.label },
        )
        .size(px(16.));
        let label = match &item.folder {
            Some(folder) => format!("{} in {folder}", item.title),
            None => item.title.clone(),
        };
        row()
            .id(("template-option", id))
            .role(Role::ListBoxOption)
            .aria_label(label)
            .aria_selected(selected)
            .cursor_pointer()
            .w_full()
            .h(px(42.))
            .rounded(px(7.))
            .pl(px(12.))
            .pr(px(6.))
            .gap(px(10.))
            .when(selected, |el| {
                el.bg(rgb(p.selected)).aria_active_descendant()
            })
            .when(!selected, |el| el.hover(move |el| el.bg(rgb(p.hover))))
            .child(glyph)
            .child(
                column()
                    .flex_1()
                    .child(div().truncate().child(item.title.clone()))
                    .when_some(item.folder.as_ref(), |el, folder| {
                        el.child(
                            muted(folder.clone(), p)
                                .truncate()
                                .text_ellipsis_middle()
                                .line_height(px(14.)),
                        )
                    }),
            )
            // Reserve the action slot even when its row isn't selected.
            .when(!compact, |el| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .size(px(metrics::CONTROL))
                        .when(selected, |el| {
                            el.child(self.actions_button(owner, p.on_inset(), cx))
                        }),
                )
            })
            .tooltip(tip(item.detail.clone(), p))
            .on_click(cx.listener(move |app, _, w, cx| {
                if app.template_owner(owner)
                    && let Some(s) = &app.chrome.sheet
                    && !s.template_busy(cx)
                    && s.templates
                        .as_ref()
                        .is_some_and(|d| d.hits.get(index) == Some(&id) && d.menu.is_none())
                {
                    app.select_template(index, cx);
                    app.browse_templates(false, w, cx);
                }
            }))
    }

    fn more(&self, owner: EntityId, p: Palette, cx: &Context<AppView>) -> Stateful<Div> {
        Button::Ghost
            .text("template-more", "Show more", p)
            .h(px(42.))
            .w_full()
            .justify_start()
            .pl(px(12.))
            .text_size(px(13.))
            .text_color(rgb(p.label))
            .child(mask(icons::CHEVRON, p.label).size(px(12.)))
            .on_click(cx.listener(move |app, _, _, cx| {
                if app.template_owner(owner) {
                    let s = app.chrome.sheet.as_mut().unwrap();
                    s.templates.as_mut().unwrap().expanded = true;
                    cx.notify();
                }
            }))
    }

    fn library(
        &self,
        s: &Sheet,
        p: Palette,
        compact: bool,
        can_add: bool,
        cx: &Context<AppView>,
    ) -> Div {
        let owner = s.field.entity_id();
        let host = cx.entity();
        let count = self.visible() + usize::from(self.visible() < self.hits.len());
        let list = uniform_list("template-list", count, move |range, _, cx| {
            host.update(cx, |app, cx| {
                let Some(d) = app
                    .chrome
                    .sheet
                    .as_ref()
                    .filter(|s| s.field.entity_id() == owner)
                    .and_then(|s| s.templates.as_ref())
                else {
                    return Vec::new();
                };
                let visible = d.visible();
                range
                    .take_while(|i| *i < d.hits.len())
                    .map(|i| {
                        if i == visible {
                            d.more(owner, p, cx)
                        } else {
                            d.choice(i, owner, p, compact, cx)
                        }
                    })
                    .collect()
            })
        })
        .size_full()
        .track_scroll(&s.scroll);
        let query = query_field("template-search", "Search templates", true, p)
            .flex_1()
            .min_w_0()
            .bg(rgb(p.page))
            .border_color(rgb(p.page))
            .child(field_content(s.field.clone()))
            .when(!s.field.read(cx).input.text().is_empty(), |el| {
                el.child(s.clear_search_button("clear-template-search", p, cx))
            });
        let bar = row()
            .w_full()
            .gap(px(6.))
            .flex_shrink_0()
            .child(query)
            .when(compact, |el| {
                el.child(
                    icon_button(
                        "close-template-list",
                        "Close template list",
                        icons::CLOSE,
                        p,
                    )
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.template_owner(owner) {
                            app.command_back_from_templates(w, cx)
                        }
                    })),
                )
            });
        let results = div()
            .id("template-results")
            .role(Role::ListBox)
            .aria_label("Templates")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(!self.loaded, |el| el.child(skeleton(p)))
            .when(self.loaded && count == 0, |el| {
                el.child(
                    div()
                        .text_color(rgb(p.label))
                        .p(px(10.))
                        .child("No matching templates"),
                )
            })
            .when(count > 0, |el| {
                el.child(list).child(VerticalScrollbar::uniform(
                    "template-scroll",
                    &s.scroll,
                    p.dark(),
                ))
            });
        column()
            .h_full()
            .when(!compact, |el| {
                el.bg(rgb(p.panel))
                    .rounded_l(px(metrics::DIALOG_RADIUS) - gpui::px(1.))
                    .w(px(244.))
                    .flex_shrink_0()
            })
            .px(px(13.))
            .py(px(16.))
            .gap(px(12.))
            .when(compact, |el| el.flex_1())
            .child(bar)
            .child(results)
            .when(can_add, |el| {
                el.child(
                    Button::Ghost
                        .control("new-template", "New template", p)
                        .child(mask(icons::PLUS, p.label).size(px(14.)))
                        .child("New template")
                        .w_full()
                        .justify_start()
                        .h(px(34.))
                        .pl(px(12.))
                        .gap(px(8.))
                        .text_color(rgb(p.label))
                        .font_weight(FontWeight::MEDIUM)
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.template_owner(owner) {
                                app.start_template_edit(EditKind::New, w, cx)
                            }
                        })),
                )
            })
    }

    fn switcher(&self, owner: EntityId, p: Palette, cx: &Context<AppView>) -> Div {
        row()
            .w_full()
            .flex_shrink_0()
            .h(px(43.))
            .px(px(12.))
            .gap(px(6.))
            .when_some(self.selected(), |el, item| {
                let repeats_heading = self.pane == Pane::Rendered
                    && match self.destination {
                        Destination::Note => self.request.as_ref().is_some_and(|r| {
                            r.name.strip_suffix(".md").unwrap_or(&r.name) == item.title
                        }),
                        Destination::Insert => self
                            .preview
                            .as_ref()
                            .and_then(|preview| preview.result.as_ref().ok())
                            .and_then(|body| body.text.lines().next())
                            .is_some_and(|first| {
                                first.starts_with('#')
                                    && first.trim_start_matches('#').trim() == item.title
                            }),
                        Destination::Daily => false,
                    };
                let label = if repeats_heading {
                    "Templates".to_owned()
                } else {
                    item.title.clone()
                };
                el.child(
                    Button::Ghost
                        .control("template-chooser", "Choose a template", p)
                        .h(px(34.))
                        .min_w_0()
                        .flex_shrink(1.)
                        .gap(px(8.))
                        .child(mask(self.item_icon(item), p.label).size(px(16.)))
                        .child(div().min_w_0().truncate().child(label))
                        .child(mask(icons::CHEVRON, p.label).size(px(12.)))
                        .tooltip(tip(item.detail.clone(), p))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.template_owner(owner) {
                                app.browse_templates(true, w, cx)
                            }
                        })),
                )
                .child(div().flex_1())
                .child(self.actions_button(owner, p, cx))
            })
    }
    fn heading(&self, owner: EntityId, p: Palette, w: &Window, cx: &Context<AppView>) -> Div {
        let name = self.request(cx).map(|r| r.name).unwrap_or_default();
        let title = name.strip_suffix(".md").unwrap_or(&name);
        let mut heading = column().w_full().flex_shrink_0().gap(px(4.));
        if self.name.read(cx).has_focus(w) {
            heading = heading.child(
                row()
                    .h(px(38.))
                    .child(field_content(self.name.clone()).h(px(38.))),
            );
        } else {
            heading = heading.child(
                row()
                    .id("template-title")
                    .role(Role::Button)
                    .aria_label(format!("Rename note {title}"))
                    .w_full()
                    .h(px(38.))
                    .gap(px(12.))
                    .cursor_text()
                    .text_size(px(26.))
                    .line_height(px(36.))
                    .font_weight(FontWeight::BOLD)
                    .child(div().min_w_0().truncate().child(title.to_owned()))
                    .child(mask(icons::PENCIL, p.muted).size(px(15.)))
                    .tooltip(tip("Rename note", p))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.template_owner(owner) {
                            app.focus_template_title(w, cx)
                        }
                    })),
            );
        }
        if let Ok(Some(target)) = &self.companion {
            heading = heading.child(note_folder(&target.parent, p));
        }
        heading.when_some(self.title_error(cx), |el, error| {
            el.child(error_message("template-name-error", error, p))
        })
    }

    fn content(
        &self,
        s: &Sheet,
        day: Option<&Path>,
        p: Palette,
        w: &Window,
        cx: &Context<AppView>,
    ) -> Div {
        let narrow = compact(w);
        let mut content = column()
            .w_full()
            .flex_shrink_0()
            .px(px(if narrow { 20. } else { 32. }))
            .pt(px(if narrow { 10. } else { 12. }))
            .pb(px(20.))
            .gap(px(18.))
            .text_size(px(15.))
            .line_height(px(23.));
        if !self.loaded {
            return content.child(skeleton(p));
        }
        if self.draft.is_none() && self.selected().is_none() {
            return content;
        }
        if self.pane == Pane::Json {
            return content.child(
                self.preview
                    .as_ref()
                    .map_or_else(|| skeleton(p), |preview| preview.raw.document(p)),
            );
        }
        let mut header = None;
        if self.destination == Destination::Note {
            content = content.child(self.heading(s.field.entity_id(), p, w, cx));
        } else if self.destination == Destination::Daily
            && let Some(date) = self.vars["date"]
                .as_str()
                .and_then(|d| d.parse::<chrono::NaiveDate>().ok())
        {
            let title = date.format("%A, %B %-d").to_string();
            let mut heading = column().gap(px(6.)).child(
                div()
                    .text_size(px(24.))
                    .line_height(px(30.))
                    .font_weight(FontWeight::BOLD)
                    .child(title.clone()),
            );
            if let Some(root) = &s.workspace
                && let Some(path) = day
                    .and_then(|x| x.strip_prefix(&root.path).ok())
                    .and_then(|x| x.parent())
                    .filter(|x| !x.as_os_str().is_empty())
            {
                heading = heading.child(note_folder(path, p));
            }
            content = content.child(heading);
            header = Some(title);
        }
        let Some(preview) = &self.preview else {
            return content.child(skeleton(p));
        };

        match &preview.result {
            Ok(body) => content.child(body.document(header.as_deref(), p)),
            Err(error) => content.child(
                div()
                    .id("template-error")
                    .role(Role::Alert)
                    .aria_label(error.clone())
                    .text_color(rgb(p.error))
                    .child(error.clone()),
            ),
        }
    }
}

impl AppView {
    fn command_back_from_templates(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self
            .chrome
            .sheet
            .as_ref()
            .and_then(|s| s.templates.as_ref())
            .is_some_and(|d| d.selected().is_some())
        {
            self.browse_templates(false, w, cx)
        } else {
            self.command_back(w, cx)
        }
    }

    fn template_document(
        &self,
        s: &Sheet,
        d: &Dialog,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let owner = s.field.entity_id();
        let narrow = compact(w);
        let fresh = s.template_current(self, cx);
        let json = d.pane == Pane::Json;
        let editing = d.draft.is_some();
        let label = if json {
            if d.copied.is_some() {
                "Copied"
            } else {
                "Copy JSON"
            }
        } else {
            match d.destination {
                Destination::Daily => "Create daily note",
                Destination::Note => "Create note",
                Destination::Insert if !self.editor.read(cx).input.range().is_empty() => {
                    "Replace selection"
                }
                Destination::Insert => "Insert template",
            }
        };
        let enabled = if json {
            d.pdf_current(self) && d.preview.is_some() && d.job.is_none()
        } else {
            fresh && d.ready(cx) && self.template_allowed(d.destination, cx)
        };
        let tight = zoom::base(w.viewport_size().width) < 310.;
        let cancel = Button::Ghost
            .control("cancel-template", "Cancel", p)
            .h(px(34.))
            .text_color(rgb(p.label))
            .when(!tight, |el| el.px(px(14.)).child("Cancel"))
            .when(tight, |el| {
                el.child(mask(icons::CLOSE, p.label))
                    .tooltip(tip("Cancel", p))
            })
            .on_click(cx.listener(move |app, _, w, cx| {
                if app.template_owner(owner) {
                    app.dismiss_commands(w, cx)
                }
            }));
        let confirm = Button::Primary
            .action(
                "template-apply",
                label,
                enabled,
                p,
                cx.listener(move |app, _, w, cx| {
                    if !app.template_owner(owner) {
                        return;
                    }
                    if json {
                        app.copy_template_json(owner, cx)
                    } else {
                        app.apply_template(w, cx)
                    }
                }),
            )
            .h(px(34.))
            .when(json, |el| el.w(px(112.)))
            .px(px(if tight { 8. } else { 16. }))
            .child(label);
        let footer = row()
            .w_full()
            .flex_shrink_0()
            .justify_end()
            .gap(px(6.))
            .px(px(if narrow { 16. } else { 24. }))
            .h(px(if zoom::base(w.viewport_size().height) < 400. {
                50.
            } else {
                66.
            }))
            .child(cancel)
            .when(!d.loaded || d.selected().is_some(), |el| el.child(confirm));
        let scroll = if json { &d.json_scroll } else { &d.scroll };
        let preview = div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .child(
                div()
                    .id("template-preview")
                    .role(Role::Region)
                    .aria_label(if json { "Raw JSON" } else { "Note preview" })
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .when(!fresh && !editing, |el| {
                        el.child(error_message("template-stale", d.stale_message(), p).mx(px(20.)))
                    })
                    .child(d.content(s, self.file.empty_day.as_deref(), p, w, cx)),
            )
            .child(VerticalScrollbar::scroll(
                "template-preview-scroll",
                scroll,
                p.dark(),
            ));
        column()
            .flex_1()
            .min_w_0()
            .h_full()
            .when(narrow && !editing, |el| el.child(d.switcher(owner, p, cx)))
            .when(
                (!editing && d.selected().is_some())
                    || d.draft.as_ref().is_some_and(|dr| dr.split(w)),
                |el| el.child(self.template_toolbar(s, d, p, w, cx)),
            )
            .child(preview)
            .when(!editing, |el| el.child(footer))
    }

    fn template_toolbar(
        &self,
        s: &Sheet,
        d: &Dialog,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let owner = s.field.entity_id();
        let narrow = compact(w);
        let can_edit = s.template_current(self, cx) && d.draft.is_none();
        let can_copy = d.pdf_current(self) && d.job.is_none() && d.preview.is_some();
        let short = zoom::base(w.viewport_size().width) < 368.;
        row()
            .w_full()
            .flex_shrink_0()
            .h(px(if narrow { 42. } else { 66. }))
            .px(px(if narrow { 14. } else { 28. }))
            .gap(px(6.))
            .child(d.pane_control(owner, false, p, cx))
            .child(div().flex_1())
            .when(d.pane == Pane::Json && d.draft.is_some(), |el| {
                el.child(d.copy_button(owner, can_copy, p, cx))
            })
            .when(can_edit, |el| {
                let enabled = d.preview.as_ref().is_some_and(|p| p.source.is_some());
                let listener = cx.listener(move |app, _, w, cx| {
                    if app.template_owner(owner) {
                        app.start_template_edit(EditKind::Edit, w, cx)
                    }
                });
                if short {
                    el.child(icon_action(
                        "template-edit",
                        "Edit template",
                        icons::PENCIL,
                        enabled,
                        p,
                        listener,
                    ))
                } else {
                    el.child(
                        Button::Ghost
                            .action("template-edit", "Edit template", enabled, p, listener)
                            .h(px(32.))
                            .gap(px(7.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(mask(icons::PENCIL, p.label).size(px(14.)))
                            .child("Edit template")
                            .tooltip(tip("Edit template (⌥Return)", p)),
                    )
                }
            })
    }

    pub(in crate::standalone::chrome::commands) fn template_layer(
        &self,
        s: &Sheet,
        body: Div,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(d) = &s.templates else { return body };
        let owner = s.field.entity_id();
        let narrow = compact(w);
        let size = w.viewport_size();
        let width = zoom::base(size.width);
        let height = zoom::base(size.height);
        let whole = width < 500. || height < 375.;
        let editing = d.draft.is_some();
        let browsing = !editing && narrow && (d.browsing || (d.loaded && d.selected().is_none()));
        let library = !editing && (!narrow || browsing);
        let show_title = d.name.read(cx).has_focus(w) && !browsing && d.pane != Pane::Json;
        let can_add = self.can_create_template_note(cx) && s.template_current(self, cx);
        let mut card = dialog("knap-templates", "Templates", p)
            .w(px(if whole {
                width
            } else {
                (width - if width < 900. { 24. } else { 48. }).min(1080.)
            }))
            .h(px(if whole {
                height
            } else {
                (height - if height < 560. { 24. } else { 48. }).min(660.)
            }))
            .bg(rgb(if browsing { p.panel } else { p.page }))
            .when(whole, |el| el.rounded(px(0.)).border_0())
            .text_size(px(14.))
            .line_height(px(20.))
            .on_key_down(cx.listener(Self::command_key));
        if let Some(dr) = &d.draft {
            card =
                card.key_context("TemplateEditor")
                    .child(self.template_workbench(s, d, dr, p, w, cx))
                    .on_action(cx.listener(|app, _: &menus::ConfirmTemplateEdit, w, cx| {
                        app.save_template_edit(w, cx)
                    }))
                    .on_action(cx.listener(|app, _: &menus::SaveNote, w, cx| {
                        app.template_save_shortcut(w, cx)
                    }));
            let active = if show_title {
                &d.name
            } else if let Some(n) = &dr.name
                && n.read(cx).has_focus(w)
            {
                n
            } else {
                &dr.editor
            };
            // Resizing across the split threshold can hide the focused
            // source field. Keep shortcuts on the card until focus moves.
            if s.field.read(cx).has_focus(w) {
                card = card.track_focus(&s.field.focus_handle(cx));
            } else if !dr.split(w) && d.pane != Pane::Template && dr.editor.read(cx).has_focus(w) {
                card = card.track_focus(&dr.editor.focus_handle(cx));
            } else {
                card = menus::text_field_keys(card, active);
            }
        } else {
            card = card
                .on_action(
                    cx.listener(|app, _: &menus::Find, w, cx| app.browse_templates(true, w, cx)),
                )
                .child(
                    row()
                        .size_full()
                        .when(library, |el| el.child(d.library(s, p, narrow, can_add, cx)))
                        .when(!browsing, |el| {
                            el.child(self.template_document(s, d, p, w, cx))
                        }),
                );
            if !library && !show_title {
                card = card.track_focus(&s.field.focus_handle(cx));
            } else {
                card = menus::command_keys(card, if show_title { &d.name } else { &s.field }, cx);
            }
        }
        let mut body = body.child(
            backdrop()
                .when(p.dark(), |el| el.bg(p.dialog_overlay()))
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, w, cx| {
                        if app.template_owner(owner) {
                            if app.editing_template() {
                                app.leave_template_edit(false, w, cx)
                            } else {
                                app.dismiss_commands(w, cx)
                            }
                        }
                        cx.stop_propagation();
                    }),
                )
                .child(card),
        );
        if let Some(menu) = &d.menu {
            body = body.child(menu.render_with_palette(p, &d.menu_focus, w, cx));
        }
        body
    }

    fn template_workbench(
        &self,
        s: &Sheet,
        d: &Dialog,
        dr: &Draft,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let owner = s.field.entity_id();
        let split = dr.split(w);
        let short = zoom::base(w.viewport_size().height) < 440.;
        let narrow = compact(w);
        let can_split = zoom::base(w.viewport_size().width) >= 760.;
        let template = d.pane == Pane::Template || split;
        let name = row()
            .min_w_0()
            .flex_1()
            .gap(px(8.))
            .child(
                icon_button(
                    "template-edit-back",
                    "Back to templates",
                    icons::ARROW_LEFT,
                    p,
                )
                .on_click(cx.listener(|app, _, w, cx| app.leave_template_edit(false, w, cx))),
            )
            .when(dr.transient, |el| {
                el.child(div().flex_1().truncate().child(dr.note_name(cx)))
            })
            .when_some(dr.existing.as_ref(), |el, t| {
                el.child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(t.title.clone()),
                )
            })
            .when_some(dr.name.as_ref(), |el, n| {
                el.child(
                    row()
                        .min_w_0()
                        .flex_1()
                        .h(px(32.))
                        .px(px(9.))
                        .rounded(px(7.))
                        .bg(rgb(p.fill))
                        .child(field_content(n.clone())),
                )
            });
        let bar = row()
            .w_full()
            .h(px(if short {
                42.
            } else if narrow {
                48.
            } else {
                66.
            }))
            .flex_shrink_0()
            .gap(px(6.))
            .px(px(if narrow { 12. } else { 18. }))
            .child(name)
            .when(can_split, |el| {
                el.child(
                    icon_button(
                        "toggle-template-split",
                        if split {
                            "Expand editor"
                        } else {
                            "Show side by side"
                        },
                        if split {
                            icons::FULLSCREEN
                        } else {
                            icons::NEW_PANE
                        },
                        p,
                    )
                    .on_click(cx.listener(|app, _, w, cx| {
                        if let Some(dr) = app
                            .chrome
                            .sheet
                            .as_mut()
                            .and_then(|s| s.templates.as_mut())
                            .and_then(|d| d.draft.as_mut())
                        {
                            dr.single = !dr.single;
                        }
                        app.set_template_pane(Pane::Template, w, cx);
                    })),
                )
            });
        let source = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .mx(px(if narrow { 2. } else { 14. }))
            .child(dr.editor.clone());
        let left = column()
            .min_w_0()
            .flex_1()
            .h_full()
            .child(bar)
            .when(!split, |el| {
                el.child(
                    row()
                        .px(px(if narrow { 12. } else { 26. }))
                        .w_full()
                        .h(px(38.))
                        .flex_shrink_0()
                        .gap(px(4.))
                        .child(d.pane_control(owner, true, p, cx))
                        .child(div().flex_1())
                        .when(d.pane == Pane::Json, |el| {
                            el.child(d.copy_button(
                                owner,
                                d.job.is_none() && d.preview.is_some(),
                                p,
                                cx,
                            ))
                        }),
                )
            })
            .child(
                div()
                    .min_h_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .when(template, |el| el.child(source))
                    .when(!template, |el| {
                        el.child(self.template_document(s, d, p, w, cx))
                    }),
            );
        let work = row()
            .w_full()
            .flex_1()
            .min_h_0()
            .child(left)
            .when(split, |el| {
                el.child(div().h_full().w(px(1.)).bg(rgb(p.line)))
                    .child(self.template_document(s, d, p, w, cx))
            });
        let message = dr.error.clone().or_else(|| {
            if !s.template_current(self, cx) {
                Some(d.stale_message())
            } else if d.pane == Pane::Json || (!split && template) {
                d.preview
                    .as_ref()
                    .and_then(|p| p.result.as_ref().err().cloned())
            } else {
                None
            }
        });
        let save = d.can_save(cx) && s.template_current(self, cx);
        let footer = row()
            .w_full()
            .flex_shrink_0()
            .px(px(if narrow { 12. } else { 22. }))
            .h(px(if short { 46. } else { 64. }))
            .gap(px(6.))
            .when(dr.discard, |el| {
                el.child(div().flex_1())
                    .child(
                        Button::Ghost
                            .text("keep-template", "Keep editing", p)
                            .h(px(34.))
                            .on_click(
                                cx.listener(|app, _, w, cx| app.leave_template_edit(false, w, cx)),
                            ),
                    )
                    .child(
                        Button::Danger
                            .text("discard-template", "Discard changes", p)
                            .h(px(34.))
                            .on_click(
                                cx.listener(|app, _, w, cx| app.leave_template_edit(true, w, cx)),
                            ),
                    )
            })
            .when(!dr.discard, |el| {
                let label = if dr.saving {
                    "Saving…"
                } else if dr.transient && !self.editor.read(cx).input.range().is_empty() {
                    "Replace selection"
                } else {
                    dr.label()
                };
                el.when(template, |el| el.child(d.variable_button(narrow, p, cx)))
                    .child(div().flex_1())
                    .child(
                        Button::Ghost
                            .text("cancel-edit", "Cancel", p)
                            .h(px(34.))
                            .px(px(12.))
                            .on_click(
                                cx.listener(|app, _, w, cx| app.leave_template_edit(false, w, cx)),
                            ),
                    )
                    .child(
                        Button::Primary
                            .action(
                                "save-template",
                                label,
                                save,
                                p,
                                cx.listener(|app, _, w, cx| app.save_template_edit(w, cx)),
                            )
                            .h(px(34.))
                            .px(px(14.))
                            .child(label),
                    )
            });
        column()
            .size_full()
            .child(work)
            .when_some(message, |el, m| {
                el.child(
                    error_message("template-edit-error", m, p)
                        .mx(px(18.))
                        .line_clamp(2),
                )
            })
            .child(footer)
    }
}

impl Dialog {
    fn pane_control(
        &self,
        owner: EntityId,
        include_source: bool,
        p: Palette,
        cx: &Context<AppView>,
    ) -> Stateful<Div> {
        let mut control = ui::segments("template-view", "Template view", p);
        for (pane, label) in [
            (Pane::Template, "Template"),
            (Pane::Rendered, "Rendered"),
            (Pane::Json, "Raw JSON"),
        ] {
            if pane == Pane::Template && !include_source {
                continue;
            }
            let selected = self.pane == pane
                || (!include_source && self.pane == Pane::Template && pane == Pane::Rendered);
            control = control.child(
                ui::segment(("template-pane", pane as usize), label, selected, p)
                    .font_weight(FontWeight::MEDIUM)
                    .px(px(if include_source { 9. } else { 13. }))
                    .h(px(26.))
                    .text_size(px(13.))
                    .child(label)
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.template_owner(owner) {
                            app.set_template_pane(pane, w, cx)
                        }
                    })),
            );
        }
        control
    }

    fn copy_button(
        &self,
        owner: EntityId,
        enabled: bool,
        p: Palette,
        cx: &Context<AppView>,
    ) -> Stateful<Div> {
        icon_action(
            "copy-template-json",
            "Copy JSON",
            if self.copied.is_some() {
                icons::CHECK
            } else {
                icons::COPY
            },
            enabled,
            p,
            cx.listener(move |app, _, _, cx| app.copy_template_json(owner, cx)),
        )
    }
}
