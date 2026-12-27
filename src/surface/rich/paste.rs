//! Read one coherent clipboard snapshot per paste. A native file/image is
//! never implicitly stringified as a filename by a text-only paste.
use super::*;
use crate::markdown::Clipboard;
use images::Input;

struct MacPasteboard;
impl Global for MacPasteboard {}

pub(super) enum LiteralInput<'a> {
    LineBreak,
    Paste(&'a str),
    PasteLines(&'a str),
}

#[derive(Default)]
struct Payload {
    data: Clipboard,
    has_text: bool,
    images: Vec<Input>,
}

fn read(cx: &App, plain: bool) -> Payload {
    #[cfg(target_os = "macos")]
    if cx.has_global::<MacPasteboard>() {
        return macos::read(plain);
    }
    let mut payload = Payload::default();
    if let Some(item) = cx.read_from_clipboard() {
        for entry in item.into_entries() {
            match entry {
                ClipboardEntry::String(s) => {
                    payload.has_text = true;
                    payload.data.text.push_str(s.text());
                }
                ClipboardEntry::ExternalPaths(paths) if !plain => {
                    payload
                        .images
                        .extend(paths.0.iter().filter_map(|path| Input::file(path)));
                }
                ClipboardEntry::Image(i) if !plain => payload.images.push(Input::Bytes(i.bytes)),
                _ => {}
            }
        }
    }
    payload
}

#[cfg(target_os = "macos")]
mod macos;

impl PlainTextEditor {
    pub fn enable_native_paste(cx: &mut App) {
        cx.set_global(MacPasteboard);
    }

    /// Generated Markdown targets one selection. An outlined
    /// rectangle of cells requires editing the raw table in source mode.
    pub fn can_insert_markdown(&self) -> bool {
        self.mode() != EditorMode::PlainText
            && !self.input.held()
            && !self.input.session.is_disposed()
            && !self.input.session.is_read_only()
            && !self.input.session.selections().is_multiple()
            && self.markdown.as_ref().is_some_and(|s| s.cells.is_none())
            && !self.importing_files()
    }

    /// Keep generated text in one undo step. Apply normal line endings and
    /// managed-header protection, without interpreting a URL as a smart paste.
    pub fn insert_markdown(&mut self, text: String, cx: &mut Context<Self>) {
        if !self.can_insert_markdown() || text.is_empty() || text.contains('\0') {
            return;
        }
        if let Some(below) = self.markdown.as_ref().and_then(|state| state.edge) {
            self.markdown_command(Command::ParagraphAtEdge { below, text }, cx);
        } else if self.active_table_cell().is_some() {
            self.paste_at_selection(Command::PastePlain(text), cx);
        } else {
            self.insert_literal(LiteralInput::Paste(&text), cx);
        }
    }

    pub(in crate::surface) fn paste_key(
        &mut self,
        e: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = e.keystroke.modifiers;
        if self.markdown.is_none() || !m.platform || m.alt || m.control || e.keystroke.key != "v" {
            return false;
        }
        if self.input.session.is_read_only() || self.input.held() {
            return true;
        }
        let plain = m.shift || self.mode() == EditorMode::PlainText;
        let Payload {
            mut data,
            has_text,
            images,
        } = read(cx, plain);
        if !images.is_empty() {
            self.import_files(images, None, cx);
            return true;
        }
        if has_text && self.details_input(&data.text, cx) {
            return true;
        }
        let rich = data.tsv.is_some() || data.csv.is_some() || data.html.is_some();
        if !m.shift
            && has_text
            && !rich
            && self
                .markdown
                .as_ref()
                .is_some_and(|s| s.edge.is_none() && s.cells.is_none())
            && self.paste_copied_lines(&data.text, cx)
        {
            return true;
        }
        if self.is_source_mode() {
            if !data.fallback().is_empty() {
                if self.mode() == EditorMode::PlainText
                    && !self.is_source_field()
                    && data.text.contains('\t')
                {
                    data.text = data.text.replace('\t', "    ");
                }
                self.insert_literal(LiteralInput::Paste(data.fallback()), cx);
            }
            return true;
        }
        let state = self.markdown.as_ref().unwrap();
        let edge = state.edge;
        let cells = state.cells;
        if cells.is_some() || edge.is_some() {
            let text = data
                .markdown_table()
                .unwrap_or_else(|| data.fallback().to_owned());
            if text.is_empty() {
                return true;
            }
            if let Some(below) = edge {
                self.markdown_command(Command::ParagraphAtEdge { below, text }, cx);
            } else if let Some(cells) = cells
                && let Some(doc) = self.structure()
                && cells.head == self.input.session.selection().head.offset.0
                && cells.rectangle(&doc).is_some()
            {
                let command = if plain {
                    Command::PastePlainCells(cells, text.replace('\t', "    "))
                } else {
                    Command::PasteCells(cells, text)
                };
                self.edit_rectangle(&doc, cells, command, cx);
            }
            return true;
        }
        if !data.fallback().is_empty() || data.markdown_table().is_some() {
            let command = if plain {
                Command::PastePlain(data.text)
            } else if rich {
                Command::PasteClipboard(data)
            } else {
                Command::Paste(data.text)
            };
            self.paste_at_selection(command, cx);
        }
        true
    }

    fn paste_at_selection(&mut self, command: Command, cx: &mut Context<Self>) {
        // A table pasted into the active cell may expand beyond the original
        // selection. The root command leaves its caret at the opposite corner.
        // Follow logical indices across any re-padding, including unchanged
        // text where the only change is the outline itself.
        let selection = self.input.range();
        let origin = if self.input.session.selections().is_multiple() {
            None
        } else {
            self.structure().and_then(|doc| {
                let (table, r, c) = doc.table_at(selection.start)?;
                (selection.end <= table.cells(r)?[c].end).then_some((table.lines.start, r, c))
            })
        };
        self.markdown_command(command, cx);
        if let Some((start, r, c)) = origin
            && let Some(doc) = self.structure()
            && let Some((table, last, column)) = doc.table_at(self.input.range().start)
            && table.lines.start == start
            && last >= r
            && column >= c
            && (r, c) != (last, column)
        {
            self.markdown.as_mut().unwrap().cells = Some(crate::markdown::table::Cells {
                anchor: table.content(&doc, r, c).start,
                head: self.input.range().start,
            });
        }
    }

    fn paste_copied_lines(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if !self.input.session.selections().all_empty()
            || self
                .markdown
                .as_ref()
                .and_then(|s| s.copied_line.as_deref())
                != Some(text)
        {
            return false;
        }
        if !self.is_source_mode()
            && self.structure().is_some_and(|doc| {
                self.input
                    .session
                    .selections()
                    .ranges()
                    .iter()
                    .any(|s| doc.table_at(s.start()).is_some())
            })
        {
            return false;
        }
        self.insert_literal(LiteralInput::PasteLines(text), cx);
        true
    }
}

impl PlainTextEditor {
    /// CodeMirror remembers whether the last clipboard write was linewise.
    /// A matching empty-selection paste inserts above each occupied line.
    pub(super) fn copy_selection(&mut self, cut: bool, cx: &mut Context<Self>) -> bool {
        let snapshot = self.input.session.snapshot();
        let doc = if self.is_source_mode() {
            None
        } else {
            self.structure()
        };
        let set = self.input.session.selections();
        let linewise = set.all_empty();
        if linewise && self.markdown.as_ref().is_some_and(|s| s.edge.is_some()) {
            // A virtual paragraph has no source line to cut.
            return true;
        }
        let mut includes_cell = false;
        let mut pieces = Vec::new();
        let mut edits: Vec<Edit> = Vec::new();
        for &s in set.ranges() {
            if s.is_empty() && !linewise {
                continue;
            }
            let mut range = s.bytes();
            let cell = doc.as_ref().and_then(|d| {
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
        let text = pieces.join("\n");
        self.markdown.as_mut().unwrap().copied_line =
            (linewise && !includes_cell).then(|| text.clone());
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if cut && !self.input.session.is_read_only() {
            if includes_cell && !set.is_multiple() {
                // A single cell uses the table command's column padding.
                let command = if linewise {
                    Command::DeleteLine
                } else {
                    Command::Delete { right: false }
                };
                return self.markdown_command(command, cx);
            }
            // An empty final line is copied, but has no bytes of its own.
            // An empty edit touching the preceding line is ambiguous.
            edits.retain(|e| !e.range.is_empty());
            self.clipboard_changes(edits, cx);
        }
        true
    }

    // Rebase cursor positions for cuts and for the linewise clipboard.
    // These edits are listed in document order and do not overlap.
    fn clipboard_changes(&mut self, edits: Vec<Edit>, cx: &mut Context<Self>) {
        let before = self.input.session.snapshot();
        let mut delta = 0isize;
        let mut index = 0;
        let result = self
            .input
            .session
            .selections()
            .map(|s| {
                let at = s.start();
                while index < edits.len() && edits[index].range.end.0 <= at {
                    let edit = &edits[index];
                    delta += edit.insert.len() as isize
                        - (edit.range.end.0 - edit.range.start.0) as isize;
                    index += 1;
                }
                let at = edits.get(index).map_or(at, |e| at.min(e.range.start.0));
                Selection::caret(at).shifted(delta)
            })
            .and_then(|selection_after| {
                self.input.session.apply_many(Transaction {
                    expected_revision: before.revision,
                    edits,
                    selection_after,
                    origin: Origin::Input,
                    history_group: HistoryGroup::Isolated,
                })
            });
        self.changed(before, result.map(Some), cx);
    }

    pub(super) fn insert_literal(&mut self, input: LiteralInput<'_>, cx: &mut Context<Self>) {
        let before = self.input.session.snapshot();
        let set = self.input.session.selections();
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
            self.finish::<()>(Err(EditorError::Overflow), cx);
            return;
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
            let eol = literal_eol(&before, line);
            let mut insert = value.replace('\n', eol);
            if linewise {
                insert.push_str(eol)
            }
            let target = Selection::caret(r.start + insert.len()).shifted(delta)?;
            delta += insert.len() as isize - r.len() as isize;
            edits.push(Edit::new(r, insert));
            Ok(target)
        });
        if linewise {
            self.clipboard_changes(edits, cx);
        } else {
            let result = after.and_then(|selection_after| {
                self.input.session.apply_many(Transaction {
                    expected_revision: before.revision,
                    edits,
                    selection_after,
                    origin: Origin::Input,
                    history_group: HistoryGroup::Isolated,
                })
            });
            self.changed(before, result.map(Some), cx);
        }
    }
}

pub(super) fn literal_eol(snapshot: &Snapshot, line: usize) -> &'static str {
    let rope = snapshot.text();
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
