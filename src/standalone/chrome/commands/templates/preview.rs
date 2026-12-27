//! A read-only excerpt. Use the editor's Markdown projection without loading
//! resources, following links or creating interactive editor controls.
use super::*;
use obim_native_editor::markdown::{Block, DisplayLine, Markdown, Style as Mark};

const MAX_BYTES: usize = 12_000;
const MAX_LINES: usize = 160;
const MAX_LINE_BYTES: usize = 2_048;

fn excerpt(content: &str) -> &str {
    // Limit the input before looking for breaks, even for one enormous line.
    let prefix = &content[..content.floor_char_boundary(MAX_BYTES.min(content.len()))];
    let mut end = 0;
    let mut lines = 0;
    let breaks = ['\r', '\n', '\x0b', '\x0c', '\u{85}', '\u{2028}', '\u{2029}'];
    for line in prefix.split_inclusive(breaks) {
        if line == "\n" && prefix[..end].ends_with('\r') {
            end += 1;
            continue;
        }
        if lines == MAX_LINES {
            break;
        }
        lines += 1;
        if line.len() > MAX_LINE_BYTES {
            end += line.floor_char_boundary(MAX_LINE_BYTES);
            break;
        }
        end += line.len();
    }
    &prefix[..end]
}

fn duplicate_title(doc: &Markdown, title: Option<&str>) -> Option<usize> {
    let title = title?.trim();
    let index =
        doc.lines.iter().enumerate().position(|(i, line)| {
            line.block != Block::Metadata && !doc.text(i).trim().is_empty()
        })?;
    let Block::Heading(id) = doc.lines[index].block else {
        return None;
    };
    let heading = &doc.headings[id];
    let text = doc.text(index).trim_start().strip_prefix("# ")?;
    (heading.level == 1 && !title.is_empty() && text.trim() == title).then_some(index)
}

fn styled(line: DisplayLine, p: Palette) -> StyledText {
    let highlights = line.decorations.into_iter().filter_map(|decoration| {
        let mut style = HighlightStyle::default();
        match decoration.style {
            Mark::Bold | Mark::Callout => style.font_weight = Some(FontWeight::SEMIBOLD),
            Mark::Italic => style.font_style = Some(FontStyle::Italic),
            Mark::Link => style.color = Some(rgb(p.accent).into()),
            Mark::Code => style.background_color = Some(rgb(p.hover).into()),
            Mark::Strike => {
                style.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                })
            }
            _ => return None,
        }
        Some((decoration.display, style))
    });
    StyledText::new(line.text).with_highlights(gpui::combine_highlights(highlights, []))
}

fn code(base: Div) -> Div {
    base.font_family("Menlo")
        .text_size(px(13.))
        .line_height(px(20.))
}

fn line(doc: &Markdown, index: usize, p: Palette) -> Div {
    let line = &doc.lines[index];
    let text = doc.text(index);
    let mut base = div().w_full().min_w_0().flex_shrink_0();
    match line.block {
        Block::Metadata => {
            base = base.text_size(px(13.)).line_height(px(20.));
            if let Some((key, value)) = text.split_once(": ") {
                return base
                    .flex()
                    .gap(px(10.))
                    .child(div().text_color(rgb(p.muted)).child(key.to_owned()))
                    .child(div().min_w_0().flex_1().child(value.to_owned()));
            }
            return base.text_color(rgb(p.label)).child(text.to_owned());
        }
        Block::Heading(id) if doc.headings[id].level == 1 => {
            base = base
                .text_size(px(26.))
                .line_height(px(32.))
                .font_weight(FontWeight::BOLD);
        }
        Block::Heading(_) => {
            base = base.text_size(px(17.)).font_weight(FontWeight::SEMIBOLD);
        }
        Block::Rule => return base.h(px(1.)).bg(rgb(p.line)),
        Block::Code(_) => return code(base).min_h(px(20.)).child(text.to_owned()),
        Block::Text if line.item.is_none() && line.quote.is_none() && line.spans.is_empty() => {
            return base.child(text.to_owned());
        }
        _ => {}
    }
    if line.quote.is_some() {
        base = base.pl(px(12.)).text_color(rgb(p.label));
    }
    let mut range = line.range.clone();
    if let Some(item) = &line.item {
        // Empty checklist placeholders in starter templates have no trailing
        // space, so CommonMark recognizes just the list marker.
        let checked = match &item.task {
            Some((_, done)) => {
                range.start = item.content;
                Some(*done)
            }
            None => match doc.source[item.content..range.end].trim() {
                "[ ]" => Some(false),
                "[x]" | "[X]" => Some(true),
                _ => None,
            },
        };
        if let Some(done) = checked {
            if item.task.is_none() {
                range.start = range.end;
            }
            base = base
                .flex()
                .items_start()
                .min_h(px(23.))
                .gap(px(10.))
                .when(item.parent.is_some(), |el| el.pl(px(20.)))
                .when(done, |el| el.text_color(rgb(p.muted)))
                .child(ui::check_mark(done, p).mt(px(4.)));
        }
    }
    let outside = doc.source.len() + 1;
    let display = DisplayLine::project(doc, index, range, &(outside..outside), |_| false);
    base.child(div().flex_1().min_w_0().child(styled(display, p)))
}

fn container(p: Palette) -> Div {
    ui::column()
        .w_full()
        .flex_shrink_0()
        .text_color(rgb(p.text))
        .text_size(px(15.))
        .line_height(px(23.))
}

fn with_cutoff(rows: Div, shortened: bool, p: Palette) -> Div {
    rows.when(shortened, |rows| {
        rows.child(muted("Preview shortened. The full text will be used.", p).mt(px(12.)))
    })
}

// Keep the full serialized context for Copy JSON. Shape only the excerpt, even
// when a selection or a deeply nested array expands to many pages of JSON.
pub(super) struct RawJson {
    pub(super) text: String,
    sample: String,
    tokens: Vec<(std::ops::Range<usize>, &'static str)>,
}

fn json_sample(text: &str) -> String {
    const LINE_LIMIT: usize = 512;
    let large = text.len() > MAX_BYTES || text.lines().nth(MAX_LINES).is_some();
    let mut sample = String::new();
    let mut rows = 0;
    let mut folding = false;
    for line in text.lines() {
        // Pretty JSON indents two spaces per level. Leave room for the rest
        // of the top-level variables after a large data or tasks collection.
        let fold = large
            && line.starts_with("    ")
            && (rows >= MAX_LINES * 3 / 4 || sample.len() >= MAX_BYTES * 3 / 4);
        if fold && folding {
            continue;
        }
        folding = fold;
        if rows == MAX_LINES || sample.len() >= MAX_BYTES {
            break;
        }
        if rows > 0 {
            sample.push('\n');
        }
        if fold {
            sample.push_str("    …");
        } else if line.len() > LINE_LIMIT {
            sample.push_str(&line[..line.floor_char_boundary(LINE_LIMIT)]);
            sample.push('…');
        } else {
            sample.push_str(line);
        }
        rows += 1;
    }
    // JSON strings may also contain literal Unicode line separators.
    sample.truncate(excerpt(&sample).len());
    sample
}

impl RawJson {
    pub(super) fn new(vars: &serde_json::Value) -> Self {
        let text = serde_json::to_string_pretty(vars).expect("JSON context is serializable");
        let sample = json_sample(&text);
        let mut tokens = Vec::new();
        let mut offset = 0;
        for line in sample.lines() {
            for (range, role) in obim_native_editor::json::line_tokens(line) {
                tokens.push((offset + range.start..offset + range.end, role));
            }
            offset += line.len() + 1;
        }
        Self {
            text,
            sample,
            tokens,
        }
    }

    pub(super) fn document(&self, p: Palette) -> Div {
        let ink = p.document();
        let highlights = self.tokens.iter().map(|(range, role)| {
            let color = match *role {
                "property" => ink.link,
                "string" => ink.success,
                "number" | "literal" => ink.warning,
                _ => ink.ink,
            };
            let style = HighlightStyle {
                color: Some(rgb(color).into()),
                ..Default::default()
            };
            (range.clone(), style)
        });
        let body = StyledText::new(self.sample.clone()).with_highlights(highlights);
        let rows = container(p).min_w_0().child(
            code(div().w_full().flex_shrink_0())
                .text_color(rgb(p.label))
                .child(body),
        );
        rows.when(self.sample != self.text, |rows| {
            rows.child(muted("Preview shortened. Copy JSON includes all values.", p).mt(px(12.)))
        })
    }
}

// Parse the excerpt once on the render worker. Keep the complete result
// for insertion and its original title while a rename is pending.
pub(super) struct Rendered {
    pub(super) text: String,
    doc: Markdown,
    title: Option<String>,
}

impl Rendered {
    pub(super) fn new(text: String, title: Option<String>) -> Self {
        let doc =
            Markdown::parse(&Session::new("template-preview".into(), excerpt(&text)).snapshot());
        Self { text, doc, title }
    }

    pub(super) fn document(&self, daily_title: Option<&str>, p: Palette) -> Div {
        let mut rows = container(p);
        let doc = &self.doc;
        let duplicate = duplicate_title(doc, daily_title.or(self.title.as_deref()));
        let mut previous = None;
        let mut blank = false;
        for (i, entry) in doc.lines.iter().enumerate().take(MAX_LINES) {
            let text = doc.text(i);
            if Some(i) == duplicate || (entry.block == Block::Metadata && text.trim_end() == "---")
            {
                continue;
            }
            if text.trim().is_empty() && !matches!(entry.block, Block::Code(_)) {
                blank = true;
                continue;
            }
            let spacing = match previous {
                None => 0.,
                _ if matches!(entry.block, Block::Heading(_)) => 18.,
                Some(Block::Heading(_)) => 6.,
                Some(Block::Metadata) if entry.block != Block::Metadata => 12.,
                _ if blank => 12.,
                _ if entry.item.is_some() => 4.,
                _ => 0.,
            };
            rows = rows.child(line(doc, i, p).mt(px(spacing)));
            previous = Some(entry.block);
            blank = false;
        }
        with_cutoff(rows, doc.source.len() < self.text.len(), p)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_BYTES, MAX_LINE_BYTES, MAX_LINES, Markdown, RawJson, Session, duplicate_title, excerpt,
    };
    use serde_json::{Value, json};

    fn duplicate(text: &str, title: Option<&str>) -> Option<usize> {
        duplicate_title(
            &Markdown::parse(&Session::new("test".into(), text).snapshot()),
            title,
        )
    }

    #[test]
    fn only_a_matching_leading_title_is_redundant() {
        assert_eq!(duplicate("# Orion\n\n# Orion", Some("Orion")), Some(0));
        let text = "---\r\nstatus: planned\r\n---\r\n\r\n# Café\r\nNotes";
        assert_eq!(duplicate(text, Some("Café")), Some(4));
        assert_eq!(duplicate(text, None), None);
        assert_eq!(duplicate(text, Some("Cafe")), None);
        for text in [
            "Intro\n# Orion",
            "## Orion",
            "> # Orion",
            "```\n# Orion\n```",
        ] {
            assert_eq!(duplicate(text, Some("Orion")), None);
        }
    }

    #[test]
    fn excerpts_stop_at_a_character_boundary_and_leave_the_original_alone() {
        let long = "界".repeat(MAX_LINE_BYTES);
        assert_eq!(excerpt(&long).len(), MAX_LINE_BYTES / 3 * 3);
        let lines = "abc\r\n".repeat(MAX_LINES + 1);
        assert_eq!(excerpt(&lines).lines().count(), MAX_LINES);
        let large = format!("{}\n", "a".repeat(999)).repeat(15);
        assert_eq!(excerpt(&large).len(), MAX_BYTES);
    }

    #[test]
    fn raw_json_keeps_types_and_highlights_escaped_strings_at_utf8_offsets() {
        let vars = json!({"title": "Café \"🌌\"", "new_note": true, "data": [2, null]});
        let raw = RawJson::new(&vars);
        assert_eq!(raw.text, raw.sample);
        assert_eq!(serde_json::from_str::<Value>(&raw.text).unwrap(), vars);
        let tokens: Vec<_> = raw
            .tokens
            .iter()
            .map(|(range, role)| (&raw.sample[range.clone()], *role))
            .collect();
        assert!(tokens.contains(&("\"title\"", "property")));
        assert!(tokens.contains(&(r#""Café \"🌌\"""#, "string")));
        assert!(tokens.contains(&("true", "literal")));
        assert!(tokens.contains(&("2", "number")));
    }

    #[test]
    fn raw_json_preserves_later_variables_and_copies_the_unabridged_context() {
        let vars = json!({
            "data": vec![0; MAX_LINES * 2],
            "selection": "界".repeat(MAX_BYTES),
            "title": "Last variable"
        });
        let raw = RawJson::new(&vars);
        assert!(raw.sample.contains('…'));
        assert!(raw.sample.contains("\"title\": \"Last variable\""));
        assert!(raw.sample.len() <= MAX_BYTES);
        assert!(raw.sample.lines().count() <= MAX_LINES);
        assert_eq!(serde_json::from_str::<Value>(&raw.text).unwrap(), vars);
    }
}
