use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Accept {
    Enter,
    Next,
    Previous,
    Blur,
}

impl AppView {
    // A direct move to another property accepts an edited value first.
    // Leaving the widget entirely still uses the passive blur policy below.
    pub(super) fn finish_field(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        // A parked draft can outlive its widget or an invalidated header.
        // Never write it into a new revision or focus an unreachable editor.
        if let Some(d) = self.details.draft(Site::Inspector)
            && (!self.properties_visible()
                || !self.inspector.focus.contains(&d.field.focus_handle(cx), w))
            && self.check_field(d.target, cx).is_err()
        {
            self.details.clear();
            cx.notify();
            return true;
        }
        if let Some(d) = self.details.draft(Site::Inspector)
            && (d.field.read(cx).input.text() != d.original
                || d.suggestion().is_some()
                || self.details.error(Site::Inspector).is_some())
        {
            let selected = d.suggestion().map(str::to_owned);
            self.accept_field(Accept::Blur, selected, w, cx);
        } else {
            self.blur_field(w, cx);
        }
        // A rejected value or an uncommitted input-method composition
        // still owns its field. Never replace that draft with the next one.
        if let Some(focus) = self
            .details
            .draft(Site::Inspector)
            .map(|d| d.field.focus_handle(cx))
            .or_else(|| self.property_focus(cx))
        {
            w.focus(&focus, cx);
            return false;
        }
        true
    }

    // A changed first value completes the new property on blur. Keep later
    // list additions and inspector edits explicit, without stealing focus.
    pub(super) fn blur_field(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.details.draft.as_ref() else {
            return;
        };
        if d.active_input(w, cx).read(cx).input.held() {
            return;
        }
        let raw = d.field.read(cx).input.text();
        let empty_add =
            d.target.site == Site::Header && d.control.row().is_none() && raw == d.original;
        let commit = d.target.site == Site::Header
            && match &d.control {
                Control::Name {
                    previous: None,
                    resume,
                    ..
                } => resume.is_some(),
                Control::Value {
                    ty: FieldType::List,
                    index: None,
                    creating,
                    ..
                } => *creating && !raw.trim().is_empty(),
                _ => raw != d.original,
            };
        if commit {
            self.accept_field(Accept::Blur, None, w, cx);
        } else {
            self.details.clear();
            if empty_add && self.field_position(None, cx) == 1 {
                self.details.expanded = false;
            }
            cx.notify();
        }
    }

    pub(super) fn choose_creation_type(
        &mut self,
        ty: FieldType,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = &mut self.details.draft else {
            return;
        };
        let Control::Name {
            previous: None,
            chosen,
            ..
        } = &mut d.control
        else {
            return;
        };
        let input = &d.field.read(cx).input;
        if input.held() || d.type_choice.is_none() {
            return;
        }
        let name = input.text();
        if required(name.trim()).is_none() {
            *chosen = Some(ty);
        }
        d.type_choice = None;
        d.selected = None;
        if name.trim().is_empty() {
            d.dismissed = false;
            d.filter(cx);
            w.focus(&d.field.focus_handle(cx), cx);
            cx.notify();
        } else {
            self.accept_field(Accept::Enter, None, w, cx);
        }
    }

    pub(super) fn edit_new_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.details.draft(Site::Header) else {
            return;
        };
        let Control::Value {
            key,
            ty,
            creating: true,
            ..
        } = &d.control
        else {
            return;
        };
        if d.active_input(w, cx).read(cx).input.held() {
            return;
        }
        let (target, key, ty) = (d.target, key.clone(), *ty);
        let original = d.original.clone();
        let text = if d.calendar.is_some() {
            let Some(value) = self.calendar_value(w, cx) else {
                return;
            };
            value
        } else {
            d.field.read(cx).input.text()
        };
        let changed = text != original && !(ty == FieldType::List && text.trim().is_empty());
        self.start_field(
            target,
            Control::Name {
                previous: None,
                chosen: Some(ty),
                resume: changed.then_some((ty, text)),
            },
            key,
            None,
            w,
            cx,
        );
    }

    pub(super) fn accept_field(
        &mut self,
        action: Accept,
        suggestion: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = &self.details.draft else {
            return;
        };
        if d.field.read(cx).input.held() {
            return;
        }
        let target = d.target;
        let raw = suggestion.unwrap_or_else(|| d.field.read(cx).input.text());
        // A click outside while revising the name should save the same
        // edited first value as a click outside the value input.
        let (control, raw) = match &d.control {
            Control::Name {
                resume: Some((ty, value)),
                ..
            } if action == Accept::Blur => (Control::new_value(raw.trim(), *ty), value.clone()),
            _ => (d.control.clone(), raw),
        };
        let unchanged = raw == d.original;
        let res = match control {
            Control::Name {
                previous, resume, ..
            } => {
                let name = raw.trim();
                let ty = d.name_kind(name);
                let resume = resume.filter(|(old, _)| *old == ty).map(|(_, text)| text);
                self.accept_name(target, previous.as_deref(), name, ty, resume, action, w, cx)
            }
            Control::Value {
                key,
                ty,
                creating,
                index,
                pending,
            } => {
                let result = (|| {
                    self.check_field(target, cx)?;
                    if target.site == Site::Inspector && key == "status" {
                        if creating && raw.trim().is_empty() {
                            return Err("Enter a status.");
                        }
                        if !creating && unchanged {
                            // Preserve the original YAML spelling and its Undo history.
                            return Ok(());
                        }
                    }
                    let value = if ty == FieldType::Number && !creating && unchanged {
                        // Hexadecimal, exponent and explicitly signed numbers keep
                        // their original syntax if the user simply passes through.
                        return Ok(());
                    } else if ty == FieldType::List {
                        let items = self.list_items(target.site, &key, creating, cx)?;
                        if index.is_some() && (unchanged || raw.trim().is_empty()) {
                            // Clearing an inline rename cancels it. Only the
                            // explicit Remove action deletes a saved token.
                            return Ok(());
                        } else if target.site == Site::Inspector && key == "tags" && index.is_none()
                        {
                            model::add_tag(items, &raw)?
                        } else {
                            model::list_change(items, index, &raw)?
                        }
                    } else {
                        let raw = if target.site == Site::Inspector {
                            raw.trim()
                        } else {
                            &raw
                        };
                        model::input(&key, ty, raw)?
                    };
                    let remove =
                        key == "task-project" && matches!(&value, Value::Text(s) if s.is_empty());
                    if !(remove && creating) {
                        self.write_field(
                            target,
                            (!creating).then_some(key.as_str()),
                            (!remove).then_some((key.as_str(), value)),
                            cx,
                        )?;
                    }
                    Ok(())
                })();
                if result.is_ok() {
                    let cursor = self.details.cursor;
                    self.details.clear();
                    match action {
                        Accept::Blur => cx.notify(),
                        _ if target.site == Site::Inspector => {
                            w.focus(&self.inspector.focus, cx);
                            cx.notify();
                        }
                        Accept::Enter
                            if ty == FieldType::List
                                && (index.is_some() || !raw.trim().is_empty()) =>
                        {
                            self.start_value(Site::Header, &key, None, pending, w, cx);
                            if let Some(next) = &mut self.details.draft {
                                next.after_list_edit = next.target.revision != target.revision;
                            }
                        }
                        Accept::Enter if key == "task-priority" => {
                            self.focus_details(self.field_position(Some(&key), cx), w, cx)
                        }
                        Accept::Next | Accept::Previous => {
                            self.step_details(cursor, action == Accept::Next, w, cx)
                        }
                        _ => self.leave_details(w, cx),
                    }
                }
                result
            }
        };
        if let Err(message) = res {
            if let Some(d) = &mut self.details.draft {
                d.dismissed = true;
                d.selected = None;
            }
            self.field_error(target.site, message, cx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn accept_name(
        &mut self,
        target: Target,
        old: Option<&str>,
        name: &str,
        ty: FieldType,
        resume: Option<String>,
        action: Accept,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        self.check_field(target, cx)?;
        model::validate_name(
            &self.editor.read(cx).properties().unwrap().fields,
            old,
            name,
        )?;
        if let Some(old) = old {
            let field = self.field(old, cx).ok_or("The field has changed.")?;
            let value = match &field.value {
                Value::Text(s) if matches!(name, "task-project" | "task-priority") => {
                    let value = model::input(name, FieldType::Text, s)?;
                    if value == Value::Text(String::new()) {
                        return Err("Enter a project name first.");
                    }
                    value
                }
                value => value.clone(),
            };
            self.write_field(target, Some(old), Some((name, value)), cx)?;
            self.details.clear();
            if action == Accept::Blur {
                cx.notify();
            } else if action == Accept::Next
                && self
                    .field(name, cx)
                    .is_some_and(|f| kind(&f.value) != FieldType::Boolean)
            {
                self.start_value(Site::Header, name, None, String::new(), w, cx);
            } else {
                self.focus_details(self.field_position(Some(name), cx), w, cx);
            }
            return Ok(());
        }
        // A checkbox is complete when named. All other fields stay local
        // until their first value is accepted, including the first list item.
        let initial = model::initial(name, ty);
        if ty == FieldType::Boolean {
            self.write_field(target, None, Some((name, initial)), cx)?;
            self.focus_details(self.field_position(Some(name), cx), w, cx);
            return Ok(());
        }
        let resume = match resume {
            Some(text) if name == "task-priority" => {
                Some(model::text(&model::input(name, ty, &text)?))
            }
            other => other,
        };
        self.start_field(
            target,
            Control::new_value(name, ty),
            model::text(&initial),
            resume.as_deref(),
            w,
            cx,
        );
        if matches!(ty, FieldType::Date | FieldType::DateTime) {
            self.toggle_calendar(w, cx);
        }
        Ok(())
    }

    fn list_items<'a>(
        &self,
        site: Site,
        key: &str,
        creating: bool,
        cx: &'a App,
    ) -> Result<&'a [String], &'static str> {
        match self.field(key, cx).map(|f| &f.value) {
            Some(value) if site == Site::Inspector && key == "tags" => {
                model::inspector_tags(value).ok_or("The list has changed.")
            }
            Some(Value::List(items)) => Ok(items),
            None if creating => Ok(&[]),
            _ => Err("The list has changed."),
        }
    }

    pub(super) fn list_item<'a>(
        &self,
        site: Site,
        key: &str,
        index: usize,
        cx: &'a App,
    ) -> Option<&'a String> {
        self.list_items(site, key, false, cx).ok()?.get(index)
    }

    pub(super) fn edit_item(
        &mut self,
        key: &str,
        index: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut pending = String::new();
        if let Some(d) = self.details.draft(Site::Header)
            && let Control::Value {
                key: old,
                index: i,
                pending: previous,
                ..
            } = &d.control
            && old == key
        {
            if *i == index {
                return;
            }
            pending = if i.is_some() {
                previous.clone()
            } else {
                d.field.read(cx).input.text()
            };
        }
        // An inspector add can normalize duplicate tags before the header
        // receives the click. An old index must never open a different tag.
        let expected = index.and_then(|i| self.list_item(Site::Header, key, i, cx).cloned());
        let Some(name) = self.resolve_row(key, w, cx) else {
            return;
        };
        let Ok(items) = self.list_items(Site::Header, &name, false, cx) else {
            return;
        };
        if let Some(i) = index
            && (expected.is_none() || items.get(i) != expected.as_ref())
        {
            self.focus_details(self.field_position(Some(&name), cx), w, cx);
            return;
        }
        self.start_value(Site::Header, &name, index, pending, w, cx);
    }

    pub(super) fn remove_item(
        &mut self,
        target: Target,
        key: &str,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A rendered delete button belongs to the revision that displayed
        // the item. Check it before letting a different field commit an edit.
        if let Err(message) = self.check_field(target, cx) {
            self.field_error(target.site, message, cx);
            return;
        }
        let mut pending = None;
        let mut removing_current = false;
        if let Some(d) = &self.details.draft
            && let Control::Value {
                key: name,
                ty: FieldType::List,
                index: current,
                pending: add,
                ..
            } = &d.control
            && name == key
        {
            if let Err(message) = self.check_field(d.target, cx) {
                self.field_error(d.target.site, message, cx);
                return;
            }
            if d.field.read(cx).input.held() {
                w.focus(&d.field.focus_handle(cx), cx);
                return;
            }
            removing_current = current.is_none_or(|i| i == index);
            let text = if current.is_some() {
                add.clone()
            } else {
                d.field.read(cx).input.text()
            };
            pending = Some((d.target.site, text));
        }
        let name = if removing_current {
            key.to_owned()
        } else {
            // Finish edits to other fields or list items first. A rename can
            // change this key, but it never reorders the list being edited.
            let Some(name) = self.resolve_row(key, w, cx) else {
                return;
            };
            name
        };
        let key = name.as_str();
        let target = Target {
            revision: self.editor.read(cx).input.session.snapshot().revision,
            ..target
        };
        let result = (|| {
            let items = self.list_items(target.site, key, false, cx)?;
            // The clicked occurrence owns the removal, even when the authored
            // list contains the same spelling more than once.
            let value = model::list_change(items, Some(index), "")?;
            self.write_field(target, Some(key), Some((key, value)), cx)
        })();
        if let Err(msg) = result {
            if target.site == Site::Header {
                self.details.cursor = self.field_position(Some(key), cx);
            }
            self.field_error(target.site, msg, cx);
            return;
        }
        self.details.clear();
        if let Some((site, text)) = pending {
            self.start_value(site, key, None, text, w, cx);
            if let Some(next) = &mut self.details.draft {
                next.after_list_edit = site == Site::Header;
            }
        } else if target.site == Site::Header {
            self.focus_details(self.field_position(Some(key), cx), w, cx);
        } else {
            self.select_inspector_property(key, w, cx);
            w.focus(&self.inspector.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn field_menu(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        let open = self.details.menu.as_ref().is_some_and(|m| m.key == key);
        let Some(name) = self.resolve_row(key, w, cx) else {
            return;
        };
        let key = name.as_str();
        self.focus_details(self.field_position(Some(key), cx), w, cx);
        if !open && let Some(field) = self.field(key, cx) {
            self.details.menu = Some(Menu {
                target: self.target(Site::Header, cx),
                key: key.into(),
                current: kind(&field.value),
                find: self.can_find_property(key, cx),
                action: FieldAction::Type,
            });
        }
        cx.notify();
    }

    pub(super) fn change_type(
        &mut self,
        ty: FieldType,
        confirm: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.details.menu.as_ref() else {
            return;
        };
        let key = menu.key.clone();
        let target = menu.target;
        if confirm && menu.action != FieldAction::Reset(ty) {
            return;
        }
        let result = (|| {
            self.check_field(target, cx)?;
            let current = self.field(&key, cx).ok_or("The field has changed.")?;
            if required(&key).is_some_and(|required| ty != required) {
                return Err("This name requires a different field type.");
            }
            if kind(&current.value) != ty {
                let source = self.editor.read(cx).input.session.snapshot();
                let raw = source
                    .text()
                    .byte_slice(current.value_range.clone())
                    .to_string();
                let mut value = if confirm {
                    model::initial(&key, ty)
                } else if let Some(v) = model::convert(&key, &current.value, &raw, ty) {
                    v
                } else {
                    self.details.menu.as_mut().unwrap().action = FieldAction::Reset(ty);
                    cx.notify();
                    return Ok(());
                };
                if let Value::Text(s) = &value {
                    value = model::input(&key, ty, s)?;
                }
                self.write_field(target, Some(&key), Some((&key, value)), cx)?;
            }
            self.focus_details(self.field_position(Some(&key), cx), w, cx);
            Ok(())
        })();
        if let Err(msg) = result {
            self.field_error(Site::Header, msg, cx);
        }
    }

    pub(super) fn delete_field(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &self.details.menu else {
            return;
        };
        let key = menu.key.clone();
        let cursor = self.field_position(Some(&key), cx);
        if let Err(msg) = self.write_field(menu.target, Some(&key), None, cx) {
            self.field_error(Site::Header, msg, cx);
            return;
        }
        let last = self.field_position(None, cx).saturating_sub(1);
        if last == 0 {
            self.details.expanded = false;
        }
        self.focus_details(cursor.min(last), w, cx);
    }
}
