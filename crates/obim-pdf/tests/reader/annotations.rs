use super::*;
use chrono::{DateTime, Utc};
use obim_pdf::annotations::{COLORS, Edit, Identity};

pub(super) fn time() -> DateTime<Utc> {
    DateTime::from_timestamp(1_704_067_200, 0).unwrap()
}

pub(super) fn create() -> Edit {
    Edit {
        page: 0,
        target: None,
        quads: Some(vec![Quad(A)]),
        color: Some(1),
        comment: Some("First 📝\nMore".into()),
    }
}

fn comment(id: Identity) -> Edit {
    Edit {
        page: 0,
        target: Some(id),
        quads: None,
        color: None,
        comment: Some("Revised π".into()),
    }
}

fn mark(flags: i64) -> lopdf::Dictionary {
    dictionary! {"Type"=>"Annot", "Subtype"=>"Highlight", "F"=>flags, "QuadPoints"=>Object::Array(A.into_iter().map(Object::from).collect())}
}

#[test]
fn edits_append_to_the_exact_snapshot_and_keep_both_reference_types() {
    let source = pdf(|pdf, page| {
        let link = pdf.add_object(dictionary! {
            "Type"=>"Annot","Subtype"=>"Link","Rect"=>vec![10.into(),10.into(),20.into(),20.into()],
        });
        pdf.get_dictionary_mut(page)
            .unwrap()
            .set("Annots", vec![Object::Reference(link)]);
    });
    let original = open(source.clone());
    let text = original.text(0).unwrap();
    let quote = original
        .quote_focus(0, &text, text.span(0, 0).unwrap())
        .unwrap();
    let boxes = original.locate(0, quote.clone()).unwrap();
    let (bytes, id) = original.prepare_edit(&create(), time()).unwrap();
    assert_eq!(id.slot, 1);
    assert!(bytes.starts_with(&source));
    assert_eq!(original.backend().bytes(), source);
    assert!(original.summaries().unwrap().is_empty());
    let annotation = PdfFocus::Annotation(id.reference().unwrap());
    let saved = open(bytes);
    assert_eq!(saved.locate(0, quote.clone()).unwrap(), boxes);
    assert_eq!(saved.locate(0, annotation.clone()).unwrap(), boxes);
    assert_eq!(saved.summaries().unwrap()[0].title, "First 📝");
    let stored = saved.highlight(0, id).unwrap();
    assert_eq!(stored.color, 1);
    assert_eq!(stored.comment, "First 📝\nMore");

    let (next, same) = saved.prepare_edit(&comment(id), time()).unwrap();
    assert_eq!(id, same);
    assert!(next.starts_with(saved.backend().bytes()));
    let updated = open(next);
    let after = updated.highlight(0, id).unwrap();
    assert_eq!(after.color, stored.color);
    assert_eq!(after.quads, stored.quads);
    assert_eq!(after.comment, "Revised π");
    assert_eq!(updated.locate(0, quote.clone()).unwrap(), boxes);
    assert_eq!(updated.locate(0, annotation).unwrap(), boxes);
    let before = Pdf::load_mem(saved.backend().bytes()).unwrap();
    let after = Pdf::load_mem(updated.backend().bytes()).unwrap();
    let dict = after.get_dictionary(id.object.unwrap()).unwrap();
    assert_eq!(
        dict.get(b"M").unwrap().as_str().unwrap(),
        b"D:20240101000000Z"
    );
    assert_eq!(
        dict.get(b"AP").unwrap(),
        before
            .get_dictionary(id.object.unwrap())
            .unwrap()
            .get(b"AP")
            .unwrap()
    );
    let page = after.page_iter().next().unwrap();
    let entries = after
        .get_dictionary(page)
        .unwrap()
        .get(b"Annots")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        after
            .dereference(&entries[0])
            .unwrap()
            .1
            .as_dict()
            .unwrap()
            .get(b"Subtype")
            .unwrap()
            .as_name()
            .unwrap(),
        b"Link"
    );

    let changed = open(pdf(|pdf, page| {
        pdf.get_dictionary_mut(page).unwrap().set("Rotate", 180)
    }));
    assert!(changed.locate(0, quote).is_err());
}

#[test]
fn editing_rejects_repaired_files_signed_documents_and_ambiguous_or_locked_objects() {
    let mut broken = pdf(|_, _| {});
    let xref = broken.windows(9).rposition(|w| w == b"startxref").unwrap();
    broken.truncate(xref);
    broken.extend_from_slice(b"startxref\n0\n%%EOF\n");
    assert!(open(broken).prepare_edit(&create(), time()).is_err());
    let signed = pdf(|pdf, page| {
        pdf.get_dictionary_mut(page).unwrap().set(
            "PieceInfo",
            dictionary! {"Item"=>dictionary!{"Type"=>"Sig"}},
        );
    });
    assert!(open(signed).prepare_edit(&create(), time()).is_err());
    for (flags, repeat) in [(128, 1), (4, 2)] {
        let file = pdf(|pdf, page| {
            let obj = pdf.add_object(mark(flags));
            pdf.get_dictionary_mut(page)
                .unwrap()
                .set("Annots", vec![Object::Reference(obj); repeat]);
        });
        let doc = open(file);
        let id = doc.summaries().unwrap()[0].id;
        assert!(doc.prepare_edit(&comment(id), time()).is_err());
        if repeat > 1 {
            assert!(
                doc.locate(0, PdfFocus::Annotation(id.reference().unwrap()))
                    .is_err()
            );
        }
    }
}

#[test]
fn direct_highlights_acquire_an_object_reference_only_when_edited() {
    let doc = open(pdf(|pdf, page| {
        pdf.get_dictionary_mut(page).unwrap().set(
            "Annots",
            vec![Object::Dictionary(mark(4)), Object::Dictionary(mark(4))],
        );
    }));
    let rows = doc.summaries().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.id.reference().is_none()));
    let (output, id) = doc.prepare_edit(&comment(rows[1].id), time()).unwrap();
    let updated = open(output);
    assert_eq!(id.slot, 1);
    assert!(id.reference().is_some());
    assert_eq!(updated.summaries().unwrap()[0].id, rows[0].id);
    assert!(updated.prepare_edit(&comment(rows[1].id), time()).is_err());
    assert_eq!(updated.highlight(0, id).unwrap().comment, "Revised π");
}

#[test]
fn invalid_edits_do_not_mutate_the_open_book() {
    let doc = Document::new(Memory::default()).unwrap();
    let before = doc.backend().bytes.clone();
    for edit in [
        Edit {
            page: usize::MAX,
            ..create()
        },
        Edit {
            color: Some(COLORS.len()),
            ..create()
        },
        Edit {
            quads: None,
            ..create()
        },
        Edit {
            quads: Some(vec![Quad([f32::NAN; 8])]),
            ..create()
        },
        Edit {
            quads: Some(vec![Quad(A); obim_pdf::MAX_QUADS + 1]),
            ..create()
        },
        Edit {
            comment: Some("😀".repeat(50_001)),
            ..create()
        },
        Edit {
            quads: Some(vec![Quad(A).map(|x, y| (x + 900., y))]),
            ..create()
        },
        comment(Identity {
            slot: 0,
            object: Some((13, 1)),
        }),
    ] {
        assert!(doc.prepare_edit(&edit, time()).is_err());
    }
    assert!(doc.highlights(1).is_err());
    assert_eq!(doc.backend().bytes, before);
    assert!(doc.summaries().unwrap().is_empty());
}

#[test]
fn a_link_requires_one_unambiguous_object_on_the_selected_page() {
    let a = Identity {
        slot: 0,
        object: Some((9, 2)),
    };
    let b = Identity { slot: 1, ..a };
    let direct = Identity {
        slot: 2,
        object: None,
    };
    assert_eq!(a.unique_reference([a, direct]).as_deref(), Some("9R2"));
    assert!(a.unique_reference([b]).is_none());
    assert!(a.unique_reference([a, b]).is_none());
    assert!(direct.unique_reference([direct]).is_none());
}
