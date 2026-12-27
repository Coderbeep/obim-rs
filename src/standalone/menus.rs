//! Native macOS menu bar, with no controls over the page.
use super::*;
pub(super) mod bindings;

actions!(
    obim,
    [
        NewNote,
        NewCanvas,
        OpenToday,
        ReviewDailyNotes,
        ExtractSelection,
        OpenCalendar,
        CalendarSettings,
        ReminderSettings,
        DailyFolder,
        TaskFolder,
        WorkspaceBackup,
        AgentAccess,
        CreateDay,
        UndoDay,
        PreviousDay,
        NextDay,
        NewFolder,
        BlankNote,
        InsertTemplate,
        NewFromTemplate,
        ConfirmTemplateEdit,
        OpenNote,
        OpenFolder,
        SwitchWorkspace,
        QuickOpen,
        CommandMenu,
        ShortcutHelp,
        SearchShortcuts,
        ShowSettings,
        AboutNative,
        OpenGuide,
        ReportProblem,
        ReleasedShortcut,
        ToggleFocus,
        FocusActivePane,
        FocusTabs,
        FocusDividers,
        FocusAllPanes,
        ToggleExplorer,
        SwapSidebars,
        ToggleInspector,
        FocusInspector,
        ShowBacklinks,
        FocusExplorer,
        RefreshExplorer,
        ToggleTasks,
        NewTask,
        SaveNote,
        SaveAs,
        NewTab,
        OpenInNewPane,
        GoBack,
        GoForward,
        NextTab,
        PreviousTab,
        ReopenTab,
        RecoverDrafts,
        CloseNote,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        Quit,
        SystemAppearance,
        LightAppearance,
        DarkAppearance,
        MarkdownMode,
        PlainTextMode,
        InsertRow,
        RowAbove,
        RowUp,
        RowDown,
        DuplicateRow,
        ClearRow,
        ColumnBefore,
        ColumnLeft,
        ColumnRight,
        DuplicateColumn,
        ClearColumn,
        SortAscending,
        SortDescending,
        RemoveRow,
        InsertColumn,
        RemoveColumn,
        RemoveTable,
        AlignLeft,
        AlignRight,
        AlignCenter,
        AlignNone
    ]
);

// GPUI resolves application key bindings before bubbling key events to a
// focused control. Do not execute a second command behind a context menu.
fn command<A: 'static>(
    cx: &Context<AppView>,
    run: impl Fn(&mut AppView, &A, &mut Window, &mut Context<AppView>) + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    cx.listener(move |app, action, w, cx| {
        if app.explorer.switching()
            || app.calendar.modal()
            || app.chrome.sheet_open()
            || app.external.reviewing()
            || app.tabs.menu_open()
            || app.tabs.dragging()
            || app.inspector.arranging()
            || app.explorer.menu_open()
            || app.tasks.popup_open()
            || app.editor.read(cx).context_menu_open(cx)
            || app.canvas_field_menu_open(cx)
            || app
                .explorer
                .name_field()
                .is_some_and(|field| field.read(cx).context_menu_open(cx))
            || app
                .backlink_field()
                .is_some_and(|field| field.read(cx).context_menu_open(cx))
            || app.tasks.field_menu_open(cx)
            || app.details.field_menu_open(cx)
        {
            return;
        }
        if app.tasks.floating() {
            // Keep the floating editor modal. Editing shortcuts still go
            // through key_handlers, as they do for a docked note.
            let action = action as &dyn std::any::Any;
            if !(editor_action(action)
                || action.is::<CloseNote>()
                || action.is::<SaveNote>()
                || action.is::<SaveAs>()
                || action.is::<ToggleTasks>()
                || action.is::<Quit>()
                || action.is::<ZoomIn>()
                || action.is::<ZoomOut>()
                || action.is::<ZoomReset>()
                || action.is::<MarkdownMode>()
                || action.is::<PlainTextMode>())
            {
                return;
            }
        }
        app.chrome.disarm_escape();
        run(app, action, w, cx);
    })
}

impl AppView {
    fn send_key(&mut self, key: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        if self.tasks.editing() {
            self.task_menu_key(key, w, cx);
            return;
        }
        if self.explorer.is_mutating() || self.property_menu_key(key, w, cx) {
            return;
        }
        if let Some(target) = self.chrome.keyboard(w) {
            if key == "shift-f10" && target == chrome::KeyTarget::Tabs {
                self.show_tabs_menu(None, w, cx);
            }
            return;
        }
        if let Some(field) = self
            .explorer
            .name_field()
            .or_else(|| self.backlink_field().filter(|f| f.read(cx).has_focus(w)))
        {
            if field.read(cx).has_focus(w)
                && matches!(
                    key,
                    "cmd-z"
                        | "cmd-shift-z"
                        | "cmd-x"
                        | "cmd-c"
                        | "cmd-v"
                        | "cmd-shift-v"
                        | "cmd-a"
                        | "shift-f10"
                )
            {
                field.update(cx, |editor, cx| editor.menu_key(key, w, cx));
            }
        } else if self.inspector.focus.is_focused(w) {
            // Undo and redo still own checklist edits. Formatting, clipboard
            // and line commands must never edit an unfocused note.
            if key == "shift-f10" && self.calendar_key_target() {
                self.event_keyboard_menu(w, cx);
            } else if self.tasks.shown && key == "cmd-f" {
                self.task_menu_key(key, w, cx);
            } else if !self.tasks.shown
                && self.file.is_text()
                && !self.file.is_canvas()
                && matches!(key, "cmd-z" | "cmd-shift-z" | "cmd-f" | "cmd-/")
            {
                self.editor
                    .update(cx, |editor, cx| editor.menu_key(key, w, cx));
            }
        } else if self.tasks.shown && key == "cmd-f" {
            self.task_menu_key(key, w, cx);
        } else if self.explorer.focus.is_focused(w) {
            if key == "shift-f10" {
                self.file_options(w, cx);
            } else {
                self.files_menu_key(key, w, cx);
            }
        } else if self.tasks.shown {
            self.task_menu_key(key, w, cx);
        } else if self.file.pdf.is_some() {
            self.pdf_menu_key(key, w, cx);
        } else if self.file.is_canvas() {
            self.canvas_menu_key(key, w, cx);
        } else if self.file.preview.is_some() {
            self.preview_menu_key(key, w, cx);
        } else if self.file.is_text() {
            self.editor
                .update(cx, |editor, cx| editor.menu_key(key, w, cx));
        }
    }
}

// These two gestures belong to the desktop workspace. Keep the editor’s
// original input tokens for menu dispatch and the embeddable surface.
fn desktop_key(key: &'static str) -> &'static str {
    match key {
        "cmd-/" => "ctrl-cmd-/",
        "cmd-shift-t" => "ctrl-cmd-shift-t",
        other => other,
    }
}

// A key binding also provides the OS menu hint. Menu clicks and keystrokes
// enter the same input path, including routing to the active Find field.
macro_rules! editor_keys {
    ($($name:ident => $key:literal),+ $(,)?)=>{
        actions!(editor,[$($name),*]);
        fn editor_action(action: &dyn std::any::Any) -> bool {
            $(action.is::<$name>())||*
        }
        fn editor_bindings() -> Vec<KeyBinding> {
            vec![$(KeyBinding::new(desktop_key($key),$name,None)),*]
        }
        fn key_handlers(mut root:Div,cx:&Context<AppView>)->Div{
            $(root=root.on_action(command(cx, |app,_:&$name,w,cx|{
                app.send_key($key, w, cx);
            }));)*
            root
        }
    };
}
editor_keys! {
    Undo=>"cmd-z",Redo=>"cmd-shift-z",Cut=>"cmd-x",Copy=>"cmd-c",Paste=>"cmd-v",
    PastePlain=>"cmd-shift-v",SelectAll=>"cmd-a",Find=>"cmd-f",Source=>"cmd-/",
    PreviewFocus=>"f6",PreviewMenu=>"shift-f10",
    FindNext=>"cmd-g", FindPrevious=>"cmd-shift-g",
    SelectNextMatch=>"cmd-d",SelectAllMatches=>"cmd-shift-l",
    AddAbove=>"ctrl-alt-up",AddBelow=>"ctrl-alt-down",
    CopyCode=>"cmd-alt-c", DeleteLine=>"cmd-shift-k", SelectLine=>"ctrl-l",
    MoveLineUp=>"alt-up", MoveLineDown=>"alt-down",
    CopyLineUp=>"alt-shift-up", CopyLineDown=>"alt-shift-down",
    Bold=>"cmd-b",Italic=>"cmd-i",InlineCode=>"cmd-e",Link=>"cmd-k",
    H1=>"cmd-1",H2=>"cmd-2",H3=>"cmd-3",H4=>"cmd-4",H5=>"cmd-5",H6=>"cmd-6",
    Numbered=>"cmd-shift-7",Bullet=>"cmd-shift-8",Task=>"cmd-shift-9",
    Quote=>"cmd-alt-q",CodeBlock=>"cmd-shift-e",Table=>"cmd-shift-t",
    Image=>"cmd-shift-i",Math=>"cmd-shift-m",Divider=>"cmd-shift--",
    ToggleTask=>"cmd-shift-enter", BlankLine=>"cmd-enter",Indent=>"cmd-]",Outdent=>"cmd-[",
    ReadOnly=>"ctrl-cmd-r", PreviousHeading=>"cmd-alt-up", NextHeading=>"cmd-alt-down",
}
fn defaults() -> Vec<KeyBinding> {
    let mut keys = editor_bindings();
    keys.extend([
        KeyBinding::new("cmd-1", super::pdf::ActualSize, Some("PdfReader")),
        KeyBinding::new("cmd-,", ShowSettings, None),
        KeyBinding::new("cmd-n", NewNote, None),
        KeyBinding::new("cmd-alt-k", InsertTemplate, None),
        KeyBinding::new("ctrl-cmd-n", NewFromTemplate, None),
        KeyBinding::new("cmd-shift-n", NewFolder, None),
        KeyBinding::new("cmd-alt-n", BlankNote, None),
        KeyBinding::new("cmd-o", OpenNote, None),
        KeyBinding::new("cmd-shift-o", OpenFolder, None),
        KeyBinding::new("cmd-alt-o", SwitchWorkspace, None),
        // Preserve the Command equivalents in the macOS menu (last binding wins).
        KeyBinding::new("ctrl-p", QuickOpen, None),
        KeyBinding::new("ctrl-shift-p", CommandMenu, None),
        KeyBinding::new("cmd-p", QuickOpen, None),
        KeyBinding::new("cmd-shift-p", CommandMenu, None),
        KeyBinding::new("cmd-shift-f", ToggleFocus, None),
        KeyBinding::new("f7", FocusTabs, None),
        KeyBinding::new("f8", FocusDividers, None),
        KeyBinding::new("cmd-shift-/", ShortcutHelp, None),
        KeyBinding::new("cmd-/", ShortcutHelp, None),
        KeyBinding::new("cmd-alt-e", ToggleExplorer, None),
        KeyBinding::new("ctrl-cmd-e", FocusExplorer, None),
        KeyBinding::new("cmd-alt-i", ToggleInspector, None),
        KeyBinding::new("ctrl-cmd-i", FocusInspector, None),
        KeyBinding::new("cmd-r", RefreshExplorer, None),
        KeyBinding::new("cmd-alt-t", ToggleTasks, None),
        KeyBinding::new("ctrl-cmd-t", NewTask, None),
        KeyBinding::new("cmd-s", SaveNote, None),
        KeyBinding::new("cmd-shift-s", SaveAs, None),
        KeyBinding::new("cmd-t", NewTab, None),
        KeyBinding::new("cmd-\\", OpenInNewPane, None),
        KeyBinding::new("cmd-alt-left", GoBack, None),
        KeyBinding::new("cmd-alt-right", GoForward, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("alt-cmd-shift-t", ReopenTab, None),
        KeyBinding::new("cmd-shift-t", ReopenTab, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-shift-+", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
        KeyBinding::new("cmd-w", CloseNote, None),
        KeyBinding::new("cmd-q", Quit, None),
    ]);
    keys
}
pub(super) fn install(cx: &mut App) {
    set_bindings(defaults(), cx);
}
fn set_bindings(keys: Vec<KeyBinding>, cx: &mut App) {
    // The standalone process owns this keymap. Rebuild the menu hints
    // together with the bindings so removed equivalents disappear on macOS.
    cx.clear_key_bindings();
    cx.bind_keys(keys);
    // Only the embedded template editor can confirm an edit with ⌘Return.
    // Keep this separate from customizable document and workspace bindings.
    cx.bind_keys([KeyBinding::new(
        "cmd-enter",
        ConfirmTemplateEdit,
        Some("TemplateEditor"),
    )]);
    use MenuItem as M;
    cx.set_menus([
        Menu::new("Obim Editor").items([
            M::action("Settings…", ShowSettings),
            M::separator(),
            M::action("Quit Obim Editor", Quit),
        ]),
        Menu::new("File").items([
            M::action("New Tab", NewTab),
            M::action("Open in New Pane", OpenInNewPane),
            M::action("New Note", NewNote),
            M::action("New Canvas", NewCanvas),
            M::submenu(Menu::new("Daily Notes").items([
                M::action("Open Today’s Note", OpenToday),
                M::action("Review Daily Notes…", ReviewDailyNotes),
                M::action("Previous Day", PreviousDay),
                M::action("Next Day", NextDay),
                M::action("Create Daily Note", CreateDay),
                M::separator(),
                M::action("Daily Notes Folder…", DailyFolder),
            ])),
            M::action("New Folder", NewFolder),
            M::action("New Task…", NewTask),
            M::action("Task Creation Folder…", TaskFolder),
            M::action("New Untitled Draft", BlankNote),
            M::action("New Note from Template…", NewFromTemplate),
            M::action("Open…", OpenNote),
            M::action("Open Folder…", OpenFolder),
            M::action("Switch Workspace…", SwitchWorkspace),
            M::action("Create Workspace Backup…", WorkspaceBackup),
            M::action("Obim MCP…", AgentAccess),
            M::action("Search Files…", QuickOpen),
            M::separator(),
            M::action("Save", SaveNote),
            M::action("Save As…", SaveAs),
            M::separator(),
            M::action("Recover Drafts", RecoverDrafts),
            M::action("Reopen Closed Tab", ReopenTab),
            M::action("Close Tab", CloseNote),
        ]),
        Menu::new("Edit").items([
            M::os_action("Undo", Undo, OsAction::Undo),
            M::os_action("Redo", Redo, OsAction::Redo),
            M::separator(),
            M::os_action("Cut", Cut, OsAction::Cut),
            M::os_action("Copy", Copy, OsAction::Copy),
            M::action("Copy Code Block", CopyCode),
            M::os_action("Paste", Paste, OsAction::Paste),
            M::action("Paste as Plain Text", PastePlain),
            M::action("Insert Template…", InsertTemplate),
            M::action("Extract Selection to Note…", ExtractSelection),
            M::os_action("Select All", SelectAll, OsAction::SelectAll),
            M::submenu(Menu::new("Selections").items([
                M::action("Select Next Occurrence", SelectNextMatch),
                M::action("Select All Occurrences", SelectAllMatches),
                M::separator(),
                M::action("Add Selection Above", AddAbove),
                M::action("Add Selection Below", AddBelow),
            ])),
            M::separator(),
            M::submenu(Menu::new("Lines").items([
                M::action("Select Line", SelectLine),
                M::action("Move Line Up", MoveLineUp),
                M::action("Move Line Down", MoveLineDown),
                M::action("Duplicate Line Up", CopyLineUp),
                M::action("Duplicate Line Down", CopyLineDown),
                M::action("Insert Blank Line Below", BlankLine),
                M::action("Delete Line", DeleteLine),
            ])),
            M::action("Find", Find),
            M::action("Find Next", FindNext),
            M::action("Find Previous", FindPrevious),
        ]),
        Menu::new("Format").items([
            M::action("Bold", Bold),
            M::action("Italic", Italic),
            M::action("Inline Code", InlineCode),
            M::action("Link", Link),
            M::separator(),
            M::submenu(Menu::new("Heading").items([
                M::action("Heading 1", H1),
                M::action("Heading 2", H2),
                M::action("Heading 3", H3),
                M::action("Heading 4", H4),
                M::action("Heading 5", H5),
                M::action("Heading 6", H6),
            ])),
            M::action("Numbered List", Numbered),
            M::action("Bullet List", Bullet),
            M::action("Task List", Task),
            M::action("Toggle Task", ToggleTask),
            M::action("Indent", Indent),
            M::action("Outdent", Outdent),
            M::separator(),
            M::action("Quote", Quote),
            M::action("Code Block", CodeBlock),
            M::action("Equation", Math),
            M::action("Image", Image),
            M::action("Divider", Divider),
        ]),
        Menu::new("Table").items([
            M::action("Insert Table", Table),
            M::separator(),
            M::submenu(Menu::new("Row").items([
                M::action("Add Row Above", RowAbove),
                M::action("Add Row Below", InsertRow),
                M::action("Move Row Up", RowUp),
                M::action("Move Row Down", RowDown),
                M::action("Duplicate Row", DuplicateRow),
                M::action("Clear Row", ClearRow),
                M::action("Delete Row", RemoveRow),
            ])),
            M::submenu(Menu::new("Column").items([
                M::action("Add Column Before", ColumnBefore),
                M::action("Add Column After", InsertColumn),
                M::action("Move Column Left", ColumnLeft),
                M::action("Move Column Right", ColumnRight),
                M::action("Duplicate Column", DuplicateColumn),
                M::action("Clear Column", ClearColumn),
                M::action("Delete Column", RemoveColumn),
            ])),
            M::action("Sort by Column (A–Z)", SortAscending),
            M::action("Sort by Column (Z–A)", SortDescending),
            M::separator(),
            M::action("Align Left", AlignLeft),
            M::action("Center", AlignCenter),
            M::action("Align Right", AlignRight),
            M::action("Default Alignment", AlignNone),
            M::separator(),
            M::action("Delete Table", RemoveTable),
        ]),
        Menu::new("View").items([
            M::action("Commands…", CommandMenu),
            M::separator(),
            M::action("Zoom In", ZoomIn),
            M::action("Zoom Out", ZoomOut),
            M::action("Reset Zoom", ZoomReset),
            M::separator(),
            M::action("Toggle Focus Mode", ToggleFocus),
            M::submenu(Menu::new("Focus Layout").items([
                M::action("Focus All Panes", FocusAllPanes),
                M::action("Focus Active Pane", FocusActivePane),
            ])),
            M::action("Toggle Shortcut Card", ShortcutHelp),
            M::action("Search All Shortcuts…", SearchShortcuts),
            M::separator(),
            M::action("Swap Sidebar Sides", SwapSidebars),
            M::action("Focus Tab Bar", FocusTabs),
            M::action("Resize Panes and Sidebars", FocusDividers),
            M::separator(),
            M::action("Go Back", GoBack),
            M::action("Go Forward", GoForward),
            M::separator(),
            M::action("Next Tab", NextTab),
            M::action("Previous Tab", PreviousTab),
            M::separator(),
            M::action("Toggle File Explorer", ToggleExplorer),
            M::action("Focus File Explorer", FocusExplorer),
            M::action("Refresh Files", RefreshExplorer),
            M::action("Toggle Note Inspector", ToggleInspector),
            M::action("Focus Note Inspector", FocusInspector),
            M::action("Show Backlinks", ShowBacklinks),
            M::action("Task Board", ToggleTasks),
            M::action("Calendar", OpenCalendar),
            M::separator(),
            M::action("Markdown", MarkdownMode),
            M::action("Plain Text", PlainTextMode),
            M::action("Toggle Markdown Source", Source),
            M::action("Toggle Read Only", ReadOnly),
            M::separator(),
            M::action("Focus Preview Controls", PreviewFocus),
            M::action("Show Options", PreviewMenu),
            M::action("Previous Heading", PreviousHeading),
            M::action("Next Heading", NextHeading),
            M::separator(),
            M::action("Use System Appearance", SystemAppearance),
            M::action("Light", LightAppearance),
            M::action("Dark", DarkAppearance),
        ]),
        Menu::new("Help").items([
            M::action("About Obim Editor", AboutNative),
            M::action("Toggle Shortcut Card", ShortcutHelp),
            M::action("Search All Shortcuts…", SearchShortcuts),
            M::action("Obim Guide", OpenGuide),
            M::action("Report a Problem…", ReportProblem),
        ]),
    ]);
}

// These actions belong to the comparison pane that has keyboard focus,
// including its own Find field. Everything else stops at the modal boundary.
pub(super) fn review_keys(mut pane: Div, editor: &Entity<PlainTextEditor>) -> Div {
    macro_rules! key {
        ($action:ident, $shortcut:literal) => {{
            let editor = editor.clone();
            pane = pane.on_action(move |_: &$action, w, cx| {
                if !editor.read(cx).context_menu_open(cx) {
                    editor.update(cx, |e, cx| e.menu_key($shortcut, w, cx));
                }
            });
        }};
    }
    key!(Copy, "cmd-c");
    key!(SelectAll, "cmd-a");
    key!(Find, "cmd-f");
    key!(FindNext, "cmd-g");
    key!(FindPrevious, "cmd-shift-g");
    pane
}

pub(super) fn command_keys(
    pane: Stateful<Div>,
    editor: &Entity<PlainTextEditor>,
    cx: &Context<AppView>,
) -> Stateful<Div> {
    let pane = text_field_keys(pane, editor);
    let field = editor.clone();
    let shortcuts = editor.clone();
    pane.on_action(cx.listener(|app, _: &ShowSettings, w, cx| app.show_settings(w, cx)))
        .on_action(cx.listener(|app, _: &CommandMenu, w, cx| app.show_commands(false, w, cx)))
        .on_action(cx.listener(|app, _: &SearchShortcuts, w, cx| app.search_shortcuts(w, cx)))
        .on_action(cx.listener(move |app, _: &ShortcutHelp, w, cx| {
            if !shortcuts.read(cx).context_menu_open(cx)
                && shortcuts.read(cx).input.marked().is_none()
            {
                app.toggle_shortcut_card(w, cx);
            }
        }))
        .on_action(cx.listener(move |app, _: &QuickOpen, w, cx| {
            if !field.read(cx).context_menu_open(cx) && field.read(cx).input.marked().is_none() {
                app.dismiss_commands(w, cx);
                app.quick_open(w, cx);
            }
        }))
}

pub(super) fn text_field_keys(
    mut pane: Stateful<Div>,
    editor: &Entity<PlainTextEditor>,
) -> Stateful<Div> {
    macro_rules! field_keys {
        ($($action:ident=>$shortcut:literal),+ $(,)?)=>{
            $(let field=editor.clone();
            pane=pane.on_action(move |_:&$action,w,cx|{
                if !field.read(cx).context_menu_open(cx){
                    field.update(cx,|e,cx|e.menu_key($shortcut,w,cx));
                }
            });)+
        }
    }
    field_keys! { Undo=>"cmd-z",Redo=>"cmd-shift-z",Cut=>"cmd-x",Copy=>"cmd-c",
    Paste=>"cmd-v",PastePlain=>"cmd-shift-v",SelectAll=>"cmd-a",PreviewMenu=>"shift-f10" }
    pane
}

pub(super) fn handlers(root: Div, cx: &Context<AppView>) -> Div {
    let mut root = key_handlers(root, cx)
        .on_action(|_: &ReleasedShortcut, _, _| {})
        .on_action(command(cx, |app, _: &ShowSettings, w, cx| {
            app.show_settings(w, cx)
        }))
        .on_action(command(cx, |_, _: &AboutNative, w, cx| {
            let _response = w.prompt(
                PromptLevel::Info,
                "Obim Editor",
                Some(concat!(
                    "Version ",
                    env!("CARGO_PKG_VERSION"),
                    "\nA native workspace for Markdown, PDFs and tasks."
                )),
                &["OK"],
                cx,
            );
        }))
        .on_action(command(cx, |_, _: &OpenGuide, _, cx| {
            cx.open_url("https://github.com/Coderbeep/obim#readme")
        }))
        .on_action(command(cx, |_, _: &ReportProblem, _, cx| {
            cx.open_url("https://github.com/Coderbeep/obim/issues")
        }))
        .on_action(command(cx, |app, _: &CalendarSettings, w, cx| {
            app.show_calendar_settings(w, cx)
        }))
        .on_action(command(cx, |app, _: &ReminderSettings, w, cx| {
            app.show_reminder_settings(w, cx)
        }))
        .on_action(command(cx, |app, _: &OpenCalendar, w, cx| {
            app.open_task_calendar(w, cx)
        }))
        .on_action(command(cx, |app, _: &OpenToday, w, cx| app.today(w, cx)))
        .on_action(command(cx, |app, _: &ReviewDailyNotes, w, cx| {
            app.review_days(w, cx)
        }))
        .on_action(command(cx, |app, _: &ExtractSelection, w, cx| {
            app.extract_selection(w, cx)
        }))
        .on_action(command(cx, |app, _: &AgentAccess, w, cx| {
            app.show_agent_settings(w, cx)
        }))
        .on_action(command(cx, |app, _: &WorkspaceBackup, w, cx| {
            app.backup_workspace(w, cx)
        }))
        .on_action(command(cx, |app, _: &DailyFolder, w, cx| {
            app.show_creation_settings(explorer::CreationFolder::Daily, w, cx)
        }))
        .on_action(command(cx, |app, _: &TaskFolder, w, cx| {
            app.show_creation_settings(explorer::CreationFolder::Task, w, cx)
        }))
        .on_action(command(cx, |app, _: &CreateDay, w, cx| {
            if !app.tasks.shown {
                app.create_daily_note(app.editor.entity_id(), w, cx)
            }
        }))
        .on_action(command(cx, |app, _: &UndoDay, w, cx| {
            app.undo_day_creation(w, cx)
        }))
        .on_action(command(cx, |app, _: &PreviousDay, w, cx| {
            if !app.tasks.shown {
                app.adjacent_day(app.editor.entity_id(), false, w, cx)
            }
        }))
        .on_action(command(cx, |app, _: &NextDay, w, cx| {
            if !app.tasks.shown {
                app.adjacent_day(app.editor.entity_id(), true, w, cx)
            }
        }))
        .on_action(command(cx, |app, _: &InsertTemplate, w, cx| {
            app.show_templates(false, w, cx)
        }))
        .on_action(command(cx, |app, _: &NewFromTemplate, w, cx| {
            app.show_templates(true, w, cx)
        }))
        .on_action(command(cx, |app, _: &NewNote, w, cx| {
            app.new_item(NewKind::Note, w, cx)
        }))
        .on_action(command(cx, |app, _: &NewCanvas, w, cx| {
            app.new_item(NewKind::Canvas, w, cx)
        }))
        .on_action(command(cx, |app, _: &NewFolder, w, cx| {
            app.new_item(NewKind::Folder, w, cx)
        }))
        .on_action(command(cx, |app, _: &BlankNote, w, cx| {
            app.transition(Next::Blank, w, cx)
        }))
        .on_action(command(cx, |app, _: &OpenNote, w, cx| {
            app.open(false, w, cx)
        }))
        .on_action(command(cx, |app, _: &SwitchWorkspace, w, cx| {
            app.choose_workspace(w, cx)
        }))
        .on_action(command(cx, |app, _: &OpenFolder, w, cx| {
            app.open(true, w, cx)
        }))
        .on_action(command(cx, |app, _: &CommandMenu, w, cx| {
            app.show_commands(false, w, cx)
        }))
        .on_action(command(cx, |app, _: &ShortcutHelp, w, cx| {
            app.toggle_shortcut_card(w, cx)
        }))
        .on_action(command(cx, |app, _: &SearchShortcuts, w, cx| {
            app.search_shortcuts(w, cx)
        }))
        .on_action(command(cx, |app, _: &ZoomIn, w, cx| {
            app.zoom_command(ZoomChange::In, w, cx)
        }))
        .on_action(command(cx, |app, _: &ZoomOut, w, cx| {
            app.zoom_command(ZoomChange::Out, w, cx)
        }))
        .on_action(command(cx, |app, _: &ZoomReset, w, cx| {
            app.zoom_command(ZoomChange::Reset, w, cx)
        }))
        .on_action(command(cx, |app, _: &ToggleFocus, w, cx| {
            app.toggle_focus(w, cx)
        }))
        .on_action(command(cx, |app, _: &FocusAllPanes, w, cx| {
            app.set_focus_layout(chrome::Layout::AllPanes, w, cx)
        }))
        .on_action(command(cx, |app, _: &FocusActivePane, w, cx| {
            app.set_focus_layout(chrome::Layout::ActivePane, w, cx)
        }))
        .on_action(command(cx, |app, _: &FocusTabs, w, cx| {
            app.focus_tabs(w, cx)
        }))
        .on_action(command(cx, |app, _: &FocusDividers, w, cx| {
            app.focus_divider(false, w, cx)
        }))
        .on_action(command(cx, |app, _: &QuickOpen, w, cx| {
            app.quick_open(w, cx)
        }))
        .on_action(command(cx, |app, _: &SwapSidebars, w, cx| {
            app.swap_sidebars(w, cx)
        }))
        .on_action(command(cx, |app, _: &ToggleExplorer, w, cx| {
            app.toggle_explorer(w, cx)
        }))
        .on_action(command(cx, |app, _: &ToggleInspector, w, cx| {
            app.toggle_inspector(false, w, cx)
        }))
        .on_action(command(cx, |app, _: &FocusInspector, w, cx| {
            app.toggle_inspector(true, w, cx)
        }))
        .on_action(command(cx, |app, _: &ShowBacklinks, w, cx| {
            app.show_backlinks(w, cx)
        }))
        .on_action(command(cx, |app, _: &FocusExplorer, w, cx| {
            app.focus_files(w, cx)
        }))
        .on_action(command(cx, |app, _: &RefreshExplorer, w, cx| {
            app.refresh_files(w, cx)
        }))
        .on_action(command(cx, |app, _: &ToggleTasks, w, cx| {
            app.toggle_tasks(w, cx)
        }))
        .on_action(command(cx, |app, _: &NewTask, w, cx| app.new_task(w, cx)))
        .on_action(command(cx, |app, _: &SaveNote, w, cx| {
            app.save(false, None, w, cx)
        }))
        .on_action(command(cx, |app, _: &SaveAs, w, cx| {
            app.save(true, None, w, cx)
        }))
        .on_action(command(cx, |app, _: &SystemAppearance, w, cx| {
            app.save_appearance(None, w, cx)
        }))
        .on_action(command(cx, |app, _: &LightAppearance, w, cx| {
            app.save_appearance(Some(false), w, cx)
        }))
        .on_action(command(cx, |app, _: &DarkAppearance, w, cx| {
            app.save_appearance(Some(true), w, cx)
        }))
        .on_action(command(cx, |app, _: &MarkdownMode, _, cx| {
            if !app.file.is_text() || app.file.is_canvas() {
                return;
            }
            app.editor
                .update(cx, |e, cx| e.set_mode(EditorMode::Markdown, cx))
        }))
        .on_action(command(cx, |app, _: &PlainTextMode, _, cx| {
            if !app.file.is_text() {
                return;
            }
            app.editor
                .update(cx, |e, cx| e.set_mode(EditorMode::PlainText, cx))
        }))
        .on_action(command(cx, |app, _: &NewTab, w, cx| app.new_tab(w, cx)))
        .on_action(command(cx, |app, _: &OpenInNewPane, w, cx| {
            app.open_in_new_pane(app.editor.entity_id(), w, cx)
        }))
        .on_action(command(cx, |app, _: &GoBack, w, cx| {
            app.navigate(tabs::Direction::Back, w, cx)
        }))
        .on_action(command(cx, |app, _: &GoForward, w, cx| {
            app.navigate(tabs::Direction::Forward, w, cx)
        }))
        .on_action(command(cx, |app, _: &NextTab, w, cx| {
            app.cycle_tab(false, w, cx)
        }))
        .on_action(command(cx, |app, _: &PreviousTab, w, cx| {
            app.cycle_tab(true, w, cx)
        }))
        .on_action(command(cx, |app, _: &RecoverDrafts, w, cx| {
            app.recover_drafts(w, cx)
        }))
        .on_action(command(cx, |app, _: &ReopenTab, w, cx| {
            app.reopen_tab(w, cx)
        }))
        .on_action(command(cx, |app, _: &Quit, w, cx| {
            app.close_many(None, Vec::new(), w, cx)
        }))
        .on_action(command(cx, |app, _: &CloseNote, w, cx| {
            app.close_active_tab(w, cx)
        }));
    macro_rules! grid{
        ($($action:ident=>$command:expr),+ $(,)?)=>{
            $(root=root.on_action(command(cx, |app,_:&$action,w,cx|{
                if app.tasks.shown || app.tasks.editing() || !app.file.is_text() || app.file.is_canvas() || app.inspector.focus.is_focused(w) || app.explorer.focus.is_focused(w) || app.explorer.name_field().is_some() { return; }
                app.editor.update(cx,|editor,cx|{
                    if !editor.is_source_mode(){
                        editor.focus(w,cx);
                        editor.markdown_command($command,cx);
                    }
                });
            }));)*
        }
    }
    grid! {
        InsertRow=>Command::AddRow,InsertColumn=>Command::AddColumn,
        RowAbove=>Command::AddRowAbove, RowUp=>Command::MoveRowUp, RowDown=>Command::MoveRowDown,
        DuplicateRow=>Command::DuplicateRow, ClearRow=>Command::ClearRow,
        ColumnBefore=>Command::AddColumnBefore, ColumnLeft=>Command::MoveColumnLeft, ColumnRight=>Command::MoveColumnRight,
        DuplicateColumn=>Command::DuplicateColumn, ClearColumn=>Command::ClearColumn,
        SortAscending=>PlainTextEditor::table_sort(false), SortDescending=>PlainTextEditor::table_sort(true),
        RemoveRow=>Command::DeleteRow,RemoveColumn=>Command::DeleteColumn,
        RemoveTable=>Command::DeleteTable,
        AlignLeft=>Command::Align(Alignment::Left),AlignRight=>Command::Align(Alignment::Right),
        AlignCenter=>Command::Align(Alignment::Center),AlignNone=>Command::Align(Alignment::None),
    }
    root
}
