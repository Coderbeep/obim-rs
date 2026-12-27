use super::*;
use accesskit::Role;

const TASK_INDENT: f32 = 24.;

const LINK_TEXT_GAP: f32 = 2.;

pub(super) fn link_hint(message: &'static str, p: Palette) -> Div {
    muted(message, p)
        .line_height(px(metrics::BODY_LINE))
        .p(px(10.))
}

pub(super) fn link_tile(p: Palette) -> Div {
    row()
        .size(px(32.))
        .rounded(px(metrics::CONTROL_RADIUS))
        .flex_shrink_0()
        .justify_center()
        .bg(rgb(p.fill))
        .overflow_hidden()
}

// Both directions use the same title and secondary text column. Only
// matching characters change emphasis when filtering incoming links.
pub(super) fn link_text(title: impl IntoElement, line: Option<usize>, p: Palette) -> Div {
    column()
        .flex_1()
        .gap(px(LINK_TEXT_GAP))
        .text_size(px(metrics::DETAIL))
        .line_height(px(metrics::BODY_LINE))
        .text_color(rgb(p.muted))
        .font_weight(FontWeight::NORMAL)
        .child(
            row()
                .w_full()
                .gap(px(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(metrics::BODY))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child(title),
                )
                .when_some(line, |el, n| {
                    el.child(div().flex_shrink_0().child(format!("L{n}")))
                }),
        )
}

// Centre icons on the first two lines, even when a passage wraps below.
pub(super) fn link_row(
    frame: Stateful<Div>,
    icon: impl IntoElement,
    text: impl IntoElement,
    action: Option<Stateful<Div>>,
) -> Stateful<Div> {
    let side = |item: AnyElement| {
        row()
            .flex_shrink_0()
            .h(px(2. * metrics::BODY_LINE + LINK_TEXT_GAP))
            .child(item)
    };
    frame
        .items_start()
        .px(px(6.))
        .py(px(3.5))
        .gap(px(5.))
        .child(side(icon.into_any_element()))
        .child(text)
        .when_some(action, |el, button| {
            el.child(side(button.into_any_element()))
        })
}

/// Keep tree labels aligned even for leaves with no disclosure.
pub(super) fn branch_toggle(
    id: impl Into<ElementId>,
    label: &str,
    branch: bool,
    expanded: bool,
    p: Palette,
    listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let edge = px(18.);
    div().size(edge).flex_shrink_0().when(branch, |el| {
        let action = if expanded { "Collapse" } else { "Expand" };
        el.child(
            tool_button(
                id,
                format!("{action} {label}"),
                size(edge, edge),
                p.line,
                true,
                listener,
            )
            .aria_expanded(expanded)
            .child(icons::Direction::disclosure(expanded).chevron(p.muted, px(12.))),
        )
    })
}

impl Tab {
    pub(super) fn icon(self) -> &'static [u8] {
        match self {
            Self::Outline => icons::LIST_CHECK,
            Self::Checklist => icons::CHECKBOX,
            Self::Links => icons::LINK,
            Self::Properties => icons::TAG,
            Self::Calendar => icons::CALENDAR,
        }
    }
}

impl AppView {
    pub(in crate::standalone) fn on_inspector_side(&self, index: usize, n: usize) -> bool {
        if self.explorer.right {
            index == 0
        } else {
            index + 1 == n
        }
    }

    pub(in crate::standalone) fn inspector_toggle(
        &self,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let visible = self.inspector.visible;
        sidebar_toggle(
            "toggle-inspector",
            if visible {
                "Collapse note inspector  ⌥⌘I"
            } else {
                "Expand note inspector  ⌥⌘I"
            },
            !self.explorer.right,
            visible,
            p,
        )
        .on_click(cx.listener(|app, _, w, cx| app.toggle_inspector(false, w, cx)))
    }

    fn inspector_tabs(
        &self,
        group: &Group,
        width: f32,
        focused: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.inspector;
        let active = group.active;
        let rows = &state.panels[active as usize].rows;
        if state.calendar_only {
            return row()
                .flex_shrink_0()
                .h(px(dock::HEADER))
                .px(px(12.))
                .gap(px(7.))
                .font_weight(FontWeight::MEDIUM)
                .child(mask(
                    Tab::Calendar.icon(),
                    if focused { p.text } else { p.muted },
                ))
                .child(Tab::Calendar.label());
        }
        let mut header = row()
            .flex_shrink_0()
            .h(px(dock::HEADER))
            .px(px(4.))
            .gap(px(4.))
            .child(
                row()
                    .id("note-widgets")
                    .role(Role::TabList)
                    .aria_label("Inspector widgets")
                    .flex_1()
                    .gap(px(if width < 265. { 1. } else { 4. }))
                    .children(group.tabs.iter().copied().map(|tab| {
                        let chosen = tab == active;
                        let keyboard = chosen && focused && state.cursor.is_none();
                        let color = if chosen { p.text } else { p.muted };
                        row()
                            .id(("widget", tab as usize))
                            .role(Role::Tab)
                            .aria_label(tab.label())
                            .aria_selected(chosen)
                            .tooltip(tip(
                                format!(
                                    "{}\nDrag to a header to group or a lower edge to split",
                                    tab.label()
                                ),
                                p,
                            ))
                            .justify_center()
                            .h(px(32.))
                            .min_w(px(if width < 265. { 28. } else { 32. }))
                            .px(px(if width < 265. { 5. } else { 7. }))
                            .gap(px(7.))
                            .rounded(px(metrics::CONTROL_RADIUS))
                            .relative()
                            .cursor(CursorStyle::OpenHand)
                            .child(state.bounds.tabs[tab as usize].measure())
                            .text_color(rgb(color))
                            .font_weight(FontWeight::MEDIUM)
                            .border_1()
                            .border_color(transparent_black())
                            .hover(move |el| el.bg(rgb(p.hover)))
                            .when(chosen, |el| el.bg(rgb(p.fill)))
                            .when(keyboard, |el| {
                                el.aria_active_descendant().border_color(rgb(p.ring))
                            })
                            .child(mask(tab.icon(), color))
                            .when(
                                chosen && width >= 124. + 36. * group.tabs.len() as f32,
                                |el| el.child(tab.label()),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |app, e, w, cx| {
                                    app.start_widget_drag(tab, e, w, cx)
                                }),
                            )
                            .on_click(cx.listener(move |app, e: &ClickEvent, w, cx| {
                                if e.is_keyboard() {
                                    app.select_widget(tab, w, cx);
                                }
                            }))
                    })),
            );
        if active == Tab::Outline && rows.has_branches && state.doc.is_some() {
            let expand = !rows.folded.is_empty();
            header = header
                .child(div().w(px(1.)).h(px(18.)).bg(rgb(p.line)))
                .child(
                    icon_button(
                        "outline-fold-all",
                        if expand {
                            "Expand all headings"
                        } else {
                            "Collapse all headings"
                        },
                        if expand {
                            icons::EXPAND_ALL
                        } else {
                            icons::CHEVRONS_CLOSE
                        },
                        p,
                    )
                    .on_click(cx.listener(|app, _, w, cx| {
                        if app.can_use_inspector(cx) && app.inspector.settings.shows(Tab::Outline) {
                            app.select_widget(Tab::Outline, w, cx);
                            app.inspector.fold(None);
                            cx.notify();
                        }
                    })),
                );
        }
        header
    }

    fn inspector_row(
        &self,
        tab: Tab,
        position: usize,
        focused: bool,
        width: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let inspector = &self.inspector;
        let rows = &inspector.panels[tab as usize].rows;
        let index = *rows.visible.get(position)?;
        let item = &rows.items[index];
        let target = inspector.target_for(tab, index)?;
        let current = tab == Tab::Outline && inspector.current == Some(position);
        let cursor = focused && inspector.cursor == Some(Cursor::Row(position));
        let label = if item.label.is_empty() {
            format!("Line {}", item.line + 1)
        } else {
            item.label.clone()
        };
        let hint = format!("{}\nLine {}", label, item.line + 1);
        let indent_limit = (width - 175.).max(0.);
        let indent = if tab == Tab::Checklist {
            TASK_INDENT * (item.depth as f32).min((indent_limit / TASK_INDENT).floor())
        } else {
            (20. * item.depth as f32).min(indent_limit)
        };
        let mut row = row()
            .id(("note-inspector-row", index))
            .role(if tab == Tab::Outline {
                Role::TreeItem
            } else {
                Role::Button
            })
            .aria_label(hint.clone())
            .w_full()
            .overflow_hidden()
            .when(tab != Tab::Links, |el| {
                el.pl(px(6. + indent)).pr(px(6.)).gap(px(5.))
            })
            .rounded(px(metrics::CONTROL_RADIUS))
            .cursor_pointer()
            .border_1()
            .border_color(transparent_black())
            .hover(move |el| el.bg(rgb(p.hover)))
            .when(current, |el| el.bg(rgb(p.fill)))
            .when(cursor, |el| {
                let el = el.aria_active_descendant();
                if tab == Tab::Properties {
                    el.bg(rgb(p.selected))
                } else {
                    el.border_color(rgb(p.ring))
                }
            })
            .on_click(
                cx.listener(move |app, _, w, cx| app.inspector_action(target, Action::Jump, w, cx)),
            );
        let text = |value: String| div().min_w_0().flex_1().truncate().child(value);
        match &item.detail {
            Detail::Heading { level, branch } => {
                let expanded = !rows.folded.contains(&index);
                row = row
                    .h(px(metrics::CONTROL))
                    .group("inspector-heading")
                    .aria_level(item.depth + 1)
                    .aria_selected(current)
                    .aria_description(format!("Heading level {level}"))
                    .relative()
                    .tooltip(tip(hint, p))
                    .children(
                        (0..item.depth)
                            .filter(|i| (*i as f32) * 20. < indent)
                            .map(|i| {
                                div()
                                    .absolute()
                                    .left(px(15. + i as f32 * 20.))
                                    .top_0()
                                    .h_full()
                                    .w(px(1.))
                                    .bg(rgb(p.line))
                            }),
                    )
                    .when(*branch, |el| el.aria_expanded(expanded))
                    .child(branch_toggle(
                        ("outline-branch", index),
                        &label,
                        *branch,
                        expanded,
                        p,
                        cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            app.inspector_action(target, Action::Fold, w, cx);
                        }),
                    ))
                    .child(
                        div()
                            .text_size(px(10.))
                            .font_weight(FontWeight::NORMAL)
                            .flex_shrink_0()
                            .text_color(rgb(p.muted))
                            .child(format!("H{level}")),
                    )
                    .child(text(label))
                    .when(width >= 280., |el| {
                        el.child(
                            div()
                                .text_size(px(metrics::CAPTION))
                                .flex_shrink_0()
                                .text_color(rgb(p.muted))
                                .when(!cursor, |el| {
                                    el.invisible()
                                        .group_hover("inspector-heading", |el| el.visible())
                                })
                                .child(format!("L{}", item.line + 1)),
                        )
                    });
            }
            Detail::Check {
                checked,
                done,
                total,
                ..
            } => {
                let depth = (indent / TASK_INDENT) as usize;
                let progress = format!("{done} of {total} subtasks completed");
                let mut go_to = format!("Go to {label}, line {}", item.line + 1);
                if *total > 0 {
                    go_to.push_str(", ");
                    go_to.push_str(&progress);
                }
                row = row
                    .aria_label(go_to)
                    .relative()
                    .items_start()
                    .min_h(px(metrics::CONTROL))
                    .py(px(3.))
                    .line_height(px(20.))
                    .children(rows.task_guides(index).take(depth).enumerate().filter_map(
                        |(level, continues)| {
                            if !continues && level != 0 {
                                return None;
                            }
                            let left = 16. + (depth - level - 1) as f32 * TASK_INDENT;
                            Some(
                                div()
                                    .absolute()
                                    .left(px(left))
                                    .top_0()
                                    .w(px(1.))
                                    .bg(rgb(p.line))
                                    .when(continues, |line| line.bottom_0())
                                    .when(!continues, |line| line.h(px(14.))),
                            )
                        },
                    ))
                    .when(depth > 0, |row| {
                        row.child(
                            div()
                                .absolute()
                                .left(px(16. + indent - TASK_INDENT))
                                .top(px(13.))
                                .w(px(TASK_INDENT - 9.))
                                .h(px(1.))
                                .bg(rgb(p.line)),
                        )
                    })
                    .when(*total > 0 && indent + TASK_INDENT <= indent_limit, |row| {
                        row.child(
                            div()
                                .absolute()
                                .left(px(16. + indent))
                                .top(px(22.))
                                .bottom_0()
                                .w(px(1.))
                                .bg(rgb(p.line)),
                        )
                    })
                    .child(
                        checkbox_action(
                            ("note-check", index),
                            label.clone(),
                            *checked,
                            !inspector.read_only,
                            p,
                            cx.listener(move |app, _, w, cx| {
                                cx.stop_propagation();
                                app.inspector_action(target, Action::Toggle, w, cx);
                            }),
                        )
                        .tooltip(tip(
                            if inspector.read_only {
                                "Read-only note".to_string()
                            } else if *checked {
                                format!("Reopen {label}")
                            } else {
                                format!("Complete {label}")
                            },
                            p,
                        )),
                    )
                    .child(
                        div()
                            .id("check-label")
                            .min_w_0()
                            .flex_1()
                            .child(label)
                            .tooltip(tip(hint, p))
                            .when(*checked, |el| el.text_color(rgb(p.muted)).line_through()),
                    )
                    .when(*total > 0, |el| {
                        el.child(
                            div()
                                .id("check-progress")
                                .role(Role::Label)
                                .aria_label(progress.clone())
                                .tooltip(tip(progress, p))
                                .flex_shrink_0()
                                .h(px(20.))
                                .line_height(px(metrics::BODY_LINE))
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(p.muted))
                                .px(px(5.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(rgb(p.line))
                                .child(format!("{done}/{total}")),
                        )
                    });
            }
            Detail::Link {
                destination, wiki, ..
            } => {
                let open = if !*wiki
                    && (model::has_scheme(destination)
                        || obim_native_editor::surface::web_link(destination).is_some())
                {
                    icons::ARROW_UP_RIGHT
                } else {
                    icons::ARROW_RIGHT
                };
                let text = link_text(label.clone(), None, p)
                    .id("source-link")
                    .tooltip(tip(format!("{}\nLine {}", destination, item.line + 1), p))
                    .child(div().truncate().child(destination.clone()));
                let action = icon_button(
                    "open-note-link",
                    format!("Open {destination}   ⌥↩"),
                    open,
                    p,
                )
                .aria_label(format!("Open {label}"))
                .on_click(cx.listener(move |app, _, w, cx| {
                    cx.stop_propagation();
                    app.inspector_action(target, Action::Open, w, cx);
                }));
                row = link_row(
                    row,
                    inspector.web.icon(target, item, p, cx),
                    text,
                    Some(action),
                );
            }
            Detail::Property(value) => {
                // Keep the entire value cell, including the trailing edge,
                // available for adding a tag or editing an existing status.
                let name = self
                    .inspector_property_name(&item.label, width, p)
                    .id("property-source")
                    .tooltip(tip(format!("Go to {label} in the note"), p))
                    .when(self.can_find_property(&item.label, cx), |name| {
                        name.child(
                            icon_button(
                                "find-notes-by-property",
                                format!("Find notes by {}   ⌥↩", item.label),
                                icons::SEARCH,
                                p,
                            )
                            .size(px(metrics::COMPACT))
                            .aria_label(format!("Find notes by {}", item.label))
                            .aria_keyshortcuts("Alt+Enter")
                            .on_click(cx.listener(
                                move |app, _, w, cx| {
                                    cx.stop_propagation();
                                    app.inspector_action(target, Action::FindProperty, w, cx);
                                },
                            )),
                        )
                    });
                row = row
                    .min_h(px(metrics::FIELD + 4.))
                    .py(px(1.))
                    .items_start()
                    .aria_label(format!("{label}, {value}"))
                    .aria_description(format!("Go to line {}", item.line + 1))
                    .child(name)
                    .child(self.inspector_property(&item.label, value, p, cx));
            }
        }
        Some(row)
    }

    fn widget_group(
        &self,
        i: usize,
        width: f32,
        height: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let state = &self.inspector;
        let group = &state.settings.groups[i];
        let tab = if state.calendar_only {
            Tab::Calendar
        } else {
            group.active
        };
        let focused = (state.focus.is_focused(w)
            || (tab == Tab::Links
                && self
                    .backlink_field()
                    .is_some_and(|f| f.read(cx).has_focus(w))))
            && (state.calendar_only || tab == state.settings.tab)
            && (tab != Tab::Properties || w.last_input_was_keyboard());
        let panel = &state.panels[tab as usize];
        let (tools, editing_alone) = if tab == Tab::Properties
            && state.doc.is_some()
            && panel.rows.error.is_none()
        {
            let chosen = match state.cursor {
                Some(Cursor::Add(key)) if focused => Some(key),
                _ => None,
            };
            // The pinned header and the group's two borders sit outside the editor.
            let available = (height - dock::HEADER - 2.).max(0.);
            self.inspector_property_tools(&panel.rows.additions, chosen, available, width, p, cx)
        } else {
            (None, false)
        };
        let incoming = tab == Tab::Links && state.backlinks.incoming;
        let count = if editing_alone || incoming {
            0
        } else if tab == Tab::Properties {
            panel.property_order.len()
        } else {
            panel.rows.visible.len()
        };
        let message = if state.mode == EditorMode::PlainText {
            Some("Plain text has no Markdown inspector")
        } else if state.doc.is_none() {
            Some("Inspector unavailable for large notes")
        } else if count == 0 && tools.is_none() {
            Some(panel.rows.error.unwrap_or(tab.empty()))
        } else {
            None
        };
        let host = cx.entity();
        let content = if tab == Tab::Calendar {
            self.task_calendar((width - 30.).max(0.), p, cx)
                .into_any_element()
        } else if incoming {
            self.incoming_links(focused, p, cx)
        } else if let Some(message) = message {
            let hint = if tab == Tab::Links {
                link_hint(message, p)
            } else {
                div().p(px(12.)).text_color(rgb(p.muted)).child(message)
            };
            hint.when(panel.rows.error.is_some(), |el| el.text_color(rgb(p.error)))
                .into_any_element()
        } else if count == 0 {
            div().into_any_element()
        } else if let Some(wrapped) = &panel.wrapped {
            list(wrapped.clone(), move |pos, _, cx| {
                host.update(cx, |app, cx| {
                    let pos = if tab == Tab::Properties {
                        let inspector = &app.inspector;
                        match inspector.panels[tab as usize].property_order.get(pos) {
                            Some(&Cursor::Add(key)) => {
                                let selected =
                                    focused && inspector.cursor == Some(Cursor::Add(key));
                                return app
                                    .inspector_missing_property(key, selected, width, p, cx)
                                    .into_any_element();
                            }
                            Some(&Cursor::Row(i)) => i,
                            None => return div().into_any_element(),
                        }
                    } else {
                        pos
                    };
                    app.inspector_row(tab, pos, focused, width, p, cx)
                        .map_or_else(|| div().into_any_element(), |row| row.into_any_element())
                })
            })
            .size_full()
            .into_any_element()
        } else {
            uniform_list(
                ("inspector-items", tab as usize),
                count,
                move |range, _, cx| {
                    host.update(cx, |app, cx| {
                        range
                            .filter_map(|pos| app.inspector_row(tab, pos, focused, width, p, cx))
                            .collect()
                    })
                },
            )
            .track_scroll(&panel.scroll)
            .size_full()
            .into_any_element()
        };
        let error = state
            .error
            .filter(|(owner, _)| *owner == tab)
            .map(|(_, message)| message)
            .or((tab == state.settings.tab && state.storage_error)
                .then_some("Could not save inspector preferences."));
        column()
            .id(("widget-group", i))
            .relative()
            .w_full()
            .h(px(height))
            .flex_shrink_0()
            .overflow_hidden()
            .child(state.bounds.groups[i].measure())
            .bg(rgb(p.panel))
            .rounded(px(18.))
            .border_1()
            .border_color(rgb(p.line))
            .child(self.inspector_tabs(group, width, focused, p, cx))
            .when(tab == Tab::Links, |el| {
                el.child(self.link_directions(p, w, cx))
            })
            .children(tools)
            .when_some(error, |el, error| {
                el.child(
                    error_message("inspector-error", error, p)
                        .px(px(12.))
                        .pb(px(6.)),
                )
            })
            .child(
                div()
                    .id("widget-view")
                    .relative()
                    .role(if tab == Tab::Outline {
                        Role::Tree
                    } else {
                        Role::TabPanel
                    })
                    .aria_label(tab.label())
                    .min_h_0()
                    .flex_1()
                    .px(px(6.))
                    .pb(px(8.))
                    .overflow_hidden()
                    .child(content)
                    .when(
                        tab != Tab::Calendar && count > 0 && message.is_none(),
                        |view| {
                            let key = ("widget-scrollbar", tab as usize);
                            view.child(if let Some(rows) = &panel.wrapped {
                                VerticalScrollbar::list(key, rows, p.dark())
                            } else {
                                VerticalScrollbar::uniform(key, &panel.scroll, p.dark())
                            })
                        },
                    ),
            )
    }

    pub(in crate::standalone) fn inspector_view(
        &self,
        width: f32,
        available: f32,
        overlay: bool,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.inspector;
        let frame = crate::standalone::chrome::WORKSPACE_INSET;
        let bottom = crate::standalone::chrome::bottom_inset(self.chrome.focused());
        let inner = available - frame - bottom;
        let heights = if state.calendar_only {
            vec![inner.max(dock::MIN_PANE)]
        } else {
            state.heights(inner.max(dock::minimum_height(state.settings.groups.len())))
        };
        let mut stack = body(p)
            .id("note-inspector")
            .role(Role::Group)
            .aria_label("Note inspector")
            .track_focus(&state.focus)
            .on_key_down(cx.listener(Self::inspector_key))
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&state.stack);
        if let Some(tree) = &state.json {
            stack = stack.child(self.json_widget(tree, width, p, w, cx));
        } else {
            for (i, h) in heights.into_iter().enumerate() {
                if i > 0 {
                    stack = stack.child(self.widget_divider(i - 1, p, cx));
                }
                stack = stack.child(self.widget_group(i, width, h, p, w, cx));
            }
        }
        div()
            .relative()
            .flex_shrink_0()
            .w(px(width))
            .h_full()
            .bg(rgb(p.outside))
            .p(px(frame))
            .pb(px(bottom))
            .when(overlay, |el| {
                el.absolute()
                    .top_0()
                    .when(self.explorer.right, |el| el.left_0())
                    .when(!self.explorer.right, |el| el.right_0())
                    .occlude()
                    .shadow_md()
            })
            .child(stack)
            .child(VerticalScrollbar::scroll(
                "inspector-stack-scrollbar",
                &state.stack,
                p.dark(),
            ))
            .when(!self.chrome.focused(), |el| {
                el.child(self.keyboard_target(
                    crate::standalone::chrome::KeyTarget::Inspector,
                    self.inspector_divider(width, cx).tooltip(tip(
                        "Drag to resize\nDouble-click to reset\nPress F8 to resize with the keyboard",
                        p,
                    )),
                    p,
                    cx,
                ))
            })
    }
}
