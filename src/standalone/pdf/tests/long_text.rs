use super::super::{
    Source,
    engine::Book,
    fixture,
    text::{Session, sessions_created},
};
use lopdf::{Document, Stream, dictionary};
use obim_native_editor::markdown::PdfFocus;
use objc2::rc::autoreleasepool;
use std::sync::Arc;

fn write_source(bytes: Vec<u8>) -> (tempfile::TempDir, Source) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Long.PDF");
    std::fs::write(&path, bytes).unwrap();
    let source = Source::probe(path.clone(), std::fs::File::open(&path).unwrap()).unwrap();
    (dir, source)
}

fn many_page_source(count: usize, rotate: bool) -> (tempfile::TempDir, Source) {
    write_source(fixture::document("A clear night", count, rotate))
}

fn has_chapter(raw: &str, chapter: usize) -> bool {
    let expected = format!("{chapter:02}");
    let items: serde_json::Value = serde_json::from_str(raw).unwrap();
    let texts = items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item[0].as_str().unwrap())
        .collect::<Vec<_>>();
    texts.contains(&"NIGHT SKY") && texts.contains(&expected.as_str())
}

fn unicode_late_page(count: usize, page_index: usize) -> Vec<u8> {
    let bytes = fixture::document("A clear night", count, false);
    let mut doc = Document::load_mem(&bytes).unwrap();
    let cmap = br#"
/CIDInit /ProcSet findresource begin
12 dict begin
begincmap
/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def
/CMapName /Obim-UTF16 def
/CMapType 2 def
1 begincodespacerange
<00> <ff>
endcodespacerange
6 beginbfchar
<41> <D83DDE00>
<42> <FB03>
<43> <03C0>
<44> <05D0>
<45> <05D1>
<46> <05D2>
endbfchar
endcmap
CMapName currentdict /CMap defineresource pop
end end"#;
    let unicode = doc.add_object(Stream::new(dictionary! {}, cmap.to_vec()));
    let font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "ToUnicode" => unicode,
    });
    let content = b"BT /F9 14 Tf 46 615 Td (ABC) Tj 0 -22 Td (DEF) Tj ET";
    let stream = doc.add_object(Stream::new(dictionary! {}, content.to_vec()));
    let page = doc
        .get_dictionary_mut((10 + 2 * page_index as u32, 0))
        .unwrap();
    page.get_mut(b"Resources")
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .get_mut(b"Font")
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("F9", font);
    page.set("Contents", stream);
    doc.compress();
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn dense_fixture(count: usize, oversized: Option<usize>, over_limit: Option<usize>) -> Vec<u8> {
    let bytes = fixture::document("A clear night", count, false);
    let mut doc = Document::load_mem(&bytes).unwrap();
    if let Some(index) = oversized {
        let chunk = "a".repeat(50);
        let mut content = String::from("BT /F1 12 Tf 46 615 Td\n");
        // 2001 * 50 = 100,050 visible glyph groups, above the 100,000 budget.
        for _ in 0..2001 {
            content.push('(');
            content.push_str(&chunk);
            content.push_str(") Tj 0 0 Td\n");
        }
        content.push_str("ET");
        let stream = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        doc.get_dictionary_mut((10 + 2 * index as u32, 0))
            .unwrap()
            .set("Contents", stream);
    }
    if let Some(index) = over_limit {
        let chunk = "a".repeat(50);
        let mut content = String::from("BT /F1 12 Tf 46 615 Td\n");
        // 3001 * 50 = 150,050 glyphs, above the extractor's 150,000 limit.
        for _ in 0..3001 {
            content.push('(');
            content.push_str(&chunk);
            content.push_str(") Tj 0 0 Td\n");
        }
        content.push_str("ET");
        let stream = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        doc.get_dictionary_mut((10 + 2 * index as u32, 0))
            .unwrap()
            .set("Contents", stream);
    }
    doc.compress();
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

#[test]
fn late_and_nonsequential_pages_reuse_one_session_and_match_fresh_reads() {
    const COUNT: usize = 720;
    let (_dir, source) = many_page_source(COUNT, false);
    let count = COUNT;
    let bytes = source.read().unwrap();
    autoreleasepool(|_| {
        let before = sessions_created();
        let book = Book::open(&source).unwrap();
        let late = book.text(count - 1).unwrap();
        let mid = book.text(count / 2).unwrap();
        let early = book.text(0).unwrap();
        let late_again = book.text(count - 1).unwrap();
        let mid_again = book.text(count / 2).unwrap();
        let early_again = book.text(0).unwrap();
        assert_eq!(sessions_created() - before, 1);
        assert!(Arc::ptr_eq(&late, &late_again));
        assert!(Arc::ptr_eq(&mid, &mid_again));
        assert!(Arc::ptr_eq(&early, &early_again));
        assert!(book.text(count).is_err());
        assert!(Arc::ptr_eq(&book.text(count - 1).unwrap(), &late));

        // A reused session must match a fresh one-shot page read exactly and
        // must keep returning the requested late and middle pages.
        let session = Session::new(&bytes).unwrap();
        let late_raw = session.page(count - 1).unwrap();
        let mid_raw = session.page(count / 2).unwrap();
        let early_raw = session.page(0).unwrap();
        assert!(has_chapter(&late_raw, count));
        assert!(has_chapter(&mid_raw, count / 2 + 1));
        assert!(has_chapter(&early_raw, 1));
        assert_eq!(late_raw, session.page(count - 1).unwrap());
        for (index, raw) in [
            (count - 1, &late_raw),
            (count / 2, &mid_raw),
            (0, &early_raw),
        ] {
            let fresh = Session::new(&bytes).unwrap();
            assert_eq!(*raw, fresh.page(index).unwrap(), "page {index}");
        }
        assert!(session.page(count).is_err());
        assert_eq!(late_raw, session.page(count - 1).unwrap());
    });
}

#[test]
fn late_page_utf16_boundaries_round_trip_through_cached_reads() {
    const COUNT: usize = 360;
    let late = COUNT - 3;
    let count = COUNT;
    let bytes = unicode_late_page(count, late);
    let (_dir, source) = write_source(bytes.clone());
    let raw = Session::new(&bytes).unwrap().page(late).unwrap();
    let items: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let list = items.as_array().unwrap();
    let first = list.iter().find(|item| item[0] == "😀ffiπ").unwrap();
    let ranges = first[1]
        .as_array()
        .unwrap()
        .iter()
        .map(|glyph| (glyph[0].as_u64().unwrap(), glyph[1].as_u64().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(ranges, vec![(0, 2), (2, 5), (5, 6)]);
    let rtl = list.iter().find(|item| item[0] == "גבא").unwrap();
    assert_eq!(rtl[1].as_array().unwrap().len(), 3);

    autoreleasepool(|_| {
        let before = sessions_created();
        let book = Book::open(&source).unwrap();
        let text = book.text(late).unwrap();
        assert_eq!(sessions_created() - before, 1);
        let full = text.resolve((0, 0), (0, 6)).unwrap();
        assert_eq!(
            text.reference(full),
            PdfFocus::Selection {
                start: (0, 0),
                end: (0, 6)
            }
        );
        let ligature = text.resolve((0, 2), (0, 5)).unwrap();
        assert_eq!(ligature.first(), ligature.last());
        assert_eq!(
            text.reference(ligature),
            PdfFocus::Selection {
                start: (0, 2),
                end: (0, 5)
            }
        );
        let pi = text.resolve((0, 5), (0, 6)).unwrap();
        assert_eq!(
            text.reference(pi),
            PdfFocus::Selection {
                start: (0, 5),
                end: (0, 6)
            }
        );
        // Partial surrogate and ligature offsets expand to whole glyphs, as
        // DOM selection expansion does before a reference is serialized.
        let partial = text.resolve((0, 1), (0, 2)).unwrap();
        assert_eq!(
            text.reference(partial),
            PdfFocus::Selection {
                start: (0, 0),
                end: (0, 2)
            }
        );
        assert!(text.resolve((0, 0), (0, 7)).is_none());
        assert!(text.resolve((0, 6), (0, 5)).is_none());
        assert!(text.resolve((0, 1), (0, 1)).is_none());
        assert!(text.resolve((2, 0), (2, 1)).is_none());
        let quads = text.quads(ligature, true);
        assert_eq!(quads.len(), 1);
        assert_eq!(text.covered(&quads), Some(ligature));
        assert_eq!(book.locate(late, text.reference(ligature)).unwrap(), quads);

        // Read another page and come back: the cached late page and its
        // offsets stay intact in the same session.
        let early = book.text(0).unwrap();
        let early_span = early.resolve((0, 0), (0, 1)).unwrap();
        assert!(book.locate(0, early.reference(early_span)).is_ok());
        let again = book.text(late).unwrap();
        assert!(Arc::ptr_eq(&text, &again));
        assert_eq!(sessions_created() - before, 1);
        assert_eq!(book.locate(late, again.reference(ligature)).unwrap(), quads);
    });
}

#[test]
fn switching_documents_isolates_sessions_and_cached_pages() {
    let (_a_dir, a_source) = many_page_source(240, false);
    let (_b_dir, b_source) = many_page_source(400, true);
    autoreleasepool(|_| {
        let before = sessions_created();
        let a = Book::open(&a_source).unwrap();
        let b = Book::open(&b_source).unwrap();
        let a_late = a.text(239).unwrap();
        let b_late = b.text(399).unwrap();
        let a_mid = a.text(120).unwrap();
        let b_mid = b.text(200).unwrap();
        assert_eq!(sessions_created() - before, 2);
        assert!(Arc::ptr_eq(&a.text(239).unwrap(), &a_late));
        assert!(Arc::ptr_eq(&b.text(399).unwrap(), &b_late));
        assert!(Arc::ptr_eq(&a.text(120).unwrap(), &a_mid));
        assert!(Arc::ptr_eq(&b.text(200).unwrap(), &b_mid));
        assert_eq!(sessions_created() - before, 2);

        let span = a_late.resolve((0, 0), (0, 1)).unwrap();
        let a_quads = a_late.quads(span, true);
        let b_quads = b_late.quads(span, true);
        assert_ne!(a_quads, b_quads);
        assert_eq!(a.locate(239, a_late.reference(span)).unwrap(), a_quads);
        assert_eq!(b.locate(399, b_late.reference(span)).unwrap(), b_quads);
        assert!(Arc::ptr_eq(&a.text(239).unwrap(), &a_late));
        assert!(Arc::ptr_eq(&b.text(399).unwrap(), &b_late));
        assert_eq!(sessions_created() - before, 2);
    });
}

#[test]
fn invalid_page_does_not_poison_a_reused_session() {
    let (_dir, source) = many_page_source(80, false);
    let bytes = source.read().unwrap();
    let session = Session::new(&bytes).unwrap();
    let late = session.page(79).unwrap();
    assert!(session.page(80).is_err());
    assert!(session.page(usize::MAX).is_err());
    assert_eq!(session.page(79).unwrap(), late);
    assert!(has_chapter(&late, 80));
}

#[test]
fn text_cache_evicts_oldest_pages_beyond_the_page_limit() {
    const COUNT: usize = 20;
    let (_dir, source) = many_page_source(COUNT, false);
    autoreleasepool(|_| {
        let before = sessions_created();
        let book = Book::open(&source).unwrap();
        let pages = (0..17)
            .map(|index| book.text(index).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(sessions_created() - before, 1);
        assert!(pages.iter().all(|page| page.glyph_count() > 0));

        // Capacity is 16 pages, so the oldest page was evicted and re-extracts
        // in the same session while the newest page stays cached.
        let again = book.text(0).unwrap();
        assert!(!Arc::ptr_eq(&pages[0], &again));
        assert!(Arc::ptr_eq(&book.text(16).unwrap(), &pages[16]));

        // Accessing page 16 refreshed it; page 1 is now the eviction victim.
        let second = book.text(1).unwrap();
        assert!(!Arc::ptr_eq(&pages[1], &second));
        assert!(Arc::ptr_eq(&book.text(16).unwrap(), &pages[16]));
        assert_eq!(sessions_created() - before, 1);
    });
}

#[test]
fn oversized_page_is_not_cached_or_allowed_to_exceed_the_glyph_budget() {
    const COUNT: usize = 20;
    const OVERSIZED: usize = 16;
    let (_dir, source) = write_source(dense_fixture(COUNT, Some(OVERSIZED), None));
    autoreleasepool(|_| {
        let before = sessions_created();
        let book = Book::open(&source).unwrap();
        let cached = (0..OVERSIZED)
            .map(|index| book.text(index).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(sessions_created() - before, 1);

        let oversized = book.text(OVERSIZED).unwrap();
        assert!(oversized.glyph_count() > 100_000);
        // Skipping the oversized page must leave all sixteen cached pages
        // intact instead of evicting them to satisfy the glyph budget.
        for (index, page) in cached.iter().enumerate() {
            assert!(
                Arc::ptr_eq(&book.text(index).unwrap(), page),
                "page {index}"
            );
        }

        // The oversized page is returned correctly but not cached.
        let oversized_again = book.text(OVERSIZED).unwrap();
        assert!(!Arc::ptr_eq(&oversized, &oversized_again));
        assert_eq!(oversized.glyph_count(), oversized_again.glyph_count());

        // Normal LRU insertion still evicts only the oldest ordinary page.
        assert!(book.text(17).unwrap().glyph_count() > 0);
        assert!(!Arc::ptr_eq(&book.text(0).unwrap(), &cached[0]));
        assert!(Arc::ptr_eq(&book.text(15).unwrap(), &cached[15]));
        assert_eq!(sessions_created() - before, 1);
    });
}

#[test]
fn session_recycles_documents_after_bounded_distinct_pages() {
    const COUNT: usize = 150;
    const LIMIT: usize = 64; // Keep in sync with obimDocumentPageLimit in extract.js.
    let (_dir, source) = many_page_source(COUNT, false);
    let bytes = source.read().unwrap();
    autoreleasepool(|_| {
        let before = sessions_created();
        let session = Session::new(&bytes).unwrap();
        assert_eq!(sessions_created() - before, 1);
        assert_eq!(session.documents_opened().unwrap(), 0);
        let mut saved = Vec::new();
        for index in 0..LIMIT {
            let raw = session.page(index).unwrap();
            assert!(has_chapter(&raw, index + 1), "page {index}");
            assert_eq!(session.documents_opened().unwrap(), 1, "page {index}");
            if index == 0 {
                assert_eq!(session.page(0).unwrap(), raw);
                assert_eq!(session.documents_opened().unwrap(), 1);
            }
            if index == 0 || index == LIMIT - 1 {
                saved.push((index, raw));
            }
        }
        // The 64th distinct page recycled the document after extraction.
        assert_eq!(session.documents_opened().unwrap(), 1);
        let raw = session.page(LIMIT).unwrap();
        assert!(has_chapter(&raw, LIMIT + 1));
        assert_eq!(session.documents_opened().unwrap(), 2);
        assert_eq!(session.page(LIMIT).unwrap(), raw);
        assert_eq!(session.documents_opened().unwrap(), 2);
        saved.push((LIMIT, raw));

        for index in LIMIT + 1..2 * LIMIT {
            let raw = session.page(index).unwrap();
            assert!(has_chapter(&raw, index + 1), "page {index}");
            assert_eq!(session.documents_opened().unwrap(), 2, "page {index}");
            if index == 2 * LIMIT - 1 {
                saved.push((index, raw));
            }
        }
        let raw = session.page(2 * LIMIT).unwrap();
        assert!(has_chapter(&raw, 2 * LIMIT + 1));
        assert_eq!(session.documents_opened().unwrap(), 3);
        saved.push((2 * LIMIT, raw));
        assert_eq!(sessions_created() - before, 1);

        // Recycled documents still match fresh one-shot extraction exactly.
        for (index, raw) in &saved {
            let fresh = Session::new(&bytes).unwrap();
            assert_eq!(*raw, fresh.page(*index).unwrap(), "page {index}");
        }
        assert_eq!(sessions_created() - before, 1 + saved.len());
    });
}

#[test]
fn book_reuses_and_recycles_documents_across_distinct_pages() {
    const COUNT: usize = 80;
    let (_dir, source) = many_page_source(COUNT, false);
    autoreleasepool(|_| {
        let before = sessions_created();
        let book = Book::open(&source).unwrap();
        let first = book.text(0).unwrap();
        assert_eq!(book.documents_opened().unwrap(), 1);
        for index in 1..70 {
            assert!(book.text(index).unwrap().glyph_count() > 0, "page {index}");
        }
        assert_eq!(book.documents_opened().unwrap(), 2);
        assert_eq!(sessions_created() - before, 1);

        let cached = book.text(69).unwrap();
        assert!(Arc::ptr_eq(&book.text(69).unwrap(), &cached));
        assert!(!Arc::ptr_eq(&book.text(0).unwrap(), &first));
        assert_eq!(sessions_created() - before, 1);
    });
}

#[test]
fn releasing_text_session_accounts_for_snapshot_and_reopens_on_miss() {
    const COUNT: usize = 40;
    let (_dir, source) = many_page_source(COUNT, false);
    let bytes = source.read().unwrap();
    autoreleasepool(|_| {
        let before = sessions_created();
        let book = Book::open(&source).unwrap();
        assert_eq!(book.text_snapshot_bytes(), 0);
        let first = book.text(0).unwrap();
        assert_eq!(book.text_snapshot_bytes(), bytes.len() as u64);
        assert_eq!(book.documents_opened().unwrap(), 1);

        assert_eq!(book.release_text_session(), bytes.len() as u64);
        assert_eq!(book.text_snapshot_bytes(), 0);
        assert_eq!(book.documents_opened().unwrap(), 0);
        assert_eq!(book.release_text_session(), 0);

        // Releasing the JS snapshot keeps cached pages and reopens lazily on
        // the next uncached page request.
        assert!(Arc::ptr_eq(&book.text(0).unwrap(), &first));
        assert_eq!(book.text_snapshot_bytes(), 0);
        let late = book.text(COUNT - 1).unwrap();
        assert!(late.glyph_count() > 0);
        assert_eq!(book.text_snapshot_bytes(), bytes.len() as u64);
        assert_eq!(sessions_created() - before, 2);
        assert_eq!(book.documents_opened().unwrap(), 1);
        assert_eq!(book.release_text_session(), bytes.len() as u64);
        assert_eq!(book.text_snapshot_bytes(), 0);
    });
}

#[test]
fn extraction_limit_failure_does_not_poison_session_or_book() {
    const COUNT: usize = 6;
    const LIMITED: usize = 3;
    let (_dir, source) = write_source(dense_fixture(COUNT, None, Some(LIMITED)));
    let bytes = source.read().unwrap();
    autoreleasepool(|_| {
        let before = sessions_created();
        let book = Book::open(&source).unwrap();
        let first = book.text(0).unwrap();
        let last = book.text(COUNT - 1).unwrap();
        assert_eq!(sessions_created() - before, 1);

        assert!(book.text(LIMITED).is_err());
        assert!(Arc::ptr_eq(&book.text(0).unwrap(), &first));
        assert!(Arc::ptr_eq(&book.text(COUNT - 1).unwrap(), &last));
        let middle = book.text(2).unwrap();
        assert!(middle.glyph_count() > 0);
        let span = middle.resolve((0, 0), (0, 1)).unwrap();
        assert!(book.locate(2, middle.reference(span)).is_ok());

        // Retrying the failing page keeps failing without poisoning later pages.
        assert!(book.text(LIMITED).is_err());
        assert!(book.text(1).is_ok());
        assert_eq!(sessions_created() - before, 1);

        let session = Session::new(&bytes).unwrap();
        let early = session.page(0).unwrap();
        assert!(session.page(LIMITED).is_err());
        assert_eq!(session.page(0).unwrap(), early);
        let late = session.page(COUNT - 1).unwrap();
        assert!(has_chapter(&late, COUNT));
        let fresh = Session::new(&bytes).unwrap();
        assert_eq!(late, fresh.page(COUNT - 1).unwrap());
    });
}
