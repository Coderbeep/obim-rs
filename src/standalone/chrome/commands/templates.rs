//! One sheet, one frozen context and one destination. Only an explicit
//! confirmation can apply the exact Markdown returned for the latest preview.
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod context;
mod edit;
mod library;
mod menu;
mod output;
mod preview;
mod starters;
mod view;

use super::*;
use edit::{Draft, EditKind};
use menu::TemplateAction;
use obim_native_editor::Revision;
use serde_json::Value;
use std::time::Duration;
use ui::context_menu::{ContextMenu, MenuTrigger};

const SUMMARY: usize = 5;
const STALE_PDF: &str =
    "The PDF or selection changed. Select the passage again and reopen Templates.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    Rendered,
    Json,
    Template,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Insert,
    Note,
    Daily,
}

#[derive(Clone)]
enum Source {
    BuiltIn(&'static str),
    Workspace(library::Template),
}

struct Item {
    title: String,
    detail: String,
    folder: Option<String>,
    icon: &'static [u8],
    search: String,
    source: Source,
}

impl Item {
    fn new(title: String, detail: String, source: Source, icon: &'static [u8]) -> Self {
        let search = format!("{title} {detail}").to_lowercase();
        Self {
            title,
            detail,
            folder: None,
            icon,
            source,
            search,
        }
    }
}

#[derive(PartialEq, Eq, Clone)]
struct Request {
    index: Option<usize>,
    draft: Option<(EntityId, Revision)>,
    destination: Destination,
    name: String,
}

struct Preview {
    source: Option<String>,
    raw: preview::RawJson,
    result: Result<preview::Rendered, String>,
}

pub(super) struct Dialog {
    vars: Arc<Value>,
    companion: Result<Option<Arc<output::Companion>>, String>,
    destination: Destination,
    name: Entity<PlainTextEditor>,
    _subscription: Subscription,
    items: Vec<Item>,
    hits: Vec<usize>,
    cursor: usize,
    loaded: bool,
    expanded: bool,
    browsing: bool,
    trigger: MenuTrigger,
    menu: Option<ContextMenu<TemplateAction>>,
    menu_focus: FocusHandle,
    restore_title: bool,
    pane: Pane,
    draft: Option<Draft>,
    icon_choices: std::collections::BTreeMap<String, String>,
    json_scroll: ScrollHandle,
    copied: Option<Task<()>>,
    scroll: ScrollHandle,
    request: Option<Request>,
    preview: Option<Preview>,
    job: Option<Task<()>>,
}

impl Dialog {
    // Render-time checks stay cheap. Recheck the full frozen excerpt only
    // when the user confirms an action that can export the selection.
    fn pdf_current(&self, app: &AppView) -> bool {
        match &self.companion {
            Ok(None) => true,
            Ok(Some(target)) => app
                .file
                .pdf
                .as_ref()
                .is_some_and(|file| file.source == target.excerpt.source),
            Err(_) => false,
        }
    }

    fn stale_message(&self) -> String {
        match &self.companion {
            Ok(None) => "The note changed. Reopen Templates.".into(),
            Ok(Some(_)) => STALE_PDF.into(),
            Err(message) => message.clone(),
        }
    }

    fn filter(&mut self, text: &str) {
        self.expanded = false;
        let query = text.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        self.hits = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| terms.iter().all(|t| item.search.contains(t)))
            .map(|(i, _)| i)
            .collect();
        self.cursor = 0;
    }

    fn visible(&self) -> usize {
        if self.expanded {
            self.hits.len()
        } else {
            self.hits.len().min(SUMMARY)
        }
    }

    // Only show a folder when two visible names would otherwise be identical.
    fn disambiguate(&mut self) {
        let mut counts = std::collections::HashMap::new();
        for item in &self.items {
            *counts
                .entry(filename_lowercase(&item.title))
                .or_insert(0usize) += 1;
        }
        for item in &mut self.items {
            item.folder = None;
            if counts[&filename_lowercase(&item.title)] > 1 {
                let folder = match &item.source {
                    Source::BuiltIn(_) => "Built-in".to_owned(),
                    Source::Workspace(t) => t
                        .path
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map_or_else(|| "Workspace".into(), |p| p.display().to_string()),
                };
                item.folder = Some(folder);
            }
        }
    }

    fn selected(&self) -> Option<&Item> {
        self.items.get(*self.hits.get(self.cursor)?)
    }

    fn request(&self, cx: &App) -> Option<Request> {
        let index = self.hits.get(self.cursor).copied();
        let draft = self.draft.as_ref().map(|d| {
            (
                d.editor.entity_id(),
                d.editor.read(cx).input.session.snapshot().revision,
            )
        });
        if index.is_none() && draft.is_none() {
            return None;
        }
        let name = match self.destination {
            Destination::Note => {
                let name = self.name.read(cx).input.text();
                if name.trim().is_empty() {
                    if let Some(d) = &self.draft {
                        d.note_name(cx)
                    } else {
                        self.items[index?].title.clone()
                    }
                } else {
                    name.trim().to_owned()
                }
            }
            _ => self.vars["title"].as_str().unwrap_or_default().to_owned(),
        };
        Some(Request {
            index,
            draft,
            name,
            destination: self.destination,
        })
    }

    fn title_error(&self, cx: &App) -> Option<String> {
        let request = self.request(cx)?;
        if request.destination == Destination::Note {
            return output::validate_title(&request.name).err();
        }
        None
    }

    fn scroll_preview(&self, key: &str) {
        let scroll = if self.pane == Pane::Json {
            &self.json_scroll
        } else {
            &self.scroll
        };
        let dy = (scroll.bounds().size.height - px(25.)).max(px(28.));
        let y = scroll.offset().y + if key == "pageup" { dy } else { -dy };
        scroll.set_offset(point(px(0.), y.clamp(-scroll.max_offset().y, px(0.))));
    }

    fn ready(&self, cx: &App) -> bool {
        self.draft.is_none()
            && self.pane == Pane::Rendered
            && self.job.is_none()
            && self.title_error(cx).is_none()
            && self.request == self.request(cx)
            && self.preview.as_ref().is_some_and(|p| p.result.is_ok())
    }
}

impl Sheet {
    fn template_busy(&self, cx: &App) -> bool {
        let Some(d) = &self.templates else {
            return true;
        };
        d.draft.as_ref().is_some_and(|draft| draft.busy(cx))
            || [&self.field, &d.name].iter().any(|e| {
                let field = e.read(cx);
                field.input.marked().is_some() || field.context_menu_open(cx)
            })
    }

    fn template_current(&self, app: &AppView, cx: &App) -> bool {
        let session = &app.editor.read(cx).input.session;
        self.current(app)
            && self.revision == session.snapshot().revision
            && &self.selection == session.selections()
            && self.templates.as_ref().is_none_or(|d| d.pdf_current(app))
    }
}

impl AppView {
    pub(in crate::standalone) fn show_templates(
        &mut self,
        new: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let destination = if new {
            Destination::Note
        } else {
            Destination::Insert
        };
        if !self.template_allowed(destination, cx) {
            let message = if new {
                "Open a workspace folder to create a note from a template."
            } else {
                "Place the cursor or a single selection up to 256 KiB in an editable Markdown note."
            };
            Self::error("Templates unavailable", message, w, cx);
            return;
        }
        if new && self.wait_for_pdf_excerpt(w, cx) {
            return;
        }
        self.open_templates(destination, w, cx);
    }

    pub(in crate::standalone) fn show_daily_templates(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.template_allowed(Destination::Daily, cx) {
            self.open_templates(Destination::Daily, w, cx);
        }
    }

    fn template_allowed(&self, to: Destination, cx: &App) -> bool {
        match to {
            Destination::Insert => self.can_insert_template(cx),
            Destination::Note => self.can_create_template_note(cx),
            Destination::Daily => {
                self.can_create_template_note(cx)
                    && !self.tasks.shown
                    && self.file.empty_day.is_some()
                    && self.task_day(self.editor.entity_id()).is_some()
            }
        }
    }

    fn open_templates(&mut self, to: Destination, w: &mut Window, cx: &mut Context<Self>) {
        if self.editing_template() {
            return;
        }
        self.show_sheet(Kind::Templates, w, cx);
        let Some(sheet) = self
            .chrome
            .sheet
            .as_ref()
            .filter(|s| s.kind == Kind::Templates)
        else {
            return;
        };
        let owner = sheet.field.entity_id();
        let excerpt = if to == Destination::Note && !self.tasks.shown {
            self.pdf_excerpt()
        } else {
            None
        };
        let mut vars = self.template_variables(excerpt.as_ref(), cx);
        if to == Destination::Daily
            && let Some(day) = self.daily_date(self.editor.entity_id())
        {
            vars["date"] = day.to_string().into();
            vars["title"] = day.to_string().into();
            vars["weekday"] = day.format("%A").to_string().into();
        }
        let name = cx.new(|cx| PlainTextEditor::template_title_field(self.dark, w, cx));
        let mut revision = name.read(cx).input.session.snapshot().revision;
        let subscription = cx.observe(&name, move |app, field, cx| {
            let next = field.read(cx).input.session.snapshot().revision;
            if revision != next && app.template_owner(owner) {
                revision = next;
                app.refresh_template(cx);
            }
        });
        let templates = self.workspace_templates();
        let store = self.explorer.store.clone();
        let prefs = self.template_icon_file();
        let folder = self.explorer.folder.clone();
        let job = cx.background_executor().spawn(async move {
            let companion = excerpt
                .map(|excerpt| output::Companion::prepare(folder.as_deref(), excerpt))
                .transpose();
            (templates.await, store.load(&prefs), companion)
        });
        let dialog = Dialog {
            vars: Arc::new(vars),
            companion: Ok(None),
            destination: to,
            name,
            _subscription: subscription,
            items: Vec::new(),
            hits: Vec::new(),
            cursor: 0,
            loaded: false,
            expanded: false,
            browsing: false,
            trigger: MenuTrigger::default(),
            menu: None,
            menu_focus: cx.focus_handle(),
            restore_title: false,
            pane: Pane::Rendered,
            draft: None,
            icon_choices: Default::default(),
            json_scroll: ScrollHandle::new(),
            copied: None,
            scroll: ScrollHandle::new(),
            request: None,
            preview: None,
            job: None,
        };
        self.chrome.sheet.as_mut().unwrap().templates = Some(Box::new(dialog));
        cx.spawn(async move |app, cx| {
            let (workspace, choices, companion) = job.await;
            let _ = app.update(cx, |app, cx| {
                if !app.template_owner(owner) {
                    return;
                }
                let d = app
                    .chrome
                    .sheet
                    .as_mut()
                    .unwrap()
                    .templates
                    .as_mut()
                    .unwrap();
                d.icon_choices = choices;
                d.companion = companion;
                let starters = starters::starters(&d.vars, to == Destination::Daily);
                d.items.extend(workspace.into_iter().map(|t| {
                    Item::new(
                        t.title.clone(),
                        t.path.display().to_string(),
                        Source::Workspace(t.clone()),
                        starters::workspace_icon(&t.title),
                    )
                }));
                let workspace_count = d.items.len();
                d.items.extend(starters.into_iter().map(|s| {
                    Item::new(
                        s.title.into(),
                        s.detail.into(),
                        Source::BuiltIn(s.source),
                        s.icon,
                    )
                }));
                // Make a day plan available immediately even in a workspace
                // with a large library. Keep an active template first.
                if (to == Destination::Daily
                    || d.vars["data"].is_array()
                    || d.vars["selection"] != "")
                    && !app.file.path.as_deref().is_some_and(knap::is_template)
                {
                    d.items[..=workspace_count].rotate_right(1);
                }
                d.disambiguate();
                d.loaded = true;
                app.filter_templates(cx);
            });
        })
        .detach();
    }

    fn template_owner(&self, owner: EntityId) -> bool {
        self.chrome
            .sheet
            .as_ref()
            .is_some_and(|s| s.field.entity_id() == owner && s.templates.is_some())
    }

    pub(super) fn filter_templates(&mut self, cx: &mut Context<Self>) {
        let sheet = self.chrome.sheet.as_mut().unwrap();
        if let Some(d) = sheet.templates.as_mut() {
            if d.draft.is_some() {
                return;
            }
            d.filter(&sheet.field.read(cx).input.text());
            sheet.scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.refresh_template(cx);
        }
    }

    fn refresh_template(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let sheet = self.chrome.sheet.as_mut().unwrap();
        let owner = sheet.field.entity_id();
        let d = sheet.templates.as_mut().unwrap();
        let request = d.request(cx);
        if d.request == request {
            return;
        }
        d.job = None;
        d.copied = None;
        if let Some(dr) = &mut d.draft {
            dr.save_when_ready = None;
        }
        // A title edit changes only one input. Keep the existing body in
        // place until its replacement arrives, with confirmation disabled.
        if !matches!((&d.request, &request), (Some(a), Some(b))
            if a.index == b.index && a.destination == b.destination)
        {
            d.preview = None;
        }
        d.request = request.clone();
        if d.draft.is_none() {
            d.scroll.set_offset(Point::default());
            d.json_scroll.set_offset(Point::default());
        }
        let Some(request) = request else {
            return;
        };
        let vars = d.vars.clone();
        let item = request.index.map(|index| d.items[index].source.clone());
        let job = cx.spawn(async move |app, cx| {
            // Coalesce fast navigation, title entry and search. Check ownership
            // before disk work and again after the isolated renderer exits.
            cx.background_executor()
                .timer(Duration::from_millis(65))
                .await;
            let Ok(Some(load)) = app.update(cx, |app, cx| {
                if !app.template_owner(owner) {
                    return None;
                }
                let dialog = app.chrome.sheet.as_ref()?.templates.as_ref()?;
                if dialog.request.as_ref() != Some(&request) {
                    return None;
                }
                let load: Box<dyn FnOnce() -> Result<String, String> + Send> =
                    if let Some(draft) = &dialog.draft {
                        let snapshot = draft.editor.read(cx).input.session.snapshot();
                        Box::new(move || {
                            if snapshot.len_bytes() > library::LIMIT {
                                Err("Templates can be up to 256 KiB.".into())
                            } else {
                                Ok(snapshot.text().to_string())
                            }
                        })
                    } else {
                        match item? {
                            Source::BuiltIn(text) => Box::new(move || Ok(text.to_owned())),
                            Source::Workspace(t) => Box::new(app.template_source(&t, cx)),
                        }
                    };
                Some(load)
            }) else {
                return;
            };
            let name = request.name.clone();
            let new = request.destination != Destination::Insert;
            let preview = cx
                .background_executor()
                .spawn(async move {
                    let mut vars = (*vars).clone();
                    vars["new_note"] = new.into();
                    if new {
                        vars["title"] = name.strip_suffix(".md").unwrap_or(&name).to_owned().into();
                    }
                    let raw = preview::RawJson::new(&vars);
                    match load() {
                        Err(error) => Preview {
                            source: None,
                            raw,
                            result: Err(error),
                        },
                        Ok(source) => {
                            let result = knap::render(&source, &vars).map(|text| {
                                let title = new
                                    .then(|| vars["title"].as_str().unwrap_or_default().to_owned());
                                preview::Rendered::new(text, title)
                            });
                            Preview {
                                source: Some(source),
                                raw,
                                result,
                            }
                        }
                    }
                })
                .await;
            let save = app.update(cx, |app, cx| {
                if !app.template_owner(owner) {
                    return None;
                }
                let d = app.chrome.sheet.as_mut()?.templates.as_mut()?;
                if d.request.as_ref() != Some(&request) {
                    return None;
                }
                d.preview = Some(preview);
                d.job = None;
                cx.notify();
                d.draft.as_mut()?.save_when_ready.take()
            });
            if let Ok(Some(window)) = save {
                let _ = cx.update_window(window, |_, w, cx| {
                    let _ = app.update(cx, |app, cx| {
                        if app.template_owner(owner)
                            && app
                                .chrome
                                .sheet
                                .as_ref()
                                .and_then(|s| s.templates.as_ref())
                                .is_some_and(|d| d.request.as_ref() == Some(&request))
                        {
                            app.save_template_edit(w, cx);
                        }
                    });
                });
            }
        });
        d.job = Some(job);
    }

    fn select_template(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(sheet) = self.chrome.sheet.as_mut() else {
            return;
        };
        let Some(d) = &mut sheet.templates else {
            return;
        };
        if d.draft.is_none() && index < d.hits.len() {
            d.expanded |= index >= SUMMARY;
            d.cursor = index;
            sheet.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            self.refresh_template(cx);
        }
    }

    fn switch_destination(&mut self, to: Destination, w: &mut Window, cx: &mut Context<Self>) {
        if !self.template_allowed(to, cx) {
            return;
        }
        let Some(sheet) = self.chrome.sheet.as_mut() else {
            return;
        };
        if sheet.template_busy(cx) {
            return;
        }
        let d = sheet.templates.as_mut().unwrap();
        if d.draft.is_some() || d.destination == Destination::Daily || d.destination == to {
            return;
        }
        d.destination = to;
        d.pane = Pane::Rendered;
        d.browsing = false;
        sheet.field.update(cx, |field, cx| field.focus(w, cx));
        self.refresh_template(cx);
    }

    fn check_template_excerpt(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(sheet) = self.chrome.sheet.as_ref() else {
            return false;
        };
        let Some(d) = sheet.templates.as_ref() else {
            return false;
        };
        let Ok(target) = &d.companion else {
            return false;
        };
        let Some(target) = target else {
            return true;
        };
        if sheet.current(self) && self.pdf_excerpt().as_ref() == Some(&target.excerpt) {
            return true;
        }
        let d = self
            .chrome
            .sheet
            .as_mut()
            .unwrap()
            .templates
            .as_mut()
            .unwrap();
        d.companion = Err(STALE_PDF.into());
        d.scroll.set_offset(Point::default());
        d.json_scroll.set_offset(Point::default());
        cx.notify();
        false
    }

    fn copy_template_json(&mut self, owner: EntityId, cx: &mut Context<Self>) {
        if !self.template_owner(owner) || !self.check_template_excerpt(cx) {
            return;
        }
        let Some(d) = self
            .chrome
            .sheet
            .as_mut()
            .and_then(|s| s.templates.as_mut())
        else {
            return;
        };
        if d.pane != Pane::Json || d.job.is_some() {
            return;
        }
        let Some(preview) = &d.preview else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(preview.raw.text.clone()));
        d.copied = Some(cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = app.update(cx, |app, cx| {
                if app.template_owner(owner)
                    && let Some(d) = app.chrome.sheet.as_mut().and_then(|s| s.templates.as_mut())
                {
                    d.copied = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn template_save_shortcut(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        // With no workspace an edit can only be inserted. Never translate
        // the system Save action into a change to the user's selection.
        if self.explorer.folder.is_some() {
            self.save_template_edit(w, cx);
        }
    }

    fn set_template_pane(&mut self, pane: Pane, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.chrome.sheet.as_mut() else {
            return;
        };
        if s.template_busy(cx) {
            return;
        }
        let Some(d) = s.templates.as_mut() else {
            return;
        };
        if pane == Pane::Template && d.draft.is_none() {
            return;
        }
        d.pane = pane;
        let focus = if let Some(draft) = &d.draft
            && (pane == Pane::Template || draft.split(w))
        {
            &draft.editor
        } else {
            &s.field
        };
        focus.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
    }

    fn apply_template(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.check_template_excerpt(cx) {
            return;
        }
        let Some(sheet) = &self.chrome.sheet else {
            return;
        };
        if !sheet.template_current(self, cx) || sheet.template_busy(cx) {
            return;
        }
        let d = sheet.templates.as_ref().unwrap();
        if !d.ready(cx) || !self.template_allowed(d.destination, cx) {
            return;
        }
        let Ok(companion) = d.companion.clone() else {
            return;
        };
        let request = d.request.clone().unwrap();
        let text = d
            .preview
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .text
            .clone();
        self.dismiss_commands(w, cx);
        match request.destination {
            Destination::Insert => self.insert_template(text, w, cx),
            Destination::Note => self.new_template_note(&request.name, text, companion, w, cx),
            Destination::Daily => self.create_templated_day(text, w, cx),
        }
    }

    fn browse_templates(&mut self, open: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.chrome.sheet else {
            return;
        };
        if s.template_busy(cx) {
            return;
        }
        let Some(d) = &mut s.templates else { return };
        if d.draft.is_some() {
            return;
        }
        d.browsing = open;
        s.field.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
    }

    fn focus_template_title(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.chrome.sheet else {
            return;
        };
        if s.template_busy(cx) {
            return;
        }
        let Some(d) = &mut s.templates else { return };
        if d.destination != Destination::Note || d.pane == Pane::Json {
            return;
        }
        d.browsing = false;
        d.scroll.set_offset(Point::default());
        let suggested = d.request(cx).map(|r| r.name);
        d.name.update(cx, |field, cx| {
            field.focus(w, cx);
            if field.input.text().is_empty()
                && let Some(suggested) = suggested
            {
                let _ = field.input.replace(None, &suggested);
                field.menu_key("cmd-a", w, cx);
            }
        });
        cx.notify();
    }

    pub(super) fn template_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = &self.chrome.sheet else {
            return;
        };
        if sheet.template_busy(cx) {
            return;
        }
        let d = sheet.templates.as_ref().unwrap();
        if d.draft.is_some() {
            self.template_edit_key(event, w, cx);
            return;
        }
        let count = d.hits.len();
        let i = d.cursor;
        let k = &event.keystroke;
        let title = d.name.read(cx).has_focus(w);
        let compact = view::compact(w);
        let browsing = compact && (d.browsing || (d.loaded && d.selected().is_none()));
        match k.key.as_str() {
            "escape" if browsing && count > 0 => self.browse_templates(false, w, cx),
            "escape" if d.pane == Pane::Json => self.set_template_pane(Pane::Rendered, w, cx),
            "escape" => self.command_back(w, cx),
            "enter" if event.is_held => {}
            "enter" if k.modifiers.alt => self.start_template_edit(EditKind::Edit, w, cx),
            "enter" if browsing => self.browse_templates(false, w, cx),
            "enter" if d.pane == Pane::Json => self.copy_template_json(sheet.field.entity_id(), cx),
            "enter" => self.apply_template(w, cx),
            "tab"
                if d.destination == Destination::Note
                    && d.pane == Pane::Rendered
                    && !title
                    && count > 0 =>
            {
                self.focus_template_title(w, cx)
            }
            "tab" if title => self.browse_templates(compact, w, cx),
            "tab" if compact && count > 0 => self.browse_templates(!browsing, w, cx),
            "pageup" | "pagedown" if !browsing => {
                d.scroll_preview(&k.key);
                cx.notify();
            }
            "down" | "up" | "pageup" | "pagedown" if !title && count > 0 => {
                let index = match k.key.as_str() {
                    "down" => (i + 1).min(count - 1),
                    "up" => i.saturating_sub(1),
                    "pageup" => i.saturating_sub(SUMMARY),
                    _ => (i + SUMMARY).min(count - 1),
                };
                self.select_template(index, cx);
            }
            "f" if k.modifiers.platform => self.browse_templates(true, w, cx),
            "1" if k.modifiers.alt => self.set_template_pane(Pane::Rendered, w, cx),
            "2" if k.modifiers.alt => self.set_template_pane(Pane::Json, w, cx),
            "f10" if !k.modifiers.shift && !browsing => self.show_template_menu(w, cx),
            _ if compact
                && !browsing
                && !title
                && !k.modifiers.platform
                && !k.modifiers.control =>
            {
                let Some(text) = k
                    .key_char
                    .as_deref()
                    .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
                else {
                    return;
                };
                let field = sheet.field.clone();
                self.browse_templates(true, w, cx);
                field.update(cx, |field, cx| {
                    let _ = field.input.replace(None, text);
                    cx.notify()
                });
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}
