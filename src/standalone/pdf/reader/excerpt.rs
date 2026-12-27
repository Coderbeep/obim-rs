//! One source of truth for the reader, clipboard and Knap. The worker
//! compares the native selection with the portable range before offering a
//! quote. A saved mark always supplies its own text, never an old selection.
use super::super::text::{Span, TextPage};
use super::*;
use obim_native_editor::markdown::{PdfFocus, PdfReference};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

pub(super) const LIMIT: usize = 256 * 1024;
pub(super) const COPY: &str = "Copy quote with reference";
pub(super) const NOTE: &str = "New reading note…";
pub(super) const NO_QUOTE: &str =
    "No exact quote available. Try a shorter selection or copy a reference.";
pub(super) const NO_COPY: &str = "This PDF doesn’t allow copying text.";

#[derive(Clone, PartialEq, Eq)]
pub(in crate::standalone) struct Excerpt {
    pub source: Source,
    pub path: String,
    pub page: u64,
    pub selection: String,
    pub quote: String,
    pub reference: String,
}

pub(super) struct Prepared {
    pub(super) focus: PdfFocus,
    selection: String,
    quote: String,
}

impl Prepared {
    pub(super) fn new(
        book: &engine::Book,
        page: usize,
        text: &TextPage,
        span: Span,
        selected: Option<String>,
    ) -> Option<Self> {
        if text.quads(span, true).len() > 2000 {
            return None;
        }
        let mapped = text.quote_text(span)?;
        let selection = if let Some(selected) = selected {
            if comparable_text(&selected) != comparable_text(&mapped) {
                return None;
            }
            selected
        } else {
            mapped
        };
        if selection.len() > LIMIT
            || selection.trim().is_empty()
            || selection
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
        {
            return None;
        }
        let quote = blockquote(&selection);
        let focus = book.quote_focus(page, text, span).ok()?;
        Some(Self {
            focus,
            selection,
            quote,
        })
    }
}

/// Ignore layout whitespace and typographic ligatures. Compatibility
/// normalization would also fold distinct numbers (x² and x2). Removing
/// spaces entirely could turn two measured values into one.
fn comparable_text(text: &str) -> String {
    let mut plain = String::new();
    for word in text.split_whitespace() {
        if !plain.is_empty() {
            plain.push(' ');
        }
        for c in word.nfc() {
            match c {
                'ﬀ' => plain.push_str("ff"),
                'ﬁ' => plain.push_str("fi"),
                'ﬂ' => plain.push_str("fl"),
                'ﬃ' => plain.push_str("ffi"),
                'ﬄ' => plain.push_str("ffl"),
                'ﬅ' | 'ﬆ' => plain.push_str("st"),
                _ => plain.push(c),
            }
        }
    }
    plain
}

/// Each physical line remains quoted, including blank lines. Escape the
/// Markdown that would otherwise create tasks, headings, links or embeds.
fn blockquote(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::new();
    for line in normalized.split('\n') {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("> ");
        let indent = line.len() - line.trim_start().len();
        let body = &line[indent..];
        let digits = body.bytes().take_while(u8::is_ascii_digit).count();
        for (i, c) in line.char_indices() {
            let marker = i == indent && matches!(c, '-' | '+' | '=');
            let ordered = digits > 0
                && i == indent + digits
                && matches!(c, '.' | ')')
                && (i + 1 == line.len() || line[i + 1..].starts_with(char::is_whitespace));
            if marker
                || ordered
                || "\\`*_[]#<>|~$^&".contains(c)
                || (matches!(c, '%' | '=') && line[i + 1..].starts_with(c))
            {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out
}

impl Picker {
    pub(super) fn can_capture(&self) -> bool {
        !self.stale
            && self.field.is_none()
            && self.preview.is_none()
            && (self.prepared.is_some() || self.preparing.is_some())
    }
}

impl Reader {
    pub(super) fn can_quote(&self, picker: &Picker) -> bool {
        self.error.is_none() && self.info.as_ref().is_some_and(|i| i.copy) && picker.can_capture()
    }

    pub(super) fn capture_status(&self) -> Option<&'static str> {
        if matches!(
            self.selection_action,
            Some(input::AfterSelection::Quote | input::AfterSelection::ReadingNote)
        ) || self
            .picker
            .as_ref()
            .is_some_and(|p| matches!(p.queued, Some(Tool::CopyQuote(_) | Tool::ReadingNote(_))))
        {
            return Some("Checking the selected passage…");
        }
        self.picker
            .as_ref()?
            .copying
            .as_ref()
            .map(|_| "Checking the PDF before copying…")
    }

    // A later explicit copy must win even if selection, quote validation
    // or an annotation's fallback text lookup is still in flight.
    pub(super) fn cancel_capture(&mut self) {
        self.panel.copying = None;
        self.passage.confirmation = None;
        self.selection_action = None;
        if let Some(picker) = &mut self.picker {
            picker.copying = None;
            if matches!(
                picker.queued,
                Some(Tool::Copy | Tool::CopyQuote(_) | Tool::ReadingNote(_))
            ) {
                picker.queued = None;
            }
        }
    }
}

impl AppView {
    // Copy dismisses the popover but the blue native selection stays
    // visible. A later shortcut must use it again, never a blank template.
    pub(super) fn restore_selection_picker(
        &mut self,
        id: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(reader) = self.pdf.readers.get(&id)
            && reader.picker.is_none()
            && reader.selecting.is_none()
            && !reader.selection.text.is_empty()
        {
            self.pdf_selection_actions(id, w, cx);
        }
    }

    // The global New Note from Template shortcut can arrive before PDF.js
    // finishes. Keep the action on this picker so Escape or reselection
    // cancels it rather than opening a blank, unrelated template.
    pub(in crate::standalone) fn wait_for_pdf_excerpt(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tasks.shown {
            return false;
        }
        let id = self.editor.entity_id();
        self.restore_selection_picker(id, w, cx);
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return false;
        };
        if reader.selecting.is_some() {
            reader.cancel_capture();
            reader.selection_action = Some(input::AfterSelection::ReadingNote);
            cx.notify();
            return true;
        }
        let Some(p) = &mut reader.picker else {
            // A multi-page selection already shows the single-page warning.
            return reader.selection.marks.len() > 1;
        };
        if p.field.is_some() {
            return false;
        }
        if reader.info.as_ref().is_none_or(|i| !i.copy) {
            p.error = Some(NO_COPY.into());
        } else if !p.can_capture() {
            p.error.get_or_insert_with(|| NO_QUOTE.into());
        } else if p.preparing.is_some() {
            p.queued = Some(Tool::ReadingNote(p.token));
        } else {
            return false;
        }
        cx.notify();
        true
    }

    pub(in crate::standalone) fn pdf_excerpt(&self) -> Option<Excerpt> {
        let reader = self.pdf.readers.get(&self.editor.entity_id())?;
        let picker = reader.picker.as_ref()?;
        if self.tasks.shown
            || !reader.mounted
            || self.pdf.writing.is_some()
            || reader.source != self.file.pdf.as_ref()?.source
            || !reader.can_quote(picker)
        {
            return None;
        }
        let prepared = picker.prepared.as_ref()?;
        let relative = Self::resource_key(&self.file, self.explorer.root()?)?;
        let path = relative.to_str()?;
        let page = picker.page as u64 + 1;
        Some(Excerpt {
            source: reader.source.clone(),
            path: path.to_owned(),
            page,
            selection: prepared.selection.clone(),
            quote: prepared.quote.clone(),
            reference: PdfReference::passage_link(path, page, Some(&prepared.focus))?,
        })
    }

    pub(super) fn capture_pdf_quote(
        &mut self,
        id: EntityId,
        token: Uuid,
        note: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.pdf.readers.get(&id).and_then(|r| r.picker.as_ref()) else {
            return;
        };
        if picker.token != token || picker.field.is_some() || picker.copying.is_some() {
            return;
        }
        let Some(excerpt) = self.pdf_excerpt() else {
            let picker = self
                .pdf
                .readers
                .get_mut(&id)
                .unwrap()
                .picker
                .as_mut()
                .unwrap();
            picker.error = Some(NO_QUOTE.into());
            cx.notify();
            return;
        };
        if note {
            self.show_templates(true, w, cx);
            return;
        }
        let job = cx.background_executor().spawn(async move {
            let result = excerpt
                .source
                .validate()
                .map(|_| format!("{}\n\n{}", excerpt.quote, excerpt.reference));
            (excerpt, result)
        });
        let picker = self
            .pdf
            .readers
            .get_mut(&id)
            .unwrap()
            .picker
            .as_mut()
            .unwrap();
        picker.copying = Some(cx.spawn_in(w, async move |app, cx| {
            let (excerpt, result) = job.await;
            let _ = app.update_in(cx, |app, w, cx| {
                let current = app.editor.entity_id() == id
                    && app.editor.read(cx).has_focus(w)
                    && app.pdf_excerpt().is_some_and(|p| p == excerpt);
                let Some(reader) = app.pdf.readers.get_mut(&id) else {
                    return;
                };
                let Some(picker) = reader.picker.as_mut().filter(|p| p.token == token) else {
                    return;
                };
                picker.copying = None;
                if !current {
                    reader.passage.notice =
                        Some("Copy cancelled. Select the passage and try again.".into());
                    cx.notify();
                    return;
                }
                match result {
                    Ok(markdown) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(markdown));
                        reader.dismiss_picker();
                        // Expire only this confirmation. A newer selection or
                        // passage owns its own task, and warnings stay visible.
                        let timer = cx
                            .background_executor()
                            .timer(std::time::Duration::from_secs(3));
                        reader.passage.confirmation = Some(cx.spawn(async move |app, cx| {
                            timer.await;
                            let _ = app.update(cx, |app, cx| {
                                if let Some(reader) = app.pdf.readers.get_mut(&id) {
                                    reader.passage.confirmation = None;
                                    cx.notify();
                                }
                            });
                        }));
                    }
                    Err(_) => {
                        picker.error = Some("The PDF changed. Reopen it before copying.".into())
                    }
                }
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{PdfFocus, PdfReference, blockquote, comparable_text};
    use obim_native_editor::{
        Session,
        markdown::{Kind, Markdown},
    };

    #[test]
    fn quote_comparison_preserves_meaningful_distinctions() {
        for (a, b) in [
            ("x²", "x2"),
            ("1 2", "12"),
            ("①", "1"),
            ("re-sign", "resign"),
        ] {
            assert_ne!(comparable_text(a), comparable_text(b));
        }
        assert_eq!(
            comparable_text("ﬃ \n caﬀe\u{301}"),
            comparable_text("ffi caffé")
        );
        assert_eq!(blockquote("1.\n1)\n3.14"), "> 1\\.\n> 1\\)\n> 3.14");
    }

    #[test]
    fn literal_quote_cannot_create_links_tasks_or_metadata() {
        let selection = "1.00\r\n\r\n- [ ] #proposal\n---\n[[Private.pdf#page=1&selection=0,0,0,5|fake]]\n![img](https://example.org/a)\n> raw *text* $value\n1. list";
        let quote = blockquote(selection);
        assert!(quote.starts_with("> 1.00\n> \n> \\- \\[ \\]"));
        let doc = Markdown::parse(&Session::new("draft".into(), &quote).snapshot());
        assert!(doc.headings.is_empty());
        assert!(doc.lines.iter().all(|l| l.item.is_none()));
        assert!(
            !doc.spans
                .iter()
                .any(|s| matches!(s.kind, Kind::Link { .. }))
        );
        assert_eq!(blockquote("1.00\n2.70 × 4"), "> 1.00\n> 2.70 × 4");
        assert_eq!(blockquote("x-\nray"), "> x-\n> ray");
    }

    #[test]
    fn quote_link_round_trips_without_losing_the_folder_or_check() {
        let focus = PdfFocus::Quote {
            start: (0, 3),
            end: (1, 5),
            check: [0xab; 16],
        };
        for path in ["A/Report.pdf", "B/Report.pdf", "Study 45% [A] #2/Paper.pdf"] {
            let link = PdfReference::passage_link(path, 3, Some(&focus)).unwrap();
            let doc = Markdown::parse(&Session::new("draft".into(), &link).snapshot());
            let target = doc
                .spans
                .iter()
                .enumerate()
                .find_map(|(i, _)| doc.resource_target(i, &[]))
                .unwrap();
            let decoded = PdfReference::parse(target.destination).unwrap();
            assert_eq!(decoded.path, path);
            assert_eq!(decoded.focus.as_ref(), Some(&focus));
            if let Some(prefix) = path.strip_suffix(".pdf")
                && !path.contains('#')
            {
                assert!(link.ends_with(&format!("|{prefix}, p. 3]]")));
            }
        }
        let check = "ab".repeat(16);
        for params in [
            format!("obim-quote={check}"),
            format!("annotation=2R&obim-quote={check}"),
            "selection=0,3,1,5&obim-quote=123".into(),
            format!("selection=0,3,1,5&obim-quote={check}&obim-quote={check}"),
            format!("selection=1,5,0,3&obim-quote={check}"),
        ] {
            assert!(PdfReference::parse(&format!("A.pdf#page=1&{params}")).is_none());
        }
    }
}
