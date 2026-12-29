//! Prepare on a private session. Only a parsed, validated transaction can
//! reach the preview and the editor applies that same transaction once.
use super::{Action, Markdown, Session, candidates, decisions, list};
use obim_native_editor::{
    Edit, HistoryGroup, Origin, Selection, Transaction,
    markdown::{Block, Kind},
    surface::{PreviewImage, PrintMath},
};

pub(super) struct Rewrite {
    pub action: Action,
    pub transaction: Transaction,
    pub picture: Option<PreviewImage>,
}

impl Rewrite {
    pub fn source(&self) -> &str {
        &self.transaction.edits[0].insert
    }
}

#[derive(Default)]
pub(super) struct Prepared {
    pub actions: Vec<Action>,
    pub rewrites: Vec<Rewrite>,
}

impl Prepared {
    pub fn get(&self, action: Action) -> Option<&Rewrite> {
        self.rewrites.iter().find(|r| r.action == action)
    }
}

pub(super) fn prepare(
    session: &Session,
    task: bool,
    extract: bool,
    kev: bool,
    dark: bool,
) -> Prepared {
    use Action::*;
    let mut result = Prepared::default();
    let range = session.selection().bytes();
    if session.selections().is_multiple()
        || range.is_empty()
        || range.len() > 32 * 1024
        || session.is_read_only()
    {
        return result;
    }
    let doc = Markdown::parse(&session.snapshot());
    let choices = candidates(&doc, range.clone(), task, extract);
    if choices.is_empty() {
        return result;
    }
    let first = doc.line_at(range.start);
    let context = (first.saturating_sub(2)..first)
        .rev()
        .take_while(|&i| matches!(doc.lines[i].block, Block::Text | Block::Heading(_)))
        .map(|i| doc.text(i).trim())
        .find(|t| !t.is_empty() && t.len() <= 160 && (t.ends_with(':') || t.starts_with('#')))
        .unwrap_or_default();
    let nearby = if choices.contains(&BulletList) {
        list::nearby(&doc, first, doc.line_at(range.end - 1))
    } else {
        None
    };
    let actions = decisions::rank_selection(&doc.source[range], context, nearby, &choices, kev);
    for action in actions {
        if matches!(action, NewTask | Extract) {
            result.actions.push(action);
        } else if action.list() {
            let from = result.rewrites.len();
            for variant in [BulletList, NumberedList, Checklist] {
                if choices.contains(&variant)
                    && let Some(plan) = build(session, &doc, variant, dark)
                {
                    result.rewrites.push(plan);
                }
            }
            if let Some(first) = result.rewrites.get(from) {
                result.actions.push(if result.get(action).is_some() {
                    action
                } else {
                    first.action
                });
            }
        } else if let Some(plan) = build(session, &doc, action, dark) {
            result.actions.push(action);
            result.rewrites.push(plan);
        }
    }
    result
}

fn build(session: &Session, doc: &Markdown, action: Action, dark: bool) -> Option<Rewrite> {
    use Action::*;
    let selection = session.selection();
    let mut range = selection.bytes();
    let first = doc.line_at(range.start);
    let last = doc.line_at(range.end - 1);
    let eol = doc.newline(first);
    // Preserve unselected whitespace. Prefix edits address the logical rows.
    if action.list() || action == Quote {
        range = doc.lines[first].range.start..doc.lines[last].range.end;
    } else {
        let raw = &doc.source[range.clone()];
        range.start += raw.len() - raw.trim_start().len();
        range.end = range.start + raw.trim().len();
    }
    let raw = &doc.source[range.clone()];
    let before = &doc.source[..range.start];
    let after = &doc.source[range.end..];
    let mut offset = 0;
    let (mut value, caret) = match action {
        NumberedList | BulletList | Checklist => {
            let previous = if action == NumberedList {
                list::preceding_count(doc, first)
            } else {
                0
            };
            (list::rewrite(raw, action, previous)?, None)
        }
        Quote => (format!("> {}", raw.replace('\n', "\n> ")), None),
        Link => {
            let label = raw
                .replace('\\', "\\\\")
                .replace('[', "\\[")
                .replace(']', "\\]");
            let link = format!("[{label}]()");
            let at = link.len() - 1;
            (link, Some(at))
        }
        Equation | InlineMath => {
            let body = decisions::math::normalize(raw);
            let fence = if action == Equation {
                format!("$${eol}{body}{eol}$$")
            } else {
                format!("${body}$")
            };
            (fence, None)
        }
        _ => return None,
    };
    let len = value.len();
    // Separate neighboring paragraphs, avoiding lazy continuation into a list or quote.
    if action.list() || matches!(action, Quote | Equation) {
        if first > 0 && !doc.text(first - 1).trim().is_empty() && before.ends_with('\n') {
            value.insert_str(0, eol);
            offset = eol.len();
        }
        if last + 1 < doc.lines.len()
            && !doc.text(last + 1).trim().is_empty()
            && after.starts_with(['\n', '\r'])
        {
            value.push_str(eol);
        }
    }
    let output = range.start + offset..range.start + offset + len;
    let selection_after = if let Some(at) = caret {
        Selection::caret(output.start + at)
    } else if selection.head.offset.0 < selection.anchor.offset.0 {
        Selection::range(output.end, output.start)
    } else {
        Selection::range(output.start, output.end)
    };
    let transaction = Transaction {
        expected_revision: doc.revision,
        edits: vec![Edit::new(range, value)],
        selection_after,
        origin: Origin::Command,
        history_group: HistoryGroup::Isolated,
    };
    let mut fork = session.fork_view();
    fork.apply(transaction.clone()).ok()?;
    let parsed = Markdown::parse(&fork.snapshot());
    if !parsed.source.starts_with(before)
        || !parsed.source.ends_with(after)
        || parsed.frontmatter != doc.frontmatter
        || parsed.source.get(output.clone()).is_none()
    {
        return None;
    }
    let mut picture = None;
    let valid = match action {
        NumberedList | BulletList | Checklist => list::valid(&parsed, output.clone(), action),
        Quote => {
            let rows = &parsed.lines[parsed.line_at(output.start)..=parsed.line_at(output.end - 1)];
            rows.len() == raw.lines().count()
                && rows.iter().all(|l| {
                    l.quote_depth == 1
                        && l.callout.is_none()
                        && l.item.is_none()
                        && l.block == Block::Text
                })
        }
        Link => parsed.spans.iter().any(|s| {
            s.range == output
                && matches!(&s.kind,Kind::Link{image:false,destination,target,..}
                 if destination.is_empty() && target.closed)
        }),
        Equation | InlineMath => {
            let display = action == Equation;
            let (id, span) = parsed
                .spans
                .iter()
                .enumerate()
                .find(|(_, s)| s.range == output)?;
            let Kind::Math {
                expression,
                display: shown,
            } = &span.kind
            else {
                return None;
            };
            if *shown != display
                || (display
                    && parsed.lines[parsed.line_at(output.start)].block != Block::Equation(id))
                || expression.trim().replace("\r\n", "\n")
                    != decisions::math::normalize(raw).replace("\r\n", "\n")
            {
                return None;
            }
            picture = Some(PrintMath::default().preview(expression, display, dark)?);
            true
        }
        _ => false,
    };
    valid.then_some(Rewrite {
        action,
        transaction,
        picture,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;
    fn select(src: &str, part: &str) -> Session {
        let mut s = Session::new("memory".into(), src);
        let at = src.find(part).unwrap();
        s.select(s.snapshot().revision, Selection::range(at + part.len(), at))
            .unwrap();
        s
    }
    fn preview(s: &Session) -> Prepared {
        prepare(s, true, true, false, false)
    }
    #[test]
    fn inline_and_display_math_must_render_before_acceptance() {
        for (src, part, action, result) in [
            (
                "Let x² + y² be fixed.",
                "x² + y²",
                InlineMath,
                "Let $x^{2} + y^{2}$ be fixed.",
            ),
            (
                "# Orbit\r\nx₁ ≥ 0\r\nBody",
                "x₁ ≥ 0",
                Equation,
                "# Orbit\r\n\r\n$$\r\nx_{1} \\geq 0\r\n$$\r\n\r\nBody",
            ),
            (
                "x+y\nz+w",
                "x+y\nz+w",
                Equation,
                "$$\n\\begin{aligned}\n&x+y \\\\\n&z+w\n\\end{aligned}\n$$",
            ),
            (
                "x=1\ny=2",
                "x=1\ny=2",
                Equation,
                "$$\n\\begin{aligned}\nx&=1 \\\\\ny&=2\n\\end{aligned}\n$$",
            ),
            (
                "---\ntags: [math]\n---\n\nx^2 + y^2",
                "x^2 + y^2",
                Equation,
                "---\ntags: [math]\n---\n\n$$\nx^2 + y^2\n$$",
            ),
        ] {
            let mut s = select(src, part);
            let prepared = preview(&s);
            assert_eq!(prepared.actions, [action]);
            let found = prepared.get(action).unwrap();
            assert!(found.picture.is_some());
            assert_eq!(s.snapshot().text(), src);
            s.apply(found.transaction.clone()).unwrap();
            assert_eq!(s.snapshot().text(), result);
            assert!(s.apply(found.transaction.clone()).is_err());
            assert!(preview(&s).rewrites.is_empty());
            s.undo().unwrap();
            assert_eq!(s.snapshot().text(), src);
        }
        for value in [
            r"\unknownObimCommand{x}",
            r"\frac{1}{",
            r"$x^2$",
            "\x60x^2\x60",
            "https://example.org?q=1",
            "x == y",
        ] {
            assert!(
                preview(&select(value, value)).rewrites.is_empty(),
                "{value}"
            );
        }
    }
    #[test]
    fn one_list_control_three_safe_transactions() {
        let src = "Steps:\nOpen file\nWrite text\nAfter";
        let part = "Open file\nWrite text";
        let s = select(src, part);
        let p = preview(&s);
        assert_eq!(p.actions, [NumberedList]);
        for (a, want) in [
            (NumberedList, "1. Open file\n2. Write text"),
            (BulletList, "- Open file\n- Write text"),
            (Checklist, "- [ ] Open file\n- [ ] Write text"),
        ] {
            let mut fork = s.fork_view();
            let plan = p.get(a).unwrap();
            assert_eq!(plan.source().trim(), want);
            fork.apply(plan.transaction.clone()).unwrap();
            assert_eq!(
                fork.snapshot().text().to_string(),
                format!("Steps:\n\n{want}\n\nAfter")
            );
            fork.undo().unwrap();
            assert_eq!(fork.snapshot().text(), src);
            assert_eq!(fork.selection(), s.selection());
        }
        for (src, part) in [
            ("- One\n- Two", "- One\n- Two"),
            ("New York\nNew Jersey", "York\nNew Jersey"),
            ("A\n\nB", "A\n\nB"),
            ("Alpha\nBeta\n\n    code", "Alpha\nBeta"),
            ("Alpha\nBeta\n\n  - Existing", "Alpha\nBeta"),
            ("Alpha\nBeta\n\n\tindented", "Alpha\nBeta"),
            ("Alpha **bold\nstill** Beta", "Alpha **bold\nstill** Beta"),
            ("First\n  Nest\n Unknown", "First\n  Nest\n Unknown"),
        ] {
            assert!(preview(&select(src, part)).rewrites.is_empty());
        }
    }
    #[test]
    fn surrounding_list_style_is_local_and_never_overrides_explicit_steps() {
        let part = "Alpha\nBeta";
        for (prefix, expected) in [
            ("1. First\n2. Second\n\n", NumberedList),
            ("- First\n- Second\n\n", BulletList),
            ("1. First\n2. Second\n\n# Packing\n", Checklist),
            ("- [ ] Pack\n\nSteps:\n", NumberedList),
        ] {
            let s = select(&format!("{prefix}{part}"), part);
            let p = preview(&s);
            assert_eq!(p.actions, [expected], "{prefix:?}");
            assert_eq!(p.rewrites.len(), 3);
        }
        let continued = select("1. First\n2. Second\n\nAlpha\nBeta", part);
        assert_eq!(
            preview(&continued).get(NumberedList).unwrap().source(),
            "3. Alpha\n4. Beta"
        );
        let prepend = select("Alpha\nBeta\n\n1. First\n2. Second", part);
        assert!(preview(&prepend).get(NumberedList).is_none());
    }

    #[test]
    fn links_and_quotes_are_previewed_without_losing_source() {
        for (input, action, expected) in [
            ("Ada Lovelace", Link, "[Ada Lovelace]()"),
            ("“Wait.”", Quote, "> “Wait.”"),
        ] {
            let s = select(input, input);
            assert_eq!(preview(&s).get(action).unwrap().source(), expected);
            assert_eq!(s.snapshot().text(), input);
        }
    }
}
