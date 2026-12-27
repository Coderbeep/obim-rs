//! Temporary constraints on Quick Open. The query field keeps
//! keyboard, IME and Undo ownership while the user chooses a typed value.
use super::*;
use chrono::NaiveDate;
use property::{PropertyQuery, Scalar};
use std::path::PathBuf;

#[cfg(feature = "markdown-check")]
mod check;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Constraint {
    Property(PropertyQuery),
    Days {
        folder: PathBuf,
        before: NaiveDate,
        span: Option<i64>,
    },
}

enum Options {
    Property { key: String, values: Vec<Scalar> },
    Days { folder: PathBuf, before: NaiveDate },
}

pub(in crate::standalone::explorer) struct NoteScope {
    options: Options,
    pub current: usize,
    pub selected: Option<usize>,
    pub(super) offset: usize,
    pub anchor: ui::HitBox,
    pub scroll: UniformListScrollHandle,
}

impl NoteScope {
    fn new(options: Options) -> Self {
        // A single property value is an unambiguous default. A list
        // starts at “Any value” until the user chooses the item.
        let current =
            usize::from(matches!(&options, Options::Property { values, .. } if values.len()==1));
        Self {
            options,
            current,
            selected: None,
            offset: 0,
            anchor: ui::HitBox::default(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn days(&self) -> bool {
        matches!(self.options, Options::Days { .. })
    }

    pub fn title(&self) -> &str {
        match &self.options {
            Options::Days { .. } => "Daily notes",
            Options::Property { key, .. } => key,
        }
    }

    pub fn count(&self) -> usize {
        match &self.options {
            Options::Days { .. } => 3,
            Options::Property { values, .. } => values.len() + 1,
        }
    }

    pub(super) fn query(&self) -> Constraint {
        match &self.options {
            Options::Days { folder, before } => Constraint::Days {
                folder: folder.clone(),
                before: *before,
                span: [Some(7), Some(30), None][self.current],
            },
            Options::Property { key, values } => {
                let query = PropertyQuery::key(key);
                Constraint::Property(match self.current {
                    0 => query,
                    i => query.with_value(values[i - 1].clone()),
                })
            }
        }
    }

    pub fn label(&self, at: usize) -> String {
        match &self.options {
            Options::Days { .. } => {
                ["Previous 7 days", "Previous 30 days", "All past days"][at].into()
            }
            Options::Property { values, .. } => {
                if at == 0 {
                    "Any value".into()
                } else {
                    values[at - 1].caption()
                }
            }
        }
    }

    fn select(&mut self, at: usize) {
        self.selected = Some(at);
        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
    }
}

impl Picker {
    pub(in crate::standalone::explorer) fn scope_pages(&self) -> Option<(usize, usize)> {
        let total = self.scope_result_count()?;
        (total > engine::RESULTS).then_some((self.scope.as_ref()?.offset, total))
    }

    pub(super) fn turn_page(&mut self, forward: bool) -> bool {
        let Some((start, total)) = self.scope_pages() else {
            return false;
        };
        let next = if forward {
            start + engine::RESULTS
        } else {
            start.saturating_sub(engine::RESULTS)
        };
        if next == start || next >= total {
            return false;
        }
        self.scope.as_mut().unwrap().offset = next;
        true
    }
}

impl AppView {
    pub(in crate::standalone::explorer) fn browse_scope(
        &mut self,
        owner: EntityId,
        forward: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.explorer.picker else {
            return;
        };
        let field = picker.field.read(cx);
        if picker.field.entity_id() != owner
            || picker.scope.as_ref().is_none_or(|s| s.selected.is_some())
            || field.input.held()
            || field.context_menu_open(cx)
            || !picker.turn_page(forward)
        {
            return;
        }
        picker.field.update(cx, |field, cx| field.focus(w, cx));
        self.search(Request::OpenOrFilter, w, cx);
    }

    pub(in crate::standalone) fn review_days(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.explorer.folder.is_none() {
            Self::error(
                "Open a workspace",
                "Choose a workspace with daily notes to review.",
                w,
                cx,
            );
            return;
        }
        if self.can_change_tab(cx) && !self.tasks.shown {
            let options = Options::Days {
                folder: self.explorer.daily_directory.clone(),
                before: chrono::Local::now().date_naive(),
            };
            self.pick_scoped_item(vec![], Some(NoteScope::new(options)), w, cx);
        }
    }

    pub(in crate::standalone) fn pick_property(
        &mut self,
        key: &str,
        values: Vec<Scalar>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pick_scoped_item(
            vec![],
            Some(NoteScope::new(Options::Property {
                key: key.to_owned(),
                values,
            })),
            w,
            cx,
        );
    }

    pub(in crate::standalone::explorer) fn toggle_scope_options(
        &mut self,
        owner: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.explorer.picker else {
            return;
        };
        let Some(scope) = &mut picker.scope else {
            return;
        };
        let input = picker.field.read(cx);
        if picker.field.entity_id() != owner || input.input.held() || input.context_menu_open(cx) {
            return;
        }
        if scope.selected.take().is_none() {
            scope.select(scope.current);
            if let Some(pending) = &mut picker.pending {
                pending.accept = None;
            }
        }
        picker.field.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
    }

    pub(in crate::standalone::explorer) fn apply_scope_option(
        &mut self,
        owner: EntityId,
        at: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.explorer.picker else {
            return;
        };
        let Some(scope) = &mut picker.scope else {
            return;
        };
        let input = picker.field.read(cx);
        if picker.field.entity_id() != owner || input.input.held() || input.context_menu_open(cx) {
            return;
        }
        let clear = scope.count();
        if at.is_some_and(|at| scope.selected.is_none() || at > clear) {
            return;
        }
        if let Some(at) = at.filter(|at| *at != clear) {
            scope.selected = None;
            if scope.current == at {
                picker.field.update(cx, |field, cx| field.focus(w, cx));
                cx.notify();
                return;
            }
            scope.current = at;
            scope.offset = 0;
        } else {
            picker.scope = None;
            picker.filter = Filter::All;
        }
        picker.field.update(cx, |field, cx| field.focus(w, cx));
        // Never show hits from the previous scope under the new chip.
        picker.results.clear();
        picker.reset_cursor();
        picker.shown = Listing::Loading;
        picker.warning = None;
        self.search(Request::OpenOrFilter, w, cx);
    }

    pub(super) fn scope_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(picker) = &mut self.explorer.picker else {
            return false;
        };
        let Some(scope) = &mut picker.scope else {
            return false;
        };
        let input = picker.field.read(cx);
        if input.input.held() || input.context_menu_open(cx) {
            return false;
        }
        let owner = picker.field.entity_id();
        let k = &event.keystroke;
        let key = k.key.as_str();
        let plain = k.modifiers == Modifiers::default();
        if key == "tab" && !k.modifiers.modified() {
            self.toggle_scope_options(owner, w, cx);
            return true;
        }
        let Some(at) = scope.selected else {
            if plain && matches!(key, "pageup" | "pagedown") && picker.query.trim().is_empty() {
                if let Some(pending) = &mut picker.pending {
                    if pending.accept.is_none() {
                        pending.navigation.push(key.to_owned());
                    }
                    return true;
                }
                if picker.scope_pages().is_some() {
                    self.browse_scope(owner, key == "pagedown", w, cx);
                    return true;
                }
            }
            if key == "backspace" && plain && !event.is_held && picker.query.is_empty() {
                self.apply_scope_option(owner, None, w, cx);
                return true;
            }
            return false;
        };
        let last = scope.count();
        match key {
            "escape" => self.toggle_scope_options(owner, w, cx),
            "up" => scope.select(at.saturating_sub(1)),
            "down" => scope.select((at + 1).min(last)),
            "home" => scope.select(0),
            "end" => scope.select(last),
            "enter" | "space" if !event.is_held => self.apply_scope_option(owner, Some(at), w, cx),
            "enter" | "space" => (),
            _ => {
                scope.selected = None;
                cx.notify();
                return false;
            }
        }
        cx.notify();
        true
    }
}
