//! A scan sees one folder generation and one snapshot per open document.
//! PDF citations and note backlinks share cancellation, refresh and excerpts.
use crate::{Draft, NoteKey, Version};
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

type Drafts = BTreeMap<NoteKey, Version>;

/// A different target always invalidates prior rows, even between two PDFs
/// in the same workspace generation.
#[derive(Clone, PartialEq, Eq)]
pub enum ReferenceTarget {
    Note(Arc<Path>),
    Pdf(Arc<Path>),
}

impl ReferenceTarget {
    pub fn note(&self) -> Option<&Arc<Path>> {
        match self {
            Self::Note(path) => Some(path),
            Self::Pdf(_) => None,
        }
    }
}

/// Keep this handle while its worker runs. Dropping it cancels only this
/// request. Mark a complete publication before passing its rows to a refresh.
pub struct ReferenceVersion {
    generation: Arc<AtomicBool>,
    // Backlinks exclude the open target itself. Its own edits cannot
    // change the incoming set. A PDF has no corresponding Markdown note.
    target: ReferenceTarget,
    cancelled: Arc<AtomicBool>,
    notes: Arc<Drafts>,
    // The last fully published result can differ from a pending scan.
    saved: Option<Arc<Drafts>>,
}

impl Drop for ReferenceVersion {
    fn drop(&mut self) {
        // Dropping a host task cannot interrupt an in-progress scan.
        // Leave the shared search index and other consumers running.
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl ReferenceVersion {
    pub fn target(&self) -> &ReferenceTarget {
        &self.target
    }

    pub fn matches(&self, current: &BTreeMap<NoteKey, Version>) -> bool {
        self.same_catalog() && current == &*self.notes
    }

    pub fn published(&mut self, complete: bool) {
        self.saved = complete.then(|| self.notes.clone());
    }

    pub fn same_catalog(&self) -> bool {
        !self.generation.load(Ordering::Relaxed)
    }
}

/// Immutable input to one backlink or citation scan.
pub struct Sources<T> {
    pub(crate) target: ReferenceTarget,
    pub(crate) drafts: BTreeMap<NoteKey, Draft>,
    pub(crate) generation: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    notes: Arc<Drafts>,
    prior: Option<(Arc<Drafts>, Arc<[T]>)>,
}

impl ReferenceVersion {
    /// The generation flag must be shared by all requests on this catalog.
    /// Set it to true when files change, and use a new flag for the next one.
    pub fn begin<T>(
        generation: Arc<AtomicBool>,
        target: ReferenceTarget,
        drafts: BTreeMap<NoteKey, Draft>,
        previous: Option<(&Self, &Arc<[T]>)>,
    ) -> (Self, Sources<T>) {
        let cancelled = Arc::new(AtomicBool::new(false));
        let notes: Arc<Drafts> = Arc::new(
            drafts
                .iter()
                .map(|(p, s)| (p.clone(), s.version()))
                .collect(),
        );
        let prior = previous.and_then(|(old, rows)| {
            if old.target != target || !Arc::ptr_eq(&old.generation, &generation) {
                return None;
            }
            Some((old.saved.clone()?, rows.clone()))
        });
        let version = Self {
            target: target.clone(),
            cancelled: cancelled.clone(),
            notes: notes.clone(),
            generation: generation.clone(),
            saved: prior.as_ref().map(|(saved, _)| saved.clone()),
        };
        let sources = Sources {
            target,
            drafts,
            generation,
            cancelled,
            notes,
            prior,
        };
        (version, sources)
    }
}

impl<T> Sources<T> {
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed) || self.generation.load(Ordering::Relaxed)
    }

    /// The folder watcher retires this entire generation on a disk change.
    /// Within it, only opened, changed or closed buffers can differ.
    pub(crate) fn reuse(
        &self,
        key: impl Fn(&T) -> NoteKey,
        mut keep: impl FnMut(&T) -> bool,
    ) -> Option<HashSet<NoteKey>> {
        let (saved, rows) = self.prior.as_ref()?;
        let changed = saved
            .keys()
            .chain(self.notes.keys())
            .filter(|p| saved.get(*p) != self.notes.get(*p))
            .cloned()
            .collect::<HashSet<_>>();
        for row in rows.iter().filter(|row| !changed.contains(&key(row))) {
            if self.cancelled() || !keep(row) {
                break;
            }
        }
        Some(changed)
    }
}

pub(super) fn excerpt(before: &str, label: &str, after: &str) -> String {
    // Limit both sides before looking for a newline. A single Markdown line
    // can contain thousands of mentions, including repeated identical links.
    let start = before.char_indices().rev().nth(89).map_or(0, |(at, _)| at);
    let mut lines = before[start..].rsplit('\n');
    fn strip_quote(line: &str) -> &str {
        line.trim().strip_prefix('>').unwrap_or(line.trim()).trim()
    }
    let mut lead = strip_quote(lines.next().unwrap_or_default());
    let previous_line = lead.is_empty();
    if previous_line {
        lead = strip_quote(lines.next().unwrap_or_default());
    }
    let label: String = label.trim().chars().take(160).collect();
    let tail: String = after
        .chars()
        .take(90)
        .take_while(|c| !matches!(c, '\n' | '\r'))
        .collect();
    // A blank line ends a Markdown blockquote before its standalone PDF
    // reference. Keep the quoted passage as context for that link.
    if previous_line && lead.is_empty() && tail.trim().is_empty() {
        let mut quoted = lines
            .map_while(|line| line.trim().strip_prefix('>'))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        if !quoted.is_empty() {
            quoted.reverse();
            return quoted.join(" ");
        }
    }
    // Collapse whitespace at link boundaries without inserting a space
    // before punctuation or between adjacent characters in the source.
    let mut text = lead.to_owned();
    for (part, separated) in [
        (
            label.trim(),
            previous_line || before.ends_with(char::is_whitespace),
        ),
        (tail.trim(), tail.starts_with(char::is_whitespace)),
    ] {
        if !part.is_empty() {
            if separated && !text.is_empty() {
                text.push(' ');
            }
            text.push_str(part);
        }
    }
    text.chars().take(160).collect()
}

#[cfg(test)]
mod tests {
    use super::excerpt;

    #[test]
    fn standalone_citation_keeps_the_preceding_quote() {
        assert_eq!(
            excerpt("Before\n> First line\n> Second line\n\n", "p. 7", "\nAfter"),
            "First line Second line"
        );
        assert_eq!(
            excerpt("> Quoted.\n\n", "p. 7", " in context."),
            "p. 7 in context."
        );
    }

    #[test]
    fn link_excerpt_keeps_punctuation_and_adjacent_text_together() {
        assert_eq!(excerpt("See ", "Field", "."), "See Field.");
        assert_eq!(
            excerpt("Read (", "Notes", "), then write."),
            "Read (Notes), then write."
        );
        assert_eq!(excerpt("観測", "記録", "を読む。"), "観測記録を読む。");
        assert_eq!(
            excerpt("> Earlier\r\n> ", "Draft", "   text"),
            "Earlier Draft text"
        );
    }
}
