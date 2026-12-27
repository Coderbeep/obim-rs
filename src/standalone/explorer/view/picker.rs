use super::*;
mod property_filter;
use crate::standalone::explorer::{
    search::{Filter, Hit, Match, OpenMode, Picker, ToolbarTarget},
    tasks::Status,
};
use obim_native_editor::ui::search as search_ui;

use accesskit::Toggled;

const HIT: f32 = 56.;
const WITH_EXCERPT: f32 = 80.;

fn row_height(hit: &Hit, compact: bool) -> f32 {
    if compact {
        metrics::COMPACT
    } else if hit.matched.excerpt().is_some() {
        WITH_EXCERPT
    } else {
        HIT
    }
}

// Keep the match visible when the popup narrows. Leave space for the icon
// and the text after the match. The full excerpt remains the
// accessible description and doesn't need to be reread on a resize.
fn visible_excerpt(text: &str, query: Option<&regex::Regex>, width: f32) -> String {
    let Some(found) = query.and_then(|query| query.find(text)) else {
        return text.to_owned();
    };
    let budget = ((width - 210.) / 15.).clamp(2., 32.) as usize;
    let before = &text[..found.start()];
    let Some((i, ch)) = before.char_indices().rev().nth(budget) else {
        return text.to_owned();
    };
    let mut start = i + ch.len_utf8();
    if !ch.is_whitespace()
        && let Some(offset) = before[start..].find(char::is_whitespace)
    {
        start += offset;
    }
    format!("…{}", text[start..].trim_start())
}

// Remove the shared directory so paths that differ only deep in the tree
// reveal the distinguishing component at the start of the compact row.
fn compact_path_label(hit: &Hit, matches: &[Hit]) -> Option<String> {
    let path = hit.item.path.as_ref();
    let label = hit.label();
    let siblings = matches
        .iter()
        .filter(|other| other.item.path != hit.item.path && other.label() == label)
        .collect::<Vec<_>>();
    if siblings.is_empty() {
        return None;
    }
    let shared = path.parent()?.ancestors().find(|ancestor| {
        siblings
            .iter()
            .all(|other| other.item.path.starts_with(ancestor))
    })?;
    Some(path.strip_prefix(shared).ok()?.display().to_string())
}

fn result_title(hit: &Hit, matches: &[Hit], compact: bool) -> String {
    if compact {
        return compact_path_label(hit, matches).unwrap_or_else(|| hit.label());
    }
    let path = hit.item.path.as_ref();
    let label = hit.label();
    if hit.item.kind == Kind::Note
        && matches.iter().any(|other| {
            other.item.path != hit.item.path
                && other.item.path.parent() == path.parent()
                && other.label() == label
        })
    {
        return path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }
    label
}

fn parent_label(path: &Path) -> Option<String> {
    path.parent().map(folder_caption)
}

fn task_label(status: Status) -> Option<&'static str> {
    match status {
        Status::Done => Some("Completed"),
        Status::Cancelled => Some("Cancelled"),
        Status::Open | Status::Plain => None,
    }
}

fn match_label(matched: &Match, title: &str, query: Option<&regex::Regex>) -> Option<&'static str> {
    match matched {
        Match::Direct | Match::Fuzzy => Some("Title or path"),
        Match::Content(_) | Match::Yaml(_) => Some("Contents"),
        Match::Property(_) => Some("Property"),
        Match::Day(_) => Some("Daily note"),
        Match::Both(_) if query.is_some_and(|q| q.is_match(title)) => Some("Title + contents"),
        Match::Both(_) => Some("Path + contents"),
        Match::Recent => Some("Recent"),
        Match::Folder => None,
    }
}

impl AppView {
    fn highlighted(&self, text: String, p: Palette) -> StyledText {
        let Some(picker) = &self.explorer.picker else {
            return StyledText::new(text);
        };
        let matches = picker.match_ranges(&text);
        search_ui::highlighted(text, matches, p)
    }

    fn hit_row(
        &self,
        index: usize,
        hit: &Hit,
        show_match_kind: bool,
        row: Size<f32>,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Size { width, height } = row;
        let compact = height < HIT;
        let path = hit.item.path.as_ref();
        let full_path = if path.as_os_str().is_empty() {
            self.explorer
                .root()
                .map_or_else(|| hit.label(), |root| root.display().to_string())
        } else {
            path.display().to_string()
        };
        let picker = self.explorer.picker.as_ref();
        let enabled = picker.is_some_and(Picker::rows_ready);
        let selected = picker.is_some_and(|p| p.cursor == index);
        let matches = picker.map_or(&[][..], |p| p.results.as_slice());
        let query = picker.and_then(|p| p.highlight.as_ref());
        let title = result_title(hit, matches, compact);
        let extension = path
            .extension()
            .filter(|_| !compact && width >= 400. && !hit.item.kind.branch())
            .and_then(|ext| ext.to_str())
            .filter(|ext| !ext.is_empty() && ext.chars().count() <= 10)
            .map(str::to_uppercase);
        let display_title = if extension.is_some() {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            title.clone()
        };
        let yaml = matches!(hit.matched, Match::Yaml(_) | Match::Property(_));
        let folder = matches!(hit.matched, Match::Folder);
        let reason = match_label(&hit.matched, &title, query);
        let status = task_label(hit.status);
        let visible_status = status.filter(|_| !compact && width >= 260.);
        let visible_reason = reason.filter(|_| show_match_kind && !compact);
        let excerpt = hit.matched.excerpt();
        let parent = parent_label(path);
        let mut description = match excerpt {
            Some(text) if yaml => format!("{full_path}, YAML, {text}"),
            Some(text) => format!("{full_path}, {text}"),
            None => full_path.clone(),
        };
        if let Some(label) = status {
            description.push_str(", ");
            description.push_str(label);
        }
        let mut tooltip = if let Some(text) = excerpt {
            format!("{full_path}\n{text}")
        } else {
            full_path
        };
        if let Some(label) = reason.filter(|_| visible_reason.is_none()) {
            description.push_str(", ");
            description.push_str(label);
            tooltip.push('\n');
            tooltip.push_str(label);
        }
        if let Some(label) = status {
            tooltip.push('\n');
            tooltip.push_str(label);
        }
        let visible = excerpt.map(|text| {
            let reserved =
                if visible_reason.is_some() { 110. } else { 0. } + if yaml { 46. } else { 0. };
            visible_excerpt(text, query, width - reserved)
        });
        let icon = if hit.status == Status::Done && visible_status.is_none() {
            mask(icons::CHECK, p.muted).into_any_element()
        } else if hit.status == Status::Cancelled && visible_status.is_none() {
            mask(icons::CLOSE, p.muted).into_any_element()
        } else if hit.status != Status::Plain {
            mask(icons::TASK, p.muted).into_any_element()
        } else if hit.item.kind == Kind::Folder {
            mask(icons::FOLDER, p.muted).into_any_element()
        } else {
            glyph(hit.item.kind, false, p).into_any_element()
        };
        let target = hit.item.clone();
        let hover = target.clone();
        div()
            .id(hit.item.path.clone())
            .w_full()
            .role(Role::ListBoxOption)
            .aria_label(title.clone())
            .aria_description(description)
            .aria_selected(selected)
            .when(selected, |row| {
                row.bg(rgb(p.selected)).when(
                    enabled
                        && picker.is_none_or(|p| {
                            p.toolbar.is_none()
                                && p.scope.as_ref().is_none_or(|s| s.selected.is_none())
                        }),
                    |row| row.aria_active_descendant(),
                )
            })
            .h(px(height))
            .flex()
            .items_center()
            .gap(px(if compact { 6. } else { 12. }))
            .rounded(px(9.))
            .px(px(if compact { 6. } else { 12. }))
            .when(enabled, |row| {
                row.tooltip(tip(tooltip, p)).on_mouse_move(cx.listener(
                    move |app, _: &MouseMoveEvent, _, cx| {
                        if let Some(picker) = &mut app.explorer.picker
                            && (picker.cursor != index || picker.toolbar.is_some())
                            && picker.current_row(index, &hover)
                        {
                            picker.toolbar = None;
                            picker.cursor = index;
                            picker.retain_selection();
                            cx.notify();
                        }
                    },
                ))
            })
            .when(enabled && target.kind.opens(), |el| {
                let item = target.clone();
                el.on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |app, _, w, cx| {
                        if app
                            .explorer
                            .picker
                            .as_ref()
                            .is_some_and(|p| p.current_row(index, &item))
                        {
                            app.activate_hit(index, OpenMode::NewTab, w, cx);
                            cx.stop_propagation();
                        }
                    }),
                )
            })
            .on_click_if(
                enabled,
                cx.listener(move |app, event: &ClickEvent, w, cx| {
                    if app
                        .explorer
                        .picker
                        .as_ref()
                        .is_some_and(|p| p.current_row(index, &target))
                    {
                        let mode = if event.modifiers().alt {
                            OpenMode::PreferExisting
                        } else {
                            OpenMode::Current
                        };
                        app.activate_hit(index, mode, w, cx);
                    }
                }),
            )
            // Keep the retained rows at full contrast while disabling clicks.
            .when(!enabled, |row| row.opacity(1.))
            .child(
                div()
                    .w(px(20.))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .child(icon),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(metrics::DIALOG_TEXT))
                                    .line_height(px(20.))
                                    .child(self.highlighted(display_title, p)),
                            )
                            .when_some(extension, |row, ext| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(rgb(p.muted))
                                        .text_size(px(metrics::CAPTION))
                                        .child(self.highlighted(ext, p)),
                                )
                            })
                            .when_some(visible_status, |row, label| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .rounded(px(metrics::SMALL_RADIUS))
                                        .bg(rgb(p.page))
                                        .px(px(5.))
                                        .text_color(rgb(p.muted))
                                        .text_size(px(metrics::CAPTION))
                                        .child(label),
                                )
                            }),
                    )
                    .when_some(parent.filter(|_| !compact), |row, subtitle| {
                        row.child(
                            div()
                                .truncate()
                                .text_color(rgb(p.muted))
                                .text_size(px(metrics::DETAIL))
                                .line_height(px(metrics::BODY_LINE))
                                .child(self.highlighted(subtitle, p)),
                        )
                    })
                    .when_some(visible.filter(|_| !compact), |row, excerpt| {
                        row.child(
                            div()
                                .truncate()
                                .text_color(rgb(p.muted))
                                .text_size(px(metrics::DETAIL))
                                .line_height(px(metrics::BODY_LINE))
                                .child(self.highlighted(excerpt, p)),
                        )
                    }),
            )
            .when(yaml || folder || visible_reason.is_some(), |row| {
                row.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(7.))
                        .text_size(px(metrics::DETAIL))
                        .text_color(rgb(p.muted))
                        .when(yaml, |meta| meta.child("YAML"))
                        .when(folder, |meta| meta.child("Folder"))
                        .when_some(visible_reason, |meta, reason| meta.child(reason)),
                )
            })
            .into_any_element()
    }

    fn search_toggle(
        &self,
        filter: Filter,
        selected: bool,
        tight: bool,
        height: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let focused = self.explorer.picker.as_ref().and_then(|p| p.toolbar)
            == Some(ToolbarTarget::Category(filter));
        Button::Ghost
            .control(("search-filter", filter as usize), filter.name(), p)
            .aria_toggled(Toggled::from(selected))
            .when(focused, |el| {
                el.aria_active_descendant().relative().child(focus_ring(p))
            })
            .h(px(height))
            .px(px(if tight { 4. } else { 9. }))
            .text_size(px(if tight {
                metrics::CAPTION
            } else {
                metrics::BODY
            }))
            .font_weight(FontWeight::MEDIUM)
            .when(selected, |el| el.bg(rgb(p.selected)))
            .on_click(cx.listener(move |app, _, w, cx| app.filter_search(Some(filter), w, cx)))
            .child(filter.name())
    }

    fn completed_task_filter(
        &self,
        checked: bool,
        tight: bool,
        height: f32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let focused = self.explorer.picker.as_ref().and_then(|p| p.toolbar)
            == Some(ToolbarTarget::HideCompleted);
        checkbox_row(
            "quick-open-hide-completed",
            "Hide completed tasks",
            checked,
            p,
        )
        .aria_keyshortcuts("Control+Shift+H")
        .when(focused, |el| {
            el.aria_active_descendant().relative().child(focus_ring(p))
        })
        .tooltip(tip("Hide completed tasks  ⌃⇧H", p))
        .h(px(height))
        .px(px(7.))
        .text_size(px(metrics::BODY))
        .child(if tight {
            "Hide done"
        } else {
            "Hide completed tasks"
        })
        .on_click(cx.listener(|app, _, w, cx| app.filter_search(None, w, cx)))
    }

    pub(super) fn picker_view(
        &self,
        picker: &Picker,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let moving = !picker.moving.is_empty();
        let count = picker.results.len();
        let viewport_width = zoom::base(w.viewport_size().width);
        let narrow = viewport_width < 550.;
        let viewport_height = zoom::base(w.viewport_size().height);
        let small = viewport_height < 360.;
        let mobile = viewport_width <= 760.;
        let surface = CommandSurface::new(viewport_width, viewport_height);
        let CommandSurface {
            width,
            query_height,
            short,
            ..
        } = surface;
        let tight = width < 232.;
        let stacked_filters = width < 420.;
        let normal_inset = if moving { 0. } else { search_ui::LIST_INSET };
        let pages = picker.scope_pages();
        let show_heading =
            pages.is_some() || picker.warning.is_some() || !small && (moving || count > 0);
        let inset = if short { 0. } else { normal_inset };
        let filter_height = if short { 20. } else { 27. };
        let filters_height = match (short, stacked_filters) {
            (true, true) => 43.,
            (true, false) => 25.,
            (false, true) => 72.,
            (false, false) => 44.,
        };

        let header = query_height + if moving { 0. } else { filters_height };
        let chrome = 2.
            + header
            + 2. * inset
            + if show_heading { 36. } else { 0. }
            + if small { 0. } else { search_ui::FOOTER_HEIGHT };
        let compact_rows = surface.room(viewport_height) - chrome < WITH_EXCERPT;
        let min_row = if compact_rows { metrics::COMPACT } else { HIT };
        let desired = if count == 0 {
            160.
        } else {
            // Stop measuring once even the shortest rows would fill the card.
            let limit = (search_ui::MAX_RESULTS_HEIGHT / min_row).ceil() as usize;
            picker
                .results
                .iter()
                .take(limit)
                .map(|hit| row_height(hit, compact_rows))
                .sum::<f32>()
        };
        let rows_height = surface.results_height(viewport_height, chrome, desired, min_row);
        let height = chrome + rows_height;
        let heading = match picker.moving.as_slice() {
            [] if let Some((start, total)) = pages => {
                format!("{}–{} of {total} notes", start + 1, start + count)
            }
            [] if picker.scope_result_count().is_some() => {
                if picker.scope.as_ref().is_some_and(|s| s.days()) {
                    "Newest first".to_owned()
                } else {
                    "Matching notes".to_owned()
                }
            }
            [] => picker.section_label(narrow).to_owned(),
            _ if width >= 440. => "Choose a destination".to_string(),
            [item] => format!("Move “{}”", item.label()),
            items => format!("Move {} items", items.len()),
        };
        let action = if moving {
            "Move"
        } else if picker
            .results
            .get(picker.cursor)
            .is_some_and(|hit| !hit.item.kind.opens())
        {
            "Reveal"
        } else {
            "Open"
        };
        let host = cx.entity();
        let hits = if count == 0 {
            let (summary, help) = picker.empty_copy();
            div()
                .id("quick-open-feedback")
                .role(Role::Status)
                .aria_label(summary.clone())
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .px(px(10.))
                .text_center()
                .text_color(rgb(p.muted))
                .when(rows_height >= 108., |row| {
                    row.child(mask(icons::SEARCH, p.muted))
                })
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child(summary),
                )
                .when(!help.is_empty() && rows_height >= 80., |el| {
                    el.child(muted(help, p).max_w(px(360.)))
                })
                .into_any_element()
        } else {
            let field = picker.field.entity_id();
            list(picker.scroll.clone(), move |i, _, cx| {
                host.update(cx, |app, cx| {
                    let Some(picker) = app
                        .explorer
                        .picker
                        .as_ref()
                        .filter(|p| p.field.entity_id() == field)
                    else {
                        return div().into_any_element();
                    };
                    let Some(hit) = picker.results.get(i) else {
                        return div().into_any_element();
                    };
                    app.hit_row(
                        i,
                        hit,
                        !mobile,
                        size(width, row_height(hit, compact_rows)),
                        p,
                        cx,
                    )
                })
            })
            .size_full()
            .into_any_element()
        };
        let filters = div()
            .h(px(match (short, stacked_filters) {
                (true, true) => 21.,
                (false, true) => 32.,
                (_, false) => filters_height - 1.,
            }))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(if stacked_filters { 2. } else { 4. }))
            .when_some(picker.scope.as_ref(), |row, scope| {
                row.child(property_filter::chip(
                    scope,
                    picker.field.entity_id(),
                    width,
                    filter_height,
                    p,
                    cx,
                ))
            })
            .when(picker.scope.is_none(), |row| {
                row.children(Filter::VALUES.into_iter().map(|filter| {
                    self.search_toggle(filter, picker.filter == filter, tight, filter_height, p, cx)
                }))
            })
            .when(!stacked_filters, |row| {
                row.child(div().mx(px(3.)).w(px(1.)).h(px(17.)).bg(rgb(p.line)))
                    .child(self.completed_task_filter(
                        picker.hide_done,
                        tight,
                        filter_height,
                        p,
                        cx,
                    ))
            })
            .when(!narrow, |row| {
                let (number, mut label) = picker.status();
                if label == "Recently opened" && count == 0 {
                    label = "Workspace search";
                }
                // Keep the units digit in place across 10 → 9 and the
                // change from “2 results” to “1 result”.
                row.child(
                    div()
                        .id("quick-open-status")
                        .role(Role::Status)
                        .aria_label(
                            number.map_or_else(|| label.to_owned(), |n| format!("{n} {label}")),
                        )
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .justify_end()
                        .items_center()
                        .gap(px(3.))
                        .text_size(px(metrics::DETAIL))
                        .text_color(rgb(p.muted))
                        .when_some(number, |row, n| {
                            row.child(
                                div()
                                    .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
                                    .child(n.to_string()),
                            )
                        })
                        .child(
                            div()
                                .when(number.is_some(), |unit| unit.w(px(40.)))
                                .truncate()
                                .child(label),
                        ),
                )
            });
        let toolbar = div()
            .h(px(filters_height))
            .flex_shrink_0()
            .px(px(if tight { 6. } else { 12. }))
            .when(stacked_filters && !short, |toolbar| toolbar.pt(px(3.)))
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(rgb(p.line))
            .child(filters)
            .when(stacked_filters, |toolbar| {
                toolbar.child(
                    self.completed_task_filter(picker.hide_done, tight, filter_height, p, cx)
                        .self_start(),
                )
            });
        let shortcut = self.chrome.bindings.label(&menus::QuickOpen);
        let query = search_ui::header(icons::SEARCH, px(query_height), tight, p)
            .capture_any_mouse_down(cx.listener(|app, _, _, cx| {
                if let Some(picker) = &mut app.explorer.picker
                    && picker.toolbar.take().is_some()
                {
                    cx.notify();
                }
            }))
            .when(picker.has_parent_actions() && width >= 248., |row| {
                let id = picker.field.entity_id();
                row.child(
                    Button::Ghost
                        .control("return-to-actions", "Back to actions", p)
                        .tooltip(tip("Back to actions  Esc", p))
                        .size(px(metrics::COMPACT))
                        .px_0()
                        .child(icons::Direction::Left.arrow(p.muted, px(15.)))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if let Some(current) = &app.explorer.picker
                                && current.has_parent_actions()
                                && current.field.entity_id() == id
                                && current.field.read(cx).input.marked().is_none()
                                && !current.field.read(cx).context_menu_open(cx)
                            {
                                app.leave_picker(w, cx);
                            }
                        })),
                )
            })
            .when(moving && width >= 440., |row| {
                let summary = match picker.moving.as_slice() {
                    [item] => item
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    selection => format!("{} items", selection.len()),
                };
                row.child(search_ui::scope(
                    "Move",
                    Some(summary),
                    px(width * 0.38 - 66.),
                    p,
                ))
            })
            .child(field_content(picker.field.clone()))
            .when(
                !moving
                    && !narrow
                    && picker.scope.is_none()
                    && !picker.has_query()
                    && !shortcut.is_empty(),
                |row| row.child(keycap(shortcut, p)),
            )
            .when(picker.has_query(), |row| {
                row.child(
                    icon_button("clear-file-search", "Clear search", icons::CLOSE, p)
                        .when(short, |el| el.size(px(metrics::COMPACT)))
                        .on_click(cx.listener(|app, _, w, cx| app.clear_file_search(w, cx))),
                )
            });
        let footer = search_ui::footer(p)
            .justify_end()
            .when(!narrow, |el| {
                el.child(keycap("↑↓", p))
                    .child("Navigate")
                    .child(div().w(px(5.)))
            })
            .when(!moving && !narrow, |el| {
                el.child(keycap("Tab", p))
                    .child(if picker.scope.as_ref().is_some_and(|s| s.days()) {
                        "Period"
                    } else if picker.scope.is_some() {
                        "Value"
                    } else {
                        "Filter"
                    })
                    .child(div().w(px(5.)))
            })
            .child(keycap("↵", p))
            .child(action)
            .when(!moving && !narrow && count > 0 && action == "Open", |el| {
                el.child(div().w(px(5.)))
                    .child(keycap("⌘ ↵", p))
                    .child("New tab")
            })
            .child(div().w(px(5.)))
            .child(keycap("esc", p))
            .child("Close");
        let card = surface
            .card(
                "file-picker",
                if moving {
                    "Move to folder"
                } else if picker.scope.as_ref().is_some_and(|s| s.days()) {
                    "Review daily notes"
                } else if picker.scope.is_some() {
                    "Find notes by property"
                } else {
                    "Search files"
                },
                p,
            )
            .h(px(height))
            // The application binds ⌘Return to a line edit. In Quick Open it
            // opens a new tab, even while the next search is still pending.
            .on_action(cx.listener(|app, _: &menus::BlankLine, w, cx| {
                app.open_picker_selection(OpenMode::NewTab, w, cx)
            }))
            .capture_key_down(cx.listener(Self::capture_picker_key))
            .on_key_down(cx.listener(Self::picker_key))
            .child(query)
            .when(!moving, |el| el.child(toolbar))
            .when(show_heading, |el| {
                el.child(
                    div()
                        .h(px(36.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .px(px(16.))
                        .gap(px(12.))
                        .text_size(px(metrics::DETAIL))
                        .text_color(rgb(p.muted))
                        .font_weight(FontWeight::MEDIUM)
                        .when(picker.warning.is_none(), |el| {
                            el.child(div().flex_1().min_w_0().truncate().child(heading))
                        })
                        .when_some(picker.warning.clone(), |el, warning| {
                            el.child(
                                div()
                                    .id("quick-open-warning")
                                    .role(Role::Alert)
                                    .aria_label(warning.clone())
                                    .tooltip(tip(warning.clone(), p))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(rgb(p.error))
                                    .child(warning),
                            )
                        })
                        .when_some(pages, |el, (start, total)| {
                            el.child(property_filter::pages(
                                picker.field.entity_id(),
                                start > 0,
                                start + count < total,
                                p,
                                cx,
                            ))
                        }),
                )
            })
            .child(
                search_ui::results("file-choices", "Results", px(rows_height), px(inset))
                    .child(hits)
                    .when(count > 0, |view| {
                        view.child(VerticalScrollbar::list(
                            "search-results-scrollbar",
                            &picker.scroll,
                            p.dark(),
                        ))
                    }),
            )
            .when(!small, |el| el.child(footer));
        #[cfg(feature = "markdown-check")]
        let card = card.relative().child(picker.bounds.measure());
        let overlay = surface
            .overlay(p)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, w, cx| {
                    app.close_picker(w, cx);
                    cx.stop_propagation();
                }),
            )
            .child(card);
        picker.opening.wrap(overlay, picker.field.entity_id())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Arc, Hit, Item, Kind, Match, Path, Status, compact_path_label, match_label, parent_label,
        result_title, visible_excerpt,
    };

    #[test]
    fn quick_open_result_context_uses_parent_and_real_match_kind() {
        assert_eq!(
            parent_label(Path::new("Archive/2026/Field guide.pdf")).as_deref(),
            Some("Archive/2026")
        );
        assert_eq!(
            parent_label(Path::new("Guide.md")).as_deref(),
            Some("Workspace root")
        );
        assert_eq!(
            parent_label(Path::new("Workspace root/Guide.md")).as_deref(),
            Some("./Workspace root")
        );
        assert_eq!(parent_label(Path::new("")), None);
        assert_eq!(super::task_label(Status::Done), Some("Completed"));
        assert_eq!(super::task_label(Status::Cancelled), Some("Cancelled"));
        assert_eq!(super::task_label(Status::Open), None);
        let label = |matched: &Match| match_label(matched, "Sky", None);
        assert_eq!(label(&Match::Direct), Some("Title or path"));
        assert_eq!(label(&Match::Fuzzy), Some("Title or path"));
        assert_eq!(label(&Match::Content("sky".into())), Some("Contents"));
        assert_eq!(label(&Match::Yaml("sky".into())), Some("Contents"));
        assert_eq!(label(&Match::Recent), Some("Recent"));
        assert_eq!(label(&Match::Folder), None);
    }

    #[test]
    fn quick_open_distinguishes_matching_titles_from_parent_paths_with_excerpts() {
        let query = regex::Regex::new("(?i)observ").unwrap();
        let matched = Match::Both("An observing session".into());
        assert_eq!(
            match_label(&matched, "Observing plan", Some(&query)),
            Some("Title + contents")
        );
        assert_eq!(
            match_label(&matched, "December", Some(&query)),
            Some("Path + contents")
        );
    }
    #[test]
    fn narrow_excerpts_preserve_the_query_and_char_boundaries() {
        let q = regex::Regex::new("planet").unwrap();
        let text = "🌌 Sun, Moon and other celestial bodies can occlude a planet near the horizon";
        let narrow = visible_excerpt(text, Some(&q), 398.);
        let wide = visible_excerpt(text, Some(&q), 672.);
        assert_eq!(narrow, "…occlude a planet near the horizon");
        assert!(wide.len() > narrow.len());
        assert_eq!(visible_excerpt("a planet", Some(&q), 398.), "a planet");
        let text = format!("{}planet", "🌠".repeat(90));
        assert_eq!(visible_excerpt(&text, Some(&q), 240.), "…🌠🌠planet");
    }

    #[test]
    fn quick_open_compact_labels_disambiguate_matching_pdf_and_folder_names() {
        let hit = |path: &str, kind| Hit {
            item: Item {
                path: Arc::from(Path::new(path)),
                kind,
                inode: None,
                notes_inode: None,
            },
            status: Status::Plain,
            matched: Match::Direct,
        };
        let pdfs = [
            hit("Papers/A/Archive/Sky.pdf", Kind::Pdf),
            hit("Papers/B/Archive/Sky.pdf", Kind::Pdf),
            hit("Papers/A/Archive/Atlas.pdf", Kind::Pdf),
        ];
        assert_eq!(
            compact_path_label(&pdfs[0], &pdfs).as_deref(),
            Some("A/Archive/Sky.pdf")
        );
        assert_eq!(
            compact_path_label(&pdfs[1], &pdfs).as_deref(),
            Some("B/Archive/Sky.pdf")
        );
        assert_eq!(compact_path_label(&pdfs[2], &pdfs), None);
        assert_eq!(result_title(&pdfs[0], &pdfs, false), "Sky.pdf");

        let notes = [
            hit("Papers/Sky.md", Kind::Note),
            hit("Papers/Sky.markdown", Kind::Note),
        ];
        assert_eq!(result_title(&notes[0], &notes, false), "Sky.md");
        assert_eq!(result_title(&notes[1], &notes, false), "Sky.markdown");

        let folders = [
            hit("Work/2025/Archive", Kind::Folder),
            hit("Work/2026/Archive", Kind::Folder),
        ];
        assert_eq!(
            compact_path_label(&folders[1], &folders).as_deref(),
            Some("2026/Archive")
        );
    }
}
