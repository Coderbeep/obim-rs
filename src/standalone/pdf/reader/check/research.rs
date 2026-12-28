//! A tiny literature review. Real PDFKit selection, Markdown, virtual
//! clipboard and GPUI actions, with no network or personal library.
use super::*;
use obim_native_editor::markdown::{Kind, PdfReference};

const A: &str = "Lab/Report.pdf";
const B: &str = "Field/Report.pdf";
const NOTE_A: &str = "Lab/Report.pdf.notes/Reading notes.md";
const MOVED: &str = "Lab/Index study.pdf";
const MOVED_NOTE: &str = "Lab/Index study.pdf.notes/Reading notes.md";
const DRAFT: &str = "Claim.md";
const HEADER: &str =
    "---\r\nstatus: disputed\r\nreviewer: Jules\r\n---\r\n\r\n# Does the index help?\r\n\r\n";
const CLAIM: &str = "With the index, median lookup time fell by six seconds in the lab but rose by two in the field. The studies disagree on speed. Neither measured retention.";
const LAB: &str = "fell by six";
const FIELD: &str = "rose by two";
const REVISED: &str = "fell by two";

fn paper(effect: &str) -> Vec<u8> {
    use lopdf::{Document, Stream, dictionary};
    let mut doc = Document::load_mem(&fixture::document("Search time", 3, false)).unwrap();
    // Two instances of the same words on the same page. Only the second
    // occurrence is evidence for the claim. No title, authors or DOI in Info.
    let study = if effect == FIELD {
        "FIELD STUDY"
    } else {
        "LAB STUDY"
    };
    doc.get_dictionary_mut((1, 0)).unwrap().remove(b"Outlines");
    doc.get_dictionary_mut((10, 0)).unwrap().remove(b"Annots");
    let cover = format!(
        "
0.09 0.33 0.34 rg BT /F2 10 Tf 48 624 Td (SEARCH BEHAVIOUR     /     {study}) Tj ET
0.52 0.69 0.68 RG 0.7 w 48 608 m 458 608 l S
0.07 0.13 0.23 rg BT /F2 24 Tf 48 566 Td (Search time and the index) Tj ET
0.30 0.32 0.38 rg BT /F1 14 Tf 48 535 Td (How long does it take to find a source?) Tj ET
0.09 0.33 0.34 rg BT /F2 11 Tf 48 470 Td (STUDY DESIGN) Tj ET
0.30 0.32 0.38 rg BT /F1 12 Tf 48 446 Td (A single timed lookup with and without an index.) Tj ET
BT /F1 12 Tf 48 426 Td (See page 2 for results and limitations.) Tj ET
0.52 0.69 0.68 RG 0.7 w 48 72 m 458 72 l S
0.30 0.32 0.38 rg BT /F1 10 Tf 48 48 Td (Synthetic study     /     1) Tj ET
"
    );
    doc.set_object((11, 0), Stream::new(dictionary! {}, cover.into_bytes()));
    let stream = format!("
0.09 0.33 0.34 rg BT /F2 10 Tf 48 624 Td (SEARCH BEHAVIOUR     /     {study}) Tj ET
0.52 0.69 0.68 RG 0.7 w 48 608 m 458 608 l S
0.07 0.13 0.23 rg BT /F2 24 Tf 48 566 Td (Finding a source) Tj ET
0.30 0.32 0.38 rg BT /F1 12 Tf 48 535 Td (Median search time {effect} seconds. This is the abstract.) Tj ET
0.09 0.33 0.34 rg BT /F2 11 Tf 48 479 Td (RESULTS) Tj ET
0.07 0.13 0.23 rg BT /F1 16 Tf 48 447 Td (Median search time) Tj 0 -24 Td ({effect} seconds.) Tj ET
0.30 0.32 0.38 rg BT /F1 12 Tf 48 385 Td (We measured one search per participant.) Tj ET
0.09 0.33 0.34 rg BT /F2 11 Tf 48 325 Td (METHOD) Tj ET
0.30 0.32 0.38 rg BT /F1 12 Tf 48 300 Td (The inter-) Tj 0 -18 Td (vention was brief.) Tj ET
BT /F1 12 Tf 275 300 Td (No follow-up.) Tj 0 -18 Td (One task only.) Tj ET
0.52 0.69 0.68 RG 0.7 w 48 72 m 458 72 l S
0.30 0.32 0.38 rg BT /F1 10 Tf 48 48 Td (Synthetic study     /     2) Tj ET
");
    doc.set_object((13, 0), Stream::new(dictionary! {}, stream.into_bytes()));
    // A scan with no text layer.
    doc.set_object(
        (15, 0),
        Stream::new(dictionary! {}, b"0.3 g 50 450 380 20 re f".to_vec()),
    );
    let mut bytes = vec![];
    doc.save_to(&mut bytes).unwrap();
    bytes
}

fn open(h: &mut Check, file: &str) -> EntityId {
    h.update(|app, w, cx| app.open_another_tab(PathBuf::from(file).into(), true, None, w, cx));
    h.draw();
    settle(h);
    h.update(|app, _, _| {
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new(file)));
        app.editor.entity_id()
    })
}

fn select(h: &mut Check, id: EntityId) {
    h.update(|app, w, cx| app.select_tab(id, true, w, cx));
    h.draw();
    settle(h);
    h.update(|app, _, _| assert_eq!(app.editor.entity_id(), id));
}

fn drag(h: &mut Check, a: (f32, f32), b: (f32, f32)) {
    let point =
        |h: &mut Check, (x, y): (f32, f32)| point_on_page(h, 1, (x - 5.) / 500., (670. - y) / 662.);
    let from = point(h, a);
    let to = point(h, b);
    h.drag(from, to);
    settle(h);
}

fn passage(h: &mut Check, effect: &str) -> Excerpt {
    drag(h, (47., 452.), (210., 428.));
    h.update(|app, _, _| {
        let r = &app.pdf.readers[&app.editor.entity_id()];
        let excerpt = app.pdf_excerpt().unwrap_or_else(|| {
            panic!(
                "no excerpt for {:?}, mapping={}, notice={:?}, error={:?}",
                r.selection.text,
                r.picker.as_ref().is_some_and(|p| p.mapping.is_some()),
                r.passage.notice,
                r.picker.as_ref().and_then(|p| p.error.as_ref())
            )
        });
        assert_eq!(
            excerpt
                .selection
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            format!("Median search time {effect} seconds.")
        );
        assert!(excerpt.quote.lines().all(|l| l.starts_with("> ")));
        assert_eq!(excerpt.page, 2);
        assert!(excerpt.reference.contains("#page=2&selection="));
        assert!(excerpt.reference.contains("&obim-quote="));
        excerpt
    })
}

fn clipboard(h: &mut Check) -> String {
    h.update(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap())
}

fn write(h: &mut Check, text: &str) {
    h.update(|_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
}

fn follow(h: &mut Check, target: &str) {
    h.update(|app, _, cx| {
        app.editor.update(cx, |ed, cx| {
            let doc = ed.markdown_snapshot().unwrap();
            let index = doc
                .spans
                .iter()
                .enumerate()
                .find_map(|(i, s)| {
                    if !matches!(s.kind, Kind::Link { .. }) {
                        return None;
                    }
                    let link = doc.resource_target(i, &[])?;
                    (PdfReference::parse(link.destination)?.path == target).then_some(i)
                })
                .unwrap_or_else(|| panic!("no link to {target} in {}", ed.input.text()));
            assert!(ed.open_markdown_link(&doc, index, cx));
        });
    });
    h.draw();
    settle(h);
}

fn verify(h: &mut Check, target: &str) {
    page(h, 2);
    h.update(|app, _, _| {
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new(target)));
        let r = &app.pdf.readers[&app.editor.entity_id()];
        let (page, quads) = r
            .passage
            .linked
            .as_ref()
            .unwrap_or_else(|| panic!("{:?}", r.passage.notice));
        assert_eq!(*page, 1);
        assert!(r.passage.focus.as_ref().is_some_and(|f| f.is_quote()));
        assert!(quads.len() >= 2 && quads.iter().all(|q| (0.30..0.39).contains(&q.center().1)));
    });
}

fn current(h: &mut Check) -> String {
    h.update(|app, _, cx| app.editor.read(cx).input.text().to_string())
}

fn write_library(dir: &Path, a: &[u8], b: &[u8], claim: &str, note: &str) {
    fs::create_dir_all(dir.join("Lab/Report.pdf.notes")).unwrap();
    fs::create_dir(dir.join("Field")).unwrap();
    fs::write(dir.join(A), a).unwrap();
    fs::write(dir.join(B), b).unwrap();
    fs::write(dir.join(DRAFT), claim).unwrap();
    fs::write(dir.join(NOTE_A), note).unwrap();
}

// Re-enter through Files in a cold session. Nothing is already open and
// the claim is clean, so both visible links exercise Back in the same tab.
fn revisit(output: Option<PathBuf>, root: &Path, claim: &str) {
    use gpui::EntityInputHandler;

    let mut h = Check::new(output, 1100., 820.);
    h.choose(root);
    h.row(DRAFT);
    assert_eq!(current(&mut h), claim);
    let at = claim.find(CLAIM).unwrap() + CLAIM.len();
    h.update(|app, _, cx| app.editor.update(cx, |ed, cx| ed.go_to_offset(at, cx)));
    h.draw();
    for target in [A, B] {
        let label = format!("{}, p. 2", target.strip_suffix(".pdf").unwrap());
        let start = claim.find(&label).unwrap();
        let link = h.update(|app, w, cx| {
            app.editor.update(cx, |ed, cx| {
                assert_eq!(ed.input.range(), at..at);
                let range = ed.input.to_utf16(start..start + label.len()).unwrap();
                ed.bounds_for_range(range, Default::default(), w, cx)
                    .expect("rendered claim citation")
                    .center()
            })
        });
        click_at(&mut h, link);
        settle(&mut h);
        verify(&mut h, target);
        h.key("cmd-alt-left");
        h.advance(160);
        assert_eq!(current(&mut h), claim);
        h.update(|app, w, cx| {
            assert_eq!(app.explorer.current.as_deref(), Some(Path::new(DRAFT)));
            assert!(app.editor.read(cx).has_focus(w));
            assert_eq!(app.editor.read(cx).input.range(), at..at);
        });
    }
    h.capture("pdf-reading-return.png");
    assert_eq!(fs::read_to_string(root.join(DRAFT)).unwrap(), claim);
}

pub(super) fn run(output: Option<PathBuf>, root: &Path) {
    let a = paper(LAB);
    let b = paper(FIELD);
    for (path, data) in [(A, &a), (B, &b)] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fs::write(root.join(DRAFT), HEADER).unwrap();
    fs::write(root.join("Untitled.md"), "A separate note.").unwrap();
    let mut h = Check::new(output.clone(), 1280., 820.);
    h.choose(root);
    let lab = open(&mut h, A);
    action(&mut h, Action::GoTo(1));
    let excerpt = passage(&mut h, LAB);
    let quads = h.update(|app, _, _| {
        let picker = app.pdf.readers[&lab].picker.as_ref().unwrap();
        let (page, span) = picker.mapping.as_ref().unwrap();
        page.quads(*span, false)
    });
    h.capture("pdf-reading-selection.png");
    assert_eq!(excerpt.path, A);
    h.key("cmd-c");
    settle(&mut h);
    assert_eq!(clipboard(&mut h), excerpt.selection);
    write(&mut h, "Leave this on the clipboard");
    AppView::check_pdf_template(&mut h);
    passage(&mut h, LAB);
    h.key("ctrl-cmd-n");
    h.advance(160);
    h.capture("pdf-reading-preview.png");
    h.key("enter");
    h.advance(200);
    let note = root.join(NOTE_A);
    let reading = fs::read_to_string(&note).unwrap();
    assert!(reading.contains(&format!("{}\n\n{}", excerpt.quote, excerpt.reference)));
    assert_eq!(fs::read_dir(note.parent().unwrap()).unwrap().count(), 1);
    assert_eq!(clipboard(&mut h), "Leave this on the clipboard");
    assert_eq!(fs::read(root.join(A)).unwrap(), a);
    let note_id = h.update(|app, w, cx| {
        assert!(app.editor.read(cx).has_focus(w));
        let id = app.editor.entity_id();
        app.place_tab(id, tabs::Placement::Split(1), w, cx);
        id
    });
    h.draw();
    let interpreted = reading
        .replace(
            "What claim does this support or challenge?",
            "Faster lookup in a lab task.",
        )
        .replace(
            "What can’t this passage establish?",
            "One search per participant. No retention data.",
        );
    assert!(interpreted.contains("Faster lookup") && interpreted.contains("No retention data."));
    write(&mut h, &interpreted);
    h.key("cmd-a");
    h.key("cmd-v");
    assert_eq!(current(&mut h), interpreted);
    follow(&mut h, A);
    verify(&mut h, A);
    h.capture("pdf-reading-split.png");
    select(&mut h, note_id);
    h.key("cmd-z");
    assert_eq!(current(&mut h), reading);
    h.key("cmd-shift-z");
    assert_eq!(current(&mut h), interpreted);
    let draft = open(&mut h, DRAFT);
    h.key("cmd-down");
    write(&mut h, &format!("{CLAIM}\n\n"));
    h.key("cmd-v");
    let before = current(&mut h);
    assert!(before.contains(CLAIM));
    select(&mut h, lab);
    action(&mut h, Action::GoTo(1));
    passage(&mut h, LAB);
    h.key("cmd-shift-c");
    settle(&mut h);
    let first = clipboard(&mut h);
    assert_eq!(first, format!("{}\n\n{}", excerpt.quote, excerpt.reference));
    select(&mut h, draft);
    h.key("cmd-v");
    let pasted = current(&mut h);
    assert!(
        pasted.replace("\r\n", "\n").contains(&first),
        "pasted {pasted:?}, expected {first:?}"
    );
    h.key("cmd-z");
    assert_eq!(current(&mut h), before);
    h.key("cmd-shift-z");
    h.key("enter");
    h.key("enter");
    let field = open(&mut h, B);
    action(&mut h, Action::GoTo(1));
    let other = passage(&mut h, FIELD);
    assert_eq!(other.path, B);
    h.key("cmd-shift-c");
    settle(&mut h);
    let second = clipboard(&mut h);
    assert_eq!(second, format!("{}\n\n{}", other.quote, other.reference));
    select(&mut h, draft);
    h.key("cmd-v");
    let combined = current(&mut h);
    for fragment in [CLAIM, &first, &second, "reviewer: Jules"] {
        assert!(
            combined.replace("\r\n", "\n").contains(fragment),
            "{combined:?}"
        );
    }
    // Return to the argument before checking both sources.
    let at = combined.find(CLAIM).unwrap() + CLAIM.len();
    h.update(|app, _, cx| app.editor.update(cx, |ed, cx| ed.go_to_offset(at, cx)));
    h.draw();
    let position = h.update(|app, _, cx| app.editor.read(cx).input.range());
    assert_eq!(position, at..at);
    h.capture("pdf-reading-claim.png");
    for path in [A, B] {
        follow(&mut h, path);
        verify(&mut h, path);
        select(&mut h, draft);
        assert_eq!(current(&mut h), combined);
        h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.range(), position));
    }
    h.update(|app, w, cx| app.new_tab(w, cx));
    h.draw();
    write(&mut h, &first);
    h.key("cmd-v");
    h.key("cmd-up");
    let untitled = h.update(|app, _, _| {
        assert!(app.file.is_untitled_note());
        app.editor.entity_id()
    });
    follow(&mut h, A);
    verify(&mut h, A);
    h.key("cmd-alt-e");
    settle(&mut h);
    action(&mut h, Action::Highlights);
    let back = h.update(|app, _, _| {
        let notes = &app.pdf.readers[&app.editor.entity_id()].panel.notes;
        let refs = &notes.references;
        assert!(
            refs.iter().any(|r| r.note.as_ref() == Path::new(DRAFT)),
            "{refs:?}"
        );
        assert!(
            refs.iter().any(|r| r.note.as_ref() == Path::new(NOTE_A)),
            "{refs:?}"
        );
        assert!(
            refs.iter()
                .all(|r| r.draft.is_some() || r.note.as_ref() != Path::new("Untitled.md"))
        );
        refs.iter()
            .find(|r| r.draft.is_some())
            .expect("unsaved draft")
            .clone()
    });
    h.capture("pdf-reading-backlinks.png");
    action(&mut h, Action::Highlights);
    h.key("cmd-alt-e");
    h.key("escape");
    settle(&mut h);
    passage(&mut h, LAB);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let links = reader
            .panel
            .notes
            .for_picker(reader.picker.as_ref().unwrap())
            .unwrap();
        assert_eq!(links.len(), 3);
    });
    h.key("escape");
    h.update(|app, w, cx| app.open_citation(back, w, cx));
    h.draw();
    h.update(|app, _, cx| {
        assert_eq!(app.editor.entity_id(), untitled);
        let input = &app.editor.read(cx).input;
        assert_eq!(&input.text()[input.range()], excerpt.reference);
    });
    assert_eq!(fs::read_to_string(root.join(DRAFT)).unwrap(), HEADER);
    assert_eq!(
        fs::read_to_string(root.join("Untitled.md")).unwrap(),
        "A separate note."
    );
    assert_eq!(fs::read_to_string(&note).unwrap(), reading);
    assert_eq!(fs::read(root.join(A)).unwrap(), a);
    assert_eq!(fs::read(root.join(B)).unwrap(), b);
    select(&mut h, field);
    action(&mut h, Action::GoTo(2));
    let from = point_on_page(&mut h, 2, 0.1, 0.32);
    let to = point_on_page(&mut h, 2, 0.85, 0.32);
    h.drag(from, to);
    settle(&mut h);
    h.update(|app, _, _| assert!(app.pdf_excerpt().is_none()));
    // Files must move the companion and repair saved links and both live
    // buffers. Even an identically named file in a sibling folder stays put.
    select(&mut h, lab);
    let at = h.row_y("Lab/Report.pdf.notes");
    h.context_click(point(px(145.), px(at)), false);
    let rename = h.menu_center("Rename PDF and notes");
    click_at(&mut h, rename);
    write(&mut h, "Index study");
    h.key("cmd-a");
    h.key("cmd-v");
    h.key("enter");
    h.draw();
    settle(&mut h);
    assert_eq!(fs::read(root.join(MOVED)).unwrap(), a);
    assert_eq!(fs::read(root.join(B)).unwrap(), b);
    assert!(!note.exists() && !root.join(A).exists());
    let saved = reading.replace("Lab/Report", "Lab/Index study");
    assert_eq!(fs::read_to_string(root.join(MOVED_NOTE)).unwrap(), saved);
    select(&mut h, draft);
    assert_eq!(
        current(&mut h),
        combined.replace("Lab/Report", "Lab/Index study")
    );
    select(&mut h, untitled);
    assert_eq!(
        current(&mut h),
        first.replace("Lab/Report", "Lab/Index study")
    );
    h.key("cmd-z");
    assert_eq!(current(&mut h), first);
    h.key("cmd-shift-z");
    follow(&mut h, MOVED);
    verify(&mut h, MOVED);
    assert_eq!(fs::read_to_string(root.join(DRAFT)).unwrap(), HEADER);
    assert_eq!(
        fs::read_to_string(root.join("Untitled.md")).unwrap(),
        "A separate note."
    );
    drop(h);
    let reviewed = root.with_file_name("Reviewed");
    write_library(&reviewed, &a, &b, &combined, &interpreted);
    revisit(output.clone(), &reviewed, &combined);
    reopen(output.clone(), root, &saved);
    narrow(output.clone(), root);
    overlap(
        output.clone(),
        &root.with_file_name("Duplicate marks"),
        &a,
        &quads,
        &first,
    );
    split_views(
        output.clone(),
        &root.with_file_name("Shared views"),
        &a,
        &first,
    );
    import_round_trip(output.clone(), &root.with_file_name("Import"), &a);
    restricted(output, &root.with_file_name("Restricted"));
}

fn import_round_trip(output: Option<PathBuf>, root: &Path, pdf: &[u8]) {
    use crate::standalone::chrome::check::filter;

    let name = "2501.12345v2.pdf";
    let query = "arXiv:2501.12345v2";
    fs::create_dir(root).unwrap();
    fs::write(root.join(DRAFT), HEADER).unwrap();
    let mut h = Check::new(output, 1040., 755.);
    h.choose(root);
    h.row(DRAFT);
    h.key("cmd-down");
    write(&mut h, CLAIM);
    h.key("cmd-v");
    let before = current(&mut h);
    let draft = h.update(|app, _, _| app.editor.entity_id());
    AppView::check_article_fixture(&mut h, query, pdf, Some("PDF downloaded"));
    AppView::check_article_fixture(
        &mut h,
        "https://arxiv.org/pdf/2501.12345v2.pdf",
        pdf,
        Some("Already in workspace"),
    );
    assert_eq!(fs::read(root.join(name)).unwrap(), pdf);
    let numbered = root.join("2501.12345v2 1.pdf");
    assert!(!numbered.exists());
    assert_eq!(current(&mut h), before);
    h.capture("article-reused.png");
    h.key("cmd-shift-p");
    filter(&mut h, "open imported PDF");
    h.capture("article-open-command.png");
    h.key("enter");
    settle(&mut h);
    h.update(|app, _, _| assert_eq!(app.explorer.current.as_deref(), Some(Path::new(name))));
    action(&mut h, Action::GoTo(1));
    let excerpt = passage(&mut h, LAB);
    assert_eq!(excerpt.path, name);
    h.key("ctrl-cmd-n");
    h.advance(160);
    h.key("enter");
    h.advance(160);
    let note = root.join(format!("{name}.notes/Reading notes.md"));
    let saved = fs::read_to_string(&note).unwrap();
    assert!(saved.contains(&excerpt.reference));
    follow(&mut h, name);
    verify(&mut h, name);
    select(&mut h, draft);
    assert_eq!(current(&mut h), before);
    // Identical files can have distinct companions. Let the reader choose.
    fs::copy(root.join(name), &numbered).unwrap();
    AppView::check_article_fixture(&mut h, query, pdf, None);
    let group = format!("{name}.notes");
    let alternative = numbered.file_name().unwrap().to_str().unwrap();
    assert_ne!(h.row_y(&group), h.row_y(alternative));
    h.capture("article-ambiguous.png");
    h.key("escape");
    h.key("escape");
    assert_eq!(current(&mut h), before);
    // Both choices have to work without a watcher. Open the already-live
    // PDF first, so choosing the other one can reuse a clean reader.
    for (row, choice) in [(group.as_str(), name), (alternative, alternative)] {
        h.row(row);
        settle(&mut h);
        h.update(|app, _, _| {
            assert_eq!(app.explorer.current.as_deref(), Some(Path::new(choice)));
            let reader = &app.pdf.readers[&app.editor.entity_id()];
            assert!(reader.info.is_some() && reader.error.is_none());
            assert_eq!(reader.source.path, root.join(choice));
        });
    }
    select(&mut h, draft);
    assert_eq!(current(&mut h), before);
    assert_eq!(fs::read_to_string(&note).unwrap(), saved);
    assert_eq!(fs::read_to_string(root.join(DRAFT)).unwrap(), HEADER);
    assert_eq!(fs::read(root.join(name)).unwrap(), pdf);
    assert!(!root.join("2501.12345v2 2.pdf").exists());
}

fn overlap(
    output: Option<PathBuf>,
    root: &Path,
    pdf: &[u8],
    quads: &[geometry::Quad],
    quote: &str,
) {
    fs::create_dir_all(root.join("Lab")).unwrap();
    let mut doc = lopdf::Document::load_mem(pdf).unwrap();
    for title in ["Check sample size", "Compare with field study"] {
        super::markup::add_highlight_annotation(&mut doc, 1, quads, title);
    }
    let mut data = vec![];
    doc.save_to(&mut data).unwrap();
    fs::write(root.join(A), &data).unwrap();
    fs::write(root.join(DRAFT), quote).unwrap();
    let mut h = Check::new(output, 1110., 790.);
    h.choose(root);
    open(&mut h, DRAFT);
    follow(&mut h, A);
    verify(&mut h, A);
    action(&mut h, Action::Highlights);
    h.update(|app, _, _| {
        let panel = &app.pdf.readers[&app.editor.entity_id()].panel;
        assert_eq!(panel.rows.as_ref().unwrap().len(), 2);
        let note = &panel.notes.references[0];
        let target = panel.notes.matching_quote(note).unwrap();
        assert!(target.ambiguous && target.stored.is_none());
        assert_eq!(panel.notes.quote_status(note), None);
        assert!(matches!(
            panel.notes.lines.as_slice(),
            [
                highlights::Line::Stored(_),
                highlights::Line::Stored(_),
                highlights::Line::Selection(_),
                highlights::Line::Note(_),
            ]
        ));
    });
    h.capture("pdf-reading-ambiguous.png");
    assert_eq!(fs::read(root.join(A)).unwrap(), data);
    assert_eq!(fs::read_to_string(root.join(DRAFT)).unwrap(), quote);
}

// A second view of a citing note is already next to the reader. A
// backlink should focus it, not open a second copy over the PDF. Repeat
// with several pathless drafts to make the visible titles unambiguous.
fn split_views(output: Option<PathBuf>, base: &Path, pdf: &[u8], quote: &str) {
    for untitled in [false, true] {
        let root = base.join(if untitled {
            "Untitled views"
        } else {
            "Named views"
        });
        fs::create_dir_all(root.join("Lab")).unwrap();
        let path = root.join(A);
        fs::write(&path, pdf).unwrap();
        if !untitled {
            fs::write(root.join(DRAFT), quote).unwrap();
        }
        let mut h = Check::new(output.clone(), 1370., 800.);
        h.choose(&root);
        let reader = open(&mut h, A);
        if untitled {
            for text in ["A separate line of work", quote, quote] {
                h.update(|app, w, cx| app.new_tab(w, cx));
                h.draw();
                h.key("ctrl-cmd-/");
                write(&mut h, text);
                h.key("cmd-v");
                h.key("ctrl-cmd-/");
                assert_eq!(current(&mut h), text);
            }
        } else {
            open(&mut h, DRAFT);
        }
        let original = h.update(|app, w, cx| {
            let id = app.editor.entity_id();
            app.open_in_new_pane(id, w, cx);
            id
        });
        h.draw();
        let right = h.update(|app, _, _| {
            assert_ne!(app.editor.entity_id(), original);
            assert_eq!(app.tabs.panes.len(), 2);
            app.editor.entity_id()
        });
        h.key("cmd-up");
        select(&mut h, reader);
        action(&mut h, Action::Highlights);
        let citation = h.update(|app, _, _| {
            let notes = &app.pdf.readers[&reader].panel.notes;
            assert_eq!(notes.references.len(), if untitled { 2 } else { 1 });
            let i = notes
                .references
                .iter()
                .position(|c| app.citation_tab(c) == Some(right))
                .unwrap();
            let cite = &notes.references[i];
            if untitled {
                assert_eq!(cite.draft, Some(app.tab_file(right).id));
                assert_eq!(
                    notes.label(app, i).0,
                    format!("{} (draft)", app.tab_title(right))
                );
            }
            cite.clone()
        });
        if untitled {
            h.capture("pdf-reading-draft-views.png");
        }
        h.update(|app, w, cx| app.open_citation(citation, w, cx));
        h.draw();
        h.update(|app, _, cx| {
            assert_eq!(app.editor.entity_id(), right);
            assert_eq!(app.pane_content(0), reader);
            assert!(app.pdf.readers[&reader].mounted);
            assert!(app.pdf.readers[&reader].panel.open);
            let input = &app.editor.read(cx).input;
            assert!(input.text()[input.range()].contains("&obim-quote="));
        });
        // The external write precedes its watcher callback. The other pane
        // is mounted throughout, so a resume-only probe would miss this.
        fs::write(&path, paper(REVISED)).unwrap();
        follow(&mut h, A);
        h.update(|app, w, cx| app.check_pdfs(|p| p == path, w, cx));
        settle(&mut h);
        h.update(|app, _, _| {
            assert_eq!(app.editor.entity_id(), reader);
            let r = &app.pdf.readers[&reader];
            assert_eq!(r.layout.as_ref().unwrap().position().page, 0);
            assert!(r.passage.unverified && r.passage.linked.is_none());
            assert!(r.passage.notice.is_some());
            assert_eq!(Some(r.source.stamp), Stamp::current(&path));
        });
        if !untitled {
            h.capture("pdf-reading-split-revised.png");
        }
        h.key("escape");
        fs::write(&path, pdf).unwrap();
        h.update(|app, w, cx| app.check_pdfs(|p| p == path, w, cx));
        settle(&mut h);
        h.update(|app, _, _| {
            let r = &app.pdf.readers[&reader];
            assert!(!r.passage.unverified && r.passage.linked.is_none());
        });
        select(&mut h, right);
        assert_eq!(current(&mut h), quote);
        follow(&mut h, A);
        verify(&mut h, A);
        assert_eq!(root.join(DRAFT).exists(), !untitled);
    }
}

fn restricted(output: Option<PathBuf>, root: &Path) {
    use lopdf::Permissions;
    fs::create_dir_all(root.join("Lab")).unwrap();
    let mut doc = lopdf::Document::load_mem(&paper(LAB)).unwrap();
    fixture::protect_with_permissions(
        &mut doc,
        FIXTURE_PASSWORD,
        Permissions::all() - Permissions::COPYABLE,
    );
    let mut data = vec![];
    doc.save_to(&mut data).unwrap();
    fs::write(root.join(A), &data).unwrap();
    let mut h = Check::new(output, 935., 680.);
    h.choose(root);
    open(&mut h, A);
    write(&mut h, FIXTURE_PASSWORD);
    h.key("cmd-v");
    h.key("enter");
    settle(&mut h);
    write(&mut h, "unchanged");
    action(&mut h, Action::GoTo(1));
    drag(&mut h, (47., 452.), (210., 428.));
    h.key("cmd-c");
    h.key("cmd-shift-c");
    settle(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(!reader.info.as_ref().unwrap().copy);
        assert_eq!(reader.passage.message(), Some(excerpt::NO_COPY));
        assert!(!app.pdf_action_enabled(Action::Copy));
        assert!(reader.selection.text.is_empty() && app.pdf_excerpt().is_none());
    });
    assert_eq!(clipboard(&mut h), "unchanged");
    h.capture("pdf-reading-restricted.png");
    assert_eq!(fs::read(root.join(A)).unwrap(), data);
    assert!(!root.join("Lab/Report.pdf.notes").exists());
}

fn reopen(output: Option<PathBuf>, root: &Path, reading: &str) {
    let mut h = Check::new(output, 950., 710.);
    h.choose(root);
    open(&mut h, MOVED);
    let note = open(&mut h, MOVED_NOTE);
    follow(&mut h, MOVED);
    verify(&mut h, MOVED);
    action(&mut h, Action::GoTo(0));
    let path = root.join(MOVED);
    let before = h.update(|app, _, _| app.file.pdf.as_ref().unwrap().position);
    select(&mut h, note);
    // A parked tab gets no watcher event. Its resume probe must run before
    // locating the link, even when the replacement has the same layout.
    fs::write(&path, paper(REVISED)).unwrap();
    h.update(|app, _, cx| app.appearance(Some(true), cx));
    follow(&mut h, MOVED);
    h.update(|app, _, _| {
        assert_eq!(app.file.pdf.as_ref().unwrap().position, before);
        let r = &app.pdf.readers[&app.editor.entity_id()];
        assert!(
            r.passage.unverified && r.passage.linked.is_none(),
            "{:?}",
            r.passage.notice
        );
        assert!(r.passage.retry.is_none() && r.panel.notes.quotes.values().all(Vec::is_empty));
    });
    h.capture("pdf-reading-revised-dark.png");
    action(&mut h, Action::Highlights);
    h.update(|app, _, _| {
        let notes = &app.pdf.readers[&app.editor.entity_id()].panel.notes;
        assert_eq!(
            notes.quote_status(&notes.references[0]),
            Some("Unverified quote")
        );
    });
    h.capture("pdf-reading-unverified.png");
    action(&mut h, Action::Highlights);
    h.key("cmd-f");
    h.update(|app, w, cx| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.search.as_ref().unwrap().field.read(cx).has_focus(w));
        assert!(reader.passage.linked.is_none());
    });
    write(&mut h, "fell by six seconds");
    h.key("cmd-v");
    settle(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.search.as_ref().unwrap().matches.is_empty());
    });
    assert_eq!(fs::read_to_string(root.join(MOVED_NOTE)).unwrap(), reading);
}

fn narrow(output: Option<PathBuf>, root: &Path) {
    use crate::standalone::chrome::check::filter;
    let mut h = Check::new(output, 594., 675.);
    h.choose(root);
    open(&mut h, B);
    h.update(|app, _, cx| app.appearance(Some(true), cx));
    action(&mut h, Action::GoTo(1));
    let excerpt = passage(&mut h, FIELD);
    h.capture("pdf-reading-compact-dark.png");
    let at = point_on_page(&mut h, 1, 0.21, 0.33);
    h.context_click(at, false);
    h.update(|app, _, _| {
        let id = app.editor.entity_id();
        let picker = app.pdf.readers[&id].picker.as_ref().unwrap();
        assert!(f32::from(picker.bounds.get().size.height) < 60.);
        let _ = app.tabs.menu_bounds("Copy passage reference");
        app.pdf_menu(id, Some(at), |action| {
            assert!(!matches!(
                action,
                Action::Markup(Tool::CopyQuote(_) | Tool::ReadingNote(_))
            ));
            action
        })
        .unwrap();
    });
    h.capture("pdf-reading-context.png");
    h.key("escape");
    h.key("cmd-shift-p");
    filter(&mut h, "new reading note");
    h.key("enter");
    h.advance(160);
    h.update(|app, _, _| assert!(app.chrome.sheet_open()));
    h.key("escape");
    assert!(!root.join("Field/Report.pdf.notes").exists());
    h.key("ctrl-cmd-n");
    h.advance(160);
    h.capture("pdf-reading-preview-compact.png");
    h.key("escape");
    assert!(!root.join("Field/Report.pdf.notes").exists());
    h.key("cmd-shift-p");
    filter(&mut h, "copy quote with reference");
    h.capture("pdf-reading-command.png");
    h.key("enter");
    settle(&mut h);
    assert_eq!(
        clipboard(&mut h),
        format!("{}\n\n{}", excerpt.quote, excerpt.reference)
    );
    h.update(|app, _, _| {
        assert_eq!(
            app.pdf.readers[&app.editor.entity_id()].passage.message(),
            Some("Quote and reference copied.")
        )
    });
    h.advance(3100);
    h.update(|app, _, _| {
        assert!(
            app.pdf.readers[&app.editor.entity_id()]
                .passage
                .message()
                .is_none()
        )
    });
    // Copy closed the popup, but the selected words are still blue.
    // Retry both shortcuts without dragging over them again.
    write(&mut h, "unchanged");
    h.key("cmd-shift-c");
    settle(&mut h);
    let copied = format!("{}\n\n{}", excerpt.quote, excerpt.reference);
    assert_eq!(clipboard(&mut h), copied);
    h.key("ctrl-cmd-n");
    settle(&mut h);
    h.advance(160);
    h.update(|app, _, _| {
        assert!(app.chrome.sheet_open());
        assert_eq!(app.pdf_excerpt().unwrap().reference, excerpt.reference);
    });
    h.key("escape");
    h.update(|app, w, cx| {
        assert!(!app.chrome.sheet_open());
        assert!(app.editor.read(cx).has_focus(w));
        assert_eq!(app.pdf_excerpt().unwrap().selection, excerpt.selection);
    });
    // The restored picker sits directly over the next line on a narrow
    // page. Dismiss it before dragging there.
    h.key("escape");
    h.update(|app, _, _| assert!(app.pdf_excerpt().is_none()));
    assert_eq!(clipboard(&mut h), copied);
    assert!(!root.join("Field/Report.pdf.notes").exists());
    // Word split at a line break in column one. An extractor with a
    // different reading order must refuse it rather than add column two.
    drag(&mut h, (47., 304.), (161., 286.));
    h.update(|app, _, _| {
        let r = &app.pdf.readers[&app.editor.entity_id()];
        assert!(r.selection.text.contains("inter"), "{:?}", r.selection.text);
        if let Some(selected) = app.pdf_excerpt() {
            assert!(selected.selection.contains("inter-"));
            assert!(selected.selection.contains("vention was brief."));
            assert!(!selected.quote.contains("follow-up"));
            println!("Preserved hyphenation in a two-column selection.");
        } else {
            assert!(r.picker.as_ref().is_some_and(|p| !p.can_capture()));
            println!("Refused an uncertain two-column selection.");
        }
    });
    h.capture("pdf-reading-columns.png");
    h.key("escape");
    drag(&mut h, (274., 304.), (360., 286.));
    h.update(|app, _, _| {
        let other = app.pdf_excerpt().expect("second column selection");
        assert_eq!(other.selection.trim(), "No follow-up.\nOne task only.");
    });
    h.key("escape");
    assert!(!root.join("Field/Report.pdf.notes").exists());

    // Swatches are explicit PDF writes. A quote copied from the saved mark
    // must keep its checked link and never copy a previous drag's words.
    let before = fs::read(root.join(B)).unwrap();
    passage(&mut h, FIELD);
    action(&mut h, Action::Markup(Tool::Color(0)));
    let marked = fs::read(root.join(B)).unwrap();
    assert!(marked.starts_with(&before) && marked.len() > before.len());
    h.update(|app, _, _| {
        let r = &app.pdf.readers[&app.editor.entity_id()];
        assert!(r.selection.text.is_empty() && r.picker.as_ref().unwrap().hit().is_some());
        assert_eq!(app.pdf_excerpt().unwrap().reference, excerpt.reference);
    });
    h.capture("pdf-reading-saved-mark.png");
    let other = point_on_page(&mut h, 1, 0.21, 0.205);
    h.update(|app, _, _| {
        let commands = std::cell::Cell::new(0);
        let _menu = app
            .pdf_menu(app.editor.entity_id(), Some(other), |action| {
                if matches!(action, Action::Markup(_)) {
                    commands.set(commands.get() + 1);
                }
                action
            })
            .unwrap();
        assert_eq!(
            commands.get(),
            0,
            "another passage cannot act on the earlier mark"
        );
    });
    h.key("shift-f10");
    h.update(|app, _, _| {
        let _ = app.tabs.menu_bounds("Copy passage reference");
    });
    h.key("escape");
    h.key("cmd-shift-c");
    settle(&mut h);
    assert_eq!(
        clipboard(&mut h),
        format!("{}\n\n{}", excerpt.quote, excerpt.reference)
    );
    assert_eq!(fs::read(root.join(B)).unwrap(), marked);

    // Override the reader key in the harness’s private preferences.
    passage(&mut h, FIELD);
    write(&mut h, "unchanged");
    h.update(|app, _, cx| {
        use crate::standalone::{explorer::Store, menus::bindings::SHORTCUTS};
        let store = Store::at(&root.with_file_name("Research prefs"));
        let shortcut = SHORTCUTS.iter().find(|s| s.id == "action-menu").unwrap();
        app.chrome
            .bindings
            .replace(shortcut, Some(vec!["cmd-shift-c".into()]), &store, cx)
            .unwrap();
        assert!(app.quote_shortcut().is_empty());
    });
    h.key("cmd-shift-c");
    settle(&mut h);
    h.update(|app, _, _| assert!(app.chrome.sheet_open()));
    assert_eq!(clipboard(&mut h), "unchanged");
    h.key("escape");
}

pub(super) fn measure(h: &mut Check) {
    let mut timings = [Vec::new(), Vec::new(), Vec::new()];
    for attempt in 0..=7 {
        write(h, "waiting for this copy");
        let from = point_on_page(h, 0, 0.095, 0.15);
        let to = point_on_page(h, 0, 0.409, 0.15);
        let start = Instant::now();
        h.drag(from, to);
        let dispatched = start.elapsed();
        settle(h);
        let ready = start.elapsed();
        h.update(|app, _, _| {
            assert!(app.pdf_excerpt().is_some());
            assert!(app.pdf.pages.len() <= 3);
        });
        h.key("cmd-shift-c");
        settle(h);
        assert!(clipboard(h).contains("&obim-quote="));
        let copied = start.elapsed();
        if attempt == 0 {
            println!(
                "144-page first quote, virtual drag and paint {dispatched:?}, ready {ready:?}, copied {copied:?}"
            );
        } else {
            for (values, time) in timings.iter_mut().zip([dispatched, ready, copied]) {
                values.push(time);
            }
        }
        h.key("escape");
    }
    for (stage, mut values) in ["drag and paint", "ready", "copied"]
        .into_iter()
        .zip(timings)
    {
        values.sort_unstable();
        println!(
            "144-page warm {stage}, median {:?}, range {:?}–{:?} (7 samples)",
            values[3], values[0], values[6]
        );
    }
}

#[cfg(test)]
fn immediate_shortcuts(root: &Path) {
    fs::create_dir_all(root.join("Lab")).unwrap();
    let data = paper(LAB);
    fs::write(root.join(A), &data).unwrap();
    fs::write(root.join(DRAFT), HEADER).unwrap();
    let mut h = Check::new(None, 1030., 810.);
    h.choose(root);
    let note = open(&mut h, DRAFT);
    let owner = open(&mut h, A);
    action(&mut h, Action::GoTo(1));
    let source = h.update(|app, _, _| app.pdf.readers[&owner].source.clone());
    for end in ["copy", "escape", "plain", "switch", "note", "commands"] {
        write(&mut h, "unchanged");
        let hold = super::markup::Blocker::start(&mut h, source.clone());
        let from = point_on_page(&mut h, 1, 0.084, 0.33);
        let to = point_on_page(&mut h, 1, 0.41, 0.365);
        h.drag(from, to);
        h.update(|app, _, _| assert!(app.pdf.readers[&owner].selecting.is_some()));
        if matches!(end, "note" | "commands") {
            h.key("ctrl-cmd-n");
        } else {
            h.key("cmd-shift-c");
        }
        h.update(|app, _, _| {
            assert!(app.pdf.readers[&owner].capture_status().is_some(), "{end}");
            assert!(!app.chrome.sheet_open());
        });
        match end {
            "escape" => h.key("escape"),
            "plain" => h.key("cmd-c"),
            "switch" => {
                h.update(|app, w, cx| app.select_tab(note, true, w, cx));
                h.draw();
            }
            "commands" => h.key("cmd-shift-p"),
            _ => {}
        }
        hold.release();
        settle(&mut h);
        h.advance(140);
        match end {
            "copy" => assert!(clipboard(&mut h).contains("Lab/Report.pdf#page=2&selection=")),
            "plain" => {
                let plain = clipboard(&mut h);
                assert!(
                    plain.starts_with("Median search time") && !plain.contains("obim-quote"),
                    "{plain:?}"
                );
            }
            "note" | "commands" => {
                h.update(|app, _, _| assert!(app.chrome.sheet_open()));
                if end == "commands" {
                    crate::standalone::chrome::check::filter(&mut h, "Go to page");
                    h.key("enter");
                    h.update(|app, _, _| assert!(app.pdf.readers[&owner].page_field.is_some()));
                }
                h.key("escape");
            }
            "switch" => {
                assert_eq!(clipboard(&mut h), "unchanged");
                select(&mut h, owner);
            }
            _ => assert_eq!(clipboard(&mut h), "unchanged"),
        }
        h.key("escape");
        assert!(!root.join("Lab/Report.pdf.notes").exists());
    }
    // A reference chosen after the shortcut must stay on the clipboard
    // when the older passage preparation finally completes.
    for key in ["cmd-shift-c", "ctrl-cmd-n"] {
        passage(&mut h, LAB);
        h.key("cmd-shift-c");
        settle(&mut h);
        let hold = super::markup::Blocker::start(&mut h, source.clone());
        h.key(key);
        h.update(|app, _, _| assert!(app.pdf.readers[&owner].capture_status().is_some()));
        h.key("cmd-shift-p");
        crate::standalone::chrome::check::filter(&mut h, "copy page reference");
        h.key("enter");
        let page = clipboard(&mut h);
        assert!(
            page.contains("#page=2") && !page.contains("selection="),
            "{page}"
        );
        hold.release();
        settle(&mut h);
        h.advance(150);
        assert_eq!(clipboard(&mut h), page);
        h.update(|app, _, _| assert!(!app.chrome.sheet_open()));
        h.key("escape");
    }
    assert_eq!(fs::read(root.join(A)).unwrap(), data);
}

#[cfg(test)]
mod tests {
    #[test]
    fn research_import_keeps_the_receipt_until_the_first_pdf_load() {
        use super::*;
        use crate::standalone::{Document, OpenAt};

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("Report.pdf");
        fs::write(&path, paper(LAB)).unwrap();
        let note = Document::read(path.clone(), fs::File::open(&path).unwrap()).unwrap();
        let expected = note.0.pdf.as_ref().unwrap().source.clone();
        let mut h = Check::new(None, 1000., 750.);
        h.choose(&root);
        h.update(|app, w, cx| {
            app.present(note, Some(OpenAt::ImportedPdf(expected)), true, w, cx);
            // The folder read completed, but the native reader has not
            // yet performed its first asynchronous probe.
            fs::write(&path, paper(REVISED)).unwrap();
        });
        h.draw();
        settle(&mut h);
        for watcher in [false, true] {
            if watcher {
                h.update(|app, w, cx| app.check_pdfs(|p| p == path, w, cx));
                settle(&mut h);
            }
            h.update(|app, _, _| {
                let reader = &app.pdf.readers[&app.editor.entity_id()];
                assert!(reader.info.is_none());
                assert!(
                    reader
                        .error
                        .as_ref()
                        .is_some_and(|s| s.contains("imported PDF changed"))
                );
            });
        }
        action(&mut h, Action::Retry);
        h.update(|app, _, _| {
            let reader = &app.pdf.readers[&app.editor.entity_id()];
            assert!(reader.info.is_some() && reader.error.is_none());
            assert!(reader.import_stamp.is_none());
            assert_eq!(
                reader.source.stamp,
                Stamp::of(&fs::metadata(&path).unwrap())
            );
        });
    }

    // Keep an old, published locator readable across extractor or PDF
    // dependency changes. Do not regenerate the links within this test.
    #[test]
    fn research_saved_quote_links_survive_a_cold_open_but_reject_another_edition() {
        use super::*;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let lab = "> Median search time\n> fell by six seconds.\n\n[[Lab/Report.pdf#page=2&selection=12,0,13,20&obim-quote=45cc4a2ceccd7c342a685f5c17a013c5|Lab/Report, p. 2]]";
        let field = "> Median search time\n> rose by two seconds.\n\n[[Field/Report.pdf#page=2&selection=12,0,13,20&obim-quote=ff80be87f7578aabbdbe2d4ce41238e5|Field/Report, p. 2]]";
        let quotes = format!("{lab}\n\n{field}").replace('\n', "\r\n");
        let claim = format!("{HEADER}{CLAIM}\r\n\r\n{quotes}");
        let note = format!(
            "## Passage\n\n{lab}\n\n## My take\n\nFaster lookup in a lab task.\n\n## Limitations\n\nOne search per participant. No retention data.\n"
        );
        write_library(&root, &paper(LAB), &paper(FIELD), &claim, &note);
        revisit(None, &root, &claim);
        {
            let mut h = Check::new(None, 1160., 770.);
            h.choose(&root);
            open(&mut h, NOTE_A);
            follow(&mut h, A);
            verify(&mut h, A);
        }
        fs::write(root.join(A), paper(REVISED)).unwrap();
        let mut h = Check::new(None, 1160., 770.);
        h.choose(&root);
        open(&mut h, DRAFT);
        follow(&mut h, A);
        h.update(|app, _, _| {
            let reader = &app.pdf.readers[&app.editor.entity_id()];
            assert_eq!(reader.layout.as_ref().unwrap().position().page, 0);
            assert!(reader.passage.unverified && reader.passage.linked.is_none());
            assert!(reader.passage.focus.is_none());
        });
        h.key("cmd-alt-left");
        h.advance(160);
        assert_eq!(current(&mut h), claim);
        assert_eq!(fs::read_to_string(root.join(DRAFT)).unwrap(), claim);
    }

    #[test]
    fn research_shortcuts_while_pdfkit_is_busy_belong_to_one_selection() {
        let temp = tempfile::tempdir().unwrap();
        super::immediate_shortcuts(&temp.path().canonicalize().unwrap().join("Evidence"));
    }

    #[test]
    fn research_two_papers_one_claim_and_a_replaced_edition() {
        let temp = tempfile::tempdir().unwrap();
        super::run(None, &temp.path().canonicalize().unwrap().join("Evidence"));
    }
}
