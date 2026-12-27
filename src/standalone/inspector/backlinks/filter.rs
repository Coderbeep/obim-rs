//! Narrow the current projection only. Never read or search another note
//! while editing this field. Raw row indices distinguish same-line mentions.
use super::*;
use crate::standalone::menus;
use regex::RegexBuilder;

pub(super) struct Filter {
    pub(super) field: Entity<PlainTextEditor>,
    _subscriptions: [Subscription; 3],
    pub(super) pending: Option<Task<()>>,
    navigation: Vec<String>,
    accept: Option<bool>,
}

impl Filter {
    pub(super) fn cancel_navigation(&mut self) {
        self.navigation.clear();
        self.accept = None;
    }
}

impl Incoming {
    fn show(&mut self, shown: Arc<[usize]>, pattern: Option<Regex>, too_long: bool) {
        let scroll = ListState::new(shown.len(), ListAlignment::Top, px(120.));
        if let Some(old) = &self.page
            && old.expiry.is_none()
            && old.pattern.as_ref().map(Regex::as_str) == pattern.as_ref().map(Regex::as_str)
        {
            // Keep the viewport if a source edit left the top mention in place.
            let top = old.scroll.logical_scroll_top();
            if let Some(&prior) = old.shown.get(top.item_ix)
                && let Some(&next) = shown.get(top.item_ix)
                && old.rows[prior].note == self.rows[next].note
                && old.rows[prior].offset == self.rows[next].offset
            {
                scroll.scroll_to(top);
            }
        }
        self.page = Some(Page {
            rows: self.rows.clone(),
            shown,
            scroll,
            pattern,
            incomplete: self.incomplete,
            too_long,
            expiry: None,
        });
    }

    pub(super) fn show_all(&mut self) {
        self.show((0..self.rows.len()).collect(), None, false);
    }
}

fn matches(rows: &[Backlink], text: &str) -> (Option<Regex>, Arc<[usize]>) {
    let pattern = regex::escape(text);
    let Ok(search) = RegexBuilder::new(&pattern).case_insensitive(true).build() else {
        return (None, Arc::from([]));
    };
    let hits = rows
        .iter()
        .enumerate()
        .filter_map(|(i, link)| {
            (search.is_match(&link.note.to_string_lossy())
                || search.is_match(&link.heading)
                || search.is_match(&link.excerpt))
            .then_some(i)
        })
        .collect();
    (Some(search), hits)
}

impl AppView {
    pub(in crate::standalone) fn backlink_field(&self) -> Option<&Entity<PlainTextEditor>> {
        self.inspector.backlinks.filter.as_ref().map(|f| &f.field)
    }

    // A visible filter can be in a different group from the last active
    // widget. Transfer the dock cursor without moving focus out of the field.
    fn activate_link_filter(&mut self, id: EntityId, w: &Window, cx: &mut Context<Self>) {
        if self.inspector.settings.tab != Tab::Links
            && self.inspector.settings.shows(Tab::Links)
            && self.backlink_field().is_some_and(|f| f.entity_id() == id)
        {
            self.inspector.settings.activate(Tab::Links);
            self.inspector.cursor = None;
            self.inspector.error = None;
            self.inspector.reveal_group(w);
            self.save_inspector(cx);
        }
    }

    pub(super) fn start_link_filter(
        &mut self,
        owner: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.entity_id() != owner
            || !self.can_use_inspector(cx)
            || self.inspector.backlinks.list.is_none()
            || !self.inspector.backlinks.incoming
        {
            return;
        }
        self.select_widget(Tab::Links, w, cx);
        if self.inspector.backlinks.filter.is_none() {
            let field = cx.new(|cx| {
                PlainTextEditor::single_line(
                    "",
                    "Filter backlinks by source, heading or excerpt",
                    "Filter backlinks…",
                    self.dark,
                    w,
                    cx,
                )
            });
            let mut revision = field.read(cx).input.session.snapshot().revision;
            let subscription = cx.observe_in(&field, w, move |app, input, w, cx| {
                let Some(filter) = app
                    .inspector
                    .backlinks
                    .filter
                    .as_mut()
                    .filter(|f| f.field == input)
                else {
                    return;
                };
                let next = input.read(cx).input.session.snapshot().revision;
                if next != revision {
                    revision = next;
                    filter.cancel_navigation();
                    app.update_link_filter(w, cx);
                }
            });
            let handle = field.focus_handle(cx);
            let id = field.entity_id();
            let focus = cx.on_focus(&handle, w, move |app, w, cx| {
                app.activate_link_filter(id, w, cx);
            });
            let blur = cx.on_blur(&handle, w, move |app, _, _| {
                if let Some(f) = &mut app.inspector.backlinks.filter
                    && f.field.entity_id() == id
                {
                    f.cancel_navigation();
                }
            });
            self.inspector.backlinks.filter = Some(Filter {
                field,
                _subscriptions: [subscription, focus, blur],
                pending: None,
                navigation: Vec::new(),
                accept: None,
            });
        }
        let field = self.backlink_field().unwrap();
        field.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
    }

    pub(super) fn close_link_filter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.inspector.backlinks;
        state.filter = None;
        if let Some(list) = &mut state.list
            && list.scan.is_none()
        {
            list.show_all();
        }
        self.select_widget(Tab::Links, w, cx);
    }

    pub(super) fn update_link_filter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let panel = &mut self.inspector;
        let Some(list) = &mut panel.backlinks.list else {
            return;
        };
        let Some(filter) = &mut panel.backlinks.filter else {
            list.show_all();
            return;
        };
        filter.pending = None;
        if panel.settings.tab == Tab::Links {
            panel.cursor = None;
        }
        cx.notify();
        if list.scan.is_some() {
            return;
        }
        let field = filter.field.read(cx);
        let revision = field.input.session.snapshot().revision;
        if field.input.session.snapshot().len_bytes() > 512 * 4
            || field.input.session.snapshot().text().len_chars() > 512
        {
            list.show(Arc::from([]), None, true);
            filter.cancel_navigation();
            return;
        }
        let query = field.input.text().trim().to_owned();
        if query.is_empty() {
            list.show_all();
            self.finish_link_filter(w, cx);
            return;
        }
        let rows = list.rows.clone();
        let owner = filter.field.entity_id();
        let work = cx.background_executor().spawn(async move {
            let hits = matches(&rows, &query);
            (rows, hits)
        });
        filter.pending = Some(cx.spawn_in(w, async move |app, cx| {
            let (rows, (pattern, hits)) = work.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let panel = &mut app.inspector;
                let Some(list) = &mut panel.backlinks.list else {
                    return;
                };
                let Some(filter) = &mut panel.backlinks.filter else {
                    return;
                };
                if owner != filter.field.entity_id()
                    || filter.field.read(cx).input.session.snapshot().revision != revision
                    || !Arc::ptr_eq(&rows, &list.rows)
                    || list.scan.is_some()
                {
                    return;
                }
                filter.pending = None;
                list.show(hits, pattern, false);
                app.finish_link_filter(w, cx);
                cx.notify();
            });
        }));
    }

    fn finish_link_filter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let panel = &mut self.inspector;
        let (Some(filter), Some(page)) = (
            &mut panel.backlinks.filter,
            panel
                .backlinks
                .list
                .as_ref()
                .and_then(|list| list.page.as_ref()),
        ) else {
            return;
        };
        let accept = filter.accept.take();
        if panel.settings.tab != Tab::Links
            || !filter.field.read(cx).has_focus(w)
            || page.shown.is_empty()
        {
            filter.navigation.clear();
            return;
        }
        let mut cursor = page.pattern.as_ref().map(|_| 0);
        for key in filter.navigation.drain(..) {
            cursor = next_row(&key, cursor, page.shown.len() - 1);
        }
        panel.cursor = cursor.map(Cursor::Row);
        if let Some(i) = cursor {
            reveal_list_item(&page.scroll, i);
        }
        if let Some(new_tab) = accept {
            let shown = page.shown.clone();
            self.visit_backlink(&shown, cursor.unwrap_or(0), new_tab, w, cx);
        }
    }

    fn link_filter_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(filter) = &mut self.inspector.backlinks.filter else {
            return;
        };
        let field = filter.field.read(cx);
        let m = event.keystroke.modifiers;
        if field.input.held()
            || field.context_menu_open(cx)
            || m.platform
            || m.control
            || !field.has_focus(w)
        {
            return;
        }
        let k = event.keystroke.key.as_str();
        let pending = filter.pending.is_some()
            || self
                .inspector
                .backlinks
                .list
                .as_ref()
                .is_some_and(|l| l.scan.is_some());
        match k {
            "escape" if !event.is_held => self.close_link_filter(w, cx),
            "tab" => {
                filter.cancel_navigation();
                w.focus(&self.inspector.focus, cx);
                cx.notify();
            }
            "enter" if pending && !event.is_held => filter.accept = Some(m.alt),
            "up" | "down" | "pageup" | "pagedown" if pending => {
                filter.navigation.push(k.to_owned());
            }
            "up" | "down" | "enter" | "pageup" | "pagedown" => {
                self.link_key(event, w, cx);
            }
            _ => return,
        };
        cx.stop_propagation();
    }

    pub(super) fn filter_bar(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let field = self.backlink_field()?;
        let owner = field.entity_id();
        let bar = query_field("backlink-filter", "Filter backlinks", true, p)
            .when(field.read(cx).has_focus(w), |bar| {
                bar.border_color(rgb(p.ring))
            })
            .w_full()
            .flex_shrink_0()
            .capture_any_mouse_down(cx.listener(move |app, _, w, cx| {
                app.activate_link_filter(owner, w, cx);
            }))
            .child(field_content(field.clone()))
            .child(
                icon_button(
                    "close-backlink-filter",
                    "Clear and close filter",
                    icons::CLOSE,
                    p,
                )
                .aria_keyshortcuts("Escape")
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.backlink_field().is_some_and(|f| f.entity_id() == owner) {
                        app.close_link_filter(w, cx);
                    }
                })),
            )
            .capture_key_down(cx.listener(Self::link_filter_key));
        Some(menus::text_field_keys(bar, field))
    }
}
