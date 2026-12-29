//! Find bounded, rendered PDF passages in notes and pathless drafts.
use crate::{
    Index, Kind, MAX_NOTE, NoteKey, ReferenceTarget, Source, Sources, references::excerpt,
};
use obim_core::markdown::PdfFocus;
use obim_workspace::links::pdf_mentions;
use std::{ops::Range, path::Path, sync::Arc};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct Citation {
    pub page: usize,
    pub focus: PdfFocus,
    /// Display name and base for relative links. When draft is present the
    /// only valid navigation target is that live document, never a disk path.
    pub note: Arc<Path>,
    pub draft: Option<Uuid>,
    pub excerpt: String,
    pub line: usize,
    pub inode: Option<u64>,
    offset: usize,
    target: Arc<Path>,
    label: Arc<str>,
    heading: Arc<str>,
}

impl Citation {
    /// The group already displays the shared quotation. A note heading is
    /// more useful than repeating those same words on every backlink.
    pub fn context(&self) -> &str {
        if self.focus.is_quote() && !self.heading.is_empty() {
            &self.heading
        } else {
            &self.excerpt
        }
    }

    /// Resolve against the live Markdown, including its link definitions.
    /// Never jump to a different surviving mention in another section.
    pub fn resolve(&self, source: &str) -> Option<Range<usize>> {
        if source.len() as u64 > MAX_NOTE {
            return None;
        }
        let text = source.strip_prefix('\u{feff}').unwrap_or(source);
        let prefix = source.len() - text.len();
        let mut candidate = None;
        let mut ambiguous = false;
        pdf_mentions(text, &self.note, self.target.clone(), |hit| {
            let range = hit.range;
            if hit.reference.page != self.page as u64 + 1
                || hit.reference.focus.as_ref() != Some(&self.focus)
                || hit.heading != self.heading.as_ref()
                || (!self.label.is_empty() && hit.label != self.label.as_ref())
                || excerpt(&text[..range.start], hit.label, &text[range.end..]) != self.excerpt
            {
                return true;
            }
            let at = prefix + range.start;
            let exact = at == self.offset;
            ambiguous = !exact && candidate.is_some();
            candidate = Some(at..prefix + range.end);
            !exact
        });
        if ambiguous { None } else { candidate }
    }
}

/// Keep projection costs bounded for pathological workspaces. A large
/// number of ordinary short links is not itself a reason to truncate the
/// result. Include the panel's group/index overhead in the estimate.
const MAX_CITATION_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub struct CitationScan {
    pub rows: Vec<Citation>,
    pub incomplete: bool,
    bytes: usize,
}

impl CitationScan {
    fn push(&mut self, row: Citation) -> bool {
        let cost = std::mem::size_of::<Citation>()
            + row.label.len()
            + row.heading.len()
            + row.excerpt.len()
            + 256;
        if self.bytes.saturating_add(cost) > MAX_CITATION_BYTES {
            self.incomplete = true;
            return false;
        }
        self.bytes += cost;
        self.rows.push(row);
        true
    }
}

impl Sources<Citation> {
    /// Find rendered references to one PDF. A pathless draft is always
    /// navigated by document identity, even when Untitled.md exists on disk.
    pub fn citations<S: Source>(
        &self,
        folder: &S,
        catalog: &Index<S::Version>,
    ) -> Option<CitationScan> {
        let ReferenceTarget::Pdf(target) = &self.target else {
            return None;
        };
        if self.cancelled() || !folder.is_current() || !catalog.belongs_to(folder) {
            return None;
        }
        let mut out = CitationScan::default();
        let changed = self.reuse(
            |row| {
                row.draft
                    .map_or_else(|| NoteKey::File(row.note.clone()), NoteKey::Draft)
            },
            |row| out.push(row.clone()),
        );
        let files = catalog
            .items
            .iter()
            .filter(|item| item.kind == Kind::Note)
            .map(|item| (NoteKey::File(item.path.clone()), item.inode));
        let unsaved = self
            .drafts
            .keys()
            .filter(|key| matches!(key, NoteKey::Draft(_)))
            .cloned()
            .map(|key| (key, None));
        for (key, inode) in files.chain(unsaved) {
            if self.cancelled() {
                return None;
            }
            if out.incomplete {
                break;
            }
            if changed.as_ref().is_some_and(|paths| !paths.contains(&key)) {
                continue;
            }
            let (note, draft_id) = match &key {
                NoteKey::File(path) => (path.clone(), None),
                NoteKey::Draft(id) => (Arc::from(Path::new("Untitled.md")), Some(*id)),
            };
            let source = if let Some(draft) = self.drafts.get(&key) {
                let draft = match &key {
                    NoteKey::Draft(_) => draft.snapshot(),
                    NoteKey::File(path) => {
                        let Some(snapshot) = draft.verified(folder, path) else {
                            continue;
                        };
                        snapshot
                    }
                };
                if draft.len_bytes() as u64 > MAX_NOTE {
                    continue;
                }
                draft.text().to_string()
            } else {
                if draft_id.is_some() {
                    continue;
                }
                if catalog
                    .notes
                    .as_ref()
                    .is_some_and(|notes| !notes.pdf_candidate(&note))
                {
                    continue;
                }
                let Some(text) = folder
                    .read_note(&note, inode)
                    .filter(|text| crate::valid_text(text))
                else {
                    continue;
                };
                text
            };
            // Parse after the BOM, but reveal in the original UTF-8 buffer.
            let text = source.strip_prefix('\u{feff}').unwrap_or(&source);
            let prefix = source.len() - text.len();
            pdf_mentions(text, &note, target.clone(), |hit| {
                if self.cancelled() {
                    return false;
                }
                let range = hit.range;
                out.push(Citation {
                    page: hit.reference.page.saturating_sub(1) as usize,
                    focus: hit.reference.focus.unwrap(),
                    note: note.clone(),
                    draft: draft_id,
                    inode,
                    offset: prefix + range.start,
                    target: target.clone(),
                    label: hit.label.into(),
                    heading: hit.heading.into(),
                    line: hit.line,
                    excerpt: excerpt(&text[..range.start], hit.label, &text[range.end..]),
                })
            });
        }
        if self.cancelled() || !folder.is_current() {
            return None;
        }
        out.incomplete |= catalog.warning.is_some();
        out.rows.sort_by(|a, b| {
            a.page
                .cmp(&b.page)
                .then(a.note.cmp(&b.note))
                .then(a.draft.cmp(&b.draft))
                .then(a.offset.cmp(&b.offset))
        });
        Some(out)
    }
}
