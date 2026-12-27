//! Commands for source, fields, Markdown and table grips. A grid command
//! carries its own source anchor so a submenu never changes the selection.
use super::*;

impl PlainTextEditor {
    /// Shared by the selection menu, extraction and template context.
    pub const MAX_MARKDOWN_SELECTION_BYTES: usize = 256 * 1024;

    /// Only offer a workspace command on a single, editable body selection.
    pub fn can_extract_text(&self) -> bool {
        let range = self.input.range();
        !range.is_empty()
            && range.len() <= Self::MAX_MARKDOWN_SELECTION_BYTES
            && self.can_insert_markdown()
            && self.properties().is_none_or(|p| match &p.status {
                crate::frontmatter::Status::None => true,
                status => status
                    .envelope()
                    .is_some_and(|e| range.start >= e.range.end),
            })
    }
}

pub(super) fn text(editor: &PlainTextEditor) -> Vec<Item> {
    let session = &editor.input.session;
    let edit = !session.is_read_only();
    let selected = !session.selections().all_empty();
    let mut items = vec![];
    if edit {
        items.extend([
            Item::action("Undo", Action::Shortcut("cmd-z"))
                .icon(icons::UNDO)
                .shortcut("⌘Z")
                .disabled(!session.can_undo()),
            Item::action("Redo", Action::Shortcut("cmd-shift-z"))
                .icon(icons::REDO)
                .shortcut("⇧⌘Z")
                .disabled(!session.can_redo()),
            Item::separator(),
        ]);
    }
    items.push(
        Item::action("Copy", Action::Shortcut("cmd-c"))
            .icon(icons::COPY)
            .shortcut("⌘C")
            .disabled(!selected),
    );
    if edit {
        items.push(
            Item::action("Cut", Action::Shortcut("cmd-x"))
                .icon(icons::CUT)
                .shortcut("⌘X")
                .disabled(!selected),
        );
        items.push(
            Item::action("Paste", Action::Shortcut("cmd-v"))
                .icon(icons::PASTE)
                .shortcut("⌘V"),
        );
        if editor.markdown.is_some() {
            items.push(
                Item::action("Paste as plain text", Action::Shortcut("cmd-shift-v"))
                    .icon(icons::TEXT)
                    .shortcut("⇧⌘V"),
            );
        }
    }
    items.push(
        Item::action("Select all", Action::Shortcut("cmd-a"))
            .icon(icons::INPUT_SELECTION)
            .shortcut("⌘A")
            .disabled(session.snapshot().len_bytes() == 0),
    );
    if editor.host_extracts_selection && editor.can_extract_text() {
        items.push(
            Item::action(
                "Extract selection to note…",
                Action::Extract(session.selection()),
            )
            .icon(icons::FILE_PLUS),
        );
    }
    items
}

fn shortcut(cx: &App, command: &'static str, default: &'static str) -> SharedString {
    cx.try_global::<crate::surface::EditorShortcutLabels>()
        .and_then(|labels| labels.0.get(command).cloned())
        .unwrap_or_else(|| default.into())
}

pub(super) fn find(cx: &App) -> Item {
    Item::action("Find", Action::Shortcut("cmd-f"))
        .icon(icons::SEARCH)
        .shortcut(shortcut(cx, "cmd-f", "⌘F"))
}

pub(super) fn cells(edit: bool) -> Vec<Item> {
    let mut rows = vec![
        Item::action("Copy cells", Action::Shortcut("cmd-c"))
            .icon(icons::COPY)
            .shortcut("⌘C"),
    ];
    if edit {
        rows.extend([
            Item::action("Cut cells", Action::Shortcut("cmd-x"))
                .icon(icons::CUT)
                .shortcut("⌘X"),
            Item::action("Paste", Action::Shortcut("cmd-v"))
                .icon(icons::PASTE)
                .shortcut("⌘V"),
            Item::action("Paste as plain text", Action::Shortcut("cmd-shift-v"))
                .icon(icons::TEXT)
                .shortcut("⇧⌘V"),
        ]);
    }
    rows
}

pub(super) fn formatting(cx: &App) -> Item {
    use Command::*;
    Item::submenu(
        "Format",
        vec![
            Item::action("Bold", Action::Edit(Bold))
                .icon(icons::TEXT_BOLD)
                .shortcut(shortcut(cx, "cmd-b", "⌘B")),
            Item::action("Italic", Action::Edit(Italic))
                .icon(icons::TEXT_ITALICS)
                .shortcut(shortcut(cx, "cmd-i", "⌘I")),
            Item::action("Inline code", Action::Edit(InlineCode))
                .icon(icons::CODE)
                .shortcut(shortcut(cx, "cmd-e", "⌘E")),
            Item::action("Link", Action::Edit(Link))
                .icon(icons::LINK)
                .shortcut(shortcut(cx, "cmd-k", "⌘K")),
            Item::separator(),
            Item::action("Bulleted list", Action::Edit(Bullet))
                .icon(icons::LIST_UNORDERED)
                .shortcut("⇧⌘8"),
            Item::action("Task list", Action::Edit(Task))
                .icon(icons::CHECKBOX)
                .shortcut("⇧⌘9"),
        ],
    )
    .icon(icons::TEXT)
}

pub(super) fn grid(doc: &Markdown, line: usize, column: Option<usize>) -> Vec<Item> {
    let Block::Table(id) = doc.lines[line].block else {
        return vec![];
    };
    let table = &doc.tables[id];
    let at = table.content(doc, line, column.unwrap_or(0)).start;
    let edit = |label: &'static str, command| Item::action(label, Action::Grid(at, command));
    let mut rows = vec![];
    use Command::*;
    if let Some(col) = column {
        let width = table.alignments.len();
        rows.push(edit("Add column before", AddColumnBefore).icon(icons::TABLE_COLUMN_ADD));
        rows.push(edit("Add column after", AddColumn).icon(icons::TABLE_COLUMN_ADD));
        rows.push(
            edit("Move column left", MoveColumnLeft)
                .glyph("←")
                .disabled(col == 0),
        );
        rows.push(
            edit("Move column right", MoveColumnRight)
                .glyph("→")
                .disabled(col + 1 == width),
        );
        rows.push(edit("Duplicate column", DuplicateColumn).icon(icons::COPY));
        if table.lines.len() > 3 {
            rows.push(Item::separator());
            rows.push(
                edit("Sort A to Z", PlainTextEditor::table_sort(false)).icon(icons::SORT_DOWN),
            );
            rows.push(edit("Sort Z to A", PlainTextEditor::table_sort(true)).icon(icons::SORT_UP));
        }
        rows.push(Item::separator());
        for (alignment, label, icon) in [
            (Alignment::Left, "Align left", icons::ALIGN_LEFT),
            (Alignment::Center, "Align center", icons::ALIGN_CENTER),
            (Alignment::Right, "Align right", icons::ALIGN_RIGHT),
            (Alignment::None, "Default alignment", icons::TEXT),
        ] {
            rows.push(
                edit(label, Align(alignment))
                    .icon(icon)
                    .radio(table.alignments[col] == alignment),
            );
        }
        rows.push(Item::separator());
        rows.push(
            Item::action(
                "Copy column",
                Action::CopyCells(Cells {
                    anchor: table.content(doc, table.lines.start, col).start,
                    head: table.content(doc, table.last_row(), col).start,
                }),
            )
            .icon(icons::COPY),
        );
        rows.push(edit("Clear column", ClearColumn).icon(icons::BAN));
        rows.push(
            edit("Delete column", DeleteColumn)
                .icon(icons::TRASH)
                .danger()
                .disabled(width <= 1),
        );
    } else {
        rows.push(edit("Add row above", AddRowAbove).icon(icons::TABLE_ROW_ADD));
        rows.push(edit("Add row below", AddRow).icon(icons::TABLE_ROW_ADD));
        rows.push(
            edit("Move row up", MoveRowUp)
                .glyph("↑")
                .disabled(table.next_row(line, true).is_none()),
        );
        rows.push(
            edit("Move row down", MoveRowDown)
                .glyph("↓")
                .disabled(table.next_row(line, false).is_none()),
        );
        rows.push(edit("Duplicate row", DuplicateRow).icon(icons::COPY));
        rows.push(Item::separator());
        rows.push(
            Item::action(
                "Copy row",
                Action::CopyCells(Cells {
                    anchor: at,
                    head: table.content(doc, line, table.alignments.len() - 1).start,
                }),
            )
            .icon(icons::COPY),
        );
        rows.push(edit("Clear row", ClearRow).icon(icons::BAN));
        rows.push(
            edit("Delete row", DeleteRow)
                .icon(icons::TRASH)
                .danger()
                .disabled(table.lines.len() <= 2),
        );
    }
    rows
}
