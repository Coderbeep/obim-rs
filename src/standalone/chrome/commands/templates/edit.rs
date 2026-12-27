//! Editing stays in the picker. A draft belongs to this sheet only and
//! cannot change a note or template until the corresponding action is used.
use super::*;
use obim_native_editor::Edit;

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum EditKind {
    New,
    Edit,
    Duplicate,
}
pub(super) struct Draft {
    pub editor: Entity<PlainTextEditor>,
    pub name: Option<Entity<PlainTextEditor>>,
    pub existing: Option<library::Template>,
    pub original: String,
    initial_name: String,
    open: Option<EntityId>,
    _subscriptions: Vec<Subscription>,
    pub single: bool,
    pub discard: bool,
    pub saving: bool,
    pub save_when_ready: Option<AnyWindowHandle>,
    pub error: Option<String>,
    pub new: bool,
    pub transient: bool,
}

impl Draft {
    pub fn split(&self, w: &Window) -> bool {
        !self.single && zoom::base(w.viewport_size().width) >= 760.
    }

    pub fn busy(&self, cx: &App) -> bool {
        self.saving
            || self.name.iter().chain([&self.editor]).any(|f| {
                let field = f.read(cx);
                field.input.marked().is_some() || field.context_menu_open(cx)
            })
    }

    pub fn note_name(&self, cx: &App) -> String {
        let name = self
            .name
            .as_ref()
            .map(|n| n.read(cx).input.text())
            .unwrap_or_else(|| self.initial_name.clone());
        let name = name.trim();
        if name.is_empty() {
            return self.initial_name.clone();
        }
        name.strip_suffix(".knap.md").unwrap_or(name).into()
    }

    pub fn changed(&self, cx: &App) -> bool {
        self.name
            .as_ref()
            .is_some_and(|field| field.read(cx).input.text() != self.initial_name)
            || self.editor.read(cx).input.session.snapshot().text() != self.original.as_str()
    }

    fn set_saving(&mut self, saving: bool, cx: &mut App) {
        self.saving = saving;
        for field in self.name.iter().chain([&self.editor]) {
            field.update(cx, |field, cx| {
                let _ = field.input.session.set_read_only(saving);
                cx.notify();
            });
        }
    }

    pub fn label(&self) -> &'static str {
        if self.transient {
            "Insert template"
        } else if self.open.is_some() {
            "Update draft"
        } else if self.new {
            "Create template"
        } else if self.existing.is_none() {
            "Save a copy"
        } else {
            "Save changes"
        }
    }
}

impl Dialog {
    pub(super) fn can_save(&self, cx: &App) -> bool {
        self.draft.as_ref().is_some_and(|dr| {
            !dr.busy(cx)
                && !dr.discard
                && (dr.existing.is_none() || dr.changed(cx))
                && dr
                    .name
                    .as_ref()
                    .is_none_or(|n| !n.read(cx).input.text().trim().is_empty())
        }) && self.job.is_none()
            && self.request == self.request(cx)
            && self.preview.as_ref().is_some_and(|p| p.result.is_ok())
    }
}
impl AppView {
    pub(in crate::standalone::chrome::commands) fn editing_template(&self) -> bool {
        self.chrome
            .sheet
            .as_ref()
            .and_then(|s| s.templates.as_ref())
            .is_some_and(|d| d.draft.is_some())
    }

    pub(super) fn start_template_edit(
        &mut self,
        kind: EditKind,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.chrome.sheet.as_ref() else {
            return;
        };
        let transient = self.explorer.folder.is_none();
        if !s.template_current(self, cx)
            || s.template_busy(cx)
            || (transient && (kind != EditKind::Edit || !self.can_insert_template(cx)))
            || (!transient && !self.can_create_template_note(cx))
        {
            return;
        }
        let Some(d) = &s.templates else { return };
        if !d.loaded || d.draft.is_some() {
            return;
        }
        let owner = s.field.entity_id();
        let new = kind == EditKind::New;
        let (original, initial_name, existing) = if new {
            ("# {{ title }}\n\n".to_owned(), "Untitled".to_owned(), None)
        } else {
            let Some(item) = d.selected() else { return };
            let Some(source) = d.preview.as_ref().and_then(|p| p.source.clone()) else {
                return;
            };
            match &item.source {
                _ if transient => (source, item.title.clone(), None),
                _ if kind == EditKind::Duplicate => (source, format!("{} copy", item.title), None),
                Source::BuiltIn(_) => (source, format!("{} copy", item.title), None),
                Source::Workspace(t) => (source, item.title.clone(), Some(t.clone())),
            }
        };
        let open = existing.as_ref().and_then(|t| self.open_note_id(&t.path));
        let editor =
            cx.new(|cx| PlainTextEditor::template_source_field(&original, self.dark, w, cx));
        let name = (existing.is_none() && !transient).then(|| {
            cx.new(|cx| {
                PlainTextEditor::single_line(
                    &initial_name,
                    "Template name",
                    "Template name",
                    self.dark,
                    w,
                    cx,
                )
            })
        });
        let mut subscriptions = Vec::new();
        for field in name.iter().chain([&editor]) {
            let mut last = field.read(cx).input.session.snapshot().revision;
            let source_id = editor.entity_id();
            subscriptions.push(cx.observe(field, move |app, field, cx| {
                let now = field.read(cx).input.session.snapshot().revision;
                if last == now || !app.template_owner(owner) {
                    return;
                }
                last = now;
                let Some(dr) = app
                    .chrome
                    .sheet
                    .as_mut()
                    .and_then(|s| s.templates.as_mut())
                    .and_then(|d| d.draft.as_mut())
                else {
                    return;
                };
                if dr.editor.entity_id() != source_id {
                    return;
                }
                dr.error = None;
                dr.discard = false;
                app.refresh_template(cx);
            }));
        }
        let d = self
            .chrome
            .sheet
            .as_mut()
            .unwrap()
            .templates
            .as_mut()
            .unwrap();
        d.browsing = false;
        d.pane = Pane::Template;
        d.scroll.set_offset(Point::default());
        d.json_scroll.set_offset(Point::default());
        name.as_ref()
            .unwrap_or(&editor)
            .update(cx, |field, cx| field.focus(w, cx));
        d.draft = Some(Draft {
            editor,
            name,
            original,
            initial_name,
            existing,
            open,
            new,
            transient,
            _subscriptions: subscriptions,
            single: false,
            discard: false,
            saving: false,
            save_when_ready: None,
            error: None,
        });
        if new {
            d.preview = None;
        }
        self.refresh_template(cx);
    }

    pub(super) fn leave_template_edit(
        &mut self,
        discard: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.chrome.sheet.as_mut() else {
            return;
        };
        if s.template_busy(cx) {
            return;
        }
        let Some(d) = s.templates.as_mut() else {
            return;
        };
        let Some(dr) = &mut d.draft else { return };
        dr.save_when_ready = None;
        if !discard && dr.changed(cx) {
            dr.discard = !dr.discard;
            cx.notify();
            return;
        }
        d.draft = None;
        d.pane = Pane::Rendered;
        d.preview = None;
        s.field.update(cx, |e, cx| e.focus(w, cx));
        self.refresh_template(cx);
    }

    pub(super) fn save_template_edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.chrome.sheet.as_ref() else {
            return;
        };
        let Some(d) = &s.templates else { return };
        // A keyboard save immediately after typing should wait for this
        // exact revision. A subsequent edit or cancellation clears the intent.
        if d.job.is_some() && !s.template_busy(cx) && s.template_current(self, cx) {
            if let Some(dr) = self
                .chrome
                .sheet
                .as_mut()
                .and_then(|s| s.templates.as_mut())
                .and_then(|d| d.draft.as_mut())
                && !dr.discard
            {
                dr.save_when_ready = Some(w.window_handle());
            }
            return;
        }
        if !s.template_current(self, cx) || s.template_busy(cx) || !d.can_save(cx) {
            return;
        }
        let dr = d.draft.as_ref().unwrap();
        if dr.transient {
            if d.destination == Destination::Insert
                && self.can_insert_template(cx)
                && let Some(Ok(render)) = d.preview.as_ref().map(|p| &p.result)
            {
                let text = render.text.clone();
                self.dismiss_commands(w, cx);
                self.insert_template(text, w, cx);
            }
            return;
        }
        if !self.can_create_template_note(cx) {
            return;
        }
        let owner = s.field.entity_id();
        let Some(folder) = self.explorer.folder.clone() else {
            return;
        };
        let text = dr.editor.read(cx).input.text();
        let original = dr.original.clone();
        let existing = dr.existing.clone();
        let name = dr.note_name(cx);
        if let Some(t) = &existing {
            let current = self.open_note_id(&t.path);
            if dr.open != current {
                self.template_save_error(
                    "The template changed. Reopen it before saving.".into(),
                    cx,
                );
                return;
            }
            if let Some(id) = current {
                // Use the live tab's history. A disk write behind its back
                // would invalidate autosave and lose unsaved changes.
                let editor = self.tab_editor(id).clone();
                let result = editor.update(cx, |e, cx| {
                    let before = e.input.session.snapshot();
                    let raw = before.text().to_string();
                    if raw.strip_prefix('\u{feff}').unwrap_or(&raw) != original
                        || e.input.marked().is_some()
                    {
                        return Err("The open draft changed. Reopen the template.".to_string());
                    }
                    let updated = library::file_text(&raw, &text)?;
                    e.apply_host_edit(before.revision, Edit::new(0..raw.len(), updated), cx)
                        .map_err(|e| e.to_string())
                });
                if let Err(error) = result {
                    self.template_save_error(error, cx);
                    return;
                }
                if id == self.editor.entity_id() {
                    let s = self.chrome.sheet.as_mut().unwrap();
                    let session = &self.editor.read(cx).input.session;
                    s.revision = session.snapshot().revision;
                    s.selection = session.selections().clone();
                }
                self.finish_template_save(t.clone(), w, cx);
                return;
            }
        } else {
            let path = match library::new_path(&name) {
                Ok(path) => path,
                Err(error) => {
                    self.template_save_error(error, cx);
                    return;
                }
            };
            if self.open_note_id(&path).is_some() {
                self.template_save_error(
                    "A template with this name is open. Choose another name.".into(),
                    cx,
                );
                return;
            }
        }
        self.chrome
            .sheet
            .as_mut()
            .unwrap()
            .templates
            .as_mut()
            .unwrap()
            .draft
            .as_mut()
            .unwrap()
            .set_saving(true, cx);
        cx.notify();
        let root = folder.path.clone();
        let job = cx.background_executor().spawn(async move {
            library::save(&folder, existing.as_ref(), &original, &name, &text)
        });
        cx.spawn_in(w, async move |app, cx| {
            let result = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if !app.template_owner(owner) || !app.editing_template() {
                    return;
                }
                match result {
                    Ok(t) => {
                        app.explorer.saved_identity(&root.join(&t.path));
                        app.finish_template_save(t, w, cx);
                        app.rescan(false, w, cx);
                    }
                    Err(error) => app.template_save_error(error, cx),
                }
            });
        })
        .detach();
    }

    fn template_save_error(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(dr) = self
            .chrome
            .sheet
            .as_mut()
            .and_then(|s| s.templates.as_mut())
            .and_then(|d| d.draft.as_mut())
        {
            if dr.saving {
                dr.set_saving(false, cx);
            }
            dr.error = Some(error);
            cx.notify();
        }
    }

    fn finish_template_save(
        &mut self,
        t: library::Template,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.chrome.sheet.as_mut() else {
            return;
        };
        let Some(d) = s.templates.as_mut() else {
            return;
        };
        let Some(draft) = d.draft.take() else { return };
        let title = t.title.clone();
        let icon = starters::workspace_icon(&title);
        let item = Item::new(
            title,
            t.path.display().to_string(),
            Source::Workspace(t),
            icon,
        );
        if draft.existing.is_some() {
            if let Some(index) = d.hits.get(d.cursor) {
                d.items[*index] = item
            }
        } else {
            d.items.insert(0, item);
            s.field.update(cx, |field, cx| {
                let length = field.input.session.snapshot().text().len_utf16_cu();
                if length > 0 {
                    let _ = field.input.replace(Some(0..length), "");
                    cx.notify();
                }
            });
            d.filter("");
            s.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        d.disambiguate();
        d.pane = Pane::Rendered;
        d.browsing = false;
        s.field.update(cx, |field, cx| field.focus(w, cx));
        self.refresh_template(cx);
    }

    pub(super) fn template_edit_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.chrome.sheet.as_ref() else {
            return;
        };
        let Some(d) = &s.templates else { return };
        let Some(dr) = &d.draft else { return };
        let key = &event.keystroke;
        match key.key.as_str() {
            "escape" => self.leave_template_edit(false, w, cx),
            "pageup" | "pagedown" if !dr.split(w) && d.pane != Pane::Template => {
                d.scroll_preview(&key.key);
                cx.notify();
            }
            "s" if key.modifiers.platform && !event.is_held => self.template_save_shortcut(w, cx),
            "1" if key.modifiers.alt => self.set_template_pane(Pane::Rendered, w, cx),
            "2" if key.modifiers.alt => self.set_template_pane(Pane::Json, w, cx),
            "3" if key.modifiers.alt => self.set_template_pane(Pane::Template, w, cx),
            "enter" if dr.name.as_ref().is_some_and(|n| n.read(cx).has_focus(w)) => {
                self.set_template_pane(Pane::Template, w, cx)
            }
            "tab" if dr.name.is_some() || d.name.read(cx).has_focus(w) => {
                if dr.editor.read(cx).has_focus(w)
                    && let Some(n) = &dr.name
                {
                    n.update(cx, |f, cx| f.focus(w, cx));
                } else {
                    self.set_template_pane(Pane::Template, w, cx)
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}
