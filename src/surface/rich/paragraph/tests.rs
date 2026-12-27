use super::{
    Affinity, Alignment, DARK, DisplayLine, Format, Ink, LIGHT, Layouts, Mark, Markdown, Paragraph,
    Range, Selection, Session, TextPoint, Type, has_padding, point, px, zoom,
};

fn displayed(doc: &Markdown, source: Range<usize>, caret: usize) -> DisplayLine {
    DisplayLine::project_objects(
        doc,
        doc.line_at(source.start),
        source,
        &Selection::caret(caret).into(),
        true,
        |_, _| None,
    )
}

fn shaped(view: DisplayLine, width: f32, layouts: &mut Layouts) -> Paragraph {
    Paragraph::shape(
        view,
        0.,
        0.,
        width,
        Format {
            hang: None,
            ty: Type::default(),
            align: Alignment::None,
            tokens: vec![],
            pictures: vec![],
        },
        layouts,
    )
    .unwrap()
}

#[test]
fn inline_code_has_one_fill_per_span_in_preview_and_editing() {
    let source = "Start\n\n`observations.md` `plan`";
    let doc = Markdown::parse(&Session::new("x".into(), source).snapshot());
    let mut layouts = Layouts::default();
    for caret in [0, source.find("observations").unwrap()] {
        let view = displayed(&doc, doc.lines[2].range.clone(), caret);
        let p = shaped(view, 450., &mut layouts);
        let row = p.layout.row(0);
        let spans = p.inline_code_intervals(&row).collect::<Vec<_>>();
        assert_eq!(spans.len(), 2);
        assert!(spans[0].1 < spans[1].0, "keep the intervening space clear");
        let start = p.view.text.find("observations.md").unwrap();
        let end = start + "observations.md".len();
        let content = (row.offset(start, false), row.offset(end, true));
        if caret == 0 {
            assert!(spans[0].0 < content.0 && spans[0].1 > content.1);
        } else {
            assert_eq!(spans[0], content, "leave revealed delimiters outside");
        }
    }
}

#[test]
fn inline_code_keeps_visual_gaps_and_soft_wrapped_rows() {
    // Bidi runs can arrive out of visual order, with unrelated text
    // between visual fragments of a single logical source span.
    let runs = vec![(16., 21.), (8., 12.), (1., 8.), (5., 10.), (14., 14.)];
    assert_eq!(super::join_code_runs(runs), [(1., 12.), (16., 21.)]);

    let source = "Start\n\n`north south east west`";
    let doc = Markdown::parse(&Session::new("x".into(), source).snapshot());
    let view = displayed(&doc, doc.lines[2].range.clone(), 0);
    let p = shaped(view, 88., &mut Layouts::default());
    assert!(p.layout.rows().len() > 1);
    for i in 0..p.layout.rows().len() {
        let row = p.layout.row(i);
        assert_eq!(p.inline_code_intervals(&row).count(), 1);
    }
}

#[test]
fn padded_code_and_links_preserve_source_hits_when_wrapped() {
    let source = "Start\n\nUse `sky-map` at [the site](https://example.org) or [[Sky atlas]].";
    let doc = Markdown::parse(&Session::new("x".into(), source).snapshot());
    let line = doc.lines[2].range.clone();
    let preview = displayed(&doc, line.clone(), 0);
    assert_eq!(preview.text.matches('\u{fffc}').count(), 6);
    assert_eq!(
        preview
            .decorations
            .iter()
            .filter(|d| d.style == Mark::LinkPreview { external: true })
            .count(),
        1
    );
    let plain = DisplayLine::project(&doc, 2, line.clone(), &(0..0), |_| false);
    assert_eq!(plain.text, "Use sky-map at the site or Sky atlas.");
    let mut layouts = Layouts::default();
    for width in [124., 660.] {
        let p = shaped(preview.clone(), width, &mut layouts);
        for term in ["sky-map", "the site", "Sky atlas"] {
            let at = source.find(term).unwrap() + 1;
            let position = p.position(TextPoint::new(at, Affinity::Right));
            let hit = p.hit(position + point(px(0.1), px(6.)));
            assert_eq!(hit.offset.0, at, "{term} at {width}");
            let revealed = displayed(&doc, line.clone(), at);
            assert!(revealed.text.contains(match term {
                "sky-map" => "`sky-map`",
                "the site" => "[the site](https://example.org)",
                _ => "[[Sky atlas]]",
            }));
        }
        let external = source.find("[the site]").unwrap()..source.find(" or").unwrap();
        let label = source.find("the site").unwrap();
        let width_of = |r| {
            p.text_bounds(r)
                .iter()
                .map(|b| zoom::base(b.size.width))
                .sum::<f32>()
        };
        assert!(width_of(external) > width_of(label..label + 8) + 10.);
    }
}

#[test]
fn padding_stays_local_to_each_table_cell_and_does_not_change_its_text() {
    let source = "Start\n\n| A | B |\n| --- | --- |\n| `clé` | [map](www.example.org) |\n";
    let doc = Markdown::parse(&Session::new("x".into(), source).snapshot());
    let mut layouts = Layouts::default();
    for (col, label) in [(0, "clé"), (1, "map")] {
        let cell = doc.tables[0].content(&doc, 4, col);
        let view = displayed(&doc, cell.clone(), 0);
        assert!(has_padding(&view.text));
        let p = shaped(view, 130., &mut layouts);
        let at = source.find(label).unwrap() + 1;
        let pos = p.position(TextPoint::new(at, Affinity::Right));
        assert_eq!(p.hit(pos + point(px(0.1), px(5.))).offset.0, at);
        let live = displayed(&doc, cell.clone(), at);
        assert_eq!(live.text, source[cell]);
    }
}

#[test]
fn single_line_measurements_can_be_reused_until_wrapping_is_required() {
    let source = "Large cell content";
    let doc = Markdown::parse(&Session::new("x".into(), source).snapshot());
    let view = DisplayLine::literal(&doc, 0..source.len());
    let mut layouts = Layouts::default();
    let measured = shaped(view.clone(), 4096., &mut layouts);
    let fitted = shaped(
        view.clone(),
        measured.layout.row(0).width().ceil() as f32,
        &mut layouts,
    );
    assert!(std::rc::Rc::ptr_eq(&measured.layout, &fitted.layout));
    let narrow = shaped(view.clone(), 36., &mut layouts);
    assert!(narrow.layout.rows().len() > 1);
    let wider = shaped(view, 350., &mut layouts);
    assert!(std::rc::Rc::ptr_eq(&measured.layout, &wider.layout));
}

#[test]
fn missing_and_ambiguous_destinations_use_distinct_link_marks() {
    for colors in [LIGHT, DARK] {
        let mut ink = Ink::new(Type {
            colors,
            ..Type::default()
        });
        ink.mark(Mark::Link, colors);
        ink.mark(Mark::Unresolved, colors);
        assert_eq!(ink.link, Some(Mark::Unresolved));
        assert_eq!(ink.color, colors.muted);
        ink.mark(Mark::Ambiguous, colors);
        assert_eq!(ink.link, Some(Mark::Ambiguous));
        assert_eq!(ink.color, colors.link);
    }
}

#[test]
fn prose_emphasis_and_code_share_the_editor_face() {
    for colors in [LIGHT, DARK] {
        let mut style = Ink::new(Type {
            colors,
            color: colors.ink,
            ..Type::default()
        });
        style.mark(Mark::Bold, colors);
        style.mark(Mark::Italic, colors);
        assert!(style.bold && style.italic);
        assert_eq!(style.name(), super::editor_font());
        assert_eq!(style.font().family.as_ref(), super::editor_font());
        assert_eq!(style.color, colors.ink);
        style.mark(Mark::Code, colors);
        assert!(style.mono);
        assert_eq!(style.name(), super::editor_font());
    }
}
