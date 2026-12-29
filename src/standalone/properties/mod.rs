//! The note header and the Properties inspector edit the same live document.
//! The draft is local to one field and revision. Only acceptance enters Undo.
mod calendar;
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod commit;
mod input;
mod inspector_fields;
mod model;
mod popovers;
mod tags;
mod view;
use view::{button, field_icon, row};

use super::{
    explorer::property::{self, FieldOption, FieldType},
    ui::{Palette, icons, mask, metrics, tip},
    *,
};
use commit::Accept;
use model::{kind, normalized, required};
pub(super) use model::{task_managed, validate_name};
use obim_native_editor::{
    Revision,
    frontmatter::{self, Property, Status, Value},
};

#[cfg(all(test, feature = "markdown-check"))]
type ApplyControl = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Default)]
pub(super) struct Details {
    expanded: bool,
    focus: Option<FocusHandle>,
    // Disclosure, visible fields in source order, then Add field.
    cursor: usize,
    scroll: ScrollHandle,
    draft: Option<Draft>,
    menu: Option<Menu>,
    problem: Option<(Site, &'static str)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Site {
    Header,
    Inspector,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    owner: EntityId,
    document: uuid::Uuid,
    revision: Revision,
    site: Site,
}

#[derive(Clone)]
enum Control {
    Name {
        previous: Option<String>,
        chosen: Option<FieldType>,
        // Preserve an unfinished value when moving back to the name.
        resume: Option<(FieldType, String)>,
    },
    Value {
        key: String,
        ty: FieldType,
        creating: bool,
        // A list with no index is the Add item control.
        index: Option<usize>,
        pending: String,
    },
}

struct Draft {
    target: Target,
    control: Control,
    field: Entity<PlainTextEditor>,
    original: String,
    options: Vec<FieldOption>,
    tags: tags::Suggestions,
    matches: Vec<usize>,
    selected: Option<usize>,
    // The creation menu keeps keyboard focus and the typed name in the
    // field until the user picks a type or dismisses the menu.
    type_choice: Option<usize>,
    dismissed: bool,
    after_list_edit: bool,
    // Arrow keys can select a whole tag, ready to edit, move past or delete.
    token_selected: bool,
    calendar: Option<calendar::Calendar>,
    calendar_button: Option<FocusHandle>,
    scroll: UniformListScrollHandle,
    anchor: ui::HitBox,
    fade: ui::QuickFade,
    revision: Revision,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FieldAction {
    Type,
    Find,
    Delete,
    Choose(usize),
    Reset(FieldType),
}

struct Menu {
    target: Target,
    key: String,
    current: FieldType,
    find: bool,
    action: FieldAction,
}

impl Menu {
    fn open_types(&mut self) {
        let start = required(&self.key).unwrap_or(self.current);
        self.action = FieldAction::Choose(
            model::TYPES
                .iter()
                .position(|(ty, _)| *ty == start)
                .unwrap_or(0),
        );
    }

    fn accepts(&self, ty: FieldType) -> bool {
        ty != self.current && required(&self.key).is_none_or(|fixed| fixed == ty)
    }
}

impl Control {
    fn new_value(key: &str, ty: FieldType) -> Self {
        Self::Value {
            key: key.into(),
            ty,
            creating: true,
            index: None,
            pending: String::new(),
        }
    }

    fn row(&self) -> Option<&str> {
        match self {
            Self::Name { previous, .. } => previous.as_deref(),
            Self::Value { key, creating, .. } => (!creating).then_some(key),
        }
    }

    fn inline_actions(&self) -> bool {
        matches!(
            self,
            Self::Value {
                ty: FieldType::Text | FieldType::List,
                ..
            }
        ) && !self.priority()
    }

    fn priority(&self) -> bool {
        matches!(self, Self::Value { key, .. } if key == "task-priority")
    }
}

impl Draft {
    // A delayed click cannot accept or cancel another field after a tab
    // switch, document replacement or a handoff from name to value.
    fn listener<E: 'static>(
        &self,
        cx: &Context<AppView>,
        run: impl Fn(&mut AppView, &E, &mut Window, &mut Context<AppView>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let id = self.field.entity_id();
        cx.listener(move |app, event, w, cx| {
            if !app.tasks.shown
                && app
                    .details
                    .draft
                    .as_ref()
                    .is_some_and(|d| d.field.entity_id() == id)
            {
                run(app, event, w, cx);
            }
        })
    }

    fn apply_control(
        &self,
        cx: &Context<AppView>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        self.listener(cx, |app, _, w, cx| {
            if app
                .details
                .draft
                .as_ref()
                .is_some_and(|d| d.calendar.is_some())
            {
                app.apply_calendar(w, cx)
            } else {
                // Follow the same selection as Return for both names and values.
                let selected = app
                    .details
                    .draft
                    .as_ref()
                    .and_then(Draft::suggestion)
                    .map(str::to_owned);
                app.accept_field(Accept::Enter, selected, w, cx)
            }
        })
    }

    fn name_kind(&self, name: &str) -> FieldType {
        let Control::Name { chosen, .. } = self.control else {
            unreachable!()
        };
        required(name)
            .or(chosen)
            .or_else(|| {
                self.options
                    .iter()
                    .find(|f| !self.dismissed && f.key == name)
                    .map(|f| f.field_type)
            })
            .unwrap_or(FieldType::Text)
    }

    fn toggle_type_choice(&mut self, cx: &App) {
        if self.type_choice.take().is_none() {
            let ty = self.name_kind(self.field.read(cx).input.text().trim());
            self.type_choice = model::TYPES.iter().position(|(t, _)| *t == ty);
        }
        self.dismissed = true;
        self.selected = None;
    }

    fn filter(&mut self, cx: &App) {
        let e = &self.field.read(cx).input;
        let text = e.text();
        let needle = if self.control.priority() || e.range().len() == text.len() {
            String::new()
        } else {
            normalized(&text)
        };
        self.revision = e.session.snapshot().revision;
        // Lead with prefix matches, preserving the workspace order in each
        // group. Typing alone never selects or replaces the literal input.
        self.matches.clear();
        if text.is_empty() {
            self.matches.extend_from_slice(&self.tags.ranked);
        }
        let mut partial = Vec::new();
        for (i, opt) in self.options.iter().enumerate() {
            if needle.is_empty() {
                if !text.is_empty() || !self.tags.ranked.contains(&i) {
                    self.matches.push(i);
                }
                continue;
            }
            let key = normalized(&opt.key);
            if key.starts_with(&needle) {
                self.matches.push(i);
            } else if key.contains(&needle) {
                partial.push(i);
            }
        }
        self.matches.extend(partial);
        self.selected = if self.control.priority() {
            self.matches
                .iter()
                .position(|&i| self.options[i].key == normalized(&text))
        } else {
            None
        };
        self.scroll
            .scroll_to_item(self.selected.unwrap_or(0), ScrollStrategy::Top);
    }

    // Both workspace updates and a preference change can reorder the list.
    // A row the user chose belongs to its value, never its position.
    fn refilter(&mut self, chosen: Option<String>, cx: &App) {
        self.filter(cx);
        if let Some(chosen) = chosen
            && !self.control.priority()
        {
            self.selected = self
                .matches
                .iter()
                .position(|&i| self.options[i].key == chosen);
            if let Some(i) = self.selected {
                self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
            }
        }
    }

    fn replace_input(field: &Entity<PlainTextEditor>, value: &str, cx: &mut App) -> bool {
        field.update(cx, |e, cx| {
            let len = e.input.text().encode_utf16().count();
            let result = e.input.replace(Some(0..len), value);
            cx.notify();
            result.is_ok()
        })
    }

    fn suggestion(&self) -> Option<&str> {
        if self.dismissed {
            return None;
        }
        let i = self.selected?;
        Some(&self.options[*self.matches.get(i)?].key)
    }
}

impl Details {
    pub(super) fn inspector_row_input(&self, cx: &App) -> Option<(&str, FocusHandle)> {
        let draft = self.draft(Site::Inspector)?;
        let Control::Value { key, .. } = &draft.control else {
            return None;
        };
        Some((key, draft.field.focus_handle(cx)))
    }

    pub(super) fn has_pending_input(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn expanded(&self) -> bool {
        self.expanded
    }

    pub(super) fn can_restore(editor: &PlainTextEditor) -> bool {
        editor.properties().is_some_and(|parsed| {
            parsed.status.hidden_envelope().is_some()
                && model::header_fields(&parsed.fields).next().is_some()
        })
    }

    pub(super) fn restored(expanded: bool) -> Self {
        Self {
            expanded,
            ..Self::default()
        }
    }

    fn draft(&self, site: Site) -> Option<&Draft> {
        self.draft.as_ref().filter(|d| d.target.site == site)
    }

    fn error(&self, site: Site) -> Option<&'static str> {
        self.problem.filter(|(s, _)| *s == site).map(|(_, msg)| msg)
    }

    fn clear(&mut self) {
        self.draft = None;
        self.menu = None;
        self.problem = None;
    }

    pub(super) fn appearance(&self, dark: Option<bool>, cx: &mut App) {
        if let Some(d) = &self.draft {
            d.field.update(cx, |e, cx| e.set_dark_mode(dark, cx));
            if let Some(time) = d.time_input() {
                time.update(cx, |e, cx| e.set_dark_mode(dark, cx));
            }
        }
    }

    pub(super) fn field_menu_open(&self, cx: &App) -> bool {
        self.draft.as_ref().is_some_and(|d| {
            d.field.read(cx).context_menu_open(cx)
                || d.time_input()
                    .is_some_and(|t| t.read(cx).context_menu_open(cx))
        })
    }
}

impl AppView {
    // Navigation reveals protected source without dismissing a pending Details
    // form. Done returns to that form, whose Apply still checks its revision.
    pub(super) fn reveal_note_offset(editor: &Entity<PlainTextEditor>, at: usize, cx: &mut App) {
        editor.update(cx, |editor, cx| {
            if at < editor.input.session.protected_prefix() {
                editor.set_frontmatter_source(true, cx);
            }
            editor.go_to_offset(at, cx);
        });
    }

    pub(super) fn set_details_yaml(
        &mut self,
        editing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if editing {
            if !self.finish_field(w, cx) {
                return;
            }
            self.details.clear();
        }
        self.editor
            .update(cx, |e, cx| e.set_frontmatter_source(editing, cx));
        if let Some(focus) = self.property_focus(cx) {
            w.focus(&focus, cx);
        } else {
            self.editor.update(cx, |e, cx| e.focus(w, cx));
        }
        cx.notify();
    }

    // The form is parked with its tab. Never focus a hidden field when that
    // tab returns in source mode, focus mode or with an unrelated document.
    pub(super) fn property_focus(&self, cx: &App) -> Option<FocusHandle> {
        let d = self.details.draft(Site::Header)?;
        let e = self.editor.read(cx);
        if d.target.owner != self.editor.entity_id()
            || d.target.document != self.file.id
            || self.chrome.focused()
            || !self.details.expanded
            || e.mode() != EditorMode::Markdown
            || e.frontmatter_source()
            || !matches!(
                e.properties()?.status,
                Status::None | Status::Valid { managed: true, .. }
            )
            || d.control
                .row()
                .is_some_and(|key| self.field(key, cx).is_none())
        {
            return None;
        }
        Some(d.field.focus_handle(cx))
    }

    #[cfg(all(test, feature = "markdown-check"))]
    pub(super) fn property_controls(
        &self,
        cx: &Context<Self>,
    ) -> (WeakEntity<PlainTextEditor>, ApplyControl) {
        let d = self.details.draft.as_ref().unwrap();
        (d.field.downgrade(), Box::new(d.apply_control(cx)))
    }

    #[cfg(all(test, feature = "markdown-check"))]
    pub(super) fn property_suggestions(&self) -> Vec<String> {
        self.details
            .draft
            .as_ref()
            .unwrap()
            .options
            .iter()
            .map(|o| o.key.clone())
            .collect()
    }

    pub(super) fn refresh_property_values(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.details.draft else { return };
        let options = self.options(d.target.site, &d.control, cx);
        if options != d.options {
            let d = self.details.draft.as_mut().unwrap();
            let chosen = d.suggestion().map(str::to_owned);
            d.tags = Default::default();
            d.options = options;
            d.refilter(chosen, cx);
            cx.notify();
        }
        self.refresh_tag_suggestions(cx);
    }

    // One cached header per document, including unsaved edits in parked tabs.
    pub(super) fn property_buffers(&self, cx: &App) -> Vec<property::OpenBuffer<'_>> {
        self.document_tabs()
            .filter_map(|id| {
                let file = self.tab_file(id);
                if !file.is_text() {
                    return None;
                }
                let path = self
                    .explorer
                    .root()
                    .and_then(|root| file.path.as_ref()?.strip_prefix(root).ok())
                    .or_else(|| {
                        (id == self.editor.entity_id()).then_some(Path::new("/untitled.md"))
                    })?;
                let parsed = self.tab_editor(id).read(cx).properties()?;
                Some(property::OpenBuffer::new(
                    path,
                    "",
                    property::from_parsed(parsed.clone()),
                ))
            })
            .collect()
    }

    fn field<'a>(&self, key: &str, cx: &'a App) -> Option<&'a Property> {
        if task_managed(key) {
            return None;
        }
        self.editor
            .read(cx)
            .properties()?
            .fields
            .iter()
            .find(|f| f.key == key)
    }

    fn scalar_text(&self, field: &Property, cx: &App) -> String {
        if matches!(field.value, Value::Number(_)) {
            return self
                .editor
                .read(cx)
                .input
                .session
                .snapshot()
                .text()
                .byte_slice(field.value_range.clone())
                .to_string();
        }
        model::text(&field.value)
    }

    fn target(&self, site: Site, cx: &App) -> Target {
        Target {
            owner: self.editor.entity_id(),
            document: self.file.id,
            revision: self.editor.read(cx).input.session.snapshot().revision,
            site,
        }
    }

    /// Both the field menu and the inspector search accepted values from
    /// the live document. An unfinished inline editor still owns its draft.
    pub(in crate::standalone) fn can_find_property(&self, key: &str, cx: &App) -> bool {
        !self.busy
            && self.explorer.opening.is_none()
            && !self.editor.read(cx).input.held()
            && !self.tasks.shown
            && self.details.draft.is_none()
            && self
                .explorer
                .root()
                .and_then(|root| Self::note_key(&self.file, root))
                .is_some_and(|key| self.explorer.current.as_ref() == Some(&key))
            && self.field(key, cx).is_some()
    }

    pub(in crate::standalone) fn find_notes_by_property(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.explorer.picker_open() || !self.can_find_property(key, cx) {
            return;
        }
        let Some(field) = self.field(key, cx) else {
            return;
        };
        let values = property::field_values(field);
        self.details.menu = None;
        self.pick_property(key, values, w, cx);
    }

    fn find_from_field_menu(
        &mut self,
        target: Target,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .details
            .menu
            .as_ref()
            .is_some_and(|menu| menu.find && menu.target == target && menu.key == key)
            && self.target(Site::Header, cx) == target
        {
            self.find_notes_by_property(key, w, cx);
        }
    }

    fn check_field(&self, target: Target, cx: &App) -> Result<(), &'static str> {
        let e = self.editor.read(cx);
        if self.busy
            || target.owner != self.editor.entity_id()
            || target.document != self.file.id
            || (target.site == Site::Header && self.chrome.focused())
            || (target.site == Site::Inspector && !self.properties_visible())
            || target.revision != e.input.session.snapshot().revision
            || e.input.held()
            || e.input.session.is_disposed()
            || self.tasks.shown
            || !self.file.is_text()
            || e.mode() == EditorMode::PlainText
            || (target.site == Site::Header
                && (e.mode() != EditorMode::Markdown || e.frontmatter_source()))
        {
            return Err("The note changed. Cancel and reopen this field.");
        }
        if e.input.session.is_read_only() {
            return Err("This note is read-only.");
        }
        let status = &e.properties().ok_or("View the YAML in the note.")?.status;
        if matches!(status, Status::Invalid { .. })
            || (target.site == Site::Header
                && matches!(status, Status::Valid { managed: false, .. }))
        {
            return Err("Edit this YAML directly to preserve its structure.");
        }
        Ok(())
    }

    fn write_field(
        &mut self,
        target: Target,
        previous: Option<&str>,
        replacement: Option<(&str, Value)>,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        self.check_field(target, cx)?;
        let next_key = replacement.as_ref().map(|(key, _)| *key);
        model::check_task_keys(previous, next_key)?;
        if let Some((name, value)) = &replacement {
            if Some(*name) != previous {
                model::validate_name(
                    &self.editor.read(cx).properties().unwrap().fields,
                    previous,
                    name,
                )?;
            }
            if required(name).is_some_and(|ty| ty != kind(value)) {
                return Err("This name requires a different field type.");
            }
            if *name == "task-blocked-by"
                && let Value::Text(text) = value
            {
                model::input(name, FieldType::Text, text)?;
            }
        }
        let source = self.editor.read(cx).input.text();
        let mut updated = frontmatter::edit(&source, previous, replacement)?;
        if [previous, next_key]
            .iter()
            .any(|key| matches!(key, Some("task-status" | "task-closed")))
        {
            tasks::note::sync_lifecycle(
                &source,
                &mut updated,
                previous,
                next_key,
                tasks::note::today(),
            )?;
        }
        if source != updated
            && !self
                .editor
                .update(cx, |e, cx| e.apply_frontmatter_edit(&source, &updated, cx))
        {
            return Err("Could not save this field. Reopen it and try again.");
        }
        Ok(())
    }

    fn field_error(&mut self, site: Site, message: &'static str, cx: &mut Context<Self>) {
        self.details.problem = Some((site, message));
        if site == Site::Header {
            self.details.menu = None;
            self.details
                .scroll
                .scroll_to_item(if self.details.expanded {
                    self.details.cursor
                } else {
                    0
                });
        }
        cx.notify();
    }

    fn options(&self, site: Site, control: &Control, cx: &App) -> Vec<FieldOption> {
        match control {
            Control::Name { previous, .. } => {
                let Some(parsed) = self.editor.read(cx).properties() else {
                    return vec![];
                };
                let mut options = self.explorer.property_keys(&self.property_buffers(cx));
                for key in [
                    "tags",
                    "task-priority",
                    "task-project",
                    "task-due",
                    "task-blocked-by",
                ] {
                    if !options.iter().any(|o| o.key == key) {
                        options.push(FieldOption {
                            key: key.into(),
                            field_type: required(key).unwrap(),
                        });
                    }
                }
                options.retain_mut(|o| {
                    o.field_type = required(&o.key).unwrap_or(o.field_type);
                    model::validate_name(&parsed.fields, previous.as_deref(), &o.key).is_ok()
                });
                options
            }
            Control::Value { key, ty, .. } => {
                if task_managed(key) || !matches!(ty, FieldType::Text | FieldType::List) {
                    return vec![];
                }
                let quick_tags = site == Site::Inspector && key == "tags";
                let identity = |s: &str| {
                    if key == "tags" {
                        property::normalize_workspace_property_text(s)
                    } else {
                        normalized(s)
                    }
                };
                let items = match self.field(key, cx).map(|f| &f.value) {
                    Some(value) if quick_tags => model::inspector_tags(value).unwrap_or_default(),
                    // Offering the current status alone obscures the other rows
                    // and takes an extra Escape to cancel an unchanged edit.
                    Some(Value::Text(status)) if key == "status" => std::slice::from_ref(status),
                    Some(Value::List(items)) => items.as_slice(),
                    _ => &[],
                };
                let taken: std::collections::HashSet<_> =
                    items.iter().map(|s| identity(s)).collect();
                self.explorer
                    .property_values(key, &self.property_buffers(cx))
                    .into_iter()
                    .filter(|s| !taken.contains(&identity(s)))
                    .map(|key| FieldOption {
                        key,
                        field_type: *ty,
                    })
                    .collect()
            }
        }
    }

    // A calendar trigger, its time input and the original value form one
    // edit. Only leaving the group performs an ordinary blur commit.
    fn watch_field_blur(
        id: EntityId,
        handle: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.on_blur(handle, w, move |app, w, cx| {
            // Quick Open and Commands temporarily borrow focus. A source
            // jump can then park the field until Done editing YAML.
            if !app.explorer.picker_open()
                && !app.tasks.editing()
                && !app.chrome.sheet_open()
                && app.details.draft.as_ref().is_some_and(|d| {
                    d.field.entity_id() == id
                        && !d.has_focus(w, cx)
                        && !app.details.field_menu_open(cx)
                        && !(d.target.site == Site::Header
                            && app.editor.read(cx).frontmatter_source())
                })
            {
                app.blur_field(w, cx);
            }
        })
    }

    fn start_field(
        &mut self,
        target: Target,
        control: Control,
        original: String,
        resumed: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(message) = self.check_field(target, cx) {
            if target.site == Site::Header {
                self.details.cursor = self.field_position(control.row(), cx);
            }
            self.field_error(target.site, message, cx);
            return;
        }
        let (label, placeholder) = match &control {
            Control::Name { .. } => ("Field name", "Field name"),
            Control::Value {
                key,
                ty: FieldType::List,
                index: None,
                creating,
                ..
            } if key == "tags" => ("Add tag", if *creating { "Tag" } else { "" }),
            Control::Value {
                key,
                index: Some(_),
                ty: FieldType::List,
                ..
            } if key == "tags" => ("Edit tag", "Tag"),
            Control::Value {
                index: Some(_),
                ty: FieldType::List,
                ..
            } => ("Edit item", "Item"),
            Control::Value {
                ty: FieldType::List,
                ..
            } => ("List item", "Add item"),
            Control::Value {
                ty: FieldType::Date,
                ..
            } => ("Date", "YYYY-MM-DD"),
            Control::Value {
                ty: FieldType::DateTime,
                ..
            } => ("Date and time", "YYYY-MM-DDTHH:MM:SS"),
            Control::Value { creating: true, .. } => ("Value", "Value"),
            Control::Value { key, .. } if key == "status" => ("Status", ""),
            _ => ("Value", "Empty"),
        };
        let field = cx.new(|cx| {
            let mut field = PlainTextEditor::single_line(
                resumed.unwrap_or(&original),
                label,
                placeholder,
                self.dark,
                w,
                cx,
            );
            if control.priority() {
                let _ = field.input.session.set_read_only(true);
            }
            field
        });
        let changed = cx.observe(&field, |app, input, cx| {
            let Some(d) = app.details.draft.as_mut().filter(|d| d.field == input) else {
                return;
            };
            if d.revision != input.read(cx).input.session.snapshot().revision {
                d.type_choice = None;
                // Dismissing a suggestion is deliberate. Only a click or an
                // arrow reopens it, so more typing still commits literally.
                d.token_selected = false;
                d.filter(cx);
                app.details.problem = None;
                if input.read(cx).input.session.snapshot().len_bytes() == 0 {
                    app.refresh_tag_suggestions(cx);
                }
                cx.notify();
            }
        });
        let id = field.entity_id();
        let mut subscriptions = vec![
            changed,
            Self::watch_field_blur(id, &field.focus_handle(cx), w, cx),
        ];
        let calendar_button = matches!(
            control,
            Control::Value {
                ty: FieldType::Date | FieldType::DateTime,
                ..
            }
        )
        .then(|| cx.focus_handle());
        if let Some(handle) = &calendar_button {
            subscriptions.push(Self::watch_field_blur(id, handle, w, cx));
        }
        let mut d = Draft {
            target,
            options: self.options(target.site, &control, cx),
            tags: Default::default(),
            control,
            original,
            field,
            matches: vec![],
            selected: None,
            type_choice: None,
            dismissed: false,
            after_list_edit: false,
            token_selected: false,
            calendar: None,
            scroll: Default::default(),
            anchor: ui::HitBox::default(),
            fade: ui::QuickFade::new(cx, || true),
            revision: Revision(0),
            calendar_button,
            _subscriptions: subscriptions,
        };
        d.filter(cx);
        self.details.clear();
        if target.site == Site::Header {
            self.editor.update(cx, |editor, cx| {
                editor.reveal_header(Some(self.details.scroll.bounds()), cx)
            });
            self.details.expanded = true;
            self.details.cursor = self.field_position(d.control.row(), cx);
            self.details.scroll.scroll_to_item(self.details.cursor);
        }
        d.field.update(cx, |e, cx| e.focus(w, cx));
        self.details.draft = Some(d);
        self.refresh_tag_suggestions(cx);
        cx.notify();
    }

    fn start_name(&mut self, previous: Option<&str>, w: &mut Window, cx: &mut Context<Self>) {
        let target = self.target(Site::Header, cx);
        self.start_field(
            target,
            Control::Name {
                previous: previous.map(str::to_owned),
                chosen: None,
                resume: None,
            },
            previous.unwrap_or_default().into(),
            None,
            w,
            cx,
        );
    }

    pub(super) fn edit_property(
        &mut self,
        field: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = field {
            if let Some(key) = self.resolve_row(key, w, cx) {
                self.start_value(Site::Header, &key, None, String::new(), w, cx);
            }
        } else if self.finish_field(w, cx) {
            self.start_name(None, w, cx);
        }
    }

    // A name editor and the menu or value next to it can be clicked in one
    // gesture. Commit the rename first and follow the same row, never a new
    // field with the former name.
    fn resolve_row(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let renamed = self.details.draft(Site::Header).and_then(|d| {
            matches!(&d.control, Control::Name { previous: Some(old), .. } if old == key)
                .then(|| d.field.read(cx).input.text().trim().to_owned())
        });
        if !self.finish_field(w, cx) {
            return None;
        }
        let name = renamed.as_deref().unwrap_or(key);
        self.field(name, cx).map(|field| field.key.clone())
    }

    fn start_value(
        &mut self,
        site: Site,
        key: &str,
        index: Option<usize>,
        pending: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.target(site, cx);
        let field = self.field(key, cx);
        let creating = field.is_none();
        let quick_tags = site == Site::Inspector && key == "tags";
        let ty = match field {
            None => required(key).unwrap_or(FieldType::Text),
            Some(f) if quick_tags && model::inspector_tags(&f.value).is_some() => FieldType::List,
            Some(f) => kind(&f.value),
        };
        if ty == FieldType::Unsupported
            || required(key).is_some_and(|r| r != ty)
            || (site == Site::Inspector
                && !matches!(
                    (key, ty),
                    ("tags", FieldType::List) | ("status", FieldType::Text)
                ))
        {
            if site == Site::Header {
                self.details.cursor = self.field_position(Some(key), cx);
            }
            self.field_error(site, "Use Edit YAML for this field.", cx);
            return;
        }
        let original = match field.map(|f| &f.value) {
            Some(Value::Boolean(checked)) => {
                let result =
                    self.write_field(target, Some(key), Some((key, Value::Boolean(!checked))), cx);
                match result {
                    Ok(()) => self.focus_details(self.field_position(Some(key), cx), w, cx),
                    Err(msg) => {
                        self.details.cursor = self.field_position(Some(key), cx);
                        self.field_error(site, msg, cx)
                    }
                }
                return;
            }
            Some(value) if quick_tags => index
                .and_then(|i| model::inspector_tags(value)?.get(i).cloned())
                .unwrap_or_else(|| pending.clone()),
            Some(Value::List(items)) => index
                .and_then(|i| items.get(i).cloned())
                .unwrap_or_else(|| pending.clone()),
            Some(Value::Number(_)) => self.scalar_text(field.unwrap(), cx),
            Some(v) => model::text(v),
            None => String::new(),
        };
        self.start_field(
            target,
            Control::Value {
                key: key.into(),
                ty,
                creating,
                index,
                pending: if index.is_some() {
                    pending
                } else {
                    String::new()
                },
            },
            original,
            None,
            w,
            cx,
        );
    }
}
