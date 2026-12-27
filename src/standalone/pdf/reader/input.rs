use super::super::{
    engine::{Destination, Point as PdfPoint, Select},
    layout::{Spread, Zoom},
};
use super::*;
use std::time::Duration;

/// A shortcut can arrive before PDFKit returns, before PDF.js finishes,
/// or with a verified selection. Only the newest request is allowed to copy.
#[derive(Clone, Copy)]
pub(super) enum AfterSelection {
    Plain,
    Quote,
    ReadingNote,
}

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Text(PdfPoint),
    Resize { first: bool, start: Point<Pixels> },
    Pan(Point<Pixels>),
    Bar { vertical: bool, offset: f32 },
}

#[derive(Clone, Copy)]
pub(in crate::standalone) enum Action {
    Page(i32),
    GoTo(usize),
    OutlinePage(usize),
    EnterPage,
    Zoom(f32),
    Fit(Zoom),
    Spread(Spread),
    Search,
    Result(bool),
    CloseSearch,
    Outline,
    Highlights,
    Options,
    Retry,
    RetryPassage,
    Stay,
    Copy,
    CopyPage(usize),
    Markup(Tool),
    SelectPage(usize),
}

impl Reader {
    fn field(&self, w: &Window, cx: &App) -> Option<Entity<PlainTextEditor>> {
        self.page_field
            .iter()
            .chain(self.search.iter().map(|s| &s.field))
            .chain(self.comment())
            .find(|f| f.read(cx).has_focus(w))
            .cloned()
    }
    pub(super) fn local(&self, point: Point<Pixels>) -> (f32, f32) {
        let offset = point - self.bounds.get().origin;
        (f32::from(offset.x), f32::from(offset.y))
    }
    pub(super) fn hit(&self, point: Point<Pixels>, strict: bool) -> Option<PdfPoint> {
        let layout = self.layout.as_ref()?;
        let (x, y) = self.local(point);
        let page = layout.nearest(x, y);
        let rect = layout.rect(page);
        if strict && !rect.contains(x, y) {
            return None;
        }
        Some(PdfPoint {
            page,
            x: ((x - rect.x) / rect.w).clamp(0., 1.),
            y: ((y - rect.y) / rect.h).clamp(0., 1.),
        })
    }
}

impl AppView {
    pub(super) fn set_pdf_position(
        &mut self,
        id: EntityId,
        mut position: Position,
        cx: &mut Context<Self>,
    ) {
        if let Some(reader) = self.pdf.readers.get_mut(&id) {
            reader.passage.cancel();
            if let Some(find) = &mut reader.search {
                find.automatic = false;
            }
        }
        if let Some(file) = self.pdf_file_mut(id) {
            // A layout sampled before a panel toggle can still supply geometry.
            position.sidebar = file.position.sidebar;
            if file.position == position {
                return;
            }
            file.position = position;
            // A trackpad can send several events before GPUI paints again.
            // Each delta must start from the previous event's position.
            if let Some(reader) = self.pdf.readers.get_mut(&id)
                && let Some(viewport) = reader.layout.as_ref().map(|l| l.viewport)
            {
                reader.arrange(viewport, position);
            }
            self.schedule_workspace(cx);
            cx.notify();
        }
    }

    pub(in crate::standalone) fn pdf_jump(
        &mut self,
        id: EntityId,
        page: usize,
        cx: &mut Context<Self>,
    ) {
        let count = self.pdf.readers.get_mut(&id).and_then(|r| {
            if r.comment().is_none() {
                r.dismiss_picker();
                r.passage = Passage::default();
                r.selecting = None;
                r.selection_action = None;
                r.selection = Selection::default();
                r.drag = None;
                cx.notify();
            }
            r.info.as_ref().map(|i| i.pages.len())
        });
        let Some(file) = self.pdf_file_mut(id) else {
            return;
        };
        let mut position = file.position;
        position.jump(page.min(count.unwrap_or(usize::MAX) - 1));
        self.set_pdf_position(id, position, cx);
    }

    fn pdf_zoom(
        &mut self,
        id: EntityId,
        zoom: Zoom,
        at: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        let Some(reader) = self.pdf.readers.get(&id) else {
            return;
        };
        let (Some(layout), Some(info)) = (&reader.layout, &reader.info) else {
            return;
        };
        let (x, y) = at.unwrap_or((layout.viewport.width / 2., layout.viewport.height / 2.));
        let position = layout.zoom_at(&info.pages, zoom, x, y);
        self.set_pdf_position(id, position, cx);
    }

    pub(in crate::standalone) fn pdf_action(
        &mut self,
        id: EntityId,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || id != self.editor.entity_id() || self.tasks.shown {
            return;
        }
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        // Zoom shortcuts adjust the document even while a PDF field owns the
        // keyboard, matching Obim's native zoom shortcut path: keep the field
        // focused with its draft intact. Other commands still leave it.
        let preserve_focus = matches!(action, Action::Zoom(_) | Action::Fit(_));
        if !matches!(action, Action::EnterPage) && !preserve_focus {
            reader.page_field = None;
        }
        let position = self.file.pdf.as_ref().unwrap().position;
        let scale = reader.layout.as_ref().map_or(1., Layout::scale);
        let field_focused = reader.field(w, cx).is_some();
        if !matches!(action, Action::Search | Action::Result(_))
            && !(preserve_focus && field_focused)
        {
            w.focus(&self.editor.focus_handle(cx), cx);
        }
        match action {
            Action::Page(by) => {
                self.pdf_jump(id, position.page.saturating_add_signed(by as isize), cx)
            }
            Action::GoTo(page) => self.pdf_jump(id, page, cx),
            Action::OutlinePage(page) => {
                if reader.outline_overlay {
                    self.set_pdf_sidebar(id, None, cx);
                }
                self.pdf_jump(id, page, cx);
            }
            Action::EnterPage => {
                let text = (position.page + 1).to_string();
                let field = cx.new(|cx| {
                    PlainTextEditor::single_line(&text, "Page number", "Page", self.dark, w, cx)
                });
                field.update(cx, |field, cx| field.focus(w, cx));
                reader.page_field = Some(field);
            }
            Action::Fit(zoom) => self.pdf_zoom(id, zoom, None, cx),
            Action::Zoom(ratio) => {
                self.pdf_zoom(id, Zoom::Scale((scale * ratio).clamp(0.25, 5.)), None, cx)
            }
            Action::Spread(spread) => self.set_pdf_position(
                id,
                Position {
                    spread,
                    x: 0.5,
                    ..position
                },
                cx,
            ),
            Action::Search => {
                if reader.passage.unverified {
                    reader.passage = Passage::default();
                }
                self.pdf_find(id, w, cx);
            }
            Action::Result(next) => self.pdf_result(id, next, cx),
            Action::CloseSearch => reader.search = None,
            Action::Options => self.show_pdf_menu(id, None, w, cx),
            Action::Markup(tool) => self.pdf_tool(id, tool, w, cx),
            Action::CopyPage(index) => {
                reader.cancel_capture();
                if let Some(text) = self.pdf_page_link(id, index) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            Action::SelectPage(index) => self.pdf_select(id, Select::Page(index), w, cx),
            Action::Outline => {
                let sidebar =
                    (position.sidebar != Some(SidePanel::Outline)).then_some(SidePanel::Outline);
                self.set_pdf_sidebar(id, sidebar, cx);
            }
            Action::Highlights => {
                let sidebar = (!reader.panel.open).then_some(SidePanel::Highlights);
                self.set_pdf_sidebar(id, sidebar, cx);
            }
            Action::Stay => {
                reader.cancel_capture();
                reader.passage = Passage::default();
            }
            Action::RetryPassage => {
                if let Some((page, target)) = reader.passage.retry.take() {
                    self.pdf_jump(id, page, cx);
                    self.pdf.readers.get_mut(&id).unwrap().passage = Passage {
                        request: Some((page, target)),
                        ..Default::default()
                    };
                }
            }
            Action::Retry => {
                reader.import_stamp = None;
                self.pdf
                    .failed
                    .retain(|key| key.stamp != reader.source.stamp);
                self.load_pdf(id, w, cx);
            }
            Action::Copy => {
                reader.cancel_capture();
                if reader.selecting.is_some() {
                    reader.selection_action = Some(AfterSelection::Plain);
                } else if !reader.selection.text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(reader.selection.text.clone()));
                }
            }
        }
        cx.notify();
    }

    fn pdf_find(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        let reader = self.pdf.readers.get_mut(&id).unwrap();
        if let Some(find) = &reader.search {
            find.field.update(cx, |field, cx| {
                field.focus(w, cx);
                field.menu_key("cmd-a", w, cx);
            });
            return;
        }
        let field = cx.new(|cx| PlainTextEditor::search_field("Find in PDF", self.dark, w, cx));
        let subscription = cx.observe_in(&field, w, move |app, owner, w, cx| {
            let Some(find) = app.pdf.readers.get_mut(&id).and_then(|r| r.search.as_mut()) else {
                return;
            };
            let text = owner.read(cx).input.text();
            if find.field != owner || text == find.query {
                return;
            }
            // Spacing and equivalent Unicode spellings keep the current hit,
            // in-flight batch and any subsequent manual navigation intact.
            let key = super::super::search::key(&text);
            if key == super::super::search::key(&find.query) {
                find.query = text;
                cx.notify();
                return;
            }
            app.pdf_search(id, true, w, cx);
        });
        field.update(cx, |field, cx| field.focus(w, cx));
        reader.search = Some(Find {
            field,
            _subscription: subscription,
            query: String::new(),
            matches: Vec::new(),
            active: None,
            automatic: false,
            scanning: None,
            paused: false,
        });
    }

    // One small batch at a time. Page requests can run between batches, and
    // both the debounce and queued replies die with their query or reader.
    pub(super) fn pdf_search(
        &mut self,
        id: EntityId,
        automatic: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        let (Some(info), Some(find)) = (&reader.info, &mut reader.search) else {
            return;
        };
        let source = reader.source.clone();
        let pages = info.pages.len();
        find.scanning = None;
        find.paused = false;
        let text = find.field.read(cx).input.text();
        let automatic = !text.trim().is_empty() && (automatic || text != find.query);
        if automatic {
            reader.passage = Passage::default();
        }
        // A refresh should preserve the selected occurrence on the same
        // page, even if an earlier page gained or lost a match.
        let previous = find.active.filter(|_| !automatic).map(|index| {
            let page = find.matches[index].page;
            let within = index - find.matches.partition_point(|m| m.page < page);
            (page, within)
        });
        find.query = text;
        find.automatic = automatic;
        find.active = None;
        find.matches.clear();
        cx.notify();
        let Some(query) = engine::query(&find.query) else {
            return;
        };
        let delay = cx.background_executor().timer(Duration::from_millis(95));
        find.scanning = Some(cx.spawn_in(w, async move |app, cx| {
            delay.await;
            let mut first = 0;
            let mut remaining = engine::MAX_MATCHES;
            while first < pages && remaining > 0 {
                let end = (first + 6).min(pages);
                let needle = query.clone();
                let Ok(job) = app.update(cx, |app, _| {
                    app.pdf.worker.run(source.clone(), move |book| {
                        let mut batch = Vec::new();
                        for page in first..end {
                            if let Ok(found) = book.find(page, &needle, remaining - batch.len()) {
                                batch.extend(found);
                            }
                            if batch.len() >= remaining {
                                break;
                            }
                        }
                        Ok(batch)
                    })
                }) else {
                    return;
                };
                let Ok(batch) = job.await else {
                    break;
                };
                remaining -= batch.len();
                first = end;
                if batch.is_empty() {
                    continue;
                }
                let _ = app.update(cx, |app, cx| {
                    let Some(reader) = app.pdf.readers.get_mut(&id).filter(|r| r.source == source)
                    else {
                        return;
                    };
                    let Some(find) = &mut reader.search else {
                        return;
                    };
                    if let Some((page, within)) = previous
                        && find.active.is_none()
                        && let Some(index) = batch.iter().position(|m| m.page == page)
                        && batch.get(index + within).is_some_and(|m| m.page == page)
                    {
                        find.active = Some(find.matches.len() + index + within);
                    }
                    find.matches.extend(batch);
                    let reveal = find.automatic;
                    if reveal {
                        find.automatic = false;
                        app.pdf_result(id, true, cx);
                    }
                    cx.notify();
                });
            }
            let _ = app.update(cx, |app, cx| {
                if let Some(reader) = app.pdf.readers.get_mut(&id).filter(|r| r.source == source)
                    && let Some(find) = &mut reader.search
                {
                    find.scanning = None;
                    cx.notify();
                }
            });
        }));
    }

    fn pdf_result(&mut self, id: EntityId, next: bool, cx: &mut Context<Self>) {
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        let (Some(layout), Some(find)) = (&reader.layout, &mut reader.search) else {
            return;
        };
        let total = find.matches.len();
        if total == 0 {
            return;
        }
        let index = match (find.active, next) {
            (Some(i), true) => (i + 1) % total,
            (Some(i), false) => (i + total - 1) % total,
            (None, true) => 0,
            (None, false) => total - 1,
        };
        find.active = Some(index);
        let mark = &find.matches[index];
        let position = layout.reveal(mark.page, mark.rects[0]);
        self.set_pdf_position(id, position, cx);
        cx.notify();
    }

    pub(in crate::standalone) fn pdf_menu_key(
        &mut self,
        key: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pdf_password_menu(key, w, cx) {
            return;
        }
        let id = self.editor.entity_id();
        let Some(reader) = self.pdf.readers.get(&id) else {
            return;
        };
        let action = match key {
            // The workspace binds Command-Return to Insert Blank Line.
            // A focused comment owns it before normal editor dispatch.
            "cmd-enter"
                if reader
                    .comment()
                    .is_some_and(|field| field.read(cx).has_focus(w)) =>
            {
                self.pdf_tool(id, Tool::Save, w, cx);
                return;
            }
            "cmd-f" if reader.search.is_some() => Action::CloseSearch,
            "cmd-f" => Action::Search,
            "shift-f10" if reader.field(w, cx).is_none() => {
                // Keyboard menus address the active selection. Pointer
                // menus are offered only over the actual passage.
                let bounds = reader.bounds.get();
                let position = reader
                    .picker
                    .as_ref()
                    .and_then(|picker| {
                        let page = reader.layout.as_ref()?.rect(picker.page);
                        picker.regions().iter().find_map(|q| {
                            let (x, y) = q.center();
                            let at = bounds.origin
                                + point(px(page.x + page.w * x), px(page.y + page.h * y));
                            bounds.contains(&at).then_some(at)
                        })
                    })
                    .unwrap_or_else(|| bounds.center());
                self.show_pdf_menu(id, Some(position), w, cx);
                return;
            }
            "cmd-g" => Action::Result(true),
            "cmd-shift-g" => Action::Result(false),
            _ if reader.field(w, cx).is_some() => {
                reader
                    .field(w, cx)
                    .unwrap()
                    .update(cx, |field, cx| field.menu_key(key, w, cx));
                return;
            }
            "cmd-c" => Action::Copy,
            "cmd-a" => {
                let index = self.file.pdf.as_ref().unwrap().position.page;
                self.pdf_select(id, Select::Page(index), w, cx);
                return;
            }
            _ => return,
        };
        self.pdf_action(id, action, w, cx);
    }

    pub(super) fn pdf_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.pdf_password_key(event, w, cx) {
            return;
        }
        let id = self.editor.entity_id();
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        if self.pdf.writing.is_some() {
            cx.stop_propagation();
            return;
        }
        let key = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if let Some(field) = reader.field(w, cx) {
            if field.read(cx).input.marked().is_some() {
                return;
            }
            if reader.comment() == Some(&field) {
                let tool = match key {
                    "escape" => Tool::Cancel,
                    "enter" if m.platform || m.control => Tool::Save,
                    _ => return,
                };
                self.pdf_tool(id, tool, w, cx);
                cx.stop_propagation();
                return;
            }
            if !matches!(key, "enter" | "escape") {
                return;
            }
            if reader.page_field.is_some() {
                reader.page_field = None;
                w.focus(&self.editor.focus_handle(cx), cx);
                if key == "enter"
                    && let Ok(n) = field.read(cx).input.text().trim().parse::<usize>()
                {
                    self.pdf_jump(id, n.saturating_sub(1), cx);
                }
            } else {
                self.pdf_action(
                    id,
                    if key == "escape" {
                        Action::CloseSearch
                    } else {
                        Action::Result(!m.shift)
                    },
                    w,
                    cx,
                );
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let Some(layout) = &reader.layout else {
            return;
        };
        if reader.editable()
            && m.alt
            && !m.platform
            && !m.control
            && matches!(key, "left" | "right")
            && let Some(p) = &mut reader.picker
            && p.hit().is_some()
            && p.field.is_none()
            && let Some((text, span)) = &p.mapping
        {
            let next = text.step(*span, m.shift, key == "left");
            if next != *span {
                p.preview = Some(next);
                self.save_pdf_edit(id, None, None, w, cx);
            }
            cx.stop_propagation();
            return;
        }
        let action = match key {
            "c" if m.platform
                && m.shift
                && !m.alt
                && !m.control
                && !self.chrome.bindings.overridden("cmd-shift-c") =>
            {
                if reader.selecting.is_some() {
                    reader.cancel_capture();
                    reader.selection_action = Some(AfterSelection::Quote);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                self.restore_selection_picker(id, w, cx);
                let reader = self.pdf.readers.get_mut(&id).unwrap();
                let Some(p) = reader.picker.as_ref().filter(|p| reader.can_quote(p)) else {
                    if reader.passage.message().is_none() {
                        let message = if reader.info.as_ref().is_some_and(|i| !i.copy) {
                            excerpt::NO_COPY
                        } else if reader.picker.is_some() {
                            excerpt::NO_QUOTE
                        } else {
                            "Select text on one page to copy a quote."
                        };
                        reader.passage.notice = Some(message.into());
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                };
                Action::Markup(Tool::CopyQuote(p.token))
            }
            "escape" => {
                if matches!(reader.drag, Some(Drag::Resize { .. })) {
                    if let Some(p) = &mut reader.picker {
                        p.preview = None;
                    }
                    reader.drag = None;
                } else if reader.picker.is_some()
                    || !reader.selection.text.is_empty()
                    || reader.drag.is_some()
                    || reader.selecting.is_some()
                {
                    reader.dismiss_picker();
                    reader.selection = Selection::default();
                    reader.drag = None;
                    reader.selecting = None;
                    reader.selection_action = None;
                } else if reader.passage.active() {
                    reader.passage = Passage::default();
                } else if reader.search.is_some() {
                    reader.search = None;
                } else if reader.panel.open || reader.outline {
                    self.set_pdf_sidebar(id, None, cx);
                } else {
                    return;
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
            "=" | "+" if !m.alt => Action::Zoom(1.15),
            "-" if !m.alt => Action::Zoom(1. / 1.15),
            "0" if !m.alt => Action::Fit(Zoom::Width),
            "1" if m.platform || m.control => Action::Fit(Zoom::Scale(1.)),
            "up" if m.platform => Action::GoTo(0),
            "down" if m.platform => Action::GoTo(usize::MAX),
            _ if m.platform || m.control || m.alt => return,
            "home" => Action::GoTo(0),
            "end" => Action::GoTo(usize::MAX),
            "pageup" | "left" => Action::Page(-1),
            "pagedown" | "right" => Action::Page(1),
            "up" | "down" | "space" => {
                let step = if key == "space" {
                    layout.viewport.height * 0.85
                } else {
                    48.
                };
                let direction = if key == "up" || key == "space" && m.shift {
                    -1.
                } else {
                    1.
                };
                let position = layout.scroll(0., f64::from(step * direction));
                self.set_pdf_position(id, position, cx);
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        self.pdf_action(id, action, w, cx);
        cx.stop_propagation();
    }

    pub(super) fn pdf_pinch(&mut self, id: EntityId, e: &PinchEvent, cx: &mut Context<Self>) {
        if let Some(reader) = self.pdf.readers.get(&id)
            && let Some(layout) = &reader.layout
            && e.delta.is_finite()
            && e.delta != 0.
        {
            let zoom = Zoom::Scale((layout.scale() * (1. + e.delta)).clamp(0.25, 5.));
            self.pdf_zoom(id, zoom, Some(reader.local(e.position)), cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn pdf_wheel(&mut self, id: EntityId, e: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(reader) = self.pdf.readers.get(&id) else {
            return;
        };
        let Some(layout) = &reader.layout else {
            return;
        };
        let delta = e.delta.pixel_delta(px(36.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if e.modifiers.platform || e.modifiers.control {
            let zoom = Zoom::Scale((layout.scale() * (dy * 0.005).exp()).clamp(0.25, 5.));
            self.pdf_zoom(id, zoom, Some(reader.local(e.position)), cx);
        } else {
            let position = if e.modifiers.shift && dx == 0. {
                layout.scroll(-dy, 0.)
            } else {
                layout.scroll(-dx, -f64::from(dy))
            };
            self.set_pdf_position(id, position, cx);
        }
        cx.stop_propagation();
    }

    fn pdf_select(&mut self, id: EntityId, what: Select, w: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        if reader.comment().is_some() || reader.info.as_ref().is_none_or(|info| !info.copy) {
            return;
        }
        reader.dismiss_picker();
        reader.passage = Passage::default();
        let source = reader.source.clone();
        let job = self
            .pdf
            .worker
            .run(source.clone(), move |book| book.select(what));
        reader.selection_action = None;
        reader.selecting = Some(cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if let Some(reader) = app.pdf.readers.get_mut(&id).filter(|r| r.source == source) {
                    reader.selection = result.unwrap_or_default();
                    reader.selecting = None;
                    let pending = reader.selection_action.take().filter(|_| {
                        id == app.editor.entity_id()
                            && !app.tasks.shown
                            && app.editor.read(cx).has_focus(w)
                    });
                    if matches!(pending, Some(AfterSelection::Plain))
                        && !reader.selection.text.is_empty()
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            reader.selection.text.clone(),
                        ));
                    }
                    app.pdf_selection_actions(id, w, cx);
                    if let Some(next @ (AfterSelection::Quote | AfterSelection::ReadingNote)) =
                        pending
                    {
                        let reader = app.pdf.readers.get_mut(&id).unwrap();
                        if let Some(p) = &mut reader.picker {
                            p.queued = Some(if matches!(next, AfterSelection::Quote) {
                                Tool::CopyQuote(p.token)
                            } else {
                                Tool::ReadingNote(p.token)
                            });
                        } else {
                            reader.passage.notice =
                                Some("Select text on one page to quote it.".into());
                        }
                    }
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn pdf_down(
        &mut self,
        id: EntityId,
        event: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        if self.busy {
            return;
        }
        if let Some(field) = reader.comment() {
            w.focus(&field.focus_handle(cx), cx);
            return;
        }
        w.focus(&self.editor.focus_handle(cx), cx);
        if event.button == MouseButton::Left
            && let Some(first) = reader.handle_at(event.position)
        {
            reader.drag = Some(Drag::Resize {
                first,
                start: event.position,
            });
            return;
        }
        reader.dismiss_picker();
        reader.page_field = None;
        let over_link = reader.hit(event.position, true).is_some_and(|point| {
            reader.passage.linked.as_ref().is_some_and(|(page, quads)| {
                point.page == *page && quads.iter().any(|q| q.contains(point.x, point.y))
            })
        });
        if !over_link {
            reader.passage = Passage::default();
        }
        reader.selection = Selection::default();
        reader.selecting = None;
        reader.selection_action = None;
        if let Some(find) = &mut reader.search {
            find.automatic = false;
        }
        cx.notify();
        if event.button == MouseButton::Middle || event.modifiers.alt {
            reader.drag = Some(Drag::Pan(event.position));
            return;
        }
        let Some(hit) = reader.hit(event.position, true) else {
            return;
        };
        if event.click_count >= 2 {
            self.pdf_select(
                id,
                if event.click_count == 2 {
                    Select::Word(hit)
                } else {
                    Select::Line(hit)
                },
                w,
                cx,
            );
        } else {
            reader.drag = Some(Drag::Text(hit));
        }
    }

    pub(super) fn pdf_drag(
        &mut self,
        id: EntityId,
        pt: Point<Pixels>,
        end: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        let Some(drag) = reader.drag else {
            return;
        };
        if end {
            reader.drag = None;
        }
        let Some(layout) = &reader.layout else {
            return;
        };
        let position = match drag {
            Drag::Pan(last) => {
                if !end {
                    reader.drag = Some(Drag::Pan(pt));
                }
                layout.scroll(
                    f32::from(last.x - pt.x),
                    f64::from(f32::from(last.y - pt.y)),
                )
            }
            Drag::Bar { vertical, offset } => {
                let (x, y) = reader.local(pt);
                let Some((_, len, track, total)) = layout.bar(vertical) else {
                    return;
                };
                let progress =
                    (((if vertical { y } else { x }) - offset) / (track - len)).clamp(0., 1.);
                let new = (total - f64::from(track)) * f64::from(progress);
                if vertical {
                    layout.scroll(0., new - layout.y)
                } else {
                    layout.scroll(new as f32 - layout.x, 0.)
                }
            }
            Drag::Resize { first, start } => {
                let (x, y) = reader.local(pt);
                let Some(p) = &mut reader.picker else {
                    return;
                };
                let Some((text, span)) = &p.mapping else {
                    return;
                };
                let r = layout.rect(p.page);
                let distance = pt - start;
                if f32::from(distance.x).hypot(f32::from(distance.y)) > 3. {
                    let next = text.resize(*span, first, (x - r.x) / r.w, (y - r.y) / r.h);
                    p.preview = (next != *span).then_some(next);
                } else {
                    p.preview = None;
                }
                if end && p.preview.is_some() {
                    self.save_pdf_edit(id, None, None, w, cx);
                }
                cx.notify();
                return;
            }
            Drag::Text(start) => {
                let Some(hit) = reader.hit(pt, false) else {
                    return;
                };
                let rect = layout.rect(start.page);
                let (x, y) = reader.local(pt);
                if hit.page == start.page
                    && (x - rect.x - start.x * rect.w).abs() < 3.
                    && (y - rect.y - start.y * rect.h).abs() < 3.
                {
                    let key = reader.key(layout, hit.page);
                    if end && self.pdf_hit_highlight(id, hit, w, cx) {
                        return;
                    }
                    if end
                        && let Some(page) = self.pdf.page_for(key)
                        && let Some(link) =
                            page.links.iter().find(|l| l.area.contains(hit.x, hit.y))
                    {
                        match link.target.clone() {
                            Destination::Page(index) => self.pdf_jump(id, index, cx),
                            Destination::Url(url) => cx.open_url(&url),
                        }
                    }
                    return;
                }
                self.pdf_select(id, Select::Range(start, hit), w, cx);
                return;
            }
        };
        self.set_pdf_position(id, position, cx);
    }
}
