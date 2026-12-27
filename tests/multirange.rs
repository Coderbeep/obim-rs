//! @obim/editor commands with CodeMirror's multiple-selection facet enabled.
//! The default web host installs a guard that retains the main range.
use obim_native_editor::{
    Selection, SelectionSet, Session,
    markdown::{Command::*, Markdown, execute},
};
use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq)]
struct Ranges {
    main: usize,
    ranges: Vec<[usize; 2]>,
}
impl Ranges {
    fn set(&self) -> SelectionSet {
        SelectionSet::new(
            self.ranges
                .iter()
                .map(|&[a, h]| Selection::range(a, h))
                .collect(),
            self.main,
        )
        .unwrap()
    }
    fn capture(set: &SelectionSet) -> Self {
        Self {
            main: set.primary_index(),
            ranges: set
                .ranges()
                .iter()
                .map(|s| [s.anchor.offset.0, s.head.offset.0])
                .collect(),
        }
    }
}
#[derive(Deserialize)]
struct Example {
    action: String,
    doc: String,
    before: Ranges,
    insert: Option<String>,
    expected: String,
    after: Ranges,
}

#[test]
fn replays_multiple_selections_in_document_order() {
    let cases: Vec<Example> =
        serde_json::from_str(include_str!("data/markdown-selections.json")).unwrap();
    let mut failures = Vec::new();
    let mut guarded = 0;
    for (i, c) in cases.iter().enumerate() {
        let mut session = Session::new("reference".into(), &c.doc);
        let doc = Markdown::parse(&session.snapshot());
        let initial = c.before.set();
        session.select_many(doc.revision, initial.clone()).unwrap();
        let action = c.action.as_str();
        if matches!(action, "selectNextOccurrence" | "selectSelectionMatches") {
            session
                .select_occurrence(action == "selectSelectionMatches")
                .unwrap();
        } else {
            let command = match action {
                "bold" => Bold,
                "italic" => Italic,
                "code" => InlineCode,
                "link" => Link,
                "type" => Type(c.insert.clone().unwrap()),
                "pasteUrl" => Paste(c.insert.clone().unwrap()),
                "enter" => Enter,
                "softBreak" => SoftBreak,
                "backspace" => Delete { right: false },
                "deleteCharForward" => Delete { right: true },
                "indentMore" => Indent,
                "indentLess" => Outdent,
                "selectLine" => SelectLine,
                "moveLineUp" => MoveLine {
                    down: false,
                    copy: false,
                },
                "moveLineDown" => MoveLine {
                    down: true,
                    copy: false,
                },
                "copyLineUp" => MoveLine {
                    down: false,
                    copy: true,
                },
                "copyLineDown" => MoveLine {
                    down: true,
                    copy: true,
                },
                "insertBlankLine" => BlankLine,
                "splitLine" => SplitLine,
                "transposeChars" => Transpose,
                "deleteGroupForward" => DeleteWord { right: true },
                "deleteGroupBackward" => DeleteWord { right: false },
                other => panic!("unknown action {other}"),
            };
            execute(&mut session, &doc, command).unwrap_or_else(|e| panic!("#{i} {action} {e}"));
        }
        let text = session.snapshot().text().to_string();
        let set = session.selections().clone();
        let actual = Ranges::capture(&set);
        // The pinned commands can put the main index beyond the returned
        // ranges for a blocked line move, or duplicate graphemes on
        // overlapping transposes. Keep the native invariants in both cases.
        if action.starts_with("moveLine") && c.after.main >= c.after.ranges.len() {
            assert_eq!(text, c.expected);
            assert_eq!(actual.main, c.before.main);
            assert_eq!(actual.ranges.len(), c.before.ranges.len());
            assert!(c.after.ranges.iter().all(|r| actual.ranges.contains(r)));
            guarded += 1;
        } else if action == "transposeChars" && c.expected.len() != c.doc.len() {
            assert_eq!(text, c.doc);
            assert_eq!(actual, c.before);
            guarded += 1;
        } else if action == "enter"
            && let Some(safe) = sequential_list(c)
        {
            let mut offsets = Vec::new();
            let mut source = String::new();
            for ch in safe.chars() {
                if ch == '¦' {
                    offsets.push([source.len(); 2])
                } else {
                    source.push(ch)
                }
            }
            assert_ne!(
                source, c.expected,
                "remove guard if upstream numbering is fixed"
            );
            assert_eq!(text, source);
            assert_eq!(
                actual,
                Ranges {
                    main: c.before.main,
                    ranges: offsets
                }
            );
            guarded += 1;
        } else if text != c.expected || actual != c.after {
            failures.push(format!(
                "#{i} {action} {:?} -> {text:?} {actual:?}, expected {:?} {:?}",
                c.doc, c.expected, c.after
            ));
        }
        if text != c.doc {
            session.undo().unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), c.doc, "undo {i}");
            assert_eq!(*session.selections(), initial, "undo {i}");
            session.redo().unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), text, "redo {i}");
            assert_eq!(*session.selections(), set, "redo {i}");
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} failed\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
    assert_eq!(guarded, 10);
    println!(
        "{} multi-selection reference matches, {guarded} safety checks",
        cases.len() - guarded
    );
}

// The pinned lang-markdown command restarts each split from the original
// marker and can write "55." or "555." into a later item. Check the full
// native result for these exact inputs instead of accepting any difference.
fn sequential_list(c: &Example) -> Option<&'static str> {
    match (c.doc.as_str(), c.before.ranges.len()) {
        ("1. abc\n2. def", 2) => Some("1. abc\n2. ¦\n3. def\n4. ¦"),
        ("1. a\n2. b\n3. c\n4. d", 2) => Some("1. a\n2. b\n3. ¦\n4. c\n5. ¦\n6. d"),
        ("1. a\n2. b\n3. c\n4. d", 3) => Some("1. a\n2. ¦\n3. b\n4. ¦\n5. c\n6. ¦\n7. d"),
        ("1. a\n   1. b\n   2. c\n2. d", 2) => {
            Some("1. a\n   1. b\n   2. ¦\n   3. c\n   4. ¦\n2. d")
        }
        ("1. a\n2. b\n3. c\n4. d\n5. e", 2) => Some("1. a\n2. b\n3. ¦\n4. c\n5. d\n6. ¦\n7. e"),
        ("1. one\n2. two", 2) => Some("1.\n2. ¦one\n3.\n4. ¦two"),
        _ => None,
    }
}
