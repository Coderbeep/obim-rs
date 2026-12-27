# Context menus

Right-click or Control-click a target. Press **⇧F10** for the selected task, file or editor selection. An **…** button opens the same commands just below the button.

| Where | What the menu offers |
| --- | --- |
| Task Board | Open, pin, complete, reopen or cancel a task. **Edit task** replaces the card. Choose **Add blocker** for a reason, a URL or **Link task**. A full HTTP or HTTPS URL enables **Open blocker link**. **Blocked by** and **Blocks** let you [follow task links](tasks.md#link-tasks). Press **Esc** to return from a project visit. **Add subtask** stays ready after each save. Drafts reopens a paused edit or creation. Move between projects and stages. Repair invalid metadata when possible. Moving a note to Trash requires confirmation. |
| Location row | Click a parent folder to reveal it, or right-click it for folder actions. Click the Markdown title or press F2 to rename. The **…** menu targets the displayed file. Right-click any tab for the same commands on that file. Copy offers the item, absolute path and relative path. Eligible Markdown notes offer **Export as PDF**. PDFs can open in the default app. |
| Workspace switcher | Click the folder name above Files to choose a recent workspace, switch to another folder or open a folder with the current tabs. Removing a recent entry only changes the list. |
| Note Details | Click or right-click a field icon, or press **⇧F10** on a selected row. **Field type** opens type choices. In a narrow pane, use Back to return to the menu. **Delete field** stays on the first menu. |
| Settings search | Type to find settings and shortcuts across sections. Use ↑, ↓ and Return or click a control. **⌘F** selects the query. Clearing the search restores the selected page and its local filter. |
| Keyboard shortcuts | Search by command, group, description or key. Click a key to change it, **+** to add or **×** to remove. Escape or Tab cancels recording. **Reset all to defaults** covers every command. **Quick reference** opens the shortcut card. |
| [Daily notes](editor.md#review-past-daily-notes) | Choose **Open Today’s Note** or **Review Daily Notes…** from File → Daily Notes or Commands. |
| [Note properties](editor.md#note-properties) | Choose **Find notes** from a field’s menu or click the magnifier in the inspector. Use **⌥Return** on a selected header or inspector row, or in the menu. **Tab** changes the filter in Quick Open. |
| [Links](editor.md#note-inspector) | **View → Show Backlinks** and Commands open incoming mentions. Switch directions with **B** in Links. Use **/** to filter backlinks, **Tab** for the list and **Escape** to clear the filter. **Return** visits the source and **⌥Return** opens another tab. |
| Creation folders | Open Daily notes or New tasks in Settings → Workspace. The corresponding File menu actions and Commands use the same search. Type words from the path or PDF title. Select a folder with ↑ or ↓ and press Return. Escape cancels. |
| Calendar choices | Calendar settings opens Settings → Integrations. Visible calendars and the default destination open beside their buttons. Multiple calendars can be visible. Only a writable calendar can be the destination. |
| Workspace tabs | Right-click a title for **Close tab** followed by the available file actions. Click the pane’s All tabs chevron to select a note, create a tab, reopen a closed file or Task Board, open a second view, split the selected tab or move it to a neighboring pane. At compact widths the same menu exposes displaced controls. With the strip focused, **⇧F10** opens All tabs. **Open in new tab** in Files creates another view of the same draft, even in the current pane. Closing the last view of a modified note asks what to do with its changes. |
| Calendar events | Right-click an event or press **⇧F10** in the active Calendar widget. Select an event to open or request deletion. View-only events keep Delete disabled. In the editor, More event actions opens next to the title. **Delete event…** asks for confirmation in the card. The day menu offers **New task** even when **+ Event** is visible. Event actions recheck the selected day, occurrence and calendar. Review unfinished event saves from the same menu or press **R** on an uncertain creation. |
| Project tabs and board toolbar | Change a project’s color or visibility, manage projects, sort, filter or recall a saved filter. |
| Files, Recent and Bookmarks | Open a file here, in a new tab or in a new pane. A folder offers New note, New folder and New canvas. PDFs offer Add note. Copy takes items or paths in the selected tree order. Bookmark actions count only the files they change. Rename and Move precede bookmarks and Show in Finder. Trash stays separate at the bottom. |
| PDF pages | Copy selected text when permitted, select the page text, copy a workspace page reference or search within the PDF. Select a passage or click a highlight to [copy its link or annotate it](editor.md#passages-and-highlights). For [quotations and reading notes](editor.md#write-from-a-passage), use **Copy quote with reference** (⇧⌘C) and **New reading note…** (⌃⌘N) in Commands. **Toggle highlights** opens highlights and citing notes. View settings offer zoom, fit and spread modes. Reader commands share the view options. Both routes check the tab and file version before acting. |
| Markdown | Edit and format a selection. In a saved workspace note, [Extract selection to note…](editor.md#extract-a-linked-note) replaces a body passage with a link. The action is also in Edit and Commands. In Extract, **⌥Return** also opens the note. Links, images, code blocks and tables offer commands for the target under the pointer. |
| [Canvas](canvas.md) | Add text, files, links and groups at the pointer. Right-click a card to edit, open, duplicate, arrange, color or remove it. Select a connection to edit its label or change its direction. **Edit JSON source** opens the underlying document. |
| Source, plain text, Find, draft filenames and task fields | Edit text using the field’s own selection and Undo history. Read-only text still supports copying. |

Press **⇧⌘P** or **⌃⇧P** for searchable Commands or **⇧⌘/** for Keyboard Shortcuts. Both are available from the View menu. In Commands, headings organize the empty list. A query shows ranked matches, and the Move picker can return to that query. Use **Obim Editor → Settings…** (⌘,) to [change shortcuts](editor.md#settings-and-shortcuts). The [binding manager](../src/standalone/menus/bindings.rs) checks the entire map for conflicts before saving it. The standalone host refreshes native key equivalents, context menu hints and editor routing together. **File → Daily Notes** contains **Open Today’s Note**, date navigation and explicit creation. **File → Switch Workspace…** restores a separate workspace.

The macOS **View** menu offers [**Go Back** and **Go Forward**](editor.md#back-and-forward) in the focused note tab. **Refresh Files** checks open notes as well as Files. **⌘S** on conflicting edits opens [Review](editor.md#external-changes). While the comparison is open, Copy, Select All and Find act on the focused comparison pane. Tab cycles through the panes and decisions, and Escape returns to the note.

The macOS **File** menu also offers **Open in New Pane** (**⌘\\**) and [**Recover Drafts**](editor.md#draft-recovery).

**↑** and **↓** wrap through available commands. **Home** and **End** jump to the first and last. Hover or press **→** to open a submenu. Press **Return** or **Space** to choose. **←** and **Escape** return one level. At the top, **Escape** dismisses the menu. **Tab** closes the whole menu. A click outside dismisses it without activating the control beneath it. Right-clicking another target opens its menu immediately.

The formatting submenu follows its parent row when you scroll. Panels fit their labels, shortcut keys and icons. In a narrow window they can change sides or overlap. Use **←** to move back without choosing a command.

Keyboard hints show how to run a command when the menu is closed. In link and image suggestions, type to filter, use **↑** and **↓** to move, and press **Tab** or **Return** to insert. **Home** and **End** stay with the text field.

## Add a menu to a GPUI view

[ContextMenu](../src/ui/context_menu.rs) is part of the [native UI](ui.md) and available with either `ui` or `markdown-editor`. Give the view a small command enum and an `Option<ContextMenu<Command>>`. If a command depends on a file, card or text range, capture the target when opening. The [file menu](../src/standalone/explorer/view/menu.rs) stores paths in its commands. The [task menu](../src/standalone/tasks/view/overlay.rs) keeps the target alongside the panel. The [editor](../src/surface/rich/popup.rs) checks the revision before dispatch.

```rust
use gpui::{Pixels, Point};
use obim_native_editor::ui::{context_menu::{ContextMenu, MenuItem}, icons};

#[derive(Clone)]
enum Command {
    Open,
    CopyPath { relative: bool },
}

fn options(at: Point<Pixels>, has_folder: bool) -> ContextMenu<Command> {
    ContextMenu::new("Note options", at, vec![
        MenuItem::action("Open", Command::Open).icon(icons::FILE_TEXT).shortcut("↵"),
        MenuItem::separator(),
        MenuItem::submenu("Copy", vec![
            MenuItem::action("Absolute path", Command::CopyPath { relative: false }),
            MenuItem::action("Relative path", Command::CopyPath { relative: true })
                .disabled(!has_folder),
        ]).icon(icons::COPY),
    ])
}
```

1. Implement `MenuHost<Command>`. Return the active panel from `active_menu`. In `finish_menu`, take the menu before dispatching its command. Treat `None` as dismissal. Keep file access, validation, confirmation and Undo in the owner.
2. Use `ContextMenuExt::on_context_menu` on a target and `on_context_menu_fallback` for blank space around child targets. Focus the owner and store the panel at the event position. For a button, keep a `MenuTrigger`, attach it with `.menu_trigger(&trigger, expanded)` and pass `trigger.bottom_right()` to the constructor followed by `.align_end()`.
3. Use `.checked(bool)` for independent settings, `.radio(bool)` for exclusive choices, `.color(rgb)` for a swatch and `.danger()` for destructive commands. Use `MenuItem::heading` for a noninteractive group name. Add `.detail(...)` to place a path or destination below a row. A `.compact_label(...)` shortens the visible command when space runs out. The accessible name keeps the original title and detail. The [renderer](../src/ui/context_menu/view.rs) handles theme, measurements, scrolling, screen edges and nested positioning, including narrow windows.
4. Render `panel.render_with_palette(palette, &self.focus, window, cx)` after the view content. The original `render(dark, …)` entry point is also available. While the menu is open, skip `.track_focus(&self.focus)` on its owner. The deepest panel tracks the same handle so the selected row belongs to the focused accessibility node. When the menu closes the owner tracks it again. A completion list created with `.picker()` keeps focus on its input throughout. Use `.picker_query(query, hint)` for match highlighting and optional keyboard help. Use `.suggestion(format, kind)` on a row for its format and optional trailing label. The action retains the validated destination.
5. If the owner receives keys directly, call `ContextMenu::<Command>::key(self, event, window, cx)` before normal key handling and return when it consumes the event. Guard any [app bindings](../src/standalone/menus.rs) that run before the focused view. Close the menu if the view or its target becomes invalid.

[Navigation tests](../src/ui/context_menu/tests.rs) · [Task event checks](../src/standalone/explorer/check/tasks.rs) · [File event checks](../src/standalone/explorer/check.rs) · [Editor event checks](../src/surface/markdown_check/menus.rs)
