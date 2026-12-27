//! Projection checks use CodeMirror's actual decorations, including the
//! differences between parser ranges, hidden bytes and interactive widgets.
use obim_native_editor::{
    Affinity, Session,
    markdown::{DisplayLine, Kind, Markdown, Style},
};
use serde::Deserialize;
use std::{collections::BTreeMap, ops::Range};

type Fact = (String, usize, usize, String);
#[derive(Deserialize)]
struct Variant {
    values: Vec<Fact>,
    selections: Vec<[usize; 2]>,
    edit: Option<ResourceEdit>,
}
#[derive(Debug, PartialEq, Deserialize)]
struct ResourceEdit {
    range: [usize; 2],
    destination: String,
    image: bool,
    wiki: bool,
    close: bool,
}
#[derive(Deserialize)]
struct Case {
    kind: String,
    source: String,
    variants: Vec<Variant>,
}

fn normalized(facts: &[Fact]) -> Vec<Fact> {
    let mut result = vec![];
    for (name, a, b, text) in facts {
        if name == "hide" {
            // Adjacent and overlapping mark decorations can be represented
            // by a single blank run over the same source bytes.
            for at in *a..*b {
                result.push((name.clone(), at, at + 1, String::new()));
            }
        } else {
            result.push((name.clone(), *a, *b, text.clone()));
        }
    }
    result.sort();
    result.dedup();
    result
}

fn facts(doc: &Markdown, marks: bool, selection: Range<usize>) -> Vec<Fact> {
    let mut actual = vec![];
    let mut targets = BTreeMap::<usize, Range<usize>>::new();
    if marks {
        for h in doc.outline() {
            let end = if h.underline.is_some() {
                doc.lines[h.lines.end - 2].range.end
            } else {
                h.syntax.end
            };
            actual.push(("heading".into(), h.syntax.start, end, h.level.to_string()));
        }
    }
    for (index, line) in doc.lines.iter().enumerate() {
        let view = DisplayLine::project(doc, index, line.range.clone(), &selection, |_| true);
        if marks {
            for change in &view.changes {
                if change.display.is_empty() {
                    actual.push((
                        "hide".into(),
                        change.source.start,
                        change.source.end,
                        String::new(),
                    ));
                }
            }
            continue;
        }
        for deco in &view.decorations {
            if deco.style != Style::Destination {
                continue;
            }
            let start = view.to_source(deco.display.start, Affinity::Right);
            let mut end = view.to_source(deco.display.end, Affinity::Left);
            let &id = line
                .spans
                .iter()
                .filter(|&&id| {
                    let s = &doc.spans[id];
                    matches!(s.kind, Kind::Link { .. })
                        && s.range.start <= start
                        && s.range.end >= end
                })
                .min_by_key(|&&id| doc.spans[id].range.len())
                .expect("target within a link or image");
            // GPUI shapes paragraphs without their final line ending. A
            // continuing destination also owns that break in editor coordinates.
            if end == line.range.end {
                let active = obim_native_editor::Selection::range(selection.start, selection.end);
                let target = doc.resource_target(id, &[active]).unwrap();
                if target.range.end > end {
                    end += doc.ending(index).len();
                }
            }
            targets
                .entry(id)
                .and_modify(|r| {
                    r.start = r.start.min(start);
                    r.end = r.end.max(end);
                })
                .or_insert(start..end);
        }
        for &id in &line.spans {
            let span = &doc.spans[id];
            let Kind::Link {
                destination, image, ..
            } = &span.kind
            else {
                continue;
            };
            let preview = if *image {
                view.changes.iter().any(|c| c.object == Some(id))
            } else {
                view.changes
                    .iter()
                    .any(|c| c.source.start == span.range.start && c.display.is_empty())
                    && view.changes.iter().any(|c| {
                        c.source.start < span.range.end
                            && c.source.end >= span.range.end
                            && c.display.is_empty()
                    })
            };
            if preview {
                if !image {
                    let label = doc.link_text(span);
                    actual.push((
                        "label".into(),
                        span.range.start,
                        span.range.end,
                        label.into(),
                    ));
                }
                actual.push((
                    if *image { "image" } else { "link" }.into(),
                    span.range.start,
                    span.range.end,
                    destination.clone(),
                ));
            }
        }
    }
    for range in targets.values() {
        actual.push(("target".into(), range.start, range.end, String::new()));
    }
    normalized(&actual)
}

fn objects(doc: &Markdown, selection: Range<usize>) -> Vec<Fact> {
    let mut actual = vec![];
    let active = |r: &Range<usize>| selection.start <= r.end && selection.end >= r.start;
    for (id, span) in doc.spans.iter().enumerate() {
        let Some(eq) = doc.equation(id) else {
            continue;
        };
        let r = eq.range;
        if active(&span.range) {
            actual.push((
                "mark".into(),
                span.range.start,
                span.content.start,
                String::new(),
            ));
            actual.push((
                "mark".into(),
                span.content.end,
                span.range.end,
                String::new(),
            ));
            if eq.display {
                actual.push(("live".into(), r.end, r.end, eq.expression.into()));
            }
        } else {
            let kind = if eq.block {
                "block"
            } else if eq.display {
                "display"
            } else {
                "inline"
            };
            actual.push((kind.into(), r.start, r.end, eq.expression.into()));
            actual.push((
                "pick".into(),
                eq.selection.start,
                eq.selection.end,
                String::new(),
            ));
        }
    }
    for id in 0..doc.code.len() {
        if let Some(d) = doc.diagram(id)
            && !active(&d.range)
        {
            actual.push((
                "diagram".into(),
                d.range.start,
                d.range.end,
                d.source.to_owned(),
            ));
            actual.push(("pick".into(), d.caret, d.caret, d.depth.to_string()));
        }
    }
    normalized(&actual)
}

#[test]
fn markers_widgets_and_destinations_match_obim() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("data/markdown-preview.json")).unwrap();
    let mut errors = Vec::new();
    let mut comparisons = 0;
    for (i, c) in cases.iter().enumerate() {
        let doc = Markdown::parse(&Session::new("source".into(), &c.source).snapshot());
        let mut reported = false;
        for variant in &c.variants {
            let expected = normalized(&variant.values);
            for &[a, b] in &variant.selections {
                comparisons += 1;
                let actual = if c.kind == "objects" {
                    objects(&doc, a.min(b)..a.max(b))
                } else {
                    facts(&doc, c.kind == "marks", a.min(b)..a.max(b))
                };
                let selection = obim_native_editor::Selection::range(a, b);
                let edit = doc
                    .resource_at(selection)
                    .filter(|r| r.inside)
                    .map(|r| ResourceEdit {
                        range: [r.range.start, r.range.end],
                        destination: r.destination.to_owned(),
                        wiki: r.wiki,
                        image: r.image,
                        close: r.wiki && !r.closed,
                    });
                if c.kind == "resources" && edit != variant.edit && !reported {
                    errors.push(format!(
                        "#{i} {:?} at {a},{b}: {edit:?} expected {:?}",
                        c.source, variant.edit
                    ));
                    reported = true;
                }
                if actual != expected && !reported {
                    errors.push(format!(
                        "#{i} {:?} at {a},{b}: {actual:?} expected {expected:?}",
                        c.source
                    ));
                    reported = true;
                }
            }
        }
    }
    assert!(
        errors.is_empty(),
        "{} cases differ over {} comparisons\n{}",
        errors.len(),
        comparisons,
        errors.join("\n")
    );
    println!(
        "{comparisons} preview comparisons passed across {} documents",
        cases.len()
    );
}
