//! Secondary actions live on the selected row. The compact switcher
//! uses the same menu and focus restoration as the desktop library.
use super::*;
use ui::context_menu::{ContextMenuExt, MenuHost, MenuItem as Entry};

#[derive(Clone, Copy)]
pub(super) enum TemplateAction {
    Edit,
    Duplicate,
    Icon(Option<usize>),
    Switch(Destination),
    Help,
    Insert(&'static str),
}

impl Dialog {
    pub(super) fn variable_button(
        &self,
        narrow: bool,
        p: Palette,
        cx: &Context<AppView>,
    ) -> Stateful<Div> {
        Button::Ghost
            .control("insert-template-variable", "Insert variable", p)
            .h(px(34.))
            .gap(px(7.))
            .child(mask(icons::PLUS, p.label).size(px(14.)))
            .when(!narrow, |el| el.child("Insert variable"))
            .tooltip(tip("Insert variable", p))
            .menu_trigger(&self.trigger, self.menu.is_some())
            .on_click(cx.listener(|app, _, w, cx| {
                let Some(s) = app.chrome.sheet.as_mut() else {
                    return;
                };
                if s.template_busy(cx) {
                    return;
                }
                let Some(d) = &mut s.templates else { return };
                if d.draft.is_none() || d.menu.is_some() {
                    return;
                }
                let mut variables = vec![
                    ("Note title", "{{ title }}"),
                    ("Date", "{{ date }}"),
                    ("Time", "{{ time }}"),
                    ("Weekday", "{{ weekday }}"),
                    ("Selected text", "{{ selection }}"),
                ];
                if d.vars["pdf"].is_object() {
                    variables.extend([
                        ("PDF quote", "{{ pdf.quote }}"),
                        ("PDF reference", "{{ pdf.reference }}"),
                        ("PDF page", "{{ pdf.page }}"),
                        ("PDF path", "{{ file.path }}"),
                    ]);
                } else {
                    variables.extend([
                        ("Source note", "[[{{ file.path }}]]"),
                        ("Properties", "{{ properties }}"),
                        (
                            "Tasks",
                            "{% for task in tasks %}- {{ task.text }}\n{% endfor %}",
                        ),
                        ("JSON data", "{{ data }}"),
                    ]);
                }
                let entries = variables
                    .into_iter()
                    .map(|(label, text)| Entry::action(label, TemplateAction::Insert(text)))
                    .collect();
                d.menu = Some(ContextMenu::new(
                    "Insert variable",
                    d.trigger.bottom_right(),
                    entries,
                ));
                w.focus(&d.menu_focus, cx);
                cx.notify();
            }))
    }
    pub(super) fn actions_button(
        &self,
        owner: EntityId,
        p: Palette,
        cx: &Context<AppView>,
    ) -> Stateful<Div> {
        icon_button("template-actions", "Template actions", icons::ELLIPSIS, p)
            .menu_trigger(&self.trigger, self.menu.is_some())
            .on_click(cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                if app.template_owner(owner) {
                    app.show_template_menu(w, cx)
                }
            }))
    }

    pub(super) fn item_icon(&self, item: &Item) -> &'static [u8] {
        self.icon_choices
            .get(&item.icon_key())
            .and_then(|choice| ICONS.iter().find(|(label, _)| label == choice))
            .map_or(item.icon, |(_, icon)| icon)
    }
}

const ICONS: &[(&str, &[u8])] = &[
    ("Note", icons::FILE_TEXT),
    ("Calendar", icons::CALENDAR),
    ("Book", icons::BOOK),
    ("Project", icons::FLAG),
    ("Tasks", icons::LIST_CHECK),
    ("Image", icons::IMAGE),
    ("Clock", icons::CLOCK),
    ("Board", icons::BOARD),
    ("Code", icons::CODE),
    ("Bookmark", icons::BOOKMARK),
];

impl Item {
    fn icon_key(&self) -> String {
        match &self.source {
            Source::Workspace(t) => t.path.display().to_string(),
            Source::BuiltIn(_) => format!("starter:{}", self.title),
        }
    }
}

impl AppView {
    pub(super) fn template_icon_file(&self) -> String {
        format!(
            "template-icons-{}",
            explorer::Store::workspace_name(self.explorer.folder.as_deref())
        )
    }
    fn set_template_icon(&mut self, icon: Option<usize>, cx: &mut Context<Self>) {
        let file = self.template_icon_file();
        let Some(d) = self
            .chrome
            .sheet
            .as_mut()
            .and_then(|s| s.templates.as_mut())
        else {
            return;
        };
        let Some(item) = d.selected() else { return };
        let key = item.icon_key();
        if let Some((label, _)) = icon.and_then(|i| ICONS.get(i)) {
            d.icon_choices.insert(key, (*label).to_owned());
        } else {
            d.icon_choices.remove(&key);
        }
        let store = self.explorer.store.clone();
        let choices = d.icon_choices.clone();
        cx.background_executor()
            .spawn(async move {
                if let Err(err) = store.save(&file, &choices) {
                    eprintln!("Could not save template icons: {err}");
                }
            })
            .detach();
        cx.notify();
    }
    pub(super) fn show_template_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use TemplateAction::*;
        let Some(s) = self.chrome.sheet.as_ref() else {
            return;
        };
        let Some(d) = s.templates.as_ref() else {
            return;
        };
        if s.template_busy(cx) || d.draft.is_some() || d.menu.is_some() {
            return;
        }
        let Some(item) = d.selected() else { return };
        let mut items = Vec::new();
        if s.template_current(self, cx) && d.preview.as_ref().is_some_and(|p| p.source.is_some()) {
            items.push(
                Entry::action("Edit template", Edit)
                    .icon(icons::PENCIL)
                    .shortcut("⌥↵"),
            );
            if matches!(item.source, super::Source::Workspace(_)) {
                items.push(Entry::action("Duplicate template", Duplicate).icon(icons::COPY));
            }
        }
        let current = d.icon_choices.get(&item.icon_key());
        let mut choices = vec![
            Entry::action("Default", Icon(None))
                .icon(item.icon)
                .checked(current.is_none()),
            Entry::separator(),
        ];
        choices.extend(ICONS.iter().enumerate().map(|(i, (name, glyph))| {
            Entry::action(*name, Icon(Some(i)))
                .icon(glyph)
                .checked(current.is_some_and(|label| label == name))
        }));
        items.push(Entry::submenu("Change icon", choices).icon(d.item_icon(item)));
        let target = match d.destination {
            Destination::Insert => Some((Destination::Note, "Use in new note")),
            Destination::Note => Some((Destination::Insert, "Use in current note")),
            Destination::Daily => None,
        };
        if let Some((to, label)) = target
            && self.template_allowed(to, cx)
        {
            items.push(Entry::action(label, Switch(to)));
        }
        items.push(Entry::separator());
        items.push(Entry::action("Knap documentation", Help).icon(icons::ARROW_UP_RIGHT));
        let d = self
            .chrome
            .sheet
            .as_mut()
            .unwrap()
            .templates
            .as_mut()
            .unwrap();
        d.restore_title = d.name.read(cx).has_focus(w);
        d.menu =
            Some(ContextMenu::new("Template actions", d.trigger.bottom_right(), items).align_end());
        w.focus(&d.menu_focus, cx);
        cx.notify();
    }
}

impl MenuHost<TemplateAction> for AppView {
    fn active_menu(&mut self) -> Option<&mut ContextMenu<TemplateAction>> {
        self.chrome
            .sheet
            .as_mut()?
            .templates
            .as_mut()?
            .menu
            .as_mut()
    }

    fn finish_menu(
        &mut self,
        action: Option<TemplateAction>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = &mut self.chrome.sheet else {
            return;
        };
        let Some(d) = &mut s.templates else { return };
        if d.menu.take().is_none() {
            return;
        }
        if let Some(dr) = &d.draft {
            dr.editor.update(cx, |field, cx| {
                field.focus(w, cx);
                if let Some(TemplateAction::Insert(token)) = action {
                    let revision = field.input.session.snapshot().revision;
                    let range = field.input.range();
                    let _ = field.apply_host_edit(
                        revision,
                        obim_native_editor::Edit::new(range, token),
                        cx,
                    );
                }
            });
            cx.notify();
            return;
        }
        let field = if d.restore_title && action.is_none() {
            &d.name
        } else {
            &s.field
        };
        field.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
        match action {
            Some(TemplateAction::Edit) => self.start_template_edit(EditKind::Edit, w, cx),
            Some(TemplateAction::Duplicate) => self.start_template_edit(EditKind::Duplicate, w, cx),
            Some(TemplateAction::Icon(icon)) => self.set_template_icon(icon, cx),
            Some(TemplateAction::Switch(to)) => self.switch_destination(to, w, cx),
            Some(TemplateAction::Help) => cx.open_url("https://knap.md/"),
            Some(TemplateAction::Insert(_)) | None => {}
        }
    }
}
