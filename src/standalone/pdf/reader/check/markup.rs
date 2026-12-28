use super::*;
use obim_native_editor::markdown::{PdfFocus, PdfReference};

#[cfg(test)]
mod recovery;

fn picker<R>(h: &mut Check, f: impl FnOnce(&Picker) -> R) -> R {
    h.update(|app, _, _| {
        let r = &app.pdf.readers[&app.editor.entity_id()];
        let p = r.picker.as_ref().unwrap_or_else(|| {
            panic!(
                "no picker, selection {:?}, notice {:?}",
                r.selection.text, r.passage.notice
            )
        });
        assert_eq!(p.error, None);
        f(p)
    })
}

fn click(h: &mut Check, x: f32, y: f32) {
    let point = picker(h, |p| p.bounds.get().origin) + point(px(x), px(y));
    h.click(point.x.into(), point.y.into());
    settle(h);
}

fn comment(h: &mut Check, text: &str) {
    h.update(|app, w, cx| {
        let field = app.pdf.readers[&app.editor.entity_id()]
            .comment()
            .expect("Comment input");
        assert!(field.read(cx).has_focus(w));
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    });
    h.key("cmd-a");
    h.key("cmd-v");
    h.update(|app, _, cx| {
        let field = app.pdf.readers[&app.editor.entity_id()].comment().unwrap();
        assert_eq!(field.read(cx).input.text(), text);
    });
}

fn text(h: &mut Check) -> String {
    h.update(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap())
}

fn drag_heading(h: &mut Check) {
    let a = point_on_page(h, 0, 0.095, 0.15);
    let b = point_on_page(h, 0, 0.409, 0.15);
    h.drag(a, b);
    settle(h);
    picker(h, |p| assert!(p.mapping.is_some() && p.hit().is_none()));
}

fn hit(h: &mut Check, x: f32, y: f32) {
    let here = point_on_page(h, 0, x, y);
    h.click(here.x.into(), here.y.into());
    settle(h);
}

fn check_draft_backlink(h: &mut Check) {
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(!reader.panel.open);
        let notes = &reader.panel.notes;
        let links = notes
            .for_picker(reader.picker.as_ref().unwrap())
            .expect("A saved highlight retains its draft backlink with the sidebar closed");
        assert_eq!(links.len(), 1);
        assert_eq!(
            notes.references[links[0]].note.as_ref(),
            Path::new("Draft.md")
        );
    });
}

pub(super) fn run(output: Option<PathBuf>, root: &Path) {
    fs::create_dir_all(root).unwrap();
    let path = root.join(PDF);
    let bytes = fixture::document("A clear night", 4, false);
    fs::write(&path, &bytes).unwrap();
    fs::write(root.join("Draft.md"), "A field note\n").unwrap();
    let mut h = Check::new(output.clone(), 1230., 806.);
    h.choose(root);
    h.row(PDF);
    page(&mut h, 1);
    drag_heading(&mut h);
    click(&mut h, 58., 20.);
    let link = text(&mut h);
    assert!(
        link.starts_with("[[Night sky.pdf#page=1&selection="),
        "{link}"
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    h.row("Draft.md");
    h.key("cmd-v");
    let draft = h.update(|app, _, cx| {
        let id = app.editor.entity_id();
        app.editor.update(cx, |ed, cx| {
            let doc = ed.markdown_snapshot().unwrap();
            let index = doc
                .spans
                .iter()
                .position(|s| matches!(s.kind, obim_native_editor::markdown::Kind::Link { .. }))
                .unwrap();
            assert!(ed.open_markdown_link(&doc, index, cx));
        });
        id
    });
    page(&mut h, 1);
    h.update(|app, _, cx| {
        let parked = &app.tabs.parked[&draft];
        assert!(parked.editor.read(cx).input.text().contains(&link));
        assert!(parked.dirty);
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(
            reader.passage.linked.is_some(),
            "{:?}",
            reader.passage.notice
        );
        assert!(app.file.pdf.as_ref().unwrap().position.y.is_some());
    });
    assert_eq!(
        fs::read_to_string(root.join("Draft.md")).unwrap(),
        "A field note\n"
    );
    h.key("escape");
    drag_heading(&mut h);
    click(&mut h, 289., 20.);
    comment(&mut h, "An unsaved comment");
    h.key("escape");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    h.update(|app, _, _| assert!(app.pdf.readers[&app.editor.entity_id()].comment().is_none()));
    click(&mut h, 154., 20.);
    check_draft_backlink(&mut h);
    h.capture("pdf-highlight.png");
    let (id, quads) = picker(&mut h, |p| {
        let hit = p.hit().expect("new highlight");
        assert!(p.mapping.is_some());
        (hit.id, hit.quads.clone())
    });
    let after = fs::read(&path).unwrap();
    assert!(after.starts_with(&bytes) && after.len() > bytes.len());
    let saved = id.reference().unwrap();
    click(&mut h, 289., 20.);
    let first = "Visible from the north\nLook again after midnight 🌙";
    comment(&mut h, first);
    h.capture("pdf-comment.png");
    h.key("cmd-enter");
    settle(&mut h);
    picker(&mut h, |p| assert_eq!(p.hit().unwrap().comment, first));
    check_draft_backlink(&mut h);
    h.capture("pdf-annotated.png");
    h.key("escape");
    action(&mut h, Action::Highlights);
    let at = h.update(|app, _, _| {
        let r = &app.pdf.readers[&app.editor.entity_id()];
        let panel = &r.panel;
        assert!(panel.open);
        assert_eq!(panel.top_height, 0.);
        assert_eq!(panel.notes.references.len(), 1, "{:?}", panel.notes.lines);
        assert_eq!(
            panel.notes.references[0].note.as_ref(),
            Path::new("Draft.md")
        );
        assert_eq!(panel.notes.lines.len(), 2, "{:?}", panel.notes.lines);
        assert!(
            panel
                .rows
                .as_ref()
                .unwrap()
                .iter()
                .any(|row| row.id == id && row.title == "Visible from the north")
        );
        let b = r.bounds.get();
        b.origin + point(px(-145.), px(72.))
    });
    h.capture("pdf-highlights.png");
    h.hover(at.x.into(), at.y.into());
    h.advance(750);
    h.capture("pdf-highlight-tooltip.png");
    let owner = h.update(|app, _, _| app.editor.entity_id());
    h.click(at.x.into(), f32::from(at.y) + 55.);
    h.update(|app, w, cx| {
        assert_eq!(app.editor.entity_id(), draft);
        assert!(app.dirty);
        assert!(app.editor.read(cx).input.text().contains(&link));
        app.select_tab(owner, true, w, cx);
    });
    settle(&mut h);
    h.click(at.x.into(), at.y.into());
    settle(&mut h);
    picker(&mut h, |p| assert_eq!(p.hit().unwrap().id, id));
    h.capture("pdf-highlight-picked.png");
    h.key("escape");
    h.update(|app, w, cx| app.choose_highlight(app.editor.entity_id(), 0, true, w, cx));
    settle(&mut h);
    assert!(text(&mut h).contains(&format!("&annotation={saved}|")));
    action(&mut h, Action::Highlights);
    let (x, y) = quads[0].center();
    hit(&mut h, x, y);
    picker(&mut h, |p| assert_eq!(p.hit().unwrap().id, id));
    action(&mut h, Action::Markup(Tool::Color(3)));
    picker(&mut h, |p| {
        assert_eq!(p.hit().unwrap().color, 3);
        assert_eq!(p.hit().unwrap().comment, first);
    });
    let from = h.update(|app, _, _| {
        let r = &app.pdf.readers[&app.editor.entity_id()];
        let handles = r
            .picker
            .as_ref()
            .unwrap()
            .handles(r.layout.as_ref().unwrap())
            .unwrap();
        r.bounds.get().origin + point(px(handles[1].0), px(handles[1].1))
    });
    let to = point_on_page(&mut h, 0, x + 0.045, y);
    h.drag(from, to);
    settle(&mut h);
    let smaller = picker(&mut h, |p| {
        let h = p.hit().unwrap();
        assert_eq!(h.id, id);
        assert_ne!(h.quads, quads);
        h.quads.clone()
    });
    h.capture("pdf-resized.png");
    h.key("alt-right");
    settle(&mut h);
    picker(&mut h, |p| assert_ne!(p.hit().unwrap().quads, smaller));
    h.key("shift-alt-right");
    settle(&mut h);
    let before_copy = fs::read(&path).unwrap();
    action(&mut h, Action::Markup(Tool::Copy));
    assert_eq!(
        text(&mut h),
        format!("[[Night sky.pdf#page=1&annotation={saved}|Night sky, p. 1]]")
    );
    assert_eq!(before_copy, fs::read(&path).unwrap());
    h.update(|app, w, cx| app.open_in_new_pane(app.editor.entity_id(), w, cx));
    page(&mut h, 1);
    action(&mut h, Action::Fit(Zoom::Page));
    h.update(|app, _, cx| {
        let reference =
            PdfReference::parse(&format!("Night%20sky.pdf#page=1&annotation={saved}")).unwrap();
        app.pdf_reference(app.editor.entity_id(), reference, cx);
    });
    settle(&mut h);
    let (x, y) = h.update(|app, _, _| {
        app.pdf.readers[&app.editor.entity_id()]
            .passage
            .linked
            .as_ref()
            .unwrap()
            .1[0]
            .center()
    });
    hit(&mut h, x, y);
    let positions = |h: &mut Check| {
        h.update(|app, _, _| {
            app.tabs
                .panes
                .iter()
                .map(|pane| app.tab_file(pane.active).pdf.as_ref().unwrap().position)
                .collect::<Vec<_>>()
        })
    };
    let before = positions(&mut h);
    assert_eq!(before.len(), 2);
    assert_ne!(before[0], before[1]);
    action(&mut h, Action::Markup(Tool::Comment));
    let second = "Two views, one annotation.";
    comment(&mut h, second);
    let bounds = picker(&mut h, |p| p.bounds.get());
    click(
        &mut h,
        f32::from(bounds.size.width) - 37.,
        f32::from(bounds.size.height) - 20.,
    );
    settle(&mut h);
    assert_eq!(before, positions(&mut h));
    h.update(|app, w, cx| {
        let source = &app.file.pdf.as_ref().unwrap().source;
        for pane in &app.tabs.panes {
            let r = &app.pdf.readers[&pane.active];
            assert_eq!(r.source, *source);
            let page = app
                .pdf
                .page(source.stamp, 0, r.key(r.layout.as_ref().unwrap(), 0).width)
                .unwrap();
            assert_eq!(page.highlights[0].comment, second);
            assert_eq!(page.highlights[0].id, id);
        }
        app.check_pdfs(|_| true, w, cx);
        app.appearance(Some(true), cx);
    });
    settle(&mut h);
    h.capture("pdf-comment-split-dark.png");
    h.key("escape");
    action(&mut h, Action::Highlights);
    h.capture("pdf-highlights-compact.png");
    let mark = h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.panel.open);
        assert_eq!(reader.panel.rows.as_ref().unwrap()[0].title, second);
        assert!(reader.panel.top_height >= 162.);
        reader.bounds.get().origin + point(px(76.), px(72. - reader.panel.top_height))
    });
    click_at(&mut h, mark);
    settle(&mut h);
    picker(&mut h, |p| assert_eq!(p.hit().unwrap().comment, second));
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.panel.open);
        assert_eq!(reader.panel.selected, Some((0, id)));
        assert_eq!(
            app.file.pdf.as_ref().unwrap().position.sidebar,
            Some(SidePanel::Highlights)
        );
    });
    page(&mut h, 1);
    h.capture("pdf-highlights-compact-selected.png");
    h.key("escape");
    // Selecting a quoted range in the same list also leaves it open.
    click_at(&mut h, mark + point(px(0.), px(55.)));
    settle(&mut h);
    h.update(|app, _, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.panel.open && reader.passage.linked.is_some());
        assert_eq!(reader.panel.selected, None);
        assert!(reader.passage.focus.is_some());
    });
    h.key("escape");
    action(&mut h, Action::Highlights);
    h.update(|app, _, _| assert!(!app.pdf.readers[&app.editor.entity_id()].panel.open));
    drag_heading(&mut h);
    action(&mut h, Action::Markup(Tool::Color(1)));
    let another = picker(&mut h, |p| p.hit().unwrap().id);
    assert_ne!(another, id);
    h.key("escape");
    hit(&mut h, x, y);
    picker(&mut h, |p| assert_eq!(p.hits.len(), 2));
    h.capture("pdf-overlap.png");
    let first = picker(&mut h, |p| p.hit().unwrap().id);
    action(&mut h, Action::Markup(Tool::Cycle(false)));
    picker(&mut h, |p| assert_ne!(p.hit().unwrap().id, first));
    action(&mut h, Action::Markup(Tool::Cycle(true)));
    picker(&mut h, |p| assert_eq!(p.hit().unwrap().id, first));
    h.key("escape");
    h.update(|app, _, cx| {
        let target = another.reference().unwrap();
        let reference =
            PdfReference::parse(&format!("Night%20sky.pdf#page=1&annotation={target}")).unwrap();
        app.pdf_reference(app.editor.entity_id(), reference, cx);
    });
    settle(&mut h);
    hit(&mut h, x, y);
    picker(&mut h, |p| assert_eq!(p.hit().unwrap().id, another));
    action(&mut h, Action::Markup(Tool::Comment));
    comment(&mut h, "Keep this text if another edition arrives.");
    let outside = fixture::document("Edited elsewhere", 3, false);
    fs::write(&path, &outside).unwrap();
    h.key("cmd-enter");
    settle(&mut h);
    assert_eq!(fs::read(&path).unwrap(), outside);
    h.update(|app, _, cx| {
        let r = &app.pdf.readers[&app.editor.entity_id()];
        assert!(r.picker.as_ref().unwrap().stale);
        assert_eq!(
            r.comment().unwrap().read(cx).input.text(),
            "Keep this text if another edition arrives."
        );
    });
    h.capture("pdf-comment-conflict.png");
    drop(h);
    live_citations(output, &root.with_file_name("Passages"), &link);
    println!(
        "Passed GPUI selection and annotation links, swatches, comments, cancel, pointer and keyboard resize, split refresh and stale draft protection."
    );
}

/// A direct highlight is addressable only by text until a user edits it.
/// A mark on the diagram has no text to recover, so copy its page.
pub(super) fn imported(output: Option<PathBuf>, root: &Path) {
    use lopdf::{Document, Object, dictionary};
    fs::create_dir_all(root).unwrap();
    let path = root.join(PDF);
    let mut doc = Document::load_mem(&fixture::document("A clear night", 1, false)).unwrap();
    let direct = |bottom: i32, locked: bool, note: &str| {
        let top = bottom + 30;
        Object::Dictionary(dictionary! {
            "Type"=>"Annot", "Subtype"=>"Highlight", "F"=>if locked {132} else {4},
            "C"=>vec![1.into(), 0.85_f32.into(), 0.2_f32.into()],
            "Rect"=>vec![46.into(), bottom.into(), 221.into(), top.into()],
            "QuadPoints"=>vec![46.into(), top.into(), 221.into(), top.into(),
                               46.into(), bottom.into(), 221.into(), bottom.into()],
            "Contents"=>Object::string_literal(note)
        })
    };
    doc.get_dictionary_mut((10, 0)).unwrap().set(
        "Annots",
        vec![
            direct(567, false, "Imported heading"),
            direct(400, true, "Vega"),
            direct(
                345,
                true,
                "Only visible outside the city.\nCheck again on a clear night.",
            ),
        ],
    );
    doc.save(&path).unwrap();
    let before = fs::read(&path).unwrap();
    let mut h = Check::new(output, 1200., 806.);
    h.choose(root);
    h.row(PDF);
    page(&mut h, 1);
    hit(&mut h, 0.23, 0.145);
    picker(&mut h, |p| {
        assert!(p.hit().unwrap().id.reference().is_none());
        assert_eq!(p.hit().unwrap().comment, "Imported heading");
    });
    action(&mut h, Action::Markup(Tool::Copy));
    let range = text(&mut h);
    assert!(range.contains("#page=1&selection="), "{range}");
    action(&mut h, Action::Highlights);
    h.update(|app, w, cx| app.choose_highlight(app.editor.entity_id(), 0, true, w, cx));
    settle(&mut h);
    assert_eq!(range, text(&mut h));
    action(&mut h, Action::Highlights);
    hit(&mut h, 0.23, 0.39);
    action(&mut h, Action::Markup(Tool::Copy));
    assert!(text(&mut h).contains("#page=1&selection=17,0,17,4|"));
    hit(&mut h, 0.23, 0.47);
    h.update(|app, _, _| assert!(!app.pdf.readers[&app.editor.entity_id()].editable()));
    action(&mut h, Action::Markup(Tool::Comment));
    action(&mut h, Action::Markup(Tool::Color(2)));
    picker(&mut h, |p| {
        assert!(p.field.is_none());
        assert!(p.hit().unwrap().locked);
    });
    h.capture("pdf-locked.png");
    action(&mut h, Action::Markup(Tool::Copy));
    assert_eq!(text(&mut h), PdfReference::page_link(PDF, 1).unwrap());
    assert_eq!(before, fs::read(&path).unwrap());
    hit(&mut h, 0.23, 0.145);
    action(&mut h, Action::Markup(Tool::Comment));
    comment(&mut h, "My comment");
    h.key("cmd-enter");
    settle(&mut h);
    let saved = picker(&mut h, |p| p.hit().unwrap().id.reference().unwrap());
    action(&mut h, Action::Markup(Tool::Copy));
    assert!(text(&mut h).contains(&format!("#page=1&annotation={saved}|")));
    assert!(fs::read(&path).unwrap().starts_with(&before));
    println!(
        "Passed imported direct highlight copy, text and page fallback, locked comments and explicit promotion."
    );
}

pub(super) fn offscreen_citations(output: Option<PathBuf>, root: &Path) {
    use super::super::highlights::Line;
    use lopdf::{Document, Object, dictionary};

    fs::create_dir_all(root).unwrap();
    let path = root.join(PDF);
    let original = fixture::document("A clear night", 6, false);
    fs::write(&path, &original).unwrap();
    let source = Source::probe(path.clone(), fs::File::open(&path).unwrap()).unwrap();
    let (
        match_focus,
        match_pdf_quads,
        match_view_quads,
        distinct_focus,
        later_focus,
        changed_focus,
    ) = objc2::rc::autoreleasepool(|_| {
        let book = engine::Book::open(&source).unwrap();
        let derive = |index: usize, query: &str| {
            let text = book.text(index).unwrap();
            let marks = book.find(index, &engine::query(query).unwrap(), 1).unwrap();
            let region = geometry::Quad::from_rect(marks[0].rects[0]);
            let span = text.covered(&[region]).unwrap();
            (
                text.reference(span),
                text.quads(span, false),
                text.quads(span, true),
            )
        };
        let (matched, pdf_quads, view_quads) = derive(4, "three bright stars");
        let (distinct, _, _) = derive(4, "Sketch the brightest points");
        let (later, _, _) = derive(5, "Record the time and place");
        let (changed, _, _) = derive(5, "Give your eyes a few minutes");
        (matched, pdf_quads, view_quads, distinct, later, changed)
    });
    let mut doc = Document::load_mem(&original).unwrap();
    let mut points = Vec::new();
    let (mut left, mut bottom, mut right, mut top) = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );
    for q in &match_pdf_quads {
        for xy in q.0.as_chunks::<2>().0 {
            left = left.min(xy[0]);
            right = right.max(xy[0]);
            bottom = bottom.min(xy[1]);
            top = top.max(xy[1]);
        }
        points.extend(q.0.into_iter().map(Object::from));
    }
    let annotation = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Highlight",
        "F" => 4,
        "C" => vec![1.into(), 0.85_f32.into(), 0.2_f32.into()],
        "Rect" => vec![left.into(), bottom.into(), right.into(), top.into()],
        "QuadPoints" => points,
        "Contents" => Object::string_literal("Offscreen mark"),
    });
    doc.get_dictionary_mut((18, 0))
        .unwrap()
        .set("Annots", vec![Object::Reference(annotation)]);
    let mut marked = Vec::new();
    doc.save_to(&mut marked).unwrap();
    fs::write(&path, &marked).unwrap();

    let link =
        |page: u64, focus: &PdfFocus| PdfReference::passage_link(PDF, page, Some(focus)).unwrap();
    let broken_focus = PdfFocus::Selection {
        start: (5, 0),
        end: (5, 888),
    };
    let match_link = link(5, &match_focus);
    let distinct_link = link(5, &distinct_focus);
    let later_link = link(6, &later_focus);
    let changed_link = link(6, &changed_focus);
    let broken_link = link(6, &broken_focus);
    let note = root.join("Reading.md");
    let source_note = format!(
        "# Field notes\n\nMatch {match_link}\n\nDistinct {distinct_link}\n\nLater {later_link}\n\nBroken {broken_link}\n"
    );
    let changed_note = format!(
        "# Field notes\n\nChanged {changed_link}\n\nDistinct {distinct_link}\n\nLater {later_link}\n\nBroken {broken_link}\n"
    );
    fs::write(&note, &source_note).unwrap();

    let mut h = Check::new(output, 1350., 796.);
    h.choose(root);
    h.row("Reading.md");
    let note_tab = h.update(|app, _, _| app.editor.entity_id());
    h.key("cmd-\\");
    h.row(PDF);
    page(&mut h, 1);
    let reader = h.update(|app, _, _| app.editor.entity_id());
    h.update(|app, _, _| {
        let r = &app.pdf.readers[&reader];
        let visible = r.layout.as_ref().unwrap().visible();
        assert!(
            !visible.contains(&4) && !visible.contains(&5),
            "{visible:?}"
        );
        assert!(!r.panel.open && r.panel.notes.references.len() == 4);
        assert_eq!(r.panel.notes.quotes.len(), 2);
        assert!(r.panel.notes.quotes.contains_key(&4));
        assert!(r.panel.notes.quotes.contains_key(&5));
        assert!(
            app.pdf
                .pages
                .keys()
                .all(|key| key.index != 4 && key.index != 5),
            "offscreen pages must not populate the raster cache"
        );
        let matched = r.panel.notes.quotes[&4]
            .iter()
            .find(|q| q.focus == match_focus)
            .unwrap();
        assert_eq!(matched.stored.map(|id| id.object.is_some()), Some(true));
        assert_eq!(matched.quads, match_view_quads);
        assert!(
            r.panel.notes.quotes[&4]
                .iter()
                .find(|q| q.focus == distinct_focus)
                .is_some_and(|q| q.stored.is_none())
        );
        assert!(
            r.panel
                .notes
                .references
                .iter()
                .any(|c| c.page == 5 && c.focus == broken_focus)
        );
    });

    action(&mut h, Action::Highlights);
    settle(&mut h);
    let stored_id = h.update(|app, _, _| {
        let p = &app.pdf.readers[&reader].panel;
        assert!(p.open);
        assert_eq!(p.notes.references.len(), 4);
        let rows = p.rows.as_ref().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Offscreen mark");
        assert_eq!(rows[0].page, 4);
        assert_eq!(p.notes.quotes.len(), 2);
        let quotes = &p.notes.quotes[&4];
        assert_eq!(quotes.len(), 2);
        let matched = quotes.iter().find(|q| q.focus == match_focus).unwrap();
        let distinct = quotes.iter().find(|q| q.focus == distinct_focus).unwrap();
        assert_eq!(matched.stored, Some(rows[0].id));
        assert_eq!(matched.quads, match_view_quads);
        assert_eq!(distinct.stored, None);
        let later = &p.notes.quotes[&5];
        assert_eq!(later.len(), 1);
        assert_eq!(later[0].focus, later_focus);
        assert_eq!(later[0].stored, None);
        assert_eq!(p.notes.lines.len(), 8);
        assert_eq!(p.notes.lines[0], Line::Stored(0));
        assert!(matches!(p.notes.lines[1], Line::Note(_)));
        assert!(matches!(p.notes.lines[2], Line::Selection(_)));
        let notes = sorted_notes(&p.notes.lines);
        assert_eq!(notes, vec![0, 1, 2, 3]);
        rows[0].id
    });
    let snapshot = |h: &mut Check| {
        h.update(|app, _, _| {
            let p = &app.pdf.readers[&reader].panel;
            let refs = p
                .notes
                .references
                .iter()
                .map(|c| (c.page, c.focus.clone()))
                .collect::<Vec<_>>();
            let mut quotes = p
                .notes
                .quotes
                .iter()
                .map(|(&page, quotes)| {
                    let quotes = quotes
                        .iter()
                        .map(|q| (q.focus.clone(), q.stored, q.quads.clone()))
                        .collect::<Vec<_>>();
                    (page, quotes)
                })
                .collect::<Vec<_>>();
            quotes.sort_by_key(|(page, _)| *page);
            (
                p.notes.lines.clone(),
                refs,
                quotes,
                p.rows.as_ref().map(Vec::len),
            )
        })
    };
    let initial = snapshot(&mut h);
    // Scrolling across the cited pages must reuse the measured groups and
    // never duplicate a group or note row.
    h.update(|app, w, cx| {
        app.select_tab(reader, true, w, cx);
        app.pdf_jump(reader, 4, cx);
    });
    page(&mut h, 5);
    assert_eq!(snapshot(&mut h), initial);
    h.update(|app, _, cx| app.pdf_jump(reader, 5, cx));
    page(&mut h, 6);
    assert_eq!(snapshot(&mut h), initial);
    h.update(|app, _, cx| app.pdf_jump(reader, 0, cx));
    page(&mut h, 1);
    assert_eq!(snapshot(&mut h), initial);

    // A draft edit invalidates the old stored grouping and remeasures only
    // the changed offscreen target.
    h.update(|app, w, cx| app.select_tab(note_tab, true, w, cx));
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            let len = editor.input.text().encode_utf16().count();
            editor.input.replace(Some(0..len), &changed_note).unwrap();
            cx.notify();
        });
    });
    settle(&mut h);
    h.update(|app, _, _| {
        let p = &app.pdf.readers[&reader].panel;
        assert_eq!(p.notes.references.len(), 4);
        assert!(!p.notes.references.iter().any(|c| c.focus == match_focus));
        assert!(
            p.notes
                .references
                .iter()
                .any(|c| c.page == 5 && c.focus == changed_focus)
        );
        assert_eq!(p.notes.quotes.len(), 2);
        let page4 = &p.notes.quotes[&4];
        assert_eq!(page4.len(), 1);
        assert_eq!(page4[0].focus, distinct_focus);
        assert_eq!(page4[0].stored, None);
        let page5 = &p.notes.quotes[&5];
        assert_eq!(page5.len(), 2);
        assert!(
            page5
                .iter()
                .any(|q| q.focus == changed_focus && q.stored.is_none())
        );
        assert!(page5.iter().any(|q| q.focus == later_focus));
        assert!(p.notes.lines.contains(&Line::Stored(0)));
        assert_eq!(p.notes.lines.len(), 9);
        let notes = sorted_notes(&p.notes.lines);
        assert_eq!(notes, vec![0, 1, 2, 3]);
        assert_eq!(
            p.notes.lines[1],
            Line::Selection(0),
            "the stored row keeps no note before its replacement citation"
        );
    });
    // Restoring the original draft reconnects the stored match and returns to
    // the exact same groups, without touching the saved note.
    h.update(|app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            let len = editor.input.text().encode_utf16().count();
            editor.input.replace(Some(0..len), &source_note).unwrap();
            cx.notify();
        });
    });
    settle(&mut h);
    assert_eq!(snapshot(&mut h), initial);

    // Replacing the PDF with the same text but no annotations must clear
    // stale stored IDs while preserving every unresolved reference.
    let replacement = fixture::document("A clear night", 6, false);
    h.update(|app, w, cx| {
        fs::write(&path, &replacement).unwrap();
        app.check_pdfs(|candidate| candidate == path, w, cx);
    });
    settle(&mut h);
    h.update(|app, w, cx| app.select_tab(reader, true, w, cx));
    page(&mut h, 1);
    h.update(|app, _, _| {
        let r = &app.pdf.readers[&reader];
        assert_eq!(r.source.stamp, Stamp::current(&path).unwrap());
        let p = &r.panel;
        assert_eq!(p.notes.references.len(), 4);
        assert!(
            p.notes
                .references
                .iter()
                .any(|c| c.page == 5 && c.focus == broken_focus)
        );
        assert_eq!(p.rows.as_ref().unwrap().len(), 0);
        assert_eq!(p.notes.lines.len(), 8);
        assert!(!p.notes.lines.iter().any(|l| matches!(l, Line::Stored(_))));
        assert_eq!(sorted_notes(&p.notes.lines), vec![0, 1, 2, 3]);
        assert_eq!(p.notes.quotes.len(), 2);
        let page4 = &p.notes.quotes[&4];
        assert_eq!(page4.len(), 2);
        for quote in page4.iter().chain(&p.notes.quotes[&5]) {
            assert_ne!(quote.stored, Some(stored_id));
            assert_eq!(quote.stored, None);
        }
        assert_eq!(p.notes.quotes[&5].len(), 1);
        assert_eq!(p.notes.quotes[&5][0].focus, later_focus);
    });
    assert_eq!(fs::read_to_string(&note).unwrap(), source_note);
    assert_eq!(fs::read(&path).unwrap(), replacement);
    println!(
        "Passed offscreen citation grouping, distinct and unresolved ranges, draft invalidation, scrolling and document replacement."
    );
}

pub(super) fn add_highlight_annotation(
    doc: &mut lopdf::Document,
    page: usize,
    quads: &[geometry::Quad],
    title: &str,
) {
    use lopdf::{Object, dictionary};
    let mut points = Vec::new();
    let (mut left, mut bottom, mut right, mut top) = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );
    for quad in quads {
        for xy in quad.0.as_chunks::<2>().0 {
            left = left.min(xy[0]);
            right = right.max(xy[0]);
            bottom = bottom.min(xy[1]);
            top = top.max(xy[1]);
        }
        points.extend(quad.0.into_iter().map(Object::from));
    }
    let annotation = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Highlight",
        "F" => 4,
        "C" => vec![1.into(), 0.85_f32.into(), 0.2_f32.into()],
        "Rect" => vec![left.into(), bottom.into(), right.into(), top.into()],
        "QuadPoints" => points,
        "Contents" => Object::string_literal(title),
    });
    let dict = doc.get_dictionary_mut((10 + 2 * page as u32, 0)).unwrap();
    if let Ok(annots) = dict.get_mut(b"Annots").and_then(Object::as_array_mut) {
        annots.push(Object::Reference(annotation));
    } else {
        dict.set("Annots", vec![Object::Reference(annotation)]);
    }
}

fn book_stats(h: &mut Check, source: Source) -> (Vec<usize>, Vec<(usize, u32)>, usize, u64) {
    type Stats = (Vec<usize>, Vec<(usize, u32)>, usize, u64);
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None::<std::io::Result<Stats>>));
    let store = slot.clone();
    h.update(|app, _, cx| {
        let job = app.pdf.worker.run(source, move |book| {
            let result = (|| -> std::io::Result<Stats> {
                Ok((
                    book.text_requests(),
                    book.render_requests(),
                    book.documents_opened()?,
                    book.text_snapshot_bytes(),
                ))
            })();
            *store.lock().unwrap() = Some(result);
            Ok(())
        });
        cx.spawn(async move |_, _| {
            let _ = job.await;
        })
        .detach();
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        h.advance(5);
        if let Some(result) = slot.lock().unwrap().take() {
            return result.expect("PDF worker book statistics");
        }
        assert!(
            Instant::now() < deadline,
            "PDF worker observation timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(super) struct Blocker {
    release: Option<std::sync::mpsc::Sender<()>>,
}

impl Blocker {
    pub(super) fn start(h: &mut Check, source: Source) -> Self {
        let (started_send, started) = std::sync::mpsc::channel();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        h.update(|app, _, cx| {
            let job = app.pdf.worker.run(source, move |_| {
                let _ = started_send.send(());
                let _ = blocked.recv();
                Ok(())
            });
            cx.spawn(async move |_, _| {
                let _ = job.await;
            })
            .detach();
        });
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            h.advance(5);
            match started.try_recv() {
                Ok(()) => break,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    panic!("PDF worker stopped before the blocker started")
                }
            }
            assert!(Instant::now() < deadline, "PDF worker blocker timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
        Self {
            release: Some(release),
        }
    }

    pub(super) fn release(mut self) {
        self.unblock();
    }

    fn unblock(&mut self) {
        if let Some(release) = self.release.take() {
            let _ = release.send(());
        }
    }
}

impl Drop for Blocker {
    fn drop(&mut self) {
        self.unblock();
    }
}

fn replace_draft(h: &mut Check, text: &str) {
    h.update(|_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    });
    h.key("cmd-a");
    h.key("cmd-v");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), text));
}

fn wait_refs_queued(h: &mut Check, reader: gpui::EntityId, expected: &[PdfFocus]) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        h.advance(5);
        let ready = h.update(|app, _, _| {
            let panel = &app.pdf.readers[&reader].panel;
            panel.notes.references.len() == expected.len()
                && panel
                    .notes
                    .references
                    .iter()
                    .all(|citation| expected.contains(&citation.focus))
                && panel.notes.measuring()
        });
        if ready {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "PDF citations did not publish and queue measurement"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(super) fn combined_citations(output: Option<PathBuf>, root: &Path) {
    use super::super::highlights::Line;
    use lopdf::Document;

    const PAGES: usize = 72;
    const CITED: usize = 70;

    fs::create_dir_all(root).unwrap();
    let path = root.join(PDF);
    let original = fixture::document("A clear night", PAGES, false);
    fs::write(&path, &original).unwrap();
    let source = Source::probe(path.clone(), fs::File::open(&path).unwrap()).unwrap();
    let (primary, early_extra, late_extra, changed_early, broken_focus) =
        objc2::rc::autoreleasepool(|_| {
            let book = engine::Book::open(&source).unwrap();
            let derive = |index: usize, query: &str| {
                let text = book.text(index).unwrap();
                let marks = book.find(index, &engine::query(query).unwrap(), 1).unwrap();
                let region = geometry::Quad::from_rect(marks[0].rects[0]);
                let span = text.covered(&[region]).unwrap();
                (
                    text.reference(span),
                    text.quads(span, false),
                    text.quads(span, true),
                )
            };
            let primary = (0..CITED)
                .map(|page| derive(page, "Record the time and place"))
                .collect::<Vec<_>>();
            let early_extra = derive(0, "three bright stars");
            let late_extra = derive(CITED - 1, "Sketch the brightest points");
            let changed_early = derive(5, "Give your eyes a few minutes");
            let broken_focus = PdfFocus::Selection {
                start: (5, 0),
                end: (5, 888),
            };
            (
                primary,
                early_extra,
                late_extra,
                changed_early,
                broken_focus,
            )
        });

    let mut doc = Document::load_mem(&original).unwrap();
    add_highlight_annotation(&mut doc, 5, &primary[5].1, "Early offscreen mark");
    add_highlight_annotation(&mut doc, 69, &primary[69].1, "Late offscreen mark");
    let mut annotated = Vec::new();
    doc.save_to(&mut annotated).unwrap();
    fs::write(&path, &annotated).unwrap();

    let link =
        |page: u64, focus: &PdfFocus| PdfReference::passage_link(PDF, page, Some(focus)).unwrap();
    let mut source_note = String::from("# Field notes\n\n");
    for (index, (focus, _, _)) in primary.iter().enumerate() {
        source_note.push_str(&format!(
            "P{} {}\n\n",
            index + 1,
            link(index as u64 + 1, focus)
        ));
    }
    source_note.push_str(&format!("Early extra {}\n\n", link(1, &early_extra.0)));
    source_note.push_str(&format!(
        "Late extra {}\n\n",
        link(CITED as u64, &late_extra.0)
    ));
    source_note.push_str(&format!("Broken {}\n", link(6, &broken_focus)));
    let note = root.join("Reading.md");
    fs::write(&note, &source_note).unwrap();

    let mut h = Check::new(output, 1350., 796.);
    h.choose(root);
    h.row("Reading.md");
    let note_tab = h.update(|app, _, _| app.editor.entity_id());
    h.key("cmd-\\");
    h.row(PDF);
    page(&mut h, 1);
    let reader = h.update(|app, _, _| app.editor.entity_id());
    action(&mut h, Action::Highlights);
    settle(&mut h);

    let (early_id, late_id) = h.update(|app, _, _| {
        let r = &app.pdf.readers[&reader];
        let visible = r.layout.as_ref().unwrap().visible();
        assert!(
            !visible.contains(&5) && !visible.contains(&69),
            "cited annotation pages must be offscreen: {visible:?}"
        );
        assert!(r.panel.open);
        let panel = &r.panel;
        assert_eq!(panel.notes.references.len(), 73);
        assert_eq!(
            sorted_notes(&panel.notes.lines),
            (0..73).collect::<Vec<_>>()
        );
        assert_eq!(panel.notes.quotes.len(), CITED);
        for page in 0..CITED {
            assert!(
                panel.notes.quotes.contains_key(&page),
                "missing quoted page {page}"
            );
        }
        let rows = panel.rows.as_ref().expect("embedded highlight rows");
        assert_eq!(rows.len(), 2);
        let early = rows
            .iter()
            .find(|row| row.page == 5 && row.title == "Early offscreen mark")
            .expect("early embedded highlight");
        let late = rows
            .iter()
            .find(|row| row.page == 69 && row.title == "Late offscreen mark")
            .expect("late embedded highlight");
        assert_ne!(early.id, late.id);

        let page5 = &panel.notes.quotes[&5];
        assert_eq!(page5.len(), 1);
        assert_eq!(page5[0].focus, primary[5].0);
        assert_eq!(page5[0].quads, primary[5].2);
        assert_eq!(page5[0].stored, Some(early.id));

        let page69 = &panel.notes.quotes[&69];
        assert_eq!(page69.len(), 2);
        let matched = page69
            .iter()
            .find(|quote| quote.focus == primary[69].0)
            .unwrap();
        assert_eq!(matched.quads, primary[69].2);
        assert_eq!(matched.stored, Some(late.id));
        let unresolved = page69
            .iter()
            .find(|quote| quote.focus == late_extra.0)
            .unwrap();
        assert_eq!(unresolved.quads, late_extra.2);
        assert_eq!(unresolved.stored, None);

        let page0 = &panel.notes.quotes[&0];
        assert_eq!(page0.len(), 2);
        let matched = page0
            .iter()
            .find(|quote| quote.focus == primary[0].0)
            .unwrap();
        assert_eq!(matched.quads, primary[0].2);
        assert_eq!(matched.stored, None);
        let unresolved = page0
            .iter()
            .find(|quote| quote.focus == early_extra.0)
            .unwrap();
        assert_eq!(unresolved.quads, early_extra.2);
        assert_eq!(unresolved.stored, None);

        for (page, primary) in primary.iter().enumerate().take(CITED) {
            if matches!(page, 0 | 5 | 69) {
                continue;
            }
            let quotes = &panel.notes.quotes[&page];
            assert_eq!(quotes.len(), 1, "page {page}");
            assert_eq!(quotes[0].focus, primary.0);
            assert_eq!(quotes[0].quads, primary.2);
            assert_eq!(quotes[0].stored, None);
        }

        let broken = panel
            .notes
            .references
            .iter()
            .position(|citation| citation.focus == broken_focus)
            .expect("unresolved range reference");
        assert_eq!(panel.notes.references[broken].page, 5);
        assert!(panel.notes.lines.contains(&Line::Selection(broken)));
        assert!(
            panel
                .notes
                .quotes
                .values()
                .flatten()
                .all(|quote| quote.focus != broken_focus)
        );
        assert!(panel.notes.lines.contains(&Line::Stored(0)));
        assert!(panel.notes.lines.contains(&Line::Stored(1)));
        assert_eq!(panel.notes.lines.len(), 146);
        assert!(
            app.pdf.pages.keys().all(|key| key.index < 5),
            "offscreen annotation reads must not populate the raster cache: {:?}",
            app.pdf
                .pages
                .keys()
                .map(|key| (key.index, key.width))
                .collect::<Vec<_>>()
        );
        (early.id, late.id)
    });

    let source = h.update(|app, _, _| app.pdf.readers[&reader].source.clone());
    let (text_before, render_before, docs_before, snapshot_before) =
        book_stats(&mut h, source.clone());
    assert_eq!(
        docs_before, 2,
        "70 distinct pages recycle the JS document once"
    );
    assert_eq!(snapshot_before, fs::metadata(&path).unwrap().len());
    assert_eq!(text_before, (0..CITED).collect::<Vec<_>>());
    let width_one = render_before
        .iter()
        .filter(|&&(_, width)| width == 1)
        .map(|&(page, _)| page)
        .collect::<Vec<_>>();
    assert!(
        width_one.iter().all(|&page| page < CITED),
        "annotation reads must stay on cited pages: {width_one:?}"
    );
    assert!(
        width_one.contains(&5) && width_one.contains(&69),
        "offscreen annotated pages must be read on the worker: {width_one:?}"
    );

    let snapshot = |h: &mut Check| {
        h.update(|app, _, _| {
            let p = &app.pdf.readers[&reader].panel;
            let refs = p
                .notes
                .references
                .iter()
                .map(|c| (c.page, c.focus.clone()))
                .collect::<Vec<_>>();
            let mut quotes = p
                .notes
                .quotes
                .iter()
                .map(|(&page, quotes)| {
                    let quotes = quotes
                        .iter()
                        .map(|q| (q.focus.clone(), q.stored, q.quads.clone()))
                        .collect::<Vec<_>>();
                    (page, quotes)
                })
                .collect::<Vec<_>>();
            quotes.sort_by_key(|(page, _)| *page);
            (
                p.notes.lines.clone(),
                refs,
                quotes,
                p.rows.as_ref().map(Vec::len),
            )
        })
    };
    let initial = snapshot(&mut h);
    h.update(|app, w, cx| {
        app.select_tab(reader, true, w, cx);
        app.pdf_jump(reader, 5, cx);
    });
    page(&mut h, 6);
    assert_eq!(snapshot(&mut h), initial);
    h.update(|app, _, cx| app.pdf_jump(reader, 69, cx));
    page(&mut h, 70);
    assert_eq!(snapshot(&mut h), initial);
    h.update(|app, _, cx| app.pdf_jump(reader, 0, cx));
    page(&mut h, 1);
    assert_eq!(snapshot(&mut h), initial);

    // The early page was evicted from the 16-page text LRU and the JS document
    // recycled after 64 distinct pages. Remeasure it with a fresh selection
    // while the late primary target still resolves to its stored mark.
    h.update(|app, w, cx| app.select_tab(note_tab, true, w, cx));
    let changed_note = format!(
        "# Field notes\n\nEarly {}\n\nLate {}\n",
        link(6, &changed_early.0),
        link(CITED as u64, &primary[69].0)
    );
    replace_draft(&mut h, &changed_note);
    settle(&mut h);
    h.update(|app, _, _| {
        let panel = &app.pdf.readers[&reader].panel;
        assert_eq!(panel.notes.references.len(), 2);
        assert_eq!(panel.notes.quotes.len(), 2);
        let early = &panel.notes.quotes[&5];
        assert_eq!(early.len(), 1);
        assert_eq!(early[0].focus, changed_early.0);
        assert_eq!(early[0].quads, changed_early.2);
        assert_eq!(early[0].stored, None);
        let late = &panel.notes.quotes[&69];
        assert_eq!(late.len(), 1);
        assert_eq!(late[0].focus, primary[69].0);
        assert_eq!(late[0].quads, primary[69].2);
        assert_eq!(late[0].stored, Some(late_id));
        assert_eq!(panel.rows.as_ref().unwrap().len(), 2);
        assert_eq!(sorted_notes(&panel.notes.lines), vec![0, 1]);
        assert_eq!(panel.notes.lines.len(), 5);
    });
    let source = h.update(|app, _, _| app.pdf.readers[&reader].source.clone());
    let (text_after, _, docs_after, snapshot_after) = book_stats(&mut h, source);
    assert_eq!(
        docs_after, 2,
        "re-reading an evicted page reuses the session"
    );
    assert_eq!(snapshot_after, fs::metadata(&path).unwrap().len());
    assert_eq!(&text_after[text_before.len()..], &[5, 69]);

    // A draft edit while an older measurement is blocked must not publish its
    // quotes or stored grouping after the newer draft has replaced the targets.
    settle(&mut h);
    let source = h.update(|app, _, _| app.pdf.readers[&reader].source.clone());
    let blocker = Blocker::start(&mut h, source);
    let stale_note = format!(
        "# Field notes\n\nEarly {}\n\nLate {}\n",
        link(6, &primary[5].0),
        link(CITED as u64, &primary[69].0)
    );
    replace_draft(&mut h, &stale_note);
    wait_refs_queued(
        &mut h,
        reader,
        &[primary[5].0.clone(), primary[69].0.clone()],
    );
    h.update(|app, _, _| {
        let panel = &app.pdf.readers[&reader].panel;
        assert_eq!(panel.notes.references.len(), 2);
        assert!(
            panel.notes.quotes.is_empty(),
            "the blocked measurement must not publish yet"
        );
    });
    let replacement_note = format!(
        "# Field notes\n\nFresh {}\n\nExtra {}\n",
        link(6, &changed_early.0),
        link(CITED as u64, &late_extra.0)
    );
    replace_draft(&mut h, &replacement_note);
    wait_refs_queued(
        &mut h,
        reader,
        &[changed_early.0.clone(), late_extra.0.clone()],
    );
    h.update(|app, _, _| {
        let panel = &app.pdf.readers[&reader].panel;
        assert_eq!(panel.notes.references.len(), 2);
        assert!(panel.notes.quotes.is_empty());
    });
    blocker.release();
    settle(&mut h);
    for _ in 0..4 {
        h.advance(10);
    }
    settle(&mut h);
    h.update(|app, _, _| {
        let panel = &app.pdf.readers[&reader].panel;
        assert_eq!(panel.notes.references.len(), 2);
        assert_eq!(panel.notes.quotes.len(), 2);
        let mut pages = panel.notes.quotes.keys().copied().collect::<Vec<_>>();
        pages.sort();
        assert_eq!(pages, vec![5, 69]);
        let early = &panel.notes.quotes[&5];
        assert_eq!(early.len(), 1);
        assert_eq!(early[0].focus, changed_early.0);
        assert_eq!(early[0].quads, changed_early.2);
        assert_eq!(early[0].stored, None);
        let late = &panel.notes.quotes[&69];
        assert_eq!(late.len(), 1);
        assert_eq!(late[0].focus, late_extra.0);
        assert_eq!(late[0].quads, late_extra.2);
        assert_eq!(late[0].stored, None);
        assert!(panel.notes.quotes.values().flatten().all(|quote| {
            quote.focus != primary[5].0
                && quote.focus != primary[69].0
                && quote.stored != Some(early_id)
                && quote.stored != Some(late_id)
        }));
        assert_eq!(sorted_notes(&panel.notes.lines), vec![0, 1]);
        assert_eq!(panel.notes.lines.len(), 6);
    });

    // Replacing the document while a measurement is blocked must clear stale
    // stored IDs and remeasure the same selection references without annotations.
    settle(&mut h);
    let old_stamp = h.update(|app, _, _| app.pdf.readers[&reader].source.stamp);
    let source = h.update(|app, _, _| app.pdf.readers[&reader].source.clone());
    let blocker = Blocker::start(&mut h, source);
    let old_note = format!(
        "# Field notes\n\nEarly {}\n\nLate {}\n",
        link(6, &primary[5].0),
        link(CITED as u64, &primary[69].0)
    );
    replace_draft(&mut h, &old_note);
    wait_refs_queued(
        &mut h,
        reader,
        &[primary[5].0.clone(), primary[69].0.clone()],
    );
    h.update(|app, _, _| {
        let panel = &app.pdf.readers[&reader].panel;
        assert_eq!(panel.notes.references.len(), 2);
        assert!(panel.notes.quotes.is_empty());
    });
    let replacement = fixture::document("A clear night", PAGES, false);
    h.update(|app, w, cx| {
        fs::write(&path, &replacement).unwrap();
        app.check_pdfs(|candidate| candidate == path, w, cx);
    });
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(2));
        h.advance(5);
    }
    blocker.release();
    settle(&mut h);
    for _ in 0..4 {
        h.advance(10);
    }
    settle(&mut h);
    h.update(|app, _, _| {
        let r = &app.pdf.readers[&reader];
        assert_eq!(r.source.stamp, Stamp::current(&path).unwrap());
        assert_ne!(r.source.stamp, old_stamp);
        let panel = &r.panel;
        assert!(panel.open);
        assert_eq!(panel.notes.references.len(), 2);
        assert_eq!(panel.notes.references[0].page, 5);
        assert_eq!(panel.notes.references[1].page, 69);
        assert!(panel.rows.as_ref().expect("rows after reload").is_empty());
        assert!(
            !panel
                .notes
                .lines
                .iter()
                .any(|line| matches!(line, Line::Stored(_)))
        );
        assert_eq!(panel.notes.quotes.len(), 2);
        let early = &panel.notes.quotes[&5];
        assert_eq!(early.len(), 1);
        assert_eq!(early[0].focus, primary[5].0);
        assert_eq!(early[0].quads, primary[5].2);
        assert_eq!(early[0].stored, None);
        let late = &panel.notes.quotes[&69];
        assert_eq!(late.len(), 1);
        assert_eq!(late[0].focus, primary[69].0);
        assert_eq!(late[0].quads, primary[69].2);
        assert_eq!(late[0].stored, None);
        assert!(
            panel
                .notes
                .references
                .iter()
                .all(|citation| matches!(citation.focus, PdfFocus::Selection { .. }))
        );
        assert_eq!(sorted_notes(&panel.notes.lines), vec![0, 1]);
        assert_eq!(panel.notes.lines.len(), 4);
    });

    let final_snapshot = snapshot(&mut h);
    h.update(|app, w, cx| {
        app.select_tab(reader, true, w, cx);
        app.pdf_jump(reader, 5, cx);
    });
    page(&mut h, 6);
    assert_eq!(snapshot(&mut h), final_snapshot);
    h.update(|app, _, cx| app.pdf_jump(reader, 69, cx));
    page(&mut h, 70);
    assert_eq!(snapshot(&mut h), final_snapshot);
    h.update(|app, _, cx| app.pdf_jump(reader, 0, cx));
    page(&mut h, 1);
    assert_eq!(snapshot(&mut h), final_snapshot);

    let source = h.update(|app, _, _| app.pdf.readers[&reader].source.clone());
    let (text_final, render_final, docs_final, snapshot_final) = book_stats(&mut h, source);
    assert_eq!(docs_final, 1);
    assert_eq!(snapshot_final, replacement.len() as u64);
    assert_eq!(text_final, vec![5, 69]);
    let width_one = render_final
        .iter()
        .filter(|&&(_, width)| width == 1)
        .map(|&(page, _)| page)
        .collect::<Vec<_>>();
    assert_eq!(width_one, vec![5, 69]);
    assert_eq!(fs::read_to_string(&note).unwrap(), source_note);
    assert_eq!(fs::read(&path).unwrap(), replacement);
    println!(
        "Passed 72-page combined citation LRU/recycle, session reuse, offscreen annotation cache isolation, early remeasurement, stale draft and document replacement."
    );
}

fn sorted_notes(lines: &[super::super::highlights::Line]) -> Vec<usize> {
    let mut notes = lines
        .iter()
        .filter_map(|line| match line {
            super::super::highlights::Line::Note(index) => Some(*index),
            _ => None,
        })
        .collect::<Vec<_>>();
    notes.sort();
    notes
}

fn live_citations(output: Option<PathBuf>, root: &Path, link: &str) {
    fs::create_dir_all(root).unwrap();
    let path = root.join(PDF);
    let bytes = fixture::document("A clear night", 2, false);
    fs::write(&path, &bytes).unwrap();
    let note = root.join("Reading.md");
    let source = format!("# Field notes\n\nSee {link}\n");
    fs::write(&note, &source).unwrap();
    let mut h = Check::new(output, 1350., 796.);
    h.choose(root);
    h.row("Reading.md");
    let editor = h.update(|app, _, _| app.editor.entity_id());
    h.key("cmd-\\");
    h.row(PDF);
    page(&mut h, 1);
    let (reader, position) = h.update(|app, _, _| {
        (
            app.editor.entity_id(),
            app.file.pdf.as_ref().unwrap().position,
        )
    });
    let verify = |h: &mut Check, visible: bool| {
        settle(h);
        h.update(|app, _, _| {
            let r = &app.pdf.readers[&reader];
            assert!(!r.panel.open && r.panel.rows.is_none());
            assert_eq!(r.panel.notes.references.len(), usize::from(visible));
            let hit = r.panel.notes.quotes.get(&0).and_then(|q| q.first());
            assert_eq!(hit.is_some(), visible);
            assert_eq!(
                app.tab_file(reader).pdf.as_ref().unwrap().position,
                position
            );
            hit.map(|q| q.quads[0].center())
        })
    };
    let (x, y) = verify(&mut h, true).unwrap();
    h.capture("pdf-derived.png");
    hit(&mut h, x, y);
    action(&mut h, Action::Markup(Tool::Copy));
    assert_eq!(text(&mut h), link);
    h.update(|app, w, cx| app.select_tab(editor, true, w, cx));
    let paste = |h: &mut Check, value: &str| {
        h.update(|_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(value.to_string())));
        h.key("cmd-a");
        h.key("cmd-v");
    };
    paste(&mut h, "Citation removed");
    verify(&mut h, false);
    paste(&mut h, &format!("Here {link}"));
    paste(&mut h, "One more change");
    paste(&mut h, &format!("Current text {link}"));
    verify(&mut h, true);
    h.update(|app, _, _| {
        assert!(app.dirty);
        assert!(
            app.pdf.readers[&reader].panel.notes.references[0]
                .excerpt
                .contains("Current text")
        );
    });
    assert_eq!(fs::read_to_string(note).unwrap(), source);
    assert_eq!(fs::read(path).unwrap(), bytes);
    println!(
        "Passed closed-panel selection overlays, copy and rapid unsaved note changes with unchanged PDF position."
    );
}

pub(super) fn backlinks(output: Option<PathBuf>, root: &Path) {
    fs::create_dir_all(root.join("A")).unwrap();
    fs::create_dir_all(root.join("B")).unwrap();
    let path = root.join(PDF);
    let original = fixture::document("A clear night", 3, false);
    fs::write(&path, &original).unwrap();
    let source = Source::probe(path.clone(), fs::File::open(&path).unwrap()).unwrap();
    let focus = objc2::rc::autoreleasepool(|_| {
        let book = engine::Book::open(&source).unwrap();
        let text = book.text(0).unwrap();
        let marks = book
            .find(0, &engine::query("three bright stars").unwrap(), 1)
            .unwrap();
        let span = text
            .covered(&[geometry::Quad::from_rect(marks[0].rects[0])])
            .unwrap();
        text.reference(span)
    });
    let link = PdfReference::passage_link(PDF, 1, Some(&focus)).unwrap();
    let note = format!("# Field notes\r\n\r\n{link} and {link}\r\n{link}");
    fs::write(root.join("A/Reading.md"), &note).unwrap();
    fs::write(root.join("B/Reading.md"), &link).unwrap();
    let mut h = Check::new(output, 1350., 796.);
    h.choose(root);
    h.row(PDF);
    page(&mut h, 1);
    let (reader, (x, y)) = h.update(|app, _, _| {
        let id = app.editor.entity_id();
        let p = &app.pdf.readers[&id].panel;
        assert!(!p.open);
        assert_eq!(p.notes.references.len(), 4);
        assert_eq!(
            p.notes.label(app, 0),
            ("A/Reading".into(), Some("Line 3 (1)".into()))
        );
        assert_eq!(
            p.notes.label(app, 1),
            ("A/Reading".into(), Some("Line 3 (2)".into()))
        );
        assert_eq!(
            p.notes.label(app, 2),
            ("A/Reading".into(), Some("Line 4".into()))
        );
        assert_eq!(p.notes.label(app, 3), ("B/Reading".into(), None));
        (id, p.notes.quotes[&0][0].quads[0].center())
    });
    hit(&mut h, x, y);
    let rect = picker(&mut h, |picker| picker.bounds.get());
    h.capture("pdf-backlinks.png");
    // Open the second occurrence on the same line in the first note.
    h.click(
        rect.center().x.into(),
        f32::from(rect.bottom()) - 4. - 2.5 * 28.,
    );
    settle(&mut h);
    h.update(|app, _, cx| {
        assert_eq!(app.tabs.panes.len(), 2);
        assert_eq!(app.tabs.panes[0].active, reader);
        assert_eq!(
            app.explorer.current.as_deref(),
            Some(Path::new("A/Reading.md"))
        );
        assert_eq!(
            app.editor.read(cx).input.range().start,
            note.match_indices(&link).nth(1).unwrap().0
        );
        assert!(app.pdf.readers[&reader].picker.is_none());
    });
    h.capture("pdf-open-backlink.png");
    assert_eq!(fs::read(path).unwrap(), original);
    assert_eq!(fs::read_to_string(root.join("A/Reading.md")).unwrap(), note);
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests {
    #[test]
    fn heavy_page_keeps_every_backlink_when_the_painted_overlay_is_full() {
        use super::{
            Action, Check, PDF, PdfReference, Source, action, engine, fixture, fs, page, settle,
        };

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join(PDF);
        fs::write(&path, fixture::document("A clear night", 2, false)).unwrap();
        let source = Source::probe(path.clone(), fs::File::open(&path).unwrap()).unwrap();
        let links = objc2::rc::autoreleasepool(|_| {
            let book = engine::Book::open(&source).unwrap();
            let text = book.text(0).unwrap();
            (0..text.glyph_count())
                .flat_map(|last| (0..=last).map(move |first| (first, last)))
                .filter_map(|(first, last)| text.span(first, last))
                .take(4100)
                .map(|span| {
                    PdfReference::passage_link(PDF, 1, Some(&text.reference(span))).unwrap()
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        });
        fs::write(root.join("Notes.md"), links).unwrap();
        let mut h = Check::new(None, 1150., 800.);
        h.choose(&root);
        h.row(PDF);
        page(&mut h, 1);
        action(&mut h, Action::Highlights);
        settle(&mut h);
        h.update(|app, _, _| {
            let notes = &app.pdf.readers[&app.editor.entity_id()].panel.notes;
            assert_eq!(notes.references.len(), 4100);
            assert_eq!(notes.lines.len(), 8200);
            assert!(!notes.incomplete && notes.geometry_limited);
            let quads = notes.quotes[&0]
                .iter()
                .map(|q| q.quads.len())
                .sum::<usize>();
            assert!((1..=4_000).contains(&quads));
        });
    }

    #[test]
    fn slow_passages_show_progress_and_staying_cancels_the_late_result() {
        use super::{Action, Blocker, Check, PDF, PdfReference, fixture, fs, page, settle};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join(PDF), fixture::document("A clear night", 3, false)).unwrap();
        let mut h = Check::new(None, 1150., 800.);
        h.choose(&root);
        h.row(PDF);
        page(&mut h, 1);
        let id = h.update(|app, _, _| app.editor.entity_id());
        let source = h.update(|app, _, _| app.pdf.readers[&id].source.clone());
        let blocker = Blocker::start(&mut h, source);
        let reference = PdfReference::parse("Night%20sky.pdf#page=1&selection=0,0,0,5").unwrap();
        h.update(|app, _, cx| app.pdf_reference(id, reference.clone(), cx));
        h.draw();
        h.advance(190);
        h.update(|app, _, _| {
            let passage = &app.pdf.readers[&id].passage;
            assert!(passage.locating.is_some() && passage.message().is_none());
        });
        h.advance(11);
        h.update(|app, w, cx| {
            let passage = &app.pdf.readers[&id].passage;
            assert_eq!(passage.message(), Some("Opening the linked page…"));
            app.pdf_action(id, Action::Stay, w, cx);
            assert!(!app.pdf.readers[&id].passage.active());
        });
        blocker.release();
        settle(&mut h);
        h.advance(400);
        h.update(|app, _, cx| {
            let passage = &app.pdf.readers[&id].passage;
            assert!(passage.message().is_none() && !passage.active());
            app.pdf_reference(id, reference, cx);
        });
        settle(&mut h);
        h.advance(400);
        h.update(|app, _, _| {
            let passage = &app.pdf.readers[&id].passage;
            assert!(passage.linked.is_some() && passage.message().is_none());
        });
    }

    #[test]
    fn popup_backlinks_disambiguate_duplicate_titles_and_same_line_mentions() {
        let dir = tempfile::tempdir().unwrap();
        super::backlinks(None, &dir.path().canonicalize().unwrap());
    }

    #[test]
    fn offscreen_citations_group_and_scroll() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("Offscreen");
        super::offscreen_citations(None, &root);
    }

    #[test]
    fn combined_citations_lru_recycle_and_stale_results() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("Combined");
        super::combined_citations(None, &root);
    }

    #[test]
    fn comment_draft_survives_rename_and_saves_to_the_new_path() {
        use super::{Check, PDF, click, comment, drag_heading, fixture, fs, page, picker, settle};
        use gpui::Focusable;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let bytes = fixture::document("A clear night", 4, false);
        fs::write(root.join(PDF), &bytes).unwrap();
        let mut h = Check::new(None, 1230., 806.);
        h.choose(&root);
        h.row(PDF);
        page(&mut h, 1);
        drag_heading(&mut h);
        click(&mut h, 289., 20.);
        comment(&mut h, "Keep this draft");
        h.key("ctrl-cmd-e");
        h.key("f2");
        h.query("Moved");
        h.key("enter");
        settle(&mut h);
        let moved = root.join("Moved.pdf");
        assert_eq!(fs::read(&moved).unwrap(), bytes);
        h.update(|app, w, cx| {
            let field = app.pdf.readers[&app.editor.entity_id()]
                .comment()
                .expect("draft after rename");
            assert_eq!(field.read(cx).input.text(), "Keep this draft");
            w.focus(&field.focus_handle(cx), cx);
        });
        h.key("cmd-enter");
        settle(&mut h);
        assert!(!root.join(PDF).exists());
        assert_ne!(fs::read(&moved).unwrap(), bytes);
        picker(&mut h, |p| {
            assert_eq!(p.hit().unwrap().comment, "Keep this draft")
        });
    }
}
