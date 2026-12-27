//! Workspace commands are a modal overlay. Never let a binding directed to
//! its query mutate a note, an explorer selection or a background tab.
pub(super) mod article;
mod catalog;
#[cfg(feature = "markdown-check")]
pub(in crate::standalone) mod check;
pub(super) mod compose;
pub(super) mod export;
mod groups;
pub(super) mod history;
mod rank;
mod settings;
mod templates;
mod view;

use super::*;
use crate::standalone::reminders::ListPicker;
use explorer::{NoteAction, NoteTarget};

const COMMAND_ROW_HEIGHT: f32 = 52.;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind {
    Commands,
    Help,
    Settings,
    Reminders,
    Templates,
    Article,
    Extract,
}

#[derive(Clone, Copy)]
enum Run {
    ClearHistory,
    Article,
    ReminderList,
    Import(article::Choice),
    OpenImported(uuid::Uuid),
    Export,
    RecentWorkspace,
    Setting(settings::Setting),
    Menu(fn() -> Box<dyn Action>),
    File(NoteAction),
    Pdf(disk::Stamp, pdf::Action),
}

struct Entry {
    label: &'static str,
    group: &'static str,
    detail: String,
    fields: Vec<String>,
    shortcuts: Vec<String>,
    shortcut: String,
    enabled: bool,
    recent_workspace: Option<explorer::RecentRoot>,
    folder_caption: Option<String>,
    run: Run,
}

impl Entry {
    fn new(
        label: &'static str,
        group: &'static str,
        detail: &str,
        tags: &str,
        shortcut: String,
        enabled: bool,
        run: Run,
    ) -> Self {
        let fields = [label, detail, group, &shortcut]
            .into_iter()
            .chain(tags.split('|'))
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase)
            .collect();
        Self {
            label,
            group,
            detail: detail.into(),
            fields,
            shortcuts: rank::shortcut(&shortcut).into_iter().collect(),
            shortcut,
            enabled,
            recent_workspace: None,
            folder_caption: None,
            run,
        }
    }

    fn set_shortcuts(&mut self, keys: Vec<String>) {
        self.fields.extend(
            keys.iter()
                .map(|key| menus::bindings::display(key).to_lowercase()),
        );
        self.shortcuts = keys;
    }
}

impl Run {
    fn shortcut_index(self) -> Option<usize> {
        match self {
            Self::Setting(settings::Setting::Shortcut(item)) => Some(item),
            _ => self
                .menu_action()
                .and_then(|action| menus::bindings::shortcut_index(&*action)),
        }
    }
}

pub(in crate::standalone) struct Sheet {
    kind: Kind,
    section: &'static str,
    opening: QuickFade,
    settings_search_origin: Option<&'static str>,
    shortcuts: Option<settings::keyboard::Page>,
    workspace_notice: Option<String>,
    setting_lost: bool,
    parent: Option<Box<Sheet>>,
    workspace: Option<Arc<explorer::Folder>>,
    resource: Option<PathBuf>,
    binding: Option<settings::Editor>,
    list_picker: Option<ListPicker>,
    article: article::Dialog,
    templates: Option<Box<templates::Dialog>>,
    field: Entity<PlainTextEditor>,
    previous: Option<FocusHandle>,
    editor: EntityId,
    document: uuid::Uuid,
    revision: obim_native_editor::Revision,
    selection: obim_native_editor::SelectionSet,
    board: bool,
    target: Option<NoteTarget>,
    entries: Vec<Entry>,
    hits: Vec<usize>,
    recent_count: usize,
    groups: Option<ListState>,
    cursor: usize,
    scroll: UniformListScrollHandle,
    settings_scroll: ScrollHandle,
    nav_scroll: ScrollHandle,
    folder_menu: Option<Box<settings::folders::Menu>>,
    folder_error: Option<(explorer::CreationFolder, String)>,
    folder_anchors: [HitBox; 2],
    reminder_anchor: HitBox,
    _input: Subscription,
}

impl Sheet {
    fn searching_settings(&self) -> bool {
        self.settings_search_origin.is_some()
    }

    #[cfg(feature = "markdown-check")]
    fn key_target(&self) -> Option<&Entry> {
        self.entries.get(*self.hits.get(self.cursor)?)
    }

    fn select(&mut self, index: usize) {
        if index >= self.hits.len() {
            return;
        }
        self.cursor = index;
        self.setting_lost = false;
        if self.kind == Kind::Settings {
            self.settings_scroll.scroll_to_item(index);
        } else if let Some(list) = &self.groups {
            reveal_list_item(list, index);
        } else if let Run::Import(choice) = self.entries[self.hits[index]].run {
            self.reveal_article(choice);
        } else {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    fn filter(&mut self, text: &str, history: &history::History) {
        if self.kind == Kind::Extract {
            return;
        }
        if self.kind == Kind::Settings {
            self.filter_settings(text);
            return;
        }
        (self.hits, self.recent_count) = if let Some(picker) = &self.list_picker {
            if picker.naming() {
                let row = &mut self.entries[0];
                (row.detail, row.enabled) = picker.describe(0, text);
                (vec![0], 0)
            } else {
                let query = text.to_lowercase();
                let result = self
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| {
                        query
                            .split_whitespace()
                            .all(|word| row.fields.iter().any(|field| field.contains(word)))
                    })
                    .map(|(i, _)| i)
                    .collect();
                (result, 0)
            }
        } else if self.kind == Kind::Article {
            (self.filter_article(text), 0)
        } else if self.kind == Kind::Commands && text.trim().is_empty() {
            history.ordered(&self.entries)
        } else {
            (rank::rank(&self.entries, text), 0)
        };
        self.group_actions(text);
        self.cursor = if self.kind == Kind::Reminders {
            self.hits
                .iter()
                .position(|&i| self.entries[i].enabled)
                .unwrap_or(0)
        } else {
            0
        };
        self.scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(0.)));
        // A search can put many read-only lists before the first selectable
        // result. Keep the target of Return in view.
        if self.kind == Kind::Reminders && self.cursor != 0 {
            self.scroll
                .scroll_to_item(self.cursor, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn current(&self, app: &AppView) -> bool {
        self.editor == app.editor.entity_id()
            && self.document == app.file.id
            && self.board == app.tasks.shown
            && self.resource.as_deref() == app.file.resource()
            && match (&self.workspace, &app.explorer.folder) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Chrome {
    pub(in crate::standalone) fn sheet_open(&self) -> bool {
        self.sheet.is_some() || self.export_open()
    }

    pub(in crate::standalone) fn export_open(&self) -> bool {
        self.export.open()
    }
}

impl AppView {
    pub(in crate::standalone) fn show_commands(
        &mut self,
        help: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_sheet(if help { Kind::Help } else { Kind::Commands }, w, cx);
    }

    pub(in crate::standalone) fn show_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.show_sheet(Kind::Settings, w, cx);
    }

    fn command_file_name(&self) -> String {
        self.file
            .resource()
            .zip(self.explorer.root())
            .and_then(|(path, root)| path.strip_prefix(root).ok())
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.current_name())
    }

    fn reserved_note_names(&self, destination: &Path) -> std::collections::HashSet<String> {
        self.tabs
            .order()
            .filter_map(|id| {
                let path = self.tab_file(id).location()?;
                let name = path.file_name()?;
                (path.parent()? == destination).then(|| name.to_string_lossy().to_lowercase())
            })
            .collect()
    }

    fn can_export_note(&self) -> bool {
        !self.tasks.shown
            && self.file.existed
            && self
                .file
                .path
                .as_deref()
                .is_some_and(explorer::property::is_markdown_path)
    }

    fn show_sheet(&mut self, kind: Kind, w: &mut Window, cx: &mut Context<Self>) {
        self.open_sheet(kind, None, w, cx);
    }

    pub(in crate::standalone) fn show_reminder_picker(
        &mut self,
        picker: ListPicker,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_sheet(Kind::Reminders, Some(picker), w, cx);
    }

    /// A named-list form may be two levels deep. On acceptance skip the list
    /// search, preserve the original Settings query, and never revive Commands.
    pub(in crate::standalone) fn finish_reminder_picker(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        while let Some(mut picker) = self
            .chrome
            .sheet
            .take_if(|sheet| sheet.kind == Kind::Reminders)
        {
            let Some(parent) = picker.parent.take() else {
                self.chrome.sheet = Some(picker);
                self.dismiss_commands(w, cx);
                return;
            };
            self.chrome.sheet = Some(*parent);
        }
        if self.provider_settings_id().is_some() {
            let sheet = self.chrome.sheet.as_ref().unwrap();
            sheet.field.update(cx, |field, cx| field.focus(w, cx));
            self.refresh_provider_settings(cx);
        } else {
            self.dismiss_commands(w, cx);
        }
    }

    fn open_sheet(
        &mut self,
        kind: Kind,
        list_picker: Option<ListPicker>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.importing_article() || self.editing_template() {
            return;
        }
        if self.explorer.picker_can_switch(cx) {
            self.close_picker(w, cx);
        }
        if !self.can_change_tab(cx) || self.tabs.dragging() || self.external.reviewing() {
            return;
        }
        let mut parent = None;
        if let Some(sheet) = &self.chrome.sheet {
            if sheet.folder_menu.is_some()
                || sheet.shortcut_field_busy(cx)
                || sheet.field.read(cx).context_menu_open(cx)
                || sheet.field.read(cx).input.marked().is_some()
            {
                return;
            }
            if matches!(kind, Kind::Article | Kind::Reminders) {
                parent = self.chrome.sheet.take().map(Box::new);
            } else {
                let toggle = sheet.kind == kind;
                self.dismiss_commands(w, cx);
                if toggle {
                    return;
                }
            }
        }
        let target = if self.tasks.shown {
            None
        } else {
            self.note_target(self.editor.entity_id())
        };
        let entries = if let Some(picker) = &list_picker {
            (0..picker.count())
                .map(|i| {
                    let (detail, enabled) = picker.describe(i, "");
                    let label = if picker.naming() {
                        "Create list"
                    } else {
                        "Choose list"
                    };
                    Entry::new(
                        label,
                        "Integrations",
                        &detail,
                        picker.label(i),
                        String::new(),
                        enabled,
                        Run::ReminderList,
                    )
                })
                .collect()
        } else {
            self.sheet_entries(kind, target.as_ref(), w, cx)
        };
        let previous = parent
            .as_ref()
            .map_or_else(|| w.focused(cx), |sheet| sheet.previous.clone());
        let hint = match kind {
            Kind::Extract => "New note name",
            Kind::Templates => "Search templates",
            Kind::Article => "10.1234/article-id or https://arxiv.org/abs/1706.03762",
            Kind::Reminders if list_picker.as_ref().is_some_and(ListPicker::naming) => {
                "New Reminders list name…"
            }
            Kind::Reminders => "Search Reminders lists and accounts…",
            Kind::Settings => "Search settings…",
            Kind::Help => "Search keyboard shortcuts…",
            Kind::Commands => "Search actions…",
        };
        let field = cx.new(|cx| {
            if kind == Kind::Extract {
                PlainTextEditor::single_line("", "Note name", hint, self.dark, w, cx)
            } else if let Some(picker) = list_picker.as_ref().filter(|p| p.naming()) {
                PlainTextEditor::single_line(
                    &picker.new_list_title,
                    "List name",
                    hint,
                    self.dark,
                    w,
                    cx,
                )
            } else {
                PlainTextEditor::search_field(hint, self.dark, w, cx)
            }
        });
        let mut revision = field.read(cx).input.session.snapshot().revision;
        let input = cx.observe(&field, move |app, owner, cx| {
            let Some(sheet) = app
                .chrome
                .sheet
                .as_mut()
                .filter(|sheet| sheet.field == owner)
            else {
                return;
            };
            let input = &owner.read(cx).input;
            let next = input.session.snapshot().revision;
            if revision != next {
                revision = next;
                sheet.workspace_notice = None;
                sheet.folder_error = None;
                if sheet.kind == Kind::Templates {
                    app.filter_templates(cx);
                } else {
                    let text = input.text();
                    sheet.filter(&text, &app.chrome.history);
                    if let Some(format) = sheet.searched_agent_format(&text) {
                        app.set_agent_config_format(format, cx);
                    }
                }
                cx.notify();
            }
        });
        let session = &self.editor.read(cx).input.session;
        let mut sheet = Sheet {
            kind,
            section: "Appearance",
            opening: QuickFade::new(cx, || kind == Kind::Commands),
            settings_search_origin: None,
            shortcuts: None,
            workspace_notice: None,
            setting_lost: false,
            parent,
            workspace: self.explorer.folder.clone(),
            resource: self.file.resource().map(Path::to_path_buf),
            binding: None,
            list_picker,
            article: article::Dialog::default(),
            templates: None,
            field,
            previous,
            editor: self.editor.entity_id(),
            document: self.file.id,
            revision: session.snapshot().revision,
            selection: session.selections().clone(),
            board: self.tasks.shown,
            target,
            hits: Vec::new(),
            recent_count: 0,
            groups: None,
            entries,
            cursor: 0,
            scroll: UniformListScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            nav_scroll: ScrollHandle::new(),
            folder_menu: None,
            folder_error: None,
            folder_anchors: Default::default(),
            reminder_anchor: HitBox::default(),
            _input: input,
        };
        let initial = sheet.field.read(cx).input.text();
        sheet.filter(&initial, &self.chrome.history);
        self.restore_commands(sheet, w, cx);
    }

    fn sheet_entries(
        &self,
        kind: Kind,
        target: Option<&NoteTarget>,
        w: &Window,
        cx: &App,
    ) -> Vec<Entry> {
        if matches!(kind, Kind::Templates | Kind::Extract) {
            return Vec::new();
        }
        if kind == Kind::Article {
            return article::entries();
        }
        if kind == Kind::Settings {
            return settings::catalog(self);
        }
        let mut entries = catalog::catalog(self, target, kind == Kind::Help, w, cx);
        if kind == Kind::Commands {
            entries.push(Entry::new(
                "Autosave settings",
                "Workspace",
                "Choose whether to save workspace files automatically",
                "automatic|preferences",
                String::new(),
                true,
                Run::Setting(settings::Setting::Autosave),
            ));
            if !self.chrome.history.is_empty() {
                entries.push(Entry::new(
                    "Clear recent commands",
                    "Workspace",
                    "Forget the commands used on this Mac",
                    "history|reset",
                    String::new(),
                    true,
                    Run::ClearHistory,
                ));
            }
        }
        entries
    }

    pub(in crate::standalone) fn restore_commands(
        &mut self,
        sheet: Sheet,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if sheet.current(self) {
            sheet.field.update(cx, |field, cx| field.focus(w, cx));
            self.chrome.sheet = Some(sheet);
            cx.notify();
        }
    }

    pub(in crate::standalone) fn dismiss_commands(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(sheet) = self.chrome.sheet.take() {
            if sheet.current(self)
                && let Some(previous) = sheet.previous
            {
                w.focus(&previous, cx);
            } else {
                self.return_to_editor(w, cx);
            }
            cx.notify();
        }
    }

    fn run_command(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.chrome.sheet.as_ref() else {
            return;
        };
        let Some(entry) = sheet.hits.get(index).map(|&i| &sheet.entries[i]) else {
            return;
        };
        if sheet.kind == Kind::Help
            || sheet.folder_menu.is_some()
            || sheet.binding.is_some()
            || sheet.shortcut_field_busy(cx)
            || sheet.field.read(cx).context_menu_open(cx)
            || !entry.enabled
            || sheet.field.read(cx).input.marked().is_some()
            || !self.can_change_tab(cx)
        {
            return;
        }
        if !sheet.current(self) {
            self.dismiss_commands(w, cx);
            return;
        }
        if let Some(picker) = &sheet.list_picker {
            if self.busy || sheet.field.read(cx).input.held() {
                return;
            }
            let input = sheet.field.read(cx).input.text();
            self.pick_reminder_list(picker.clone(), sheet.hits[index], &input, w, cx);
            return;
        }
        let run = entry.run;
        match run {
            Run::Article if !self.importing_article() => {
                self.show_sheet(Kind::Article, w, cx);
                return;
            }
            Run::Article => return,
            Run::Import(choice) => {
                if !self.importing_article() {
                    self.run_article(choice, w, cx);
                }
                return;
            }
            Run::Export if !self.can_export_note() => return,
            _ => {}
        }
        // The palette is already open. Its own binding leads to the recorder.
        if matches!(run, Run::Menu(make) if make().name() == menus::CommandMenu.name()) {
            self.edit_command_shortcut(index, w, cx);
            return;
        }
        if let Run::Setting(setting) = run {
            if sheet.kind == Kind::Commands {
                self.show_settings(w, cx);
                if let Some(sheet) = &mut self.chrome.sheet
                    && let Some(index) = sheet
                        .entries
                        .iter()
                        .position(|entry| matches!(entry.run, Run::Setting(s) if s == setting))
                {
                    sheet.section = sheet.entries[index].group;
                    sheet.filter("", &self.chrome.history);
                    if let Some(i) = sheet.hits.iter().position(|&i| i == index) {
                        sheet.select(i);
                    }
                }
            } else {
                self.apply_setting(setting, None, w, cx);
            }
            return;
        }
        if let Run::ClearHistory = run {
            if let Err(error) = self.chrome.history.clear(&self.explorer.store) {
                Self::error("Couldn’t clear recent commands", &error.to_string(), w, cx);
            } else {
                self.dismiss_commands(w, cx);
            }
            return;
        }
        if sheet.kind == Kind::Commands {
            // Modal input doesn't block background reloads or peer edits. Do
            // not apply an edit to a different cell or a replacement note.
            if let Run::Menu(action) = run {
                let session = &self.editor.read(cx).input.session;
                let selection_changed = matches!(entry.group, "Table" | "Editor" | "Markdown")
                    && (session.snapshot().revision != sheet.revision
                        || session.selections() != &sheet.selection);
                let name = action().name();
                let available = || {
                    catalog::catalog(self, sheet.target.as_ref(), false, w, cx)
                        .into_iter()
                        .any(|candidate| {
                            candidate.enabled
                                && candidate.label == entry.label
                                && matches!(candidate.run, Run::Menu(make) if make().name() == name)
                        })
                };
                if selection_changed || !available() {
                    self.dismiss_commands(w, cx);
                    return;
                }
            }
            self.chrome.history.record(run, &self.explorer.store);
        }
        let sheet = self.chrome.sheet.take().unwrap();
        // Move and New task open a second surface. Let that surface remember
        // the original control, including board search and the inspector.
        if (matches!(run, Run::File(NoteAction::Move))
            || matches!(run, Run::Menu(make) if make().name() == menus::NewTask.name()))
            && let Some(previous) = &sheet.previous
        {
            w.focus(previous, cx);
        } else {
            self.return_to_editor(w, cx);
        }
        cx.notify();
        match run {
            Run::Setting(_)
            | Run::ClearHistory
            | Run::Article
            | Run::ReminderList
            | Run::Import(_) => unreachable!(),
            Run::OpenImported(id) => self.open_imported_pdf(id, w, cx),
            Run::Export => self.export_note_pdf(w, cx),
            Run::RecentWorkspace => {
                if let Some(target) = sheet.entries[sheet.hits[index]].recent_workspace.clone() {
                    self.open_recent_root(target, w, cx);
                }
            }
            Run::Menu(action) => w.dispatch_action(action(), cx),
            Run::Pdf(stamp, action) => self.run_pdf_command(sheet.editor, stamp, action, w, cx),
            Run::File(action) => {
                if let Some(target) = sheet.target.clone() {
                    self.run_note_action(target, action, w, cx);
                    if action == NoteAction::Move {
                        self.explorer.return_to_commands(sheet);
                    }
                }
            }
        }
    }

    fn edit_command_shortcut(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = &self.chrome.sheet else {
            return;
        };
        if !sheet.current(self)
            || sheet.binding.is_some()
            || !self.can_change_tab(cx)
            || sheet.field.read(cx).context_menu_open(cx)
            || sheet.field.read(cx).input.marked().is_some()
        {
            return;
        }
        if let Some(item) = sheet
            .hits
            .get(index)
            .and_then(|&i| sheet.entries[i].run.shortcut_index())
        {
            self.open_shortcut_editor(item, w, cx);
        }
    }

    fn command_back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            && self
                .chrome
                .sheet
                .as_ref()
                .is_some_and(|sheet| sheet.kind == Kind::Reminders)
        {
            return;
        }
        let parent = self.chrome.sheet.as_mut().and_then(|sheet| {
            let mut parent = sheet.parent.take()?;
            if sheet.list_picker.as_ref().is_some_and(ListPicker::naming)
                && let Some(picker) = parent.list_picker.as_mut()
            {
                picker.new_list_title = sheet.field.read(cx).input.text();
            }
            Some(parent)
        });
        self.dismiss_commands(w, cx);
        if let Some(parent) = parent {
            self.restore_commands(*parent, w, cx);
        }
    }

    fn command_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.importing_article() {
            cx.stop_propagation();
            return;
        }
        let Some(sheet) = &mut self.chrome.sheet else {
            return;
        };
        if sheet.kind == Kind::Templates {
            self.template_key(event, w, cx);
            return;
        }
        if sheet.field.read(cx).input.marked().is_some() || sheet.shortcut_field_busy(cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        if sheet.shortcut_page().is_some() && self.shortcut_page_key(event, w, cx) {
            cx.stop_propagation();
            return;
        }
        let sheet = self.chrome.sheet.as_mut().unwrap();
        let n = sheet.hits.len();
        let index = sheet.cursor;
        match key {
            "escape" => self.command_back(w, cx),
            "enter" | "left" | "right" if sheet.setting_lost => {}
            "enter" if event.is_held && matches!(sheet.kind, Kind::Settings | Kind::Reminders) => {}
            "enter" if event.keystroke.modifiers.alt && sheet.kind != Kind::Settings => {
                self.edit_command_shortcut(index, w, cx)
            }
            "enter" => self.run_command(index, w, cx),
            "left" | "right" if sheet.kind == Kind::Settings && n > 0 => {
                let item = &sheet.entries[sheet.hits[index]];
                let Run::Setting(setting) = item.run else {
                    return;
                };
                if !item.enabled {
                    return;
                }
                if let Some(next) = setting.step(self, key == "right") {
                    self.apply_setting(setting, Some(next), w, cx);
                } else if setting == settings::Setting::Zoom {
                    let choice = if key == "right" {
                        (self.zoom < obim_native_editor::ui::zoom::MAX_ZOOM_FACTOR).then_some(1)
                    } else {
                        (self.zoom > obim_native_editor::ui::zoom::MIN_ZOOM_FACTOR).then_some(0)
                    };
                    if let Some(choice) = choice {
                        self.apply_setting(setting, Some(choice), w, cx);
                    }
                }
            }
            "tab" | "up" | "down" | "home" | "end" | "pageup" | "pagedown" if n > 0 => {
                let mut next = match key {
                    "home" => 0,
                    "end" => n - 1,
                    _ if sheet.setting_lost => index,
                    "up" if sheet.kind == Kind::Commands => index.saturating_sub(1),
                    "down" if sheet.kind == Kind::Commands => (index + 1).min(n - 1),
                    "pageup" if sheet.kind == Kind::Commands => index.saturating_sub(5),
                    "pagedown" if sheet.kind == Kind::Commands => (index + 5).min(n - 1),
                    "pageup" => index.saturating_sub(6),
                    "pagedown" => (index + 6).min(n - 1),
                    "up" => (index + n - 1) % n,
                    "tab" if event.keystroke.modifiers.shift => (index + n - 1) % n,
                    _ => (index + 1) % n,
                };
                if sheet.kind == Kind::Reminders {
                    let backward = matches!(key, "up" | "end" | "pageup")
                        || key == "tab" && event.keystroke.modifiers.shift;
                    for _ in 0..n {
                        if sheet.entries[sheet.hits[next]].enabled {
                            break;
                        }
                        next = (next + if backward { n - 1 } else { 1 }) % n;
                    }
                }
                sheet.select(next);
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

#[cfg(all(test, feature = "markdown-check"))]
impl AppView {
    pub(in crate::standalone) fn command_query_for_test(&self) -> Entity<PlainTextEditor> {
        let sheet = self.chrome.sheet.as_ref().expect("visible Commands");
        assert!(sheet.kind == Kind::Commands);
        sheet.field.clone()
    }

    pub(in crate::standalone) fn selected_command(
        &self,
        cx: &App,
    ) -> Option<(&'static str, String, bool)> {
        let sheet = self.chrome.sheet.as_ref()?;
        let entry = sheet.key_target()?;
        Some((
            entry.label,
            sheet.field.read(cx).input.text(),
            sheet.kind == Kind::Help,
        ))
    }

    pub(in crate::standalone) fn selected_command_details(
        &self,
        _cx: &App,
    ) -> Option<(&'static str, &'static str, String, String, bool)> {
        let sheet = self.chrome.sheet.as_ref()?;
        let entry = sheet.key_target()?;
        Some((
            entry.label,
            entry.group,
            entry.detail.clone(),
            entry.shortcut.clone(),
            entry.enabled,
        ))
    }
}
