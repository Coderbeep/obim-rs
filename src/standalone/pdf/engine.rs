//! All PDFKit calls run on the reader's serial worker. Pages, selections,
//! contexts and document objects are never passed to GPUI.
use super::{
    Source,
    annotations::{Edit, Identity},
    geometry::{Projection, Quad},
    layout::{Rect, Size},
    password::{Password, Required},
    text::{Session, TextPage},
};
use obim_pdf::{
    Access, Backend, Document, PdfFocus, Section,
    text::{Item, decode_items},
    web_link,
};
pub(super) use obim_pdf::{
    Destination, Info, Link, MAX_MATCHES, Mark, Point, Raster, Select, Selection,
    bitmap_dimensions, search::query,
};
use objc2::{AnyThread, rc::Retained};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo,
};
use objc2_foundation::{NSData, NSPoint, NSRange, NSRect, NSString};
use objc2_pdf_kit::{
    PDFAction, PDFActionGoTo, PDFActionURL, PDFDestination, PDFDisplayBox, PDFDocument, PDFOutline,
    PDFPage, PDFSelection,
};
use std::{cell::RefCell, io, sync::Arc};

const CROP: PDFDisplayBox = PDFDisplayBox::CropBox;

/// Owns the immutable native document and its optional PDF.js snapshot.
/// The worker may release the session without dropping mapped text pages.
pub(super) struct Native {
    doc: Retained<PDFDocument>,
    data: Retained<NSData>,
    count: usize,
    access: Access,
    session: RefCell<Option<Session>>,
}

impl Backend for Native {
    fn bytes(&self) -> &[u8] {
        // SAFETY: this immutable NSData owns its vector and is retained for
        // the whole borrow. No native mutator receives it.
        unsafe { self.data.as_bytes_unchecked() }
    }

    fn page_count(&self) -> usize {
        self.count
    }
    fn access(&self) -> Access {
        self.access
    }

    fn projection(&self, index: usize) -> io::Result<Projection> {
        Ok(self.page(index)?.projection())
    }

    fn text_items(&self, index: usize) -> io::Result<Vec<Item>> {
        let mut session = self.session.borrow_mut();
        if session.is_none() {
            *session = Some(Session::new(self.bytes())?);
        }
        let raw = session.as_ref().unwrap().page(index)?;
        decode_items(&raw)
    }
}

impl Native {
    fn page(&self, index: usize) -> io::Result<Page> {
        if index >= self.count {
            return Err(unreadable());
        }
        // SAFETY: index checked against this immutable document.
        unsafe {
            let raw = self.doc.pageAtIndex(index).ok_or_else(unreadable)?;
            let bounds = raw.boundsForBox(CROP);
            let mut width = bounds.size.width as f32;
            let mut height = bounds.size.height as f32;
            if raw.rotation().rem_euclid(180) != 0 {
                std::mem::swap(&mut width, &mut height);
            }
            let size = Size { width, height };
            if !size.valid() {
                return Err(io::Error::other("The PDF page size is invalid."));
            }
            Ok(Page { raw, size })
        }
    }
}

pub(super) struct Book {
    pub(super) document: Document<Native>,
    editable: bool,
    #[cfg(feature = "markdown-check")]
    text_requests: RefCell<Vec<usize>>,
    #[cfg(feature = "markdown-check")]
    render_requests: RefCell<Vec<(usize, u32)>>,
}

fn unreadable() -> io::Error {
    io::Error::other("PDFKit couldn’t read this PDF.")
}

impl Book {
    pub fn open(source: &Source) -> io::Result<Self> {
        Self::open_with(source, None)
    }

    pub(super) fn open_with(source: &Source, password: Option<Password>) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let mut book = Self::from_bytes(source.read()?, password)?;
        let meta = source.reopen()?.metadata()?;
        book.editable &= meta.nlink() == 1 && !meta.permissions().readonly();
        Ok(book)
    }

    pub(super) fn from_bytes(bytes: Vec<u8>, password: Option<Password>) -> io::Result<Self> {
        let data = NSData::from_vec(bytes);
        // SAFETY: immutable, retained data with no writable aliases. The
        // document and everything obtained from it stay on this thread.
        unsafe {
            let doc =
                PDFDocument::initWithData(PDFDocument::alloc(), &data).ok_or_else(unreadable)?;
            let protected = doc.isLocked();
            if protected {
                let Some(password) = password else {
                    return Err(Required::Needed.error());
                };
                // PDFKit owns the one unlock attempt. No credential is kept
                // alongside the document or forwarded to another parser.
                let input = NSString::from_str(password.text());
                drop(password);
                let accepted = doc.unlockWithPassword(&input);
                drop(input);
                if !accepted || doc.isLocked() {
                    return Err(Required::Incorrect.error());
                }
            }
            let count = doc.pageCount();
            let access = Access {
                copy: doc.allowsCopying(),
                comment: !doc.isEncrypted() && doc.allowsCommenting(),
                protected,
            };
            let document = Document::new(Native {
                doc,
                data,
                count,
                access,
                session: RefCell::default(),
            })?;
            Ok(Self {
                document,
                editable: access.can_annotate(),
                #[cfg(feature = "markdown-check")]
                text_requests: RefCell::default(),
                #[cfg(feature = "markdown-check")]
                render_requests: RefCell::default(),
            })
        }
    }

    fn native(&self) -> &Native {
        self.document.backend()
    }
    fn bytes(&self) -> &[u8] {
        self.native().bytes()
    }
    fn page(&self, index: usize) -> io::Result<Page> {
        self.native().page(index)
    }

    /// Source bytes held by the cached JavaScript session snapshot in addition
    /// to the PDFKit source bytes already counted by the worker budget.
    pub(in crate::standalone::pdf) fn text_snapshot_bytes(&self) -> u64 {
        if self.native().session.borrow().is_some() {
            self.bytes().len() as u64
        } else {
            0
        }
    }

    /// Whether a text lookup for `index` would open a new JS session snapshot.
    pub(in crate::standalone::pdf) fn needs_text_snapshot(&self, index: usize) -> bool {
        self.document.access().can_map_text()
            && index < self.document.page_count()
            && self.native().session.borrow().is_none()
            && !self.document.text_cached(index)
    }

    /// Drop the parsed PDF.js document and its source snapshot (returning the
    /// bytes released) while keeping cached pages and PDFKit state. A later
    /// uncached text request opens a fresh session snapshot.
    pub(in crate::standalone::pdf) fn release_text_session(&self) -> u64 {
        let released = self.text_snapshot_bytes();
        self.native().session.borrow_mut().take();
        released
    }

    #[cfg(any(test, feature = "markdown-check"))]
    pub(in crate::standalone::pdf) fn documents_opened(&self) -> io::Result<usize> {
        match &*self.native().session.borrow() {
            Some(session) => session.documents_opened(),
            None => Ok(0),
        }
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone::pdf) fn text_requests(&self) -> Vec<usize> {
        self.text_requests.borrow().clone()
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone::pdf) fn render_requests(&self) -> Vec<(usize, u32)> {
        self.render_requests.borrow().clone()
    }

    pub fn text(&self, index: usize) -> io::Result<Arc<TextPage>> {
        #[cfg(feature = "markdown-check")]
        self.text_requests.borrow_mut().push(index);
        self.document.text(index)
    }

    pub fn locate(&self, index: usize, focus: PdfFocus) -> io::Result<Vec<Quad>> {
        #[cfg(feature = "markdown-check")]
        if matches!(focus, PdfFocus::Selection { .. } | PdfFocus::Quote { .. }) {
            self.text_requests.borrow_mut().push(index);
        }
        self.document.locate(index, focus)
    }

    #[cfg(test)]
    pub fn save(&self, source: &Source, edit: Edit) -> io::Result<(Source, Identity)> {
        self.commit(source, edit, 320).map(|(new, id, _)| (new, id))
    }

    pub fn commit(
        &self,
        source: &Source,
        edit: Edit,
        width: u32,
    ) -> io::Result<(Source, Identity, Raster)> {
        source.validate()?;
        // SAFETY: this document is immutable and confined to the PDF worker.
        let doc = &self.native().doc;
        if !self.editable || unsafe { doc.isEncrypted() || !doc.allowsCommenting() } {
            return Err(io::Error::other(
                "This PDF is encrypted or restricts comments. Open an unrestricted copy to edit.",
            ));
        }
        let page = self.page(edit.page)?;
        let (bytes, id) = self.document.prepare_edit(&edit, chrono::Utc::now())?;
        let verified = Self::from_bytes(bytes, None)?;
        let cover = verified.render(edit.page, width)?;
        if verified.document.page_count() != self.document.page_count()
            || verified.page(edit.page)?.size != page.size
            || !cover.highlights.iter().any(|h| h.id == id)
        {
            return Err(io::Error::other(
                "PDFKit couldn’t verify the new highlight. The original PDF is unchanged.",
            ));
        }
        let new = source.replace(self.bytes(), verified.bytes())?;
        // This book still keys the previous source; free its JS snapshot now.
        self.release_text_session();
        Ok((new, id, cover))
    }

    pub fn describe(&self, initial: usize) -> io::Result<Info> {
        let pages = self.document.sizes(initial)?;
        let mut outline = Vec::new();
        // SAFETY: the retained outline belongs to the live document.
        if let Some(root) = unsafe { self.native().doc.outlineRoot() } {
            self.sections(&root, 0, &mut 2048, &mut outline);
        }
        Ok(Info {
            pages,
            copy: self.document.access().copy,
            editable: self.editable,
            outline,
        })
    }

    fn destination(&self, dest: &PDFDestination) -> Option<usize> {
        // SAFETY: only destinations on this document can produce a valid index.
        let index = unsafe { self.native().doc.indexForPage(&*dest.page()?) };
        (index < self.document.page_count()).then_some(index)
    }

    fn action(&self, action: &PDFAction) -> Option<Destination> {
        // Only local page jumps and ordinary, explicit web links. Never
        // dispatch a PDF action (including Launch, JavaScript or remote files).
        if let Some(go) = action.downcast_ref::<PDFActionGoTo>() {
            let dest = unsafe { go.destination() };
            return self.destination(&dest).map(Destination::Page);
        }
        let link = action.downcast_ref::<PDFActionURL>()?;
        let url = unsafe { link.URL()? }.absoluteString()?.to_string();
        web_link(&url).map(Destination::Url)
    }

    fn sections(&self, node: &PDFOutline, depth: usize, left: &mut usize, out: &mut Vec<Section>) {
        if depth >= 16 {
            return;
        }
        // SAFETY: bounded depth, total visits and checked child indices,
        // including when a malformed outline has a cycle.
        unsafe {
            for i in 0..node.numberOfChildren() {
                if *left == 0 {
                    break;
                }
                *left -= 1;
                let Some(child) = node.childAtIndex(i) else {
                    continue;
                };
                let page = child
                    .destination()
                    .and_then(|d| self.destination(&d))
                    .or_else(|| match self.action(&*child.action()?)? {
                        Destination::Page(index) => Some(index),
                        Destination::Url(_) => None,
                    });
                if let (Some(page), Some(label)) = (page, child.label()) {
                    let title = label
                        .to_string()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !title.is_empty() {
                        out.push(Section {
                            title: title.chars().take(240).collect(),
                            depth,
                            page,
                        });
                    }
                }
                self.sections(&child, depth + 1, left, out);
            }
        }
    }

    pub fn render(&self, index: usize, width: u32) -> io::Result<Raster> {
        #[cfg(feature = "markdown-check")]
        self.render_requests.borrow_mut().push((index, width));
        let page = self.page(index)?;
        let size = page.size;
        let (width, height) = bitmap_dimensions(size, width);
        let mut pixels = vec![255; width as usize * height as usize * 4];
        let space = CGColorSpace::new_device_rgb().ok_or_else(unreadable)?;
        // SAFETY: dimensions are bounded, stride is in bytes and the buffer
        // outlives the context. Opaque white behind the page gives the
        // little-endian premultiplied BGRA expected by RenderImage.
        unsafe {
            let context = CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                width as usize,
                height as usize,
                8,
                width as usize * 4,
                Some(&space),
                CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0,
            )
            .ok_or_else(unreadable)?;
            CGContext::scale_ctm(
                Some(&context),
                width as f64 / size.width as f64,
                height as f64 / size.height as f64,
            );
            page.raw.drawWithBox_toContext(CROP, &context);
        }
        let mut links = Vec::new();
        let mut annotated = false;
        // SAFETY: read-only annotations on this page, no mutation during enumeration.
        unsafe {
            let annotations = page.raw.annotations();
            for i in 0..annotations.count().min(1024) {
                let item = annotations.objectAtIndex(i);
                annotated |= item
                    .r#type()
                    .is_some_and(|t| t.to_string().trim_start_matches('/') == "Highlight");
                if item.shouldDisplay()
                    && let Some(target) = item.action().and_then(|a| self.action(&a))
                    && let Some(area) = page.rect(item.bounds())
                {
                    links.push(Link { area, target });
                }
            }
        }
        Ok(Raster {
            width,
            height,
            pixels,
            size,
            links,
            highlights: if annotated {
                self.document.highlights(index).unwrap_or_default()
            } else {
                Vec::new()
            },
        })
    }

    pub fn select(&self, selection: Select) -> io::Result<Selection> {
        if !self.document.access().copy {
            return Ok(Selection::default());
        }
        // SAFETY: all endpoints refer to pages of the retained source,
        // with clipped coordinates in PDF space. Never issue an invalid range.
        unsafe {
            let (start, end, selected) = match selection {
                Select::Word(p) | Select::Line(p) => {
                    let page = self.page(p.page)?;
                    let at = page.point(p)?;
                    (
                        p.page,
                        p.page,
                        if matches!(selection, Select::Word(_)) {
                            page.raw.selectionForWordAtPoint(at)
                        } else {
                            page.raw.selectionForLineAtPoint(at)
                        },
                    )
                }
                Select::Page(index) => {
                    let page = self.page(index)?;
                    let count = page.raw.numberOfCharacters();
                    if count == 0 {
                        return Ok(Selection::default());
                    }
                    (
                        index,
                        index,
                        page.raw.selectionForRange(NSRange::new(0, count)),
                    )
                }
                Select::Range(a, b) => {
                    let (a, b) = if a.page > b.page { (b, a) } else { (a, b) };
                    if b.page - a.page > 32 {
                        return Err(io::Error::other("Select fewer pages to copy."));
                    }
                    let first = self.page(a.page)?;
                    let last = self.page(b.page)?;
                    (
                        a.page,
                        b.page,
                        self.native().doc.selectionFromPage_atPoint_toPage_atPoint(
                            &first.raw,
                            first.point(a)?,
                            &last.raw,
                            last.point(b)?,
                        ),
                    )
                }
            };
            let Some(selected) = selected else {
                return Ok(Selection::default());
            };
            let text = selected.string().map(|s| s.to_string()).unwrap_or_default();
            if text.trim().is_empty() {
                return Ok(Selection::default());
            }
            let mut marks = Vec::new();
            for index in start..=end {
                let rects = self.page(index)?.rects(&selected, 2048);
                if !rects.is_empty() {
                    marks.push(Mark { page: index, rects });
                }
            }
            Ok(Selection { text, marks })
        }
    }

    pub fn find(
        &self,
        index: usize,
        query: &super::search::Query,
        limit: usize,
    ) -> io::Result<Vec<Mark>> {
        let page = self.page(index)?;
        let mut matches = Vec::new();
        // SAFETY: verify every original UTF-16 span against PDFKit. Joined
        // line breaks can produce several selections for one logical hit.
        unsafe {
            let Some(string) = page.raw.string() else {
                return Ok(matches);
            };
            let count = page.raw.numberOfCharacters();
            for spans in query.ranges(&string.to_string(), limit) {
                if spans.iter().any(|span| span.is_empty() || span.end > count) {
                    continue;
                }
                let mut rects = Vec::new();
                for span in spans {
                    if rects.len() >= 32 {
                        break;
                    }
                    if let Some(selection) = page
                        .raw
                        .selectionForRange(NSRange::new(span.start, span.len()))
                    {
                        rects.extend(page.rects(&selection, 32 - rects.len()));
                    }
                }
                if !rects.is_empty() {
                    matches.push(Mark { page: index, rects });
                }
            }
        }
        Ok(matches)
    }
}

struct Page {
    raw: Retained<PDFPage>,
    size: Size,
}

impl Page {
    fn projection(&self) -> Projection {
        // SAFETY: the retained PDFPage stays on the PDFKit worker.
        let t = unsafe { self.raw.transformForBox(CROP) };
        Projection {
            matrix: [t.a, t.b, t.c, t.d, t.tx, t.ty],
            size: self.size,
        }
    }

    fn rect(&self, bounds: NSRect) -> Option<Rect> {
        self.projection().view_rect(
            bounds.origin.x,
            bounds.origin.y,
            bounds.size.width,
            bounds.size.height,
        )
    }

    fn point(&self, p: Point) -> io::Result<NSPoint> {
        let (x, y) = self
            .projection()
            .pdf_point(p.x.clamp(0., 1.), p.y.clamp(0., 1.))
            .ok_or_else(unreadable)?;
        Ok(NSPoint::new(x, y))
    }

    fn rects(&self, selection: &PDFSelection, limit: usize) -> Vec<Rect> {
        // SAFETY: each retained line is queried only for the current page.
        unsafe {
            let lines = selection.selectionsByLine();
            let mut rects = Vec::new();
            for i in 0..lines.count().min(limit) {
                let line = lines.objectAtIndex(i);
                if let Some(rect) = self.rect(line.boundsForPage(&self.raw)) {
                    rects.push(rect);
                }
            }
            if rects.is_empty()
                && let Some(rect) = self.rect(selection.boundsForPage(&self.raw))
            {
                rects.push(rect);
            }
            rects
        }
    }
}
