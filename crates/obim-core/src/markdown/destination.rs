//! Source spans for destinations retain the spelling of labels and titles.
use super::{Block, Kind, Markdown, Span};
use std::{borrow::Cow, ops::Range};

use url::Url;

/// Parse a Markdown link for explicit activation in a browser. This does
/// not authorize a background download or resolve any network addresses.
pub fn web_link(url: &str) -> Option<Url> {
    if url.contains(char::is_control) || url.contains('\\') {
        return None;
    }
    let relative = url.strip_prefix("//");
    let www = url.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("www."));
    let authority = if let Some(rest) = relative {
        rest
    } else if www {
        url
    } else {
        let (scheme, rest) = url.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        rest
    };
    let host = authority.split(['/', '?', '#']).next()?;
    if host.is_empty() || host.contains('@') {
        return None;
    }
    let parsed = if relative.is_some() || www {
        Url::parse(&format!("https://{authority}"))
    } else {
        Url::parse(url)
    }
    .ok()?;
    if relative.is_some()
        && let Some(domain) = parsed.domain()
    {
        // Avoid treating //server/share and local machine names as websites.
        let domain = domain.trim_end_matches('.');
        if !domain.contains('.') || domain.ends_with(".local") || domain.ends_with(".localhost") {
            return None;
        }
    }
    (parsed.host().is_some() && parsed.username().is_empty() && parsed.password().is_none())
        .then_some(parsed)
}

pub fn serialize_destination(raw: &str, angled: bool) -> String {
    let surround =
        !angled && (raw.contains(['(', ')', '<', '>']) || raw.contains(char::is_whitespace));
    let mut s = String::new();
    if surround {
        s.push('<');
    }
    for c in raw.chars() {
        if matches!(c, '\\' | '<' | '>' | '[' | ']' | '&') {
            s.push('\\');
        }
        s.push(c)
    }
    if surround {
        s.push('>');
    }
    s
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub full: Range<usize>,
    pub inner: Range<usize>,
    pub closed: bool,
}

impl Destination {
    pub fn angled(&self) -> bool {
        self.full.start != self.inner.start
    }

    // Stop at the closing delimiter or title, honoring escaped and balanced
    // parentheses. Also accepts the still-unclosed destination being edited.
    pub(super) fn parse(text: &str, start: usize) -> Self {
        let raw = text.trim_start();
        let start = start + text.len() - raw.len();
        let angled = raw.starts_with('<');
        let offset = usize::from(angled);
        let mut depth = 0usize;
        let mut escaped = false;
        for (i, c) in raw.char_indices().skip(offset) {
            if !escaped {
                if angled && c == '>' {
                    return Self {
                        full: start..start + i + 1,
                        inner: start + 1..start + i,
                        closed: true,
                    };
                }
                if !angled {
                    if c.is_whitespace() || c == ')' && depth == 0 {
                        return Self {
                            full: start..start + i,
                            inner: start..start + i,
                            closed: true,
                        };
                    }
                    if c == '(' {
                        depth += 1;
                    }
                    if c == ')' {
                        depth -= 1;
                    }
                }
            }
            escaped = c == '\\' && !escaped;
        }
        Self {
            full: start..start + raw.len(),
            inner: start + offset..start + raw.len(),
            closed: false,
        }
    }
}
impl Markdown {
    /// Whether a wiki embed with this destination is parsed as an image.
    pub fn supports_wiki_image(path: &str) -> bool {
        path.rsplit_once('.').is_some_and(|(_, ext)| {
            [
                "png", "jpg", "jpeg", "gif", "webp", "bmp", "avif", "svg", "ico",
            ]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
        })
    }

    pub fn inline_destination(&self, span: &Span) -> Option<Destination> {
        let Kind::Link {
            target,
            wiki: false,
            ..
        } = &span.kind
        else {
            return None;
        };
        Some(target.as_ref().clone())
    }
}

// The regular grammar handles standard destinations. Obim also accepts
// unbracketed spaces, folds continued image paths, and colors a target
// while its closing parenthesis is still being typed.
impl Destination {
    fn wiki(source: &str, range: Range<usize>, closed: bool) -> Self {
        let start = range.end - source[range.clone()].trim_start().len();
        let end = start + source[start..range.end].trim_end().len();
        Self {
            full: start..range.end,
            inner: start..end,
            closed,
        }
    }

    pub(super) fn inline(source: &str, range: Range<usize>, closed: bool) -> Self {
        let first = range.end - source[range.clone()].trim_start().len();
        let raw = source[first..range.end].trim_end();
        let text = if let Some(i) = title(raw) {
            raw[..i].trim_end()
        } else {
            raw
        };
        let last = first + text.len();
        let angled = text.starts_with('<') && text.ends_with('>');
        let inset = usize::from(angled);
        Self {
            full: first..last,
            inner: first + inset..last - inset,
            closed,
        }
    }

    pub(super) fn link(self, source: &str, image: bool, wiki: bool, cell: bool) -> Kind {
        let raw = &source[self.inner.clone()];
        let decoded;
        let raw = if cell {
            decoded = super::table::decode(raw);
            decoded.as_str()
        } else {
            raw
        };
        let destination = if wiki {
            let path = raw.replace("\\|", "|");
            if !image && super::PdfReference::is_reference(&path) {
                super::pdf::wiki_uri(&path).unwrap_or(path)
            } else {
                path.replace('\\', "/").trim_start_matches('/').to_owned()
            }
        } else {
            let pdf = super::pdf::has_pdf_suffix(raw);
            let mut value = String::with_capacity(raw.len());
            let mut chars = raw.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '\\' && chars.peek().is_some_and(char::is_ascii_punctuation) {
                    value.push(chars.next().unwrap());
                } else if pdf && c == '&' {
                    if let Some((entity, decoded)) = super::pdf::entity(chars.clone()) {
                        value.push_str(&decoded);
                        for _ in 0..entity {
                            chars.next();
                        }
                    } else {
                        value.push(c);
                    }
                } else if c == '\n' || c == '\r' {
                    value.truncate(value.trim_end_matches([' ', '\t']).len());
                    if c == '\r' {
                        chars.next_if_eq(&'\n');
                    }
                    while chars.next_if(|c| matches!(c, ' ' | '\t' | '>')).is_some() {}
                    value.push(' ');
                } else {
                    value.push(c);
                }
            }
            value
        };
        Kind::Link {
            destination,
            image,
            wiki,
            target: Box::new(self),
        }
    }
}

fn escaped(bytes: &[u8], at: usize) -> bool {
    bytes[..at]
        .iter()
        .rev()
        .take_while(|b| **b == b'\\')
        .count()
        % 2
        == 1
}

// Only a trailing quoted or parenthesized title, separated by whitespace,
// is excluded. Nested parentheses and escaped punctuation stay in the path.
fn title(raw: &str) -> Option<usize> {
    // An opening quote can already start a title while the closing
    // quote is being typed. A parenthesized title needs the matching end.
    let (end, last) = raw.char_indices().next_back()?;
    let mut double = true;
    let mut single = true;
    let mut parens = last == ')' && !escaped(raw.as_bytes(), end);
    let mut result = None;
    for (i, c) in raw.char_indices().rev() {
        if !matches!(c, '"' | '\'' | '(' | ')') || escaped(raw.as_bytes(), i) {
            continue;
        }
        let open = match c {
            '"' => double,
            '\'' => single,
            '(' => parens,
            _ => false,
        };
        if open && raw[..i].ends_with(char::is_whitespace) {
            result = Some(i);
        }
        if i != end {
            match c {
                '"' => double = false,
                '\'' => single = false,
                ')' => parens = false,
                _ => {}
            }
        }
        if !double && !single && !parens {
            break;
        }
    }
    result
}

// Build bracket and parenthesis pairs once, even on a line containing
// thousands of incomplete destinations. Byte positions are relative to text.
fn candidates(text: &str, first_end: usize) -> Vec<(usize, usize, Option<usize>, bool)> {
    let bytes = text.as_bytes();
    let mut brackets = vec![];
    let mut parens = vec![];
    let mut found = vec![];
    let mut quote = None;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'\\' {
            i += 2;
            continue;
        }
        if let Some(close) = quote {
            if c == close {
                quote = None;
            }
        } else if !parens.is_empty()
            && c == b'<'
            && (bytes[i - 1] == b'(' || bytes[i - 1].is_ascii_whitespace())
        {
            quote = Some(b'>');
        } else if !parens.is_empty()
            && matches!(c, b'"' | b'\'')
            && bytes[i - 1].is_ascii_whitespace()
        {
            quote = Some(c);
        } else {
            match c {
                b'[' if i < first_end => brackets.push(i),
                b']' => {
                    if let Some(open) = brackets.pop()
                        && bytes.get(i + 1) == Some(&b'(')
                    {
                        let image =
                            open > 0 && bytes[open - 1] == b'!' && !escaped(bytes, open - 1);
                        let at = open - usize::from(image);
                        found.push((at, i, None, image));
                        parens.push(Some(found.len() - 1));
                        i += 1;
                    }
                }
                b'(' if !parens.is_empty() => parens.push(None),
                b')' => {
                    if let Some(Some(slot)) = parens.pop() {
                        found[slot].2 = Some(i);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    found.sort_unstable_by_key(|r| r.0);
    found
}

impl Markdown {
    pub(super) fn loose_destinations(&mut self) {
        if !self.source.contains("](") {
            return;
        }
        let mut through = 0;
        for i in 0..self.lines.len() {
            let line = &self.lines[i];
            if matches!(
                line.block,
                Block::Metadata | Block::Code(_) | Block::Equation(_) | Block::TableSource
            ) || line.range.end <= through
                || !self.text(i).contains('[')
            {
                continue;
            }
            let base = line.range.start;
            let first_end = line.range.end;
            let mut end = first_end;
            // Keep the extension's eight-line bound, blank-line stop and
            // first continuation containing ')' rule for Markdown images.
            if self.text(i).contains("![") && !matches!(line.block, Block::Table(_)) {
                for j in i + 1..(i + 8).min(self.lines.len()) {
                    if self.text(j).trim().is_empty()
                        || matches!(
                            self.lines[j].block,
                            Block::Metadata
                                | Block::Code(_)
                                | Block::Equation(_)
                                | Block::Table(_)
                                | Block::TableSource
                        )
                    {
                        break;
                    }
                    end = self.lines[j].range.end;
                    if self.text(j).contains(')') {
                        break;
                    }
                }
            }
            let text = &self.source[base..end];
            if !text.contains("](") {
                continue;
            }
            let mut protected = line
                .spans
                .iter()
                .map(|&id| &self.spans[id])
                .filter(|s| {
                    matches!(
                        s.kind,
                        Kind::Code | Kind::Link { .. } | Kind::Math { .. } | Kind::Escape
                    )
                })
                .map(|s| s.range.clone())
                .collect::<Vec<_>>();
            protected.sort_unstable_by_key(|r| r.start);
            // Parsed CommonMark links cannot nest inside one another. Only
            // the next link can be inside an outer fallback label. Looking it
            // up by start avoids rescanning every span for each destination.
            let mut links = line
                .spans
                .iter()
                .map(|&id| &self.spans[id])
                .filter(|s| matches!(s.kind, Kind::Link { image: false, .. }))
                .map(|s| &s.range)
                .collect::<Vec<_>>();
            links.sort_unstable_by_key(|r| r.start);
            let mut cursor = 0;
            let mut protected_to = 0;
            let mut found = Vec::new();
            for (relative, label_end, closing, image) in candidates(text, first_end - base) {
                let from = base + relative;
                if from < through {
                    continue;
                }
                while let Some(span) = protected.get(cursor)
                    && span.start <= from
                {
                    protected_to = protected_to.max(span.end);
                    cursor += 1;
                }
                if from < protected_to
                    || self
                        .html
                        .get(self.html.partition_point(|r| r.end <= from))
                        .is_some_and(|r| r.contains(&from))
                {
                    continue;
                }
                let label_end = base + label_end;
                let start = label_end + 2;
                let closing = closing
                    .map(|p| base + p)
                    .filter(|&p| image || p < first_end);
                let to = closing.unwrap_or(first_end);
                if start > to || (!image && label_end >= first_end) {
                    continue;
                }
                if closing.is_none()
                    && self.source[start..to]
                        .match_indices(['[', ']'])
                        .any(|(i, _)| !escaped(self.source.as_bytes(), start + i))
                {
                    continue;
                }
                let overlay_only = !image
                    && links
                        .get(links.partition_point(|r| r.start <= from))
                        .is_some_and(|inner| inner.end <= label_end);
                let range = from..to + usize::from(closing.is_some());
                if let Block::Table(id) = line.block
                    && !self.tables[id].cells(i).is_some_and(|cells| {
                        cells.iter().any(|c| c.start <= from && range.end <= c.end)
                    })
                {
                    continue;
                }
                let mut target = Destination::inline(&self.source, start..to, closing.is_some());
                if !target.angled() && self.source[target.inner.end..to].trim().is_empty() {
                    // A fallback destination retains the whole raw token
                    // for highlighting. Only its trimmed inner path resolves.
                    target.full.end = to;
                }
                let content = from + 1 + usize::from(image)..label_end;
                through = range.end;
                let span = Span {
                    kind: target.link(
                        &self.source,
                        image,
                        false,
                        matches!(line.block, Block::Table(_)),
                    ),
                    range,
                    content,
                    parent: None,
                };
                if overlay_only {
                    self.overlay_links.push(span);
                } else {
                    found.push(span);
                }
            }
            for span in found {
                let last = self.line_at(span.range.end);
                self.push_span(span, i..last + 1);
            }
        }
    }
}

impl Markdown {
    pub(super) fn selected_link(
        &self,
        line: usize,
        selected: &Range<usize>,
    ) -> Option<(Range<usize>, Range<usize>)> {
        let text = self.text(line);
        if !text.contains("](") {
            return None;
        }
        let base = self.lines[line].range.start;
        for (start, label_end, end, image) in candidates(text, text.len()) {
            let Some(end) = end else { continue };
            if image || text[label_end + 2..end].trim().is_empty() {
                continue;
            }
            let whole = base + start..base + end + 1;
            let label = base + start + 1..base + label_end;
            if whole == *selected || label == *selected {
                return Some((whole, label));
            }
        }
        None
    }
}

// The web editor treats [[...]] as a line-local extension, including an
// incomplete final target. CommonMark's optional wiki parser can consume
// the following line and treats escaped pipes as alias separators.
impl Markdown {
    pub(super) fn wiki_destinations(&mut self) {
        if !self.source.contains("[[") {
            return;
        }
        for i in 0..self.lines.len() {
            let line = &self.lines[i];
            if matches!(
                line.block,
                Block::Metadata | Block::Code(_) | Block::Equation(_) | Block::TableSource
            ) || !self.text(i).contains("[[")
            {
                continue;
            }
            let mut protected = line
                .spans
                .iter()
                .filter_map(|&id| {
                    let s = &self.spans[id];
                    match &s.kind {
                        Kind::Code | Kind::Math { .. } | Kind::Link { image: true, .. } => {
                            Some(s.range.clone())
                        }
                        Kind::Link { target, .. } => Some(target.full.clone()),
                        _ => None,
                    }
                })
                .collect::<Vec<_>>();
            protected.sort_unstable_by_key(|r| r.start);
            let mut spans = Vec::new();
            let source = &self.source;
            let bytes = source.as_bytes();
            let mut cursor = line.range.start;
            let mut protected = protected.iter().peekable();
            let mut skip_to = 0;
            while let Some(index) = source[cursor..line.range.end].find("[[") {
                let bracket = cursor + index;
                cursor = bracket + 2;
                let image = bracket > line.range.start
                    && bytes[bracket - 1] == b'!'
                    && !escaped(bytes, bracket - 1);
                let from = bracket - usize::from(image);
                while let Some(r) = protected.next_if(|r| r.start <= from) {
                    skip_to = skip_to.max(r.end);
                }
                if from < skip_to
                    || escaped(bytes, bracket)
                    || self
                        .html
                        .get(self.html.partition_point(|r| r.end <= from))
                        .is_some_and(|r| r.contains(&from))
                {
                    continue;
                }
                let cell = if let Block::Table(id) = line.block {
                    let Some(cells) = self.tables[id].cells(i) else {
                        break;
                    };
                    let pos = cells.partition_point(|cell| cell.end <= from);
                    let Some(cell) = cells
                        .get(pos)
                        .filter(|c| c.start <= from && cursor <= c.end)
                    else {
                        continue;
                    };
                    Some(cell)
                } else {
                    None
                };
                let limit = cell.map_or(line.range.end, |c| c.end);
                let end = source[cursor..limit]
                    .find("]]")
                    .map(|offset| cursor + offset);
                let closed = end.is_some();
                let close = end.unwrap_or(limit);
                // Serialized GFM cells use \| for the decoded alias pipe.
                let pipe = source[cursor..close]
                    .match_indices('|')
                    .map(|(i, _)| cursor + i)
                    .find(|&at| cell.is_some() || !escaped(bytes, at));
                let stop = pipe.map_or(close, |p| {
                    p - usize::from(cell.is_some() && p > cursor && bytes[p - 1] == b'\\')
                });
                let target = Destination::wiki(source, cursor..stop, closed);
                let mut content = target.inner.clone();
                if let Some(pipe) = pipe {
                    let label = &source[pipe + 1..close];
                    if !label.trim().is_empty() {
                        let start = close - label.trim_start().len();
                        content = start..start + label.trim().len();
                    }
                }
                cursor = close + if closed { 2 } else { 0 };
                spans.push(Span {
                    kind: target.link(source, image, true, cell.is_some()),
                    range: from..cursor,
                    content,
                    parent: None,
                });
            }
            for span in spans {
                self.push_span(span, i..i + 1);
            }
        }
    }
}

/// A source target belongs to exactly one parsed document. The display name,
/// the literal bytes to replace and the destination used for navigation may
/// all differ. The range excludes angle brackets, aliases and titles.
#[derive(Debug, PartialEq, Eq)]
pub struct ResourceTarget<'a> {
    pub syntax: Range<usize>,
    pub range: Range<usize>,
    pub destination: &'a str,
    pub image: bool,
    pub wiki: bool,
    pub closed: bool,
    pub angled: bool,
    pub inside: bool,
}

impl Markdown {
    pub fn resource_target(
        &self,
        id: usize,
        active: &[crate::Selection],
    ) -> Option<ResourceTarget<'_>> {
        self.target(self.spans.get(id)?, active, false)
    }

    fn target<'a>(
        &'a self,
        span: &'a Span,
        active: &[crate::Selection],
        picker: bool,
    ) -> Option<ResourceTarget<'a>> {
        let Kind::Link {
            destination,
            image,
            target,
            wiki,
        } = &span.kind
        else {
            return None;
        };
        let within = |r: &Range<usize>| {
            active
                .iter()
                .any(|s| r.start <= s.start() && s.end() <= r.end)
        };
        let mut range = target.inner.clone();
        let end = span.range.end - usize::from(target.closed);
        if *wiki {
            if within(&target.full) {
                range.end = target.full.end;
            }
        } else if !target.angled()
            && range.end < end
            && self.source[range.end..end].trim().is_empty()
            && (target.full.end == end
                || (*image || picker)
                    && active
                        .iter()
                        .any(|s| s.start() > range.end && s.end() <= end))
        {
            // A gap after a recognized image path is editable as part of
            // that path while the caret is in the gap.
            range.end = end;
        }
        let inside = within(&range);
        Some(ResourceTarget {
            syntax: span.range.clone(),
            range,
            destination,
            image: *image,
            wiki: *wiki,
            closed: target.closed,
            angled: target.angled(),
            inside,
        })
    }

    pub fn resource_at(&self, selection: crate::Selection) -> Option<ResourceTarget<'_>> {
        let line = self.lines.get(self.line_at(selection.start()))?;
        let next = self
            .overlay_links
            .partition_point(|s| s.range.end < selection.start());
        let outer = self
            .overlay_links
            .get(next)
            .filter(|s| s.range.start <= selection.start() && s.range.end >= selection.end());
        line.spans
            .iter()
            .map(|&id| &self.spans[id])
            .chain(outer)
            .filter_map(|span| {
                if span.range.start > selection.start() || span.range.end < selection.end() {
                    return None;
                }
                let target = self.target(span, &[selection], true)?;
                if !target.wiki && !target.image && outer.is_some_and(|s| s.range != span.range) {
                    return None;
                }
                (target.closed || target.wiki || target.inside).then_some(target)
            })
            .min_by_key(|r| (!r.inside, r.syntax.len()))
    }

    /// Text of the inactive link widget. Its spelling can differ both from
    /// the literal source bytes and from the encoded navigation URI.
    pub fn link_text<'a>(&'a self, span: &'a Span) -> Cow<'a, str> {
        let Kind::Link {
            destination,
            wiki,
            target,
            ..
        } = &span.kind
        else {
            return Cow::Borrowed(&self.source[span.content.clone()]);
        };
        if !wiki && span.content.is_empty() {
            return Cow::Borrowed(
                destination
                    .rsplit('/')
                    .next()
                    .filter(|v| !v.is_empty())
                    .unwrap_or(destination),
            );
        }
        let raw = &self.source[span.content.clone()];
        let in_cell = matches!(
            self.lines[self.line_at(span.range.start)].block,
            Block::Table(_)
        );
        let label = if in_cell {
            Cow::Owned(super::table::decode(raw))
        } else {
            Cow::Borrowed(raw)
        };
        if *wiki {
            if span.content == target.inner && super::pdf::wiki_uri(&label).is_none() {
                return Cow::Borrowed(destination);
            }
            if label.contains("\\|") {
                return Cow::Owned(label.replace("\\|", "|"));
            }
        }
        label
    }

    // An empty link label displays the last component, or the whole URL
    // when it ends in a slash. Preserve exact offsets for pointer actions.
    pub fn link_label(&self, span: &Span) -> Range<usize> {
        if span.content.is_empty()
            && let Kind::Link {
                target,
                image: false,
                ..
            } = &span.kind
        {
            let raw = &self.source[target.inner.clone()];
            let suffix = raw
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(raw);
            return target.inner.end - suffix.len()..target.inner.end;
        }
        span.content.clone()
    }
}
