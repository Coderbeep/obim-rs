use crate::{
    PdfFocus,
    annotations::{Catalog, Edit, Highlight, Identity, Summary},
    geometry::{Projection, Quad},
    layout::Size,
    text::{Item, Span, TextPage},
};
use chrono::{DateTime, Utc};
use std::{
    cell::{OnceCell, RefCell},
    io,
    sync::Arc,
};

/// Capabilities of this open snapshot. A host should also check file
/// permissions and identity immediately before publishing an edit.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    pub copy: bool,
    pub comment: bool,
    /// The host needed a password to open the original bytes. Such documents
    /// stay with the native renderer and never reach the portable parsers.
    pub protected: bool,
}

impl Access {
    pub fn can_annotate(self) -> bool {
        self.comment && !self.protected
    }
    pub fn can_map_text(self) -> bool {
        self.copy && !self.protected
    }
}

/// An immutable PDF snapshot. Page indexes are zero-based. The host can keep
/// native state local to its rendering thread. No `Send` or `Sync` is required.
/// All methods must refer to the same bytes for the lifetime of the document.
pub trait Backend {
    fn bytes(&self) -> &[u8];
    fn page_count(&self) -> usize;
    fn access(&self) -> Access;
    fn projection(&self, index: usize) -> io::Result<Projection>;
    /// Extract ordered items on demand. A saved selection can only be
    /// reproduced by an extractor with the same item and UTF-16 boundaries.
    fn text_items(&self, index: usize) -> io::Result<Vec<Item>>;
}

// Keep recent text pages, including across nonsequential and repeated reads.
// The glyph budget bounds memory for unusually dense pages on long documents.
const TEXT_CACHE_PAGES: usize = 16;
const TEXT_CACHE_GLYPHS: usize = 100_000;

#[derive(Default)]
struct TextCache {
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

/// One open snapshot with a small text LRU and a lazily parsed catalog.
/// Construct a fresh document for a changed file, including after a save.
pub struct Document<B> {
    backend: B,
    count: usize,
    access: Access,
    origin: Arc<()>,
    text: RefCell<TextCache>,
    highlights: OnceCell<io::Result<Catalog>>,
}

impl<B: Backend> Document<B> {
    pub fn new(backend: B) -> io::Result<Self> {
        let count = backend.page_count();
        crate::check_document_limits(backend.bytes(), count)?;
        Ok(Self {
            access: backend.access(),
            backend,
            count,
            origin: Arc::new(()),
            text: RefCell::default(),
            highlights: OnceCell::new(),
        })
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }
    pub fn page_count(&self) -> usize {
        self.count
    }
    pub fn access(&self) -> Access {
        self.access
    }

    pub fn projection(&self, index: usize) -> io::Result<Projection> {
        if index >= self.count {
            return Err(io::Error::other("The PDF page number is out of range."));
        }
        let projection = self.backend.projection(index)?;
        if !projection.valid() {
            return Err(io::Error::other("The PDF page transform is invalid."));
        }
        Ok(projection)
    }

    pub fn page_size(&self, index: usize) -> io::Result<Size> {
        Ok(self.projection(index)?.size)
    }

    /// Measure the opening page and up to 32 leading pages. A renderer
    /// corrects estimates for distant pages when they become visible.
    pub fn sizes(&self, initial: usize) -> io::Result<Vec<Size>> {
        let initial = initial.min(self.count - 1);
        let mut pages = vec![self.page_size(initial)?; self.count];
        for (index, size) in pages.iter_mut().enumerate().take(32) {
            if index != initial
                && let Ok(measured) = self.page_size(index)
            {
                *size = measured;
            }
        }
        Ok(pages)
    }

    pub fn text_cached(&self, index: usize) -> bool {
        self.text.borrow().pages.iter().any(|(i, _)| *i == index)
    }

    pub fn text(&self, index: usize) -> io::Result<Arc<TextPage>> {
        if !self.access.copy {
            return Err(io::Error::other(
                "Text selection is restricted in this PDF.",
            ));
        }
        if self.access.protected {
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
        drop(cache);
        let projection = self.projection(index)?;
        let items = self.backend.text_items(index)?;
        let value = Arc::new(TextPage::from_items(
            items,
            projection,
            (self.origin.clone(), index),
        )?);
        self.text.borrow_mut().insert(index, value.clone());
        Ok(value)
    }

    fn catalog(&self) -> io::Result<&Catalog> {
        if self.access.protected {
            return Err(io::Error::other(
                "The highlight list is unavailable for password-protected PDFs.",
            ));
        }
        self.highlights
            .get_or_init(|| Catalog::load(self.backend.bytes(), self.count))
            .as_ref()
            .map_err(|e| io::Error::other(e.to_string()))
    }

    pub fn summaries(&self) -> io::Result<Vec<Summary>> {
        Ok(self.catalog()?.summaries())
    }

    pub fn highlight(&self, index: usize, id: Identity) -> io::Result<Highlight> {
        self.highlights(index)?
            .into_iter()
            .find(|h| h.id == id)
            .ok_or_else(|| io::Error::other("This highlight isn’t visible on the page."))
    }

    pub fn highlights(&self, index: usize) -> io::Result<Vec<Highlight>> {
        let projection = self.projection(index)?;
        Ok(self.catalog()?.visible(index, projection))
    }

    /// Stage an incremental revision against this snapshot. No file is
    /// written. Render and verify the candidate, then compare the original
    /// file with the snapshot before replacing it atomically.
    pub fn prepare_edit(
        &self,
        edit: &Edit,
        modified: DateTime<Utc>,
    ) -> io::Result<(Vec<u8>, Identity)> {
        if !self.access.can_annotate() {
            return Err(io::Error::other(
                "This PDF is encrypted or restricts comments. Open an unrestricted copy to edit.",
            ));
        }
        edit.apply(
            self.backend.bytes(),
            self.count,
            self.projection(edit.page)?,
            modified,
        )
    }

    /// Convert a native selection to PDF-space quads for an edit. Clip
    /// corners at the crop boundary just like a native text selection.
    pub fn unproject(&self, index: usize, boxes: &[Quad]) -> io::Result<Vec<Quad>> {
        let invalid = || io::Error::other("This selection has invalid page geometry.");
        if boxes.len() > crate::MAX_QUADS {
            return Err(invalid());
        }
        let projection = self.projection(index)?;
        boxes
            .iter()
            .map(|q| {
                if !q.valid() {
                    return Err(invalid());
                }
                let mut out = *q;
                for pair in out.0.as_chunks_mut::<2>().0 {
                    let (x, y) = projection
                        .pdf_point(pair[0].clamp(0., 1.), pair[1].clamp(0., 1.))
                        .ok_or_else(invalid)?;
                    *pair = [x as f32, y as f32];
                }
                out.valid().then_some(out).ok_or_else(invalid)
            })
            .collect()
    }

    fn check_text(&self, page: usize, text: &TextPage) -> io::Result<()> {
        if !text.belongs_to(&self.origin, page) {
            return Err(io::Error::other(
                "The text is from a different PDF or page.",
            ));
        }
        Ok(())
    }

    pub fn quote_focus(&self, page: usize, text: &TextPage, span: Span) -> io::Result<PdfFocus> {
        self.check_text(page, text)?;
        if span.last() >= text.glyph_count() {
            return Err(io::Error::other("The quotation range is invalid."));
        }
        Ok(text.quote_focus(&self.catalog()?.edition, page, span))
    }

    /// The link opener, picker and background citation overlays must agree.
    /// A valid range in a replacement document is not a verified quotation.
    pub fn resolve_passage(
        &self,
        page: usize,
        text: &TextPage,
        focus: &PdfFocus,
    ) -> io::Result<Span> {
        self.check_text(page, text)?;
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
                let mut list = self.highlights(index)?;
                if let Some(i) = crate::annotations::reference_index(&list, &id) {
                    return Ok(list.swap_remove(i).quads);
                }
                Err(io::Error::other(
                    "Couldn’t identify a unique highlight on this page.",
                ))
            }
            PdfFocus::Selection { .. } | PdfFocus::Quote { .. } => {
                let text = self.text(index)?;
                let span = self.resolve_passage(index, &text, &focus)?;
                let quads = text.quads(span, true);
                if quads.len() > crate::MAX_QUADS {
                    return Err(io::Error::other("The linked selection is too large."));
                }
                Ok(quads)
            }
            PdfFocus::InvalidAnnotation | PdfFocus::InvalidSelection => Err(io::Error::other(
                "The passage reference is invalid. Showing the page.",
            )),
        }
    }
}
