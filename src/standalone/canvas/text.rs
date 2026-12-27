//! Small, read-only Markdown projections. Rich editing stays in the note or
//! the active native text control. Never construct an editor per card.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

#[derive(Default, Debug)]
pub(super) struct Body {
    pub lines: Vec<Line>,
}

#[derive(Debug, Default)]
pub(super) struct Line {
    pub text: String,
    pub heading: bool,
    pub code: bool,
    pub emphasis: Vec<(std::ops::Range<usize>, Mark)>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Mark {
    Bold,
    Italic,
    Link,
    Code,
}

fn section<'a>(source: &'a str, fragment: Option<&str>) -> &'a str {
    let source = source.trim_start_matches('\u{feff}');
    let source = if let Some(rest) = source
        .strip_prefix("---\n")
        .or_else(|| source.strip_prefix("---\r\n"))
    {
        let mut end = 0;
        let found = rest.split_inclusive('\n').any(|line| {
            end += line.len();
            matches!(line.trim_end(), "---" | "...")
        });
        if found { &rest[end..] } else { source }
    } else {
        source
    };
    let Some(fragment) = fragment
        .and_then(|s| s.strip_prefix('#'))
        .filter(|s| !s.is_empty())
    else {
        return source;
    };
    if fragment.starts_with('^') {
        return source
            .lines()
            .find(|line| line.trim_end().ends_with(fragment))
            .map(|line| line.trim_end().trim_end_matches(fragment).trim_end())
            .unwrap_or("Block not found");
    }
    let mut at = 0;
    let mut found = None;
    let name = fragment.to_lowercase();
    for line in source.split_inclusive('\n') {
        let heading = line.trim_start();
        let level = heading.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&level) && heading[level..].starts_with(' ') {
            if let Some((start, depth)) = found {
                if level <= depth {
                    return &source[start..at];
                }
            } else if heading[level..]
                .trim()
                .trim_end_matches('#')
                .trim_end()
                .to_lowercase()
                == name
            {
                found = Some((at, level));
            }
        }
        at += line.len();
    }
    found.map_or("Heading not found", |(start, _)| &source[start..])
}

impl Body {
    pub fn preview(text: &str, fragment: Option<&str>) -> Self {
        let source = section(text, fragment);
        let source = &source[..source.floor_char_boundary(8192)];
        let mut lines = Vec::new();
        let mut line = Line::default();
        let mut marks = Vec::new();
        let mut code = false;
        let mut bullet = false;
        let flush = |line: &mut Line, lines: &mut Vec<Line>| {
            if !line.text.trim().is_empty() {
                lines.push(std::mem::take(line));
            }
        };
        for event in Parser::new_ext(
            source,
            Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH,
        ) {
            match event {
                Event::Start(Tag::Heading { .. }) => line.heading = true,
                Event::Start(Tag::CodeBlock(_)) => code = true,
                Event::Start(Tag::Item) => bullet = true,
                Event::TaskListMarker(done) => {
                    bullet = false;
                    line.text.push_str(if done { "☑  " } else { "☐  " });
                }
                Event::Start(Tag::Strong) => marks.push(Mark::Bold),
                Event::Start(Tag::Emphasis) => marks.push(Mark::Italic),
                Event::Start(Tag::Link { .. }) => marks.push(Mark::Link),
                Event::End(TagEnd::Strong | TagEnd::Emphasis | TagEnd::Link) => {
                    marks.pop();
                }
                Event::Text(_) | Event::Code(_) => {
                    let inline_code = matches!(event, Event::Code(_));
                    let (Event::Text(value) | Event::Code(value)) = event else {
                        unreachable!()
                    };
                    if bullet {
                        line.text.push_str("•  ");
                        bullet = false;
                    }
                    line.code = code;
                    let start = line.text.len();
                    line.text.push_str(&value);
                    if let Some(style) = if inline_code {
                        Some(Mark::Code)
                    } else {
                        marks.last().copied()
                    } {
                        line.emphasis.push((start..line.text.len(), style));
                    }
                }
                Event::SoftBreak => line.text.push(' '),
                Event::HardBreak
                | Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) => {
                    flush(&mut line, &mut lines);
                }
                Event::End(TagEnd::CodeBlock) => {
                    flush(&mut line, &mut lines);
                    code = false;
                }
                _ => {}
            }
            if lines.len() >= 48 {
                break;
            }
        }
        flush(&mut line, &mut lines);
        Self { lines }
    }
}
