//! Only explicit spreadsheet clipboard formats opt in to table conversion.
//! Count UTF-16 code units for padding and safety limits, as in @obim/editor.
const MAX_UNITS: usize = 2_000_000;
const MAX_CELLS: usize = 10_000;

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Clipboard {
    pub text: String,
    pub html: Option<String>,
    pub tsv: Option<String>,
    pub csv: Option<String>,
}

impl Clipboard {
    pub fn fallback(&self) -> &str {
        if self.text.is_empty() {
            self.tsv
                .as_deref()
                .or(self.csv.as_deref())
                .unwrap_or_default()
        } else {
            &self.text
        }
    }

    pub fn markdown_table(&self) -> Option<String> {
        if let Some(html) = &self.html {
            // An unrecognized rich selection may contain surrounding prose.
            // Never drop that prose by retrying with a lower priority type.
            #[cfg(feature = "markdown-editor")]
            return from_html(html).and_then(format);
            #[cfg(not(feature = "markdown-editor"))]
            {
                let _ = html;
                return None;
            }
        }
        let (text, delimiter) = if let Some(text) = &self.tsv {
            (text, '\t')
        } else {
            (self.csv.as_ref()?, ',')
        };
        let rows = delimited(text, delimiter)?;
        if delimiter == ',' && rows.iter().any(|row| row.len() < 2) {
            return None;
        }
        format(rows)
    }
}

fn within_budget(s: &str) -> bool {
    s.len() <= MAX_UNITS * 3 && s.encode_utf16().count() <= MAX_UNITS
}

// Quoted newlines, doubled quotes, and bare CR are supported. A dangling
// quote or junk after a closing quote leaves the clipboard intact.
fn delimited(text: &str, delimiter: char) -> Option<Vec<Vec<String>>> {
    if !within_budget(text) || !text.contains(delimiter) {
        return None;
    }
    let mut chars = text.chars().peekable();
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut remaining = MAX_CELLS;
    while let Some(c) = chars.next() {
        if quoted {
            if c != '"' {
                cell.push(c);
            } else if chars.next_if_eq(&'"').is_some() {
                cell.push('"');
            } else if chars
                .peek()
                .is_none_or(|&n| n == delimiter || matches!(n, '\r' | '\n'))
            {
                quoted = false;
            } else {
                return None;
            }
        } else if c == '"' && cell.is_empty() {
            quoted = true;
        } else if c == delimiter || matches!(c, '\n' | '\r') {
            remaining = remaining.checked_sub(1)?;
            row.push(std::mem::take(&mut cell));
            if c != delimiter {
                rows.push(std::mem::take(&mut row));
                if c == '\r' {
                    chars.next_if_eq(&'\n');
                }
            }
        } else {
            cell.push(c);
        }
    }
    if quoted {
        return None;
    }
    row.push(cell);
    rows.push(row);
    while rows.last().is_some_and(|r| r.len() == 1 && r[0].is_empty()) {
        rows.pop();
    }
    Some(rows)
}

// ECMAScript trim includes a leading spreadsheet BOM and excludes NEL.
pub(super) fn trimmed(text: &str) -> &str {
    text.trim_matches(|c: char| c == '\u{feff}' || c != '\u{85}' && c.is_whitespace())
}

fn escape(text: &str) -> String {
    let mut result = String::new();
    let mut chars = trimmed(text).chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '\\' | '\x60' | '*' | '_' | '[' | ']' | '|' => {
                result.push('\\');
                result.push(c)
            }
            '\r' | '\n' => {
                if c == '\r' {
                    chars.next_if_eq(&'\n');
                }
                result.push_str("<br>");
            }
            _ => result.push(c),
        }
    }
    result
}

fn format(mut rows: Vec<Vec<String>>) -> Option<String> {
    let columns = rows.iter().map(Vec::len).max()?;
    if rows.len() < 2 || rows.iter().any(Vec::is_empty) || columns * rows.len() > MAX_CELLS {
        return None;
    }
    let mut widths = vec![3; columns];
    for row in &mut rows {
        for (cell, width) in row.iter_mut().zip(&mut widths) {
            *cell = escape(cell);
            *width = (*width).max(cell.encode_utf16().count());
        }
    }
    let line_length = 2 + widths.iter().sum::<usize>() + columns * 3;
    if line_length * (rows.len() + 1) > MAX_UNITS {
        return None;
    }
    rows.insert(1, widths.iter().map(|n| "-".repeat(*n)).collect());
    let mut result = String::with_capacity(line_length * rows.len());
    for row in rows {
        if !result.is_empty() {
            result.push('\n');
        }
        result.push('|');
        for (col, width) in widths.iter().enumerate() {
            let text = row.get(col).map_or("", String::as_str);
            result.push(' ');
            result.push_str(text);
            result.extend(std::iter::repeat_n(
                ' ',
                width - text.encode_utf16().count(),
            ));
            result.push_str(" |");
        }
    }
    Some(result)
}

#[cfg(feature = "markdown-editor")]
fn from_html(html: &str) -> Option<Vec<Vec<String>>> {
    use scraper::{ElementRef, Html, Node};
    if !within_budget(html)
        || !html
            .as_bytes()
            .windows(6)
            .any(|s| s.eq_ignore_ascii_case(b"<table"))
    {
        return None;
    }
    // Parse an inert fragment. No browser, resource fetch or script execution.
    let doc = Html::parse_fragment(html);
    let root = doc.root_element();
    let mut tables = root
        .descendent_elements()
        .filter(|e| e.value().name() == "table");
    let table = tables.next()?;
    if tables.next().is_some() {
        return None;
    }
    let mut pending = root.children().collect::<Vec<_>>();
    while let Some(node) = pending.pop() {
        match node.value() {
            Node::Element(e) => match e.name() {
                "table" | "head" | "meta" | "link" | "style" | "title" => continue,
                "img" | "video" | "audio" | "iframe" | "object" | "embed" | "svg" | "canvas"
                | "hr" | "input" | "button" => return None,
                _ => pending.extend(node.children()),
            },
            Node::Text(s) if !trimmed(s).is_empty() => return None,
            _ => {}
        }
    }
    let mut rows = Vec::new();
    let mut remaining = MAX_CELLS;
    let mut ordered = table
        .descendent_elements()
        .filter(|e| e.value().name() == "tr")
        .take(MAX_CELLS + 1)
        .collect::<Vec<_>>();
    if ordered.len() > MAX_CELLS {
        return None;
    }
    // HTMLTableElement.rows places headers first and footers last.
    ordered.sort_by_key(|row| {
        match row
            .parent()
            .and_then(ElementRef::wrap)
            .map(|p| p.value().name())
        {
            Some("thead") => 0,
            Some("tfoot") => 2,
            _ => 1,
        }
    });
    for row in ordered {
        let mut cells = Vec::new();
        for cell in row
            .child_elements()
            .filter(|c| matches!(c.value().name(), "td" | "th"))
        {
            remaining = remaining.checked_sub(1)?;
            for attr in ["rowspan", "colspan"] {
                if cell
                    .attr(attr)
                    .is_some_and(|s| spanning(s, attr == "rowspan"))
                {
                    return None;
                }
            }
            let mut value = String::new();
            for node in cell.descendants() {
                match node.value() {
                    Node::Text(text) => value.push_str(text),
                    Node::Element(e) if e.name() == "br" => value.push('\n'),
                    _ => {}
                }
            }
            cells.push(value)
        }
        rows.push(cells);
    }
    Some(rows)
}

// Reflect HTMLTableCellElement's unsigned attributes. Invalid values default
// to one. Zero is meaningful for rowSpan only (the remaining row group).
#[cfg(feature = "markdown-editor")]
fn spanning(value: &str, row: bool) -> bool {
    let value = value.trim_start_matches([' ', '\n', '\r', '\t', '\x0c']);
    let value = value.strip_prefix('+').unwrap_or(value);
    let digits = &value[..value.bytes().take_while(u8::is_ascii_digit).count()];
    match digits.trim_start_matches('0') {
        "" => row && !digits.is_empty(),
        "1" => false,
        _ => true,
    }
}
