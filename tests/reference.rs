//! Repeatable oracle captured from the built @obim/editor with
//! scripts/reference/obim-reference.cjs. All offsets are converted to UTF-8 bytes.
use obim_native_editor::{
    Selection, Session,
    markdown::{Clipboard, Command, Command::*, Markdown, execute},
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Example {
    action: String,
    doc: String,
    from: [usize; 2],
    insert: Option<String>,
    expected: String,
    to: [usize; 2],
}
impl Example {
    fn command(&self) -> Command {
        match self.action.as_str() {
            "Bold" => Bold,
            "Italic" => Italic,
            "Link" => Link,
            "InlineCode" => InlineCode,
            "bullet-list" => Bullet,
            "numbered-list" => Numbered,
            "task-list" => Task,
            "quote" => Quote,
            "table" => Table,
            "image" => Image,
            "code-block" => CodeBlock,
            "divider" => Divider,
            "FullBackspace" => Delete { right: false },
            "Enter" | "FullEnter" => Enter,
            "cm:moveLineUp" => MoveLine {
                down: false,
                copy: false,
            },
            "cm:moveLineDown" => MoveLine {
                down: true,
                copy: false,
            },
            "cm:copyLineUp" => MoveLine {
                down: false,
                copy: true,
            },
            "cm:copyLineDown" => MoveLine {
                down: true,
                copy: true,
            },
            "cm:deleteGroupBackward" => DeleteWord { right: false },
            "cm:deleteGroupForward" => DeleteWord { right: true },
            "cm:deleteToLineStart" => DeleteLineEnd { right: false },
            "cm:deleteToLineEnd" => DeleteLineEnd { right: true },
            "cm:deleteCharBackward" => Delete { right: false },
            "cm:selectLine" => SelectLine,
            "cm:insertBlankLine" => BlankLine,
            "cm:splitLine" => SplitLine,
            "cm:transposeChars" => Transpose,
            "Shift-Enter" => SoftBreak,
            "Tab" => Indent,
            "Shift-Tab" => Outdent,
            "Type" => Type(self.insert.clone().unwrap()),
            "Paste" => Paste(self.insert.clone().unwrap()),
            "text/csv" => PasteClipboard(Clipboard {
                csv: self.insert.clone(),
                ..Clipboard::default()
            }),
            "text/tab-separated-values" => PasteClipboard(Clipboard {
                tsv: self.insert.clone(),
                ..Clipboard::default()
            }),
            "text/html" => PasteClipboard(Clipboard {
                text: "fallback".into(),
                html: self.insert.clone(),
                ..Clipboard::default()
            }),
            id => Heading(id.strip_prefix("heading-").unwrap().parse().unwrap()),
        }
    }
}

#[test]
fn matches_obim_text_directional_selection_and_atomic_history() {
    let cases: Vec<Example> =
        serde_json::from_str(include_str!("data/markdown-commands.json")).unwrap();
    let mut failures = Vec::new();
    let mut checked = 0;
    for (i, c) in cases.iter().enumerate() {
        if !cfg!(feature = "markdown-editor") && c.action == "text/html" {
            continue;
        }
        checked += 1;
        let mut session = Session::new("reference".into(), &c.doc);
        let doc = Markdown::parse(&session.snapshot());
        let initial = Selection::range(c.from[0], c.from[1]);
        session.select(doc.revision, initial).unwrap();
        execute(&mut session, &doc, c.command()).unwrap();
        let actual = session.snapshot().text().to_string();
        let selection = session.selection();
        let to = [selection.anchor.offset.0, selection.head.offset.0];
        if actual != c.expected || to != c.to {
            failures.push(format!(
                "#{i} {} {:?} -> {actual:?} {to:?}, expected {:?} {:?}",
                c.action, c.doc, c.expected, c.to
            ));
        }
        if actual != c.doc {
            session.undo().unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), c.doc, "undo {i}");
            assert_eq!(session.selection(), initial, "undo {i}");
            session.redo().unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), actual, "redo {i}");
            assert_eq!(session.selection(), selection, "redo {i}");
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} failed\n{}",
        failures.len(),
        checked,
        failures.join("\n")
    );
    println!("{checked} obim-editor reference cases passed");
}
