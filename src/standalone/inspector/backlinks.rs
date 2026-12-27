//! The Links widget owns one short-lived view of incoming references.
//! Only a published page for the current note and drafts is actionable.
mod filter;
#[cfg(all(test, feature = "markdown-check"))]
mod tests;
use super::*;
use crate::standalone::explorer::{Backlink, BacklinkScan, BacklinkVersion, Folder};
use accesskit::Role;
use obim_native_editor::ui::search::highlighted;
use regex::Regex;
use std::{path::Path, sync::Arc, time::Duration};

#[derive(Default)]
pub(super) struct State {
    pub incoming: bool,
    filter: Option<filter::Filter>,
    list: Option<Incoming>,
}

struct Incoming {
    owner: EntityId,
    folder: Arc<Folder>,
    target: Arc<Path>,
    version: BacklinkVersion,
    scan: Option<Task<()>>,
    rows: Arc<[Backlink]>,
    incomplete: bool,
    page: Option<Page>,
}

// Publish the rows, their filtered indices, highlights and count together.
// A refresh can replace the source rows before its filter has finished.
pub(super) struct Page {
    pub(super) rows: Arc<[Backlink]>,
    shown: Arc<[usize]>,
    pub(super) scroll: ListState,
    incomplete: bool,
    pattern: Option<Regex>,
    too_long: bool,
    expiry: Option<Task<()>>,
}

// Both the settled list and keys issued during filtering use these rules.
fn next_row(key: &str, cursor: Option<usize>, last: usize) -> Option<usize> {
    match key {
        "home" => Some(0),
        "end" => Some(last),
        "down" => Some(cursor.map_or(0, |i| (i + 1).min(last))),
        "up" => cursor.and_then(|i| i.checked_sub(1)),
        "pageup" => Some(cursor.unwrap_or(0).saturating_sub(5)),
        "pagedown" => Some((cursor.unwrap_or(0) + 5).min(last)),
        _ => cursor,
    }
}

impl State {
    pub(super) fn page(&self) -> Option<&Page> {
        self.list.as_ref()?.page.as_ref()
    }

    pub(super) fn filtering(&self) -> bool {
        self.filter.as_ref().is_some_and(|f| f.pending.is_some())
    }

    // A nonempty filter always starts on its first match. Re-entering
    // this widget clears the shared cursor, and replacing a query by
    // identical text need not advance the editor revision.
    fn active_row(&self, cursor: Option<Cursor>) -> Option<usize> {
        match cursor {
            Some(Cursor::Row(i)) => Some(i),
            _ => self.page()?.pattern.as_ref().map(|_| 0),
        }
    }
}

impl Incoming {
    fn ready(&self, app: &AppView, cx: &App) -> bool {
        self.owner == app.editor.entity_id()
            && self.scan.is_none()
            && !app.inspector.backlinks.filtering()
            && self.version.current(app, cx)
    }

    fn publish(&mut self, scan: Option<BacklinkScan>) {
        self.scan = None;
        self.incomplete = scan.as_ref().is_none_or(|s| s.incomplete);
        self.version.published(!self.incomplete);
        self.rows = scan.unwrap_or_default().rows.into();
    }
}

impl AppView {
    pub(in crate::standalone) fn can_show_backlinks(&self) -> bool {
        !self.tasks.shown
            && self
                .explorer
                .root()
                .and_then(|root| Self::note_key(&self.file, root))
                .is_some_and(|key| self.explorer.current.as_ref() == Some(&key))
    }

    pub(in crate::standalone) fn show_backlinks(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_use_inspector(cx) {
            return;
        }
        if !self.can_show_backlinks() {
            Self::error(
                "Backlinks unavailable",
                "Open a Markdown note saved in this workspace.",
                w,
                cx,
            );
            return;
        }
        self.inspector.backlinks.incoming = true;
        if self.inspector.visible {
            self.select_widget(Tab::Links, w, cx);
        } else {
            self.inspector.settings.activate(Tab::Links);
            self.toggle_inspector(true, w, cx);
            if self.chrome.focused() {
                self.save_inspector(cx);
            }
        }
    }

    fn set_link_direction(&mut self, incoming: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.can_use_inspector(cx)
            && self.inspector.visible
            && self.inspector.settings.shows(Tab::Links)
        {
            let state = &mut self.inspector.backlinks;
            if state.incoming && !incoming {
                // Keep a finished scan for this note, but retire the filter
                // and page identity so an old activation cannot follow us back.
                state.filter = None;
                if let Some(list) = &mut state.list {
                    if list.scan.is_some() || list.incomplete {
                        state.list = None;
                    } else {
                        list.show_all();
                    }
                }
            }
            state.incoming = incoming;
            self.select_widget(Tab::Links, w, cx);
        }
    }

    pub(super) fn prepare_backlinks(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let panel = &self.inspector;
        let active = panel.visible
            && !panel.calendar_only
            && panel.json.is_none()
            && panel.settings.shows(Tab::Links)
            && (panel.backlinks.incoming || panel.backlinks.list.is_some())
            && self.can_show_backlinks();
        let owner = self.editor.entity_id();
        let same = active
            && panel.backlinks.list.as_ref().is_some_and(|l| {
                l.owner == owner
                    && Some(l.target.as_ref()) == self.file.path.as_deref()
                    && self
                        .explorer
                        .folder
                        .as_ref()
                        .is_some_and(|f| Arc::ptr_eq(f, &l.folder))
            });
        if !same {
            if self
                .backlink_field()
                .is_some_and(|field| field.read(cx).has_focus(w))
            {
                if active {
                    w.focus(&panel.focus, cx);
                } else {
                    self.return_to_editor(w, cx);
                }
            }
            self.inspector.backlinks.filter = None;
        }
        let (Some(target), Some(folder)) = (
            self.file.path.as_deref().filter(|_| active),
            self.explorer.folder.as_ref(),
        ) else {
            self.inspector.backlinks.list = None;
            return;
        };
        let previous = self.inspector.backlinks.list.as_ref().filter(|_| same);
        if previous.is_some_and(|l| l.version.current(self, cx)) {
            return;
        }
        // Outgoing may display a valid count, but never start a scan.
        if !self.inspector.backlinks.incoming {
            self.inspector.backlinks.list = None;
            return;
        }
        let prior = previous.map(|l| (&l.version, &l.rows));
        let Some((version, scan)) = self.backlinks(target, prior, cx) else {
            self.inspector.backlinks.list = None;
            return;
        };
        let delay = previous
            .filter(|l| l.version.same_catalog())
            .map(|_| cx.background_executor().timer(Duration::from_millis(100)));
        let work = cx
            .background_executor()
            .spawn_with_priority(Priority::Low, async move {
                if let Some(delay) = delay {
                    delay.await;
                }
                scan.await
            });
        let job =
            cx.spawn_in(w, async move |app, cx| {
                let result = work.await;
                let _ =
                    app.update_in(cx, |app, w, cx| {
                        // Replacing Incoming drops the task and cancels its worker.
                        if app.inspector.backlinks.list.as_ref().is_some_and(|list| {
                            list.owner == owner && list.version.current(app, cx)
                        }) {
                            app.inspector
                                .backlinks
                                .list
                                .as_mut()
                                .unwrap()
                                .publish(result);
                            app.update_link_filter(w, cx);
                        }
                        cx.notify();
                    });
            });
        // Only the same target may reuse scan data. Keep the last painted
        // page inert while replacing it, never across workspace boundaries.
        let rows = previous.map(|l| l.rows.clone()).unwrap_or_default();
        let panel = &mut self.inspector;
        let mut page = panel
            .backlinks
            .list
            .take()
            .filter(|l| Arc::ptr_eq(folder, &l.folder))
            .and_then(|l| l.page);
        if !same
            && let Some(old) = &mut page
            && old.expiry.is_none()
        {
            // Fast note switches go straight from one result to the next.
            // A slow scan must not leave the previous note on screen.
            let shown = old.shown.clone();
            old.expiry = Some(cx.spawn(async move |app, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let _ = app.update(cx, |app, cx| {
                    if let Some(list) = &mut app.inspector.backlinks.list
                        && list
                            .page
                            .as_ref()
                            .is_some_and(|p| Arc::ptr_eq(&p.shown, &shown))
                    {
                        list.page = None;
                        cx.notify();
                    }
                });
            }));
        }
        if panel.settings.tab == Tab::Links {
            panel.cursor = None;
        }
        if let Some(filter) = &mut panel.backlinks.filter {
            filter.pending = None;
            filter.cancel_navigation();
        }
        panel.backlinks.list = Some(Incoming {
            owner,
            folder: folder.clone(),
            target: target.into(),
            version,
            scan: Some(job),
            rows,
            page,
            incomplete: false,
        });
    }

    /// One focus handle serves all dock groups. Quick Open can also
    /// return focus to a filter before the passage read finishes.
    pub(in crate::standalone) fn link_navigation_context(
        &self,
        w: &Window,
        cx: &App,
    ) -> (bool, Option<obim_native_editor::Revision>) {
        let revision = self.backlink_field().and_then(|field| {
            let editor = field.read(cx);
            editor
                .has_focus(w)
                .then(|| editor.input.session.snapshot().revision)
        });
        (self.inspector.settings.tab == Tab::Links, revision)
    }

    /// Identifies the visible results while a passage is being read.
    /// A new filter or a closed overlay retires an outstanding activation.
    pub(in crate::standalone) fn backlink_page(&self) -> Option<&Arc<[usize]>> {
        let panel = &self.inspector;
        let list = panel.backlinks.list.as_ref()?;
        (panel.visible
            && panel.settings.shows(Tab::Links)
            && panel.backlinks.incoming
            && list.scan.is_none()
            && !panel.backlinks.filtering())
        .then_some(&list.page.as_ref()?.shown)
    }

    fn visit_backlink(
        &mut self,
        shown: &Arc<[usize]>,
        i: usize,
        new_tab: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = &self.inspector;
        if !self.can_use_inspector(cx)
            || self
                .backlink_page()
                .is_none_or(|page| !Arc::ptr_eq(page, shown))
            || self.chrome.sheet_open()
        {
            return;
        }
        let Some(list) = panel.backlinks.list.as_ref().filter(|l| l.ready(self, cx)) else {
            return;
        };
        let Some(link) = shown.get(i).and_then(|&at| list.rows.get(at)).cloned() else {
            return;
        };
        self.open_backlink(link, new_tab, w, cx);
    }

    pub(super) fn link_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        let panel = &self.inspector;
        if panel.settings.tab != Tab::Links || panel.calendar_only || m.control || m.platform {
            return false;
        }
        if key == "b" && !m.alt && !m.shift {
            if !event.is_held {
                self.set_link_direction(!panel.backlinks.incoming, w, cx);
            }
            return true;
        }
        if panel.backlinks.incoming && key == "/" && !m.alt && !m.shift {
            if !event.is_held {
                self.start_link_filter(self.editor.entity_id(), w, cx);
            }
            return true;
        }
        if panel.backlinks.filter.is_some() && key == "escape" {
            self.close_link_filter(w, cx);
            return true;
        }
        if !panel.backlinks.incoming
            || key == "escape"
            || key == "tab"
            || matches!(key, "left" | "right" | "0")
        {
            return false;
        }
        let Some(list) = panel.backlinks.list.as_ref().filter(|l| l.ready(self, cx)) else {
            return true;
        };
        let Some(page) = &list.page else {
            return true;
        };
        let Some(last) = page.shown.len().checked_sub(1) else {
            return true;
        };
        let cursor = panel.backlinks.active_row(panel.cursor);
        if matches!(key, "enter" | "space") && !event.is_held {
            if let Some(i) = cursor.or_else(|| panel.backlinks.filter.as_ref().map(|_| 0)) {
                let shown = page.shown.clone();
                self.visit_backlink(&shown, i, m.alt, w, cx);
            }
            return true;
        }
        let next = next_row(key, cursor, last);
        if let Some(i) = next {
            reveal_list_item(&page.scroll, i);
        }
        panel.reveal_group(w);
        self.inspector.cursor = next.map(Cursor::Row);
        cx.notify();
        true
    }

    pub(super) fn link_directions(&self, p: Palette, w: &Window, cx: &Context<Self>) -> Div {
        let state = &self.inspector.backlinks;
        let mut switch = segments("link-direction", "Link direction", p).w_full();
        let owner = self.editor.entity_id();
        for (incoming, label) in [(false, "Outgoing"), (true, "Backlinks")] {
            let count = if incoming {
                state.page().map(|page| page.shown.len())
            } else {
                Some(
                    self.inspector.panels[Tab::Links as usize]
                        .rows
                        .visible
                        .len(),
                )
            };
            let name = count.map_or_else(|| label.to_owned(), |n| format!("{label}  {n}"));
            switch = switch.child(
                segment(
                    ("link-direction-choice", incoming as usize),
                    name,
                    incoming == state.incoming,
                    p,
                )
                .min_w_0()
                .flex_1()
                // Leave room for the count before the first scan finishes.
                .font_weight(FontWeight::MEDIUM)
                .child(div().min_w_0().truncate().child(label))
                .child(
                    div()
                        .min_w(px(16.))
                        .flex_shrink_0()
                        .child(count.map(|n| n.to_string()).unwrap_or_default()),
                )
                .aria_keyshortcuts("B")
                .tooltip(tip("Switch between outgoing links and backlinks   B", p))
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.editor.entity_id() == owner {
                        app.set_link_direction(incoming, w, cx);
                    }
                })),
            );
        }
        // The two pointer targets must not resize when the filter becomes
        // available, opens or closes. Its button always owns the same slot.
        let can_filter = state.incoming && state.list.is_some();
        let filter = icon_action(
            "filter-backlinks",
            if can_filter {
                "Filter backlinks   /"
            } else {
                "Filter backlinks"
            },
            icons::SEARCH,
            can_filter,
            p,
            cx.listener(move |app, _, w, cx| app.start_link_filter(owner, w, cx)),
        )
        .aria_label("Filter backlinks")
        .when(can_filter, |el| el.aria_keyshortcuts("/"));
        let actions = row()
            .w_full()
            .gap(px(4.))
            .child(switch.flex_1().min_w_0())
            .child(filter);
        column()
            .flex_shrink_0()
            .px(px(8.))
            .pb(px(6.))
            .gap(px(5.))
            .child(actions)
            .children(self.filter_bar(p, w, cx))
    }

    pub(super) fn incoming_links(
        &self,
        focused: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let hint = |caption| view::link_hint(caption, p).into_any_element();
        let links = &self.inspector.backlinks;
        let Some(incoming) = &links.list else {
            return hint("Save this note in the workspace to see backlinks.");
        };
        let Some(state) = &incoming.page else {
            return hint("Finding backlinks…");
        };
        let enabled = incoming.scan.is_none() && !links.filtering();
        if state.too_long {
            return hint("Use a shorter filter.");
        }
        if state.shown.is_empty() {
            return hint(if state.incomplete {
                "Some notes couldn’t be checked. Refresh Files to try again."
            } else if !state.rows.is_empty() {
                "No matching backlinks."
            } else {
                "No other notes link here yet."
            });
        }
        let pattern = state.pattern.clone();
        let mark = move |text: String| {
            let spans = pattern.as_ref().map_or_else(Vec::new, |r| {
                r.find_iter(&text).map(|m| m.range()).collect()
            });
            highlighted(text, spans, p)
        };
        let host = cx.entity();
        let rows = state.rows.clone();
        let shown = state.shown.clone();
        let cursor = self.inspector.backlinks.active_row(self.inspector.cursor);
        let items = list(state.scroll.clone(), move |i, _, _| {
            let Some(link) = shown.get(i).and_then(|&at| rows.get(at)) else {
                return div().into_any_element();
            };
            let selected = focused && cursor == Some(i);
            let title = link
                .note
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let folder = link
                .note
                .parent()
                .unwrap_or(Path::new(""))
                .to_string_lossy();
            let heading = link.heading.chars().take(120).collect::<String>();
            let location = [folder.as_ref(), heading.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("  ›  ");
            let label = format!("{}, line {}", link.note.display(), link.line);
            let detail = format!("{label}\n{}", link.excerpt);
            let shown = shown.clone();
            let host = host.clone();
            let icon = view::link_tile(p).child(mask(icons::FILE_TEXT, p.muted).size(px(18.)));
            let text = view::link_text(mark(title), Some(link.line), p)
                .when(!location.is_empty(), |el| {
                    el.child(div().truncate().child(mark(location)))
                })
                .child(
                    div()
                        .w_full()
                        .line_clamp(3)
                        .child(mark(link.excerpt.clone())),
                );
            let frame = row()
                .id(("backlink", i))
                .role(Role::Button)
                .aria_label(format!("Open {label}"))
                .aria_description(link.excerpt.clone())
                .aria_keyshortcuts("Enter Alt+Enter")
                .tooltip(tip(detail, p))
                .w_full()
                .overflow_hidden()
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(transparent_black())
                .when(enabled, |el| el.hover(move |el| el.bg(rgb(p.hover))))
                .when(selected, |el| {
                    el.aria_active_descendant()
                        .bg(rgb(p.selected))
                        .border_color(rgb(p.ring))
                })
                .on_click_if(enabled, move |e, w, cx| {
                    host.update(cx, |app, cx| {
                        app.visit_backlink(&shown, i, e.modifiers().alt, w, cx);
                    })
                })
                // Keep the last frame at full contrast while disabling its actions.
                .when(!enabled, |el| el.opacity(1.));
            view::link_row(frame, icon, text, None).into_any_element()
        })
        .size_full();
        column()
            .size_full()
            .when(state.incomplete, |el| {
                el.child(muted("Some notes couldn’t be checked.", p).px(px(8.)))
            })
            .child(
                div()
                    .min_h_0()
                    .flex_1()
                    .relative()
                    .child(items)
                    .child(VerticalScrollbar::list(
                        "backlinks-scrollbar",
                        &state.scroll,
                        p.dark(),
                    )),
            )
            .into_any_element()
    }
}
