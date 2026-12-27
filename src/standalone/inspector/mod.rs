//! The note inspector follows the selected document. Its widgets borrow
//! the mounted surface's parsed source and use the same history and link host.
mod backlinks;
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod dock;
mod drag;
mod input;
mod json;
mod model;
#[cfg(test)]
mod tests;
mod view;
mod web;

use super::{AppView, PlainTextEditor, ui::*};
use dock::{Group, Placement};
use gpui::{prelude::*, *};
use model::{Detail, Rows, Tab};
use obim_native_editor::ui::zoom::{self, px};
use obim_native_editor::{Edit, Revision, markdown::Markdown, surface::EditorMode};
use serde::{Deserialize, Serialize};
use std::rc::Rc;

const DEFAULT: f32 = 320.;
const MIN: f32 = 220.;
const MAX: f32 = 520.;
const BREAKPOINT: f32 = 960.;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    shown: bool,
    width: f32,
    tab: Tab,
    groups: Vec<Group>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shown: false,
            width: DEFAULT,
            tab: Tab::Outline,
            groups: vec![Group::default()],
        }
    }
}

impl Settings {
    pub fn validated(mut self) -> Self {
        self.width = self.width.clamp(MIN, MAX);
        self.restore_groups();
        self
    }
}

#[derive(Default)]
struct Panel {
    revision: Option<Revision>,
    rows: Rows,
    scroll: UniformListScrollHandle,
    wrapped: Option<ListState>,
    editing: Option<(usize, FocusHandle)>,
    // Missing keys keep the same slots when saved. The source projection
    // stays in authored order and remounting a note discards these slots.
    quick_slots: Vec<&'static str>,
    property_order: Vec<Cursor>,
}

impl Panel {
    fn replace(&mut self, tab: Tab, mut rows: Rows, revision: Revision, read_only: bool) {
        rows.inherit_folds(&self.rows);
        let mut count = rows.visible.len();
        if tab == Tab::Properties {
            if read_only {
                rows.additions.clear();
            }
            for &key in &rows.additions {
                if !self.quick_slots.contains(&key) {
                    self.quick_slots.push(key);
                }
            }
            // Match Left/Right and compact buttons if a second key is removed.
            rows.additions
                .sort_by_key(|key| self.quick_slots.iter().position(|k| k == key));
            self.property_order.clear();
            self.property_order.extend(
                self.quick_slots
                    .iter()
                    .filter_map(|key| rows.property_cursor(key)),
            );
            self.property_order
                .extend(rows.visible.iter().enumerate().filter_map(|(pos, &i)| {
                    (!self.quick_slots.contains(&rows.items[i].label.as_str()))
                        .then_some(Cursor::Row(pos))
                }));
            count = self.property_order.len();
        }
        if matches!(tab, Tab::Checklist | Tab::Properties) {
            // Preserve the viewport on edits. A new child or longer label
            // may affect the height of an existing row, even offscreen.
            let list = self
                .wrapped
                .get_or_insert_with(|| ListState::new(0, ListAlignment::Top, px(120.)));
            let old = list.item_count();
            let common = old.min(count);
            if old != count {
                list.splice(common..old, count - common);
            }
            if common > 0 && (tab == Tab::Properties || !rows.same_checklist_layout(&self.rows)) {
                list.remeasure_items(0..common);
            }
        }
        self.rows = rows;
        self.revision = Some(revision);
    }

    // GPUI retains the focused item even if scrolling takes it outside the
    // virtual list's rendered range. Only the changing row needs remeasurement.
    fn track_property_input(&mut self, field: Option<(&str, FocusHandle)>) {
        let Some(list) = &self.wrapped else { return };
        let next = field.and_then(|(name, handle)| {
            self.property_index(self.rows.property_cursor(name)?)
                .map(|i| (i, handle))
        });
        if next == self.editing {
            return;
        }
        if let Some((old, _)) = self.editing.take()
            && old < list.item_count()
        {
            list.splice(old..old + 1, 1);
        }
        if let Some((i, handle)) = &next {
            self.reveal(*i);
            list.splice_focusable(*i..*i + 1, [Some(handle.clone())]);
        }
        self.editing = next;
    }

    fn property_index(&self, cursor: Cursor) -> Option<usize> {
        self.property_order.iter().position(|&c| c == cursor)
    }

    fn reveal(&self, index: usize) {
        if let Some(list) = &self.wrapped {
            reveal_list_item(list, index);
        } else {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }
}

#[derive(Clone, Copy)]
struct Target {
    owner: EntityId,
    revision: Revision,
    tab: Tab,
    index: usize,
}

#[derive(Clone, Copy)]
enum Action {
    Jump,
    FindProperty,
    EditProperty,
    Fold,
    Toggle,
    Open,
    Preview,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cursor {
    Add(&'static str),
    Row(usize),
}

impl Rows {
    fn property_cursor(&self, key: &str) -> Option<Cursor> {
        if let Some(&key) = self.additions.iter().find(|&&name| name == key) {
            Some(Cursor::Add(key))
        } else {
            self.visible
                .iter()
                .position(|&i| self.items[i].label == key)
                .map(Cursor::Row)
        }
    }

    fn property_key(&self, cursor: Cursor) -> Option<&str> {
        match cursor {
            Cursor::Add(key) => Some(key),
            Cursor::Row(i) => Some(&self.items[*self.visible.get(i)?].label),
        }
    }
}

pub(super) struct Inspector {
    pub settings: Settings,
    pub visible: bool,
    pub focus: FocusHandle,
    stack: ScrollHandle,
    narrow_open: bool,
    floating: bool,
    calendar_only: bool,
    json_calendar: Option<EntityId>,
    json: Option<json::Tree>,
    resize: Option<input::Resize>,
    gesture: Option<drag::Gesture>,
    bounds: drag::Anchors,
    owner: Option<EntityId>,
    doc: Option<Rc<Markdown>>,
    panels: [Panel; Tab::ALL.len()],
    cursor: Option<Cursor>,
    current: Option<usize>,
    mode: EditorMode,
    read_only: bool,
    last_position: Option<(Revision, usize)>,
    error: Option<(Tab, &'static str)>,
    storage_error: bool,
    backlinks: backlinks::State,
    web: web::State,
}

impl Inspector {
    pub fn new(cx: &App) -> Self {
        Self {
            settings: Settings::default(),
            visible: false,
            focus: cx.focus_handle(),
            stack: ScrollHandle::new(),
            narrow_open: false,
            floating: false,
            calendar_only: false,
            json_calendar: None,
            json: None,
            resize: None,
            gesture: None,
            bounds: Default::default(),
            owner: None,
            doc: None,
            panels: Default::default(),
            cursor: None,
            current: None,
            mode: EditorMode::Markdown,
            read_only: false,
            last_position: None,
            error: None,
            storage_error: false,
            backlinks: Default::default(),
            web: web::State::default(),
        }
    }

    fn reveal_group(&self, w: &Window) {
        if self.calendar_only || self.json.is_some() {
            return;
        }
        // On first mount GPUI has no previous bounds for scroll_to_item.
        // Use the same display constraints as the scrollable widget stack.
        let space = zoom::base(w.viewport_size().height)
            - super::chrome::WORKSPACE_INSET
            - super::chrome::bottom_inset(self.floating)
            - if self.floating {
                0.
            } else {
                super::chrome::STATUS_HEIGHT
            };
        let n = self.settings.groups.len();
        let heights = self.heights(space.max(dock::minimum_height(n)));
        if space >= heights.iter().sum::<f32>() + (n - 1) as f32 * dock::GAP {
            return;
        }
        let (i, _) = self.settings.position(self.settings.tab);
        let top = heights[..i].iter().sum::<f32>() + i as f32 * dock::GAP;
        let bottom = top + heights[i];
        let y = zoom::base(self.stack.offset().y).clamp(-top, (space - bottom).max(-top));
        self.stack.set_offset(point(px(0.), px(y)));
    }

    pub fn stop_drag(&mut self) {
        self.cancel_resize();
        self.gesture = None;
    }

    pub fn resizing(&self) -> bool {
        self.resize.is_some()
    }

    pub fn width(&self) -> Option<f32> {
        self.visible.then_some(self.settings.width)
    }

    pub fn needs_refresh(&self, editor: &PlainTextEditor) -> bool {
        if !self.visible || self.calendar_only {
            return false;
        }
        if editor.is_json() {
            return self
                .json
                .as_ref()
                .is_none_or(|tree| !tree.matches(editor.json_snapshot().as_ref()));
        }
        if self.json.is_some() {
            return true;
        }
        let session = &editor.input.session;
        self.mode != editor.mode()
            || self.read_only != session.is_read_only()
            || self.last_position.is_none_or(|(rev, offset)| {
                session.snapshot().revision != rev
                    || (self.settings.shows(Tab::Outline)
                        && session.selection().head.offset.0 != offset
                        && self.doc.as_ref().is_some_and(|doc| {
                            let line = doc.line_at(session.selection().head.offset.0);
                            self.panels[Tab::Outline as usize].rows.current(line) != self.current
                        }))
            })
    }

    pub(in crate::standalone) fn adjacent_property(&self, backwards: bool) -> Option<&'static str> {
        let panel = &self.panels[Tab::Properties as usize];
        let current = self.cursor?;
        let key = match panel.rows.property_key(current)? {
            "tags" => "status",
            "status" => "tags",
            _ => return None,
        };
        let other = panel.rows.property_cursor(key)?;
        let before = panel.property_index(other)? < panel.property_index(current)?;
        (before == backwards).then_some(key)
    }

    fn panel(&self) -> &Panel {
        &self.panels[self.settings.tab as usize]
    }

    fn update_section(&mut self, line: usize) {
        let next = if self.settings.shows(Tab::Outline) {
            self.panels[Tab::Outline as usize].rows.current(line)
        } else {
            None
        };
        if next != self.current {
            self.current = next;
            if let Some(i) = next
                && (self.settings.tab != Tab::Outline || self.cursor.is_none())
            {
                self.panels[Tab::Outline as usize]
                    .scroll
                    .scroll_to_item(i, ScrollStrategy::Nearest);
            }
        }
    }

    fn sync(&mut self, editor: &Entity<PlainTextEditor>, cx: &mut App) {
        if self.owner != Some(editor.entity_id()) {
            self.gesture = None;
            self.owner = Some(editor.entity_id());
            self.panels = Default::default();
            self.json = None;
            self.doc = None;
            self.cursor = None;
            self.current = None;
            self.error = None;
            self.last_position = None;
        }
        let e = editor.read(cx);
        let rev = e.input.session.snapshot().revision;
        let caret = e.input.session.selection().head.offset.0;
        self.mode = e.mode();
        if self.read_only != e.input.session.is_read_only() {
            self.read_only = e.input.session.is_read_only();
            self.panels[Tab::Properties as usize].revision = None;
        }
        if e.is_json() {
            self.doc = None;
            self.cursor = None;
            self.current = None;
            self.json
                .get_or_insert_with(Default::default)
                .sync(e.json_snapshot());
            return;
        }
        self.json = None;
        if self.read_only && matches!(self.cursor, Some(Cursor::Add(_))) {
            self.cursor = None;
        }
        if self.last_position.is_none_or(|(old, _)| old != rev) {
            self.error = None;
        }
        self.last_position = Some((rev, caret));
        // Synchronization is shared with editor rendering, including its
        // large-document cutoff. No filesystem reads or second parse.
        if self.mode == EditorMode::PlainText {
            self.doc = None;
        } else if self
            .doc
            .as_ref()
            .is_none_or(|doc| !doc.matches(&e.input.session.snapshot()))
        {
            let next = editor.update(cx, |e, _| e.markdown_snapshot());
            // Editing the body leaves both YAML values and byte offsets
            // untouched. Keep the existing rows without parsing YAML again.
            let props = &mut self.panels[Tab::Properties as usize];
            if let (Some(old), Some(new)) = (&self.doc, &next)
                && props.revision == Some(old.revision)
                && let Some(range) = &old.frontmatter
                && old.frontmatter == new.frontmatter
                && old.source[range.clone()] == new.source[range.clone()]
            {
                props.revision = Some(new.revision);
            }
            self.doc = next;
        }
        let Some(doc) = &self.doc else {
            self.current = None;
            // Incoming links come from other notes. Their target can be
            // displayed as plain text, or exceed the live parsing limit.
            if self.settings.tab != Tab::Links || !self.backlinks.incoming {
                self.cursor = None;
            }
            return;
        };
        for group in &self.settings.groups {
            let tab = group.active;
            if tab == Tab::Calendar {
                continue;
            }
            let panel = &mut self.panels[tab as usize];
            if panel.revision != Some(doc.revision) {
                let rows = Rows::project_cached(doc, tab, editor.read(cx).properties());
                let active = self.settings.tab == tab;
                if active && tab == Tab::Properties {
                    // A save or undo can swap a quick action and a source row.
                    // Keep the keyboard on the same property in either direction.
                    self.cursor = self
                        .cursor
                        .and_then(|c| rows.property_cursor(panel.rows.property_key(c)?));
                    if self.read_only && matches!(self.cursor, Some(Cursor::Add(_))) {
                        self.cursor = None;
                    }
                } else if active
                    && !(tab == Tab::Links && self.backlinks.incoming)
                    && matches!(self.cursor, Some(Cursor::Row(i)) if i >= rows.visible.len())
                {
                    self.cursor = None;
                }
                panel.replace(tab, rows, doc.revision, self.read_only);
            }
        }
        self.update_section(doc.line_at(caret));
    }

    fn target(&self, index: usize) -> Option<Target> {
        self.target_for(self.settings.tab, index)
    }

    fn target_for(&self, tab: Tab, index: usize) -> Option<Target> {
        Some(Target {
            owner: self.owner?,
            revision: self.doc.as_ref()?.revision,
            tab,
            index,
        })
    }

    fn fold(&mut self, index: Option<usize>) {
        let panel = &mut self.panels[Tab::Outline as usize];
        let rows = &mut panel.rows;
        if let Some(i) = index {
            if !rows.items[i].branch() {
                return;
            }
            if !rows.folded.remove(&i) {
                rows.folded.insert(i);
            }
        } else if rows.folded.is_empty() {
            rows.folded.extend(
                rows.items
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.branch())
                    .map(|(i, _)| i),
            );
        } else {
            rows.folded.clear();
        }
        rows.filter();
        self.cursor = index
            .and_then(|i| rows.visible.iter().position(|&n| n == i))
            .map(Cursor::Row);
        if let (Some(doc), Some((_, at))) = (&self.doc, self.last_position) {
            self.update_section(doc.line_at(at));
        }
    }
}

impl AppView {
    pub(super) fn prepare_inspector(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let panel = &mut self.inspector;
        if zoom::base(w.viewport_size().width) >= BREAKPOINT {
            panel.narrow_open = false;
        }
        panel.floating = self.chrome.focused();
        // The Board, PDFs and empty days have no Markdown widgets. Keep the
        // saved note groups intact and only mount their Calendar if selected.
        // JSON has its own structure tree. An explicit Calendar command
        // temporarily replaces it until closing or changing the document.
        if panel.json_calendar != Some(self.editor.entity_id()) || !self.editor.read(cx).is_json() {
            panel.json_calendar = None;
        }
        panel.calendar_only =
            self.tasks.shown || !self.file.is_text() || panel.json_calendar.is_some();
        panel.visible = (!panel.calendar_only || panel.settings.shows(Tab::Calendar))
            && if panel.floating {
                self.chrome.edge() == Some(super::chrome::Edge::Inspector)
            } else {
                panel.settings.shown
                    && (zoom::base(w.viewport_size().width) >= BREAKPOINT || panel.narrow_open)
            };
        if panel.visible && !panel.calendar_only {
            panel.sync(&self.editor, cx);
            panel.panels[Tab::Properties as usize]
                .track_property_input(self.details.inspector_row_input(cx));
        } else {
            if !panel.visible {
                panel.stop_drag();
            }
            panel.doc = None;
            if panel.calendar_only {
                panel.json = None;
            }
            if !panel.visible {
                panel.json_calendar = None;
            }
            if !panel.visible && (panel.focus.is_focused(w) || self.inspector_input_focused(w, cx))
            {
                self.return_to_editor(w, cx);
            }
        }
        self.prepare_backlinks(w, cx);
        self.prepare_website_previews(w);
        self.resume_saved_reminders(w, cx);
        self.sync_calendar_tasks(w, cx);
    }

    pub(super) fn calendar_visible(&self) -> bool {
        self.inspector.visible
            && self.inspector.json.is_none()
            && self.inspector.settings.shows(Tab::Calendar)
    }

    pub(super) fn calendar_key_target(&self) -> bool {
        self.calendar_visible()
            && (self.inspector.calendar_only || self.inspector.settings.tab == Tab::Calendar)
    }

    pub(super) fn properties_visible(&self) -> bool {
        self.inspector.visible
            && !self.inspector.calendar_only
            && self.inspector.settings.shows(Tab::Properties)
    }

    // Match pointer entry to keyboard entry, including in an inactive split.
    // Once a missing key is accepted, sync follows Cursor::Add to its source row.
    pub(in crate::standalone) fn select_inspector_property(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_use_inspector(cx) || !self.properties_visible() || self.inspector.read_only {
            return false;
        }
        let rows = &self.inspector.panels[Tab::Properties as usize].rows;
        let Some(cursor) = rows.property_cursor(key) else {
            return false;
        };
        if self.inspector.settings.tab != Tab::Properties {
            self.select_widget(Tab::Properties, w, cx);
        }
        self.inspector.cursor = Some(cursor);
        self.inspector.reveal_group(w);
        true
    }

    pub(super) fn show_calendar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_use_inspector(cx) {
            return;
        }
        if self.editor.read(cx).is_json() {
            self.inspector.json_calendar = Some(self.editor.entity_id());
        }
        if self.inspector.visible {
            self.select_widget(Tab::Calendar, w, cx);
        } else {
            self.inspector.settings.activate(Tab::Calendar);
            self.toggle_inspector(true, w, cx);
            if self.chrome.focused() {
                self.save_inspector(cx);
            }
        }
    }

    fn save_inspector(&mut self, cx: &mut Context<Self>) {
        self.inspector.storage_error = self
            .explorer
            .save_inspector(&self.inspector.settings)
            .is_err();
        cx.notify();
    }

    fn can_use_inspector(&self, cx: &App) -> bool {
        !self.tasks.editing()
            && !self.tasks.popup_open()
            && !self.busy
            && !self.explorer.is_mutating()
            && self.explorer.name_field().is_none()
            && !self.explorer.menu_open()
            && !self.tabs.menu_open()
            && !self.tabs.dragging()
            && !self.editor.read(cx).context_menu_open(cx)
    }

    pub(super) fn toggle_inspector(&mut self, focus: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_use_inspector(cx) {
            return;
        }
        if (self.tasks.shown || !self.file.is_text()) && (focus || !self.inspector.visible) {
            self.inspector.settings.activate(Tab::Calendar);
        }
        if self.chrome.focused() {
            if self.inspector.visible && !focus {
                self.return_to_editor(w, cx);
            } else {
                self.chrome.reveal(Some(super::chrome::Edge::Inspector));
                self.inspector.cursor = None;
                self.inspector.reveal_group(w);
                w.focus(&self.inspector.focus, cx);
                cx.notify();
            }
            return;
        }
        let panel = &mut self.inspector;
        panel.settings.shown = focus || !panel.visible;
        panel.narrow_open =
            panel.settings.shown && zoom::base(w.viewport_size().width) < BREAKPOINT;
        panel.cursor = None;
        panel.stop_drag();
        if focus || panel.narrow_open {
            panel.reveal_group(w);
            w.focus(&panel.focus, cx);
        } else if panel.focus.is_focused(w) {
            self.return_to_editor(w, cx);
        }
        self.save_inspector(cx);
    }

    fn select_widget(&mut self, tab: Tab, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_use_inspector(cx) || !self.inspector.visible {
            return;
        }
        let panel = &mut self.inspector;
        panel.cursor = None;
        panel.error = None;
        w.focus(&panel.focus, cx);
        let changed = panel.settings.tab != tab;
        panel.settings.activate(tab);
        panel.reveal_group(w);
        if changed {
            self.save_inspector(cx);
        } else {
            cx.notify();
        }
    }

    // A compact overlay covers the jump destination. A docked inspector
    // stays in place, including after explicit opening below the breakpoint.
    pub(super) fn leave_inspector(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.inspector.cursor = None;
        if !self.chrome.focused() && self.inspector_overlays_note(w) {
            self.inspector.narrow_open = false;
        }
        self.return_to_editor(w, cx);
    }

    fn inspector_action(
        &mut self,
        target: Target,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_use_inspector(cx)
            || !self.inspector.visible
            || self.editor.entity_id() != target.owner
            || (target.tab == Tab::Links && self.inspector.backlinks.incoming)
            || !self.inspector.settings.shows(target.tab)
        {
            return;
        }
        let panel = &mut self.inspector;
        let Some(doc) = panel.doc.clone() else { return };
        let e = self.editor.read(cx);
        if e.input.held()
            || e.mode() == EditorMode::PlainText
            || doc.revision != target.revision
            || !doc.matches(&e.input.session.snapshot())
        {
            return;
        }
        panel.error = None;
        let Some(row) = panel.panels[target.tab as usize]
            .rows
            .items
            .get(target.index)
        else {
            return;
        };
        match (action, &row.detail) {
            (Action::FindProperty, Detail::Property(_)) => {
                let key = row.label.clone();
                if self.can_find_property(&key, cx) {
                    self.select_widget(Tab::Properties, w, cx);
                    let panel = &mut self.inspector;
                    panel.cursor = panel.panel().rows.property_cursor(&key);
                    self.find_notes_by_property(&key, w, cx);
                }
            }
            (Action::EditProperty, Detail::Property(_)) => {
                let key = row.label.clone();
                self.edit_inspector_property(&key, w, cx);
            }
            (Action::Jump, _) => {
                // A link row navigates to its source line. Keep its exact span
                // for opening, including multiple links on the same line.
                let at = if target.tab == Tab::Links {
                    doc.lines[row.line].range.start
                } else {
                    row.at
                };
                Self::reveal_note_offset(&self.editor, at, cx);
                self.leave_inspector(w, cx);
            }
            (Action::Fold, Detail::Heading { .. }) => {
                panel.settings.activate(target.tab);
                panel.fold(Some(target.index));
                w.focus(&panel.focus, cx);
                self.save_inspector(cx);
            }
            (
                Action::Toggle,
                Detail::Check {
                    marker, checked, ..
                },
            ) => {
                if e.input.session.is_read_only() {
                    return;
                }
                let edit = Edit::new(*marker..*marker + 1, if *checked { " " } else { "x" });
                if self
                    .editor
                    .update(cx, |e, cx| e.apply_host_edit(doc.revision, edit, cx))
                    .is_err()
                {
                    panel.error = Some((target.tab, "The note changed. Try again."));
                }
            }
            (
                Action::Preview,
                Detail::Link {
                    destination,
                    image: false,
                    wiki: false,
                    ..
                },
            ) => {
                let destination = destination.clone();
                self.load_website_preview(target, &destination, w, cx);
            }
            (
                Action::Open,
                Detail::Link {
                    id,
                    destination,
                    image,
                    wiki,
                },
            ) => {
                let id = *id;
                let section = !image && destination.starts_with('#');
                if section
                    && let Some(path) = self.file.path.as_deref()
                    && !obim_native_editor::surface::allowed_sections(&path.to_string_lossy())
                {
                    panel.error = Some((
                        target.tab,
                        "Rename the note to remove #, %, [, ], ^, | or other invalid filename characters before linking to its sections. You can still link to the whole note.",
                    ));
                } else if self
                    .editor
                    .update(cx, |e, cx| e.open_markdown_link(&doc, id, cx))
                {
                    self.leave_inspector(w, cx);
                } else {
                    let message = if section {
                        "Section not found in this note."
                    } else if !wiki && model::has_scheme(destination) {
                        "This link type cannot be opened from the sidebar."
                    } else {
                        "Could not open this link."
                    };
                    panel.error = Some((target.tab, message));
                }
            }
            _ => return,
        }
        cx.notify();
    }
}
