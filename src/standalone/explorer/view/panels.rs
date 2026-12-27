use super::*;

impl Explorer {
    pub(in crate::standalone::explorer) fn section_space(&self, w: &Window, footer: f32) -> f32 {
        // Remove the frame, border, inner bottom padding, toolbar and alert.
        let warning = if self.warning().is_some() { 20. } else { 0. };
        zoom::base(w.viewport_size().height)
            - footer
            - (FRAME + bottom_inset(footer == 0.) + 2. + 8. + 48. + warning)
    }

    fn shortcuts(&self, section: Section) -> &[Arc<Path>] {
        match section {
            Section::Bookmarks => &self.bookmarks,
            Section::Recent => &self.recent,
            Section::Files => unreachable!(),
        }
    }
}

impl AppView {
    fn divider(
        &self,
        section: Section,
        divider: Divider,
        p: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id(("section-divider", section as usize))
            .role(Role::Splitter)
            .aria_label(if section == Section::Bookmarks {
                "Resize Files and Bookmarks"
            } else {
                "Resize Recent"
            })
            .absolute()
            .left_0()
            .right_0()
            .top_0()
            .h(px(6.))
            .cursor(CursorStyle::ResizeUpDown)
            .border_t_1()
            .border_color(transparent_black())
            .hover(move |el| el.border_color(rgb(p.line)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                    if event.click_count == 2 {
                        app.explorer.sections.weights = Sections::default().weights;
                        app.explorer.remember_session();
                    } else {
                        app.explorer.section_drag = Some((event.position.y, divider));
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    fn end_section_drag(&mut self, cx: &mut Context<Self>) {
        if self.explorer.section_drag.take().is_some() {
            self.explorer.remember_session();
            cx.notify();
        }
    }

    pub(super) fn resizing_sections(&self, cx: &Context<Self>) -> Div {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .cursor(CursorStyle::ResizeUpDown)
            .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    if let Some((origin, divider)) = app.explorer.section_drag {
                        app.explorer.sections =
                            divider.moved(zoom::base(event.position.y - origin));
                        cx.notify();
                    }
                } else {
                    app.end_section_drag(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| app.end_section_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| app.end_section_drag(cx)),
            )
    }

    fn empty_section(&self, section: Section, height: f32, p: Palette, cx: &Context<Self>) -> Div {
        let (title, help, action) = match section {
            Section::Files => (
                "This workspace is empty",
                "Create the first note, or drag files here to import them.",
                "Create a note",
            ),
            Section::Bookmarks => (
                "No bookmarks yet",
                "Bookmark a note from its context menu to keep it close.",
                "Browse files",
            ),
            Section::Recent => (
                "No recent files yet",
                "Files you open appear here for quick access.",
                "Search files",
            ),
        };
        column()
            .size_full()
            .items_center()
            .justify_center()
            .text_center()
            .px(px(12.))
            .gap(px(6.))
            .when(height >= 66., |el| {
                el.child(div().font_weight(FontWeight::MEDIUM).child(title))
            })
            .when(height >= 108., |el| el.child(muted(help, p)))
            .child(
                Button::Outline
                    .text(("empty-action", section as usize), action, p)
                    .px(px(10.))
                    .h(px(26.))
                    .text_size(px(metrics::DETAIL))
                    .on_click(cx.listener(move |app, _, w, cx| match section {
                        Section::Files => app.start_create(NewKind::Note, Path::new(""), w, cx),
                        Section::Bookmarks => app.focus_files(w, cx),
                        Section::Recent => app.quick_open(w, cx),
                    })),
            )
    }

    pub(super) fn file_sections(&self, p: Palette, w: &Window, cx: &Context<Self>) -> Div {
        let panel = &self.explorer;
        let space = panel.section_space(w, self.chrome.footer_height());
        let heights = panel.sections.heights(space);
        let mut sections = column().flex_1().min_h_0();
        for (index, section) in [Section::Files, Section::Bookmarks, Section::Recent]
            .into_iter()
            .enumerate()
        {
            let header = self
                .heading(section, p, cx)
                .relative()
                .when_some(panel.sections.divider(index, space), |el, divider| {
                    el.child(self.divider(section, divider, p, cx))
                });
            sections = sections.child(header);
            let height = heights[index] - HEADING;
            if height <= 0. {
                continue;
            }
            let list = div()
                .relative()
                .h(px(height))
                .overflow_hidden()
                .flex_shrink_0();
            let entity = cx.entity();
            if section == Section::Files {
                let tree = uniform_list("files", panel.tree.rows.len(), move |range, w, cx| {
                    entity.update(cx, |app, cx| {
                        let paths = range
                            .clone()
                            .filter_map(|i| app.explorer.tree.rows[i].item())
                            .filter(|item| item.kind == Kind::Note)
                            .map(|item| item.path.clone())
                            .collect();
                        app.request_headers(paths, cx);
                        range.map(|i| app.file_row(i, p, w, cx)).collect()
                    })
                })
                .size_full()
                .track_scroll(&panel.scroll);
                let empty = panel.creation.is_none()
                    && panel.tree.dirs.get(Path::new("")).is_some_and(|listing| {
                        listing.as_ref().is_ok_and(|items| items.is_empty())
                    });
                sections = sections.child(
                    list.id("files-tree")
                        .role(Role::Tree)
                        .aria_label("Files")
                        .on_drag_move(cx.listener(Self::move_drag))
                        .on_drag_move(cx.listener(Self::external_drag))
                        .on_drop(cx.listener(move |app, files: &ExternalPaths, w, cx| {
                            app.drop_external(files, empty, w, cx)
                        }))
                        .on_drop(cx.listener(|app, drag: &drag::FilesDrag, w, cx| {
                            app.drop_files(drag, false, w, cx)
                        }))
                        .on_context_menu_fallback(cx.listener(
                            |app, event: &MouseDownEvent, w, cx| {
                                app.show_context(actions::root_item(), true, event.position, w, cx);
                            },
                        ))
                        .when(empty, |el| {
                            el.child(self.empty_section(section, height, p, cx))
                        })
                        .when(!empty, |el| {
                            el.child(tree).child(VerticalScrollbar::uniform(
                                "files-scrollbar",
                                &panel.scroll,
                                p.dark(),
                            ))
                        }),
                );
            } else {
                let mut list = list
                    .id(("file-shortcuts", index))
                    .role(Role::Region)
                    .aria_label(section.name());
                let count = panel.shortcuts(section).len();
                if count == 0 {
                    list = list.child(self.empty_section(section, height, p, cx));
                } else {
                    let rows = uniform_list(("shortcuts", index), count, move |range, w, cx| {
                        entity.update(cx, |app, cx| {
                            let paths = app.explorer.shortcuts(section)[range.clone()].to_vec();
                            app.request_headers(paths, cx);
                            range
                                .map(|i| {
                                    let path = &app.explorer.shortcuts(section)[i];
                                    let item = Item {
                                        inode: None,
                                        notes_inode: None,
                                        kind: Kind::file(path),
                                        path: path.clone(),
                                    };
                                    app.entry(&item, 0, section, p, w, cx).into_any_element()
                                })
                                .collect()
                        })
                    })
                    .size_full()
                    .track_scroll(&panel.shortcut_scroll[index - 1]);
                    list = list.child(rows).child(VerticalScrollbar::uniform(
                        ("shortcuts-scrollbar", index),
                        &panel.shortcut_scroll[index - 1],
                        p.dark(),
                    ));
                }
                sections = sections.child(list);
            }
        }
        sections
    }
}
