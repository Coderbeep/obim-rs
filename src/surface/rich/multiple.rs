//! Selection gestures for the text editor. The Find field and the
//! independent rectangular table selection keep their own input models.
use super::*;

#[derive(Clone, Copy)]
enum Movement {
    Character,
    Word,
    Line,
    VisualLine,
    Document,
    Vertical,
    Page,
    Add,
}

impl PlainTextEditor {
    pub(in crate::surface) fn multiple_key(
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
        let multiple = self.input.session.selections().is_multiple();
        if m.platform
            && !m.alt
            && !m.control
            && matches!((key, m.shift), ("d", false) | ("l", true))
        {
            let selected = self.input.session.select_occurrence(key == "l");
            let target = selected
                .as_ref()
                .ok()
                .and_then(|r| r.as_ref())
                .map(|r| TextPoint::new(r.end, Affinity::Right));
            self.preferred_x = None;
            self.finish(selected, cx);
            // Cmd-D adds a secondary range. Scroll to that new match
            // while the first range remains primary, as in CodeMirror.
            self.reveal_target = target;
            return true;
        }
        let add = m.control && m.alt && !m.platform && matches!(key, "up" | "down");
        if !multiple && !add {
            return false;
        }
        if key == "escape" && !self.find_open {
            let result = self.input.session.select(
                self.input.session.snapshot().revision,
                self.input.session.selection(),
            );
            self.finish(result, cx);
            return true;
        }
        let deleting = matches!(key, "backspace" | "delete");
        let (movement, right) = match (key, m.platform, m.alt, m.control) {
            ("backspace" | "delete", true, false, false) => (Movement::VisualLine, key == "delete"),
            ("up" | "down", false, true, true) => (Movement::Add, key == "down"),
            ("up" | "down", false, false, false) | ("n" | "p", false, false, true) => {
                (Movement::Vertical, matches!(key, "down" | "n"))
            }
            ("pageup" | "pagedown", false, false, false)
            | ("up" | "down" | "v", false, false, true) => {
                (Movement::Page, matches!(key, "pagedown" | "down" | "v"))
            }
            ("home" | "end" | "up" | "down", true, false, false) => {
                (Movement::Document, matches!(key, "down" | "end"))
            }
            ("a" | "e", false, false, true) => (Movement::Line, key == "e"),
            ("left" | "right", true, false, false) | ("home" | "end", false, false, false) => {
                (Movement::VisualLine, matches!(key, "right" | "end"))
            }
            ("left" | "right", false, true, false) => (Movement::Word, key == "right"),
            ("left" | "right", false, false, false) | ("b" | "f", false, false, true) => {
                (Movement::Character, matches!(key, "right" | "f"))
            }
            _ => return false,
        };
        let snapshot = self.input.session.snapshot();
        let before = self.input.session.selections().clone();
        let bounds = self
            .viewport
            .borrow()
            .bounds
            .unwrap_or_else(|| Bounds::new(Point::default(), size(px(800.), px(600.))));
        let base_width = zoom::base_px(bounds.size.width);
        let frame = self
            .markdown
            .as_mut()
            .unwrap()
            .frame(&self.input, &self.list, window);
        let mut goals = BTreeMap::new();
        let mut primary = before.primary_index();
        let mut result = if add {
            before.ranges().to_vec()
        } else {
            Vec::with_capacity(before.ranges().len())
        };
        let mut step = |point: TextPoint| -> Option<TextPoint> {
            let at = point.offset.0;
            let position = |v| TextPoint::new(v, Affinity::Right);
            let toward_edge = || position(if right { snapshot.len_bytes() } else { 0 });
            if matches!(movement, Movement::Document) {
                return Some(toward_edge());
            }
            let Some(frame) = &frame else {
                return literal_step(&snapshot, at, movement, right).map(position);
            };
            let doc = &frame.doc;
            let row = doc.line_at(at);
            let rich = frame.mode == EditorMode::Markdown;
            let dest = match movement {
                Movement::Character => {
                    if rich && let Some(next) = cell_step(doc, at, right) {
                        return Some(position(next));
                    }
                    position(crate::input::grapheme_boundary(snapshot.text(), at, right).ok()?)
                }
                Movement::Word => position(doc.group_boundary(at, right, false)),
                Movement::Line => {
                    let r = doc.table_at(at).filter(|_| rich).map_or_else(
                        || doc.lines[row].range.clone(),
                        |(t, i, c)| t.content(doc, i, c),
                    );
                    position(if right { r.end } else { r.start })
                }
                Movement::VisualLine => frame.row(row, base_width).edge(point, right)?,
                Movement::Add | Movement::Vertical | Movement::Page => {
                    let x = self
                        .column_goals
                        .get(&at)
                        .copied()
                        .or_else(|| frame.row(row, base_width).position(point).map(|p| p.x))?;
                    let target = if matches!(movement, Movement::Page) {
                        frame.page_target(point, x, right, bounds)
                    } else {
                        frame.adjacent(point, x, right, base_width)
                    };
                    let next = if add {
                        target?
                    } else {
                        target.unwrap_or_else(toward_edge)
                    };
                    if add {
                        goals.insert(at, x);
                    }
                    goals.insert(next.offset.0, x);
                    next
                }
                Movement::Document => unreachable!(),
            };
            Some(dest)
        };
        for (i, &s) in before.ranges().iter().enumerate() {
            if deleting {
                if !s.is_empty() {
                    result.push(s);
                    continue;
                }
                let mut target = step(s.head).unwrap_or(s.head);
                if target.offset == s.head.offset
                    && !frame.as_ref().is_some_and(|f| {
                        f.mode == EditorMode::Markdown && f.doc.table_at(s.start()).is_some()
                    })
                    && let Ok(at) =
                        crate::input::grapheme_boundary(snapshot.text(), s.start(), right)
                {
                    target = TextPoint::new(at, Affinity::Right);
                }
                result.push(s.moved(target, true));
            } else if add {
                if let Some(head) = step(s.head) {
                    let anchor = if s.is_empty() {
                        head
                    } else {
                        step(s.anchor).unwrap_or(head)
                    };
                    if i == before.primary_index() {
                        primary = result.len();
                    }
                    result.push(Selection { anchor, head });
                }
            } else {
                let target = if !m.shift
                    && !s.is_empty()
                    && matches!(movement, Movement::Character | Movement::Word)
                {
                    TextPoint::new(if right { s.end() } else { s.start() }, Affinity::Right)
                } else {
                    step(s.head).unwrap_or(s.head)
                };
                result.push(s.moved(target, m.shift));
            }
        }
        let selection = SelectionSet::new(result, primary);
        if deleting {
            let result = selection.and_then(|targets| self.input.delete_ranges(&targets));
            self.changed(snapshot, result.map(Some), cx);
            return true;
        }
        let result =
            selection.and_then(|set| self.input.session.select_many(snapshot.revision, set));
        self.preferred_x = None;
        self.finish(result, cx);
        self.column_goals = goals;
        true
    }
}

// The large-document fallback has no rich frame. Keep navigation on
// grapheme boundaries even for CRLF, emoji sequences and combining marks.
fn literal_step(snapshot: &Snapshot, at: usize, movement: Movement, right: bool) -> Option<usize> {
    let rope = snapshot.text();
    let line = rope.byte_to_line(at);
    let start = rope.line_to_byte(line);
    let value = rope.line(line).to_string();
    let body = value.trim_end_matches(['\r', '\n']);
    let local = (at - start).min(body.len());
    match movement {
        Movement::Character => crate::input::grapheme_boundary(rope, at, right).ok(),
        Movement::Word => {
            let mut breaks = body.split_word_bound_indices();
            if right {
                breaks
                    .find(|(i, _)| *i > local)
                    .map(|(i, _)| start + i)
                    .or(Some(start + body.len()))
            } else {
                breaks
                    .rev()
                    .find(|(i, _)| *i < local)
                    .map(|(i, _)| start + i)
                    .or(Some(start))
            }
        }
        Movement::Line | Movement::VisualLine => {
            Some(if right { start + body.len() } else { start })
        }
        _ => {
            let distance = if matches!(movement, Movement::Page) {
                20
            } else {
                1
            };
            let next = if right {
                (line + distance).min(rope.len_lines() - 1)
            } else {
                line.saturating_sub(distance)
            };
            if next == line {
                return None;
            }
            let col = body[..local].graphemes(true).count();
            let raw = rope.line(next).to_string();
            let text = raw.trim_end_matches(['\r', '\n']);
            Some(
                rope.line_to_byte(next)
                    + text
                        .grapheme_indices(true)
                        .nth(col)
                        .map_or(text.len(), |(i, _)| i),
            )
        }
    }
}

fn cell_step(doc: &Markdown, at: usize, right: bool) -> Option<usize> {
    if let Some(r) = doc.cell_unit(at, right) {
        return Some(if right { r.end } else { r.start });
    }
    let (t, row, col) = doc.table_at(at)?;
    let content = t.content(doc, row, col);
    let last = t.alignments.len() - 1;
    if right && at >= content.end {
        let (r, c) = if col == last {
            let Some(next) = t.next_row(row, false) else {
                return Some(doc.lines.get(t.lines.end).map_or(at, |l| l.range.start));
            };
            (next, 0)
        } else {
            (row, col + 1)
        };
        return Some(t.content(doc, r, c).start);
    }
    if !right && at <= content.start {
        let (r, c) = if col == 0 {
            let Some(prev) = t.next_row(row, true) else {
                return Some(
                    t.lines
                        .start
                        .checked_sub(1)
                        .map_or(at, |i| doc.lines[i].range.end),
                );
            };
            (prev, last)
        } else {
            (row, col - 1)
        };
        return Some(t.content(doc, r, c).end);
    }
    None
}

impl Frame {
    pub(super) fn adjacent(
        &self,
        head: TextPoint,
        x: Pixels,
        down: bool,
        width: Pixels,
    ) -> Option<TextPoint> {
        let mut index = self.doc.line_at(head.offset.0);
        let row = self.row(index, width);
        let mut target = row.adjacent(head, x, down);
        while target.is_none() {
            if down && index + 1 >= self.doc.lines.len() || !down && index == 0 {
                break;
            }
            index = if down { index + 1 } else { index - 1 };
            let other = self.row(index, width);
            if other.hidden {
                continue;
            }
            target = Some(other.hit(point(x, px(if down { 0. } else { other.height }))));
        }
        target
    }
    pub(super) fn page_target(
        &self,
        head: TextPoint,
        x: Pixels,
        down: bool,
        bounds: Bounds<Pixels>,
    ) -> Option<TextPoint> {
        let base_width = zoom::base_px(bounds.size.width);
        let mut line = self.doc.line_at(head.offset.0);
        let mut row = self.row(line, base_width);
        let p = row.position(head)?;
        let dy = (zoom::base(bounds.size.height) - row.caret_height(head) * 1.5).max(1.);
        let mut y = zoom::base(p.y) + if down { dy } else { -dy };
        while y < 0. && line > 0 {
            line -= 1;
            row = self.row(line, base_width);
            y += row.height;
        }
        while y >= row.height && line + 1 < self.doc.lines.len() {
            y -= row.height;
            line += 1;
            row = self.row(line, base_width);
        }
        let target = if y < 0. {
            TextPoint::new(0, Affinity::Right)
        } else if y >= row.height {
            TextPoint::new(self.doc.source.len(), Affinity::Right)
        } else {
            row.hit(point(x, px(y)))
        };
        Some(target)
    }
}
