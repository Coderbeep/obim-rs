//! Embedded highlights are identified by their PDF object references.
//! A direct dictionary's array slot is private to one page and edition.
mod edit;
use super::geometry::{Projection, Quad};
pub use edit::Edit;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::io;

pub const COLORS: [(&str, [f32; 3]); 5] = [
    ("Yellow", [1., 0.85, 0.2]),
    ("Green", [0.3, 0.8, 0.4]),
    ("Blue", [0.3, 0.6, 1.]),
    ("Purple", [0.7, 0.45, 0.9]),
    ("Red", [1., 0.35, 0.35]),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    pub slot: usize,
    pub object: Option<ObjectId>,
}

impl Identity {
    /// Only publish a portable link when this page has exactly one such object.
    pub fn unique_reference(self, page: impl IntoIterator<Item = Identity>) -> Option<String> {
        let object = self.object?;
        let mut matches = page.into_iter().filter(|id| id.object == Some(object));
        if matches.next()? != self || matches.next().is_some() {
            return None;
        }
        self.reference()
    }

    pub fn reference(self) -> Option<String> {
        self.object.map(|(object, generation)| {
            if generation == 0 {
                format!("{object}R")
            } else {
                format!("{object}R{generation}")
            }
        })
    }
}

/// Visible geometry returned by the reader is normalized to the rotated crop.
#[derive(Clone, Debug)]
pub struct Highlight {
    pub id: Identity,
    pub quads: Vec<Quad>,
    pub color: usize,
    pub comment: String,
    pub visible: bool,
    pub locked: bool,
}

/// Resolve a portable link against one page's visible highlights. Duplicate
/// references are ambiguous even when the marks happen to look identical.
pub fn reference_index(page: &[Highlight], reference: &str) -> Option<usize> {
    let mut matching = page
        .iter()
        .enumerate()
        .filter(|(_, h)| h.id.reference().as_deref() == Some(reference));
    let (index, _) = matching.next()?;
    matching.next().is_none().then_some(index)
}

#[derive(Clone, Debug)]
pub struct Summary {
    pub page: usize,
    pub id: Identity,
    pub color: usize,
    pub title: String,
}

pub(crate) struct Catalog {
    pages: Vec<Vec<Highlight>>,
    pub edition: [u8; 32],
}

// lopdf's general traversal tests membership by scanning a growing vector.
// A paper with many indirect objects needs bounded work per edge. A sorted
// set also keeps the serialized order independent of the traversal order.
fn reachable(doc: &Document) -> std::collections::BTreeSet<ObjectId> {
    let mut ids = std::collections::BTreeSet::new();
    let mut pending = doc.trailer.iter().map(|(_, v)| v).collect::<Vec<_>>();
    while let Some(object) = pending.pop() {
        let dict = match object {
            Object::Reference(id) if ids.insert(*id) => {
                pending.extend(doc.objects.get(id));
                continue;
            }
            Object::Array(items) => {
                pending.extend(items);
                continue;
            }
            Object::Dictionary(d) => d,
            Object::Stream(s) => &s.dict,
            _ => continue,
        };
        pending.extend(dict.iter().map(|(_, v)| v));
    }
    ids
}

// A byte hash alone would invalidate every quotation on the first highlight.
// Normalize the page annotation array and omit only highlights. Changes to
// stamps, corrections, links, forms and other annotations still matter.
// Do not follow xref history, unreferenced objects or /Prev.
// This works on the same parse that reads annotations, once per open book.
fn edition(doc: &mut Document, pages: &[ObjectId]) -> io::Result<[u8; 32]> {
    use sha2::{Digest, Sha256};

    for &page in pages {
        let Some(list) = entries(doc, page) else {
            continue;
        };
        let others: Vec<_> = list
            .iter()
            .filter(|raw| {
                let kind = doc
                    .dereference(raw)
                    .ok()
                    .and_then(|(_, item)| item.as_dict().ok())
                    .and_then(|dict| dict.get_deref(b"Subtype", doc).ok())
                    .and_then(|v| v.as_name().ok());
                kind != Some(b"Highlight".as_slice())
            })
            .cloned()
            .collect();
        let dict = doc.get_dictionary_mut(page).map_err(|_| unavailable())?;
        if others.is_empty() {
            dict.remove(b"Annots");
        } else {
            dict.set("Annots", others);
        }
    }
    let mut trailer = std::mem::take(&mut doc.trailer);
    for key in [b"Root".as_slice(), b"Info", b"ID"] {
        if let Some(value) = trailer.remove(key) {
            doc.trailer.set(key, value);
        }
    }
    let objects = reachable(doc);
    let mut hash = Sha256::new();
    hash.update(b"obim-pdf-edition-v1");
    lopdf::Writer::write_object(
        &mut hash,
        &Object::Dictionary(std::mem::take(&mut doc.trailer)),
    )?;
    for id in objects {
        hash.update(id.0.to_be_bytes());
        hash.update(id.1.to_be_bytes());
        let object = doc.objects.get(&id).unwrap_or(&Object::Null);
        lopdf::Writer::write_object(&mut hash, object)?;
    }
    Ok(hash.finalize().into())
}

fn numbers(doc: &Document, dict: &Dictionary, key: &[u8], max: usize) -> Option<Vec<f32>> {
    let a = dict.get_deref(key, doc).ok()?.as_array().ok()?;
    if a.len() > max {
        return None;
    }
    a.iter()
        .map(|n| {
            doc.dereference(n)
                .ok()?
                .1
                .as_float()
                .ok()
                .filter(|n| n.is_finite())
        })
        .collect()
}

fn closest(color: Option<Vec<f32>>) -> usize {
    let Some(c) = color.filter(|c| c.len() == 3) else {
        return 0;
    };
    let d = |rgb: [f32; 3]| {
        rgb.into_iter()
            .zip(&c)
            .map(|(x, y)| (x - y).powi(2))
            .sum::<f32>()
    };
    (0..COLORS.len())
        .min_by(|&a, &b| d(COLORS[a].1).total_cmp(&d(COLORS[b].1)))
        .unwrap_or_default()
}

fn read(doc: &Document, raw: &Object, slot: usize) -> Option<Highlight> {
    let dict = doc.dereference(raw).ok()?.1.as_dict().ok()?;
    if dict.get_deref(b"Subtype", doc).ok()?.as_name().ok()? != b"Highlight" {
        return None;
    }
    let q = numbers(doc, dict, b"QuadPoints", crate::MAX_QUADS * 8)?;
    if q.is_empty() || q.len() % 8 != 0 {
        return None;
    }
    let quads: Vec<_> = q.as_chunks::<8>().0.iter().copied().map(Quad).collect();
    if quads.iter().any(|q| !q.valid()) {
        return None;
    }
    let flags = if dict.has(b"F") {
        let n = dict.get_deref(b"F", doc).and_then(Object::as_i64).ok()?;
        u32::try_from(n).ok()?
    } else {
        0
    };
    let comment = dict
        .get_deref(b"Contents", doc)
        .and_then(lopdf::decode_text_string)
        .unwrap_or_default();
    Some(Highlight {
        id: Identity {
            slot,
            object: raw.as_reference().ok(),
        },
        quads,
        comment,
        color: closest(numbers(doc, dict, b"C", 4)),
        visible: flags & (1 | 2 | 32) == 0,
        locked: flags & (64 | 128 | 512) != 0,
    })
}

fn entries(doc: &Document, page: ObjectId) -> Option<&[Object]> {
    Some(
        doc.get_dictionary(page)
            .ok()?
            .get_deref(b"Annots", doc)
            .ok()?
            .as_array()
            .ok()?,
    )
}

fn unavailable() -> io::Error {
    io::Error::other("Couldn’t read this PDF’s highlights.")
}

impl Catalog {
    pub fn load(bytes: &[u8], count: usize) -> io::Result<Self> {
        crate::check_document_limits(bytes, count)?;
        let mut doc = Document::load_mem(bytes).map_err(|_| unavailable())?;
        let mut pages = Vec::with_capacity(count);
        let mut left = 32 * 1024 * 1024usize;
        let ids = doc.page_iter().take(count + 1).collect::<Vec<_>>();
        for &id in &ids {
            let mut list = Vec::new();
            for (slot, raw) in entries(&doc, id).unwrap_or_default().iter().enumerate() {
                if let Some(h) = read(&doc, raw, slot) {
                    left = left
                        .checked_sub(h.quads.len() * 32 + h.comment.len() + 128)
                        .ok_or_else(unavailable)?;
                    list.push(h);
                }
            }
            pages.push(list);
        }
        if pages.len() != count {
            return Err(unavailable());
        }
        let edition = edition(&mut doc, &ids)?;
        Ok(Self { pages, edition })
    }

    pub fn summaries(&self) -> Vec<Summary> {
        self.pages
            .iter()
            .enumerate()
            .flat_map(|(page, marks)| {
                marks.iter().filter(|h| h.visible).map(move |h| {
                    let title = h
                        .comment
                        .trim()
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(180)
                        .collect();
                    Summary {
                        page,
                        id: h.id,
                        color: h.color,
                        title,
                    }
                })
            })
            .collect()
    }

    pub fn visible(&self, index: usize, projection: Projection) -> Vec<Highlight> {
        let Some(page) = self.pages.get(index) else {
            return Vec::new();
        };
        page.iter()
            .filter(|h| h.visible)
            .filter_map(|h| {
                let mut h = h.clone();
                for q in &mut h.quads {
                    *q = projection.view(*q);
                }
                h.quads.iter().any(|q| q.visible().is_some()).then_some(h)
            })
            .collect()
    }
}
