//! Source-preserving JSON support. Tokens are slices of the original UTF-8
//! document. Decoding a preview must never normalize the text being edited.
use std::{
    collections::{BTreeMap, HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    ops::Range,
};

mod edits;
pub use edits::{Layout, changes};
#[cfg(test)]
mod tests;

pub const NODE_LIMIT: usize = 1_500;
const MAX_DEPTH: usize = 1024;
const MAX_FOLDS: usize = 40_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub offset: usize,
    /// Zero-based source line.
    pub line: usize,
    pub message: &'static str,
}

#[derive(Debug)]
pub struct Node {
    pub id: u64,
    pub label: String,
    pub kind: &'static str,
    pub preview: String,
    pub depth: usize,
    pub offset: usize,
    pub line: usize,
    pub branch: bool,
}

#[derive(Debug, Default)]
pub struct Structure {
    /// Preorder, limited to NODE_LIMIT. Counts still include omitted children.
    pub nodes: Vec<Node>,
    pub truncated: bool,
    /// Opening source line to the last hidden source line, inclusive.
    pub folds: BTreeMap<usize, Fold>,
}

#[derive(Clone, Copy, Debug)]
pub struct Fold {
    pub end: usize,
    pub marker: &'static str,
}

impl Fold {
    fn new(line: usize, close: u8, suffix: &str) -> Self {
        // Never hide a sibling value sharing the closing delimiter's row.
        let tail = suffix.trim_start_matches([' ', '\t']);
        let rest = tail
            .strip_prefix(',')
            .map(|s| s.trim_start_matches([' ', '\t']));
        let remaining = rest.unwrap_or(tail);
        if !remaining.is_empty() && !remaining.starts_with(['\r', '\n']) {
            return Self {
                end: line - 1,
                marker: " …",
            };
        }
        let marker = match (close, rest.is_some()) {
            (b'}', false) => " … }",
            (b'}', true) => " … },",
            (_, false) => " … ]",
            (_, true) => " … ],",
        };
        Self { end: line, marker }
    }
}
pub type Analysis = Result<Structure, Diagnostic>;

impl Structure {
    pub fn expanded(&self, node: &Node) -> bool {
        node.branch && (self.nodes.len() <= 300 || node.depth < 2)
    }
}

fn truncated(text: &str, count: usize) -> String {
    if text.chars().nth(count).is_some() {
        text.chars().take(count - 1).chain(['…']).collect()
    } else {
        text.to_owned()
    }
}

fn decoded(raw: &str) -> String {
    // A lone escaped UTF-16 surrogate is a valid JSON token, even though
    // serde_json cannot decode it into a Rust String.
    serde_json::from_str(raw).unwrap_or_else(|_| raw[1..raw.len() - 1].to_owned())
}

fn preview(raw: &str) -> String {
    if raw.starts_with('"') {
        let value: String = decoded(raw).chars().take(61).collect();
        return truncated(&serde_json::to_string(&value).unwrap(), 60);
    }
    truncated(raw, 60)
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[derive(Default)]
struct Container {
    close: u8,
    line: usize,
    node: Option<usize>,
    count: usize,
    key: String,
    seen: HashMap<u64, usize>,
}

impl Structure {
    fn append(
        &mut self,
        stack: &mut [Container],
        token: Range<usize>,
        line: usize,
        source: &str,
    ) -> Option<usize> {
        let depth = stack.len();
        let parent = stack.last_mut();
        if self.nodes.len() == NODE_LIMIT {
            self.truncated = true;
            if let Some(parent) = parent {
                parent.count += 1;
            }
            return None;
        }
        let (id, label) = if let Some(parent) = parent {
            let node = &mut self.nodes[parent.node.unwrap()];
            node.branch = true;
            let index = parent.count;
            parent.count += 1;
            if parent.close == b']' {
                (hash((node.id, index)), format!("[{index}]"))
            } else {
                let key = hash(&parent.key);
                let count = parent.seen.entry(key).or_default();
                let id = hash((node.id, key, *count));
                *count += 1;
                (id, truncated(&parent.key, 512))
            }
        } else {
            (0, "root".to_owned())
        };
        let raw = &source[token.clone()];
        let kind = match raw.as_bytes()[0] {
            b'{' => "object",
            b'[' => "array",
            b'"' => "string",
            b't' | b'f' => "boolean",
            b'n' => "null",
            _ => "number",
        };
        self.nodes.push(Node {
            id,
            label,
            kind,
            preview: preview(raw),
            depth,
            offset: token.start,
            line,
            branch: false,
        });
        Some(self.nodes.len() - 1)
    }
}

struct Lexer<'a> {
    text: &'a str,
    at: usize,
    line: usize,
    string_breaks: usize,
}

impl<'a> Lexer<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            at: 0,
            line: 0,
            string_breaks: 0,
        }
    }

    fn error(&self, offset: usize, message: &'static str) -> Diagnostic {
        Diagnostic {
            offset,
            line: self.line,
            message,
        }
    }

    fn byte(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        self.line += std::mem::take(&mut self.string_breaks);
        while let Some(c @ (b'\t' | b' ' | b'\r' | b'\n')) = self.byte() {
            self.at += 1;
            if c == b'\r' || c == b'\n' {
                self.line += 1;
                self.at += usize::from(c == b'\r' && self.byte() == Some(b'\n'));
            }
        }
    }

    fn string(&mut self, start: usize) -> Result<(), Diagnostic> {
        self.at += 1;
        while let Some(c) = self.byte() {
            self.at += 1;
            match c {
                b'"' => return Ok(()),
                b'\\' => match self.byte() {
                    Some(b'u') => {
                        self.at += 1;
                        for _ in 0..4 {
                            if !self.byte().is_some_and(|b| b.is_ascii_hexdigit()) {
                                return Err(self.error(start, "Invalid Unicode escape"));
                            }
                            self.at += 1;
                        }
                    }
                    Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.at += 1,
                    _ => return Err(self.error(start, "Invalid escape character")),
                },
                b'\n' | b'\r' => break,
                0..=0x1f => return Err(self.error(start, "Invalid character")),
                // Ropey treats NEL, LS and PS inside JSON strings as source
                // line breaks. The token itself still starts on the old line.
                0xc2 if self.byte() == Some(0x85) => self.string_breaks += 1,
                0xe2 if matches!(
                    self.text.as_bytes().get(self.at..self.at + 2),
                    Some([0x80, 0xa8 | 0xa9])
                ) =>
                {
                    self.string_breaks += 1
                }
                _ => {}
            }
        }
        Err(self.error(start, "Unexpected end of string"))
    }

    fn digits(&mut self, start: usize) -> Result<(), Diagnostic> {
        let before = self.at;
        while matches!(self.byte(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        if self.at == before {
            return Err(self.error(start, "Unexpected end of number"));
        }
        Ok(())
    }

    fn number(&mut self, start: usize) -> Result<(), Diagnostic> {
        self.at += usize::from(self.byte() == Some(b'-'));
        if self.byte() == Some(b'0') {
            self.at += 1;
            if matches!(self.byte(), Some(b'0'..=b'9')) {
                return Err(self.error(start, "Invalid number format"));
            }
        } else {
            self.digits(start)?;
        }
        if self.byte() == Some(b'.') {
            self.at += 1;
            self.digits(start)?;
        }
        if matches!(self.byte(), Some(b'e' | b'E')) {
            self.at += 1;
            self.at += usize::from(matches!(self.byte(), Some(b'+' | b'-')));
            self.digits(start)?;
        }
        Ok(())
    }

    fn token(&mut self) -> Result<Range<usize>, Diagnostic> {
        self.space();
        let start = self.at;
        match self.byte() {
            None => (),
            Some(b'{' | b'}' | b'[' | b']' | b':' | b',') => self.at += 1,
            Some(b'"') => self.string(start)?,
            Some(b'-' | b'0'..=b'9') => self.number(start)?,
            Some(b'/') => return Err(self.error(start, "Comments are not allowed in JSON")),
            Some(_) => {
                let Some(word) = ["true", "false", "null"]
                    .into_iter()
                    .find(|word| self.text[start..].starts_with(word))
                else {
                    return Err(self.error(start, "Invalid symbol"));
                };
                self.at += word.len();
            }
        }
        Ok(start..self.at)
    }
}

/// Validate the full grammar without recursing, converting numbers to floats
/// or collecting an unbounded syntax tree for a large array.
pub fn inspect(source: &str) -> Analysis {
    enum Need {
        Key,
        Colon,
        Value,
        Separator,
        End,
    }
    let mut lexer = Lexer::new(source);
    let mut result = Structure::default();
    let mut stack: Vec<Container> = vec![];
    let mut need = Need::Value;
    loop {
        let token = lexer.token()?;
        let at = token.start;
        let c = source.as_bytes().get(at).copied();
        let error = |message| lexer.error(at, message);
        let after = |empty| if empty { Need::End } else { Need::Separator };
        if let Some(parent) = stack.last()
            && Some(parent.close) == c
            && (matches!(need, Need::Separator)
                || parent.count == 0
                    && (matches!(need, Need::Key)
                        || matches!(need, Need::Value) && parent.close == b']'))
        {
            let parent = stack.pop().unwrap();
            if let Some(index) = parent.node {
                result.nodes[index].preview = if parent.close == b'}' {
                    format!("{{{}}}", parent.count)
                } else {
                    format!("[{}]", parent.count)
                };
            }
            if parent.line < lexer.line && result.folds.len() < MAX_FOLDS {
                let fold = Fold::new(lexer.line, parent.close, &source[token.end..]);
                if fold.end > parent.line {
                    result.folds.insert(parent.line, fold);
                }
            }
            need = after(stack.is_empty());
            continue;
        }
        match need {
            Need::Key => {
                if c != Some(b'"') {
                    return Err(error("Expected a property name"));
                }
                if result.nodes.len() < NODE_LIMIT {
                    stack.last_mut().unwrap().key = decoded(&source[token]);
                }
                need = Need::Colon;
            }
            Need::Colon => {
                if c != Some(b':') {
                    return Err(error("Expected ':' after the property name"));
                }
                need = Need::Value;
            }
            Need::Value => {
                let Some(c) = c.filter(|c| !matches!(c, b',' | b':' | b'}' | b']')) else {
                    return Err(error("Expected a value"));
                };
                let node = result.append(&mut stack, token, lexer.line, source);
                if matches!(c, b'{' | b'[') {
                    if stack.len() == MAX_DEPTH {
                        return Err(error("This JSON is too deeply nested to format."));
                    }
                    stack.push(Container {
                        close: if c == b'{' { b'}' } else { b']' },
                        node,
                        line: lexer.line,
                        ..Container::default()
                    });
                    need = if c == b'{' { Need::Key } else { Need::Value };
                } else {
                    need = after(stack.is_empty());
                }
            }
            Need::Separator => {
                let object = stack.last().unwrap().close == b'}';
                if c.is_none() {
                    return Err(error(if object {
                        "Expected '}'"
                    } else {
                        "Expected ']'"
                    }));
                }
                if c != Some(b',') {
                    return Err(error("Expected ',' or a closing bracket"));
                }
                need = if object { Need::Key } else { Need::Value };
            }
            Need::End => {
                if c.is_some() {
                    return Err(error("Unexpected content after the JSON value"));
                }
                return Ok(result);
            }
        }
    }
}

/// A cheap visible-line pass also works while a document is incomplete.
pub fn line_tokens(line: &str) -> impl Iterator<Item = (Range<usize>, &'static str)> + '_ {
    let mut lexer = Lexer::new(line);
    std::iter::from_fn(move || {
        loop {
            let range = lexer.token().ok()?;
            if range.is_empty() {
                return None;
            }
            let role = match line.as_bytes()[range.start] {
                b'"' if line[range.end..].trim_start().starts_with(':') => "property",
                b'"' => "string",
                b'-' | b'0'..=b'9' => "number",
                b'n' | b't' | b'f' => "literal",
                _ => continue,
            };
            return Some((range, role));
        }
    })
}
