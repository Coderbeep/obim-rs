//! Exercise the public API with an in-memory PDF and a typed text backend.
//! No platform document, Javascript runtime, file or UI is involved.
mod annotations;
mod citations;

use lopdf::{Document as Pdf, Object, ObjectId, dictionary};
use obim_pdf::{
    Access, Backend, Document, MAX_PAGES, PdfFocus, PdfReference,
    geometry::{Projection, Quad},
    layout::Size,
    quote::Prepared,
    text::{Item, decode_items},
};
use std::{
    cell::{Cell, RefCell},
    io,
    sync::Arc,
};

fn pdf(customize: impl FnOnce(&mut Pdf, ObjectId)) -> Vec<u8> {
    let mut pdf = Pdf::with_version("1.7");
    let pages = pdf.new_object_id();
    let page = pdf.add_object(dictionary! {
        "Type"=>"Page", "Parent"=>pages, "MediaBox"=>vec![0.into(),0.into(),500.into(),700.into()],
        "CropBox"=>vec![20.into(),30.into(),420.into(),630.into()],
        "Resources"=>dictionary!{},
    });
    pdf.set_object(
        pages,
        dictionary! {
            "Type"=>"Pages","Kids"=>vec![Object::Reference(page)],"Count"=>1,
        },
    );
    let root = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    pdf.trailer.set("Root", root);
    customize(&mut pdf, page);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

const A: [f32; 8] = [30., 560., 40., 560., 30., 550., 40., 550.];
const EMOJI: [f32; 8] = [40., 560., 55., 560., 40., 550., 55., 550.];
const LIGATURE: [f32; 8] = [55., 560., 70., 560., 55., 550., 70., 550.];

struct Memory {
    bytes: Vec<u8>,
    count: usize,
    access: Access,
    items: Vec<Item>,
    extracted: Cell<usize>,
    measured: RefCell<Vec<usize>>,
    matrix: [f64; 6],
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            bytes: pdf(|_, _| {}),
            count: 1,
            access: Access {
                copy: true,
                comment: true,
                protected: false,
            },
            items: vec![(
                "A😀ffi".to_owned(),
                vec![(0, 1, A), (1, 3, EMOJI), (3, 6, LIGATURE)],
                false,
            )],
            extracted: Cell::new(0),
            measured: RefCell::default(),
            matrix: [1., 0., 0., 1., -20., -30.],
        }
    }
}

impl Backend for Memory {
    fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    fn page_count(&self) -> usize {
        self.count
    }
    fn access(&self) -> Access {
        self.access
    }
    fn projection(&self, index: usize) -> io::Result<Projection> {
        assert!(index < self.count);
        self.measured.borrow_mut().push(index);
        Ok(Projection {
            matrix: self.matrix,
            size: Size {
                width: 400.,
                height: 600.,
            },
        })
    }
    fn text_items(&self, index: usize) -> io::Result<Vec<Item>> {
        assert!(index < self.count);
        self.extracted.set(self.extracted.get() + 1);
        Ok(self.items.clone())
    }
}

fn open(bytes: Vec<u8>) -> Document<Memory> {
    Document::new(Memory {
        bytes,
        ..Memory::default()
    })
    .unwrap()
}

#[test]
fn the_reader_probes_only_the_opening_page_and_first_32_then_caches_recent_text() {
    // The host can report sizes for a long document without parsing or
    // extracting text from any distant page to lay out the scrollbar.
    let doc = Document::new(Memory {
        count: MAX_PAGES,
        ..Memory::default()
    })
    .unwrap();
    assert!(doc.backend().measured.borrow().is_empty());
    assert_eq!(doc.sizes(usize::MAX).unwrap().len(), MAX_PAGES);
    assert_eq!(
        *doc.backend().measured.borrow(),
        std::iter::once(MAX_PAGES - 1)
            .chain(0..32)
            .collect::<Vec<_>>()
    );
    assert_eq!(doc.backend().extracted.get(), 0);
    assert!(doc.text(usize::MAX).is_err());
    let pages = (0..16)
        .map(|page| doc.text(page).unwrap())
        .collect::<Vec<_>>();
    assert!(Arc::ptr_eq(&pages[0], &doc.text(0).unwrap()));
    doc.text(16).unwrap();
    assert!(doc.text_cached(0));
    assert!(!doc.text_cached(1));
    assert_eq!(doc.backend().extracted.get(), 17);
    assert!(!Arc::ptr_eq(&pages[1], &doc.text(1).unwrap()));
    assert_eq!(doc.backend().extracted.get(), 18);
}

#[test]
fn opening_and_mapping_enforce_limits_before_calling_the_extractor() {
    for count in [0, MAX_PAGES + 1, usize::MAX] {
        assert!(
            Document::new(Memory {
                count,
                ..Memory::default()
            })
            .is_err()
        );
    }
    assert!(
        Document::new(Memory {
            bytes: vec![0; 4],
            ..Memory::default()
        })
        .is_err()
    );
    let mut late = vec![b' '; 1024];
    late.extend_from_slice(b"%PDF-1.7");
    assert!(obim_pdf::check_header(&late).is_err());
    for access in [
        Access {
            copy: true,
            comment: true,
            protected: true,
        },
        Access {
            copy: false,
            comment: false,
            protected: false,
        },
    ] {
        let doc = Document::new(Memory {
            access,
            ..Memory::default()
        })
        .unwrap();
        assert!(doc.text(0).is_err());
        assert!(
            doc.prepare_edit(&annotations::create(), annotations::time())
                .is_err()
        );
        if access.protected {
            assert!(doc.summaries().is_err());
            assert!(doc.highlights(0).is_err());
        }
        assert_eq!(doc.backend().extracted.get(), 0);
    }
    let doc = Document::new(Memory {
        matrix: [0.; 6],
        ..Memory::default()
    })
    .unwrap();
    assert!(doc.text(0).is_err());
    assert_eq!(doc.backend().extracted.get(), 0);
}

#[test]
fn utf16_glyphs_round_trip_a_checked_markdown_quote_without_a_native_session() {
    let doc = Document::new(Memory::default()).unwrap();
    let text = doc.text(0).unwrap();
    let span = text.resolve((0, 1), (0, 6)).unwrap();
    assert_eq!(span.glyph_count(), 2);
    assert_eq!(text.quote_text(span).as_deref(), Some("😀ffi"));
    let prepared = Prepared::new(&doc, 0, &text, span, Some("😀ﬃ".into())).unwrap();
    assert_eq!(prepared.quote, "> 😀ﬃ");
    assert!(Prepared::new(&doc, 0, &text, span, Some("😀ff".into())).is_none());
    let href = PdfReference::passage_link("Book.pdf", 1, Some(&prepared.focus)).unwrap();
    assert!(href.contains("selection=0,1,0,6"));
    assert!(href.contains("obim-quote="));
    let projected = doc.locate(0, prepared.focus.clone()).unwrap();
    assert_eq!(projected, text.quads(span, true));
    assert_eq!(text.covered(&projected), Some(span));
    let raw = doc.unproject(0, &projected).unwrap();
    for (&a, b) in raw[0].0.iter().zip(text.quads(span, false)[0].0) {
        assert!((a - b).abs() < 0.001);
    }
    assert_eq!(doc.backend().extracted.get(), 1);

    // Reopening identical bytes allows the reference, never a borrowed
    // layer from another worker or a layer attributed to a different page.
    let reopened = open(doc.backend().bytes.clone());
    assert_eq!(
        reopened.locate(0, prepared.focus.clone()).unwrap(),
        projected
    );
    assert!(reopened.quote_focus(0, &text, span).is_err());
    assert!(reopened.resolve_passage(0, &text, &prepared.focus).is_err());
    assert!(doc.quote_focus(1, &text, span).is_err());
    let mut changed = Memory {
        bytes: doc.backend().bytes.clone(),
        ..Memory::default()
    };
    changed.items[0].0 = "B😀ffi".to_owned();
    let changed = Document::new(changed).unwrap();
    assert!(changed.locate(0, prepared.focus).is_err());
    assert_eq!(changed.locate(0, text.reference(span)).unwrap(), projected);
}

#[test]
fn bad_bridge_offsets_and_stale_glyph_ranges_are_safe() {
    assert!(decode_items("invalid").is_err());
    let items = decode_items(r#"[["A",[[0,2,[30,560,40,560,30,550,40,550]]],false]]"#).unwrap();
    let doc = Document::new(Memory {
        items,
        ..Memory::default()
    })
    .unwrap();
    assert!(doc.text(0).is_err());
    assert!(!doc.text_cached(0));
    let other = Document::new(Memory::default()).unwrap();
    let source = other.text(0).unwrap();
    assert!(source.span(2, 1).is_none());
    let span = source.span(0, 2).unwrap();
    let empty = Document::new(Memory {
        items: Vec::new(),
        ..Memory::default()
    })
    .unwrap();
    let page = empty.text(0).unwrap();
    assert!(page.handles(span).is_none());
    assert!(page.quote_text(span).is_none());
    assert!(page.quads(span, true).is_empty());
    assert_eq!(page.reference(span), PdfFocus::InvalidSelection);
    assert_eq!(page.step(span, false, false), span);
    assert!(empty.quote_focus(0, &page, span).is_err());
    assert!(empty.unproject(0, &[Quad([f32::NAN; 8])]).is_err());
}
