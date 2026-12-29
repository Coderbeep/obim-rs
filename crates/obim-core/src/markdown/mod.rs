//! Markdown is an index over a specific source revision. No parser or renderer
//! ever serializes a note. All ranges in this module are absolute UTF-8 bytes.
mod commands;
pub(crate) use commands::execute_grouped;
mod destination;
pub use destination::{Destination, ResourceTarget, serialize_destination, web_link};
mod pdf;
pub use pdf::{PdfFocus, PdfReference};
mod clipboard;
pub use clipboard::Clipboard;
mod equations;
pub use equations::{DiagramTarget, EquationTarget};
mod sections;
pub use sections::Section;
mod parse;
mod presentation;
pub mod table;

pub use commands::{Command, execute, execute_table_at};
pub use presentation::{Decoration, DisplayLine, Replacement, Style};
pub use pulldown_cmark::Alignment;

use crate::{DocumentId, Revision, Snapshot};
use std::ops::Range;

#[derive(Debug)]
pub struct Markdown {
    origin: ropey::Rope,
    pub document_id: DocumentId,
    pub revision: Revision,
    pub source: String,
    pub lines: Vec<Line>,
    pub spans: Vec<Span>,
    pub headings: Vec<Heading>,
    /// Direct item rows per parser list. Loose lists may span blank lines.
    pub lists: Vec<Vec<usize>>,
    pub code: Vec<CodeBlock>,
    pub tables: Vec<table::Table>,
    html: Vec<Range<usize>>,
    // CodeMirror treats autolinks, reference labels and inline HTML tags as
    // existing link syntax for URL paste, but allows spreadsheet conversion.
    link_syntax: Vec<Range<usize>>,
    // The target picker can address an outer pair of brackets even when
    // CommonMark can only display the nested link.
    overlay_links: Vec<Span>,
    pub frontmatter: Option<Range<usize>>,
}

#[derive(Debug)]
pub struct Line {
    pub range: Range<usize>,
    pub block: Block,
    pub quote: Option<Range<usize>>,
    /// The rail count is clamped for display. Keep the complete prefix for editing.
    pub quote_depth: u8,
    pub callout: Option<Range<usize>>,
    pub callout_owner: Option<usize>,
    pub item: Option<Item>,
    pub spans: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Text,
    Heading(usize),
    Rule,
    Code(usize),
    Metadata,
    Equation(usize),
    Table(usize),
    TableSource,
}

#[derive(Debug)]
pub struct Heading {
    pub level: u8,
    pub lines: Range<usize>,
    pub section_end: usize,
    /// Full syntax, including the underline of a Setext heading. Indentation
    /// and containing list/quote markers are outside the activation range.
    pub syntax: Range<usize>,
    pub label: Range<usize>,
    pub underline: Option<Range<usize>>,
}

#[derive(Debug)]
pub struct CodeBlock {
    pub lines: Range<usize>,
    /// Text from the parser, without enclosing quotes, indentation or fences.
    pub body: String,
    pub language: String,
    pub fenced: bool,
    pub closed: bool,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub list: usize,
    pub ordinal: usize,
    pub parent: Option<usize>,
    pub marker: Range<usize>,
    pub number: Option<u32>,
    pub task: Option<(Range<usize>, bool)>,
    pub content: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Span {
    pub kind: Kind,
    pub range: Range<usize>,
    pub content: Range<usize>,
    pub parent: Option<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Kind {
    Bold,
    Italic,
    Strike,
    Code,
    Link {
        destination: String,
        image: bool,
        wiki: bool,
        target: Box<Destination>,
    },
    Math {
        display: bool,
        expression: String,
    },
    Escape,
}

impl Markdown {
    pub fn matches(&self, snapshot: &Snapshot) -> bool {
        self.document_id == snapshot.document_id
            && self.revision == snapshot.revision
            && self.origin.is_instance(snapshot.text())
    }

    pub fn line_at(&self, offset: usize) -> usize {
        self.lines
            .partition_point(|l| l.range.start <= offset)
            .saturating_sub(1)
    }

    /// Syntax that is protected from inline edits but has no rendered span,
    /// including comments, reference links and autolinks.
    pub fn intersects_literal_syntax(&self, range: &Range<usize>) -> bool {
        if range.is_empty() {
            return false;
        }
        // A reference can contain another inline object, so checking only
        // the nearest closing delimiter could miss the enclosing reference.
        self.html
            .iter()
            .chain(&self.link_syntax)
            .chain(self.overlay_links.iter().map(|s| &s.range))
            .any(|r| r.start < range.end && range.start < r.end)
    }

    pub fn text(&self, line: usize) -> &str {
        &self.source[self.lines[line].range.clone()]
    }

    /// A single dash following prose parses as Setext but is displayed as
    /// a pending bullet. It must not split an existing fold or appear in navigation.
    pub fn outline(&self) -> impl DoubleEndedIterator<Item = &Heading> {
        self.headings
            .iter()
            .filter(|h| matches!(self.lines[h.lines.start].block, Block::Heading(_)))
    }

    /// Source text identifies a checklist item. A formatted label hides
    /// markup without losing the exact original for edits and validation.
    pub fn checklist_label(&self, index: usize) -> Option<(&str, Option<String>)> {
        let line = self.lines.get(index)?;
        let (marker, _) = line.item.as_ref()?.task.as_ref()?;
        let range = marker.end..line.range.end;
        let text = self.source[range.clone()].trim();
        let display = if line.spans.is_empty() {
            None
        } else {
            let projected = DisplayLine::project(self, index, range, &(0..0), |_| false);
            let label = projected.text.trim();
            (!label.is_empty() && label != text).then(|| label.to_owned())
        };
        Some((text, display))
    }

    pub fn ending(&self, line: usize) -> &str {
        let start = self.lines[line].range.end;
        let end = self
            .lines
            .get(line + 1)
            .map_or(self.source.len(), |l| l.range.start);
        &self.source[start..end]
    }

    pub fn newline(&self, line: usize) -> &str {
        let eol = self.ending(line);
        if !eol.is_empty() {
            return eol;
        }
        if line > 0 {
            return self.ending(line - 1);
        }
        "\n"
    }

    pub fn table_at(&self, at: usize) -> Option<(&table::Table, usize, usize)> {
        let line = self.line_at(at);
        let Block::Table(id) = self.lines[line].block else {
            return None;
        };
        let table = &self.tables[id];
        let col = table
            .cells(line)?
            .iter()
            .position(|c| c.start <= at && at <= c.end)?;
        Some((table, line, col))
    }
}
