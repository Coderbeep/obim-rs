//! Native shortcuts shared with CodeMirror's macOS keymap. Resolve wrapped
//! movement against the current frame and all edits against its source.
use super::*;

impl PlainTextEditor {
    pub(in crate::surface) fn editing_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.markdown.is_none() || self.input.held() {
            return false;
        }
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        let selection = self.input.session.selection();
        let head = selection.head;
        let at = head.offset.0;
        let command = match (key, m.platform, m.alt, m.control) {
            ("up" | "down", false, true, false) => Command::MoveLine {
                down: key == "down",
                copy: m.shift,
            },
            ("k", true, false, false) if m.shift => Command::DeleteLine,
            ("enter", true, false, false) if !m.shift => Command::BlankLine,
            ("l", false, false, true) => Command::SelectLine,
            ("o", false, false, true) => Command::SplitLine,
            ("t", false, false, true) => Command::Transpose,
            ("k", false, false, true) => Command::DeleteLineEnd { right: true },
            ("d" | "h", false, false, true) => Command::Delete { right: key == "d" },
            ("h", false, true, true) => Command::DeleteWord { right: false },
            ("backspace" | "delete", false, true, false) => Command::DeleteWord {
                right: key == "delete",
            },
            ("backspace" | "delete", true, false, false) => {
                let right = key == "delete";
                if let Some(point) = self.rich_edge(head, right)
                    && point.offset != head.offset
                {
                    Command::DeleteTo(point.offset.0)
                } else {
                    Command::DeleteLineEnd { right }
                }
            }
            ("[" | "]", false, false, true) => {
                if key == "]" {
                    Command::Indent
                } else {
                    Command::Outdent
                }
            }
            ("a" | "e", false, false, true) => {
                let Some(doc) = self.structure() else {
                    return false;
                };
                let r = doc
                    .table_at(at)
                    .filter(|_| !self.is_source_mode())
                    .map_or_else(
                        || doc.lines[doc.line_at(at)].range.clone(),
                        |(t, i, c)| t.content(&doc, i, c),
                    );
                let result = self
                    .input
                    .select(if key == "e" { r.end } else { r.start }, m.shift);
                self.preferred_x = None;
                self.finish(result, cx);
                return true;
            }
            ("b" | "f", false, false, true) => {
                let right = key == "f";
                if self.input.range().is_empty()
                    && !m.shift
                    && !self.is_source_mode()
                    && self.cross_cell(right, cx)
                {
                    return true;
                }
                let r = if let Some(unit) = self.structure().and_then(|d| d.cell_unit(at, right)) {
                    self.input
                        .select(if right { unit.end } else { unit.start }, m.shift)
                } else {
                    self.input.move_horizontal(right, m.shift)
                };
                self.preferred_x = None;
                self.finish(r, cx);
                return true;
            }
            ("p" | "n", false, false, true) => {
                self.visual_move(key == "n", m.shift, false, window, cx);
                return true;
            }
            ("pageup" | "pagedown", false, false, false)
            | ("up" | "down" | "v", false, false, true) => {
                return self.page(
                    matches!(key, "pagedown" | "down" | "v"),
                    m.shift,
                    window,
                    cx,
                );
            }
            ("left" | "right", false, true, false) => {
                let Some(doc) = self.structure() else {
                    return false;
                };
                let right = key == "right";
                let r = self.input.range();
                let target = if !m.shift && !r.is_empty() {
                    if right { r.end } else { r.start }
                } else {
                    doc.group_boundary(at, right, false)
                };
                let result = self.input.select(target, m.shift);
                self.preferred_x = None;
                self.finish(result, cx);
                return true;
            }
            ("escape", false, false, false)
                if !self.find_open && !self.input.range().is_empty() =>
            {
                let result = self.input.select_point(head, false);
                self.finish(result, cx);
                return true;
            }
            _ => return false,
        };
        self.markdown_command(command, cx)
    }

    fn page(
        &mut self,
        down: bool,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = &mut self.markdown else {
            return false;
        };
        let Some(frame) = state.frame(&self.input, &self.list, window) else {
            return false;
        };
        let Some(bounds) = self.viewport.borrow().bounds else {
            return false;
        };
        let line = frame.doc.line_at(frame.head.offset.0);
        let row = frame.row(line, zoom::base_px(bounds.size.width));
        let Some(p) = row.position(frame.head) else {
            return false;
        };
        let x = *self.preferred_x.get_or_insert(p.x);
        let Some(target) = frame.page_target(frame.head, x, down, bounds) else {
            return false;
        };
        let r = self.input.select_point(target, extend);
        self.finish(r, cx);
        true
    }
}
