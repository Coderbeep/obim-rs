//! Observable fixtures adapted from obim-editor's formatting-keymap,
//! markdown-insert, lists, and table-cell-codec tests. Coordinates here are bytes.
use obim_native_editor::{
    markdown::{Command::*, *},
    *,
};

fn run(src: &str, selection: Selection, cmd: Command) -> (String, Selection) {
    let mut session = Session::new("id".into(), src);
    let doc = Markdown::parse(&session.snapshot());
    session.select(doc.revision, selection).unwrap();
    execute(&mut session, &doc, cmd).unwrap();
    let result = (session.snapshot().text().to_string(), session.selection());
    if result.0 != src {
        session.undo().unwrap().unwrap();
        assert_eq!(session.snapshot().text().to_string(), src);
        assert_eq!(session.selection(), selection);
        session.redo().unwrap().unwrap();
        assert_eq!(session.snapshot().text().to_string(), result.0);
        assert_eq!(session.selection(), result.1);
    }
    result
}
fn at(src: &str, cmd: Command) -> String {
    run(src, Selection::caret(src.len()), cmd).0
}

#[test]
fn inline_keeps_whitespace_selection_direction_and_escape_rules() {
    assert_eq!(
        run(" foo ", Selection::range(5, 0), Bold),
        (" **foo** ".into(), Selection::range(6, 3))
    );
    assert_eq!(
        run("**foo**", Selection::range(2, 5), Italic).0,
        "***foo***"
    );
    assert_eq!(
        run("***foo***", Selection::range(6, 3), Italic),
        ("**foo**".into(), Selection::range(5, 2))
    );
    assert_eq!(
        run("", Selection::caret(0), Bold),
        ("****".into(), Selection::caret(2))
    );
    assert_eq!(run("a`b", Selection::range(0, 3), InlineCode).0, "``a`b``");
    assert_eq!(
        run("`b`", Selection::range(0, 3), InlineCode).0,
        "`` `b` ``"
    );
    assert_eq!(
        run("ab]", Selection::range(0, 3), Link),
        ("[ab\\]]()".into(), Selection::caret(7))
    );
    assert_eq!(
        run("[name](foo(bar))", Selection::range(5, 1), Link),
        ("name".into(), Selection::range(4, 0))
    );
    assert_eq!(
        run("é", Selection::range(2, 0), Link),
        ("[é]()".into(), Selection::caret(5))
    );
}

#[test]
fn insert_uses_document_line_endings_and_reversible_selections() {
    assert_eq!(
        run("### A\r\nB\r\nC", Selection::range(10, 0), Heading(2)),
        ("## A\r\n## B\r\nC".into(), Selection::range(10, 0))
    );
    for (cmd, expected, selected) in [
        (
            Table,
            "| A B | Heading 2 |\r\n| --- | --- |\r\n| Cell 1 | Cell 2 |\r\n| Cell 3 | Cell 4 |\r\n\r\n",
            "A B",
        ),
        (CodeBlock, "```\r\nA\r\nB\r\n```\r\n\r\n", "A\r\nB"),
        (Image, "![A B](image-url)", "image-url"),
        (Numbered, "1. A\r\n2. B", "1. A\r\n2. B"),
    ] {
        let (actual, s) = run("A\r\nB", Selection::range(4, 0), cmd);
        assert_eq!(actual, expected);
        assert_eq!(&actual[s.head.offset.0..s.anchor.offset.0], selected);
    }
    assert_eq!(
        run("a\r\n\r\nb", Selection::caret(0), Divider),
        ("a\r\n\r\n---\r\n\r\nb".into(), Selection::caret(8))
    );
}

#[test]
fn list_flow_and_literal_contexts() {
    for (from, to) in [
        ("- [x] done", "- [x] done\n- [ ] "),
        ("3. [x] done", "3. [x] done\n4. [ ] "),
        ("7) item", "7) item\n8) "),
        (
            "- first line\n  continuation",
            "- first line\n  continuation\n- ",
        ),
        ("- item   ", "- item\n- "),
        ("- [ ] ", ""),
        ("- parent\n    - ", "- parent\n- "),
        ("> quote", "> quote\n> "),
        ("```md\n- text", "```md\n- text\n"),
        ("a\r\n- one", "a\r\n- one\r\n- "),
    ] {
        assert_eq!(at(from, Enter), to, "{from:?}")
    }
    assert_eq!(at("- [ ] work", SoftBreak), "- [ ] work\n      ");
    assert_eq!(
        at("- [ ] parent\n- [ ] child", Indent),
        "- [ ] parent\n    - [ ] child"
    );
    assert_eq!(at("1. [ ] p\n2. [ ] c", Indent), "1. [ ] p\n   1. [ ] c");
    assert_eq!(at("- [ ] p\n    - [ ] c", Outdent), "- [ ] p\n- [ ] c");
    assert_eq!(at("- [ ] p", Indent), "- [ ] p");
    assert_eq!(at("- [ ] p", ToggleTask(0)), "- [x] p");
}

#[test]
fn numbered_siblings_change_once_in_one_transaction() {
    let s = "1. one\n2. two\n   - child\n3. three\n\n1. other";
    assert_eq!(
        run(s, Selection::caret(6), Enter).0,
        "1. one\n2. \n3. two\n   - child\n4. three\n\n5. other"
    );
    assert_eq!(
        run(s, Selection::range(0, 1), Type("8".into())).0,
        "8. one\n9. two\n   - child\n10. three\n\n11. other"
    );
}

#[test]
fn grid_navigation_and_edits_share_the_document_history() {
    let src = "| A | B |\n| --- | --- |\n| café | a\\|b |";
    let at = src.find("a\\|b").unwrap();
    let (text, sel) = run(src, Selection::caret(at), NextCell);
    let canonical = "| A    | B    |\n| ---- | ---- |\n| café | a\\|b |";
    assert_eq!(text, format!("{canonical}\n|      |      |"));
    assert_eq!(sel, Selection::caret(canonical.len() + 3));
    assert_eq!(
        run(src, Selection::caret(2), NextRow).1,
        Selection::caret(31)
    );
    assert_eq!(
        run(src, Selection::caret(at), Type("|".into())).0,
        "| A    | B      |\n| ---- | ------ |\n| café | \\|a\\|b |"
    );
    assert_eq!(
        run(src, Selection::caret(at), DeleteColumn).0,
        "| A    |\n| ---- |\n| café |"
    );
    assert_eq!(
        run(src, Selection::caret(at), DeleteRow).0,
        "| A | B |\n| - | - |"
    );
    let (added, at) = run(src, Selection::caret(2), AddColumn);
    assert_eq!(
        Markdown::parse(&Session::new("table".into(), &added).snapshot()).tables[0]
            .alignments
            .len(),
        3
    );
    assert_eq!(run(&added, at, DeleteColumn).0, canonical);
}
#[test]
fn paste_rules_and_guarded_commands() {
    assert_eq!(
        run(
            "label",
            Selection::range(0, 5),
            Paste("https://a.com".into())
        )
        .0,
        "[label](https://a.com)"
    );
    assert_eq!(at("", Paste("a\tb\n1\t2".into())), "a    b\n1    2");
    let mut s = Session::new("id".into(), "note");
    let doc = Markdown::parse(&s.snapshot());
    let mut other = Session::new("id".into(), "another document");
    assert_eq!(
        execute(&mut other, &doc, Bold).unwrap_err(),
        EditorError::StaleRevision
    );
    s.set_read_only(true).unwrap();
    assert_eq!(
        execute(&mut s, &doc, Bold).unwrap_err(),
        EditorError::ReadOnly
    );
    s.set_read_only(false).unwrap();
    execute(&mut s, &doc, Bold).unwrap();
    assert_eq!(
        execute(&mut s, &doc, Bold).unwrap_err(),
        EditorError::StaleRevision
    );
}
