use super::*;
use obim_pdf::{
    annotations::{Identity, Summary},
    citations::{Key, Line, group, measure, page_budget},
};
use std::collections::HashMap;

fn row(slot: usize) -> Summary {
    Summary {
        page: 0,
        id: Identity {
            slot,
            object: Some((10 + slot as u32, 0)),
        },
        color: 0,
        title: String::new(),
    }
}

#[test]
fn notes_follow_a_unique_stored_highlight_in_either_perimeter_order() {
    let doc = Document::new(Memory::default()).unwrap();
    let text = doc.text(0).unwrap();
    let range = text.span(0, 1).unwrap();
    let focus = text.reference(range);
    let checked = doc.quote_focus(0, &text, range).unwrap();
    let stored = row(0);
    let link = PdfFocus::Annotation(stored.id.reference().unwrap());
    let mut quads = text.quads(range, true);
    quads[0].0.swap(4, 6);
    quads[0].0.swap(5, 7);
    let hits = measure(
        &doc,
        0,
        &text,
        [focus.clone(), checked.clone(), focus.clone()],
        &[(stored.id, quads)],
        page_budget(0),
    );
    assert!(!hits.limited);
    assert_eq!(hits.quotes.len(), 2);
    assert!(
        hits.quotes
            .iter()
            .all(|q| q.stored == Some(stored.id) && !q.ambiguous)
    );
    let key = Key::stored(0, stored.id);
    let groups = group(
        &[stored],
        [(0, &focus), (0, &link), (0, &checked)],
        &HashMap::from([(0, hits.quotes)]),
    );
    assert_eq!(
        groups.lines,
        [Line::Stored(0), Line::Note(0), Line::Note(1), Line::Note(2)]
    );
    assert_eq!(&*groups.groups[&key], &[0, 1, 2]);
}

#[test]
fn a_closed_sidebar_still_groups_draft_links_for_the_saved_highlight_picker() {
    let doc = Document::new(Memory::default()).unwrap();
    let text = doc.text(0).unwrap();
    let span = text.span(0, 1).unwrap();
    let focus = text.reference(span);
    let id = row(0).id;
    let hits = measure(
        &doc,
        0,
        &text,
        [focus.clone()],
        &[(id, text.quads(span, true))],
        page_budget(0),
    );
    // The raster knows about the mark even before the sidebar asks for rows.
    let groups = group(&[], [(0, &focus)], &HashMap::from([(0, hits.quotes)]));
    assert_eq!(
        groups.groups.get(&Key::stored(0, id)).map(AsRef::as_ref),
        Some(&[0][..])
    );
}

#[test]
fn identical_marks_or_overlapping_bounds_do_not_misattribute_notes() {
    let doc = Document::new(Memory::default()).unwrap();
    let text = doc.text(0).unwrap();
    let range = text.span(0, 0).unwrap();
    let focus = text.reference(range);
    let stored = [row(0), row(1)];
    let quads = text.quads(range, true);
    let marks = stored.each_ref().map(|h| (h.id, quads.clone()));
    let hits = measure(&doc, 0, &text, [focus.clone()], &marks, page_budget(0));
    assert!(hits.quotes[0].ambiguous && hits.quotes[0].stored.is_none());
    let groups = group(&stored, [(0, &focus)], &HashMap::from([(0, hits.quotes)]));
    assert_eq!(
        groups.lines,
        [
            Line::Stored(0),
            Line::Stored(1),
            Line::Selection(0),
            Line::Note(0)
        ]
    );
    let mut shifted = quads[0];
    shifted.0[1] += 0.003;
    shifted.0[7] -= 0.003;
    assert_eq!(shifted.bounds(), quads[0].bounds());
    let hits = measure(
        &doc,
        0,
        &text,
        [focus],
        &[(stored[0].id, vec![shifted])],
        page_budget(0),
    );
    assert!(hits.quotes[0].stored.is_none());
}

#[test]
fn the_overlay_budget_never_truncates_the_backlink_list() {
    let doc = Document::new(Memory::default()).unwrap();
    let text = doc.text(0).unwrap();
    let targets = [
        text.reference(text.span(0, 0).unwrap()),
        text.reference(text.span(1, 2).unwrap()),
    ];
    let limited = measure(&doc, 0, &text, targets.clone(), &[], 1);
    assert!(limited.limited);
    assert_eq!(limited.quotes.len(), 1);
    assert_eq!(page_budget(usize::MAX), 0);
    let groups = group(
        &[],
        targets.iter().map(|target| (0, target)),
        &HashMap::from([(0, limited.quotes)]),
    );
    assert_eq!(
        groups.lines,
        [
            Line::Selection(0),
            Line::Note(0),
            Line::Selection(1),
            Line::Note(1)
        ]
    );
}
