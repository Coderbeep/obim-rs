//! Match note targets to embedded marks without rewriting either one.
//! Page and row indexes are zero-based. A bounded overlay can be discarded
//! and rebuilt while the independent citation list retains every backlink.
use crate::{
    Backend, Document, PdfFocus,
    annotations::{Identity, Summary},
    geometry::Quad,
    text::TextPage,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

// Bounding the painted overlay must not remove note links from the panel.
// Keep ordinary work proportional to the page being measured.
const PAGE_QUADS: usize = 4_000;
const READER_QUADS: usize = 32 * 1024 * 1024 / std::mem::size_of::<Quad>();
const PAGE_GLYPH_VISITS: usize = 5_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Stored(usize),
    Selection(usize),
    Note(usize),
}

/// A resolved note target and its optional unique embedded highlight.
pub struct Quote {
    pub focus: PdfFocus,
    pub quads: Vec<Quad>,
    pub stored: Option<Identity>,
    pub ambiguous: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum Key {
    Link(usize, PdfFocus),
    // A direct PDF dictionary has no portable ID. Use its local identity
    // only to group references in the current edition.
    Direct(usize, Identity),
}

impl Key {
    pub fn stored(page: usize, id: Identity) -> Self {
        match id.reference() {
            Some(target) => Self::Link(page, PdfFocus::Annotation(target)),
            None => Self::Direct(page, id),
        }
    }

    fn page(&self) -> usize {
        match self {
            Self::Link(page, _) | Self::Direct(page, _) => *page,
        }
    }
}

/// Ordered rows and the note indexes belonging to each target.
pub struct Groups {
    pub lines: Vec<Line>,
    pub groups: HashMap<Key, Arc<[usize]>>,
}

/// Group citations using their input indexes. An ambiguous object reference
/// cannot identify a unique stored highlight on the page.
pub fn group<'a>(
    rows: &[Summary],
    references: impl IntoIterator<Item = (usize, &'a PdfFocus)>,
    quotes: &HashMap<usize, Vec<Quote>>,
) -> Groups {
    let mut displayed = Vec::new();
    let mut stored = HashSet::new();
    let mut ambiguous = HashSet::new();
    for (i, mark) in rows.iter().enumerate() {
        let key = Key::stored(mark.page, mark.id);
        if !stored.insert(key.clone()) {
            ambiguous.insert(key.clone());
        }
        displayed.push((key, Line::Stored(i)));
    }
    // A selection citation can predate saving the exact same mark.
    // Its note belongs with that highlight, without rewriting either.
    // The picker needs this alias even while the sidebar is closed and
    // its rows have never been requested. The page supplied the identity.
    let mut aliases = HashMap::new();
    for (&page, quotes) in quotes {
        for quote in quotes {
            if let Some(id) = quote.stored
                && !quote.ambiguous
            {
                aliases.insert(Key::Link(page, quote.focus.clone()), Key::stored(page, id));
            }
        }
    }
    let mut groups = HashMap::<Key, Vec<usize>>::new();
    for (i, (page, focus)) in references.into_iter().enumerate() {
        let key = Key::Link(page, focus.clone());
        let key = aliases.get(&key).cloned().unwrap_or(key);
        if ambiguous.contains(&key) {
            continue;
        }
        let group = groups.entry(key.clone()).or_default();
        if group.is_empty()
            && matches!(&key, Key::Link(_, focus) if focus.selection_bounds().is_some())
        {
            displayed.push((key, Line::Selection(i)));
        }
        group.push(i);
    }
    let groups: HashMap<_, Arc<[usize]>> = groups
        .into_iter()
        .map(|(key, notes)| (key, notes.into()))
        .collect();
    let mut lines = Vec::new();
    displayed.sort_by_key(|(key, _)| key.page());
    for (key, target) in displayed {
        lines.push(target);
        if let Some(notes) = groups.get(&key) {
            lines.extend(notes.iter().copied().map(Line::Note));
        }
    }
    Groups { lines, groups }
}

/// Maximum new quads for one page given a reader's retained geometry.
pub fn page_budget(retained_quads: usize) -> usize {
    PAGE_QUADS.min(READER_QUADS.saturating_sub(retained_quads))
}

#[derive(Default)]
pub struct Measurement {
    pub quotes: Vec<Quote>,
    pub limited: bool,
}

/// Measure each unique target on this page. Supply marks for the same
/// snapshot in normalized page coordinates, optionally from a cached raster.
pub fn measure(
    document: &Document<impl Backend>,
    page: usize,
    text: &TextPage,
    targets: impl IntoIterator<Item = PdfFocus>,
    marks: &[(Identity, Vec<Quad>)],
    limit: usize,
) -> Measurement {
    let mut out = Vec::new();
    let mut left = limit.min(PAGE_QUADS);
    let mut visits = PAGE_GLYPH_VISITS;
    let mut unique = HashSet::new();
    let mut limited = false;
    for focus in targets {
        if !unique.insert(focus.clone()) {
            continue;
        }
        let Ok(span) = document.resolve_passage(page, text, &focus) else {
            continue;
        };
        let count = span.glyph_count();
        if count > visits || left == 0 {
            limited = true;
            continue;
        }
        visits -= count;
        let mut quads = text.quads(span, true);
        if quads.len() > left {
            limited = true;
            continue;
        }
        quads.shrink_to_fit();
        left -= quads.len();
        // Two highlights can occupy exactly the same range. Never
        // attribute a quotation to whichever appeared first.
        let mut matches = marks
            .iter()
            .filter(|(_, boxes)| same_geometry(boxes, &quads));
        let first = matches.next();
        let ambiguous = matches.next().is_some();
        out.push(Quote {
            focus,
            quads,
            stored: first.filter(|_| !ambiguous).map(|(id, _)| *id),
            ambiguous,
        });
    }
    Measurement {
        quotes: out,
        limited,
    }
}

// Equal bounding boxes are insufficient for crossing baselines. Match the
// four corners independently of PDF perimeter or Z ordering.
fn same_geometry(left: &[Quad], right: &[Quad]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(a, b)| {
            let mut taken = [false; 4];
            a.0.as_chunks::<2>().0.iter().all(|[x, y]| {
                let at =
                    b.0.as_chunks::<2>()
                        .0
                        .iter()
                        .enumerate()
                        .position(|(i, [u, v])| {
                            !taken[i] && (x - u).abs() < 0.0001 && (y - v).abs() < 0.0001
                        });
                if let Some(i) = at {
                    taken[i] = true;
                }
                at.is_some()
            })
        })
}
