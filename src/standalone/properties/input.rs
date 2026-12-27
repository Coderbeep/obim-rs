use super::*;

impl AppView {
    pub(in crate::standalone) fn enter_details(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.details.expanded = true;
        let pos = self.field_position(None, cx);
        if pos == 1 {
            self.start_name(None, w, cx);
        } else {
            self.focus_details(pos, w, cx);
        }
    }

    pub(super) fn field_position(&self, key: Option<&str>, cx: &App) -> usize {
        let Some(parsed) = self.editor.read(cx).properties() else {
            return 0;
        };
        1 + model::header_fields(&parsed.fields)
            .take_while(|f| Some(f.key.as_str()) != key)
            .count()
    }

    pub(super) fn focus_details(&mut self, pos: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.details.clear();
        self.editor.update(cx, |editor, cx| {
            editor.reveal_header(Some(self.details.scroll.bounds()), cx)
        });
        self.details.cursor = pos;
        self.details.scroll.scroll_to_item(pos);
        let focus = self.details.focus.get_or_insert_with(|| cx.focus_handle());
        w.focus(focus, cx);
        cx.notify();
    }

    pub(super) fn leave_details(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let inspector = self.details.draft(Site::Inspector).is_some();
        self.details.clear();
        if inspector {
            w.focus(&self.inspector.focus, cx);
        } else {
            self.editor.update(cx, |e, cx| e.focus(w, cx));
        }
        cx.notify();
    }

    pub(super) fn step_details(
        &mut self,
        cursor: usize,
        down: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let last = if self.details.expanded {
            self.field_position(None, cx)
        } else {
            0
        };
        if down && cursor >= last {
            self.leave_details(w, cx);
        } else {
            self.focus_details(
                if down {
                    cursor + 1
                } else {
                    cursor.saturating_sub(1)
                },
                w,
                cx,
            );
        }
    }

    pub(super) fn toggle_details(
        &mut self,
        keyboard: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = !self.details.expanded;
        if !self.finish_field(w, cx) {
            return;
        }
        self.details.expanded = next;
        if self.details.expanded && self.field_position(None, cx) == 1 {
            self.start_name(None, w, cx);
        } else if keyboard {
            self.focus_details(0, w, cx);
        } else {
            // Merely disclosing rows preserves the selection and input focus.
            self.leave_details(w, cx);
        }
    }

    pub(super) fn cancel_header_field(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let adding = self
            .details
            .draft(Site::Header)
            .is_some_and(|d| d.control.row().is_none());
        let index = if adding && self.field_position(None, cx) == 1 {
            self.details.expanded = false;
            0
        } else {
            self.details.cursor
        };
        self.focus_details(index, w, cx);
    }

    pub(in crate::standalone) fn property_menu_key(
        &mut self,
        key: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(d) = &self.details.draft
            && d.has_focus(w, cx)
        {
            let input = d.active_input(w, cx);
            if matches!(key, "alt-down" | "shift-f10")
                && matches!(d.control, Control::Name { previous: None, .. })
                && !input.read(cx).input.held()
            {
                self.details.draft.as_mut().unwrap().toggle_type_choice(cx);
                cx.notify();
                return true;
            }
            if d.control.priority() {
                if key == "alt-down" {
                    let draft = self.details.draft.as_mut().unwrap();
                    draft.dismissed = false;
                    draft.filter(cx);
                    cx.notify();
                }
                return true;
            }
            if key == "alt-down"
                && !input.read(cx).input.held()
                && matches!(
                    d.control,
                    Control::Value {
                        ty: FieldType::Date | FieldType::DateTime,
                        ..
                    }
                )
            {
                self.toggle_calendar(w, cx);
                return true;
            }
            // After accepting a list item a fresh, empty Add input remains
            // active. Undo here belongs to the accepted item, while a typed
            // (or locally undone) draft always owns its clipboard and history.
            if key == "cmd-z"
                && d.after_list_edit
                && d.original.is_empty()
                && self.check_field(d.target, cx).is_ok()
                && d.revision == Revision(0)
                && !d.field.read(cx).input.held()
            {
                self.leave_details(w, cx);
                self.editor.update(cx, |e, cx| e.menu_key(key, w, cx));
                return true;
            }
            if matches!(
                key,
                "cmd-z"
                    | "cmd-shift-z"
                    | "cmd-x"
                    | "cmd-c"
                    | "cmd-v"
                    | "cmd-shift-v"
                    | "cmd-a"
                    | "shift-f10"
            ) {
                input.update(cx, |field, cx| field.menu_key(key, w, cx));
            }
            return true;
        }
        if self.details.focus.as_ref().is_some_and(|f| f.is_focused(w)) {
            match key {
                "cmd-z" | "cmd-shift-z" | "cmd-f" | "cmd-/" => {
                    self.details.clear();
                    self.editor.update(cx, |e, cx| {
                        if key == "cmd-/" {
                            // Source mode unmounts the entire header.
                            e.focus(w, cx);
                        }
                        e.menu_key(key, w, cx)
                    });
                }
                "cmd-enter" => self.edit_property(None, w, cx),
                "shift-f10" => {
                    if let Some(key) = self.current_key(cx) {
                        self.field_menu(&key, w, cx);
                    }
                }
                _ => {}
            }
            return true;
        }
        false
    }

    fn current_key(&self, cx: &App) -> Option<String> {
        let index = self.details.cursor.checked_sub(1)?;
        let parsed = self.editor.read(cx).properties()?;
        Some(model::header_fields(&parsed.fields).nth(index)?.key.clone())
    }

    fn row_key(&mut self, key: &str, shift: bool, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let pos = self.details.cursor;
        if let Some(menu) = &mut self.details.menu {
            use FieldAction::*;
            match (menu.action, key) {
                (Choose(_), "left" | "escape") => {
                    menu.action = Type;
                }
                (_, "escape" | "left") => self.focus_details(pos, w, cx),
                (Reset(ty), "enter" | "space") => self.change_type(ty, true, w, cx),
                (Reset(_), _) => return false,
                (Type, "enter" | "space" | "right") => menu.open_types(),
                (Delete, "enter" | "space") => self.delete_field(w, cx),
                (Find, "enter" | "space") => {
                    let (target, key) = (menu.target, menu.key.clone());
                    self.find_from_field_menu(target, &key, w, cx);
                }
                (Type, "down") | (Delete, "up") if menu.find => menu.action = Find,
                (Type | Find | Delete, "home") | (Delete, "up" | "down") | (Find, "up") => {
                    menu.action = Type
                }
                (Type | Find | Delete, "end") | (Type, "up" | "down") | (Find, "down") => {
                    menu.action = Delete
                }
                (Choose(i), "up" | "down" | "home" | "end") => {
                    let len = model::TYPES.len();
                    let start = match key {
                        "home" => len - 1,
                        "end" => 0,
                        _ => i,
                    };
                    let step = if matches!(key, "up" | "end") {
                        len - 1
                    } else {
                        1
                    };
                    if let Some(next) = (1..=len)
                        .map(|n| (start + n * step) % len)
                        .find(|&j| menu.accepts(model::TYPES[j].0))
                    {
                        menu.action = Choose(next);
                    }
                }
                (Choose(i), "enter" | "space") => {
                    let ty = model::TYPES[i].0;
                    if menu.accepts(ty) {
                        self.change_type(ty, false, w, cx);
                    }
                }
                _ => return false,
            }
            cx.notify();
            return true;
        }
        let name = self.current_key(cx);
        match key {
            "escape" => self.leave_details(w, cx),
            "up" | "down" | "tab" => {
                self.step_details(pos, key == "down" || key == "tab" && !shift, w, cx)
            }
            "home" => self.focus_details(0, w, cx),
            "end" if self.details.expanded => {
                self.focus_details(self.field_position(None, cx), w, cx)
            }
            "enter" | "space" if pos == 0 => self.toggle_details(true, w, cx),
            "right" if pos == 0 && !self.details.expanded => self.toggle_details(true, w, cx),
            "left" if pos == 0 && self.details.expanded => self.toggle_details(true, w, cx),
            "left" | "f2" if name.is_some() => self.start_name(name.as_deref(), w, cx),
            "right"
                if name
                    .as_deref()
                    .and_then(|k| self.field(k, cx))
                    .is_some_and(|f| matches!(f.value, Value::Boolean(_))) =>
            {
                // Moving across a checkbox row must never change its value.
            }
            "enter" | "space" | "right" => self.edit_property(name.as_deref(), w, cx),
            _ => return false,
        }
        true
    }

    fn move_field_caret(&self, end: bool, cx: &mut Context<Self>) {
        if let Some(d) = &self.details.draft {
            d.field.update(cx, |e, cx| {
                let at = if end {
                    e.input.session.snapshot().len_bytes()
                } else {
                    0
                };
                let _ = e.input.select(at, false);
                cx.notify();
            });
        }
    }

    fn select_token(
        &mut self,
        key: &str,
        index: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_item(key, index, w, cx);
        if let Some(d) = &mut self.details.draft {
            d.token_selected = index.is_some();
            d.dismissed = d.token_selected;
            cx.notify();
        }
    }

    fn step_number(&mut self, up: bool, cx: &mut Context<Self>) {
        let Some(d) = &self.details.draft else { return };
        let raw = d.field.read(cx).input.text();
        let value = match model::input("", FieldType::Number, &raw) {
            Ok(Value::Number(n)) => n,
            _ if raw.trim().is_empty() => 0.,
            _ if raw == d.original => {
                let Some(Value::Number(n)) = d
                    .control
                    .row()
                    .and_then(|k| self.field(k, cx))
                    .map(|f| &f.value)
                else {
                    return;
                };
                *n
            }
            _ => return,
        };
        let next = value + if up { 1. } else { -1. };
        if next.abs() <= 9_007_199_254_740_991. && next != value {
            // Step by one at the displayed decimal precision. For example,
            // 0.1 → 1.1 → 0.1 should not leave a floating-point residue.
            let text = value.to_string();
            let places = text.split_once('.').map_or(0, |(_, digits)| digits.len());
            Draft::replace_input(&d.field, &format!("{next:.places$}"), cx);
        }
    }

    fn draft_key(
        &mut self,
        key: &str,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(d) = &mut self.details.draft else {
            return false;
        };
        let field = d.active_input(w, cx).read(cx);
        if !d.has_focus(w, cx) || field.input.held() || field.context_menu_open(cx) {
            return false;
        }
        if let Some(selected) = d.type_choice {
            let count = model::TYPES.len();
            let fixed = required(field.input.text().trim()).is_some();
            match key {
                "escape" | "tab" => d.type_choice = None,
                "enter" | "space" => self.choose_creation_type(model::TYPES[selected].0, w, cx),
                "home" | "end" | "up" | "down" if fixed => (),
                "home" => d.type_choice = Some(0),
                "end" => d.type_choice = Some(count - 1),
                "up" => d.type_choice = Some((selected + count - 1) % count),
                "down" => d.type_choice = Some((selected + 1) % count),
                _ => return false,
            }
            cx.notify();
            return true;
        }
        if key == "tab"
            && shift
            && d.target.site == Site::Header
            && matches!(d.control, Control::Value { creating: true, .. })
            && !d.time_input().is_some_and(|t| t.read(cx).has_focus(w))
        {
            self.edit_new_name(w, cx);
            return true;
        }
        if d.calendar.is_some() {
            return self.calendar_key(key, w, cx);
        }
        if d.calendar_button
            .as_ref()
            .is_some_and(|handle| handle.is_focused(w))
        {
            match key {
                "enter" | "space" => self.toggle_calendar(w, cx),
                "left" | "escape" => {
                    w.focus(&d.field.focus_handle(cx), cx);
                    self.move_field_caret(true, cx);
                }
                "tab" => self.accept_field(
                    if shift {
                        Accept::Previous
                    } else {
                        Accept::Next
                    },
                    None,
                    w,
                    cx,
                ),
                _ => return false,
            }
            return true;
        }
        let count = d.matches.len();
        let popup = count > 0 && !d.dismissed;
        let range = field.input.range();
        let len = field.input.session.snapshot().len_bytes();
        match key {
            "escape" if popup => {
                d.dismissed = true;
                d.selected = None;
                cx.notify();
            }
            "enter" | "space" | "up" | "down" if !shift && d.control.priority() && !popup => {
                d.dismissed = false;
                d.filter(cx);
                cx.notify();
            }
            "space" if !shift && d.control.priority() => {
                let suggestion = d.suggestion().map(str::to_owned);
                self.accept_field(Accept::Enter, suggestion, w, cx);
            }
            "escape" if d.target.site == Site::Header && d.control.row().is_some() => {
                if let Control::Value {
                    key,
                    index: Some(_),
                    pending,
                    ..
                } = &d.control
                    && !pending.is_empty()
                {
                    let (key, pending) = (key.clone(), pending.clone());
                    self.start_value(Site::Header, &key, None, pending, w, cx);
                } else {
                    self.focus_details(self.details.cursor, w, cx);
                }
            }
            "escape" if matches!(d.control, Control::Name { previous: None, .. }) => {
                if len == 0 {
                    self.details.expanded = false;
                    self.leave_details(w, cx);
                } else {
                    let pos = self.field_position(None, cx);
                    self.focus_details(if pos == 1 { 0 } else { pos }, w, cx);
                }
            }
            "escape" => self.leave_details(w, cx),
            "right"
                if !shift
                    && range.is_empty()
                    && range.end == len
                    && d.calendar_button.is_some() =>
            {
                w.focus(d.calendar_button.as_ref().unwrap(), cx);
            }
            "right"
                if !shift
                    && range.is_empty()
                    && range.end == len
                    && matches!(
                        d.control,
                        Control::Name {
                            previous: Some(_),
                            ..
                        }
                    ) =>
            {
                self.accept_field(Accept::Next, None, w, cx);
                if self.details.problem.is_none() {
                    self.move_field_caret(false, cx);
                }
            }
            "up" | "down"
                if !shift
                    && matches!(
                        d.control,
                        Control::Value {
                            ty: FieldType::Number,
                            ..
                        }
                    ) =>
            {
                self.step_number(key == "up", cx);
            }
            "left"
                if !shift
                    && range.is_empty()
                    && range.start == 0
                    && d.target.site == Site::Header
                    && matches!(d.control, Control::Value { ty, creating: false, .. } if !matches!(ty, FieldType::List | FieldType::Number)) =>
            {
                let name = d.control.row().unwrap().to_owned();
                if !self.finish_field(w, cx) {
                    return true;
                }
                if self.field(&name, cx).is_some() {
                    self.start_name(Some(&name), w, cx);
                    self.move_field_caret(true, cx);
                } else {
                    self.focus_details(self.field_position(None, cx), w, cx);
                }
            }
            "up" | "down" if !shift && count > 0 && !popup => {
                d.dismissed = false;
                d.filter(cx);
                cx.notify();
            }
            "up" | "down" | "home" | "end"
                if !shift
                    && count > 0
                    && (popup && d.selected.is_some() || matches!(key, "up" | "down")) =>
            {
                d.dismissed = false;
                let index = match key {
                    "home" => 0,
                    "end" => count - 1,
                    "up" => d.selected.map_or(count - 1, |i| (i + count - 1) % count),
                    _ => d.selected.map_or(0, |i| (i + 1) % count),
                };
                d.selected = Some(index);
                d.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                cx.notify();
            }
            "tab" if d.target.site == Site::Inspector => {
                self.step_inspector_field(shift, w, cx);
            }
            "enter" | "tab" => {
                let suggestion = d.suggestion().map(str::to_owned);
                let op = if key == "enter" {
                    Accept::Enter
                } else if shift {
                    Accept::Previous
                } else {
                    Accept::Next
                };
                self.accept_field(op, suggestion, w, cx);
            }
            "up" | "down" if !shift && d.target.site == Site::Header => {
                let cursor = self.details.cursor;
                if self.finish_field(w, cx) {
                    self.step_details(cursor, key == "down", w, cx);
                }
            }
            "backspace" | "delete" | "left" | "right"
                if !shift
                    && (range.is_empty() || d.token_selected && range == (0..len))
                    && d.target.site == Site::Header =>
            {
                let Control::Value {
                    key: name,
                    ty: FieldType::List,
                    index,
                    creating: false,
                    ..
                } = &d.control
                else {
                    return false;
                };
                let (name, index, target) = (name.clone(), *index, d.target);
                let token_selected = d.token_selected && range == (0..len);
                let Some(Value::List(items)) = self.field(&name, cx).map(|f| &f.value) else {
                    return false;
                };
                let at = index.unwrap_or(items.len());
                match key {
                    "delete" | "backspace" if token_selected && index.is_some() => {
                        self.remove_item(target, &name, at, w, cx)
                    }
                    "backspace" if len == 0 && at > 0 && index.is_none() => {
                        self.remove_item(target, &name, at - 1, w, cx)
                    }
                    "left" if range.start == 0 && at > 0 => {
                        self.select_token(&name, Some(at - 1), w, cx)
                    }
                    "right" if range.end == len && index.is_some() => {
                        self.select_token(&name, (at + 1 < items.len()).then_some(at + 1), w, cx)
                    }
                    _ => return false,
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn property_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if key == "enter"
            && m.alt
            && !m.control
            && !m.platform
            && !m.shift
            && !event.is_held
            && self.details.focus.as_ref().is_some_and(|f| f.is_focused(w))
            && let Some(key) = self.current_key(cx)
            && self.can_find_property(&key, cx)
        {
            if let Some(menu) = &self.details.menu {
                if matches!(
                    menu.action,
                    FieldAction::Type | FieldAction::Find | FieldAction::Delete
                ) {
                    self.find_from_field_menu(menu.target, &key, w, cx);
                }
            } else {
                self.find_notes_by_property(&key, w, cx);
            }
            cx.stop_propagation();
            return;
        }
        if m.control
            && key == "enter"
            && !m.alt
            && !m.platform
            && !m.shift
            && self.details.menu.is_none()
            && self.details.draft.as_ref().is_none_or(|d| {
                let field = d.active_input(w, cx).read(cx);
                d.target.site == Site::Header
                    && d.calendar.is_none()
                    && !field.input.held()
                    && !field.context_menu_open(cx)
            })
        {
            self.edit_property(None, w, cx);
            cx.stop_propagation();
            return;
        }
        if m.control || m.alt || m.platform {
            return;
        }
        let handled = if self.details.focus.as_ref().is_some_and(|f| f.is_focused(w)) {
            self.row_key(key, m.shift, w, cx)
        } else {
            self.draft_key(key, m.shift, w, cx)
        };
        if handled {
            cx.stop_propagation();
        }
    }
}
