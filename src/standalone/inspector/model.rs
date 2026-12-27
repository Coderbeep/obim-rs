//! Derived rows for the selected tab. All source positions are UTF-8 bytes
//! in the editor's current Markdown snapshot.
use crate::standalone::properties::{task_managed, validate_name};
use obim_native_editor::{
    frontmatter::{self, Status, Value},
    markdown::{Kind, Markdown},
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub(super) fn has_scheme(destination: &str) -> bool {
    destination.split_once(':').is_some_and(|(scheme, _)| {
        scheme
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(in crate::standalone) enum Tab {
    #[default]
    Outline,
    Checklist,
    Links,
    Properties,
    Calendar,
}

impl Tab {
    pub(super) const ALL: [Self; 5] = [
        Self::Outline,
        Self::Checklist,
        Self::Links,
        Self::Properties,
        Self::Calendar,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Outline => "Outline",
            Self::Checklist => "Checklist",
            Self::Links => "Links",
            Self::Properties => "Properties",
            Self::Calendar => "Calendar",
        }
    }

    pub(super) fn empty(self) -> &'static str {
        match self {
            Self::Outline => "No headings in this note",
            Self::Checklist => "No checklist items in this note",
            Self::Links => "No links in this note",
            Self::Properties => "No properties in this note",
            Self::Calendar => "No tasks due",
        }
    }
}

#[derive(Debug)]
pub(super) enum Detail {
    Heading {
        level: u8,
        branch: bool,
    },
    Check {
        marker: usize,
        checked: bool,
        parent: Option<usize>,
        done: usize,
        total: usize,
    },
    Link {
        id: usize,
        destination: String,
        image: bool,
        wiki: bool,
    },
    Property(String),
}

#[derive(Debug)]
pub(super) struct Row {
    pub label: String,
    pub at: usize,
    pub line: usize,
    pub depth: usize,
    pub detail: Detail,
}

impl Row {
    pub fn branch(&self) -> bool {
        matches!(self.detail, Detail::Heading { branch: true, .. })
    }
}

#[derive(Default)]
pub(super) struct Rows {
    pub items: Vec<Row>,
    pub visible: Vec<usize>,
    pub folded: HashSet<usize>,
    pub has_branches: bool,
    // Creation buttons live above the list and have no source offset.
    pub additions: Vec<&'static str>,
    pub error: Option<&'static str>,
}

impl Rows {
    #[cfg(test)]
    pub fn project(doc: &Markdown, tab: Tab) -> Self {
        let parsed = (tab == Tab::Properties).then(|| frontmatter::parse(&doc.source));
        Self::project_cached(doc, tab, parsed.as_ref())
    }

    pub fn project_cached(doc: &Markdown, tab: Tab, header: Option<&frontmatter::Parsed>) -> Self {
        let mut rows = Self::default();
        match tab {
            Tab::Outline => rows.outline(doc),
            Tab::Checklist => rows.checks(doc),
            Tab::Links => rows.links(doc),
            Tab::Calendar => {} // Workspace data, independent of the Markdown snapshot.
            Tab::Properties => {
                if let Err(message) = rows.properties(doc, header) {
                    rows.error = Some(message);
                } else if let Some(parsed) = header
                    && !matches!(parsed.status, Status::Invalid { .. })
                {
                    for key in ["tags", "status"] {
                        if validate_name(&parsed.fields, None, key).is_ok() {
                            rows.additions.push(key);
                        }
                    }
                }
            }
        }
        rows.filter();
        rows
    }

    fn outline(&mut self, doc: &Markdown) {
        let mut levels = Vec::new();
        let mut headings = doc.outline().peekable();
        while let Some(h) = headings.next() {
            while levels.last().is_some_and(|level| *level >= h.level) {
                levels.pop();
            }
            let branch = headings.peek().is_some_and(|next| next.level > h.level);
            self.has_branches |= branch;
            self.items.push(Row {
                label: doc.heading_title(h),
                at: doc.lines[h.lines.start].range.start,
                line: h.lines.start,
                depth: levels.len(),
                detail: Detail::Heading {
                    level: h.level,
                    branch,
                },
            });
            levels.push(h.level);
        }
    }

    /// Keep a user's outline folds on body edits. A changed heading tree or
    /// another editor starts expanded, even if some row numbers coincide.
    pub fn inherit_folds(&mut self, old: &Self) {
        if old.folded.is_empty() || self.items.len() != old.items.len() {
            return;
        }
        if self.items.iter().zip(&old.items).all(|(a, b)| {
            a.line == b.line
                && a.label == b.label
                && matches!((&a.detail, &b.detail),
                (Detail::Heading { level: x, .. }, Detail::Heading { level: y, .. }) if x == y)
        }) {
            self.folded.clone_from(&old.folded);
            self.filter();
        }
    }

    pub fn filter(&mut self) {
        self.visible.clear();
        let mut hidden_below = None;
        for (i, row) in self.items.iter().enumerate() {
            if hidden_below.is_some_and(|depth| row.depth > depth) {
                continue;
            }
            self.visible.push(i);
            hidden_below = self.folded.contains(&i).then_some(row.depth);
        }
    }

    pub fn current(&self, line: usize) -> Option<usize> {
        self.visible
            .partition_point(|&i| self.items[i].line <= line)
            .checked_sub(1)
    }

    fn checks(&mut self, doc: &Markdown) {
        // Ordinary bullets route children to the nearest real task, without
        // leaving empty visual levels for list items the widget omits.
        let mut ancestry = vec![None; doc.lines.len()];
        for (line, source) in doc.lines.iter().enumerate() {
            let Some(item) = &source.item else { continue };
            let parent = item.parent.and_then(|p| ancestry[p]);
            let Some((marker, checked)) = &item.task else {
                ancestry[line] = parent;
                continue;
            };
            ancestry[line] = Some(self.items.len());
            let depth = parent.map_or(0, |p| self.items[p].depth + 1);
            let (raw, display) = doc.checklist_label(line).expect("parsed task marker");
            self.items.push(Row {
                label: display.unwrap_or_else(|| {
                    if raw.is_empty() {
                        "Untitled task".into()
                    } else {
                        raw.to_owned()
                    }
                }),
                at: source.range.start,
                line,
                depth,
                detail: Detail::Check {
                    marker: marker.start + 1,
                    checked: *checked,
                    parent,
                    done: 0,
                    total: 0,
                },
            });
        }
        for i in (0..self.items.len()).rev() {
            if let Detail::Check {
                parent: Some(parent),
                checked,
                done,
                total,
                ..
            } = self.items[i].detail
                && let Detail::Check {
                    done: pd,
                    total: pt,
                    ..
                } = &mut self.items[parent].detail
            {
                *pd += done + usize::from(checked);
                *pt += total + 1;
            }
        }
    }

    pub fn same_checklist_layout(&self, old: &Self) -> bool {
        self.items.len() == old.items.len()
            && self.items.iter().zip(&old.items).all(|(a, b)| {
                a.label == b.label
                    && a.depth == b.depth
                    && matches!((&a.detail, &b.detail),
                        (Detail::Check { done: ad, total: at, .. },
                         Detail::Check { done: bd, total: bt, .. }) if ad == bd && at == bt)
            })
    }

    /// Walk up one branch, starting at its immediate parent. A guide
    /// continues below this row only if that parent has a later child.
    pub fn task_guides(&self, mut i: usize) -> impl Iterator<Item = bool> + '_ {
        std::iter::from_fn(move || {
            let Detail::Check {
                parent: Some(parent),
                total,
                ..
            } = self.items[i].detail
            else {
                return None;
            };
            let Detail::Check {
                total: descendants, ..
            } = self.items[parent].detail
            else {
                return None;
            };
            let continues = i + total < parent + descendants;
            i = parent;
            Some(continues)
        })
    }

    fn links(&mut self, doc: &Markdown) {
        for (id, span) in doc.spans.iter().enumerate() {
            let Kind::Link {
                destination,
                image,
                wiki,
                target,
                ..
            } = &span.kind
            else {
                continue;
            };
            if !target.closed || destination.is_empty() {
                continue;
            }
            let text = doc.source[span.content.clone()].trim();
            self.items.push(Row {
                label: if text.is_empty() {
                    destination.clone()
                } else {
                    text.replace(['\r', '\n'], " ")
                },
                at: span.range.start,
                line: doc.line_at(span.range.start),
                depth: 0,
                detail: Detail::Link {
                    id,
                    destination: destination.clone(),
                    image: *image,
                    wiki: *wiki,
                },
            });
        }
        // Wiki targets are recognized after the CommonMark pass. Preserve
        // the parser's span IDs for opening, but show authored source order.
        self.items.sort_by_key(|row| row.at);
    }

    fn properties(
        &mut self,
        doc: &Markdown,
        header: Option<&frontmatter::Parsed>,
    ) -> Result<(), &'static str> {
        let Some(range) = &doc.frontmatter else {
            // An unfinished opening fence has no Markdown envelope. It is
            // still an invalid header, never an invitation to insert one.
            if header.is_some_and(|parsed| matches!(parsed.status, Status::Invalid { .. })) {
                return Err("Fix the header in the note to edit its properties.");
            }
            return Ok(());
        };
        if range.len() > 64 * 1024 {
            return Err("View the full header in the note.");
        }
        // Use the same typed parser as Note Details. Exact byte offsets work
        // for quoted names, indentation, non-ASCII text and flow mappings.
        let parsed = header.ok_or("Could not read the note’s properties.")?;
        if !matches!(parsed.status, Status::Valid { .. }) {
            return Err("Fix the header in the note to edit its properties.");
        }
        for field in &parsed.fields {
            if task_managed(&field.key) {
                continue;
            }
            let at = field.key_range.start;
            let value = match &field.value {
                Value::Text(text) | Value::Date(text) => text.clone(),
                Value::List(items) if items.is_empty() => "[]".into(),
                Value::List(items) => items.join(", "),
                Value::Null => "null".into(),
                _ => doc.source[field.value_range.clone()].to_owned(),
            };
            self.items.push(Row {
                label: field.key.clone(),
                at,
                line: doc.line_at(at),
                depth: 0,
                detail: Detail::Property(value),
            });
        }
        Ok(())
    }
}
