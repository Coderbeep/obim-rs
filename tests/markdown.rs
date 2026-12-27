use obim_native_editor::{markdown::*, *};
use std::ops::Range;

fn parse(text: &str) -> Markdown {
    Markdown::parse(&Session::new("note".into(), text).snapshot())
}
fn preview(doc: &Markdown, i: usize, selection: Range<usize>) -> DisplayLine {
    DisplayLine::project(doc, i, doc.lines[i].range.clone(), &selection, |_| false)
}
fn away() -> Range<usize> {
    usize::MAX..usize::MAX
}

#[test]
fn editing_only_reveals_related_delimiters() {
    let source = "# Łódź 🦀 **inner *word*** + [label](https://a/b_(c)) and [[東京|Tokyo]] ##\r\n";
    let doc = parse(source);
    assert_eq!(doc.headings.len(), 1);
    let at = source.find("word").unwrap() + 1;
    let live = preview(&doc, 0, at..at);
    assert_eq!(live.text, "# Łódź 🦀 **inner *word*** + label and Tokyo ##");
    let hidden = preview(&doc, 0, away());
    assert_eq!(hidden.text, "Łódź 🦀 inner word + label and Tokyo");
    let word = hidden.text.find("word").unwrap();
    assert_eq!(hidden.to_source(word, Affinity::Right), at - 1);
    assert_eq!(hidden.to_source(word + 4, Affinity::Left), at + 3);
    assert_eq!(
        hidden.to_source(hidden.text.find("Tokyo").unwrap(), Affinity::Right),
        source.find("Tokyo").unwrap()
    );
    assert_eq!(doc.source, source);
    assert_eq!(doc.newline(1), "\r\n");
    assert_eq!(doc.spans[1].parent, Some(0));
}

#[test]
fn block_precedence_sections_and_literal_fallback() {
    let doc = parse(
        "---\ntitle: **literal**\n---\n\nTop\n===\n\n> [!NOTE]\n> **Body**\n\n## Child\n\n- [x] old\n    - [ ] child\n\n```rust\n**literal** [[x]]\n```\n\n---\n\n# Next\n\n[link][id] and \\*plain\\* and ~~still source~~\n\n[id]: https://example.com",
    );
    assert_eq!(doc.lines[1].block, Block::Metadata);
    assert_eq!(doc.headings.len(), 3);
    assert_eq!(doc.headings[0].section_end, 21);
    assert_eq!(doc.headings[1].section_end, 21);
    assert_eq!(preview(&doc, 7, away()).text, "Note");
    assert_eq!(preview(&doc, 8, away()).text, "Body");
    assert!(
        doc.lines[12]
            .item
            .as_ref()
            .unwrap()
            .task
            .as_ref()
            .unwrap()
            .1
    );
    assert!(
        !doc.lines[13]
            .item
            .as_ref()
            .unwrap()
            .task
            .as_ref()
            .unwrap()
            .1
    );
    assert_eq!(doc.code[0].language, "rust");
    assert!(doc.code[0].closed);
    assert!(doc.lines[16].spans.is_empty());
    assert_eq!(doc.lines[19].block, Block::Rule);
    assert_eq!(
        preview(&doc, 23, away()).text,
        "[link][id] and *plain* and ~~still source~~"
    );
}

#[test]
fn math_code_and_images_are_lossless_atomic_or_literal() {
    let raw =
        "a $x^2$ and `**hi**` and ![alt](pic.png)\n\n$$\n\\frac{a}{b}\n$$\n\n```rs\n*unfinished";
    let doc = parse(raw);
    assert_eq!(
        preview(&doc, 0, away()).text,
        "a $x^2$ and **hi** and ![alt](pic.png)"
    );
    let rich = DisplayLine::project(&doc, 0, doc.lines[0].range.clone(), &away(), |_| true);
    assert_eq!(rich.text, "a \u{fffc} and **hi** and \u{fffc}");
    assert_eq!(rich.to_source(2, Affinity::Right), 2);
    assert_eq!(rich.to_source(5, Affinity::Left), 7);
    assert!(matches!(doc.lines[2].block, Block::Equation(_)));
    assert_eq!(doc.lines[2].block, doc.lines[4].block);
    assert!(!doc.code[0].closed);
}

#[test]
fn grids_retain_exact_cell_coordinates_and_strike_only_in_cells() {
    let src = "~~body~~\n\n| key | value |\n| :-- | --: |\n| **café** | ~~a\\|b~~<br>行 |\n|    | `<br>` |\n";
    let doc = parse(src);
    let table = &doc.tables[0];
    assert_eq!(table.alignments, [Alignment::Left, Alignment::Right]);
    let project = |i, col: usize| {
        DisplayLine::project(
            &doc,
            i,
            table.cells(i).unwrap()[col].clone(),
            &away(),
            |_| false,
        )
    };
    assert_eq!(project(4, 0).text, "café");
    assert_eq!(project(4, 1).text, "a|b\n行");
    assert_eq!(project(5, 1).text, "<br>");
    assert_eq!(preview(&doc, 0, away()).text, "~~body~~");
    assert_eq!(table.next_row(2, false), Some(4));
    assert_eq!(table.next_row(4, true), Some(2));
    assert!(table.content(&doc, 5, 0).is_empty());
    let live = table.cells(5).unwrap()[0].clone();
    assert_eq!(&doc.source[live.clone()], "  ");
    assert_eq!(doc.table_at(live.end).unwrap().2, 0);
    assert!(
        parse("| A | B |\n| -- | -- |\n| a | b | c |")
            .tables
            .is_empty()
    );
}

#[test]
fn codec_matches_obim_escaped_pipes_code_and_incomplete_syntax() {
    let values = [
        "word", " ", "中文", "🍎", "`", "``", "\\", "|", "\\|", "&#x007C;", "&#x0026;", "\n", ">",
        "&#124;",
    ];
    let mut seed = 0x7ab1eu32;
    for _ in 0..500 {
        let mut text = String::new();
        for _ in 0..15 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            text.push_str(values[seed as usize % values.len()]);
        }
        let encoded = table::encode(&text);
        assert_eq!(table::decode(&encoded), text, "{encoded:?}");
    }
    for i in 0..=12 {
        let v = format!("a{}|b", "\\".repeat(i));
        for raw in [
            v.clone(),
            format!("`{v}`"),
            format!("💡&{v}"),
            format!("${v}$"),
            format!("{v}\n{v}"),
        ] {
            assert_eq!(table::decode(&table::encode(&raw)), raw);
        }
    }
    for raw in [
        "`<br>` normal\nnew line",
        "`<br data-obim-code=\"newline\">`",
        "`a <br data-obim-code=\"literal\">\nb`",
        "\\`literal\n`inside\ncode`",
    ] {
        assert_eq!(table::decode(&table::encode(raw)), raw)
    }
}

#[test]
fn partial_unicode_edits_never_leave_the_source_boundary() {
    let seed = "---\r\ntitle: 東京\r\n---\r\n# 🦊 **bold _word_** and $x^2$\r\n\r\n> - [x] \\*label\\* [é](a(b)) [[alias|label]]\n\n| a | b |\n| -- | -- |\n| c\\|d | e |\n\n```\n**code**\n```\n";
    for (end, _) in seed.char_indices() {
        let doc = parse(&seed[..end]);
        for (i, line) in doc.lines.iter().enumerate() {
            let view = preview(&doc, i, away());
            for (p, _) in view.text.char_indices().chain([(view.text.len(), ' ')]) {
                for a in [Affinity::Right, Affinity::Left] {
                    let at = view.to_source(p, a);
                    assert!(
                        doc.source.is_char_boundary(at)
                            && line.range.start <= at
                            && at <= line.range.end
                    );
                    assert_eq!(view.to_display(at, a), p);
                }
            }
        }
    }
}

#[test]
fn quoted_display_math_excludes_markers_and_survives_partial_edits() {
    for prefix in ["", "> ", ">> ", "> > ", "> > > > > "] {
        let s = format!("Before\r\n\r\n{prefix}$$\r\n{prefix}x + 1\r\n{prefix}$$\r\n");
        let doc = parse(&s);
        let Block::Equation(id) = doc.lines[2].block else {
            panic!("math was not parsed: {s:?}")
        };
        let Kind::Math {
            display: true,
            expression,
        } = &doc.spans[id].kind
        else {
            panic!()
        };
        assert_eq!(expression.trim(), "x + 1", "{s:?}");
        assert_eq!(doc.source, s);
    }
    for raw in [
        r"\$literal\$",
        "$$ unclosed",
        "test $x + 1",
        "before $$ after",
    ] {
        let doc = parse(raw);
        assert!(
            doc.spans
                .iter()
                .all(|span| !matches!(span.kind, Kind::Math { .. })),
            "{raw:?}"
        );
    }
}

#[test]
fn quote_depth_callouts_and_unknown_labels_preserve_source() {
    let source = "> [!warning] Weather\n> Regular\n> > [!tip] Nested\n> > Body\n> Last\n\n> [!custom] literal\n\n>   indentation";
    let doc = parse(source);
    assert_eq!(
        doc.lines.iter().map(|l| l.quote_depth).collect::<Vec<_>>(),
        [1, 1, 2, 2, 1, 0, 1, 0, 1]
    );
    assert_eq!(doc.lines[1].callout_owner, Some(0));
    assert_eq!(doc.lines[3].callout_owner, Some(2));
    assert_eq!(doc.lines[4].callout_owner, Some(0));
    assert_eq!(preview(&doc, 0, away()).text, "Warning Weather");
    assert_eq!(preview(&doc, 2, away()).text, "Tip Nested");
    assert_eq!(preview(&doc, 6, away()).text, "[!custom] literal");
    assert_eq!(preview(&doc, 8, away()).text, "  indentation");
    assert_eq!(doc.source, source);
}
