//! Freeze the active draft once per sheet. Templates receive values, never
//! editor handles, absolute paths, clipboard contents or other notes.
use super::*;
use obim_native_editor::{frontmatter, markdown::Markdown};
use serde_json::{Value, json};

pub(super) const MAX_SELECTION_BYTES: usize = PlainTextEditor::MAX_MARKDOWN_SELECTION_BYTES;
const MAX_TASKS: usize = 100;
const MAX_TASK_TEXT: usize = 64 * 1024;

impl AppView {
    pub(super) fn template_variables(&self, excerpt: Option<&pdf::Excerpt>, cx: &mut App) -> Value {
        let now = chrono::Local::now();
        let mut vars = json!({
            "date": now.format("%Y-%m-%d").to_string(),
            "time": now.format("%H:%M").to_string(),
            "weekday": now.format("%A").to_string(),
            "title": "",
            "file": {"name": "", "path": "", "folder": ""},
            "selection": "",
            "data": null,
            "properties": {},
            "tasks": [],
            "tasks_truncated": false,
        });
        if let Some(excerpt) = excerpt {
            set_file(&mut vars, &excerpt.path);
            vars["selection"] = json!(excerpt.selection);
            vars["pdf"] = json!({
                "page": excerpt.page,
                "quote": excerpt.quote,
                "reference": excerpt.reference,
            });
            return vars;
        }
        if self.tasks.shown || !self.file.is_text() || self.editor.read(cx).input.held() {
            return vars;
        }

        // command_file_name falls back to the tab name outside a workspace.
        set_file(&mut vars, &self.command_file_name());

        let editor = self.editor.read(cx);
        let (selection, data) = inputs(&editor.input.session, editor.is_json());
        vars["selection"] = Value::String(selection);
        vars["data"] = data;
        if editor.mode() != EditorMode::PlainText {
            if let Some(header) = editor.properties() {
                vars["properties"] = properties(header);
            }
            if let Some(doc) = self
                .editor
                .update(cx, |editor, _| editor.markdown_snapshot())
            {
                let (tasks, truncated) = checklist(&doc);
                vars["tasks"] = Value::Array(tasks);
                vars["tasks_truncated"] = Value::Bool(truncated);
            } else {
                // Large documents have no structural index. A carry-forward
                // template must not mistake missing results for zero tasks.
                vars["tasks_truncated"] = Value::Bool(true);
            }
        }
        vars
    }
}

fn set_file(vars: &mut Value, relative: &str) {
    let path = Path::new(relative);
    vars["title"] = json!(path.file_stem().unwrap_or_default().to_string_lossy());
    vars["file"] = json!({
        "name": path.file_name().unwrap_or_default().to_string_lossy(),
        "path": relative,
        "folder": path.parent().unwrap_or(Path::new("")).to_string_lossy(),
    });
}

fn inputs(session: &Session, json_document: bool) -> (String, Value) {
    let snapshot = session.snapshot();
    let range = session.selection().bytes();
    if !range.is_empty() {
        // A selection scopes the input even when it isn't valid JSON. Never
        // substitute a whole document for a partial or oversized selection.
        if range.len() > MAX_SELECTION_BYTES {
            return (String::new(), Value::Null);
        }
        let text = snapshot.text().byte_slice(range).to_string();
        let data = serde_json::from_str(&text).unwrap_or_default();
        return (text, data);
    }
    let data = if json_document && snapshot.len_bytes() <= MAX_SELECTION_BYTES {
        serde_json::from_str(&snapshot.text().to_string()).unwrap_or_default()
    } else {
        Value::Null
    };
    (String::new(), data)
}

fn properties(header: &frontmatter::Parsed) -> Value {
    use frontmatter::Value as Field;
    Value::Object(
        header
            .fields
            .iter()
            .filter_map(|field| {
                let value = match &field.value {
                    Field::Text(s) | Field::Date(s) => json!(s),
                    Field::Number(n) => json!(n),
                    Field::Boolean(b) => json!(b),
                    Field::List(items) => json!(items),
                    Field::Null => Value::Null,
                    Field::Unsupported => return None,
                };
                Some((field.key.clone(), value))
            })
            .collect(),
    )
}

fn checklist(doc: &Markdown) -> (Vec<Value>, bool) {
    let mut tasks = Vec::new();
    let mut remaining = MAX_TASK_TEXT;
    for line in &doc.lines {
        let Some((marker, completed)) = line.item.as_ref().and_then(|item| item.task.as_ref())
        else {
            continue;
        };
        // Preserve inline Markdown for reuse in a new note.
        let text = doc.source[marker.end..line.range.end].trim();
        if tasks.len() == MAX_TASKS || text.len() > remaining {
            return (tasks, true);
        }
        remaining -= text.len();
        tasks.push(json!({"text": text, "completed": completed}));
    }
    (tasks, false)
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_SELECTION_BYTES, MAX_TASK_TEXT, MAX_TASKS, Markdown, Session, Value, checklist,
        frontmatter, inputs, json, properties,
    };
    use obim_native_editor::{Revision, Selection};

    #[test]
    fn selection_is_verbatim_and_scopes_json_to_the_selected_value() {
        let source = "{\"rows\": [\"🌱\", 2] \r\n}";
        let mut session = Session::new("source".into(), source);
        assert_eq!(inputs(&session, false), (String::new(), Value::Null));
        assert_eq!(inputs(&session, true).1, json!({"rows": ["🌱", 2]}));
        let end = source.len() - 1;
        session
            .select(Revision(0), Selection::range(end, 8))
            .unwrap();
        assert_eq!(
            inputs(&session, false),
            (" [\"🌱\", 2] \r\n".into(), json!(["🌱", 2]))
        );
        session.select(Revision(0), Selection::range(0, 3)).unwrap();
        assert_eq!(inputs(&session, true), ("{\"r".into(), Value::Null));
    }

    #[test]
    fn oversized_input_is_omitted_instead_of_truncated() {
        let source = format!("\"{}\"", "a".repeat(MAX_SELECTION_BYTES));
        let mut session = Session::new("source".into(), &source);
        assert_eq!(inputs(&session, true), (String::new(), Value::Null));
        session
            .select(Revision(0), Selection::range(0, source.len()))
            .unwrap();
        assert_eq!(inputs(&session, true), (String::new(), Value::Null));
    }

    #[test]
    fn properties_match_the_editor_and_keep_types() {
        let header = frontmatter::parse(
            "---\ntags: [sun, moon]\ndue: 2026-12-26\nweight: 1.5\ndone: false\nother: {nested: 2}\n---\n",
        );
        assert_eq!(
            properties(&header),
            json!({"tags": ["sun", "moon"], "due": "2026-12-26", "weight": 1.5, "done": false})
        );
        assert_eq!(
            properties(&frontmatter::parse("---\na: 1\na: 2\n---")),
            json!({})
        );
    }

    #[test]
    fn tasks_follow_markdown_and_signal_limits() {
        let parse = |text: &str| Markdown::parse(&Session::new("note".into(), text).snapshot());
        let doc = parse("- [ ] **Start**\n- [x] Finish\n\n```\n- [ ] ignored\n```");
        assert_eq!(
            checklist(&doc),
            (
                vec![
                    json!({"text": "**Start**", "completed": false}),
                    json!({"text": "Finish", "completed": true}),
                ],
                false
            )
        );
        let doc = parse(&"- [ ] item\n".repeat(MAX_TASKS + 1));
        let (tasks, truncated) = checklist(&doc);
        assert!(truncated);
        assert_eq!(tasks.len(), MAX_TASKS);
        let doc = parse(&format!("- [ ] {}", "a".repeat(MAX_TASK_TEXT + 1)));
        assert_eq!(checklist(&doc), (vec![], true));
    }
}
