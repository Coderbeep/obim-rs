use obim_native_editor::{
    Selection, Session,
    markdown::{Alignment, Command, Command::*, Markdown, execute},
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Operation {
    source: String,
    action: String,
    at: usize,
    to: Option<usize>,
    value: Option<String>,
    expected: String,
}
impl Operation {
    fn command(&self) -> Command {
        match self.action.as_str() {
            "Type" => Type(self.value.clone().unwrap()),
            "Paste" => Paste(self.value.clone().unwrap()),
            "AlignLeft" => Align(Alignment::Left),
            "AlignRight" => Align(Alignment::Right),
            "AlignCenter" => Align(Alignment::Center),
            "AlignNone" => Align(Alignment::None),
            "AddRow" => AddRow,
            "AddRowAbove" => AddRowAbove,
            "MoveRowUp" => MoveRowUp,
            "MoveRowDown" => MoveRowDown,
            "DeleteRow" => DeleteRow,
            "DuplicateRow" => DuplicateRow,
            "ClearRow" => ClearRow,
            "AddColumn" => AddColumn,
            "AddColumnBefore" => AddColumnBefore,
            "MoveColumnLeft" => MoveColumnLeft,
            "MoveColumnRight" => MoveColumnRight,
            "DeleteColumn" => DeleteColumn,
            "DuplicateColumn" => DuplicateColumn,
            "ClearColumn" => ClearColumn,
            "SortAscending" | "SortDescending" if self.value.is_some() => SortLocalized {
                locale: self.value.clone().unwrap(),
                descending: self.action == "SortDescending",
            },
            "SortAscending" => SortAscending,
            "SortDescending" => SortDescending,
            other => panic!("unknown action {other}"),
        }
    }
}

#[test]
fn matches_obim_table_widget_and_undo() {
    let cases: Vec<Operation> =
        serde_json::from_str(include_str!("data/markdown-tables.json")).unwrap();
    let mut failures = Vec::new();
    for case in &cases {
        for end in ["\n", "\r\n"] {
            let frame = |text: &str| format!("outside\n\n{text}\n\nafter").replace('\n', end);
            let source = frame(&case.source);
            let point = source.find(case.source.lines().next().unwrap()).unwrap()
                + case.source[..case.at].replace('\n', end).len();
            let initial = Selection::caret(point);
            let section = case
                .to
                .map(|to| obim_native_editor::markdown::table::Cells {
                    anchor: point,
                    head: source.find(case.source.lines().next().unwrap()).unwrap()
                        + case.source[..to].replace('\n', end).len(),
                });
            let mut s = Session::new("table".into(), &source);
            let doc = Markdown::parse(&s.snapshot());
            assert!(doc.table_at(point).is_some(), "missing table in {source}");
            s.select(doc.revision, initial).unwrap();
            let command = match case.action.as_str() {
                "CopyCells" => {
                    assert_eq!(
                        doc.copy_cells(section.unwrap()).as_ref(),
                        Some(&case.expected)
                    );
                    assert_eq!(s.snapshot().text().to_string(), source);
                    continue;
                }
                "ClearCells" => ClearCells(section.unwrap()),
                "MoveTableRow" => MoveTableRow(section.unwrap()),
                "MoveTableColumn" => MoveTableColumn(section.unwrap()),
                "PasteCells" => PasteCells(section.unwrap(), case.value.clone().unwrap()),
                _ => case.command(),
            };
            execute(&mut s, &doc, command).unwrap();
            let actual = s.snapshot().text().to_string();
            let expected = frame(&case.expected);
            if actual != expected {
                failures.push(format!(
                    "{}: {actual:?}, expected {expected:?}",
                    case.action
                ));
                break;
            }
            let selection = s.selection();
            let edited = Markdown::parse(&s.snapshot());
            assert!(
                edited.table_at(selection.head.offset.0).is_some(),
                "lost caret after {}",
                case.action
            );
            if source != actual {
                s.undo().unwrap().unwrap();
                assert_eq!(s.snapshot().text().to_string(), source);
                assert_eq!(s.selection(), initial);
                s.redo().unwrap().unwrap();
                assert_eq!(s.snapshot().text().to_string(), actual);
                assert_eq!(s.selection(), selection);
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} mismatches\n{}",
        failures.len(),
        failures.join("\n")
    );
    println!(
        "{} obim-editor table operations passed with LF and CRLF",
        cases.len()
    );
}

#[test]
fn tables_with_ambiguous_shape_or_excessive_padding_keep_source() {
    for s in [
        "| a | b |\n| - | - |\n| 1 |".into(),
        format!("a|b\n-|-\n{}", "x|y\n".repeat(1250)),
        format!(
            "a|b\n-|-\n{}|x\n{}",
            "x".repeat(100_000),
            "x|y\n".repeat(21)
        ),
        "|Header|\n|-|\ntrailing paragraph".into(),
    ] {
        let doc = Markdown::parse(&Session::new("grid".into(), &s).snapshot());
        assert!(doc.tables.is_empty(), "invalid table of {} bytes", s.len());
    }
}

#[test]
fn unchanged_cell_replacement_preserves_compact_source_and_history() {
    let source = "top\n\n|A|B|\n|-|-|\n|Cat|Dog|\n\nbottom";
    let at = source.find("Cat").unwrap() + 1;
    for command in [Type("a".into()), Paste("a".into()), PastePlain("a".into())] {
        let mut s = Session::new("table".into(), source);
        let doc = Markdown::parse(&s.snapshot());
        s.select(doc.revision, Selection::range(at + 1, at))
            .unwrap();
        assert!(execute(&mut s, &doc, command).unwrap().is_none());
        assert_eq!(s.snapshot().revision, doc.revision);
        assert_eq!(s.snapshot().text().to_string(), source);
        assert_eq!(s.selection(), Selection::caret(at + 1));
        assert!(s.undo().unwrap().is_none());

        // Repeated letters must not shift the caret to the end of the
        // common prefix chosen for the minimal outer source edit.
        s.select(doc.revision, Selection::caret(at)).unwrap();
        execute(&mut s, &doc, Type("a".into())).unwrap().unwrap();
        let text = s.snapshot().text().to_string();
        let expected = Selection::caret(text.find("Caat").unwrap() + 2);
        assert_eq!(s.selection(), expected);
        s.undo().unwrap().unwrap();
        assert_eq!(s.selection(), Selection::caret(at));
        assert_eq!(s.snapshot().text().to_string(), source);
        s.redo().unwrap().unwrap();
        assert_eq!(s.selection(), expected);
    }
}

#[test]
fn pasting_a_very_wide_cell_falls_back_to_an_unpadded_text_edit() {
    let source = format!(
        "top\n\n|A|B|\n|-|-|\n|Cat|Dog|{}\n\nbottom",
        "\n|a|b|".repeat(45)
    );
    let large = "x".repeat(50_000);
    let at = source.find("Dog").unwrap();
    let mut s = Session::new("table".into(), &source);
    let doc = Markdown::parse(&s.snapshot());
    assert_eq!(doc.tables.len(), 1);
    let initial = Selection::range(at, at + 3);
    s.select(doc.revision, initial).unwrap();
    execute(&mut s, &doc, Paste(large.clone()))
        .unwrap()
        .unwrap();
    let expected = source.replace("Dog", &large);
    let check = |s: &Session| {
        assert_eq!(s.snapshot().text().len_bytes(), expected.len());
        assert!(s.snapshot().text() == expected.as_str());
        assert_eq!(s.selection(), Selection::caret(at + large.len()));
        assert!(Markdown::parse(&s.snapshot()).tables.is_empty());
    };
    check(&s);
    s.undo().unwrap().unwrap();
    assert_eq!(s.selection(), initial);
    assert_eq!(s.snapshot().text().to_string(), source);
    assert_eq!(Markdown::parse(&s.snapshot()).tables.len(), 1);
    s.redo().unwrap().unwrap();
    check(&s);
}
