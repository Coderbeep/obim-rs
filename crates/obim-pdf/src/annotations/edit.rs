//! Build a single incremental revision. A comment-only change leaves the
//! original appearance and geometry untouched. The old object number and
//! generation stay valid so existing Obim links continue to resolve.
use super::super::{
    MAX_BYTES,
    geometry::{Projection, Quad},
};
use super::{COLORS, Identity, entries, numbers, read};
use lopdf::{
    Dictionary, Document, IncrementalDocument, LoadOptions, Object, ObjectId, Stream, StringFormat,
    dictionary,
};
use std::io;

/// A new highlight requires PDF-space quads and a palette index. Supply
/// `target` to update only the specified fields of an existing highlight.
/// A direct dictionary's identity is valid only in the same page snapshot.
pub struct Edit {
    pub page: usize,
    pub target: Option<Identity>,
    pub quads: Option<Vec<Quad>>,
    pub color: Option<usize>,
    pub comment: Option<String>,
}

fn invalid() -> io::Error {
    io::Error::other("Couldn’t validate this highlight. Reselect the passage and try again.")
}

fn unsafe_document() -> io::Error {
    io::Error::other("This PDF couldn’t be verified for editing. Save a clean copy first.")
}

fn check_document(doc: &Document) -> io::Result<()> {
    if doc.is_encrypted() || doc.encryption_state.is_some() || doc.trailer.has(b"Encrypt") {
        return Err(io::Error::other(
            "Save an unencrypted copy before editing this PDF.",
        ));
    }
    if doc.xref_recovery.is_some()
        || doc.xref_start == 0
        || doc.max_id > u32::MAX - 4
        || doc.objects.keys().any(|(n, _)| *n > doc.max_id)
    {
        return Err(unsafe_document());
    }
    // Scan nested direct dictionaries as well as each indirect object.
    // References need no recursion, so cycles cannot loop here.
    let mut pending: Vec<_> = doc.objects.values().collect();
    pending.extend(doc.trailer.iter().map(|(_, value)| value));
    while let Some(obj) = pending.pop() {
        let dict = match obj {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &s.dict,
            Object::Array(items) => {
                pending.extend(items);
                continue;
            }
            _ => continue,
        };
        let name = |key: &[u8]| dict.get_deref(key, doc).and_then(Object::as_name).ok();
        if matches!(name(b"Type"), Some(b"Sig" | b"DocTimeStamp"))
            || (name(b"FT") == Some(b"Sig") && dict.has(b"V"))
            || (dict.has(b"ByteRange") && dict.has(b"Contents"))
        {
            return Err(io::Error::other(
                "This PDF is digitally signed. Save an unsigned copy before editing it.",
            ));
        }
        pending.extend(dict.iter().map(|(_, v)| v));
    }
    Ok(())
}

fn array(numbers: impl IntoIterator<Item = f32>) -> Object {
    Object::Array(numbers.into_iter().map(Object::from).collect())
}

fn appearance(
    doc: &Document,
    update: &mut Document,
    dict: &mut Dictionary,
    quads: &[Quad],
    color: Option<usize>,
) -> io::Result<()> {
    use std::fmt::Write;
    let (paint, alpha) = if let Some(index) = color {
        let rgb = COLORS.get(index).ok_or_else(invalid)?.1;
        dict.set("C", array(rgb));
        dict.set("CA", 0.35_f32);
        (rgb.to_vec(), 0.35)
    } else {
        let paint = numbers(doc, dict, b"C", 4)
            .filter(|c| matches!(c.len(), 1 | 3 | 4))
            .unwrap_or_else(|| COLORS[0].1.to_vec());
        let alpha = dict
            .get_deref(b"CA", doc)
            .and_then(Object::as_float)
            .unwrap_or(1.)
            .clamp(0., 1.);
        (paint, alpha)
    };
    let mut code = String::from("q /GS0 gs ");
    for value in &paint {
        write!(code, "{value} ").unwrap();
    }
    code.push_str(match paint.len() {
        1 => "g\n",
        4 => "k\n",
        _ => "rg\n",
    });
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for quad in quads {
        let mut points: [(f32, f32); 4] =
            std::array::from_fn(|i| (quad.0[2 * i], quad.0[2 * i + 1]));
        let (cx, cy) = points
            .iter()
            .fold((0., 0.), |(x, y), (a, b)| (x + a * 0.25, y + b * 0.25));
        let angle = |(x, y): (f32, f32)| (y - cy).atan2(x - cx);
        points.sort_by(|a, b| angle(*a).total_cmp(&angle(*b)));
        for (i, (x, y)) in points.into_iter().enumerate() {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            write!(code, "{x} {y} {} ", if i == 0 { "m" } else { "l" }).unwrap();
        }
        code.push_str("h f\n");
    }
    if x0 >= x1 || y0 >= y1 {
        return Err(invalid());
    }
    code.push_str("Q\n");
    let rect = array([x0, y0, x1, y1]);
    let gs = dictionary! {"Type"=>"ExtGState","BM"=>"Multiply","ca"=>alpha,"CA"=>alpha};
    let form = dictionary! {"Type"=>"XObject","Subtype"=>"Form","BBox"=>rect.clone(),
    "Resources"=>dictionary!{"ExtGState"=>dictionary!{"GS0"=>gs}}};
    let mut stream = Stream::new(form, code.into_bytes());
    stream.compress().map_err(|_| unsafe_document())?;
    let normal = update.add_object(stream);
    dict.set("Rect", rect);
    dict.set("AP", dictionary! {"N"=>normal});
    Ok(())
}

fn contents(text: &str) -> Object {
    let utf16 = [0xfe, 0xff]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
        .collect();
    Object::String(utf16, StringFormat::Hexadecimal)
}

fn load(bytes: &[u8]) -> io::Result<Document> {
    let options = LoadOptions {
        strict: true,
        ..Default::default()
    };
    Document::load_mem_with_options(bytes, options).map_err(|_| unsafe_document())
}

fn ensure_unique(doc: &Document, id: ObjectId) -> io::Result<()> {
    if doc
        .page_iter()
        .flat_map(|page| entries(doc, page).unwrap_or_default())
        .filter(|o| o.as_reference().ok() == Some(id))
        .take(2)
        .count()
        != 1
    {
        return Err(io::Error::other(
            "This highlight is ambiguous. Reopen the PDF before editing.",
        ));
    }
    Ok(())
}

impl Edit {
    pub(crate) fn apply(
        &self,
        bytes: &[u8],
        count: usize,
        projection: Projection,
        modified: chrono::DateTime<chrono::Utc>,
    ) -> io::Result<(Vec<u8>, Identity)> {
        crate::check_document_limits(bytes, count)?;
        if self
            .comment
            .as_ref()
            .is_some_and(|s| s.encode_utf16().count() > 100_000)
        {
            return Err(io::Error::other(
                "Shorten the PDF comment to 100,000 characters or fewer.",
            ));
        }
        if self.target.is_none() && (self.quads.is_none() || self.color.is_none())
            || self.color.is_none() && self.comment.is_none() && self.quads.is_none()
        {
            return Err(invalid());
        }
        let doc = load(bytes)?;
        check_document(&doc)?;
        let pages: Vec<_> = doc.page_iter().take(count + 1).collect();
        if pages.len() != count {
            return Err(unsafe_document());
        }
        let page = *pages.get(self.page).ok_or_else(invalid)?;
        let mut page_dict = doc.get_dictionary(page).map_err(|_| invalid())?.clone();
        let mut list = match page_dict.get_deref(b"Annots", &doc) {
            Ok(Object::Array(items)) => items.clone(),
            Ok(Object::Null) => vec![],
            Err(_) if !page_dict.has(b"Annots") => vec![],
            _ => return Err(unsafe_document()),
        };
        let date = Object::string_literal(modified.format("D:%Y%m%d%H%M%SZ").to_string());
        let (slot, mut dict, previous) = if let Some(id) = self.target {
            let item = list.get(id.slot).ok_or_else(invalid)?;
            let h = read(&doc, item, id.slot)
                .filter(|h| h.id == id && h.visible)
                .ok_or_else(invalid)?;
            if let Some(object) = id.object {
                ensure_unique(&doc, object)?;
            }
            let stored = doc
                .dereference(item)
                .and_then(|(_, o)| o.as_dict())
                .map_err(|_| invalid())?;
            if h.locked {
                return Err(io::Error::other("This highlight is locked by the PDF."));
            }
            (id.slot, stored.clone(), h.quads)
        } else {
            (
                list.len(),
                dictionary! {"Type"=>"Annot","Subtype"=>"Highlight","F"=>4,"P"=>page,"CreationDate"=>date.clone()},
                vec![],
            )
        };
        let quads = self.quads.as_ref().unwrap_or(&previous);
        if quads.is_empty()
            || quads.len() > crate::MAX_QUADS
            || quads.iter().any(|q| !q.valid())
            || !quads
                .iter()
                .any(|q| projection.view(*q).visible().is_some())
        {
            return Err(invalid());
        }
        if self.quads.is_some() {
            dict.set("QuadPoints", array(quads.iter().flat_map(|q| q.0)));
        }
        if let Some(comment) = &self.comment {
            dict.set("Contents", contents(comment));
        }
        dict.set("M", date);
        let mut revision = IncrementalDocument::create_from(bytes.to_owned(), doc);
        let mut update = std::mem::take(&mut revision.new_document);
        if self.color.is_some() || self.quads.is_some() {
            appearance(
                revision.get_prev_documents(),
                &mut update,
                &mut dict,
                quads,
                self.color,
            )?;
        }
        let object = if let Some(id) = self.target.and_then(|id| id.object) {
            update.set_object(id, dict);
            id
        } else {
            let id = update.add_object(dict);
            if slot == list.len() {
                list.push(Object::Reference(id));
            } else {
                list[slot] = Object::Reference(id);
            }
            // Copy an indirect array onto this page, so an array shared
            // by another page is never mutated behind that page's back.
            page_dict.set("Annots", list);
            update.set_object(page, page_dict);
            id
        };
        revision.new_document = update;
        let mut out = Vec::with_capacity(bytes.len() + 4096);
        revision.save_to(&mut out)?;
        drop(revision);
        if out.len() as u64 > MAX_BYTES || !out.starts_with(bytes) {
            return Err(unsafe_document());
        }
        let id = Identity {
            object: Some(object),
            slot,
        };
        let verified = load(&out)?;
        if verified.xref_recovery.is_some() || !verified.page_iter().eq(pages) {
            return Err(unsafe_document());
        }
        let item = entries(&verified, page)
            .and_then(|entries| entries.get(slot))
            .ok_or_else(invalid)?;
        let saved = read(&verified, item, slot).ok_or_else(invalid)?;
        if saved.id != id
            || !saved.visible
            || saved.quads != *quads
            || self.color.is_some_and(|c| saved.color != c)
            || self.comment.as_ref().is_some_and(|c| saved.comment != *c)
        {
            return Err(unsafe_document());
        }
        Ok((out, id))
    }
}
