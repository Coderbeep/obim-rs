//! All PDFKit calls run on the reader's serial worker. Pages, selections,
//! contexts and document objects are never passed to GPUI.
use super::{
    Source,
    annotations::{Catalog, Edit, Highlight, Identity, Summary},
    geometry::{Projection, Quad},
    layout::{Rect, Size},
    password::{Password, Required},
    text::{Session, Span, TextPage},
};
use obim_native_editor::markdown::PdfFocus;
use objc2::{AnyThread, rc::Retained};
use objc2_core_graphics::{
    CGAffineTransformInvert, CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo,
    CGImageByteOrderInfo, CGPointApplyAffineTransform, CGRectApplyAffineTransform,
};
use objc2_foundation::{NSData, NSPoint, NSRange, NSRect, NSString};
use objc2_pdf_kit::{
    PDFAction, PDFActionGoTo, PDFActionURL, PDFDestination, PDFDisplayBox, PDFDocument, PDFOutline,
    PDFPage, PDFSelection,
};
use std::{
    cell::{OnceCell, RefCell},
    io,
    sync::Arc,
};

const CROP: PDFDisplayBox = PDFDisplayBox::CropBox;
const MAX_PAGES: usize = 20_000;
pub(super) const MAX_MATCHES: usize = 2_000;
// Keep recent text pages, including across nonsequential and repeated reads.
// The glyph budget bounds memory for unusually dense pages on long documents.
const TEXT_CACHE_PAGES: usize = 16;
const TEXT_CACHE_GLYPHS: usize = 100_000;

#[derive(Default)]
struct TextCache {
    session: Option<Session>,
    pages: Vec<(usize, Arc<TextPage>)>,
    glyphs: usize,
}

impl TextCache {
    fn insert(&mut self, index: usize, page: Arc<TextPage>) {
        let glyphs = page.glyph_count();
        // A single unusually dense page can exceed the whole glyph budget.
        // Return it to the caller without caching or evicting useful pages.
        if glyphs > TEXT_CACHE_GLYPHS {
            return;
        }
        if let Some(at) = self.pages.iter().position(|(i, _)| *i == index) {
            let (_, old) = self.pages.remove(at);
            self.glyphs -= old.glyph_count();
        }
        while !self.pages.is_empty()
            && (self.pages.len() >= TEXT_CACHE_PAGES
                || self.glyphs.saturating_add(glyphs) > TEXT_CACHE_GLYPHS)
        {
            let (_, old) = self.pages.remove(0);
            self.glyphs -= old.glyph_count();
        }
        self.glyphs += glyphs;
        self.pages.push((index, page));
    }
}

pub(super) struct Book {
    doc: Retained<PDFDocument>,
    data: Retained<NSData>,
    text: RefCell<TextCache>,
    highlights: OnceCell<io::Result<Catalog>>,
    count: usize,
    copy: bool,
    editable: bool,
    protected: bool,
    #[cfg(feature = "markdown-check")]
    text_requests: RefCell<Vec<usize>>,
    #[cfg(feature = "markdown-check")]
    render_requests: RefCell<Vec<(usize, u32)>>,
}

pub(super) struct Info {
    pub pages: Vec<Size>,
    pub copy: bool,
    pub editable: bool,
    pub outline: Vec<Section>,
}

pub(super) struct Section {
    pub title: String,
    pub depth: usize,
    pub page: usize,
}

#[derive(Clone, Debug)]
pub(super) enum Destination {
    Page(usize),
    Url(String),
}

pub(super) struct Link {
    pub area: Rect,
    pub target: Destination,
}

pub(super) struct Raster {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub size: Size,
    pub links: Vec<Link>,
    pub highlights: Vec<Highlight>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Point {
    pub page: usize,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy)]
pub(super) enum Select {
    Word(Point),
    Line(Point),
    Range(Point, Point),
    Page(usize),
}

#[derive(Default)]
pub(super) struct Selection {
    pub text: String,
    pub marks: Vec<Mark>,
}

#[derive(Clone, Debug)]
pub(super) struct Mark {
    pub page: usize,
    pub rects: Vec<Rect>,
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
            if count == 0 {
                return Err(io::Error::other("This PDF has no readable pages."));
            }
            if count > MAX_PAGES {
                return Err(io::Error::other(
                    "This PDF exceeds the 20,000 page reader limit.",
                ));
            }
            let copy = doc.allowsCopying();
            let editable = !protected && !doc.isEncrypted() && doc.allowsCommenting();
            Ok(Self {
                doc,
                data,
                count,
                copy,
                editable,
                protected,
                text: RefCell::default(),
                highlights: OnceCell::new(),
                #[cfg(feature = "markdown-check")]
                text_requests: RefCell::default(),
                #[cfg(feature = "markdown-check")]
                render_requests: RefCell::default(),
            })
        }
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: this immutable NSData owns its vector and is retained for
        // the whole borrow. No native mutator receives it.
        unsafe { self.data.as_bytes_unchecked() }
    }

    /// Source bytes held by the cached JavaScript session snapshot in addition
    /// to the PDFKit source bytes already counted by the worker budget.
    pub(in crate::standalone::pdf) fn text_snapshot_bytes(&self) -> u64 {
        if self.text.borrow().session.is_some() {
            self.bytes().len() as u64
        } else {
            0
        }
    }

    /// Whether a text lookup for `index` would open a new JS session snapshot.
    pub(in crate::standalone::pdf) fn needs_text_snapshot(&self, index: usize) -> bool {
        let cache = self.text.borrow();
        self.copy
            && !self.protected
            && index < self.count
            && cache.session.is_none()
            && !cache.pages.iter().any(|(i, _)| *i == index)
    }

    /// Drop the parsed PDF.js document and its source snapshot (returning the
    /// bytes released) while keeping cached pages and PDFKit state. A later
    /// uncached text request opens a fresh session snapshot.
    pub(in crate::standalone::pdf) fn release_text_session(&self) -> u64 {
        let released = self.text_snapshot_bytes();
        self.text.borrow_mut().session = None;
        released
    }

    #[cfg(any(test, feature = "markdown-check"))]
    pub(in crate::standalone::pdf) fn documents_opened(&self) -> io::Result<usize> {
        let cache = self.text.borrow();
        match &cache.session {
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
        if !self.copy {
            return Err(io::Error::other(
                "Text selection is restricted in this PDF.",
            ));
        }
        if self.protected {
            return Err(io::Error::other(
                "Passage mapping is unavailable for password-protected PDFs.",
            ));
        }
        let mut cache = self.text.borrow_mut();
        if let Some(at) = cache.pages.iter().position(|(i, _)| *i == index) {
            let item = cache.pages.remove(at);
            let value = item.1.clone();
            cache.pages.push(item);
            return Ok(value);
        }
        let projection = self.page(index)?.projection();
        if cache.session.is_none() {
            cache.session = Some(Session::new(self.bytes())?);
        }
        let raw = cache.session.as_ref().unwrap().page(index)?;
        let value = Arc::new(TextPage::parse(&raw, projection)?);
        cache.insert(index, value.clone());
        Ok(value)
    }

    fn catalog(&self) -> io::Result<&Catalog> {
        if self.protected {
            return Err(io::Error::other(
                "The highlight list is unavailable for password-protected PDFs.",
            ));
        }
        self.highlights
            .get_or_init(|| Catalog::load(self.bytes(), self.count))
            .as_ref()
            .map_err(|e| io::Error::other(e.to_string()))
    }

    pub fn summaries(&self) -> io::Result<Vec<Summary>> {
        Ok(self.catalog()?.summaries())
    }

    pub fn highlight(&self, index: usize, id: Identity) -> io::Result<Highlight> {
        self.highlights(index, &self.page(index)?)?
            .into_iter()
            .find(|h| h.id == id)
            .ok_or_else(|| io::Error::other("This highlight isn’t visible on the page."))
    }

    fn highlights(&self, index: usize, page: &Page) -> io::Result<Vec<Highlight>> {
        Ok(self.catalog()?.visible(index, page.projection()))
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
        if self.protected || unsafe { self.doc.isEncrypted() || !self.doc.allowsCommenting() } {
            return Err(io::Error::other(
                "This PDF is encrypted or restricts comments. Open an unrestricted copy to edit.",
            ));
        }
        let page = self.page(edit.page)?;
        let (bytes, id) = edit.apply(self.bytes(), self.count, page.projection())?;
        let verified = Self::from_bytes(bytes, None)?;
        let cover = verified.render(edit.page, width)?;
        if verified.count != self.count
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

    pub fn unproject(&self, index: usize, boxes: &[Quad]) -> io::Result<Vec<Quad>> {
        let page = self.page(index)?;
        Ok(boxes
            .iter()
            .map(|q| {
                q.map(|x, y| {
                    let p = page.point(Point { page: index, x, y });
                    (p.x as f32, p.y as f32)
                })
            })
            .collect())
    }

    pub fn page_size(&self, index: usize) -> io::Result<Size> {
        Ok(self.page(index)?.size)
    }

    pub(super) fn quote_focus(
        &self,
        page: usize,
        text: &TextPage,
        span: Span,
    ) -> io::Result<PdfFocus> {
        Ok(text.quote_focus(&self.catalog()?.edition, page, span))
    }

    /// The link opener, picker and background citation overlays must agree.
    /// A valid range in a replacement document is not a verified quotation.
    pub(super) fn resolve_passage(
        &self,
        page: usize,
        text: &TextPage,
        focus: &PdfFocus,
    ) -> io::Result<Span> {
        let span = focus
            .selection_bounds()
            .and_then(|(start, end)| text.resolve(start, end));
        if focus.is_quote()
            && !span.is_some_and(|span| {
                self.quote_focus(page, text, span)
                    .as_ref()
                    .is_ok_and(|current| current == focus)
            })
        {
            return Err(io::Error::other(
                "Quotation not verified. Check the original PDF or use Find to compare the text.",
            ));
        }
        span.ok_or_else(|| io::Error::other("The linked text range isn’t on this page."))
    }

    pub fn locate(&self, index: usize, focus: PdfFocus) -> io::Result<Vec<Quad>> {
        match focus {
            PdfFocus::Annotation(id) => {
                let list = self.highlights(index, &self.page(index)?)?;
                let mut hits = list
                    .into_iter()
                    .filter(|h| h.id.reference().as_deref() == Some(&id));
                if let Some(h) = hits.next()
                    && hits.next().is_none()
                {
                    return Ok(h.quads);
                }
                Err(io::Error::other(
                    "Couldn’t identify a unique highlight on this page.",
                ))
            }
            PdfFocus::Selection { .. } | PdfFocus::Quote { .. } => {
                let text = self.text(index)?;
                let span = self.resolve_passage(index, &text, &focus)?;
                let quads = text.quads(span, true);
                if quads.len() > 2000 {
                    return Err(io::Error::other("The linked selection is too large."));
                }
                Ok(quads)
            }
            PdfFocus::InvalidAnnotation | PdfFocus::InvalidSelection => Err(io::Error::other(
                "The passage reference is invalid. Showing the page.",
            )),
        }
    }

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
            if ![width, height].iter().all(|v| (1.0..=100_000.).contains(v))
                || !(0.01..=100.).contains(&(width / height))
            {
                return Err(io::Error::other("The PDF page size is invalid."));
            }
            Ok(Page {
                raw,
                size: Size { width, height },
            })
        }
    }

    pub fn describe(&self, initial: usize) -> io::Result<Info> {
        // Use the initial crop box as the estimate for distant pages in
        // a long document. Rendering corrects individual measurements.
        let initial = initial.min(self.count - 1);
        let mut pages = vec![self.page(initial)?.size; self.count];
        for (index, size) in pages.iter_mut().enumerate().take(32) {
            if index != initial
                && let Ok(page) = self.page(index)
            {
                *size = page.size;
            }
        }
        let mut outline = Vec::new();
        // SAFETY: the retained outline belongs to the live document.
        if let Some(root) = unsafe { self.doc.outlineRoot() } {
            self.sections(&root, 0, &mut 2048, &mut outline);
        }
        Ok(Info {
            pages,
            copy: self.copy,
            editable: self.editable,
            outline,
        })
    }

    fn destination(&self, dest: &PDFDestination) -> Option<usize> {
        // SAFETY: only destinations on this document can produce a valid index.
        let index = unsafe { self.doc.indexForPage(&*dest.page()?) };
        (index < self.count).then_some(index)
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
                self.highlights(index, &page).unwrap_or_default()
            } else {
                Vec::new()
            },
        })
    }

    pub fn select(&self, selection: Select) -> io::Result<Selection> {
        if !self.copy {
            return Ok(Selection::default());
        }
        // SAFETY: all endpoints refer to pages of the retained source,
        // with clipped coordinates in PDF space. Never issue an invalid range.
        unsafe {
            let (start, end, selected) = match selection {
                Select::Word(p) | Select::Line(p) => {
                    let page = self.page(p.page)?;
                    let at = page.point(p);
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
                        self.doc.selectionFromPage_atPoint_toPage_atPoint(
                            &first.raw,
                            first.point(a),
                            &last.raw,
                            last.point(b),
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

pub(super) use super::search::query;

fn web_link(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    (matches!(url.scheme(), "https" | "http")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}

pub(super) fn bitmap_dimensions(size: Size, desired: u32) -> (u32, u32) {
    // At most 24 MiB for one bitmap, including very tall pages. Both
    // dimensions fit the texture limit even at the highest custom zoom.
    let ratio = size.height as f64 / size.width as f64;
    let width = f64::from(desired.clamp(1, 4096))
        .min(4096. / ratio)
        .min((6_000_000. / ratio).sqrt())
        .floor()
        .max(1.);
    (
        width as u32,
        (width * ratio).round().clamp(1., 4096.) as u32,
    )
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
        // Use PDFKit's actual crop/rotation transform in both directions.
        // Core Graphics uses a bottom-left origin, the GPUI page top-left.
        let bounds = CGRectApplyAffineTransform(bounds, unsafe { self.raw.transformForBox(CROP) });
        let left = bounds.origin.x as f32 / self.size.width;
        let bottom = bounds.origin.y as f32 / self.size.height;
        let right = left + bounds.size.width as f32 / self.size.width;
        let top = bottom + bounds.size.height as f32 / self.size.height;
        let x = left.clamp(0., 1.);
        let y = (1. - top).clamp(0., 1.);
        let w = right.clamp(0., 1.) - x;
        let h = (1. - bottom).clamp(0., 1.) - y;
        (w > 0. && h > 0.).then_some(Rect { x, y, w, h })
    }

    fn point(&self, p: Point) -> NSPoint {
        let x = p.x.clamp(0., 1.) * self.size.width;
        let y = (1. - p.y.clamp(0., 1.)) * self.size.height;
        CGPointApplyAffineTransform(
            NSPoint::new(x as f64, y as f64),
            CGAffineTransformInvert(unsafe { self.raw.transformForBox(CROP) }),
        )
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
