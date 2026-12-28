use super::*;
use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag};

pub(super) fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_MATH | Options::ENABLE_GFM | Options::ENABLE_TASKLISTS
}

impl Markdown {
    /// Keep the same line and source coordinates for plain-text commands,
    /// without detecting Markdown lists, code, tables or inline markup.
    pub fn literal(snapshot: &Snapshot) -> Self {
        let source = snapshot.text().to_string();
        let mut start = 0;
        let mut lines = Vec::with_capacity(snapshot.text().len_lines());
        for raw in snapshot.text().lines() {
            let end = start + raw.len_bytes();
            let text = source[start..end]
                .trim_end_matches(['\r', '\n', '\x0b', '\x0c', '\u{85}', '\u{2028}', '\u{2029}']);
            lines.push(Line {
                range: start..start + text.len(),
                block: Block::Text,
                quote: None,
                quote_depth: 0,
                callout: None,
                callout_owner: None,
                item: None,
                spans: Vec::new(),
            });
            start = end;
        }
        Self {
            origin: snapshot.text().clone(),
            document_id: snapshot.document_id.clone(),
            revision: snapshot.revision,
            source,
            lines,
            spans: vec![],
            headings: vec![],
            lists: vec![],
            code: vec![],
            tables: vec![],
            frontmatter: None,
            html: Vec::new(),
            link_syntax: Vec::new(),
            overlay_links: Vec::new(),
        }
    }

    pub fn parse(snapshot: &Snapshot) -> Self {
        let mut doc = Self::literal(snapshot);
        // A metadata envelope is recognized only by two exact --- lines.
        // An unfinished header stays ordinary Markdown, including later headings.
        let fence = |i: usize| doc.text(i).trim_end_matches([' ', '\t']) == "---";
        let close = if fence(0) {
            (1..doc.lines.len()).find(|&i| fence(i))
        } else {
            None
        };
        let body = if let Some(last) = close {
            let end = doc
                .lines
                .get(last + 1)
                .map_or(doc.source.len(), |l| l.range.start);
            doc.frontmatter = Some(0..end);
            for line in &mut doc.lines[..=last] {
                line.block = Block::Metadata;
            }
            end
        } else {
            0
        };
        let source = std::mem::take(&mut doc.source);
        let projected = equations::blocks(&mut doc, &source, body);
        let mut math_fragments = vec![];
        let mut stack = Vec::new();
        let mut current_code: Option<usize> = None;
        let mut lists = Vec::new();
        let mut parent: Option<usize> = None;
        let mut section_stack: Vec<usize> = Vec::new();
        for (event, relative) in Parser::new_ext(&projected[body..], options()).into_offset_iter() {
            let range = body + relative.start..body + relative.end;
            if let Event::End(tag) = event {
                if matches!(tag, pulldown_cmark::TagEnd::CodeBlock)
                    && let Some(id) = current_code.take()
                {
                    let code = &mut doc.code[id];
                    if code.body.ends_with('\n') {
                        code.body.pop();
                    }
                    if code.closed && code.language.eq_ignore_ascii_case("mermaid") {
                        let intro = &source[doc.lines[code.lines.start].range.clone()];
                        let mark = intro.trim_start_matches([' ', '\t']);
                        if intro != mark && mark.starts_with(['~', '\x60']) {
                            code.body = (code.lines.start + 1..code.lines.end - 1)
                                .map(|i| &source[doc.lines[i].range.clone()])
                                .collect::<Vec<_>>()
                                .join("\n");
                        }
                    }
                }
                if matches!(tag, pulldown_cmark::TagEnd::List(_)) {
                    lists.pop();
                }
                parent = stack.pop().flatten();
                continue;
            }
            if matches!(event, Event::Start(_)) {
                stack.push(parent)
            }
            if range.is_empty() || source.get(range.clone()).is_none() {
                continue;
            }
            let first = doc.line_at(range.start);
            let last = doc.line_at(range.end - 1);
            let indices = first..last + 1;
            let raw = &source[range.clone()];
            if matches!(
                event,
                Event::Text(_) | Event::InlineMath(_) | Event::DisplayMath(_)
            ) && current_code.is_none()
                && raw.contains('$')
                && !matches!(doc.lines[first].block, Block::Equation(_))
            {
                math_fragments.push(range.clone());
            }
            if matches!(&event, Event::Start(Tag::Image { .. })) {
                let mut ancestor = parent;
                let nested = std::iter::from_fn(|| {
                    let span = &doc.spans[ancestor?];
                    ancestor = span.parent;
                    Some(span)
                })
                .any(|s| matches!(s.kind, Kind::Link { image: true, .. }));
                if nested {
                    continue;
                }
            }
            let cell = matches!(doc.lines[first].block, Block::Table(_));
            let mut add = |kind, content| {
                doc.push_span(
                    Span {
                        range: range.clone(),
                        kind,
                        content,
                        parent,
                    },
                    indices.clone(),
                )
            };
            match event {
                Event::Start(Tag::Heading { level, .. }) => {
                    // A newly typed empty child bullet is a setext underline
                    // to CommonMark. Retain the list while the item is empty.
                    if last == first + 1 && doc.lines[first].item.is_some() {
                        let raw = &source[doc.lines[last].range.clone()];
                        if raw.trim() == "-" && raw.starts_with([' ', '\t']) {
                            let trimmed = raw.trim_start();
                            let id = doc.lists.len();
                            doc.lists.push(vec![last]);
                            doc.lines[last].item = list_item(
                                trimmed,
                                doc.lines[last].range.end - trimmed.len(),
                                id,
                                0,
                                Some(first),
                            );
                            continue;
                        }
                    }
                    let level = level as u8;
                    let id = doc.headings.len();
                    let end = doc.lines[first].range.end;
                    let title = source[range.start..end].trim_start_matches([' ', '\t']);
                    // This editor's pinned Lezer grammar requires a space
                    // after ATX hashes. A tab alone stays ordinary prose.
                    if first == last && title.trim_start_matches('#').starts_with('\t') {
                        continue;
                    }
                    let start = end - title.len();
                    let last_line = &doc.lines[last].range;
                    let underline = (last != first).then(|| {
                        let text = source[last_line.clone()].trim_end_matches([' ', '\t']);
                        let right = last_line.start + text.len();
                        last_line.start + text.trim_end_matches(['-', '=']).len()..right
                    });
                    let label = if last != first {
                        start..end
                    } else {
                        heading_label(title, start)
                    };
                    let pending =
                        last != first && level == 2 && source[last_line.clone()].trim() == "-";
                    let syntax = start..last_line.end;
                    if !pending {
                        while let Some(&id) = section_stack.last() {
                            if doc.headings[id].level < level {
                                break;
                            }
                            doc.headings[id].section_end = first;
                            section_stack.pop();
                        }
                        section_stack.push(id);
                        for i in indices.clone() {
                            doc.lines[i].block = Block::Heading(id)
                        }
                    }
                    doc.headings.push(Heading {
                        level,
                        lines: indices,
                        section_end: doc.lines.len(),
                        syntax,
                        label,
                        underline,
                    });
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    let mut callout = None;
                    let mut active_depth = 0;
                    for i in indices {
                        let line = &mut doc.lines[i];
                        if line.quote.is_none() {
                            let text = &source[line.range.clone()];
                            let mut rest = text.trim_start();
                            while let Some(after) = rest.strip_prefix('>') {
                                line.quote_depth = (line.quote_depth + 1).min(4);
                                rest = after.trim_start();
                            }
                            if line.quote_depth == 0 {
                                continue;
                            }
                            line.quote = Some(line.range.start..line.range.end - rest.len());
                        }
                        if i == first
                            && let Some(prefix) = &line.quote
                        {
                            let rest = &source[prefix.end..line.range.end];
                            if source[prefix.clone()]
                                .rfind('>')
                                .map(|at| at + prefix.start)
                                == Some(range.start)
                                && let Some(after) = rest.strip_prefix("[!")
                                && let Some((kind, _)) = after.split_once(']')
                                && ["note", "info", "tip", "warning", "danger", "important"]
                                    .iter()
                                    .any(|k| kind.eq_ignore_ascii_case(k))
                            {
                                line.callout = Some(prefix.end..prefix.end + kind.len() + 3);
                                callout = Some(i);
                                active_depth = line.quote_depth;
                            }
                        }
                        if line.quote_depth < active_depth {
                            callout = None;
                        }
                        if callout.is_some() {
                            line.callout_owner = callout;
                        }
                    }
                }
                Event::Start(Tag::List(_)) => {
                    lists.push(doc.lists.len());
                    doc.lists.push(Vec::new());
                }
                Event::Start(Tag::Item) => {
                    let Some((&list, ancestors)) = lists.split_last() else {
                        continue;
                    };
                    let parent = ancestors
                        .last()
                        .and_then(|id| doc.lists[*id].last())
                        .copied();
                    let end = doc.lines[first].range.end;
                    let raw = source[range.start..end].trim_start();
                    if doc.lines[first].item.is_none()
                        && let Some(item) =
                            list_item(raw, end - raw.len(), list, doc.lists[list].len(), parent)
                    {
                        doc.lists[list].push(first);
                        doc.lines[first].item = Some(item);
                    }
                }
                Event::TaskListMarker(checked) => {
                    let after = &source[range.end..doc.lines[first].range.end];
                    if after.starts_with([' ', '\t'])
                        && let Some(item) = &mut doc.lines[first].item
                    {
                        item.content =
                            range.end + after.len() - after.trim_start_matches([' ', '\t']).len();
                        item.task = Some((range, checked));
                    }
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    let id = doc.code.len();
                    current_code = Some(id);
                    let fenced = matches!(kind, CodeBlockKind::Fenced(_));
                    let language = match kind {
                        CodeBlockKind::Fenced(info) => {
                            info.split_whitespace().next().unwrap_or("").to_string()
                        }
                        _ => String::new(),
                    };
                    let marker = raw.chars().next().unwrap();
                    let count = raw.chars().take_while(|c| *c == marker).count();
                    let last_text = &source[doc.lines[last].range.clone()];
                    let close = last_text.trim_start_matches([' ', '\t', '>']).trim_end();
                    let closed = fenced
                        && first != last
                        && close.len() >= count
                        && close.chars().all(|c| c == marker);
                    for i in indices.clone() {
                        doc.lines[i].block = Block::Code(id)
                    }
                    doc.code.push(CodeBlock {
                        lines: indices,
                        body: String::new(),
                        language,
                        fenced,
                        closed,
                    });
                }
                Event::Text(ref text) if current_code.is_some() => {
                    if let Some(id) = current_code {
                        doc.code[id].body.push_str(text)
                    }
                }
                Event::Start(Tag::Table(alignments)) => {
                    // Validation and cell dialect are handled after the event
                    // walk so no parser lifetime escapes the revision.
                    let id = doc.tables.len();
                    if let Some(table) =
                        table::Table::parse(&doc, &source, indices.clone(), alignments)
                    {
                        for i in indices {
                            doc.lines[i].block = Block::Table(id)
                        }
                        doc.tables.push(table);
                    } else {
                        for i in indices {
                            doc.lines[i].block = Block::TableSource;
                        }
                    }
                }
                Event::Start(Tag::Strong) => parent = Some(add(Kind::Bold, inside(&range, 2))),
                Event::Start(Tag::Emphasis) => parent = Some(add(Kind::Italic, inside(&range, 1))),
                Event::Code(_) => {
                    let n = raw.bytes().take_while(|c| *c == b'\x60').count();
                    let mut content = inside(&range, n);
                    if let Some(t) = source.get(content.clone())
                        && t.len() > 2
                        && t.starts_with(' ')
                        && t.ends_with(' ')
                        && !t.trim().is_empty()
                    {
                        content = inside(&content, 1);
                    }
                    add(Kind::Code, content);
                }
                Event::Start(Tag::Link { link_type, .. } | Tag::Image { link_type, .. }) => {
                    let image = raw.starts_with('!');
                    if matches!(link_type, LinkType::Autolink | LinkType::Email) {
                        // Keep the angle brackets visible and preserve the
                        // literal paste semantics of URLs inside them.
                        doc.link_syntax.push(range.clone());
                        doc.html.push(range);
                        continue;
                    }
                    if let Some(content) = label_range(raw, range.start, link_type, image) {
                        let target =
                            Destination::inline(&source, content.end + 2..range.end - 1, true);
                        parent = Some(add(target.link(&source, image, false, cell), content));
                    } else if !matches!(link_type, LinkType::Inline) {
                        doc.link_syntax.push(range);
                    }
                }
                Event::InlineHtml(_) if !raw.starts_with("<!--") => {
                    doc.link_syntax.push(range.clone());
                    doc.html.push(range);
                }
                Event::Html(_) | Event::InlineHtml(_) => doc.html.push(range),
                Event::Rule => doc.lines[first].block = Block::Rule,
                Event::Text(_)
                    if range.start > 0
                        && source.as_bytes()[range.start - 1] == b'\\'
                        && raw.as_bytes()[0].is_ascii_punctuation()
                        && !matches!(
                            doc.lines[first].block,
                            Block::Metadata | Block::Code(_) | Block::Table(_)
                        ) =>
                {
                    let from = range.start;
                    let slashes = source[..from]
                        .bytes()
                        .rev()
                        .take_while(|b| *b == b'\\')
                        .count();
                    if slashes % 2 == 1 {
                        doc.push_span(
                            Span {
                                kind: Kind::Escape,
                                range: from - 1..from + 1,
                                content: from..from + 1,
                                parent,
                            },
                            first..first + 1,
                        );
                    }
                }
                _ => {}
            }
        }
        equations::inline(&mut doc, &source, math_fragments);
        doc.source = source;
        doc.loose_destinations();
        doc.wiki_destinations();
        doc.cell_dialect();
        doc
    }

    pub(super) fn push_span(&mut self, span: Span, lines: Range<usize>) -> usize {
        let id = self.spans.len();
        for i in lines {
            self.lines[i].spans.push(id)
        }
        self.spans.push(span);
        id
    }

    fn cell_dialect(&mut self) {
        for table in &self.tables {
            for i in table.lines.clone() {
                let Some(cells) = table.cells(i) else {
                    continue;
                };
                for cell in cells {
                    let text = &self.source[cell.clone()];
                    if !text.contains("~~") {
                        continue;
                    }
                    for (event, range) in
                        Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH).into_offset_iter()
                    {
                        if matches!(event, Event::Start(Tag::Strikethrough))
                            && text[range.clone()].starts_with("~~")
                        {
                            let range = cell.start + range.start..cell.start + range.end;
                            self.lines[i].spans.push(self.spans.len());
                            self.spans.push(Span {
                                kind: Kind::Strike,
                                content: inside(&range, 2),
                                range,
                                parent: None,
                            });
                        }
                    }
                }
            }
        }
    }
}

fn inside(range: &Range<usize>, width: usize) -> Range<usize> {
    let n = width.min(range.len() / 2);
    range.start + n..range.end - n
}

fn heading_label(text: &str, at: usize) -> Range<usize> {
    let rest = text.trim_start_matches('#');
    if rest.len() == text.len() || !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return at..at + text.len();
    }
    let raw = rest.trim_start_matches([' ', '\t']);
    let trimmed = raw.trim_end_matches([' ', '\t']);
    let no_hash = trimmed.trim_end_matches('#');
    let label = if no_hash.len() < trimmed.len()
        && (no_hash.ends_with([' ', '\t']) || no_hash.is_empty())
    {
        no_hash.trim_end_matches([' ', '\t'])
    } else {
        raw
    };
    let begin = at + text.len() - raw.len();
    begin..begin + label.len()
}

fn label_range(raw: &str, start: usize, kind: LinkType, image: bool) -> Option<Range<usize>> {
    let open = usize::from(image);
    let bounds = match kind {
        LinkType::Inline => {
            let mut depth = 0usize;
            let mut escape = false;
            let mut end = None;
            for (i, c) in raw.char_indices().skip(open) {
                if c == '[' && !escape {
                    depth += 1
                }
                if c == ']' && !escape {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                }
                escape = c == '\\' && !escape;
            }
            let end = end?;
            if !raw[end..].starts_with("](") || !raw.ends_with(')') {
                return None;
            }
            open + 1..end
        }
        _ => return None,
    };
    raw.get(bounds.clone())?;
    Some(start + bounds.start..start + bounds.end)
}

fn list_item(
    raw: &str,
    start: usize,
    list: usize,
    ordinal: usize,
    parent: Option<usize>,
) -> Option<Item> {
    let n = raw.bytes().take_while(u8::is_ascii_digit).count();
    let marker = raw.as_bytes().get(n)?;
    let number = if n > 0 && matches!(marker, b'.' | b')') {
        Some(raw[..n].parse().ok()?)
    } else if n == 0 && matches!(marker, b'+' | b'-' | b'*') {
        None
    } else {
        return None;
    };
    let after = &raw[n + 1..];
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    Some(Item {
        list,
        ordinal,
        parent,
        marker: start..start + n + 1,
        number,
        task: None,
        content: start + raw.len() - after.trim_start_matches([' ', '\t']).len(),
    })
}
