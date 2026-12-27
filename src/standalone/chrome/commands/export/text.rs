//! Build a single UTF-16-indexed CoreText flow. Styling is applied only
//! after concatenation so an attachment never leaks into the following run.
mod table;
use super::graphics::{self, Mark, Quote, Span};
use core_foundation::{
    attributed_string::CFMutableAttributedString,
    base::{CFRange, TCFType},
    number::CFNumber,
    string::CFString,
};
use core_graphics::{color::CGColor, geometry::CGSize};
use core_text::{
    font::{self, CTFont},
    framesetter::CTFramesetter,
    string_attributes::{
        kCTFontAttributeName, kCTForegroundColorAttributeName, kCTParagraphStyleAttributeName,
        kCTRunDelegateAttributeName, kCTUnderlineStyleAttributeName,
    },
};
use obim_native_editor::{
    frontmatter,
    markdown::PdfReference,
    surface::{PrintImage, PrintMath, PrintResources},
};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use std::{borrow::Cow, collections::HashMap, io};
pub(super) use table::Row;

const LIMIT: usize = 20 * 1024 * 1024;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Style {
    bold: bool,
    italic: bool,
    code: bool,
    link: bool,
    strike: bool,
    quote: Option<Quote>,
    callout_label: bool,
    label: bool,
    heading: u8,
}

impl Style {
    fn font(self, scale: f64) -> io::Result<CTFont> {
        let (face, size) = if self.label {
            ("Helvetica-Bold", 18.)
        } else {
            let face = match (self.bold, self.italic) {
                (true, true) => "Menlo-BoldItalic",
                (true, false) => "Menlo-Bold",
                (false, true) => "Menlo-Italic",
                (false, false) => "Menlo-Regular",
            };
            let size = if self.callout_label {
                9.25
            } else {
                11.25 * ([1., 1.8, 1.6, 1.42, 1.26, 1.125, 1.][self.heading as usize])
            };
            (face, size)
        };
        font::new_from_name(face, size * scale).map_err(|_| io::Error::other("Missing PDF font."))
    }
}

#[derive(Default)]
struct Text {
    body: String,
    length: isize,
    runs: Vec<(CFRange, Style)>,
    marks: Vec<Span>,
    spacing: usize,
    media_bytes: usize,
    alignment: Option<pulldown_cmark::Alignment>,
}

impl Text {
    fn prose(&mut self, word: &str, style: Style) {
        static WEB: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r#"(?i)\bhttps?://[^\s<>"']+"#).unwrap());
        if style.code || style.link || !word.contains("://") {
            self.push(word, style);
            return;
        }
        let mut start = 0;
        for matched in WEB.find_iter(word) {
            let mut url = matched
                .as_str()
                .trim_end_matches(['.', ',', ':', ';', '!', '?']);
            if url.ends_with(')') && url.matches(')').count() > url.matches('(').count() {
                url = &url[..url.len() - 1];
            }
            if let Some(target) = safe_link(url) {
                self.push(&word[start..matched.start()], style);
                self.push(
                    url,
                    Style {
                        link: true,
                        ..style
                    },
                );
                self.mark(
                    self.length - url.encode_utf16().count() as isize,
                    Mark::Link(target),
                );
                start = matched.start() + url.len();
            }
        }
        self.push(&word[start..], style);
    }

    fn space(&mut self, lines: usize) {
        if self.length > 0 {
            self.spacing = self.spacing.max(lines);
        }
    }

    fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        if self.spacing > 0 {
            self.body
                .push_str(if self.spacing > 1 { "\n\n" } else { "\n" });
            self.length += self.spacing as isize;
            self.spacing = 0;
        }
        let start = self.length;
        self.body.push_str(text);
        self.length += text.encode_utf16().count() as isize;
        if let Some((range, previous)) = self.runs.last_mut()
            && *previous == style
            && range.location + range.length == start
        {
            range.length = self.length - range.location;
        } else {
            self.runs
                .push((CFRange::init(start, self.length - start), style));
        }
    }

    fn mark(&mut self, start: isize, mark: Mark) {
        if start < self.length {
            self.marks.push(Span {
                start,
                end: self.length,
                through: 0,
                mark,
            });
        }
    }

    fn picture(&mut self, picture: PrintImage, display: bool, max: CGSize, scale: f64) {
        if display {
            self.space(1);
        }
        self.media_bytes += picture.pixels.as_raw().len();
        self.push("\u{fffc}", Style::default());
        self.mark(
            self.length - 1,
            graphics::picture(picture, scale, max, display),
        );
        if display {
            self.space(1);
        }
    }

    fn media_room(&self) -> bool {
        self.media_bytes < 64 * 1024 * 1024
    }

    fn finish(mut self, scale: f64, dark: bool) -> io::Result<Flow> {
        let mut value = CFMutableAttributedString::new();
        value.replace_str(&CFString::new(&self.body), CFRange::init(0, 0));
        let length = value.char_len();
        if self.length != length {
            return Err(io::Error::other("Unexpected PDF text encoding."));
        }
        let mut fonts = HashMap::new();
        let ink = graphics::color(if dark { 0xf5f5f5 } else { 0x151515 });
        let link = graphics::color(if dark { 0x91c2f2 } else { 0x215d9f });
        let clear = CGColor::rgb(0., 0., 0., 0.);
        let underline = CFNumber::from(1_i32);
        let paragraph = graphics::paragraph(self.alignment, false)?;
        let centered = graphics::paragraph(Some(pulldown_cmark::Alignment::Center), false)?;
        let compact = graphics::paragraph(None, true)?;
        // SAFETY: all ranges are measured in UTF-16 units while building the
        // string above. CoreFoundation retains attributes and run delegates.
        unsafe {
            if length > 0 {
                value.set_attribute(
                    CFRange::init(0, length),
                    kCTParagraphStyleAttributeName,
                    &paragraph,
                );
                // Newlines participate in line metrics too, including a
                // blank paragraph between blocks at non-default scale.
                value.set_attribute(
                    CFRange::init(0, length),
                    kCTFontAttributeName,
                    &Style::default().font(scale)?,
                );
            }
            for (range, style) in self.runs {
                let font = match fonts.entry(style) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => e.insert(style.font(scale)?),
                };
                value.set_attribute(range, kCTFontAttributeName, font);
                value.set_attribute(
                    range,
                    kCTForegroundColorAttributeName,
                    if style.link { &link } else { &ink },
                );
                if style.link {
                    value.set_attribute(range, kCTUnderlineStyleAttributeName, &underline);
                }
                for mark in [
                    style.quote.map(Mark::Quote),
                    style.code.then_some(Mark::Code),
                    style.strike.then_some(Mark::Strike),
                ]
                .into_iter()
                .flatten()
                {
                    self.marks.push(Span {
                        start: range.location,
                        end: range.location + range.length,
                        through: 0,
                        mark,
                    });
                }
            }
            self.marks.sort_by_key(|s| s.start);
            let mut through = 0;
            for span in &mut self.marks {
                through = through.max(span.end);
                span.through = through;
                let range = CFRange::init(span.start, 1);
                let size = match &span.mark {
                    Mark::Image(_, size, display) => {
                        if *display {
                            value.set_attribute(range, kCTParagraphStyleAttributeName, &centered);
                        }
                        *size
                    }
                    Mark::Table(row) => {
                        value.set_attribute(range, kCTParagraphStyleAttributeName, &compact);
                        row.size
                    }
                    _ => continue,
                };
                value.set_attribute(
                    range,
                    kCTRunDelegateAttributeName,
                    &graphics::metrics(size)?,
                );
                value.set_attribute(range, kCTForegroundColorAttributeName, &clear);
            }
        }
        let layout = CTFramesetter::new_with_attributed_string(value.as_concrete_TypeRef());
        Ok(Flow {
            layout,
            length,
            marks: self.marks,
        })
    }
}

pub(super) struct Flow {
    pub layout: CTFramesetter,
    pub length: isize,
    pub marks: Vec<Span>,
}

pub(super) fn title(title: &str, scale: f64, dark: bool) -> io::Result<Flow> {
    let mut text = Text::default();
    text.push(
        title,
        Style {
            label: true,
            ..Style::default()
        },
    );
    text.finish(scale, dark)
}

fn body(source: &str) -> io::Result<&str> {
    if source.len() > LIMIT && source.encode_utf16().take(LIMIT + 1).count() > LIMIT {
        return Err(io::Error::other(
            "This note exceeds the 20 MiB PDF export limit.",
        ));
    }
    let source = source.trim_start_matches('\u{feff}');
    match frontmatter::inspect(source) {
        frontmatter::Status::Invalid { envelope: None } => Err(io::Error::other(
            "Check the closing frontmatter fence before exporting.",
        )),
        status => Ok(&source[status.envelope().map_or(0, |e| e.range.end)..]),
    }
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_WIKILINKS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_MATH
}

fn math_delimiters(source: &str) -> Cow<'_, str> {
    if !source.contains("\\(") {
        return Cow::Borrowed(source);
    }
    let mut guard = Parser::new_ext(source, options())
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(
                event,
                Event::Code(_)
                    | Event::Html(_)
                    | Event::InlineHtml(_)
                    | Event::Start(Tag::CodeBlock(_) | Tag::Image { .. } | Tag::Link { .. })
            )
            .then_some(range)
        })
        .peekable();
    let mut output = String::new();
    let mut start = 0;
    for matched in regex::Regex::new(r"\\\([^\n]+?\\\)")
        .unwrap()
        .find_iter(source)
    {
        while guard.peek().is_some_and(|r| r.end <= matched.start()) {
            guard.next();
        }
        let text = matched.as_str();
        let inner = &text[2..text.len() - 2];
        if guard.peek().is_some_and(|r| r.start < matched.end())
            || inner.contains('$')
            || inner.trim().is_empty()
            || source[..matched.start()].ends_with('\\')
        {
            continue;
        }
        output.push_str(&source[start..matched.start()]);
        output.push('$');
        output.push_str(inner.trim());
        output.push('$');
        start = matched.end();
    }
    output.push_str(&source[start..]);
    Cow::Owned(output)
}

fn safe_link(target: &str) -> Option<String> {
    if PdfReference::parse(target).is_some() {
        return Some(target.into());
    }
    let url = url::Url::parse(target).ok()?;
    (matches!(url.scheme(), "http" | "https" | "mailto")
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.to_string())
}

pub(super) fn content(
    source: &str,
    resources: &PrintResources,
    scale: f64,
    dark: bool,
    max: CGSize,
    preview: bool,
) -> io::Result<Flow> {
    let source = math_delimiters(body(source)?);
    let mut text = Text::default();
    let mut style = Style::default();
    let mut stack = Vec::new();
    let mut lists = Vec::new();
    let mut pending_list = String::new();
    let mut table = table::Table::default();
    let mut skip = 0;
    let mut hidden = 0;
    let mut link = None;
    let mut math = PrintMath::default();
    for (event, range) in Parser::new_ext(&source, options()).into_offset_iter() {
        if preview && (text.length > 50_000 || text.marks.len() > 5_000) && !table.inside() {
            break;
        }
        if text.runs.len() > 500_000 || text.marks.len() > 250_000 {
            return Err(io::Error::other("The note is too complex to export."));
        }
        if skip > 0 {
            match event {
                Event::Start(_) => skip += 1,
                Event::End(_) => skip -= 1,
                _ => {}
            }
            continue;
        }
        let raw = &source[range.clone()];
        if !pending_list.is_empty() && !matches!(event, Event::Start(Tag::Paragraph)) {
            if !matches!(event, Event::TaskListMarker(_)) {
                text.push(&pending_list, style);
            }
            pending_list.clear();
        }
        match event {
            Event::Start(Tag::Image {
                dest_url,
                link_type,
                ..
            }) => {
                let wiki = matches!(link_type, LinkType::WikiLink { .. });
                if text.media_room()
                    && let Some(picture) = resources.picture(&dest_url, wiki)
                {
                    text.picture(picture, true, table.image_limit(max), 0.75 * scale);
                } else {
                    let label = raw
                        .strip_prefix("![")
                        .and_then(|s| s.split_once(']'))
                        .map_or("", |p| p.0);
                    text.push(
                        if label.is_empty() { "[Image]" } else { label },
                        Style {
                            italic: true,
                            ..style
                        },
                    );
                }
                skip = 1;
            }
            Event::Start(Tag::Link {
                link_type: LinkType::WikiLink { .. },
                ..
            }) => {
                let inside = raw
                    .strip_prefix("[[")
                    .and_then(|s| s.strip_suffix("]]"))
                    .unwrap_or(raw);
                let (destination, label) = inside.split_once('|').unwrap_or((inside, inside));
                if let Some(uri) = PdfReference::wiki_uri(destination) {
                    text.push(
                        label,
                        Style {
                            link: true,
                            ..style
                        },
                    );
                    text.mark(
                        text.length - label.encode_utf16().count() as isize,
                        Mark::Link(uri),
                    );
                } else {
                    text.push(raw, style);
                }
                skip = 1;
            }
            Event::Start(tag) => {
                stack.push(style);
                match tag {
                    Tag::Heading { level, .. } => {
                        style.heading = level as u8;
                        style.bold = true;
                    }
                    Tag::Strong | Tag::TableHead => style.bold = true,
                    Tag::Emphasis => style.italic = true,
                    Tag::Strikethrough => style.strike = true,
                    Tag::BlockQuote(_) => {
                        style.quote = Some(Quote::Plain);
                        let rest = raw.trim_start_matches(['>', ' ', '\t']);
                        if let Some((kind, _)) =
                            rest.strip_prefix("[!").and_then(|s| s.split_once(']'))
                            && matches!(
                                kind.to_ascii_lowercase().as_str(),
                                "info" | "note" | "tip" | "warning" | "danger" | "important"
                            )
                        {
                            style.quote = Some(match kind.to_ascii_lowercase().as_str() {
                                "info" | "note" | "tip" => Quote::Information,
                                _ => Quote::Warning,
                            });
                            text.push(
                                &kind.to_uppercase(),
                                Style {
                                    bold: true,
                                    callout_label: true,
                                    ..style
                                },
                            );
                            text.space(1);
                            hidden = range.start + raw.len() - rest.len() + kind.len() + 3;
                        }
                    }
                    Tag::Link { dest_url, .. } => {
                        style.link = true;
                        link = safe_link(&dest_url)
                            .map(|uri| (text.length + text.spacing as isize, uri));
                    }
                    Tag::CodeBlock(_) => style.code = true,
                    Tag::List(start) => {
                        if !lists.is_empty() {
                            text.space(1);
                        }
                        lists.push(start);
                    }
                    Tag::Item => {
                        let indent = "    ".repeat(lists.len().saturating_sub(1).min(12));
                        text.push(&indent, style);
                        if let Some(Some(n)) = lists.last_mut() {
                            pending_list = format!("{n}. ");
                            *n = n.saturating_add(1);
                        } else {
                            pending_list = "• ".into();
                        }
                    }
                    Tag::Table(alignment) => table = table::Table::new(alignment, max.width, scale),
                    Tag::TableCell => table.begin(&mut text, style),
                    _ => {}
                }
            }
            Event::End(tag) => {
                style = stack.pop().unwrap_or_default();
                match tag {
                    TagEnd::Paragraph
                    | TagEnd::Heading(_)
                    | TagEnd::Table
                    | TagEnd::HtmlBlock
                    | TagEnd::BlockQuote(_) => text.space(2),
                    TagEnd::CodeBlock | TagEnd::Item => text.space(1),
                    TagEnd::List(_) => {
                        lists.pop();
                        text.space(if lists.is_empty() { 2 } else { 1 });
                    }
                    TagEnd::Link => {
                        if let Some((start, uri)) = link.take() {
                            text.mark(start, Mark::Link(uri));
                        }
                    }
                    TagEnd::TableCell => table.end(&mut text, scale, dark)?,
                    TagEnd::TableHead | TagEnd::TableRow => {
                        table.finish(&mut text, tag == TagEnd::TableHead, max, scale)?
                    }
                    _ => {}
                }
            }
            Event::Text(word) => {
                if range.start >= hidden {
                    text.prose(&word, style);
                } else if range.end > hidden {
                    text.prose(source[hidden..range.end].trim_start(), style);
                }
            }
            Event::Html(word) | Event::InlineHtml(word) => text.push(&word, style),
            Event::Code(code) => text.push(
                &code,
                Style {
                    code: true,
                    ..style
                },
            ),
            Event::TaskListMarker(done) => text.push(if done { "☑ " } else { "☐ " }, style),
            Event::HardBreak => text.push("\n", style),
            Event::SoftBreak => text.push(" ", style),
            Event::InlineMath(ref expression) | Event::DisplayMath(ref expression) => {
                let display = matches!(event, Event::DisplayMath(_));
                if text.media_room()
                    && let Some(picture) = math.typeset(expression, display, dark)
                {
                    text.picture(picture, display, table.image_limit(max), 0.75 * scale);
                } else {
                    text.push(raw, style);
                }
            }
            Event::Rule => {
                text.push("————————", style);
                text.space(2);
            }
            _ => {}
        }
    }
    text.finish(scale, dark)
}
