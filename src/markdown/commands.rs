//! Source editing commands. A gesture plans edits against one revision, then
//! commits the entire plan (including any renumbering) through Session once.
use super::{Alignment, Block, Kind, Markdown, table};
use crate::{Commit, Edit, EditorError, HistoryGroup, Origin, Selection, Session, Transaction};
use std::ops::Range;

mod grid;
mod lines;
mod lists;
mod multi;
mod paste;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Bold,
    Italic,
    InlineCode,
    Link,
    Heading(u8),
    Bullet,
    Numbered,
    Task,
    Quote,
    Divider,
    CodeBlock,
    Image,
    Table,
    Math,
    ToggleTask(usize),
    ToggleSelectedTasks,
    /// Remove an embed's source only, without formatting neighboring cells.
    RemoveImage(usize),
    /// Accept a picker result only while its source range is still active.
    CompleteResource {
        range: Range<usize>,
        value: String,
    },
    Enter,
    SoftBreak,
    Indent,
    Outdent,
    Paste(String),
    PastePlain(String),
    PasteClipboard(super::Clipboard),
    Type(String),
    ParagraphAtEdge {
        below: bool,
        text: String,
    },
    Delete {
        right: bool,
    },
    MoveLine {
        down: bool,
        copy: bool,
    },
    SelectLine,
    DeleteLine,
    BlankLine,
    SplitLine,
    Transpose,
    DeleteWord {
        right: bool,
    },
    DeleteLineEnd {
        right: bool,
    },
    DeleteTo(usize),
    ClearCells(table::Cells),
    PasteCells(table::Cells, String),
    PastePlainCells(table::Cells, String),
    DeleteTable,
    NextCell,
    PreviousCell,
    NextRow,
    PreviousRow,
    AddRow,
    AddRowAbove,
    ClearRow,
    DuplicateRow,
    MoveRowUp,
    MoveRowDown,
    /// The two byte positions identify the source and destination rows.
    MoveTableRow(table::Cells),
    DeleteRow,
    AddColumn,
    AddColumnBefore,
    ClearColumn,
    DuplicateColumn,
    MoveColumnLeft,
    MoveColumnRight,
    MoveTableColumn(table::Cells),
    SortAscending,
    SortDescending,
    /// An explicit BCP 47 language tag keeps host preferences out of source planning.
    SortLocalized {
        descending: bool,
        locale: String,
    },
    DeleteColumn,
    Align(Alignment),
}

pub fn execute(
    session: &mut Session,
    doc: &Markdown,
    command: Command,
) -> Result<Option<Commit>, EditorError> {
    execute_grouped(session, doc, command, HistoryGroup::Isolated)
}

pub(crate) fn execute_grouped(
    session: &mut Session,
    doc: &Markdown,
    command: Command,
    history_group: HistoryGroup,
) -> Result<Option<Commit>, EditorError> {
    if !doc.matches(&session.snapshot()) {
        return Err(EditorError::StaleRevision);
    }
    // A grip addresses its own table. Changing the selection first would
    // make Undo restore a temporary caret instead of the original ranges.
    if session.selections().is_multiple()
        && !matches!(
            command,
            Command::MoveTableRow(_) | Command::MoveTableColumn(_)
        )
    {
        return multi::execute(session, doc, command, history_group);
    }
    execute_at(session, doc, session.selection(), command, history_group)
}

// Menu actions address their handle, which can be unrelated to the
// current selection. The history entry must retain the user's real ranges.
#[cfg(feature = "markdown-editor")]
pub(crate) fn table_menu(
    session: &mut Session,
    doc: &Markdown,
    at: usize,
    command: Command,
) -> Result<Option<Commit>, EditorError> {
    if !doc.matches(&session.snapshot()) {
        return Err(EditorError::StaleRevision);
    }
    if at > doc.source.len() || !doc.source.is_char_boundary(at) || doc.table_at(at).is_none() {
        return Err(EditorError::InvalidRange);
    }
    execute_at(
        session,
        doc,
        Selection::caret(at),
        command,
        HistoryGroup::Isolated,
    )
}

fn execute_at(
    session: &mut Session,
    doc: &Markdown,
    selection: Selection,
    command: Command,
    history_group: HistoryGroup,
) -> Result<Option<Commit>, EditorError> {
    let plan = plan_for(doc, selection, command, true)?;
    let Some(plan) = plan else { return Ok(None) };
    if plan.edits.is_empty() {
        session.select(doc.revision, plan.selection)?;
        return Ok(None);
    }
    session
        .apply(Transaction {
            expected_revision: doc.revision,
            edits: plan.edits,
            selection_after: plan.selection,
            origin: Origin::Command,
            history_group,
        })
        .map(Some)
}

fn plan_for(
    doc: &Markdown,
    selection: Selection,
    command: Command,
    single: bool,
) -> Result<Option<Plan>, EditorError> {
    let (a, h) = (selection.anchor.offset.0, selection.head.offset.0);
    let mut range = a.min(h)..a.max(h);
    if range.is_empty() {
        let endpoint = match command {
            Command::DeleteWord { right } => Some(doc.group_boundary(a, right, true)),
            Command::DeleteLineEnd { right } => {
                let line = &doc.lines[doc.line_at(a)].range;
                let edge = if let Some((table, row, col)) = doc.table_at(a) {
                    let r = table.content(doc, row, col);
                    if right { r.end.max(a) } else { r.start.min(a) }
                } else if right {
                    line.end
                } else {
                    line.start
                };
                if edge == a && doc.table_at(a).is_none() {
                    Some(crate::input::grapheme_boundary(&doc.origin, a, right)?)
                } else {
                    Some(edge)
                }
            }
            Command::DeleteTo(at) => {
                if !doc.source.is_char_boundary(at) {
                    return Err(EditorError::InvalidBoundary);
                }
                Some(at)
            }
            Command::Delete { right } => {
                if let Some(unit) = doc.cell_unit(a, right) {
                    Some(if right { unit.end } else { unit.start })
                } else if !right && let Some(at) = doc.previous_indent(a) {
                    Some(at)
                } else {
                    if let Some((table, row, col)) = doc.table_at(a) {
                        let cell = table.content(doc, row, col);
                        if right && cell.end <= a || !right && cell.start >= a {
                            return Ok(None);
                        }
                    }
                    Some(crate::input::grapheme_boundary(&doc.origin, a, right)?)
                }
            }
            _ => None,
        };
        if let Some(other) = endpoint {
            if a == other {
                return Ok(None);
            }
            range = a.min(other)..a.max(other);
        }
    }
    let edit = Context::new(doc, selection, range, single);
    let cell_edit = matches!(
        &command,
        Command::Type(_)
            | Command::Delete { .. }
            | Command::DeleteWord { .. }
            | Command::DeleteLineEnd { .. }
            | Command::DeleteTo(_)
            | Command::DeleteLine
            | Command::SplitLine
            | Command::Transpose
            | Command::Paste(_)
            | Command::PastePlain(_)
            | Command::PasteClipboard(_)
            | Command::SoftBreak
            | Command::Bold
            | Command::Italic
            | Command::InlineCode
            | Command::Link
            | Command::Image
            | Command::CompleteResource { .. }
            | Command::Math
    );
    let plan = match command {
        Command::Heading(n) if !(1..=6).contains(&n) => return Err(EditorError::InvalidRange),
        Command::Heading(_)
        | Command::Bullet
        | Command::Numbered
        | Command::Task
        | Command::Quote => edit.prefix(command),
        Command::Bold => edit.wrap("**"),
        Command::Italic => edit.wrap("*"),
        Command::InlineCode => edit.wrap("\x60"),
        Command::Link => edit.link(),
        Command::Divider | Command::CodeBlock | Command::Table | Command::Image | Command::Math => {
            edit.insert(command)
        }
        Command::ToggleTask(line) => edit.toggle_task(line),
        Command::ToggleSelectedTasks => edit.toggle_task(doc.line_at(h)),
        Command::CompleteResource { range, value } => edit.complete_resource(range, &value),
        Command::RemoveImage(id) => doc
            .spans
            .get(id)
            .filter(|s| matches!(s.kind, Kind::Link { image: true, .. }))
            .map(|s| Plan::type_at(s.range.clone(), "")),
        Command::Enter | Command::SoftBreak if !single && edit.cell().is_some() => {
            edit.cell_replace("\n")
        }
        Command::Enter | Command::SoftBreak => edit.enter(command == Command::SoftBreak),
        Command::Indent | Command::Outdent => edit.indent(command == Command::Outdent),
        Command::Type(ref text) => edit.type_text(text),
        Command::ParagraphAtEdge { below, ref text } => edit.edge(below, text),
        Command::Delete { right: false } if single && a == h => {
            edit.backspace_markup().or_else(|| edit.type_text(""))
        }
        Command::Delete { .. }
        | Command::DeleteWord { .. }
        | Command::DeleteLineEnd { .. }
        | Command::DeleteTo(_) => edit.type_text(""),
        Command::MoveLine { .. }
        | Command::SelectLine
        | Command::DeleteLine
        | Command::SplitLine
        | Command::BlankLine
        | Command::Transpose => edit.lines(command),
        Command::ClearCells(cells) => edit.section(cells, None, false),
        Command::MoveTableRow(cells) => edit.move_cells(cells, true),
        Command::MoveTableColumn(cells) => edit.move_cells(cells, false),
        Command::PasteCells(cells, ref text) | Command::PastePlainCells(cells, ref text) => {
            if text.is_empty() || cells.rectangle(doc).is_none() {
                return Ok(None);
            }
            // A valid rectangle never falls through to a destructive text
            // replacement if the pasted grid exceeds the rendering limits.
            let smart = matches!(command, Command::PasteCells(..));
            Some(
                edit.section(cells, Some(text), smart)
                    .ok_or(EditorError::Overflow)?,
            )
        }
        Command::Paste(ref text) => edit.paste(text, true),
        Command::PastePlain(ref text) => edit.paste(text, false),
        Command::PasteClipboard(ref data) => edit.paste_clipboard(data),
        _ => edit.grid(command),
    };
    Ok(plan.map(|plan| {
        if single && cell_edit && !plan.edits.is_empty() {
            edit.reflow_cell(&plan).unwrap_or(plan)
        } else {
            plan
        }
    }))
}

struct Context<'a> {
    doc: &'a Markdown,
    single: bool,
    selection: Selection,
    reversed: bool,
    first: usize,
    last: usize,
    range: Range<usize>,
}

impl<'a> Context<'a> {
    fn complete_resource(&self, range: Range<usize>, path: &str) -> Option<Plan> {
        let target = self.doc.resource_at(self.selection)?;
        if !self.single
            || !target.inside
            || target.range != range
            || path.trim().is_empty()
            || path.contains(char::is_control)
        {
            return None;
        }
        let mut text = if target.wiki {
            let mut path = path.replace('\\', "/");
            if path.contains("]]") {
                return None;
            }
            if !target.image {
                let end = path.find('#').unwrap_or(path.len());
                if let Some((name, ext)) = path[..end].rsplit_once('.')
                    && (ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
                {
                    path.replace_range(name.len()..end, "");
                }
            }
            path.replace('|', "\\|")
        } else {
            super::serialize_destination(path, target.angled)
        };
        let inset = usize::from(!target.wiki && !target.angled && text.starts_with('<'));
        if self.cell().is_some() {
            text = table::encode(&text);
        }
        let caret = range.start + text.len() - inset;
        let mut end = range.end;
        if target.wiki && !target.closed {
            // An unfinished alias or size stays before both closing brackets.
            let suffix = &self.doc.source[range.end..target.syntax.end];
            text.push_str(suffix);
            text.push_str(if suffix.ends_with(']') { "]" } else { "]]" });
            end = target.syntax.end;
        }
        if self.doc.source[range.start..end] == text {
            return Some(Plan::select(Selection::caret(caret)));
        }
        Some(Plan::replace(
            range.start..end,
            text,
            Selection::caret(caret),
        ))
    }

    fn new(doc: &'a Markdown, selection: Selection, range: Range<usize>, single: bool) -> Self {
        Self {
            doc,
            selection,
            single,
            range: range.clone(),
            reversed: selection.anchor.offset > selection.head.offset,
            first: doc.line_at(range.start),
            last: doc.line_at(range.end - usize::from(!range.is_empty())),
        }
    }
}

struct Plan {
    edits: Vec<Edit>,
    selection: Selection,
}
impl Plan {
    fn replace(range: Range<usize>, text: impl Into<String>, selection: Selection) -> Self {
        Self {
            edits: vec![Edit::new(range, text)],
            selection,
        }
    }
    fn type_at(range: Range<usize>, text: impl Into<String>) -> Self {
        let text = text.into();
        let end = range.start + text.len();
        Self::replace(range, text, Selection::caret(end))
    }
    fn select(selection: Selection) -> Self {
        Self {
            edits: vec![],
            selection,
        }
    }
}

fn escape_label(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
}
fn fence(text: &str, min: usize) -> String {
    let mut width = 0;
    let mut longest = 0;
    for c in text.chars() {
        if c == '\x60' {
            width += 1;
            longest = longest.max(width)
        } else {
            width = 0
        }
    }
    "\x60".repeat(min.max(longest + 1))
}

impl Context<'_> {
    fn selected(&self) -> &str {
        &self.doc.source[self.range.clone()]
    }
    fn directed(&self, start: usize, end: usize) -> Selection {
        if self.reversed {
            Selection::range(end, start)
        } else {
            Selection::range(start, end)
        }
    }
    fn surround(&self, token: &str) -> bool {
        let s = &self.doc.source;
        s[..self.range.start].ends_with(token) && s[self.range.end..].starts_with(token)
    }
    fn wrap(&self, token: &str) -> Option<Plan> {
        let selected = self.selected();
        let text = selected.trim();
        let (left, right) = if token == "\x60" && text.contains('\x60') {
            let f = fence(text, 1);
            let pad = if text.starts_with('\x60') || text.ends_with('\x60') {
                " "
            } else {
                ""
            };
            (format!("{f}{pad}"), format!("{pad}{f}"))
        } else {
            (token.to_owned(), token.to_owned())
        };
        let start = self.range.start;
        let end = self.range.end;
        let surrounding =
            self.doc.source[..start].ends_with(&left) && self.doc.source[end..].starts_with(&right);
        if surrounding && !(token == "*" && self.surround("**") && !self.surround("***")) {
            let from = start - left.len();
            return Some(Plan {
                edits: vec![
                    Edit::new(from..start, ""),
                    Edit::new(end..end + right.len(), ""),
                ],
                selection: self.directed(from, end - left.len()),
            });
        }
        if self.range.is_empty() {
            return Some(Plan::replace(
                self.range.clone(),
                format!("{token}{token}"),
                Selection::caret(start + token.len()),
            ));
        }
        if text.is_empty() {
            return None;
        }
        let a = start + selected.len() - selected.trim_start().len();
        let b = a + text.len();
        let selection = self.directed(a + left.len(), b + left.len());
        Some(Plan {
            edits: vec![Edit::new(a..a, left), Edit::new(b..b, right)],
            selection,
        })
    }
    fn link(&self) -> Option<Plan> {
        if self.range.is_empty() {
            return Some(Plan::replace(
                self.range.clone(),
                "[]()",
                Selection::caret(self.range.start + 1),
            ));
        }
        for &id in &self.doc.lines[self.first].spans {
            let span = &self.doc.spans[id];
            if matches!(
                &span.kind,
                Kind::Link {
                    image: false,
                    wiki: false,
                    target,
                    ..
                } if target.closed && !target.inner.is_empty()
            ) && (span.range == self.range || span.content == self.range)
            {
                let text = &self.doc.source[span.content.clone()];
                let at = span.range.start;
                return Some(Plan::replace(
                    span.range.clone(),
                    text,
                    self.directed(at, at + text.len()),
                ));
            }
        }
        // The formatting command also recognizes explicitly selected
        // Markdown in literal regions, where there are no preview spans.
        if self.first == self.last
            && let Some((whole, label)) = self.doc.selected_link(self.first, &self.range)
        {
            let text = &self.doc.source[label];
            let start = whole.start;
            return Some(Plan::replace(
                whole,
                text,
                self.directed(start, start + text.len()),
            ));
        }
        let value = format!("[{}]()", escape_label(self.selected()));
        let at = self.range.start + value.len() - 1;
        Some(Plan::replace(
            self.range.clone(),
            value,
            Selection::caret(at),
        ))
    }
    fn prefix(&self, cmd: Command) -> Option<Plan> {
        let mut edits = Vec::new();
        let from = self.doc.lines[self.first].range.start;
        let mut to = self.doc.lines[self.last].range.end;
        let mut caret = self.range.start;
        for i in self.first..=self.last {
            let text = self.doc.text(i);
            let start = self.doc.lines[i].range.start;
            let mut n = 0;
            let prefix = match cmd {
                Command::Heading(level) => {
                    let hashes = text.bytes().take_while(|c| *c == b'#').count();
                    if (1..=6).contains(&hashes) && text[hashes..].starts_with([' ', '\t']) {
                        n = text.len() - text[hashes..].trim_start_matches([' ', '\t']).len()
                    }
                    format!("{} ", "#".repeat(level as usize))
                }
                Command::Numbered => format!("{}. ", i - self.first + 1),
                Command::Task => "- [ ] ".into(),
                Command::Bullet => "- ".into(),
                _ => "> ".into(),
            };
            if text[..n] != prefix {
                to = to - n + prefix.len();
                if i == self.first {
                    caret = start + prefix.len() + self.range.start.saturating_sub(start + n)
                }
                edits.push(Edit::new(start..start + n, prefix));
            }
        }
        Some(Plan {
            edits,
            selection: if self.range.is_empty() {
                Selection::caret(caret)
            } else {
                self.directed(from, to)
            },
        })
    }
    fn insert(&self, cmd: Command) -> Option<Plan> {
        let eol = self.doc.newline(self.first);
        let mut target = self.range.clone();
        let selected = self.selected();
        let single = selected.replace("\r\n", " ").replace(['\r', '\n'], " ");
        let (text, offset, len) = match cmd {
            Command::Table => {
                let label = if selected.is_empty() {
                    "Heading 1".into()
                } else {
                    table::encode(&single)
                };
                (
                    format!(
                        "| {label} | Heading 2 |{eol}| --- | --- |{eol}| Cell 1 | Cell 2 |{eol}| Cell 3 | Cell 4 |"
                    ),
                    2,
                    label.len(),
                )
            }
            Command::Image => {
                let label = if single.is_empty() {
                    "Image description".into()
                } else {
                    escape_label(&single)
                };
                let value = format!("![{label}](image-url)");
                let begin = target.start + value.len() - 10;
                return Some(Plan::replace(
                    target,
                    value,
                    self.directed(begin, begin + 9),
                ));
            }
            Command::CodeBlock | Command::Math => {
                let math = cmd == Command::Math;
                let marker = if math {
                    "$$".to_string()
                } else {
                    fence(selected, 3)
                };
                let inner = if !selected.is_empty() {
                    selected
                } else if math {
                    "x^2"
                } else {
                    "Code"
                };
                (
                    format!("{marker}{eol}{inner}{eol}{marker}"),
                    marker.len() + eol.len(),
                    inner.len(),
                )
            }
            _ => {
                let at = self.doc.lines[self.doc.line_at(target.end)].range.end;
                target = at..at;
                ("---".into(), 3, 0)
            }
        };
        let gap = eol.repeat(2);
        let before = &self.doc.source[..target.start];
        let after = &self.doc.source[target.end..];
        let lead = if before.is_empty() || before.ends_with(&gap) {
            ""
        } else if before.ends_with(eol) {
            eol
        } else {
            &gap
        };
        let tail = if after.starts_with(&gap) {
            ""
        } else if after.starts_with(eol) {
            eol
        } else {
            &gap
        };
        let start = target.start + lead.len() + offset + if len == 0 { tail.len() } else { 0 };
        Some(Plan::replace(
            target,
            format!("{lead}{text}{tail}"),
            self.directed(start, start + len),
        ))
    }
    fn cell_replace(&self, text: &str) -> Option<Plan> {
        let (table, row, col) = self.cell()?;
        let cell = self.active_cell(table, row, col);
        let selection = self.range.start - cell.start..self.range.end - cell.start;
        let (value, at) = table::replace(&self.doc.source[cell.clone()], selection, text);
        let cursor = cell.start + at;
        Some(Plan::replace(cell, value, Selection::caret(cursor)))
    }
    fn type_text(&self, text: &str) -> Option<Plan> {
        if self.cell().is_some() && text.contains(['|', '\\', '\n', '\r']) {
            return self.cell_replace(text);
        }
        let mut plan = Plan::type_at(self.range.clone(), text);
        self.renumber_input(text, &mut plan);
        Some(plan)
    }
}
