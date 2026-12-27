//! Exercise incomplete markup at scalar boundaries, not only complete examples.
use obim_native_editor::{markdown::*, *};
use unicode_segmentation::UnicodeSegmentation;

#[test]
fn incomplete_source_and_command_plans_are_always_valid() {
    let parts = [
        "# title ",
        "\n",
        "- ",
        "- [x] ",
        "\n    ",
        "\n> ",
        "\r\n",
        "|",
        " :--- ",
        "\r",
        "\\|",
        "$",
        "$$",
        "_",
        "**",
        "\\",
        "[",
        "]",
        "(",
        ")",
        "![[",
        "|alias]]",
        "  ",
        "\t",
        "👩‍🔬",
        "e\u{301}",
        "*",
        "<br>",
        "---",
        "a",
        "\x60\x60\x60",
        "\x60",
        "2. ",
        "\u{2028}",
        "مرحبا",
        "[!TIP]",
        "> $$\n> x+y\n> $$",
        "\n$$\n",
        "\n---\n\n",
        "\n|a|b|\n|-|-|\n|🌖|2|\n",
        "\n[!note]",
        "\n> > ",
        "\n# A\n",
        "\n![alt](img.png)",
        "\n$$\n### Heading\n$$",
        "~~~math",
        "<!--",
        "---\n",
        "<i>",
    ];
    let mut random = 0xef3bdd17u32;
    let mut next = |size: usize| {
        random = random.wrapping_mul(1664525).wrapping_add(1013904223);
        (random >> 4) as usize % size
    };
    for trial in 0..12000 {
        let mut text = String::new();
        for _ in 0..(5 + next(45)) {
            text.push_str(parts[next(parts.len())]);
        }
        let mut session = Session::new("x".into(), &text);
        let doc = Markdown::parse(&session.snapshot());
        let positions = text
            .grapheme_indices(true)
            .map(|p| p.0)
            .chain([text.len()])
            .collect::<Vec<_>>();
        let a = positions[next(positions.len())];
        let b = if trial % 2 == 0 {
            a
        } else {
            positions[next(positions.len())]
        };
        for (i, line) in doc.lines.iter().enumerate() {
            let view =
                DisplayLine::project(&doc, i, line.range.clone(), &(a.min(b)..a.max(b)), |_| true);
            for (p, _) in view.text.char_indices().chain([(view.text.len(), ' ')]) {
                for side in [Affinity::Right, Affinity::Left] {
                    let at = view.to_source(p, side);
                    assert!(
                        text.is_char_boundary(at) && line.range.start <= at && at <= line.range.end,
                        "{text:?}"
                    );
                    assert!(
                        view.text.is_char_boundary(view.to_display(at, side)),
                        "{text:?}"
                    );
                }
            }
        }
        for span in &doc.spans {
            assert!(span.range.start <= span.content.start && span.content.end <= span.range.end);
            assert!(text.get(span.content.clone()).is_some(), "{text:?}");
        }
        session
            .select(doc.revision, Selection::range(a, b))
            .unwrap();
        let commands = [
            Command::Bold,
            Command::InlineCode,
            Command::Link,
            Command::Enter,
            Command::SoftBreak,
            Command::Indent,
            Command::Outdent,
            Command::CodeBlock,
            Command::Table,
            Command::Heading(3),
            Command::ToggleTask(doc.line_at(a)),
            Command::Paste("🍏\n".into()),
            Command::Divider,
            Command::Type("x|y".into()),
            Command::Delete { right: false },
            Command::Delete { right: true },
            Command::MoveLine {
                down: false,
                copy: trial % 2 == 0,
            },
            Command::MoveLine {
                down: true,
                copy: trial % 2 == 0,
            },
            Command::SelectLine,
            Command::DeleteLine,
            Command::SplitLine,
            Command::BlankLine,
            Command::Transpose,
            Command::DeleteWord {
                right: trial % 2 == 0,
            },
            Command::DeleteLineEnd {
                right: trial % 2 == 0,
            },
            Command::ClearCells(table::Cells { anchor: a, head: b }),
            Command::PasteCells(table::Cells { anchor: a, head: b }, "α|b".into()),
            Command::Paste("https://example.test/a_(b)".into()),
        ];
        let cmd = commands[next(commands.len())].clone();
        let before = session.selection();
        let commit = execute(&mut session, &doc, cmd.clone())
            .unwrap_or_else(|error| panic!("{trial} {text:?} {cmd:?} {before:?} {error}"));
        if commit
            .as_ref()
            .is_some_and(|c| c.before_revision != c.after_revision)
        {
            session.undo().unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), text);
            assert_eq!(session.selection(), before);
        }
        let mut session = Session::new("several".into(), &text);
        let mut ranges = vec![Selection::range(a, b)];
        for _ in 0..2 + next(6) {
            let i = next(positions.len());
            let j = if next(3) == 0 {
                (i + next(6)).min(positions.len() - 1)
            } else {
                i
            };
            ranges.push(Selection::range(positions[j], positions[i]));
        }
        let main = next(ranges.len());
        let before = SelectionSet::new(ranges, main).unwrap();
        let doc = Markdown::parse(&session.snapshot());
        session.select_many(doc.revision, before.clone()).unwrap();
        let cmd = commands[next(commands.len())].clone();
        let commit = execute(&mut session, &doc, cmd.clone())
            .unwrap_or_else(|e| panic!("several {trial} {text:?} {cmd:?} {before:?} {e}"));
        let after = session.selections().clone();
        let result = session.snapshot().text().to_string();
        if commit
            .as_ref()
            .is_some_and(|c| c.before_revision != c.after_revision)
        {
            session.undo().unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), text);
            assert_eq!(session.selections(), &before);
            session.redo().unwrap().unwrap();
            assert_eq!(session.snapshot().text().to_string(), result);
            assert_eq!(session.selections(), &after);
        }
    }
}
