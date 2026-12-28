//! The picker writes ordinary Markdown through the document's own history.
use obim_core::{markdown::*, *};

fn complete(source: &str, value: &str, expected: &str) {
    let at = source.find('¦').unwrap();
    let before = source.replace('¦', "");
    let mut session = Session::new("note".into(), &before);
    let doc = Markdown::parse(&session.snapshot());
    let selection = Selection::caret(at);
    session.select(doc.revision, selection).unwrap();
    let r = doc.resource_at(selection).unwrap();
    assert!(r.inside, "{source}");
    let command = Command::CompleteResource {
        range: r.range,
        value: value.into(),
    };
    assert!(
        execute(&mut session, &doc, command.clone())
            .unwrap()
            .is_some(),
        "{source}"
    );
    let after = expected.replace('¦', "");
    let caret = Selection::caret(expected.find('¦').unwrap());
    assert_eq!(session.snapshot().text().to_string(), after);
    assert_eq!(session.selection(), caret);
    assert!(matches!(
        execute(&mut session, &doc, command),
        Err(EditorError::StaleRevision)
    ));
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text().to_string(), before);
    assert_eq!(session.selection(), selection);
    session.redo().unwrap().unwrap();
    assert_eq!(session.snapshot().text().to_string(), after);
    assert_eq!(session.selection(), caret);
}

#[test]
fn completing_paths_preserves_titles_brackets_aliases_and_modifiers() {
    complete(
        "![[¦",
        "attachments/Project Map.png",
        "![[attachments/Project Map.png¦]]",
    );
    complete(
        "See [[arc¦|Attention model]]!",
        "Architectures.markdown#channel-attention",
        "See [[Architectures#channel-attention¦|Attention model]]!",
    );
    complete("![[old.p¦ng|420]]", "map.png", "![[map.png¦|420]]");
    complete("![[old.p¦ng|120x80]", "a.png", "![[a.png¦|120x80]]");
    complete(
        "[[wit¦|名前",
        "Folder\\Résumé.MD#last.md",
        "[[Folder/Résumé#last.md¦|名前]]",
    );
    complete("[[ad¦]", "a|b.md", r"[[a\|b¦]]");
    complete("[]([¦a])", "Note.md", "[](Note.md¦)");
    complete("[](¦)", "new note.md", "[](<new note.md¦>)");
    complete(
        "![Map](o¦.png \"Keep title\")",
        "attachments/Project Map.png",
        "![Map](<attachments/Project Map.png¦> \"Keep title\")",
    );
    complete("[a](<one¦> 't')", "code(x).md", "[a](<code(x).md¦> 't')");
    complete("![](o¦ld)", "a&b [v2].png", r"![](<a\&b \[v2\].png¦>)");
    complete("![](a\n  fil¦e.png)", "file.png", "![](file.png¦)");
    complete("[x](a.¦md  )", "new.md", "[x](new.md¦  )");
    complete("[x](a.md ¦ )", "new.md", "[x](new.md¦)");
    complete("[a](tiny) [b](¦ab", "file.md", "[a](tiny) [b](file.md¦");
}

#[test]
fn table_completion_encodes_only_the_new_bytes() {
    let source = "| Name | Text |\n| --- | --- |\n| A | [[old\\|Α]] |";
    let at = source.find("old").unwrap();
    let mut session = Session::new("table".into(), source);
    let doc = Markdown::parse(&session.snapshot());
    let selection = Selection::caret(at);
    session.select(doc.revision, selection).unwrap();
    let target = doc.resource_at(selection).unwrap();
    assert_eq!(target.destination, "old");
    execute(
        &mut session,
        &doc,
        Command::CompleteResource {
            range: target.range,
            value: "link|pipe.md".into(),
        },
    )
    .unwrap()
    .unwrap();
    let new = Markdown::parse(&session.snapshot());
    assert_eq!(new.tables[0].alignments.len(), 2);
    assert!(
        new.source.contains(r"[[link&#x007C;pipe\|Α]]"),
        "{}",
        new.source
    );
    assert_eq!(
        new.resource_at(session.selection()).unwrap().destination,
        "link|pipe"
    );
    session.undo().unwrap().unwrap();
    assert_eq!(session.snapshot().text().to_string(), source);
}

#[test]
fn completion_moves_neither_a_stale_target_nor_an_adjacent_selection() {
    let mut s = Session::new("note".into(), "[[old]] [[other]]");
    let doc = Markdown::parse(&s.snapshot());
    let r = doc.resource_at(Selection::caret(4)).unwrap().range;
    s.select(doc.revision, Selection::caret(11)).unwrap();
    let command = Command::CompleteResource {
        range: r,
        value: "new".into(),
    };
    assert!(execute(&mut s, &doc, command).unwrap().is_none());
    assert!(s.undo().unwrap().is_none());
}

#[test]
fn rendered_labels_keep_the_same_literal_and_decoded_spelling_as_obim() {
    for (source, expected) in [
        ("[**bold** and _italic_](a)", "**bold** and _italic_"),
        (r"[a\]b](a b.txt)", r"a\]b"),
        ("[](<Directory/A B.md>)", "A B.md"),
        ("[](https://example.test/)", "https://example.test/"),
        (r"[[\book\file.md]]", "book/file.md"),
        (r"[[a\|b|A\|B]]", "A|B"),
        (r"[[my file.pdf#page=1]]", "my file.pdf#page=1"),
    ] {
        let doc = Markdown::parse(&Session::new("note".into(), source).snapshot());
        let shown =
            DisplayLine::project(&doc, 0, 0..source.len(), &(usize::MAX..usize::MAX), |_| {
                true
            });
        assert_eq!(shown.text, expected);
        let active = DisplayLine::project(&doc, 0, 0..source.len(), &(1..1), |_| true);
        if !source.contains("bold") {
            assert_eq!(active.text, source);
        }
    }
}

#[test]
fn checked_pdf_quotations_survive_markdown_entities_and_relative_resolution() {
    let check = "A419".repeat(8);
    let link =
        format!("[Source](../Lab/Report.pdf#obim-quote={check}&amp;page=2&amp;selection=4,1,6,9)");
    let doc = Markdown::parse(&Session::new("Claim.md".into(), &link).snapshot());
    let target = doc.resource_at(Selection::caret(3)).unwrap();
    let reference = PdfReference::parse_workspace(target.destination).unwrap();
    assert_eq!(reference.page, 2);
    assert_eq!(reference.path, "../Lab/Report.pdf");
    assert!(PdfReference::parse(target.destination).is_none());
    let focus = reference.focus.unwrap();
    assert_eq!(focus.selection_bounds(), Some(((4, 1), (6, 9))));
    assert!(focus.is_quote());
    let standalone = PdfReference::passage_link("Lab/Report.pdf", 2, Some(&focus)).unwrap();
    assert_eq!(
        standalone,
        format!(
            "[[Lab/Report.pdf#page=2&selection=4,1,6,9&obim-quote={}|Lab/Report, p. 2]]",
            check.to_lowercase()
        )
    );
    for fragment in [
        format!("page=2&obim-quote={check}&selection=3,1,3,1"),
        format!("page=2&obim-quote={check}&selection=1,2,2,3&obim-%71uote={check}"),
        format!("page=2&selection=1,2,2,3&obim-quote=g{}", &check[1..]),
        format!("page=2&annotation=1R&obim-quote={check}"),
    ] {
        let uri = format!("Report.pdf#{fragment}");
        assert!(PdfReference::is_reference(&uri));
        assert!(PdfReference::parse_workspace(&uri).is_none(), "{uri}");
    }
}

#[test]
fn structured_pdf_intents_are_distinct_from_their_source() {
    let text = "[[Notes 100% new.pdf#page=8&annotation=93R0|Look]] and [x](a.pdf#page=2&amp;selection=0,4,0,7)";
    let doc = Markdown::parse(&Session::new("note".into(), text).snapshot());
    let at = |s: &str| {
        doc.resource_at(Selection::caret(text.find(s).unwrap()))
            .unwrap()
    };
    let wiki = at("Notes");
    assert_eq!(
        wiki.destination,
        "Notes%20100%25%20new.pdf#page=8&annotation=93R0"
    );
    assert_eq!(
        PdfReference::parse(wiki.destination),
        Some(PdfReference {
            path: "Notes 100% new.pdf".into(),
            page: 8,
            focus: Some(PdfFocus::Annotation("93R0".into()))
        })
    );
    assert_eq!(
        PdfReference::parse(at("a.pdf").destination),
        Some(PdfReference {
            path: "a.pdf".into(),
            page: 2,
            focus: Some(PdfFocus::Selection {
                start: (0, 4),
                end: (0, 7)
            })
        })
    );
    for (param, fallback) in [
        ("selection=2,0,2,0", PdfFocus::InvalidSelection),
        ("annotation=bad", PdfFocus::InvalidAnnotation),
        ("selection=1,1,2,1000001", PdfFocus::InvalidSelection),
    ] {
        let reference = PdfReference::parse(&format!("x.pdf#page=3&{param}")).unwrap();
        assert_eq!(reference.page, 3);
        assert_eq!(reference.focus, Some(fallback));
    }
    let parent = "../a%2520b.pdf#page=2";
    assert!(PdfReference::parse(parent).is_none());
    assert_eq!(
        PdfReference::parse_workspace(parent).unwrap().path,
        "../a%20b.pdf"
    );
    for uri in [
        "/x.pdf#page=1",
        "%2E/x.pdf#page=1",
        "unescaped name.pdf#page=1",
        "bad%name.pdf#page=1",
        "file:///tmp/x.pdf#page=1",
        "x.pdf#page=0",
        "x.pdf#page=9007199254740992",
        "x.pdf#page=1&page=2",
        "x.pdf#page=1&script=x",
        "%2E%2e/x.pdf#page=4",
        "x.pdf#page=1&annotation=4R&selection=1,2,2,3",
        "a%2fb.pdf#page=1",
        "a%00b.pdf#page=1",
        "a%3Ab.pdf#page=1",
        "a.pdf#selection=1,1,1,2",
    ] {
        assert_eq!(PdfReference::parse(uri), None, "{uri}");
        assert_eq!(PdfReference::parse_workspace(uri), None, "{uri}");
    }
}

#[test]
fn canonical_unique_and_readable_heading_targets_agree() {
    let source = "---\ntitle: Sections\n---\n# Tasks\n## Tasks-1\n# Tasks\n## Żółć   déjà!\n### A [link](x) **bold**\n\n~~~\n# Hidden\n~~~\n\n🦀\n===\n\nFirst\nsecond\n---\n";
    let doc = Markdown::parse(&Session::new("note".into(), source).snapshot());
    let sections = doc.sections();
    let slugs = sections.iter().map(|s| s.slug.as_str()).collect::<Vec<_>>();
    assert_eq!(
        slugs,
        [
            "tasks",
            "tasks-1",
            "tasks-2",
            "żółć---déjà",
            "a-link-bold",
            "section",
            "first-second"
        ]
    );
    for h in &sections {
        assert_eq!(doc.anchor(&h.fragment()[1..]), Some(h.offset));
    }
    assert_eq!(doc.anchor("Tasks-2"), Some(sections[2].offset));
    assert_eq!(doc.anchor("a link bold"), Some(sections[4].offset));
    assert_eq!(doc.anchor(""), Some(0));
    assert_eq!(doc.anchor("broken%"), None);
    assert_eq!(doc.anchor("hidden"), None);
}

#[test]
fn only_web_urls_and_current_heading_fragments() {
    for target in [
        "file:///etc/hosts",
        "javascript:void(0)",
        "note.md",
        "data:text/html,test",
        "https://x@y.com/a",
        "///example.com",
        "https:///example.com",
        "//example.com\\share",
        "//server/share",
        "//host.local/share",
        "//alice@example.org",
        "//@example.org",
        "//example.org\n/sky",
    ] {
        assert!(web_link(target).is_none(), "{target}");
    }
    assert_eq!(
        web_link("https://example.com/a b").unwrap().as_str(),
        "https://example.com/a%20b"
    );
    assert_eq!(
        web_link("WWW.example.test").unwrap().as_str(),
        "https://www.example.test/"
    );
    assert_eq!(
        web_link("//example.org/sky?a=b#heading").unwrap().as_str(),
        "https://example.org/sky?a=b#heading"
    );
    assert!(web_link("https:local").is_none());
    let s = Session::new("x".into(), "## **Résumé** ✨\n\n### Čas letí\n");
    let doc = Markdown::parse(&s.snapshot());
    assert_eq!(doc.anchor("R%C3%A9sum%C3%A9%20✨"), Some(3));
    assert_eq!(doc.anchor("čas-letí"), Some(doc.headings[1].label.start));
    assert!(doc.anchor("missing").is_none());
}
