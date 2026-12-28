//! Source-preserving Markdown properties shared by preview, Note Details and workspace search.
use saphyr_parser::{Event, Parser, ScalarStyle, Span, Tag};
use std::borrow::Cow;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    /// From byte zero through the closing fence line ending (or EOF).
    pub range: Range<usize>,
    /// YAML source between the opening line ending and the closing fence.
    pub body_range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    None,
    Invalid { envelope: Option<Envelope> },
    Valid { envelope: Envelope, managed: bool },
}

impl Status {
    pub fn envelope(&self) -> Option<&Envelope> {
        match self {
            Self::None => None,
            Self::Invalid { envelope } => envelope.as_ref(),
            Self::Valid { envelope, .. } => Some(envelope),
        }
    }
    pub fn hidden_envelope(&self) -> Option<&Envelope> {
        match self {
            Self::Valid {
                envelope,
                managed: true,
            } => Some(envelope),
            _ => None,
        }
    }
}

fn fence(line: &str) -> bool {
    line.trim_end_matches([' ', '\t']) == "---"
}

// Do not scan or copy the Markdown body on each editor change.
const LIMIT: usize = 256 * 1024;
pub fn header(text: &ropey::Rope) -> String {
    if !text.bytes().take(3).eq(b"---".iter().copied()) {
        return String::new();
    }
    let mut result = String::new();
    for (index, line) in text.lines().enumerate() {
        if result.len() + line.len_bytes() > LIMIT {
            return if index == 0 {
                String::new()
            } else {
                "---".into()
            };
        }
        let line = line.to_string();
        let marker = fence(line.trim_end_matches(['\r', '\n']));
        if index == 0 && !marker {
            break;
        }
        result.push_str(&line);
        if index > 0 && marker {
            break;
        }
    }
    result
}

fn envelope(source: &str) -> Result<Option<Envelope>, ()> {
    let mut start = 0;
    let mut body = 0;
    while start < source.len() && start < LIMIT {
        let rest = &source[start..];
        let n = rest.find(['\n', '\r']).unwrap_or(rest.len());
        let next = start
            + n
            + if rest[n..].starts_with("\r\n") {
                2
            } else {
                usize::from(n < rest.len())
            };
        if start == 0 {
            if !fence(&rest[..n]) {
                return Ok(None);
            }
            body = next;
        } else if fence(&rest[..n]) && next <= LIMIT {
            return Ok(Some(Envelope {
                range: 0..next,
                body_range: body..start,
            }));
        }
        start = next;
    }
    if start == 0 { Ok(None) } else { Err(()) }
}

pub fn inspect(source: &str) -> Status {
    parse(source).status
}

#[derive(Clone)]
struct Node {
    kind: NodeKind,
    span: Range<usize>,
}

#[derive(Clone)]
enum NodeKind {
    Scalar {
        value: String,
        style: ScalarStyle,
        anchor: bool,
        tag: Option<Tag>,
    },
    Sequence {
        anchor: bool,
        tag: Option<Tag>,
        items: Vec<Node>,
    },
    Mapping {
        anchor: bool,
        tag: Option<Tag>,
        entries: Vec<(Node, Node)>,
    },
    Alias,
}

struct Frame {
    sequence: bool,
    anchor: bool,
    tag: Option<Tag>,
    start: usize,
    items: Vec<Node>,
    entries: Vec<(Node, Node)>,
    key: Option<Node>,
}

fn char_to_byte(body: &str) -> Vec<usize> {
    let mut map: Vec<usize> = body.char_indices().map(|(i, _)| i).collect();
    map.push(body.len());
    map
}

fn bytes(span: &Span, map: &[usize]) -> Range<usize> {
    let start = map
        .get(span.start.index())
        .copied()
        .unwrap_or(body_len(map));
    let end = map.get(span.end.index()).copied().unwrap_or(body_len(map));
    start.min(end)..start.max(end)
}

fn body_len(map: &[usize]) -> usize {
    map.last().copied().unwrap_or(0)
}

fn parse_root(body: &str) -> Option<Option<Node>> {
    let map = char_to_byte(body);
    let parser = Parser::new_from_str(body);
    let mut stack: Vec<Frame> = Vec::new();
    let mut root: Option<Node> = None;
    let mut finished = false;
    let mut multiple = false;
    for item in parser {
        if stack.len() > 64 {
            return None;
        }
        let (event, span) = item.ok()?;
        let span = bytes(&span, &map);
        match event {
            Event::StreamStart | Event::StreamEnd => {}
            Event::DocumentStart(_) => {}
            Event::DocumentEnd => {
                if root.is_some() {
                    finished = true;
                }
            }
            Event::Alias(_) => {
                let node = Node {
                    kind: NodeKind::Alias,
                    span,
                };
                attach(&mut stack, &mut root, node, finished, &mut multiple);
            }
            Event::Scalar(value, style, anchor, tag) => {
                let node = Node {
                    kind: NodeKind::Scalar {
                        value: value.into_owned(),
                        style,
                        anchor: anchor != 0,
                        tag: tag.map(Cow::into_owned),
                    },
                    span,
                };
                attach(&mut stack, &mut root, node, finished, &mut multiple);
            }
            Event::SequenceStart(anchor, tag) => {
                if stack.is_empty() && (root.is_some() || finished) {
                    multiple = true;
                }
                stack.push(Frame {
                    sequence: true,
                    anchor: anchor != 0,
                    tag: tag.map(Cow::into_owned),
                    start: span.start,
                    items: Vec::new(),
                    entries: Vec::new(),
                    key: None,
                });
            }
            Event::MappingStart(anchor, tag) => {
                if stack.is_empty() && (root.is_some() || finished) {
                    multiple = true;
                }
                stack.push(Frame {
                    sequence: false,
                    anchor: anchor != 0,
                    tag: tag.map(Cow::into_owned),
                    start: span.start,
                    items: Vec::new(),
                    entries: Vec::new(),
                    key: None,
                });
            }
            Event::SequenceEnd | Event::MappingEnd => {
                let frame = stack.pop()?;
                // The scanner includes a same-line comment in the span
                // of a closing bracket. Stop at that token, so replacing
                // a flow list cannot also replace the following comment.
                let end = if frame.sequence
                    && body.as_bytes().get(frame.start) == Some(&b'[')
                    && body.as_bytes().get(span.start) == Some(&b']')
                {
                    span.start + 1
                } else {
                    span.end.max(frame.start)
                };
                let node = if frame.sequence {
                    Node {
                        kind: NodeKind::Sequence {
                            anchor: frame.anchor,
                            tag: frame.tag,
                            items: frame.items,
                        },
                        span: frame.start..end,
                    }
                } else {
                    if frame.key.is_some() {
                        return None;
                    }
                    Node {
                        kind: NodeKind::Mapping {
                            anchor: frame.anchor,
                            tag: frame.tag,
                            entries: frame.entries,
                        },
                        span: frame.start..end,
                    }
                };
                attach(&mut stack, &mut root, node, finished, &mut multiple);
            }
            Event::Nothing => {}
        }
    }
    if multiple {
        return None;
    }
    Some(root)
}

fn attach(
    stack: &mut [Frame],
    root: &mut Option<Node>,
    node: Node,
    finished: bool,
    multiple: &mut bool,
) {
    if let Some(frame) = stack.last_mut() {
        if frame.sequence {
            frame.items.push(node);
        } else if let Some(key) = frame.key.take() {
            frame.entries.push((key, node));
        } else {
            frame.key = Some(node);
        }
    } else if root.is_none() && !finished {
        *root = Some(node);
    } else {
        *multiple = true;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScalarKind {
    String,
    Bool,
    Number,
    Date,
    Null,
    Unsupported,
}

fn resolve_scalar(value: &str, style: ScalarStyle, raw: &str) -> Option<ScalarKind> {
    if matches!(style, ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted) {
        return Some(ScalarKind::String);
    }
    if style != ScalarStyle::Plain {
        return Some(ScalarKind::Unsupported);
    }
    if raw.trim() != raw || value.is_empty() {
        return Some(ScalarKind::Unsupported);
    }
    if parse_bool(value).is_some() {
        return Some(ScalarKind::Bool);
    }
    if matches!(value, "null" | "Null" | "NULL" | "~") {
        return Some(ScalarKind::Null);
    }
    match parse_timestamp_kind(value) {
        Timestamp::Valid => return Some(ScalarKind::Date),
        Timestamp::Invalid => return Some(ScalarKind::Unsupported),
        Timestamp::No => {}
    }
    if let Some(number) = parse_number(value) {
        return Some(match number {
            Number::Safe => ScalarKind::Number,
            Number::Unsafe => ScalarKind::Unsupported,
        });
    }
    Some(ScalarKind::String)
}

fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    }
}

enum Number {
    Safe,
    Unsafe,
}

fn parse_number(value: &str) -> Option<Number> {
    let bytes = value.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut i = 0;
    if matches!(bytes[0], b'+' | b'-') {
        i = 1;
    }
    let rest = &value[i..];
    if matches!(rest, ".inf" | ".Inf" | ".INF" | ".nan" | ".NaN" | ".NAN") {
        return Some(Number::Unsafe);
    }
    let signed = i > 0;
    if !signed {
        if let Some(hex) = rest.strip_prefix("0x") {
            if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            return Some(match i128::from_str_radix(hex, 16) {
                Ok(n) if n.unsigned_abs() <= 9_007_199_254_740_991 => Number::Safe,
                _ => Number::Unsafe,
            });
        }
        if let Some(octal) = rest.strip_prefix("0o") {
            if octal.is_empty() || !octal.bytes().all(|b| matches!(b, b'0'..=b'7')) {
                return None;
            }
            return Some(match i128::from_str_radix(octal, 8) {
                Ok(n) if n.unsigned_abs() <= 9_007_199_254_740_991 => Number::Safe,
                _ => Number::Unsafe,
            });
        }
    }
    // Plain integer: optional sign followed only by decimal digits.
    let digits = rest;
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        let parsed = if signed {
            value.parse::<i128>()
        } else {
            digits.parse::<i128>()
        };
        return Some(match parsed {
            Ok(n) if n.unsigned_abs() <= 9_007_199_254_740_991 => Number::Safe,
            _ => Number::Unsafe,
        });
    }
    // YAML 1.2 core float: .digits | digits(.digits*)?, optional exponent.
    let mut at = 0;
    let mut before = 0;
    while at < digits.len() && digits.as_bytes()[at].is_ascii_digit() {
        at += 1;
        before += 1;
    }
    let mut dot = false;
    let mut after_dot = 0;
    if at < digits.len() && digits.as_bytes()[at] == b'.' {
        dot = true;
        at += 1;
        while at < digits.len() && digits.as_bytes()[at].is_ascii_digit() {
            at += 1;
            after_dot += 1;
        }
    }
    if before == 0 && after_dot == 0 {
        return None;
    }
    let mut exponent = false;
    if at < digits.len() && matches!(digits.as_bytes()[at], b'e' | b'E') {
        exponent = true;
        at += 1;
        if at < digits.len() && matches!(digits.as_bytes()[at], b'+' | b'-') {
            at += 1;
        }
        let start = at;
        while at < digits.len() && digits.as_bytes()[at].is_ascii_digit() {
            at += 1;
        }
        if at == start {
            return None;
        }
    }
    if at != digits.len() || (!dot && !exponent) {
        return None;
    }
    let parsed = value.parse::<f64>().ok()?;
    if !parsed.is_finite() {
        return Some(Number::Unsafe);
    }
    if parsed.fract() == 0.0 && parsed.abs() > 9_007_199_254_740_991.0 {
        return Some(Number::Unsafe);
    }
    Some(Number::Safe)
}

enum Timestamp {
    No,
    Valid,
    Invalid,
}

fn parse_timestamp_kind(value: &str) -> Timestamp {
    let bytes = value.as_bytes();
    if bytes.len() < 10 {
        return Timestamp::No;
    }
    if !(bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit))
    {
        return Timestamp::No;
    }
    let year: i32 = value[0..4].parse().unwrap_or(-1);
    let month: u32 = value[5..7].parse().unwrap_or(0);
    let day: u32 = value[8..10].parse().unwrap_or(0);
    if value.len() == 10 {
        return if valid_date(year, month, day) {
            Timestamp::Valid
        } else {
            Timestamp::Invalid
        };
    }
    let rest = &value[10..];
    let time = if let Some(time) = rest.strip_prefix(['T', 't']) {
        time
    } else if rest.starts_with([' ', '\t']) {
        let time = rest.trim_start_matches([' ', '\t']);
        if time.is_empty() {
            return Timestamp::No;
        }
        time
    } else {
        return Timestamp::No;
    };
    if !valid_date(year, month, day) {
        return Timestamp::Invalid;
    }
    if valid_datetime(time) {
        Timestamp::Valid
    } else {
        Timestamp::Invalid
    }
}

/// The source reader and typed controls accept the same timestamps.
pub fn is_timestamp(value: &str) -> bool {
    matches!(parse_timestamp_kind(value), Timestamp::Valid)
}

fn valid_date(year: i32, month: u32, day: u32) -> bool {
    if year < 1 || !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    day <= max
}

fn valid_datetime(time: &str) -> bool {
    let bytes = time.as_bytes();
    if bytes.len() < 8
        || !bytes[0..2].iter().all(u8::is_ascii_digit)
        || bytes[2] != b':'
        || !bytes[3..5].iter().all(u8::is_ascii_digit)
        || bytes[5] != b':'
        || !bytes[6..8].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let hour: u32 = time[0..2].parse().unwrap_or(99);
    let minute: u32 = time[3..5].parse().unwrap_or(99);
    let second: u32 = time[6..8].parse().unwrap_or(99);
    if hour > 23 || minute > 59 || second > 59 {
        return false;
    }
    let mut rest = &time[8..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let count = fraction.bytes().take_while(|b| b.is_ascii_digit()).count();
        if count == 0 {
            return false;
        }
        rest = &fraction[count..];
    }
    let rest = rest.trim_start_matches([' ', '\t']);
    if rest.is_empty() {
        return true;
    }
    if rest == "Z" || rest == "z" {
        return true;
    }
    let Some(zone) = rest.strip_prefix(['+', '-']) else {
        return false;
    };
    let zone_bytes = zone.as_bytes();
    if zone_bytes.len() == 2 && zone_bytes.iter().all(u8::is_ascii_digit) {
        let hours: u32 = zone.parse().unwrap_or(99);
        return hours <= 23;
    }
    if zone_bytes.len() == 5
        && zone_bytes[0..2].iter().all(u8::is_ascii_digit)
        && zone_bytes[2] == b':'
        && zone_bytes[3..5].iter().all(u8::is_ascii_digit)
    {
        let hours: u32 = zone[0..2].parse().unwrap_or(99);
        let minutes: u32 = zone[3..5].parse().unwrap_or(99);
        return hours <= 23 && minutes <= 59;
    }
    false
}

fn trailing_comment(source: &str, end: usize) -> bool {
    source[end..]
        .trim_start_matches([' ', '\t'])
        .starts_with('#')
}

// Item comments are not represented in a typed string list. Examine the
// gaps between the scanner's actual scalar tokens, so braces, apostrophes
// and # inside a string cannot hide a comment in the following gap.
fn sequence_has_comment(source: &str, span: Range<usize>, items: &[Node]) -> bool {
    let mut previous = span.start;
    for item in items {
        let range = token(item, source);
        if source
            .get(previous..range.start)
            .is_none_or(|gap| gap.contains('#'))
        {
            return true;
        }
        previous = range.end;
    }
    source
        .get(previous..span.end)
        .is_none_or(|gap| gap.contains('#'))
        || (source.as_bytes().get(span.start) != Some(&b'[') && trailing_comment(source, span.end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn managed(src: &str) -> Option<bool> {
        match inspect(src) {
            Status::Valid { managed, .. } => Some(managed),
            Status::Invalid { .. } => None,
            Status::None => panic!("not frontmatter"),
        }
    }

    #[test]
    fn envelope_and_classification() {
        assert_eq!(managed("---\n---\n"), Some(true));
        assert_eq!(managed("---\r\n---\r\n"), Some(true));
        assert_eq!(managed("---\r---\r"), Some(true));
        assert_eq!(managed("---"), None);
        assert_eq!(managed("---\ntitle: Note\n---\nBody"), Some(true));
        assert_eq!(managed("---\ntitle: Note # keep\n---\n"), Some(true));
        assert_eq!(managed("---\n{a: 1, b: two}\n---\n"), Some(true));
        assert_eq!(managed("---\nnull\n---\n"), None);
        assert_eq!(managed("---\n~\n---\n"), None);
        assert_eq!(managed("---\na: 1\na: 2\n---\n"), None);
        assert_eq!(managed("---\n1: a\n---\n"), None);
        assert_eq!(managed("---\na: [x, y]\n---\n"), Some(true));
        assert_eq!(managed("---\na: [x, y] # c\n---\n"), Some(false));
        assert_eq!(managed("---\na:\n  - one # keep\n---\n"), Some(false));
        assert_eq!(managed("---\na:\n  - one\n  - two\n---\n"), Some(true));
        assert_eq!(managed("---\na: [x, 1]\n---\n"), Some(false));
        assert_eq!(managed("---\na: [1, 2]\n---\n"), Some(false));
        assert_eq!(managed("---\na: {b: c}\n---\n"), Some(false));
        assert_eq!(managed("---\na:\n---\n"), Some(false));
        assert_eq!(managed("---\na: &x one\n---\n"), Some(false));
        assert_eq!(managed("---\na: !custom one\n---\n"), Some(false));
        assert_eq!(managed("---\na: !!str 123\n---\n"), Some(false));
        assert_eq!(managed("---\na: |\n  x\n---\n"), Some(false));
        assert_eq!(managed("---\na: \"x\\ny\"\n---\n"), Some(false));
        assert_eq!(managed("---\na: 9007199254740993\n---\n"), Some(false));
        assert_eq!(managed("---\na: 9007199254740991\n---\n"), Some(true));
        assert_eq!(managed("---\na: 2026-07-14\n---\n"), Some(true));
        assert_eq!(managed("---\na: 0001-01-01\n---\n"), Some(true));
        assert_eq!(managed("---\na: 2026-02-30\n---\n"), Some(false));
        assert_eq!(managed("---\na: 2026-07-14T10:20:30Z\n---\n"), Some(true));
        assert_eq!(managed("---\na: true\n---\n"), Some(true));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Number(f64),
    Boolean(bool),
    Date(String),
    List(Vec<String>),
    Null,
    Unsupported,
}
#[derive(Clone, Debug)]
pub struct Property {
    pub key: String,
    pub value: Value,
    pub key_range: Range<usize>,
    pub value_range: Range<usize>,
}
#[derive(Clone, Debug)]
pub struct Parsed {
    pub status: Status,
    pub fields: Vec<Property>,
    flow: Option<Range<usize>>,
}

// The scanner includes trailing whitespace and comments in quoted token spans.
fn token(node: &Node, body: &str) -> Range<usize> {
    let mut range = node.span.clone();
    let raw = &body[range.clone()];
    match &node.kind {
        NodeKind::Scalar {
            style: ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted,
            ..
        } => {
            let quote = raw.as_bytes().first().copied().unwrap_or(0);
            let mut i = 1;
            while i < raw.len() {
                if raw.as_bytes()[i] == quote {
                    if quote == b'\'' && raw.as_bytes().get(i + 1) == Some(&quote) {
                        i += 2;
                        continue;
                    }
                    range.end = range.start + i + 1;
                    break;
                }
                i += if quote == b'"' && raw.as_bytes()[i] == b'\\' {
                    2
                } else {
                    1
                };
            }
        }
        NodeKind::Sequence { items, .. } if !raw.starts_with('[') => {
            if let Some(last) = items.last() {
                range.end = token(last, body).end;
            }
        }
        _ => {}
    }
    range
}

fn typed(node: &Node, body: &str) -> Value {
    let raw = &body[token(node, body)];
    match &node.kind {
        NodeKind::Scalar {
            value,
            style,
            anchor: false,
            tag: None,
        } if !value.contains(['\n', '\r']) && !raw.contains(['\n', '\r']) => {
            match resolve_scalar(value, *style, raw) {
                Some(ScalarKind::Bool) => Value::Boolean(parse_bool(value).unwrap()),
                Some(ScalarKind::Number) => {
                    let number = if let Some(hex) = value.strip_prefix("0x") {
                        u64::from_str_radix(hex, 16).ok().map(|n| n as f64)
                    } else if let Some(oct) = value.strip_prefix("0o") {
                        u64::from_str_radix(oct, 8).ok().map(|n| n as f64)
                    } else {
                        value.parse().ok()
                    };
                    number.map_or(Value::Unsupported, Value::Number)
                }
                Some(ScalarKind::String) => Value::Text(value.clone()),
                Some(ScalarKind::Date) => Value::Date(value.clone()),
                Some(ScalarKind::Null) => Value::Null,
                _ => Value::Unsupported,
            }
        }
        NodeKind::Sequence {
            anchor: false,
            tag: None,
            items,
        } if !sequence_has_comment(body, token(node, body), items) => {
            let mut strings = Vec::new();
            for item in items {
                if !matches!(item.kind, NodeKind::Scalar { .. }) {
                    return Value::Unsupported;
                }
                let Value::Text(value) = typed(item, body) else {
                    return Value::Unsupported;
                };
                strings.push(value);
            }
            Value::List(strings)
        }
        _ => Value::Unsupported,
    }
}

pub fn parse(source: &str) -> Parsed {
    let mut parsed = Parsed {
        status: Status::None,
        fields: vec![],
        flow: None,
    };
    let envelope = match envelope(source) {
        Ok(Some(env)) => env,
        Ok(None) => return parsed,
        Err(()) => {
            parsed.status = Status::Invalid { envelope: None };
            return parsed;
        }
    };
    let body = &source[envelope.body_range.clone()];
    let absolute =
        |r: Range<usize>| r.start + envelope.body_range.start..r.end + envelope.body_range.start;
    let read = || {
        let mut fields = Vec::new();
        let mut keys = std::collections::HashSet::new();
        let Some(root) = parse_root(body)? else {
            return Some((true, fields, None));
        };
        let NodeKind::Mapping {
            entries,
            anchor,
            tag,
        } = &root.kind
        else {
            return None;
        };
        let flow = body[root.span.clone()]
            .starts_with('{')
            .then(|| absolute(root.span.clone()));
        let mut managed = !*anchor && tag.is_none();
        for (key, node) in entries {
            let Value::Text(name) = typed(key, body) else {
                return None;
            };
            if !keys.insert(name.clone()) {
                return None;
            }
            // Task due dates have an explicit date schema. Some existing
            // notes quote the ISO date. Present the same control and keep
            // the authored scalar untouched until the date itself changes.
            let value = match typed(node, body) {
                Value::Text(date)
                    if name == "task-due" && date.len() == 10 && is_timestamp(&date) =>
                {
                    Value::Date(date)
                }
                value => value,
            };
            let range = token(node, body);
            managed &= !matches!(value, Value::Unsupported | Value::Null)
                && !name.trim().is_empty()
                && !(matches!(value, Value::List(_)) && trailing_comment(body, range.end));
            fields.push(Property {
                key: name,
                value,
                key_range: absolute(token(key, body)),
                value_range: absolute(range),
            });
        }
        Some((managed, fields, flow))
    };
    if let Some((managed, fields, flow)) = read() {
        parsed.status = Status::Valid { envelope, managed };
        parsed.fields = fields;
        parsed.flow = flow;
    } else {
        parsed.status = Status::Invalid {
            envelope: Some(envelope),
        };
    }
    parsed
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("string serialization")
}
fn name(key: &str) -> String {
    if key.starts_with(|c: char| c.is_alphabetic())
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        && parse_bool(key).is_none()
        && !key.eq_ignore_ascii_case("null")
    {
        key.into()
    } else {
        quoted(key)
    }
}
fn encode(value: &Value) -> Result<String, &'static str> {
    Ok(match value {
        Value::Text(s) => quoted(s),
        Value::Boolean(b) => b.to_string(),
        Value::Number(n) if n.is_finite() => n.to_string(),
        Value::Date(s) if matches!(parse_timestamp_kind(s), Timestamp::Valid) => s.clone(),
        Value::List(items) => format!(
            "[{}]",
            items
                .iter()
                .map(|s| quoted(s))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => return Err("This value cannot be saved safely."),
    })
}

/// Commit a validated property change as one minimal edit. Move endpoints
/// past any inserted header, retaining their original direction and affinity.
pub fn apply(
    session: &mut crate::Session,
    expected_source: &str,
    updated_source: &str,
) -> Result<Option<crate::Commit>, crate::EditorError> {
    let before = session.snapshot();
    if before.text() != expected_source {
        return Err(crate::EditorError::StaleRevision);
    }
    if expected_source == updated_source {
        return Ok(None);
    }
    let edit = crate::reconcile::replacement(0, expected_source, updated_source, true);
    let selection_after = edit.map_points(session.selections(), |_| crate::Affinity::Right)?;
    session
        .apply_many(crate::Transaction {
            expected_revision: before.revision,
            edits: vec![edit],
            selection_after,
            origin: crate::Origin::Host,
            history_group: crate::HistoryGroup::Isolated,
        })
        .map(Some)
}

/// Insert (no previous key), replace/rename, or remove (no replacement).
/// Validate the entire resulting header and untouched body before dispatch.
pub fn edit(
    source: &str,
    previous: Option<&str>,
    replacement: Option<(&str, Value)>,
) -> Result<String, &'static str> {
    const UNSAFE: &str = "Edit this YAML directly to preserve its structure.";
    let parsed = parse(source);
    let nl = match source.find(['\n', '\r']).map(|i| &source[i..]) {
        Some(s) if s.starts_with("\r\n") => "\r\n",
        Some(s) if s.starts_with('\r') => "\r",
        _ => "\n",
    };
    let env = match &parsed.status {
        Status::None => None,
        Status::Valid { envelope, .. } => Some(envelope),
        Status::Invalid { .. } => return Err(UNSAFE),
    };
    // A visible mapping can contain nested objects, aliases or commented
    // lists. Only touch a supported value in place (or append a new key).
    // Never rename/delete nodes in such a mapping or reserialize its siblings.
    let mixed = matches!(parsed.status, Status::Valid { managed: false, .. });
    if mixed && previous.is_some() && replacement.as_ref().map(|(key, _)| *key) != previous {
        return Err(UNSAFE);
    }
    let mut expected: Vec<_> = parsed
        .fields
        .iter()
        .map(|f| (f.key.clone(), f.value.clone()))
        .collect();
    let mut out = source.to_owned();
    if let Some((key, _)) = &replacement {
        if key.trim().is_empty() || key.contains(['\n', '\r']) || key.chars().count() > 1024 {
            return Err("Enter a valid field name.");
        }
        if parsed
            .fields
            .iter()
            .any(|f| Some(f.key.as_str()) != previous && f.key == *key)
        {
            return Err("This field already exists.");
        }
    }
    if let Some(old) = previous {
        let i = parsed
            .fields
            .iter()
            .position(|f| f.key == old)
            .ok_or("The field has changed.")?;
        let f = &parsed.fields[i];
        if matches!(f.value, Value::Unsupported | Value::Null) {
            return Err(UNSAFE);
        }
        if let Some((key, value)) = replacement {
            if f.value != value {
                let text = encode(&value)?;
                out.replace_range(f.value_range.clone(), &text);
            }
            if key != old {
                out.replace_range(f.key_range.clone(), &name(key));
            }
            expected[i] = (key.into(), value);
        } else {
            expected.remove(i);
            let mut range = f.key_range.start..f.value_range.end;
            if let Some(flow) = &parsed.flow {
                let end = parsed
                    .fields
                    .get(i + 1)
                    .map_or(flow.end - 1, |next| next.key_range.start);
                if let Some(comma) = source[range.end..end].find(',') {
                    range.end += comma + 1;
                } else if i > 0 {
                    let start = parsed.fields[i - 1].value_range.end;
                    range.start = start + source[start..range.start].rfind(',').ok_or(UNSAFE)?;
                }
                if source[range.clone()].contains('#') {
                    return Err(UNSAFE);
                }
            } else {
                let start = source[..range.start]
                    .rfind(['\n', '\r'])
                    .map_or(0, |p| p + 1);
                if !source[start..range.start].trim().is_empty() {
                    return Err(UNSAFE);
                }
                range.start = start;
                let tail = &source[range.end..];
                let end = tail.find(['\n', '\r']).unwrap_or(tail.len());
                range.end += end
                    + if tail[end..].starts_with("\r\n") {
                        2
                    } else {
                        usize::from(end < tail.len())
                    };
            }
            out.replace_range(range, "");
        }
    } else {
        let (key, value) = replacement.ok_or("Choose a field.")?;
        let pair = format!("{}: {}", name(key), encode(&value)?);
        if let Some(flow) = &parsed.flow {
            let at = flow.end - 1;
            let separator = if expected.is_empty() {
                ""
            } else if source[..at].trim_end().ends_with(',') {
                " "
            } else {
                ", "
            };
            out.insert_str(at, &format!("{separator}{pair}"));
        } else if let Some(env) = env {
            let indent = parsed.fields.first().map_or("", |f| {
                source[..f.key_range.start]
                    .rsplit(['\r', '\n'])
                    .next()
                    .unwrap_or("")
            });
            if !indent.trim().is_empty() {
                return Err(UNSAFE);
            }
            out.insert_str(env.body_range.end, &format!("{indent}{pair}{nl}"));
        } else {
            out.insert_str(0, &format!("---{nl}{pair}{nl}---{nl}"));
        }
        expected.push((key.into(), value));
    }
    let check = parse(&out);
    let Status::Valid { envelope, managed } = &check.status else {
        return Err(UNSAFE);
    };
    // Converting an annotated scalar to a flow list keeps the annotation
    // intact, but the result must stay visible in source. The exact typed
    // fields and unchanged body are still verified below.
    let annotated_list = check.fields.iter().any(|field| {
        matches!(field.value, Value::List(_)) && trailing_comment(&out, field.value_range.end)
    });
    if (!mixed && !managed && !annotated_list)
        || (mixed
            && parsed
                .fields
                .iter()
                .zip(&check.fields)
                .any(|(before, after)| {
                    matches!(before.value, Value::Unsupported | Value::Null)
                        && source[before.value_range.clone()] != out[after.value_range.clone()]
                }))
    {
        return Err(UNSAFE);
    }
    if out[envelope.range.end..] != source[env.map_or(0, |e| e.range.end)..]
        || !check
            .fields
            .iter()
            .map(|f| (&f.key, &f.value))
            .eq(expected.iter().map(|(k, v)| (k, v)))
    {
        return Err(UNSAFE);
    }
    Ok(out)
}

#[cfg(test)]
mod edits {
    use super::*;

    #[test]
    fn quoted_task_due_dates_are_editable_and_other_quoted_strings_stay_text() {
        for quote in ['\'', '"'] {
            let src = format!(
                "---\ntype: task\ntask-due: {quote}2026-12-16{quote} # deadline\ntask-blocked-by: '2026-12-16'\n---\nBody"
            );
            let parsed = parse(&src);
            assert_eq!(parsed.fields[1].value, Value::Date("2026-12-16".into()));
            assert_eq!(parsed.fields[2].value, Value::Text("2026-12-16".into()));
            let next = edit(
                &src,
                Some("task-due"),
                Some(("task-due", Value::Date("2027-01-03".into()))),
            )
            .unwrap();
            assert_eq!(
                next,
                src.replace(&format!("{quote}2026-12-16{quote} #"), "2027-01-03 #")
            );
            let bad = parse(&src.replace("2026-12-16", "2026-02-29"));
            assert!(matches!(bad.fields[1].value, Value::Text(_)));
        }
    }
    #[test]
    fn exact_ranges_preserve_comments_lists_and_body() {
        let src = "---\r\né: 'üø' # hi\r\ntags:\r\n  - red\r\n  - blue\r\n---\r\n# 内容";
        let a = edit(
            src,
            Some("é"),
            Some(("é", Value::Text("2026-02-01".into()))),
        )
        .unwrap();
        assert_eq!(a, src.replace("'üø'", "\"2026-02-01\""));
        let b = edit(
            &a,
            Some("tags"),
            Some(("tags", Value::List(vec!["3".into()]))),
        )
        .unwrap();
        assert_eq!(b, a.replace("- red\r\n  - blue", "[\"3\"]"));
        assert_eq!(
            edit(&b, Some("tags"), None).unwrap(),
            "---\r\né: \"2026-02-01\" # hi\r\n---\r\n# 内容"
        );
    }
    #[test]
    fn a_flow_list_can_keep_an_external_comment_but_never_drop_an_item_comment() {
        for value in ["Red", "[Red]"] {
            let source = format!("---\r\ntags: {value} # keep\r\n---\r\nBody");
            let expected = source.replace(value, r#"["blue"]"#);
            let parsed = parse(&expected);
            assert_eq!(
                &expected[parsed.fields[0].value_range.clone()],
                r#"["blue"]"#,
                "{parsed:#?}"
            );
            assert_eq!(parsed.fields[0].value, Value::List(vec!["blue".into()]));
            let changed = edit(
                &source,
                Some("tags"),
                Some(("tags", Value::List(vec!["blue".into()]))),
            )
            .unwrap();
            assert_eq!(changed, expected);
            assert!(matches!(
                parsed.status,
                Status::Valid { managed: false, .. }
            ));
        }
        let literal = "---\ntags: [O'Connor, 'red # 1', A#B, \"#\", \"名\"] # extras ]\n---\nBody";
        assert_eq!(
            edit(literal, Some("tags"), Some(("tags", Value::List(vec![])))).unwrap(),
            "---\ntags: [] # extras ]\n---\nBody"
        );
        for value in [
            "[Red, # inner\n  blue]",
            "[O'Connor, # inner\n  Blue]",
            "\n  - red # item",
            "\n  - \"red # 1\" # item",
        ] {
            let source = format!("---\ntags: {value}\n---\nBody");
            assert!(edit(&source, Some("tags"), Some(("tags", Value::List(vec![])))).is_err());
        }
    }

    #[test]
    fn mixed_headers_preserve_every_unmanaged_node() {
        let src =
            "---\nextra: {nested: value}\n'status': Draft # keep\ntags:\n  - red # note\n---\nBody";
        let parsed = parse(src);
        assert_eq!(
            &src[parsed.fields[0].value_range.clone()],
            "{nested: value}"
        );
        let update = edit(
            src,
            Some("status"),
            Some(("status", Value::Text("Done".into()))),
        )
        .unwrap();
        assert_eq!(update, src.replace("Draft", "\"Done\""));
        assert!(
            edit(
                src,
                Some("extra"),
                Some(("extra", Value::Text("oops".into())))
            )
            .is_err()
        );
        assert!(edit(src, Some("tags"), Some(("tags", Value::List(vec![])))).is_err());
        assert!(edit(src, Some("status"), None).is_err());
        assert!(edit(src, None, Some(("author", Value::Text("Ada".into())))).is_ok());
    }
    #[test]
    fn timestamps_reject_zero_years_and_invalid_times() {
        for s in [
            "0000-01-01",
            "2026-02-29",
            "2024-01-01T23:59:60Z",
            "2024-01-01T12:00:00+24:00",
        ] {
            assert!(!is_timestamp(s));
        }
        assert!(is_timestamp("2024-02-29T00:00:00.123+01:00"));
    }
    #[test]
    fn creation_and_flow() {
        let src = edit(
            "Hello\r\n",
            None,
            Some(("due", Value::Date("2026-01-03".into()))),
        )
        .unwrap();
        assert_eq!(src, "---\r\ndue: 2026-01-03\r\n---\r\nHello\r\n");
        let flow = "---\n{a: 1, b: true}\n---";
        let out = edit(flow, Some("a"), Some(("count", Value::Number(1.0)))).unwrap();
        assert_eq!(out, flow.replace("a:", "count:"));
        assert_eq!(edit(&out, Some("b"), None).unwrap(), "---\n{count: 1}\n---");
        assert!(edit(flow, Some("b"), Some(("a", Value::Boolean(true)))).is_err());
        assert!(edit("---\na: 1\na: 2\n---", Some("a"), None).is_err());
        assert!(edit("---\nfoo: [", None, Some(("x", Value::Number(1.0)))).is_err());
    }
}
