//! Native PDF.js session. The shared reader owns the decoded text pages.
mod bridge;
pub(super) use bridge::Session;
#[cfg(test)]
pub(super) use bridge::sessions_created;
pub(super) use obim_pdf::text::{Span, TextPage};

#[cfg(test)]
mod tests {
    use super::super::{engine::Book, fixture};
    use super::bridge;
    use lopdf::{Document, Stream, dictionary};
    use obim_pdf::{PdfFocus, text::Item};

    #[test]
    fn text_run_indexes_keep_marked_content_ligatures_supplementary_characters_and_bidi() {
        let bytes = fixture::document("Unicode", 1, false);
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
        doc.get_dictionary_mut((3, 0))
            .unwrap()
            .set("ToUnicode", unicode);
        let content = b"/Span BMC BT /F1 14 Tf 46 615 Td (ABC) Tj 0 -22 Td (DEF) Tj ET EMC";
        doc.set_object((11, 0), Stream::new(dictionary! {}, content.to_vec()));
        doc.compress();
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        let items: Vec<Item> = serde_json::from_str(&bridge::page(&bytes, 0).unwrap()).unwrap();
        let texts = items.iter().map(|(s, _, _)| s.as_str()).collect::<Vec<_>>();
        assert_eq!(texts[0], "😀ffiπ", "{texts:?}");
        assert_eq!(
            items[0]
                .1
                .iter()
                .map(|(a, b, _)| (*a, *b))
                .collect::<Vec<_>>(),
            vec![(0, 2), (2, 5), (5, 6)]
        );
        let (_, rtl, _) = items.iter().find(|(s, _, _)| s == "גבא").unwrap();
        assert_eq!(rtl.len(), 3);
        assert!(rtl[0].2[0] > rtl[2].2[0]);
        let book = Book::from_bytes(bytes, None).unwrap();
        let text = book.text(0).unwrap();
        let range = text.resolve((0, 2), (0, 5)).unwrap();
        assert_eq!(range.first(), range.last());
        assert_eq!(text.quote_text(range).as_deref(), Some("ffi"));
        let region = text.quads(range, true);
        assert_eq!(text.covered(&region), Some(range));
        assert_eq!(
            text.reference(range),
            PdfFocus::Selection {
                start: (0, 2),
                end: (0, 5)
            }
        );
        assert!(text.resolve((0, 0), (0, 7)).is_none());
    }
}
