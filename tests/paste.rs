use obim_native_editor::{
    Selection, Session,
    markdown::{Clipboard, Command, Command::*, Markdown, execute},
};

fn replace(input: &str, needle: &str, command: Command) -> (String, usize) {
    let a = input.find(needle).unwrap();
    let mut s = Session::new("paste".into(), input);
    let doc = Markdown::parse(&s.snapshot());
    let before = Selection::range(a + needle.len(), a);
    s.select(doc.revision, before).unwrap();
    execute(&mut s, &doc, command).unwrap();
    let actual = s.snapshot().text().to_string();
    let point = s.selection().head.offset.0;
    if input != actual {
        s.undo().unwrap().unwrap();
        assert_eq!(s.snapshot().text().to_string(), input);
        assert_eq!(s.selection(), before);
        s.redo().unwrap().unwrap();
        assert_eq!(s.snapshot().text().to_string(), actual);
    } else {
        assert!(s.undo().unwrap().is_none());
    }
    (actual, point)
}

#[test]
fn web_and_spreadsheet_paste_have_explicit_fallbacks() {
    for s in [
        "https:",
        "https://",
        "https://a.com\nhttps://b.com",
        "http://[",
        "file:///tmp/test",
        "www.site.test",
        "https://exa\\mple.test",
        "example",
    ] {
        assert_eq!(replace("label", "label", Paste(s.into())).0, s);
    }
    assert_eq!(
        replace("label", "label", PastePlain("https://a.test".into())).0,
        "https://a.test"
    );
    assert_eq!(
        replace("label", "label", PasteClipboard(Clipboard::default())).0,
        "label"
    );
    let csv = "A,B\rC,D";
    let p = Clipboard {
        text: "a\tb\r\n1\t2".into(),
        csv: Some(csv.into()),
        ..Default::default()
    };
    assert_eq!(
        replace(
            "\x60\x60\x60\nabc\n\x60\x60\x60",
            "abc",
            PasteClipboard(p.clone())
        )
        .0,
        "\x60\x60\x60\na    b\n1    2\n\x60\x60\x60"
    );
    assert_eq!(
        replace("label\r\n", "label", PasteClipboard(p.clone())).0,
        "| A   | B   |\r\n| --- | --- |\r\n| C   | D   |\r\n"
    );
    let mixed = Clipboard {
        html: Some("<p>prose</p>".into()),
        ..p
    };
    assert_eq!(
        replace("label", "label", PasteClipboard(mixed)).0,
        "a    b\n1    2"
    );
}

#[test]
fn spreadsheet_work_and_rectangular_output_are_bounded() {
    for text in [
        "A,B\n".repeat(5001),
        format!("X,Y\n{},2\n{}", "x".repeat(100_000), "1,2\n".repeat(25)),
        format!("🪴{},X\n1,2", "z".repeat(2_000_000)),
    ] {
        let c = Clipboard {
            csv: Some(text),
            ..Default::default()
        };
        assert!(c.markdown_table().is_none());
    }
}

#[test]
fn selected_cell_label_destination_and_literal_are_distinct() {
    let source = "| A | B |\n| - | - |\n| Cat | Dog |";
    let url = "https://example.test/a_(b)?x=1&z=2";
    let dest = "<https://example.test/a_(b)?x=1\\&z=2>";
    let table = |v: &str| {
        let w = v.encode_utf16().count();
        format!(
            "| A{} | B   |\n| {} | --- |\n| {v} | Dog |",
            " ".repeat(w - 1),
            "-".repeat(w)
        )
    };
    let linked = table(&format!("[Cat]({dest})"));
    assert_eq!(replace(source, "Cat", Paste(url.into())).0, linked);
    let original = source.replace("Cat", "[Cat](old \"🐈\")");
    let updated = table(&format!("[Cat]({dest} \"🐈\")"));
    let (result, cursor) = replace(&original, "Cat", Paste(url.into()));
    assert_eq!(result, updated);
    assert_eq!(cursor, result.find(" | Dog").unwrap());
    assert_eq!(replace(&original, "old", Paste(url.into())).0, updated);
    assert_eq!(
        replace(source, "Cat", PastePlain("a|b\nc".into())).0,
        table("a\\|b<br>c")
    );
    assert_eq!(
        replace(source, "Cat", Paste("https://a.test/a|b".into())).0,
        table("[Cat](https://a.test/a\\|b)")
    );
}

#[derive(serde::Deserialize)]
struct Ranges {
    main: usize,
    ranges: Vec<[usize; 2]>,
}
impl Ranges {
    fn selection(&self) -> obim_native_editor::SelectionSet {
        obim_native_editor::SelectionSet::new(
            self.ranges
                .iter()
                .map(|[a, h]| Selection::range(*a, *h))
                .collect(),
            self.main,
        )
        .unwrap()
    }
}
#[derive(serde::Deserialize)]
struct Data {
    #[serde(default)]
    text: String,
    html: Option<String>,
    tsv: Option<String>,
    csv: Option<String>,
}
#[derive(serde::Deserialize)]
struct PasteCase {
    doc: String,
    before: Ranges,
    plain: bool,
    data: Data,
    expected: String,
    after: Ranges,
}

#[test]
fn matches_obim_dom_paste_and_selection() {
    let cases: Vec<PasteCase> =
        serde_json::from_str(include_str!("data/markdown-clipboard.json")).unwrap();
    let mut failures = Vec::new();
    let mut count = 0;
    for (index, c) in cases.into_iter().enumerate() {
        let Data {
            text,
            html,
            tsv,
            csv,
        } = c.data;
        if !cfg!(feature = "markdown-editor") && html.is_some() && !c.plain {
            continue;
        }
        let mut session = Session::new("clipboard".into(), &c.doc);
        let doc = Markdown::parse(&session.snapshot());
        let initial = c.before.selection();
        session.select_many(doc.revision, initial.clone()).unwrap();
        let command = if c.plain {
            PastePlain(text)
        } else {
            PasteClipboard(Clipboard {
                text,
                html,
                tsv,
                csv,
            })
        };
        execute(&mut session, &doc, command).unwrap();
        let actual = session.snapshot().text().to_string();
        let selected = session.selections().clone();
        let points = selected
            .ranges()
            .iter()
            .map(|s| [s.anchor.offset.0, s.head.offset.0])
            .collect::<Vec<_>>();
        let main = selected.primary_index();
        if actual != c.expected || points != c.after.ranges || main != c.after.main {
            failures.push(format!(
                "#{index} {:?} -> {actual:?} {points:?} ({main}), expected {:?} {:?} ({})",
                c.doc, c.expected, c.after.ranges, c.after.main
            ));
        }
        if actual != c.doc {
            session.undo().unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), c.doc, "undo {index}");
            assert_eq!(session.selections(), &initial, "undo {index}");
            session.redo().unwrap().unwrap();
            assert_eq!(
                session.snapshot().text().to_string(),
                actual,
                "redo {index}"
            );
            assert_eq!(session.selections(), &selected, "redo {index}");
        }
        count += 1;
    }
    assert!(
        failures.is_empty(),
        "{} of {count} failed\n{}",
        failures.len(),
        failures.join("\n")
    );
    println!("{count} obim-editor DOM clipboard examples passed");
}
