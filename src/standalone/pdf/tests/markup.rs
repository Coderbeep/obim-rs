use super::super::{
    annotations::{Edit, Identity},
    geometry::Quad,
};
use super::*;
use lopdf::{Document as Pdf, Object, dictionary};
use obim_native_editor::markdown::PdfFocus;

fn create(book: &Book, index: usize) -> Edit {
    let text = book.text(index).unwrap();
    let marks = book
        .find(index, &engine::query("three bright stars").unwrap(), 1)
        .unwrap();
    let region = Quad::from_rect(marks[0].rects[0]);
    let span = text.covered(&[region]).unwrap();
    Edit {
        page: index,
        target: None,
        quads: Some(text.quads(span, false)),
        color: Some(1),
        comment: Some("Find tonight 🌌\nÉtoiles • 星空".into()),
    }
}

fn change(page: usize, id: Identity) -> Edit {
    Edit {
        page,
        target: Some(id),
        quads: None,
        color: Some(3),
        comment: None,
    }
}

fn rewrite(source: Source, change: impl FnOnce(&mut Pdf)) -> Source {
    let mut doc = Pdf::load(&source.path).unwrap();
    change(&mut doc);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    fs::write(&source.path, out).unwrap();
    source.refresh().unwrap()
}

#[test]
fn markup_incremental_revisions_keep_highlight_links_and_unrelated_content() {
    autoreleasepool(|_| {
        let (_dir, source) = fixture_file(true);
        let book = Book::open(&source).unwrap();
        let initial = source.read().unwrap();
        let edit = create(&book, 1);
        let color = edit.color.unwrap();
        let comment = edit.comment.clone().unwrap();
        let (one, id) = book.save(&source, edit).unwrap();
        assert_ne!(one.stamp, source.stamp);
        let after = one.read().unwrap();
        assert!(after.starts_with(&initial));
        assert!(book.save(&source, create(&book, 1)).is_err());
        assert_eq!(one.read().unwrap(), after);
        let focus = PdfFocus::Annotation(id.reference().unwrap());
        let next = Book::open(&one).unwrap();
        assert!(next.locate(0, focus.clone()).is_err());
        let linked = next.locate(1, focus.clone()).unwrap();
        let image = next.render(1, 600).unwrap();
        let mark = &image.highlights[0];
        assert_eq!(mark.color, color);
        assert_eq!(mark.comment, comment);
        assert_eq!(mark.quads, linked);
        assert_ne!(book.render(1, 600).unwrap().pixels, image.pixels);
        let (two, updated) = next.save(&one, change(1, id)).unwrap();
        assert_eq!(updated, id);
        assert!(two.read().unwrap().starts_with(&after));
        let next = Book::open(&two).unwrap();
        let image = next.render(1, 600).unwrap();
        assert_eq!(image.highlights[0].color, 3);
        assert_eq!(image.highlights[0].comment, comment);
        assert_eq!(next.locate(1, focus.clone()).unwrap(), linked);
        let text = next.text(1).unwrap();
        let span = text.covered(&linked).unwrap();
        let resized = text::Span {
            last: span.last - 4,
            ..span
        };
        let edit = Edit {
            quads: Some(text.quads(resized, false)),
            color: None,
            ..change(1, id)
        };
        let (three, same) = next.save(&two, edit).unwrap();
        assert_eq!(same, id);
        let next = Book::open(&three).unwrap();
        assert_eq!(
            next.locate(1, focus.clone()).unwrap(),
            text.quads(resized, true)
        );
        let mark = next.render(1, 600).unwrap().highlights.remove(0);
        assert_eq!(mark.color, 3);
        assert_eq!(mark.comment, comment);
        let appearance = |s: &Source| {
            Pdf::load(&s.path)
                .unwrap()
                .get_dictionary(id.object.unwrap())
                .unwrap()
                .get(b"AP")
                .unwrap()
                .clone()
        };
        let (four, _) = next
            .save(
                &three,
                Edit {
                    comment: Some(String::new()),
                    color: None,
                    ..change(1, id)
                },
            )
            .unwrap();
        assert_eq!(appearance(&three), appearance(&four));
        let result = Book::open(&four).unwrap();
        assert_eq!(result.render(1, 600).unwrap().highlights[0].comment, "");
        assert_eq!(result.render(0, 600).unwrap().links.len(), 2);
        assert_eq!(result.describe(0).unwrap().outline.len(), 2);
        assert_eq!(
            result.select(Select::Page(1)).unwrap().text,
            book.select(Select::Page(1)).unwrap().text
        );
    });
}

fn imported() -> lopdf::Dictionary {
    dictionary! {"Type"=>"Annot","Subtype"=>"Highlight","F"=>4,"C"=>vec![Object::from(0.7)],
    "CA"=>0.6_f32,"Rect"=>vec![46.into(),543.into(),147.into(),556.into()],
    "QuadPoints"=>vec![46.into(),556.into(),147.into(),556.into(),147.into(),543.into(),46.into(),543.into()],
    "Contents"=>Object::string_literal("An imported note"),"T"=>Object::string_literal("A. Reader")}
}

#[test]
fn markup_promotes_only_an_edited_direct_dictionary_and_preserves_flags_and_color() {
    autoreleasepool(|_| {
        let (_dir, source) = fixture_file(false);
        let source = rewrite(source, |doc| {
            let list = doc.add_object(vec![
                Object::Dictionary(imported()),
                Object::Dictionary(imported()),
            ]);
            doc.get_dictionary_mut((12, 0)).unwrap().set("Annots", list);
        });
        let before = source.read().unwrap();
        let book = Book::open(&source).unwrap();
        let image = book.render(1, 500).unwrap();
        assert_eq!(image.highlights.len(), 2);
        let direct = image.highlights[1].id;
        assert!(direct.reference().is_none());
        assert_eq!(source.read().unwrap(), before);
        let edit = Edit {
            color: None,
            quads: create(&book, 1).quads,
            ..change(1, direct)
        };
        let (after, id) = book.save(&source, edit).unwrap();
        assert_eq!(id.slot, 1);
        let doc = Pdf::load(&after.path).unwrap();
        let annotation = doc.get_dictionary(id.object.unwrap()).unwrap();
        for key in ["F", "C", "CA", "Contents", "T"] {
            assert_eq!(
                annotation.get(key.as_bytes()).unwrap(),
                imported().get(key.as_bytes()).unwrap()
            );
        }
        let visible = Book::open(&after)
            .unwrap()
            .render(1, 500)
            .unwrap()
            .highlights;
        assert_eq!(visible.len(), 2);
        assert!(visible[0].id.object.is_none());
        assert_eq!(visible[1].id, id);
    });
}

#[test]
fn markup_refuses_nested_signatures_hidden_ambiguous_stale_and_readonly_documents() {
    autoreleasepool(|_| {
        for which in 0..5 {
            let (_dir, source) = fixture_file(false);
            let source = rewrite(source, |doc| {
                let mut h = imported();
                if which == 0 {
                    h.set("F", 32);
                }
                if which == 1 {
                    h.set("F", 128);
                }
                if which == 2 {
                    h.set(
                        "Nested",
                        vec![Object::Dictionary(
                            dictionary! {"FT"=>"Sig","V"=>Object::Null},
                        )],
                    );
                }
                let object = doc.add_object(h);
                let mut list = vec![Object::Reference(object)];
                if which == 3 {
                    list.push(Object::Reference(object));
                }
                doc.get_dictionary_mut((12, 0)).unwrap().set("Annots", list);
            });
            if which == 4 {
                let mut p = fs::metadata(&source.path).unwrap().permissions();
                p.set_readonly(true);
                fs::set_permissions(&source.path, p).unwrap();
            }
            let source = source.refresh().unwrap();
            let before = source.read().unwrap();
            let book = Book::open(&source).unwrap();
            let doc = Pdf::load(&source.path).unwrap();
            let raw = &doc
                .get_dictionary((12, 0))
                .unwrap()
                .get(b"Annots")
                .unwrap()
                .as_array()
                .unwrap()[0];
            let id = Identity {
                object: Some(raw.as_reference().unwrap()),
                slot: 0,
            };
            if which == 0 || which == 3 {
                assert!(
                    book.locate(1, PdfFocus::Annotation(id.reference().unwrap()))
                        .is_err()
                );
            }
            let err = book.save(&source, change(1, id)).unwrap_err();
            if which == 2 {
                assert!(err.to_string().contains("signed"), "{err}");
            }
            assert_eq!(before, source.read().unwrap(), "{which}");
        }
    });
}

#[test]
fn markup_refuses_invalid_geometry_comments_and_replaced_parent() {
    autoreleasepool(|_| {
        let (dir, source) = fixture_file(false);
        let book = Book::open(&source).unwrap();
        let original = source.read().unwrap();
        let mut bad = create(&book, 0);
        bad.quads.as_mut().unwrap()[0].0[0] = f32::NAN;
        assert!(book.save(&source, bad).is_err());
        assert!(
            book.save(
                &source,
                Edit {
                    comment: Some("🌟".repeat(50_001)),
                    ..create(&book, 0)
                }
            )
            .is_err()
        );
        assert!(
            book.save(
                &source,
                Edit {
                    color: Some(5),
                    ..create(&book, 0)
                }
            )
            .is_err()
        );
        assert_eq!(source.read().unwrap(), original);
        let alt = tempfile::tempdir().unwrap();
        let old = alt.path().join("old");
        fs::rename(dir.path(), &old).unwrap();
        fs::create_dir(dir.path()).unwrap();
        fs::write(&source.path, &original).unwrap();
        assert!(book.save(&source, create(&book, 0)).is_err());
        assert_eq!(fs::read(&source.path).unwrap(), original);
        assert_eq!(fs::read(old.join("Guide.PDF")).unwrap(), original);
    });
}

/// Optional, with the Obim checkout's own installed test dependencies.
/// Neither implementation has write access to the other's fixture path.
#[test]
fn markup_interoperates_with_obim_service_and_pdfjs() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let Some(root) = std::env::var_os("OBIM_PDF_REFERENCE_ROOT") else {
        return;
    };
    autoreleasepool(|_| {
        for canopy in [true, false] {
            let (_dir, mut source) = fixture_file(false);
            if canopy {
                let path =
                    Path::new(&root).join("work/pdf-references/example/Papers/Canopy study.pdf");
                fs::copy(path, &source.path).unwrap();
                source = source.refresh().unwrap();
            }
            let book = Book::open(&source).unwrap();
            let index = usize::from(canopy);
            let mut edit = if canopy {
                let h = book.render(1, 640).unwrap().highlights.remove(0);
                assert_eq!(h.id.reference().as_deref(), Some("13R"));
                change(1, h.id)
            } else {
                create(&book, 0)
            };
            edit.color = Some(3);
            edit.comment = Some("Native → Obim 🟣".into());
            let (mut current, id) = book.save(&source, edit).unwrap();
            let name = id.reference().unwrap();
            let mut node = Command::new("node")
                .arg("scripts/check-pdf-compat.mjs")
                .arg(&root)
                .arg(&name)
                .arg((index + 1).to_string())
                .arg("1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            node.stdin
                .take()
                .unwrap()
                .write_all(&current.read().unwrap())
                .unwrap();
            let result = node.wait_with_output().unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(
                result.stdout.starts_with(b"%PDF-"),
                "{}",
                String::from_utf8_lossy(&result.stdout[..80.min(result.stdout.len())])
            );
            fs::write(&current.path, result.stdout).unwrap();
            current = current.refresh().unwrap();
            let from_obim = Book::open(&current).unwrap();
            let mark = from_obim.render(index, 640).unwrap().highlights.remove(0);
            assert_eq!(mark.id.reference(), Some(name.clone()));
            assert_eq!(mark.comment, "Obim → Native 🍃");
            assert_eq!(mark.color, 1);
            let focus = PdfFocus::Annotation(name);
            assert_eq!(from_obim.locate(index, focus.clone()).unwrap(), mark.quads);
            // Obim uses compressed object and xref streams. Change its
            // revision again, keeping both IDs and the other author's note.
            let (again, after) = from_obim.save(&current, change(index, mark.id)).unwrap();
            assert_eq!(after, mark.id);
            assert_eq!(
                Book::open(&again).unwrap().locate(index, focus).unwrap(),
                mark.quads
            );
        }
    });
}

#[test]
fn markup_refuses_an_encrypted_pdf_that_can_be_read_without_a_prompt() {
    autoreleasepool(|_| {
        let (_dir, source) = fixture_file(false);
        let source = rewrite(source, |doc| {
            fixture::protect(doc, "");
        });
        let bytes = source.read().unwrap();
        let book = Book::open(&source).unwrap();
        assert!(!book.describe(0).unwrap().editable);
        let edit = Edit {
            page: 0,
            target: None,
            color: Some(0),
            comment: None,
            quads: Some(vec![Quad([20., 80., 90., 80., 20., 70., 90., 70.])]),
        };
        let error = book.save(&source, edit).unwrap_err();
        assert!(error.to_string().contains("encrypted"));
        assert_eq!(source.read().unwrap(), bytes);
    });
}

#[test]
fn markup_preserves_nonzero_generation_and_rejects_repaired_cross_references() {
    autoreleasepool(|_| {
        let (_dir, source) = fixture_file(false);
        let object = (88, 2);
        let source = rewrite(source, |doc| {
            doc.max_id = 88;
            doc.set_object(object, imported());
            doc.get_dictionary_mut((12, 0))
                .unwrap()
                .set("Annots", vec![Object::Reference(object)]);
        });
        let book = Book::open(&source).unwrap();
        let focus = PdfFocus::Annotation("88R2".into());
        let marks = book.locate(1, focus.clone()).unwrap();
        let id = Identity {
            object: Some(object),
            slot: 0,
        };
        let (after, saved) = book.save(&source, change(1, id)).unwrap();
        assert_eq!(after.parent, source.parent);
        assert_eq!(saved, id);
        assert_eq!(Book::open(&after).unwrap().locate(1, focus).unwrap(), marks);
        let mut bytes = after.read().unwrap();
        let xref = bytes.windows(9).rposition(|w| w == b"startxref").unwrap();
        bytes.truncate(xref);
        bytes.extend_from_slice(b"startxref\n0\n%%EOF\n");
        let p = geometry::Projection {
            matrix: [1., 0., 0., 1., 0., 0.],
            size: Size {
                width: 510.,
                height: 680.,
            },
        };
        assert!(change(1, id).apply(&bytes, 4, p).is_err());
    });
}

#[test]
fn markup_rechecks_path_after_staging_and_rejects_multiple_hard_links() {
    let (dir, source) = fixture_file(false);
    let name = source.path.file_name().unwrap();
    let folder = crate::standalone::explorer::Folder::open(source.path.parent().unwrap()).unwrap();
    let before = source.read().unwrap();
    let candidate = [&before[..], b"\n%Revision\n"].concat();
    let replacement = fixture::document("Changed elsewhere", 4, false);
    let publish = folder.publish_pdf(name, source.stamp, &before, &candidate, || {
        // Simulate an in-place external write just before exchange.
        fs::write(&source.path, &replacement)
    });
    assert!(publish.is_err());
    assert_eq!(fs::read(&source.path).unwrap(), replacement);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    let other = dir.path().join("Other.pdf");
    fs::hard_link(&source.path, &other).unwrap();
    let source = source.refresh().unwrap();
    let revised = [&replacement[..], b"\n%Revision\n"].concat();
    assert!(source.replace(&replacement, &revised).is_err());
    assert_eq!(fs::read(&source.path).unwrap(), replacement);
    assert_eq!(fs::read(other).unwrap(), replacement);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn quote_survives_incremental_marks_but_rejects_replaced_paper_and_mistyped_coordinates() {
    autoreleasepool(|_| {
        let (_dir, source) = fixture_file(true);
        let book = Book::open(&source).unwrap();
        let text = book.text(1).unwrap();
        let marks = book
            .find(1, &engine::query("three bright stars").unwrap(), 1)
            .unwrap();
        let span = text.covered(&[Quad::from_rect(marks[0].rects[0])]).unwrap();
        assert_eq!(text.quote_text(span).as_deref(), Some("three bright stars"));
        let focus = book.quote_focus(1, &text, span).unwrap();
        let quads = text.quads(span, true);
        assert_eq!(book.locate(1, focus.clone()).unwrap(), quads);
        let mut wrong = focus.clone();
        let PdfFocus::Quote { start, .. } = &mut wrong else {
            unreachable!()
        };
        start.1 += 1;
        assert!(book.locate(1, wrong).is_err());
        assert!(book.locate(2, focus.clone()).is_err());
        let (one, id) = book.save(&source, create(&book, 1)).unwrap();
        let marked = Book::open(&one).unwrap();
        assert_eq!(marked.locate(1, focus.clone()).unwrap(), quads);
        let (two, _) = marked.save(&one, change(1, id)).unwrap();
        let recolored = Book::open(&two).unwrap();
        assert_eq!(recolored.locate(1, focus.clone()).unwrap(), quads);
        let correction = rewrite(two, |doc| {
            let stamp = doc.add_object(dictionary! {
                "Type" => "Annot", "Subtype" => "Stamp",
                "Rect" => vec![40.into(), 80.into(), 200.into(), 114.into()],
                "Contents" => Object::string_literal("Correction: withdraw result")
            });
            let page = doc.get_dictionary_mut((10, 0)).unwrap();
            page.get_mut(b"Annots")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(stamp.into());
        });
        let corrected = Book::open(&correction).unwrap();
        assert!(corrected.locate(1, focus.clone()).is_err());
        assert_eq!(corrected.locate(1, text.reference(span)).unwrap(), quads);
        // Page 2 has *identical* words and positions, but the study changed on page 1.
        let other = Book::from_bytes(fixture::document("A cloudy night", 4, true), None).unwrap();
        assert_eq!(other.locate(1, text.reference(span)).unwrap(), quads);
        assert!(
            other
                .locate(1, focus)
                .unwrap_err()
                .to_string()
                .contains("not verified")
        );
    });
}
