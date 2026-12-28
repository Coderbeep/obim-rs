//! Plan clipboard edits in document coordinates. Hosts read and write the
//! system clipboard, and remember whether they copied complete lines.
use crate::{
    Commit, Edit, EditorError, HistoryGroup, Origin, Selection, SelectionSet, Session, Snapshot,
    Transaction,
    markdown::{Command, Markdown},
};

pub enum LiteralInput<'a> {
    LineBreak,
    Paste(&'a str),
    PasteLines(&'a str),
}

/// A single cell uses the table command's column padding. All other cuts
/// can apply a transaction directly after the host has copied the text.
pub enum Cut {
    Table(Command),
    Text(Transaction<SelectionSet>),
}

pub struct CopiedText {
    pub text: String,
    pub linewise: bool,
    pub cut: Cut,
}

impl Session {
    /// Capture the current selections, or whole lines if all ranges are empty.
    /// Pass the current Markdown index for decoded cells, or None in source mode.
    pub fn copy_selection(&self, doc: Option<&Markdown>) -> Result<CopiedText, EditorError> {
        let snapshot = self.snapshot();
        if doc.is_some_and(|doc| !doc.matches(&snapshot)) {
            return Err(EditorError::StaleRevision);
        }
        let set = self.selections();
        let linewise = set.all_empty();
        let mut includes_cell = false;
        let mut pieces = Vec::new();
        let mut edits: Vec<Edit> = Vec::new();
        for &s in set.ranges() {
            if s.is_empty() && !linewise {
                continue;
            }
            let mut range = s.bytes();
            let cell = doc.and_then(|d| {
                let (t, r, c) = d.table_at(s.start())?;
                (s.end() <= t.cells(r)?[c].end).then(|| t.content(d, r, c))
            });
            let in_cell = cell.is_some();
            includes_cell |= in_cell;
            if linewise {
                range = cell.unwrap_or_else(|| {
                    let i = snapshot.text().byte_to_line(s.start());
                    snapshot.text().line_to_byte(i)..snapshot.text().line_to_byte(i + 1)
                });
                if edits
                    .last()
                    .is_some_and(|last| last.range.start.0 == range.start)
                {
                    continue;
                }
            }
            let value = snapshot.text().byte_slice(range.clone()).to_string();
            let value = if in_cell {
                crate::markdown::table::decode(&value)
            } else if linewise {
                value.trim_end_matches(['\n', '\r']).to_owned()
            } else {
                value
            };
            pieces.push(value);
            edits.push(Edit::new(range, ""));
        }
        let cut = if includes_cell && !set.is_multiple() {
            Cut::Table(if linewise {
                Command::DeleteLine
            } else {
                Command::Delete { right: false }
            })
        } else {
            // An empty final line is copied but has no bytes to remove.
            edits.retain(|e| !e.range.is_empty());
            Cut::Text(self.clipboard_changes(edits)?)
        };
        Ok(CopiedText {
            text: pieces.join("\n"),
            linewise: linewise && !includes_cell,
            cut,
        })
    }

    // Rebase cursor positions for cuts and for the linewise clipboard.
    // These edits are listed in document order and do not overlap.
    fn clipboard_changes(
        &self,
        edits: Vec<Edit>,
    ) -> Result<Transaction<SelectionSet>, EditorError> {
        let mut delta = 0isize;
        let mut index = 0;
        let selection_after = self.selections().map(|s| {
            let at = s.start();
            while index < edits.len() && edits[index].range.end.0 <= at {
                let edit = &edits[index];
                delta +=
                    edit.insert.len() as isize - (edit.range.end.0 - edit.range.start.0) as isize;
                index += 1;
            }
            let at = edits.get(index).map_or(at, |e| at.min(e.range.start.0));
            Selection::caret(at).shifted(delta)
        })?;
        Ok(Transaction {
            expected_revision: self.snapshot().revision,
            edits,
            selection_after,
            origin: Origin::Input,
            history_group: HistoryGroup::Isolated,
        })
    }

    /// Insert literal text at every selection, using the local line endings.
    pub fn insert_literal(&mut self, input: LiteralInput<'_>) -> Result<Commit, EditorError> {
        let before = self.snapshot();
        let set = self.selections();
        let linewise = matches!(input, LiteralInput::PasteLines(_));
        // A typed newline belongs at every caret. Only clipboard content
        // can be distributed one line per selection.
        let (text, divide) = match input {
            LiteralInput::LineBreak => ("\n".to_owned(), false),
            LiteralInput::Paste(value) | LiteralInput::PasteLines(value) => {
                let text = value.replace("\r\n", "\n").replace('\r', "\n");
                let divide = text.split('\n').count() == set.ranges().len();
                (text, divide)
            }
        };
        let mut parts = text.split('\n');
        if !divide && text.len().saturating_mul(set.ranges().len()) > 64 * 1024 * 1024 {
            return Err(EditorError::Overflow);
        }
        let mut last = None;
        let mut edits = Vec::with_capacity(set.ranges().len());
        let mut delta = 0isize;
        let after = set.map(|s| {
            let line = before.text().byte_to_line(s.start());
            if linewise && last == Some(line) {
                return Ok(s);
            }
            last = Some(line);
            let r = if linewise {
                let start = before.text().line_to_byte(line);
                start..start
            } else {
                s.bytes()
            };
            let value = if divide { parts.next().unwrap() } else { &text };
            let eol = before.line_ending(line);
            let mut insert = value.replace('\n', eol);
            if linewise {
                insert.push_str(eol)
            }
            let target = Selection::caret(r.start + insert.len()).shifted(delta)?;
            delta += insert.len() as isize - r.len() as isize;
            edits.push(Edit::new(r, insert));
            Ok(target)
        })?;
        let tx = if linewise {
            self.clipboard_changes(edits)?
        } else {
            Transaction {
                expected_revision: before.revision,
                edits,
                selection_after: after,
                origin: Origin::Input,
                history_group: HistoryGroup::Isolated,
            }
        };
        self.apply_many(tx)
    }
}

impl Snapshot {
    /// Use the previous line's ending on the last line. An unterminated
    /// single-line document defaults to LF.
    pub fn line_ending(&self, line: usize) -> &'static str {
        let rope = self.text();
        let line = if line + 1 == rope.len_lines() {
            line.saturating_sub(1)
        } else {
            line
        };
        let text = rope.line(line);
        if text.len_bytes() >= 2
            && text.byte(text.len_bytes() - 2) == b'\r'
            && text.byte(text.len_bytes() - 1) == b'\n'
        {
            "\r\n"
        } else if text.len_bytes() >= 1 && text.byte(text.len_bytes() - 1) == b'\r' {
            "\r"
        } else {
            "\n"
        }
    }
}
