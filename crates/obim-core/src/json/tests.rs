use super::*;
use crate::{Selection, SelectionSet};

fn transform(source: &str, mode: Layout, selection: SelectionSet) -> (String, SelectionSet) {
    let (edits, mapped) = changes(source, mode, &selection).unwrap().unwrap();
    let mut text = source.to_owned();
    for edit in edits.into_iter().rev() {
        text.replace_range(edit.range.start.0..edit.range.end.0, &edit.insert);
    }
    (text, mapped)
}

#[test]
fn format_preserves_lexemes_duplicates_and_first_line_ending() {
    let input =
        r#"{ "a" : [9007199254740993, -0, 1.2500E+999, "\u0041\/\\\" 漢 字" ],"a":{}, "c" : [ ] }"#;
    let min = r#"{"a":[9007199254740993,-0,1.2500E+999,"\u0041\/\\\" 漢 字"],"a":{},"c":[]}"#;
    let expected = r#"{
  "a": [
    9007199254740993,
    -0,
    1.2500E+999,
    "\u0041\/\\\" 漢 字"
  ],
  "a": {},
  "c": []
}
"#;
    for eol in ["\r", "\r\n", "\n"] {
        let raw = format!("{eol}{input}  \n");
        let (formatted, _) = transform(&raw, Layout::Format, SelectionSet::default());
        assert_eq!(formatted, expected.replace('\n', eol));
        let (minified, _) = transform(&formatted, Layout::Minify, SelectionSet::default());
        assert_eq!(minified, min);
        assert!(
            changes(&formatted, Layout::Format, &SelectionSet::default())
                .unwrap()
                .unwrap()
                .0
                .is_empty()
        );
    }
}

#[test]
fn rejects_partial_invalid_and_extended_json_at_first_diagnostic() {
    for input in [
        "",
        "  ",
        "[1,]",
        "{\"x\":}",
        "{\"x\":1,}",
        "true false",
        "[}",
        "[[]",
        "{x:1}",
        "00",
        "-01",
        "5.",
        "+3",
        "1e-",
        "0x12",
        "NaN",
        "/* x */[]",
        "[1// a\n]",
        "\"\\u0xx0\"",
        "\"\\b\\z\"",
        "\"\t\"",
        "\"x\nx\"",
        "\"\\🔍\"",
    ] {
        let diagnostic = inspect(input).unwrap_err();
        assert!(input.is_char_boundary(diagnostic.offset));
        assert_eq!(
            changes(input, Layout::Minify, &SelectionSet::default()).unwrap_err(),
            diagnostic
        );
    }
    let raw = "{\r\n\"🔍\": true,\r\n\"x\": [1,] }";
    let diagnostic = inspect(raw).unwrap_err();
    assert_eq!(diagnostic.line, 2);
    assert_eq!(diagnostic.offset, raw.find(']').unwrap());
    assert_eq!(diagnostic.message, "Expected a value");
    for input in [
        "[]",
        "false",
        "null",
        "\"\\ud800\"",
        "1e-9999999",
        r#"{"":true}"#,
    ] {
        assert!(inspect(input).is_ok());
    }
}

#[test]
fn previews_truncation_and_duplicate_paths_retain_source_positions() {
    let raw = format!(
        r#"{{"a":42,"a":[-0,1e1000],"\u0061":"{}","b":true}}"#,
        "x".repeat(90)
    );
    let info = inspect(&raw).unwrap();
    assert_eq!(info.nodes[0].preview, "{4}");
    assert_eq!(info.nodes[2].preview, "[2]");
    assert_eq!(info.nodes[3].label, "[0]");
    assert_eq!(info.nodes[4].preview, "1e1000");
    assert_eq!(info.nodes[5].label, "a");
    assert_eq!(info.nodes[5].preview.chars().count(), 60);
    assert_ne!(info.nodes[1].id, info.nodes[2].id);
    assert_ne!(info.nodes[1].id, info.nodes[5].id);
    let (pretty, _) = transform(&raw, Layout::Format, SelectionSet::default());
    let info2 = inspect(&pretty).unwrap();
    for (before, after) in info.nodes.iter().zip(&info2.nodes) {
        assert_eq!(before.id, after.id);
    }
    assert_eq!(info2.nodes[3].offset, pretty.find("-0").unwrap());
    assert_eq!(info2.folds[&2].end, 5);
    let huge = format!("[{}0]", "0,".repeat(2_000));
    let info = inspect(&huge).unwrap();
    assert!(info.truncated);
    assert_eq!(info.nodes.len(), NODE_LIMIT);
    assert_eq!(info.nodes[0].preview, "[2001]");
    assert!(inspect(&format!("{huge}x")).is_err());
    assert!(inspect(&"[".repeat(20_000)).is_err());
}

#[test]
fn grouped_edits_keep_carets_and_directional_selection_around_unicode() {
    let source = format!(r#"[{}"🔎",44,999]"#, "0,".repeat(3_000));
    let cursor = source.find("\"🔎\"").unwrap();
    let number = source.find("999").unwrap();
    let ranges = SelectionSet::new(
        vec![
            Selection::caret(cursor),
            Selection::range(number + 3, number),
        ],
        1,
    )
    .unwrap();
    let (pretty, mapped) = transform(&source, Layout::Format, ranges.clone());
    assert_eq!(
        mapped.ranges()[0].head.offset.0,
        pretty.find("\"🔎\"").unwrap()
    );
    let start = pretty.find("999").unwrap();
    assert_eq!(mapped.primary(), Selection::range(start + 3, start));
    assert_eq!(transform(&pretty, Layout::Minify, mapped), (source, ranges));
}

#[test]
fn string_line_separators_use_the_same_source_lines_as_the_editor() {
    let source = "[\"a\u{85}b\u{2028}c\u{2029}\",\r\n{\"v\":\n true\n}]";
    let rope = ropey::Rope::from_str(source);
    let structure = inspect(source).unwrap();
    for node in &structure.nodes {
        assert_eq!(node.line, rope.byte_to_line(node.offset));
    }
    assert_eq!(structure.folds[&0].end, rope.len_lines() - 1);
}

#[test]
fn too_many_changes_are_refused_instead_of_partially_formatting() {
    let source = format!("[{}0]", "0,".repeat(1_000_000));
    assert!(
        changes(&source, Layout::Format, &SelectionSet::default())
            .unwrap()
            .is_none()
    );
}

#[test]
fn folding_an_array_never_conceals_its_next_sibling() {
    let source = "{\n  \"a\": [\n1,\n2], \"b\": 3\n}";
    let structure = inspect(source).unwrap();
    assert_eq!(structure.folds[&1].end, 2);
    assert_eq!(structure.folds[&1].marker, " …");
    assert_eq!(structure.folds[&0].marker, " … }");
}
