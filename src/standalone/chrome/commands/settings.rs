//! Settings uses the same modal focus, filtering and dismissal path as Commands.
//! Only show choices with a native implementation.
use super::*;
use crate::standalone::agent::ConfigFormat;
use crate::standalone::calendar::{CalendarSetting, Picker};
pub(super) use crate::standalone::reminders::ReminderAction;
use explorer::CreationFolder;
use menus::bindings::{Bindings, SHORTCUTS, display};

pub(super) mod folders;
pub(super) mod keyboard;
mod reminder_list;
mod search;
pub(super) mod sections;
mod shortcuts;
mod titlebar;
mod view;
use shortcuts::Choice;
pub(super) use shortcuts::Editor;

const AGENT_MODES: &[&str] = &["Tasks only", "Read only", "Full access"];

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Setting {
    Theme,
    Sidebars,
    Focus,
    Zoom,
    WindowControls,
    Autosave,
    SelectionActions,
    TagSuggestions,
    LocalKev,
    AgentAccess,
    AgentMode,
    AddToCodex,
    CopyAgent,
    Section(&'static str),
    Calendar(CalendarSetting),
    ConnectReminders,
    Reminder(ReminderAction),
    RevealWorkspace,
    Creation(CreationFolder),
    TaskOpen,
    TaskVisibility,
    ShortcutCard,
    Shortcut(usize),
}

impl Setting {
    fn options(self, app: &AppView) -> Option<(&'static [&'static str], usize)> {
        Some(match self {
            Self::Theme => (
                &["System", "Light", "Dark"],
                match app.dark {
                    None => 0,
                    Some(false) => 1,
                    Some(true) => 2,
                },
            ),
            Self::Sidebars => (
                &["Sidebar left", "Sidebar right"],
                usize::from(app.explorer.right),
            ),
            Self::Focus => (
                &["All panes", "Active pane"],
                usize::from(app.chrome.layout == Layout::ActivePane),
            ),
            Self::WindowControls => (
                &["Hidden", "Visible"],
                usize::from(!app.chrome.hide_window_controls),
            ),
            Self::Autosave => (&["Off", "On"], usize::from(app.autosave.enabled)),
            Self::SelectionActions => (&["Off", "On"], usize::from(app.decisions.selection)),
            Self::TagSuggestions => (&["Off", "On"], usize::from(app.decisions.tags)),
            Self::LocalKev => (&["Off", "On"], usize::from(app.decisions.kev)),
            Self::TaskOpen => (
                &["New tab", "Hover window"],
                usize::from(app.tasks.open_in_window()),
            ),
            Self::TaskVisibility => (
                &["Never", "1 day", "1 week", "30 days"],
                [0, 1, 7, 30]
                    .iter()
                    .position(|&n| n == app.tasks.hide_days())
                    .unwrap_or_default(),
            ),
            Self::AgentAccess => (&["Off", "On"], usize::from(app.agent_enabled())),
            Self::AgentMode => (AGENT_MODES, app.agent_mode()),
            Self::CopyAgent => (&["JSON", "TOML"], app.agent_config_format() as usize),
            Self::Calendar(setting) => (
                &["Off", "On"],
                usize::from(app.calendar.preference(setting)?),
            ),
            Self::Reminder(ReminderAction::Toggle) => {
                (&["Off", "On"], usize::from(app.reminders.enabled()))
            }
            Self::Reminder(ReminderAction::Notes) => {
                (&["Off", "On"], usize::from(app.reminder_notes_enabled()))
            }
            Self::Zoom
            | Self::ShortcutCard
            | Self::Shortcut(_)
            | Self::Reminder(_)
            | Self::ConnectReminders
            | Self::Section(_)
            | Self::Creation(_)
            | Self::RevealWorkspace
            | Self::AddToCodex => return None,
        })
    }

    pub(super) fn step(self, app: &AppView, forward: bool) -> Option<usize> {
        let (values, index) = self.options(app)?;
        Some((index + if forward { 1 } else { values.len() - 1 }) % values.len())
    }
}

impl Entry {
    // Controls in narrow settings pages follow the text, except for switches.
    pub(super) fn settings_switch(&self) -> bool {
        matches!(
            self.run,
            Run::Setting(
                Setting::WindowControls
                    | Setting::Autosave
                    | Setting::SelectionActions
                    | Setting::TagSuggestions
                    | Setting::LocalKev
                    | Setting::AgentAccess
                    | Setting::Reminder(ReminderAction::Toggle | ReminderAction::Notes)
                    | Setting::Calendar(
                        CalendarSetting::Enabled | CalendarSetting::Dots | CalendarSetting::Editing
                    )
            )
        )
    }

    pub(super) fn settings_action(&self) -> &'static str {
        match self.run {
            Run::Export => "Export…",
            Run::Setting(Setting::Shortcut(_)) => "Edit",
            Run::Setting(Setting::ShortcutCard) => "Show",
            Run::Setting(Setting::RevealWorkspace) => "Reveal",
            Run::Setting(Setting::Calendar(action)) => match action {
                CalendarSetting::Connect => "Connect",
                CalendarSetting::Privacy => "Open Settings",
                _ => "Retry",
            },
            Run::Setting(Setting::Reminder(action)) => match action {
                ReminderAction::Connect => "Connect",
                ReminderAction::Reload => "Retry",
                ReminderAction::Retry => "Retry sync",
                ReminderAction::Sync => "Sync now",
                ReminderAction::Disconnect => "Disconnect…",
                ReminderAction::Recover => "Recover…",
                ReminderAction::ReviewSections => "Review…",
                ReminderAction::CancelDeletion => "Keep reminders…",
                ReminderAction::CancelRemoval => "Cancel deletion…",
                _ => "Manage…",
            },
            _ => match self.label {
                "Create workspace backup…" => "Create backup…",
                "Switch workspace…" => "Switch folder",
                _ => "Open",
            },
        }
    }
}

pub(super) fn catalog(app: &AppView) -> Vec<Entry> {
    let mut list = Vec::new();
    for (setting, label, detail, tags) in [
        (
            Setting::Theme,
            "Theme",
            "Use the system theme or choose your own",
            "color|system|dark|light",
        ),
        (
            Setting::Zoom,
            "Zoom",
            "Scale the interface and editor",
            "scale|size|zoom|percent|interface|text",
        ),
        (
            Setting::Sidebars,
            "Sidebar placement",
            "Choose which side shows Files",
            "files|explorer|inspector|left|right|swap|panels",
        ),
        (
            Setting::WindowControls,
            "macOS window controls",
            "Show the close, minimize and zoom buttons",
            "title bar|traffic lights|green|yellow|red",
        ),
        (
            Setting::Focus,
            "Focus mode layout",
            "Choose what stays visible when focusing",
            "zen|all panes|active pane|distraction",
        ),
    ] {
        list.push(Entry::new(
            label,
            "Appearance",
            detail,
            tags,
            String::new(),
            true,
            Run::Setting(setting),
        ));
    }
    list.push(Entry::new(
        "Autosave",
        "Workspace",
        "Save existing workspace notes, text and JSON after a pause",
        "automatic|save|files|notes",
        String::new(),
        true,
        Run::Setting(Setting::Autosave),
    ));
    let root = app.explorer.root();
    list.push(Entry::new(
        "Switch workspace…",
        "Workspace",
        &root
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Choose a folder to begin.".into()),
        "folders|location|switch folder",
        app.chrome.bindings.label(&menus::SwitchWorkspace),
        true,
        Run::Menu(|| Box::new(menus::SwitchWorkspace)),
    ));
    if let Some(path) = root {
        list.push(Entry::new(
            "Reveal workspace in Finder",
            "Workspace",
            &path.to_string_lossy(),
            "folder|location|directory|open",
            String::new(),
            true,
            Run::Setting(Setting::RevealWorkspace),
        ));
    }
    if let Some(folder) = &app.explorer.folder {
        for (destination, label, detail, tags) in [
            (
                CreationFolder::Daily,
                "Daily notes",
                "Folder for date-based notes opened from the calendar.",
                "daily notes folder|folder for daily notes|today|creation|location|directory",
            ),
            (
                CreationFolder::Task,
                "New tasks",
                "Folder for tasks created from Task Board.",
                "task creation folder|default folder for new tasks|new tasks folder|directory|location",
            ),
        ] {
            let path = destination.current(&app.explorer);
            let mut item = Entry::new(
                label,
                "Workspace",
                detail,
                tags,
                String::new(),
                true,
                Run::Setting(Setting::Creation(destination)),
            );
            item.fields
                .push(explorer::folder_caption(path).to_lowercase());
            item.folder_caption = Some(folder.creation_caption(path));
            list.push(item);
        }
    }
    list.push(Entry::new(
        "Open tasks in",
        "Task Board",
        "Click a card or press Return",
        "hover|window|new tab|card|projects",
        String::new(),
        root.is_some(),
        Run::Setting(Setting::TaskOpen),
    ));
    for target in app.explorer.previous_roots() {
        let mut entry = Entry::new(
            "Open recent workspace",
            "Workspace",
            &target.path.to_string_lossy(),
            "folders|location|switch|recent workspaces",
            String::new(),
            true,
            Run::RecentWorkspace,
        );
        // Keep a workspace name searchable independently of its path. A long
        // parent directory can otherwise rank below a fuzzy match in Reveal.
        if let Some(name) = target.path.file_name() {
            entry.fields.push(name.to_string_lossy().to_lowercase());
        }
        entry.recent_workspace = Some(target.clone());
        list.push(entry);
    }
    for (setting, label, detail, tags) in [
        (
            Setting::SelectionActions,
            "Selection actions",
            "Show actions and formatting previews for selected Markdown text",
            "selected text|contextual actions|checklist|extract|lists|math|equations",
        ),
        (
            Setting::TagSuggestions,
            "Suggested tags",
            "Use the note body to highlight existing workspace tags when adding a tag",
            "note properties|tagging|metadata",
        ),
        (
            Setting::LocalKev,
            "Use local Kev",
            if decisions::installed() {
                "Run Kev on this Mac for ambiguous selections and related tags. Built-in rules work while it starts."
            } else {
                "Send ambiguous selections or note excerpts and tag choices to Kev at 127.0.0.1:8009. Built-in rules work when offline."
            },
            "decision model|system one|inference",
        ),
    ] {
        list.push(Entry::new(
            label,
            "Suggestions",
            detail,
            tags,
            String::new(),
            true,
            Run::Setting(setting),
        ));
    }
    list.extend(sections::pages());
    for (action, detail, enabled) in app.calendar.integration_rows() {
        let terms = match action {
            CalendarSetting::Enabled => "apple|events|account|ical|icloud|calendars",
            CalendarSetting::Dots => "apple calendar|indicators|events|display",
            CalendarSetting::Editing => "apple calendar|events|edit|read only",
            CalendarSetting::Pick(Picker::Destination) => {
                "apple calendar|default|destination|new events"
            }
            CalendarSetting::Pick(Picker::Visible) => "apple calendar|display|accounts|events",
            _ => "apple calendar|events|privacy|access",
        };
        list.push(Entry::new(
            action.label(),
            "Integrations",
            &detail,
            terms,
            String::new(),
            enabled,
            Run::Setting(Setting::Calendar(action)),
        ));
    }
    let reminders = app.reminder_settings();
    if reminders.is_empty() {
        list.push(Entry::new(
            "Apple Reminders",
            "Integrations",
            if root.is_none() {
                "Open a workspace to connect a list"
            } else {
                "Sync tasks in both directions while Obim is open."
            },
            "apple|reminders|account|list|sync|task board|icloud|iphone|connect reminders",
            String::new(),
            root.is_some(),
            Run::Setting(Setting::ConnectReminders),
        ));
    }
    for (action, label, detail) in reminders {
        list.push(Entry::new(
            label,
            "Integrations",
            &detail,
            "apple|reminders|account|list|sync|task board|icloud|iphone",
            String::new(),
            action != ReminderAction::Notes || !app.reminders.notes_locked(),
            Run::Setting(Setting::Reminder(action)),
        ));
    }
    list.push(Entry::new(
        "Hide completed tasks after",
        "Integrations",
        "Hides cards from Done on this Mac and keeps their files.",
        "apple|reminders|task board|finished|days|visibility|archive|show all",
        String::new(),
        root.is_some(),
        Run::Setting(Setting::TaskVisibility),
    ));
    let access = match root {
        None => "Open a workspace to enable access.".to_owned(),
        Some(path) => {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            if app.agent_enabled() {
                format!("{}, {name}", AGENT_MODES[app.agent_mode()])
            } else {
                format!("Allow agents to connect to {name}.")
            }
        }
    };
    list.push(Entry::new(
        "Agent access",
        "Obim MCP",
        &access,
        "model context protocol|codex|agent|task|server|tools",
        String::new(),
        root.is_some(),
        Run::Setting(Setting::AgentAccess),
    ));
    if root.is_some() && !app.agent_enabled() {
        list.push(Entry::new(
            "Permissions",
            "Obim MCP",
            match app.agent_mode() {
                1 => "Read notes and tasks, including drafts.",
                2 => "Read and edit notes and tasks, including drafts.",
                _ => "Read and edit tasks, including drafts.",
            },
            "agent permissions|tasks only|read only|full access|notes|scope",
            String::new(),
            true,
            Run::Setting(Setting::AgentMode),
        ));
    }
    if root.is_some() {
        let detail = if app.codex_pending() {
            "Saving the connection…"
        } else if app.codex_added() {
            "Connection saved. Restart Codex to use Obim."
        } else if app.agent_enabled() {
            "Save the current connection in Codex."
        } else {
            "Enable access and configure Codex in one step."
        };
        list.push(Entry::new(
            "Codex",
            "Obim MCP",
            detail,
            "add to codex|connect codex|configure|agent|model context protocol",
            String::new(),
            !app.codex_pending(),
            Run::Setting(Setting::AddToCodex),
        ));
        let detail = match app.agent_config_format() {
            _ if !app.agent_enabled() => "Turn on Agent access to copy a configuration.",
            ConfigFormat::Json => "For MCP clients that use an mcpServers block.",
            ConfigFormat::Toml => "For manual setup in Codex’s config.toml.",
        };
        list.push(Entry::new(
            "Manual setup",
            "Obim MCP",
            detail,
            "model context protocol|copy configuration|agent|json|toml|mcpservers|config.toml|codex|other mcp clients|http|token",
            String::new(),
            app.agent_enabled(),
            Run::Setting(Setting::CopyAgent),
        ));
    }
    list.push(Entry::new(
        "Create workspace backup…",
        "Backup & export",
        "Save changes and copy workspace files to a new folder",
        "export|snapshot|back up|archive",
        String::new(),
        root.is_some(),
        Run::Menu(|| Box::new(menus::WorkspaceBackup)),
    ));
    list.push(Entry::new(
        "Export as PDF…",
        "Backup & export",
        "Create a PDF from the current Markdown draft",
        "print|document",
        String::new(),
        app.can_export_note(),
        Run::Export,
    ));
    list.push(Entry::new(
        "Show shortcut card",
        "Shortcuts",
        "Keep a shortcut reference visible while you work",
        "keyboard|help",
        app.chrome.bindings.label(&menus::ShortcutHelp),
        true,
        Run::Setting(Setting::ShortcutCard),
    ));
    let build = include_str!("../../../../packaging/Info.plist")
        .split_once("<key>CFBundleVersion</key><string>")
        .and_then(|(_, value)| value.split_once("</string>"))
        .map_or("", |(value, _)| value);
    list.push(Entry::new(
        "Obim Editor",
        "About & help",
        &format!("Version {}, Build {build}", env!("CARGO_PKG_VERSION")),
        "version|application",
        String::new(),
        true,
        Run::Menu(|| Box::new(menus::AboutNative)),
    ));
    list.push(Entry::new(
        "Documentation",
        "About & help",
        "Open the Obim guide",
        "readme|manual|help",
        String::new(),
        true,
        Run::Menu(|| Box::new(menus::OpenGuide)),
    ));
    list.push(Entry::new(
        "Report a problem",
        "About & help",
        "Open the Obim issue tracker",
        "bugs|support|issues",
        String::new(),
        true,
        Run::Menu(|| Box::new(menus::ReportProblem)),
    ));
    for (i, shortcut) in SHORTCUTS.iter().enumerate() {
        let values: Vec<_> = app
            .chrome
            .bindings
            .effective_values(shortcut)
            .cloned()
            .collect();
        let hint = if values.is_empty() {
            "Unassigned".to_owned()
        } else {
            values
                .iter()
                .map(|key| display(key))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut entry = Entry::new(
            shortcut.label,
            "Shortcuts",
            shortcut.description,
            "keyboard|bindings|hotkeys|keyboard shortcut",
            hint,
            true,
            Run::Setting(Setting::Shortcut(i)),
        );
        entry.fields.push(shortcut.group.to_lowercase());
        entry.set_shortcuts(values);
        list.push(entry);
    }
    list
}

impl AppView {
    pub(in crate::standalone) fn load_preferences(
        &mut self,
        store: &explorer::Store,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        self.chrome.load_layout(store);
        self.chrome.hide_window_controls = !store.window_controls_visible();
        titlebar::set_hidden(w, self.chrome.hide_window_controls);
        self.chrome.history = history::History::load(store);
        self.chrome.bindings = Bindings::load(store, cx);
        let dark: Option<bool> = store.load("appearance.json");
        if dark != self.dark {
            self.appearance(dark, cx);
        }
        self.autosave.enabled = store.autosave();
        self.decisions = store.load("suggestions.json");
        self.apply_zoom(store.zoom(), cx);
    }

    fn apply_zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        let factor = obim_native_editor::ui::zoom::set(factor);
        self.zoom = factor;
        self.notify_zoom(cx);
        cx.notify();
    }

    fn notify_zoom(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |_, cx| cx.notify());
        for draft in self.tabs.parked.values() {
            draft.editor.update(cx, |_, cx| cx.notify());
        }
        if let Some(sheet) = &self.chrome.sheet {
            sheet.field.update(cx, |_, cx| cx.notify());
            if let Some(page) = &sheet.shortcuts {
                page.field.update(cx, |_, cx| cx.notify());
            }
        }
        self.explorer.zoom_changed(cx);
        self.tasks.zoom_changed(cx);
        self.external.zoom_changed(cx);
    }

    pub(in crate::standalone) fn change_zoom(
        &mut self,
        factor: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let factor = obim_native_editor::ui::zoom::normalize(factor as f64)
            .unwrap_or(obim_native_editor::ui::zoom::DEFAULT_ZOOM_FACTOR);
        if factor == self.zoom {
            return;
        }
        if let Err(error) = self.explorer.store.save_zoom(factor) {
            Self::error("Couldn’t save zoom", &error.to_string(), w, cx);
            return;
        }
        self.apply_zoom(factor, cx);
    }

    pub(in crate::standalone) fn zoom_command(
        &mut self,
        change: ZoomChange,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let in_viewer = !self.tasks.shown
            && self.chrome.keyboard(w).is_none()
            && self.explorer.name_field().is_none()
            && !self.explorer.focus.is_focused(w)
            && !self.inspector.focus.is_focused(w);
        if in_viewer && (self.canvas_zoom(change, cx) || self.image_zoom(change, cx)) {
            return;
        }
        if in_viewer && self.file.pdf.is_some() {
            let id = self.editor.entity_id();
            let action = match change {
                ZoomChange::In => pdf::Action::Zoom(1.15),
                ZoomChange::Out => pdf::Action::Zoom(1. / 1.15),
                ZoomChange::Reset => pdf::Action::Fit(pdf::Position::default().zoom),
            };
            self.pdf_action(id, action, w, cx);
            return;
        }
        let next = match change {
            ZoomChange::In => self.zoom + obim_native_editor::ui::zoom::ZOOM_STEP,
            ZoomChange::Out => self.zoom - obim_native_editor::ui::zoom::ZOOM_STEP,
            ZoomChange::Reset => obim_native_editor::ui::zoom::DEFAULT_ZOOM_FACTOR,
        };
        self.change_zoom(next, w, cx);
    }

    pub(in crate::standalone) fn update_sheet_theme(
        &mut self,
        dark: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if let Some(sheet) = &self.chrome.sheet {
            sheet
                .field
                .update(cx, |field, cx| field.set_dark_mode(dark, cx));
            if let Some(page) = &sheet.shortcuts {
                page.field
                    .update(cx, |field, cx| field.set_dark_mode(dark, cx));
            }
        }
    }

    pub(in crate::standalone) fn save_appearance(
        &mut self,
        dark: Option<bool>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.explorer.store.save("appearance.json", &dark) {
            Self::error("Couldn’t save appearance", &error.to_string(), w, cx);
            return;
        }
        self.appearance(dark, cx);
    }

    pub(in crate::standalone::chrome::commands) fn apply_setting(
        &mut self,
        setting: Setting,
        chosen: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = &self.chrome.sheet else {
            return;
        };
        if sheet.kind != Kind::Settings
            || sheet.binding.is_some()
            || sheet.folder_menu.is_some()
            || !sheet.current(self)
            || sheet.field.read(cx).input.held()
            || sheet.field.read(cx).context_menu_open(cx)
            || !self.can_change_tab(cx)
        {
            return;
        }
        let Some(position) = sheet.hits.iter().position(|&i| {
            let item = &sheet.entries[i];
            item.enabled && matches!(item.run, Run::Setting(current) if current == setting)
        }) else {
            return;
        };
        // A click can reach the button without any preceding mouse movement.
        // Return and Escape must go back to that button, even on a touchpad.
        let field_id = sheet.field.entity_id();
        let sheet = self.chrome.sheet.as_mut().unwrap();
        sheet.cursor = position;
        sheet.setting_lost = false;
        let inline = sheet.shortcut_page().is_some();
        let choice = chosen.or_else(|| setting.step(self, true));
        match setting {
            Setting::Theme => {
                self.save_appearance([None, Some(false), Some(true)][choice.unwrap()], w, cx)
            }
            Setting::Sidebars => {
                if self.explorer.right != (choice == Some(1)) {
                    self.swap_sidebars(w, cx);
                }
            }
            Setting::Focus => self.choose_focus_layout(
                if choice == Some(1) {
                    Layout::ActivePane
                } else {
                    Layout::AllPanes
                },
                false,
                w,
                cx,
            ),
            Setting::WindowControls => {
                let visible = choice == Some(1);
                if let Err(error) = self.explorer.store.save("window-controls.json", &visible) {
                    Self::error("Couldn’t save window controls", &error.to_string(), w, cx);
                    return;
                }
                self.chrome.hide_window_controls = !visible;
                titlebar::set_hidden(w, !visible);
                cx.notify();
            }
            Setting::Autosave => {
                let enabled = choice == Some(1);
                if let Err(error) = self.explorer.store.save_autosave(enabled) {
                    Self::error(
                        "Couldn’t save the autosave preference",
                        &error.to_string(),
                        w,
                        cx,
                    );
                    return;
                }
                self.autosave.enabled = enabled;
                if !enabled {
                    self.autosave.reset();
                }
                cx.notify();
            }
            Setting::SelectionActions | Setting::TagSuggestions | Setting::LocalKev => {
                let mut next = self.decisions;
                let enabled = choice == Some(1);
                match setting {
                    Setting::SelectionActions => next.selection = enabled,
                    Setting::TagSuggestions => next.tags = enabled,
                    _ => next.kev = enabled,
                }
                if let Err(error) = self.explorer.store.save("suggestions.json", &next) {
                    Self::error("Couldn’t save suggestions", &error.to_string(), w, cx);
                    return;
                }
                let active = |p: decisions::Preferences| p.kev && (p.selection || p.tags);
                let changed = active(next) != active(self.decisions);
                self.decisions = next;
                if changed {
                    self.configure_decisions(cx);
                }
                if setting != Setting::SelectionActions {
                    self.refresh_tag_suggestions(cx);
                }
                cx.notify();
            }
            Setting::AgentAccess => {
                self.set_agent_access(choice == Some(1), field_id, w, cx);
            }
            Setting::AgentMode => {
                if let Some(mode) = choice.filter(|&mode| mode < AGENT_MODES.len())
                    && !self.agent_enabled()
                {
                    self.set_agent_mode(mode, cx);
                }
            }
            Setting::AddToCodex => self.add_to_codex(field_id, w, cx),
            // Arrows and the two segments select a format. Only an explicit
            // Copy or Return can put a private credential on the clipboard.
            Setting::CopyAgent => {
                if let Some(index) = chosen {
                    let format = match index {
                        0 => ConfigFormat::Json,
                        1 => ConfigFormat::Toml,
                        _ => return,
                    };
                    self.set_agent_config_format(format, cx);
                } else if self.copy_agent_configuration(cx) {
                    let (formats, selected) = setting.options(self).unwrap();
                    let sheet = self.chrome.sheet.as_mut().unwrap();
                    sheet.entries[sheet.hits[position]].detail =
                        format!("{} copied. Includes a private token.", formats[selected]);
                    cx.notify();
                }
            }
            Setting::Section(name) => self.select_settings_section(name, w, cx),
            Setting::Creation(kind) => self.open_creation_menu(kind, w, cx),
            Setting::RevealWorkspace => {
                self.reveal_settings_workspace(field_id, w, cx);
            }
            Setting::Calendar(action) => {
                if setting
                    .options(self)
                    .is_none_or(|(_, current)| Some(current) != choice)
                {
                    self.change_calendar_setting(action, w, cx);
                }
            }
            Setting::ConnectReminders => self.show_reminder_settings(w, cx),
            Setting::Reminder(action) => {
                if setting
                    .options(self)
                    .is_none_or(|(_, current)| Some(current) != choice)
                {
                    self.reminder_action(action, w, cx);
                }
            }
            Setting::TaskOpen | Setting::TaskVisibility => {
                if self.explorer.folder.is_none() {
                    return;
                }
                let (hover, days) = if setting == Setting::TaskOpen {
                    (choice == Some(1), self.tasks.hide_days())
                } else {
                    (self.tasks.open_in_window(), [0, 1, 7, 30][choice.unwrap()])
                };
                self.configure_task_behavior(hover, days, w, cx);
            }
            Setting::Zoom => {
                let next = match choice {
                    Some(0) => self.zoom - obim_native_editor::ui::zoom::ZOOM_STEP,
                    Some(1) => self.zoom + obim_native_editor::ui::zoom::ZOOM_STEP,
                    Some(2) => obim_native_editor::ui::zoom::DEFAULT_ZOOM_FACTOR,
                    _ => return,
                };
                self.change_zoom(next, w, cx);
            }
            Setting::ShortcutCard => {
                self.dismiss_commands(w, cx);
                self.set_shortcut_card(true, cx);
            }
            Setting::Shortcut(item) if inline => self.begin_inline_shortcut(item, 0, w, cx),
            Setting::Shortcut(item) => self.open_shortcut_editor(item, w, cx),
        }
    }

    pub(in crate::standalone) fn provider_settings_id(&self) -> Option<EntityId> {
        self.chrome
            .sheet
            .as_ref()
            .filter(|s| s.kind == Kind::Settings && s.current(self))
            .map(|s| s.field.entity_id())
    }

    pub(in crate::standalone) fn integrations_open(&self) -> bool {
        self.chrome.sheet.as_ref().is_some_and(|sheet| {
            sheet.kind == Kind::Settings
                && sheet.section == "Integrations"
                && sheet.binding.is_none()
                && sheet.current(self)
        })
    }

    pub(in crate::standalone) fn show_provider_settings(
        &mut self,
        group: &'static str,
        label: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.provider_settings_id().is_none() {
            self.show_settings(w, cx);
        }
        // A provider can finish while its parent query is still active.
        // Preserve that search and its input history if the row is visible.
        if let Some(sheet) =
            self.chrome.sheet.as_mut().filter(|s| {
                s.kind == Kind::Settings && s.binding.is_none() && s.searching_settings()
            })
            && let Some(i) = sheet.hits.iter().position(|&i| {
                let item = &sheet.entries[i];
                item.group == group && item.label == label
            })
        {
            sheet.section = group;
            sheet.select(i);
            cx.notify();
            return;
        }
        self.select_settings_section(group, w, cx);
        let Some(sheet) = self
            .chrome
            .sheet
            .as_mut()
            .filter(|s| s.kind == Kind::Settings && s.binding.is_none() && s.section == group)
        else {
            return;
        };
        if let Some(i) = sheet
            .hits
            .iter()
            .position(|&i| sheet.entries[i].label == label)
        {
            sheet.select(i);
        }
        cx.notify();
    }

    pub(in crate::standalone) fn refresh_provider_settings(&mut self, cx: &mut Context<Self>) {
        if self.provider_settings_id().is_none() {
            return;
        }
        let entries = catalog(self);
        let sheet = self.chrome.sheet.as_mut().unwrap();
        let old = sheet.cursor;
        let was_lost = sheet.setting_lost;
        let identity = |entry: &Entry| (entry.group, entry.label, entry.recent_workspace.clone());
        let target = sheet.hits.get(old).map(|&i| identity(&sheet.entries[i]));
        let offset = sheet.settings_scroll.offset();
        let nav_offset = sheet.nav_scroll.offset();
        sheet.entries = entries;
        sheet.filter(&sheet.field.read(cx).input.text(), &self.chrome.history);
        let cursor = sheet
            .hits
            .iter()
            .position(|&i| Some(identity(&sheet.entries[i])) == target);
        // A passive provider refresh should never jump to the beginning
        // of a scrolled page or to a different recent workspace.
        sheet.settings_scroll.set_offset(offset);
        sheet.nav_scroll.set_offset(nav_offset);
        if cursor == Some(old) {
            sheet.cursor = old;
        } else {
            sheet.select(cursor.unwrap_or_else(|| old.min(sheet.hits.len().saturating_sub(1))));
        }
        // A permission change may replace “Visible calendars” with “Connect”
        // under a held key. Wait for navigation or a deliberate click.
        sheet.setting_lost = was_lost || (cursor.is_none() && target.is_some());
        cx.notify();
    }

    pub(in crate::standalone::chrome::commands) fn open_shortcut_editor(
        &mut self,
        item: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        self.chrome.sheet.as_mut().unwrap().binding = Some(Editor::new(item, focus));
        cx.notify();
    }

    pub(in crate::standalone::chrome::commands) fn reveal_settings_workspace(
        &self,
        id: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = &self.chrome.sheet else {
            return;
        };
        if self.provider_settings_id() != Some(id)
            || sheet.binding.is_some()
            || sheet.folder_menu.is_some()
            || sheet.field.read(cx).input.held()
            || sheet.field.read(cx).context_menu_open(cx)
            || !self.can_change_tab(cx)
        {
            return;
        }
        if let Some(folder) = &self.explorer.folder {
            match folder.check() {
                Ok(()) => cx.reveal_path(&folder.path),
                Err(error) => {
                    Self::error("Couldn’t reveal the workspace", &error.to_string(), w, cx)
                }
            }
        }
    }

    pub(in crate::standalone::chrome::commands) fn forget_workspace_setting(
        &mut self,
        target: &explorer::RecentRoot,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = self.chrome.sheet.as_ref() else {
            return;
        };
        if !sheet.current(self)
            || sheet.kind != Kind::Settings
            || sheet.folder_menu.is_some()
            || sheet.binding.is_some()
            || sheet.field.read(cx).input.held()
            || sheet.field.read(cx).context_menu_open(cx)
            || !sheet
                .entries
                .iter()
                .any(|item| item.recent_workspace.as_ref() == Some(target))
        {
            return;
        }
        if let Err(message) = self.explorer.remove_recent(target) {
            Self::error("Couldn’t remove recent workspace", &message, w, cx);
            return;
        }
        // A disappearing row must not arm its neighbour for Return or a
        // repeated deletion. The provider refresh already tracks row identity.
        self.refresh_provider_settings(cx);
        let sheet = self.chrome.sheet.as_mut().unwrap();
        sheet.workspace_notice = Some(format!(
            "{} was removed from recent workspaces. Its files remain on disk.",
            target.name()
        ));
        sheet.field.update(cx, |field, cx| field.focus(w, cx));
        cx.notify();
    }

    pub(in crate::standalone::chrome::commands) fn setting_arrow(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if e.keystroke.key == "f" && e.keystroke.modifiers == Modifiers::command() {
            if !e.is_held {
                self.focus_settings_search(w, cx);
            }
            cx.stop_propagation();
            return;
        }
        if e.keystroke.key == "backspace"
            && e.keystroke.modifiers == Modifiers::command()
            && let Some(sheet) = &self.chrome.sheet
            && sheet.field.read(cx).input.text().is_empty()
            && let Some(target) = sheet
                .hits
                .get(sheet.cursor)
                .and_then(|&i| sheet.entries[i].recent_workspace.clone())
        {
            if !e.is_held && !sheet.setting_lost {
                self.forget_workspace_setting(&target, w, cx);
            }
            cx.stop_propagation();
            return;
        }
        if e.keystroke.modifiers != Modifiers::default()
            || !matches!(e.keystroke.key.as_str(), "left" | "right")
        {
            return;
        }
        let Some(sheet) = &self.chrome.sheet else {
            return;
        };
        if sheet.kind == Kind::Settings
            && !sheet.shortcut_field_focused(w, cx)
            && sheet.field.read(cx).input.session.snapshot().len_bytes() == 0
        {
            self.command_key(e, w, cx);
        }
    }
}

#[cfg(all(test, feature = "markdown-check"))]
impl AppView {
    pub(in crate::standalone) fn binding_state(
        &self,
    ) -> Option<(bool, Option<String>, Vec<String>)> {
        let editor = self.editing_binding()?;
        Some((
            editor.recording.is_some(),
            editor.error.clone(),
            self.chrome
                .bindings
                .values(&SHORTCUTS[editor.item])
                .to_owned(),
        ))
    }

    pub(in crate::standalone) fn zoom_controls_for_test(&self) -> (String, bool, bool, bool) {
        self.zoom_controls_state()
    }

    pub(in crate::standalone) fn settings_narrow_for_test(&self, w: &Window) -> bool {
        sections::SettingsLayout::for_window(w).narrow
    }

    pub(in crate::standalone) fn apply_zoom_setting_for_test(
        &mut self,
        choice: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_setting(Setting::Zoom, choice, w, cx);
    }
}

// Both pickers reserve a border, padding and a query field above the list.
const PICKER_PADDING: f32 = 5.;
const PICKER_FRAME_HEIGHT: f32 = 2. + 2. * PICKER_PADDING + metrics::QUERY_FIELD;

fn settings_dropdown(
    trigger: HitBox,
    card: Stateful<Div>,
    height: Pixels,
) -> impl IntoElement + use<> {
    dropdown(trigger, card, size(px(352.), height), px(108.))
}
