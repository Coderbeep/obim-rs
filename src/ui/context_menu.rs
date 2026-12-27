//! Declarative GPUI menus shared by the editor and its host.
//!
//! Views own typed commands and their targets. A menu owns only the path
//! through the items, interaction and presentation. No global command IDs,
//! document references or copies of the application's focus state are needed.
pub mod search;
use super::{HitBox, icons, metrics};
#[cfg(test)]
mod tests;
mod view;

use super::zoom::{self, px};
use gpui::{prelude::*, *};
use std::time::Duration;

/// One context gesture for a card, file row or empty pane. Consume it before
/// an ancestor opens a second menu over the same target.
pub trait ContextMenuExt: InteractiveElement {
    /// Keep a menu button's measured anchor and accessibility state together.
    /// Attach only to enabled controls. GPUI stores one synthetic accessibility
    /// callback, so a popup callback would replace a disabled state.
    fn menu_trigger(self, trigger: &MenuTrigger, expanded: bool) -> Self
    where
        Self: StatefulInteractiveElement + ParentElement + Styled,
    {
        self.relative()
            .child(trigger.0.measure())
            .aria_expanded(expanded)
            .a11y_synthetic_children(|builder| {
                builder
                    .parent_node()
                    .set_has_popup(accesskit::HasPopup::Menu);
            })
    }

    fn on_context_menu(
        self,
        open: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        // Capture before GPUI queues a primary click or drag on Control-click.
        self.capture_any_mouse_down(context_gesture(open))
    }

    /// Empty space around nested targets. Give child rows first refusal.
    fn on_context_menu_fallback(
        self,
        open: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_any_mouse_down(context_gesture(open))
    }
}
impl<E: InteractiveElement> ContextMenuExt for E {}

fn context_gesture(
    open: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) {
    move |event, w, cx| {
        if event.button == MouseButton::Right
            || (event.button == MouseButton::Left && event.modifiers.control)
        {
            w.prevent_default();
            cx.stop_propagation();
            open(event, w, cx);
        }
    }
}

/// Attach with [ContextMenuExt::menu_trigger] to anchor a dropdown from the
/// keyboard or a pointer. Bounds follow layout, including nested scrolling.
#[derive(Clone, Default)]
pub struct MenuTrigger(HitBox);

impl MenuTrigger {
    pub fn bottom_left(&self) -> Point<Pixels> {
        self.0.get().bottom_left() + point(px(0.), px(metrics::POPOVER_GAP))
    }

    pub fn bottom_right(&self) -> Point<Pixels> {
        self.0.get().bottom_right() + point(px(0.), px(metrics::POPOVER_GAP))
    }
}

/// An owner may implement this for several command types. Keep focus on the
/// originating view and call [ContextMenu::key] before its ordinary shortcuts.
pub trait MenuHost<A>: Sized + 'static {
    fn active_menu(&mut self) -> Option<&mut ContextMenu<A>>;

    /// Take the menu before running the command. None means cancellation.
    /// This also lets a command safely open a different menu or a dialog.
    fn finish_menu(&mut self, action: Option<A>, window: &mut Window, cx: &mut Context<Self>);
}

enum Kind<A> {
    Action(A),
    Submenu(Vec<MenuItem<A>>),
    Separator,
    Heading,
    Message,
}

#[derive(Clone, Copy)]
enum Mark {
    Radio(bool),
    Check(bool),
}

/// A row in a context menu. An empty submenu is disabled automatically.
pub struct MenuItem<A> {
    label: SharedString,
    compact_label: Option<&'static str>,
    detail: Option<SharedString>,
    suggestion: Option<(SharedString, Option<&'static str>)>,
    kind: Kind<A>,
    icon: Option<&'static [u8]>,
    glyph: Option<&'static str>,
    shortcut: Option<SharedString>,
    color: Option<u32>,
    mark: Option<Mark>,
    disabled: bool,
    danger: bool,
}

impl<A> MenuItem<A> {
    fn new(label: impl Into<SharedString>, kind: Kind<A>) -> Self {
        let disabled = matches!(kind, Kind::Separator | Kind::Heading | Kind::Message);
        let label = label.into();
        // User-authored project names, keys and file names can contain line
        // breaks. The measured label and the painted row must agree.
        let label = if label.contains(['\n', '\r']) {
            label.replace(['\n', '\r'], " ").into()
        } else {
            label
        };
        Self {
            label,
            compact_label: None,
            detail: None,
            suggestion: None,
            kind,
            icon: None,
            glyph: None,
            shortcut: None,
            color: None,
            mark: None,
            disabled,
            danger: false,
        }
    }

    pub fn action(label: impl Into<SharedString>, command: A) -> Self {
        Self::new(label, Kind::Action(command))
    }

    pub fn submenu(label: impl Into<SharedString>, items: Vec<Self>) -> Self {
        let empty = items.is_empty();
        Self::new(label, Kind::Submenu(items)).disabled(empty)
    }

    pub fn separator() -> Self {
        Self::new("", Kind::Separator)
    }

    /// Noninteractive group label. Keyboard navigation skips this row.
    pub fn heading(label: impl Into<SharedString>) -> Self {
        Self::new(label, Kind::Heading)
    }

    /// Keep a full accessible name when the viewport clips the menu.
    pub fn compact_label(mut self, label: &'static str) -> Self {
        self.compact_label = Some(label);
        self
    }

    /// Place secondary context below the title, e.g. a file's relative path.
    pub fn detail(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.detail = Some(if text.contains(['\n', '\r']) {
            text.replace(['\n', '\r'], " ").into()
        } else {
            text
        });
        self
    }

    /// File extension or heading level and optional trailing match kind for
    /// inline completions. Preserve source case when following a selection.
    pub fn suggestion(
        mut self,
        format: impl Into<SharedString>,
        kind: Option<&'static str>,
    ) -> Self {
        self.suggestion = Some((format.into(), kind));
        self
    }

    fn full_label(&self) -> SharedString {
        self.detail.as_ref().map_or_else(
            || self.label.clone(),
            |tail| format!("{}, {tail}", self.label).into(),
        )
    }

    pub fn message(label: impl Into<SharedString>) -> Self {
        Self::new(label, Kind::Message)
    }

    pub fn icon(mut self, data: &'static [u8]) -> Self {
        self.icon = Some(data);
        self
    }

    pub fn glyph(mut self, glyph: &'static str) -> Self {
        self.glyph = Some(glyph);
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }

    /// One choice in a mutually exclusive group.
    pub fn radio(mut self, checked: bool) -> Self {
        self.mark = Some(Mark::Radio(checked));
        self
    }

    /// An independent on/off choice.
    pub fn checked(mut self, checked: bool) -> Self {
        self.mark = Some(Mark::Check(checked));
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled |= disabled;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

struct Level {
    selected: Option<usize>,
    scroll: ScrollHandle,
}

impl Level {
    fn new<A>(rows: &[MenuItem<A>], keyboard: bool) -> Self {
        let selected = if keyboard {
            rows.iter().position(|row| !row.disabled)
        } else {
            None
        };
        let scroll = ScrollHandle::new();
        if let Some(index) = selected {
            scroll.scroll_to_item(index);
        }
        Self { selected, scroll }
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Placement {
    #[default]
    Pointer,
    End,
    Picker,
}

/// A transient menu. Rows stay immutable while open, so a rescan or a
/// virtualized list redraw can't retarget an index to a different command.
pub struct ContextMenu<A> {
    name: SharedString,
    position: Point<Pixels>,
    placement: Placement,
    min_width: f32,
    picker_query: SharedString,
    picker_hint: Option<&'static str>,
    items: Vec<MenuItem<A>>,
    levels: Vec<Level>,
    pending: Option<((usize, usize), Task<()>)>,
}

impl<A> ContextMenu<A> {
    pub fn new(
        name: impl Into<SharedString>,
        position: Point<Pixels>,
        items: Vec<MenuItem<A>>,
    ) -> Self {
        let root = Level::new(&items, true);
        Self {
            name: name.into(),
            position,
            placement: Placement::Pointer,
            min_width: 0.,
            picker_query: SharedString::default(),
            picker_hint: None,
            items,
            levels: vec![root],
            pending: None,
        }
    }

    /// Reserve a consistent root width in logical pixels for related menus.
    /// Submenus still fit their own contents, subject to the viewport.
    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }

    /// Focus the current choice on opening a settings menu.
    pub fn initial_selection(mut self, index: usize) -> Self {
        if self.items.get(index).is_some_and(|row| !row.disabled) {
            self.levels[0].selected = Some(index);
            self.levels[0].scroll.scroll_to_item(index);
        }
        self
    }

    /// Align the trailing edge with the trigger (e.g. a toolbar button).
    pub fn align_end(mut self) -> Self {
        self.placement = Placement::End;
        self
    }

    /// Nonmodal completions accept Tab and let ordinary typing reach the field.
    pub fn picker(mut self) -> Self {
        self.placement = Placement::Picker;
        self
    }

    /// Emphasize the current query in result titles and paths. A contextual
    /// hint sits beside the keyboard shortcuts when the footer has space.
    pub fn picker_query(
        mut self,
        query: impl Into<SharedString>,
        hint: Option<&'static str>,
    ) -> Self {
        self.picker_query = query.into();
        self.picker_hint = hint;
        self
    }

    pub fn position(&self) -> Point<Pixels> {
        self.position
    }

    pub fn reposition(&mut self, position: Point<Pixels>) {
        self.position = position;
    }

    pub fn retain_selection(&mut self, previous: &Self) {
        if let Some(selected) = previous.levels[0].selected
            && let Some(index) = self.items.iter().position(|row| {
                !row.disabled
                    && row.label == previous.items[selected].label
                    && row.detail == previous.items[selected].detail
                    && row.suggestion == previous.items[selected].suggestion
            })
        {
            self.levels[0].selected = Some(index);
            self.levels[0].scroll = previous.levels[0].scroll.clone();
            self.levels[0].scroll.scroll_to_item(index);
        }
    }

    #[cfg(feature = "ui-catalog")]
    pub fn scroll_handle(&self) -> ScrollHandle {
        self.levels.last().unwrap().scroll.clone()
    }

    /// Hit the actual GPUI row in headless input checks, including scrolled menus.
    #[cfg(feature = "ui-catalog")]
    pub fn item_bounds(&self, label: &str) -> Option<Bounds<Pixels>> {
        self.levels
            .iter()
            .enumerate()
            .rev()
            .find_map(|(depth, level)| {
                let ix = self
                    .rows(depth)
                    .iter()
                    .position(|row| row.full_label().as_ref() == label)?;
                let b = level.scroll.bounds_for_item(ix)?;
                Some(Bounds::new(b.origin + level.scroll.offset(), b.size))
            })
    }

    fn rows(&self, depth: usize) -> &[MenuItem<A>] {
        let mut rows = self.items.as_slice();
        for level in &self.levels[..depth] {
            let Kind::Submenu(children) = &rows[level.selected.unwrap()].kind else {
                unreachable!("only submenu rows can open a level")
            };
            rows = children;
        }
        rows
    }

    fn highlight(&mut self, depth: usize, index: usize, keyboard: bool) {
        self.levels.truncate(depth + 1);
        let level = &mut self.levels[depth];
        level.selected = Some(index);
        if keyboard {
            level.scroll.scroll_to_item(index);
        }
    }

    fn step(&mut self, depth: usize, key: &str) {
        let rows = self.rows(depth);
        let n = rows.len();
        let current = self.levels[depth].selected;
        let next = match key {
            "home" => rows.iter().position(|row| !row.disabled),
            "end" => rows.iter().rposition(|row| !row.disabled),
            "up" => (0..n)
                .map(|d| (current.unwrap_or(0) + n - 1 - d) % n)
                .find(|&i| !rows[i].disabled),
            _ => (0..n)
                .map(|d| (current.map_or(0, |i| i + 1) + d) % n)
                .find(|&i| !rows[i].disabled),
        };
        if let Some(index) = next {
            self.highlight(depth, index, true);
        }
    }

    fn hover(&mut self, depth: usize, index: usize) {
        let row = &self.rows(depth)[index];
        if row.disabled {
            self.levels.truncate(depth + 1);
            self.levels[depth].selected = None;
            return;
        }
        let child = match &row.kind {
            Kind::Submenu(rows) => Some(Level::new(rows, false)),
            _ => None,
        };
        self.highlight(depth, index, false);
        if let Some(child) = child {
            self.levels.push(child);
        }
    }
}

enum Decision<A> {
    Stay,
    Close(Option<A>),
    PassThrough,
}

impl<A: Clone + 'static> ContextMenu<A> {
    fn activate(&mut self, depth: usize, index: usize, open_only: bool) -> Decision<A> {
        let Some(row) = self.rows(depth).get(index).filter(|r| !r.disabled) else {
            return Decision::Stay;
        };
        match &row.kind {
            Kind::Submenu(children) => {
                let child = Level::new(children, true);
                self.highlight(depth, index, true);
                self.levels.push(child);
                Decision::Stay
            }
            Kind::Action(command) if !open_only => Decision::Close(Some(command.clone())),
            _ => Decision::Stay,
        }
    }

    fn navigate(&mut self, event: &KeyDownEvent) -> Decision<A> {
        self.pending = None;
        let k = &event.keystroke;
        let key = k.key.as_str();
        let picker = self.placement == Placement::Picker;
        if picker
            && (k.modifiers.modified()
                || !matches!(key, "escape" | "up" | "down" | "enter" | "tab"))
        {
            return Decision::PassThrough;
        }
        let depth = self.levels.len() - 1;
        match key {
            "up" | "down" | "home" | "end" => self.step(depth, key),
            "escape" | "left" if depth > 0 => {
                self.levels.pop();
            }
            "escape" => return Decision::Close(None),
            "tab" if !picker => return Decision::Close(None),
            "enter" | "space" | " " | "right" | "tab" if !event.is_held => {
                if let Some(i) = self.levels[depth].selected {
                    return self.activate(depth, i, key == "right");
                } else if depth > 0 {
                    self.step(depth, "home");
                } else if picker {
                    return Decision::Close(None);
                }
            }
            _ => {}
        }
        Decision::Stay
    }

    /// Returns true if the menu consumed the key. Held Enter/Space events
    /// never dispatch a second action. Escape closes one level at a time.
    pub fn key<V: MenuHost<A>>(
        host: &mut V,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        let Some(menu) = host.active_menu() else {
            return false;
        };
        let outcome = menu.navigate(event);
        let consumed = !matches!(outcome, Decision::PassThrough);
        Self::apply(host, outcome, w, cx);
        if consumed {
            cx.stop_propagation();
        }
        consumed
    }

    fn apply<V: MenuHost<A>>(
        host: &mut V,
        outcome: Decision<A>,
        w: &mut Window,
        cx: &mut Context<V>,
    ) {
        match outcome {
            Decision::Stay => {}
            Decision::Close(action) => host.finish_menu(action, w, cx),
            Decision::PassThrough => host.finish_menu(None, w, cx),
        }
        cx.notify();
    }

    fn pointer<V: MenuHost<A>>(host: &mut V, depth: usize, index: usize, cx: &mut Context<V>) {
        let Some(menu) = host.active_menu() else {
            return;
        };
        if depth >= menu.levels.len() || index >= menu.rows(depth).len() {
            return;
        }
        if menu
            .pending
            .as_ref()
            .is_some_and(|(p, _)| *p == (depth, index))
        {
            return;
        }
        menu.pending = None;
        let current = &menu.levels[depth];
        let row = &menu.rows(depth)[index];
        let has_child = menu.levels.len() > depth + 1;
        if (row.disabled && current.selected.is_none())
            || (current.selected == Some(index)
                && (has_child || !matches!(row.kind, Kind::Submenu(_))))
        {
            return;
        }
        if has_child {
            // Allow diagonal travel into the child without replacing it when
            // the pointer briefly crosses a neighboring parent row.
            let task = cx.spawn(async move |entity, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                _ = entity.update(cx, |host, cx| {
                    if let Some(menu) = host.active_menu()
                        && menu
                            .pending
                            .as_ref()
                            .is_some_and(|(p, _)| *p == (depth, index))
                    {
                        menu.pending = None;
                        menu.hover(depth, index);
                        cx.notify();
                    }
                });
            });
            menu.pending = Some(((depth, index), task));
        } else {
            menu.hover(depth, index);
            cx.notify();
        }
    }
}
