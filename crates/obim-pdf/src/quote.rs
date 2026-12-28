//! Compare the native selection with a mapped passage and prepare a safe
//! Markdown blockquote and checked reference to the same words.
use crate::{
    Backend, Document, PdfFocus,
    text::{Span, TextPage},
};
use unicode_normalization::UnicodeNormalization;

pub const LIMIT: usize = 256 * 1024;

pub struct Prepared {
    pub focus: PdfFocus,
    pub selection: String,
    pub quote: String,
}

impl Prepared {
    pub fn new(
        book: &Document<impl Backend>,
        page: usize,
        text: &TextPage,
        span: Span,
        selected: Option<String>,
    ) -> Option<Self> {
        if selected.as_ref().is_some_and(|s| s.len() > LIMIT)
            || text.quads(span, true).len() > crate::MAX_QUADS
        {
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

#[cfg(test)]
mod tests {
    use super::{PdfFocus, blockquote, comparable_text};
    use crate::PdfReference;
    use obim_core::{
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
