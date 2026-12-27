//! A scan sees one folder generation and one snapshot per open document.
//! PDF citations and note backlinks share cancellation, refresh and excerpts.
use super::{
    AppView,
    directory::NoteKey,
    draft::{Draft, Version},
};
use gpui::App;
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

type Drafts = BTreeMap<NoteKey, Version>;

// A pathless PDF citation belongs to its live draft, even if a real
// Untitled.md exists. Backlinks only navigate to saved workspace notes.
fn reference_notes<'a>(
    app: &'a AppView,
    target: Option<&'a Arc<Path>>,
) -> impl Iterator<Item = (NoteKey, gpui::EntityId)> + 'a {
    let root = app.explorer.root();
    app.document_tabs().filter_map(move |id| {
        let file = app.tab_file(id);
        let root = root?;
        let key = if target.is_none() && file.draft_in(app.explorer.folder.as_deref()) {
            NoteKey::Draft(file.id)
        } else {
            let path = AppView::note_key(file, root)?;
            if Some(&path) == target {
                return None;
            }
            NoteKey::File(path)
        };
        Some((key, id))
    })
}

pub(in crate::standalone) struct ReferenceVersion {
    generation: Arc<AtomicBool>,
    // Backlinks exclude the open target itself. Its own edits cannot
    // change the incoming set. A PDF has no corresponding Markdown note.
    target: Option<Arc<Path>>,
    cancelled: Arc<AtomicBool>,
    notes: Arc<Drafts>,
    // The last fully published result can differ from a pending scan.
    saved: Option<Arc<Drafts>>,
}

impl Drop for ReferenceVersion {
    fn drop(&mut self) {
        // Dropping a GPUI task cannot interrupt an in-progress scan.
        // Leave the shared search index and other consumers running.
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl ReferenceVersion {
    pub fn current(&self, app: &AppView, cx: &App) -> bool {
        if !self.same_catalog() || self.target.is_some() && self.target != app.explorer.current {
            return false;
        }
        let current = reference_notes(app, self.target.as_ref())
            .map(|(path, id)| (path, Draft::from_tab(app, id, cx).version))
            .collect::<BTreeMap<_, _>>();
        current == *self.notes
    }

    pub fn published(&mut self, complete: bool) {
        self.saved = complete.then(|| self.notes.clone());
    }

    pub fn same_catalog(&self) -> bool {
        !self.generation.load(Ordering::Relaxed)
    }
}

pub(super) struct Sources<T> {
    pub drafts: BTreeMap<NoteKey, Draft>,
    pub generation: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    notes: Arc<Drafts>,
    prior: Option<(Arc<Drafts>, Arc<[T]>)>,
}

impl ReferenceVersion {
    pub(super) fn begin<T>(
        app: &AppView,
        target: Option<Arc<Path>>,
        previous: Option<(&Self, &Arc<[T]>)>,
        cx: &App,
    ) -> (Self, Sources<T>) {
        let generation = app.explorer.library.generation();
        let drafts: BTreeMap<NoteKey, Draft> = reference_notes(app, target.as_ref())
            .map(|(path, id)| (path, Draft::from_tab(app, id, cx)))
            .collect();
        let cancelled = Arc::new(AtomicBool::new(false));
        let notes: Arc<Drafts> =
            Arc::new(drafts.iter().map(|(p, s)| (p.clone(), s.version)).collect());
        let prior = previous.and_then(|(old, rows)| {
            if old.target != target || !Arc::ptr_eq(&old.generation, &generation) {
                return None;
            }
            Some((old.saved.clone()?, rows.clone()))
        });
        let version = Self {
            target,
            cancelled: cancelled.clone(),
            notes: notes.clone(),
            generation: generation.clone(),
            saved: prior.as_ref().map(|(saved, _)| saved.clone()),
        };
        let sources = Sources {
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
    pub fn reuse(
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
