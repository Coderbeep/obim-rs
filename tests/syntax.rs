use obim_native_editor::{
    Session,
    markdown::{Block, Kind, Markdown},
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    source: String,
    facts: Vec<String>,
}

fn facts(doc: &Markdown) -> Vec<String> {
    let mut result = Vec::new();
    for heading in &doc.headings {
        result.push(format!(
            "h{}:{}-{}",
            heading.level,
            heading.lines.start,
            heading.lines.end - 1
        ));
    }
    for code in &doc.code {
        result.push(format!("code:{}-{}", code.lines.start, code.lines.end - 1));
    }
    for table in &doc.tables {
        result.push(format!(
            "grid:{}-{}",
            table.lines.start,
            table.lines.end - 1
        ));
    }
    if let Some(yaml) = &doc.frontmatter {
        result.push(format!(
            "yaml:0-{}",
            doc.line_at(yaml.end.saturating_sub(1))
        ));
    }
    for (i, line) in doc.lines.iter().enumerate() {
        if line.block == Block::Rule {
            result.push(format!("rule:{i}-{i}"));
        }
        if line.item.as_ref().is_some_and(|item| item.task.is_some()) {
            result.push(format!("task:{i}-{i}"));
        }
    }
    for (id, span) in doc.spans.iter().enumerate() {
        if let Kind::Math { display, .. } = span.kind {
            let kind = if doc.lines[doc.line_at(span.range.start)].block == Block::Equation(id) {
                "block"
            } else if display {
                "display"
            } else {
                "inline"
            };
            result.push(format!("{kind}@{}..{}", span.range.start, span.range.end));
        }
    }
    result.sort();
    result
}

#[test]
fn matches_obim_grammar_and_recovery() {
    let cases: Vec<Case> = serde_json::from_str(include_str!("data/markdown-syntax.json")).unwrap();
    let mut errors = vec![];
    for (i, case) in cases.iter().enumerate() {
        let doc = Markdown::parse(&Session::new("source".into(), &case.source).snapshot());
        let actual = facts(&doc);
        if actual != case.facts {
            errors.push(format!(
                "{i} {:?}: {actual:?} expected {:?}",
                case.source, case.facts
            ));
        }
    }
    assert!(
        errors.is_empty(),
        "{} mismatches in {} cases\n{}",
        errors.len(),
        cases.len(),
        errors.join("\n")
    );
    println!("{} grammar and syntax recovery cases passed", cases.len());
}
