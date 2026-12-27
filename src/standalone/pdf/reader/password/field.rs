//! Single-line input without an editor, undo history, text diagnostics,
//! accessibility value or clipboard export. Text services only see bullets.
use super::{Password, *};
use std::ops::Range;
use zeroize::Zeroizing;

pub(super) struct Field {
    pub focus: FocusHandle,
    value: Password,
    selection: Range<usize>,
    marked: Option<Range<usize>>,
    pub invalid: bool,
}

impl Field {
    pub fn new(cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle(),
            value: Password::default(),
            selection: 0..0,
            marked: None,
            invalid: false,
        }
    }

    pub fn active(&self) -> bool {
        !self.value.text().is_empty() || self.invalid
    }

    pub fn ready(&self) -> bool {
        !self.value.text().is_empty() && !self.invalid && self.marked.is_none()
    }

    pub fn composing(&self) -> bool {
        self.marked.is_some()
    }

    pub fn take(&mut self) -> Password {
        self.selection = 0..0;
        self.marked = None;
        self.invalid = false;
        std::mem::take(&mut self.value)
    }

    fn len(&self) -> usize {
        self.value.text().encode_utf16().count()
    }

    fn byte(&self, n: usize) -> Option<usize> {
        let mut units = 0;
        for (byte, c) in self.value.text().char_indices() {
            if n == units {
                return Some(byte);
            }
            units += c.len_utf16();
            if units > n {
                return None;
            }
        }
        (units == n).then(|| self.value.text().len())
    }

    fn range(&self, range: Range<usize>) -> Option<Range<usize>> {
        (range.start <= range.end).then_some(self.byte(range.start)?..self.byte(range.end)?)
    }

    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        mark: bool,
        selected: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection.clone());
        let Some(bytes) = self.range(range.clone()) else {
            return;
        };
        let start = range.start;
        self.invalid = !self.value.replace(bytes, text);
        if !self.invalid {
            let end = start + text.encode_utf16().count();
            self.marked = (mark && start != end).then_some(start..end);
            self.selection = selected
                .filter(|s| s.end <= end - start)
                .map(|s| start + s.start..start + s.end)
                .filter(|s| self.range(s.clone()).is_some())
                .unwrap_or(end..end);
            w.notify_text_input_changed(&self.focus);
        }
        cx.notify();
    }

    pub fn edit(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let range = self.selection.clone();
        let length = self.len();
        let prev = || {
            (0..range.start)
                .rev()
                .find(|&n| self.byte(n).is_some())
                .unwrap_or(0)
        };
        let next = || {
            (range.end + 1..=length)
                .find(|&n| self.byte(n).is_some())
                .unwrap_or(length)
        };
        match key {
            "cmd-c" | "cmd-x" | "cmd-z" | "cmd-shift-z" => return true,
            "cmd-a" => self.selection = 0..length,
            "cmd-v" => {
                if let Some(item) = cx.read_from_clipboard() {
                    self.paste(item, w, cx);
                }
                return true;
            }
            "backspace" | "delete" => {
                let bytes = if !range.is_empty() {
                    range
                } else if key == "backspace" {
                    prev()..range.start
                } else {
                    range.end..next()
                };
                self.replace(Some(bytes), "", false, None, w, cx);
                return true;
            }
            "left" | "right" | "home" | "end" => {
                let at = match key {
                    "home" => 0,
                    "end" => length,
                    "left" if range.is_empty() => prev(),
                    "left" => range.start,
                    _ if range.is_empty() => next(),
                    _ => range.end,
                };
                self.selection = at..at;
            }
            _ => return false,
        }
        w.notify_text_selection_changed(&self.focus);
        cx.notify();
        true
    }

    pub fn masked(&self, p: Palette, width: f32) -> Div {
        let selection = self.selection.clone();
        let len = self.len();
        let max = ((width - 26.) / 10.).max(1.) as usize;
        let start = selection.end.saturating_sub(max);
        let end = (start + max).min(len);
        let left = selection.start.saturating_sub(start);
        let selected = selection.len().min(max);
        let right = end.saturating_sub(selection.end);
        div()
            .flex()
            .items_center()
            .overflow_hidden()
            .text_size(px(15.))
            .when(len == 0, |el| {
                el.text_size(px(13.))
                    .text_color(rgb(p.muted))
                    .child("Password")
            })
            .when(len > 0, |el| {
                el.child("•".repeat(left))
                    .child(div().bg(rgba(0x418cff44)).child("•".repeat(selected)))
                    .child(div().h(px(15.)).w(px(1.)).bg(rgb(p.ring)))
                    .child("•".repeat(right))
            })
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        self.range(range.clone())?;
        let count = range.len();
        *actual = Some(range);
        Some("•".repeat(count))
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.len())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.selection.clone(),
            reversed: false,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.range(range.clone()).is_some() {
            self.selection = range;
            w.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone()
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(range, text, false, None, w, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(range, text, true, selected, w, cx);
    }
    fn paste(&mut self, item: ClipboardItem, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            let text = Zeroizing::new(text);
            self.replace(None, &text, false, None, w, cx);
        }
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> TextInputConfiguration {
        TextInputConfiguration {
            autocorrect: false,
            autocapitalize: Autocapitalize::None,
            suggestions: false,
            input_action: TextInputAction::Done,
        }
    }
}
