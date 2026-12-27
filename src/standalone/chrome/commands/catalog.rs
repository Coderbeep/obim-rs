use super::*;
use menus::*;

impl Run {
    /// PDF zoom and reading notes use configurable workspace shortcuts.
    /// Keep a checked reader target at dispatch.
    pub(super) fn menu_action(self) -> Option<Box<dyn Action>> {
        match self {
            Self::Menu(action) => Some(action()),
            Self::Pdf(_, action) => action
                .workspace_binding()
                .map(|binding| binding.boxed_clone()),
            _ => None,
        }
    }
}

pub(super) fn catalog(
    app: &AppView,
    target: Option<&NoteTarget>,
    help: bool,
    w: &Window,
    cx: &App,
) -> Vec<Entry> {
    let tab = !app.tasks.shown;
    let note = tab && app.file.is_text();
    let board = tab && app.file.is_canvas() && app.canvas_counts(cx).is_some();
    let editor = app.editor.read(cx);
    let writable = note && !editor.input.session.is_read_only();
    let structured = note && !app.file.is_canvas() && editor.mode() != EditorMode::PlainText;
    let markdown = structured && writable;
    let mut list = Vec::new();
    let active = if target.is_some() {
        app.command_file_name()
    } else {
        "Open a file in this workspace".to_owned()
    };
    let id = app.editor.entity_id();
    macro_rules! action {
        ($name:ident,$label:expr,$group:expr,$details:expr,$tags:expr,$enabled:expr) => {
            list.push(Entry::new(
                $label,
                $group,
                $details,
                $tags,
                String::new(),
                $enabled,
                Run::Menu(|| Box::new($name)),
            ))
        };
    }
    macro_rules! note_action {
        ($command:expr,$name:expr,$tags:expr) => {
            list.push(Entry::new(
                $name,
                "Files",
                &active,
                $tags,
                if $command == NoteAction::Rename {
                    "F2".into()
                } else {
                    String::new()
                },
                target.is_some_and(|target| {
                    $command != NoteAction::Rename || app.can_rename_target(target, cx)
                }),
                Run::File($command),
            ))
        };
    }
    action!(
        QuickOpen,
        "Search files",
        "Workspace",
        "Search file names, paths, and note contents",
        "find|open|quick open",
        true
    );
    if help {
        action!(
            CommandMenu,
            "Show commands",
            "Workspace",
            "Find and run commands",
            "palette|command menu|command center",
            true
        );
    }
    action!(
        ShortcutHelp,
        "Show keyboard shortcuts",
        "Workspace",
        "Toggle the floating shortcut card while you work",
        "keys|commands|help|hotkeys|shortcut card",
        true
    );
    if !help {
        action!(
            SearchShortcuts,
            "Search all shortcuts",
            "Workspace",
            "Look up keyboard shortcuts and edit bindings",
            "keys|commands|help|hotkeys",
            true
        );
    }
    action!(
        ShowSettings,
        "Open settings",
        "Workspace",
        "Set appearance, zoom, sidebars, focus layout and keyboard shortcuts",
        "preferences|configure|options|theme|zoom|keys|bindings|hotkeys",
        true
    );
    action!(
        ToggleFocus,
        if app.chrome.focused() {
            "Exit focus mode"
        } else {
            "Enter focus mode"
        },
        "Workspace",
        if app.chrome.focused() {
            "Restore your workspace layout"
        } else {
            "Hide distractions around the current pane"
        },
        "distraction free|zen|writing",
        true
    );
    action!(
        FocusAllPanes,
        "Focus all panes",
        "Workspace",
        "Keep tabs and split panes visible",
        "focus mode|layout",
        true
    );
    action!(
        FocusActivePane,
        "Focus active pane",
        "Workspace",
        "Show only the active pane",
        "focus mode|layout|single",
        true
    );
    if !tab || app.file.pdf.is_none() {
        action!(
            ZoomIn,
            "Zoom in",
            "Workspace",
            "Enlarge the interface, or the PDF when focused.",
            "zoom|scale|larger|bigger|magnify",
            true
        );
        action!(
            ZoomOut,
            "Zoom out",
            "Workspace",
            "Reduce the interface, or the PDF when focused.",
            "zoom|scale|smaller|magnify",
            true
        );
        action!(
            ZoomReset,
            "Reset zoom",
            "Workspace",
            "Restore the interface or focused PDF to actual size.",
            "zoom|scale|actual size|default|100%",
            true
        );
    }
    action!(
        SwapSidebars,
        "Swap sidebar sides",
        "Workspace",
        if app.explorer.right {
            "Move Files to the left and the inspector to the right"
        } else {
            "Move Files to the right and the inspector to the left"
        },
        "mirror|layout|placement|sidebar|position",
        true
    );
    action!(
        FocusTabs,
        "Focus tab bar",
        "Workspace",
        "Switch tabs with the arrow keys",
        "navigate|tabs|keyboard",
        !app.chrome.single()
    );
    action!(
        FocusDividers,
        "Resize panes and sidebars",
        "Workspace",
        "Adjust dividers with the keyboard",
        "split|size|width",
        !app.separators(w).is_empty()
    );
    action!(
        SwitchWorkspace,
        "Switch workspace",
        "Workspace",
        "Restore another folder’s tabs and drafts",
        "project|open workspace",
        true
    );
    action!(
        NewFolder,
        "New folder",
        "Files",
        "Create a folder",
        "directory",
        true
    );
    action!(
        OpenInNewPane,
        "Open in new pane",
        "Files",
        &app.command_file_name(),
        "split|side by side|column",
        tab && app.tabs.can_split()
    );
    note_action!(NoteAction::Duplicate, "Duplicate", "copy|clone|make a copy");
    note_action!(
        NoteAction::Move,
        "Move to folder",
        "organize|directory|relocate"
    );
    note_action!(
        NoteAction::Rename,
        "Rename",
        "edit|title|name|active file|current file"
    );
    if target.is_some_and(|t| t.pdf) {
        note_action!(
            NoteAction::AddPdfNote,
            "Add note to PDF",
            "companion|annotate"
        );
    }
    let marked = target.is_some_and(|t| t.bookmarked);
    note_action!(
        NoteAction::Bookmark(!marked),
        if marked {
            "Remove bookmark"
        } else {
            "Add bookmark"
        },
        "pin|favorite|shortcut|clear bookmark|active file"
    );
    note_action!(
        NoteAction::Reveal,
        "Reveal in Files",
        "explorer|show|locate"
    );
    note_action!(
        NoteAction::Finder,
        "Show in file manager",
        "finder|explorer|reveal|system|locate|active file"
    );
    note_action!(
        NoteAction::Relative,
        "Copy relative path",
        "clipboard|location"
    );
    note_action!(
        NoteAction::Absolute,
        "Copy absolute path",
        "clipboard|location|full path"
    );
    note_action!(
        NoteAction::Trash,
        "Move to Trash",
        "delete|remove|bin|active file"
    );
    action!(
        NewCanvas,
        "New canvas",
        "Files",
        "Create a .canvas whiteboard in the workspace",
        "board|diagram|create|json canvas",
        true
    );
    action!(
        NewNote,
        "New note",
        "Files",
        "Create a Markdown note",
        "new file|document|create|notes",
        true
    );

    action!(
        NewFromTemplate,
        "New note from template",
        "Notes",
        if app.explorer.root().is_some() {
            "Preview a Knap template and create a note"
        } else {
            "Open a workspace folder to create a note"
        },
        "knap|template|starter|meeting|journal|json|snippet",
        app.can_create_template_note(cx)
    );
    action!(
        InsertTemplate,
        "Insert template",
        "Markdown",
        if app.can_insert_template(cx) {
            "Use Knap at the cursor or replace selected text"
        } else {
            "Place a single selection in an editable Markdown note"
        },
        "knap|template|snippet|selection|meeting|journal",
        app.can_insert_template(cx)
    );
    action!(
        ExtractSelection,
        "Extract selection to note",
        "Markdown",
        if app.can_offer_extraction(w, cx) {
            "Create a note beside this one and leave a link"
        } else {
            "Select text in a saved workspace note"
        },
        "split|move|promote|linked note|selection|fragment",
        app.can_offer_extraction(w, cx)
    );
    action!(
        ReviewDailyNotes,
        "Review daily notes",
        "Daily notes",
        "Search the previous seven days or choose a longer period",
        "weekly review|journal|last week|recent days|daily notes|reflect",
        tab && app.explorer.root().is_some() && app.can_change_tab(cx)
    );
    action!(
        OpenToday,
        "Open today's note",
        "Daily notes",
        "Open today's daily note",
        "today|journal|diary|notes",
        true
    );
    action!(
        CalendarSettings,
        "Apple Calendar settings",
        "Integrations",
        "Choose calendars, event visibility and editing permissions",
        "apple|events|preferences|account|ical",
        true
    );
    action!(
        ReminderSettings,
        "Apple Reminders settings",
        "Integrations",
        "Manage a linked list, note sharing and two-way sync",
        "apple|reminders|account|list|sections|connect",
        app.explorer.folder.is_some()
    );
    action!(
        AgentAccess,
        "Manage agent access",
        "Obim MCP",
        "Choose permissions, connect an MCP client or revoke access",
        "model context protocol|codex|token|integrations|agent task access|notes|reminders",
        app.explorer.folder.is_some()
    );
    action!(
        WorkspaceBackup,
        "Create workspace backup",
        "Workspace",
        "Save changes and copy workspace files to a new folder",
        "export|snapshot|back up|archive",
        app.explorer.folder.is_some()
    );
    action!(
        TaskFolder,
        "Task creation folder",
        "Task Board",
        "Choose where new task notes are saved",
        "location|directory|workspace",
        app.explorer.folder.is_some()
    );
    action!(
        DailyFolder,
        "Daily notes folder",
        "Daily notes",
        "Choose a folder for this workspace",
        "directory|journal",
        app.explorer.folder.is_some()
    );
    if tab && app.daily_date(id).is_some() {
        action!(
            PreviousDay,
            "Previous day",
            "Daily notes",
            "Go to the previous day in this tab",
            "yesterday",
            true
        );
        action!(
            NextDay,
            "Next day",
            "Daily notes",
            "Go to the next day in this tab",
            "tomorrow",
            true
        );
        if !note {
            action!(
                CreateDay,
                "Create daily note",
                "Daily notes",
                "Create a Markdown note for this day",
                "journal",
                true
            );
        } else if !help && app.undoable_day(cx).is_some() {
            action!(
                UndoDay,
                "Undo daily note creation",
                "Daily notes",
                &active,
                "trash|created|remove",
                true
            );
        }
    }

    if !help {
        let export = app.can_export_note();
        let export_name = app.command_file_name();
        list.push(Entry::new(
            "Export as PDF",
            "Notes",
            if export {
                &export_name
            } else {
                "Open a Markdown note to use this action"
            },
            "pdf|print|save|document|current note",
            String::new(),
            export,
            Run::Export,
        ));
        let workspace = app.explorer.root().is_some();
        let importing = app.importing_article();
        list.push(Entry::new(
            "Import article",
            "Files",
            if importing {
                "Importing article…"
            } else if workspace {
                "Copy PDFs from your computer or download by DOI or arXiv link"
            } else {
                "Open a workspace folder to import an article"
            },
            "research|sources|paper|doi|arxiv|pdf|local",
            String::new(),
            workspace && !importing,
            Run::Article,
        ));
        if let Some(entry) = app
            .chrome
            .articles
            .last()
            .and_then(article::Notice::open_entry)
        {
            list.push(entry);
        }
    }

    macro_rules! insert {
        ($($name:ident => $label:expr, $tags:expr);+ $(;)?) => {
            $(action!($name, $label, "Markdown", "Insert into the current note", $tags, markdown);)+
        }
    }
    insert! {
        H1 => "Insert Heading 1", "h1|title";
        H2 => "Insert Heading 2", "h2|title";
        H3 => "Insert Heading 3", "h3|title";
        H4 => "Insert Heading 4", "h4|title";
        H5 => "Insert Heading 5", "h5|title";
        H6 => "Insert Heading 6", "h6|title";
        Table => "Insert Table", "grid|rows|columns";
        Image => "Insert Image", "photo|picture|media";
        Link => "Insert Link", "url|hyperlink";
        Bullet => "Insert Bullet List", "unordered|bullets";
        Numbered => "Insert Numbered List", "ordered|numbers";
        Task => "Insert Task List", "checklist|checkbox|todo";
        Quote => "Insert Quote", "blockquote|citation";
        CodeBlock => "Insert Code Block", "fence|snippet|preformatted";
        Divider => "Insert Divider", "horizontal rule|separator|line";
        Math => "Insert Equation", "math|latex|formula";
    }
    action!(
        OpenCalendar,
        "Show Calendar",
        "Tasks",
        "Browse due dates and daily notes in the inspector",
        "month|day|schedule|agenda",
        true
    );
    action!(
        NewTask,
        "New task",
        "Tasks",
        "Capture a task in Inbox or choose a project",
        "task board|kanban|todo|inbox|capture",
        true
    );
    action!(
        ToggleTasks,
        if tab {
            "Open Task Board"
        } else {
            "Return to note"
        },
        "Tasks",
        "Switch between tasks and notes",
        "kanban|board|todo|show task board",
        true
    );

    macro_rules! group {
        ($group:expr, $enabled:expr, $($name:ident => $label:expr),+ $(,)?) => {
            $(action!($name, $label, $group, "", "", $enabled);)+
        }
    }
    group!(
        "Workspace", true,
        OpenFolder => "Open folder",
        OpenNote => "Open file",
        BlankNote => "New untitled draft",
        ToggleExplorer => "Toggle Files sidebar",
        FocusExplorer => "Focus Files",
        RefreshExplorer => "Refresh files",
        NewTab => "New tab",
        RecoverDrafts => "Recover drafts",
        CloseNote => "Close tab",
    );
    group!(
        "Workspace", app.tabs.board || !app.tabs.parked.is_empty(),
        NextTab => "Next tab",
        PreviousTab => "Previous tab",
    );
    group!("Workspace", app.can_reopen_tab(), ReopenTab => "Reopen closed tab");
    group!(
        "Workspace", true,
        ToggleInspector => "Toggle note inspector",
        FocusInspector => "Focus note inspector",
    );
    group!(
        "Workspace", note,
        SaveNote => "Save",
        SaveAs => "Save as",
    );
    action!(
        ShowBacklinks,
        "Show backlinks",
        "Navigation",
        if app.can_show_backlinks() {
            "Find passages that link to this note"
        } else {
            "Open a saved Markdown note in this workspace"
        },
        "incoming|mentions|links|references|inspector",
        app.can_show_backlinks()
    );
    action!(
        GoBack,
        "Go back",
        "Navigation",
        "Previous location in this tab",
        "history",
        tab && app.tabs.destination(id, tabs::Direction::Back).is_some()
    );
    action!(
        GoForward,
        "Go forward",
        "Navigation",
        "Next location in this tab",
        "history",
        tab && app.tabs.destination(id, tabs::Direction::Forward).is_some()
    );
    group!(
        "Appearance", true,
        SystemAppearance => "Use system appearance",
        LightAppearance => "Light appearance",
        DarkAppearance => "Dark appearance",
    );
    if app.tasks.shown {
        action!(
            Find,
            "Find tasks",
            "Tasks",
            "Search the Task Board",
            "filter|search tasks",
            app.explorer.folder.is_some()
        );
    } else if let Some(file) = &app.file.pdf {
        group!("PDF", app.pdf_action_enabled(pdf::Action::Search), Find => "Find in PDF");
        group!(
            "PDF", app.pdf_action_enabled(pdf::Action::Result(true)),
            FindNext => "Find next",
            FindPrevious => "Find previous",
        );
        group!(
            "PDF", app.pdf_action_enabled(pdf::Action::SelectPage(file.position.page)),
            SelectAll => "Select page text",
        );
        group!("PDF", app.pdf_action_enabled(pdf::Action::Copy), Copy => "Copy selected text");
        app.pdf_commands(|label, key, action, enabled| {
            let run = Run::Pdf(file.source.stamp, action);
            let reset =
                matches!(action, pdf::Action::Fit(zoom) if zoom == pdf::Position::default().zoom);
            list.push(Entry::new(
                label,
                "PDF",
                "",
                if reset { "reset zoom" } else { "" },
                key.into(),
                enabled,
                run,
            ));
        });
    } else {
        group!(
            "Editor", note,
            Find => "Find",
            FindNext => "Find next",
            FindPrevious => "Find previous",
            SelectAll => "Select all",
            Copy => "Copy",
        );
    }
    if board {
        group!("Canvas", writable,
            SelectNextMatch => "Duplicate selection",
            Indent => "Bring to front",
            Outdent => "Send to back",
        );
        group!("Canvas", true, BlankLine => "Open or edit selection");
    } else {
        group!("Editor", note,
            SelectNextMatch => "Select next match",
            SelectAllMatches => "Select all matches",
            AddAbove => "Add selection above",
            AddBelow => "Add selection below",
            SelectLine => "Select line",
        );
    }
    group!(
        "Editor", note,
        ReadOnly => "Toggle read only",
        PreviewMenu => "Show options",
    );
    if tab && app.file.is_canvas() {
        group!("Canvas",true,Source => "Toggle JSON source");
    } else {
        group!(
            "Editor", structured,
            CopyCode => "Copy code block",
            PreviousHeading => "Previous heading",
            NextHeading => "Next heading",
            Source => "Toggle Markdown source",
        );
    }
    group!("Editor", note && !app.file.is_canvas() && editor.mode() != EditorMode::Markdown, MarkdownMode => "Use Markdown");
    group!("Editor", structured, PlainTextMode => "Use plain text");
    group!("Editor", note && !editor.is_source_mode(), PreviewFocus => "Focus preview controls");
    group!("Editor", note && editor.input.session.can_undo(), Undo => "Undo");
    group!("Editor", note && editor.input.session.can_redo(), Redo => "Redo");
    group!(
        "Editor", writable,
        Cut => "Cut",
        Paste => "Paste",
        PastePlain => "Paste as plain text",
    );
    if !board {
        group!(
            "Editor", writable,
            DeleteLine => "Delete line",
            MoveLineUp => "Move line up",
            MoveLineDown => "Move line down",
            CopyLineUp => "Copy line up",
            CopyLineDown => "Copy line down",
            Indent => "Indent",
            Outdent => "Outdent",
            BlankLine => "Insert blank line",
        );
    }
    group!(
        "Markdown", markdown,
        Bold => "Bold",
        Italic => "Italic",
        InlineCode => "Inline code",
        ToggleTask => "Toggle task",
    );
    if !help {
        action!(
            CommandMenu,
            "Edit Commands shortcut",
            "Workspace",
            "Change the keys that open Commands",
            "palette|command menu|command center|show commands",
            true
        );
    }
    // Use the same menu actions and boundaries as the rendered cell's
    // row/column controls. No table commands apply to raw source text.
    if note
        && !help
        && let Some((table, row, col)) = editor.active_table_cell()
    {
        let width = table.alignments.len();
        group!(
            "Table", writable,
            RowAbove => "Add row above",
            InsertRow => "Add row below",
            DuplicateRow => "Duplicate row",
            ClearRow => "Clear row",
            ColumnBefore => "Add column before",
            InsertColumn => "Add column after",
            DuplicateColumn => "Duplicate column",
            ClearColumn => "Clear column",
            AlignLeft => "Align left",
            AlignCenter => "Align center",
            AlignRight => "Align right",
            AlignNone => "Default alignment",
            RemoveTable => "Delete table",
        );
        group!("Table", writable && table.next_row(row, true).is_some(), RowUp => "Move row up");
        group!("Table", writable && table.next_row(row, false).is_some(), RowDown => "Move row down");
        group!("Table", writable && col > 0, ColumnLeft => "Move column left");
        group!("Table", writable && col + 1 < width, ColumnRight => "Move column right");
        group!("Table", writable && table.lines.len() > 2, RemoveRow => "Delete row");
        group!("Table", writable && width > 1, RemoveColumn => "Delete column");
        group!(
            "Table", writable && table.lines.len() > 3,
            SortAscending => "Sort column ascending",
            SortDescending => "Sort column descending",
        );
    }
    for entry in &mut list {
        if help {
            entry.detail = entry.group.to_owned();
        }
        if let Some(action) = entry.run.menu_action() {
            // GPUI excludes shadowed bindings and gives the last one precedence.
            // Use this same effective list for hints, search and shortcut help.
            let keys: Vec<_> = w
                .bindings_for_action(&*action)
                .iter()
                .rev()
                .filter_map(|binding| match binding.keystrokes() {
                    [key] => Some(key.unparse(OperatingSystem::Mac)),
                    _ => None,
                })
                .collect();
            if let Some(first) = keys.first() {
                entry.shortcut = bindings::display(first);
            }
            if help && keys.len() > 1 {
                entry.detail = keys
                    .iter()
                    .map(|key| bindings::display(key))
                    .collect::<Vec<_>>()
                    .join(" or ");
                entry.shortcut.push_str(&format!("  +{}", keys.len() - 1));
            }
            entry.set_shortcuts(keys);
        }
    }
    if help {
        // Removing the last binding must leave an editable row to reassign it.
        for entry in &mut list {
            if entry.shortcut.is_empty() && entry.run.shortcut_index().is_some() {
                entry.shortcut = "Unassigned".into();
                entry.fields.push("unassigned".into());
            }
        }
        list.retain(|entry| !entry.shortcut.is_empty());
    }
    list
}
