//! Small, editable examples. Copies are ordinary .knap.md files.
use obim_native_editor::ui::icons;

pub(super) struct Starter {
    pub title: &'static str,
    pub detail: &'static str,
    pub icon: &'static [u8],
    pub source: &'static str,
}

const MEETING: Starter = Starter {
    title: "Meeting notes",
    detail: "Discussion, decisions and actions",
    icon: icons::BOARD,
    source: r#"{% if new_note %}# {{ title }}{% else %}## Meeting notes{% endif %}

{{ date | date:"MMM D, YYYY" }} at {{ time }}

### Discussion

{% if selection %}{{ selection }}{% else %}What needs a decision?{% endif %}

### Decisions

### Action items

- [ ]
"#,
};

const DAY: Starter = Starter {
    title: "Daily plan",
    detail: "Priorities and reflection",
    icon: icons::CALENDAR,
    source: r#"# {{ weekday }}, {{ date | date:"MMMM D" }}

## Priorities

- [ ]
- [ ]
- [ ]

## Notes

{% if selection %}{{ selection }}{% endif %}

## Reflection

What should I carry into tomorrow?
"#,
};

const READING: Starter = Starter {
    title: "Reading notes",
    detail: "Quote the selection and respond",
    icon: icons::BOOK,
    source: r#"{% if pdf.reference %}## Passage

{{ pdf.quote }}

{{ pdf.reference }}

## My take

What claim does this support or challenge?

## Limitations

What can’t this passage establish?
{% else %}{% if new_note %}# {{ title }}{% else %}## Reading notes{% endif %}

{% if properties.author %}By {{ properties.author }} on {% endif %}{{ date }}
{% if new_note and file.path %}
From [[{{ file.path }}]]
{% endif %}

### Passage

{% if selection %}{{ selection | blockquote }}{% else %}> {% endif %}

### My take

How does this connect to what I already know?
{% endif %}"#,
};

const TASKS: Starter = Starter {
    title: "Task review",
    detail: "Summarize this note’s checklist",
    icon: icons::LIST_CHECK,
    source: r#"{% if new_note %}# {{ title }}{% else %}## Task review{% endif %}

{% if new_note and file.path %}{{ date }}
From [[{{ file.path }}]]{% else %}{{ date }}{% endif %}

{% for task in tasks %}- {{ task.text }} {% if task.completed %}(completed){% else %}(open){% endif %}
{% endfor %}

{% if tasks_truncated %}_Check the original note for the full list._

{% endif %}### Next step

- [ ]
"#,
};

const PROJECT: Starter = Starter {
    title: "Project brief",
    detail: "Outcome, scope and milestones",
    icon: icons::FLAG,
    source: r#"{% if new_note %}---
status: planned
created: {{ date }}
---

# {{ title }}{% else %}## Project brief{% endif %}

### Outcome

{% if selection %}{{ selection }}{% else %}What will change for the people using this?{% endif %}

### Scope

### Milestones

- [ ] Define success
- [ ] Review the first version
- [ ] Share results
"#,
};

const LOG: Starter = Starter {
    title: "Log entry",
    detail: "Timestamp the current selection",
    icon: icons::CLOCK,
    source: r#"- **{{ time }}** {{ selection }}"#,
};

const JSON_LIST: Starter = Starter {
    title: "JSON list",
    detail: "Turn an array into Markdown",
    icon: icons::CODE,
    source: r#"{% if new_note %}# {{ title }}

{% endif %}{{ data | list }}"#,
};

// Match whole words so that e.g. "Catalog" doesn't become a log entry.
pub(super) fn workspace_icon(title: &str) -> &'static [u8] {
    let title = title.to_ascii_lowercase();
    for word in title.split(|c: char| !c.is_alphanumeric()) {
        return match word {
            "meeting" | "standup" | "sync" => MEETING.icon,
            "daily" | "day" | "journal" => DAY.icon,
            "reading" | "book" | "excerpt" => READING.icon,
            "task" | "tasks" | "checklist" => TASKS.icon,
            "project" | "brief" => PROJECT.icon,
            "log" | "timestamp" => LOG.icon,
            "json" | "code" | "snippet" => JSON_LIST.icon,
            "image" | "photo" | "observation" | "observations" => icons::IMAGE,
            _ => continue,
        };
    }
    icons::FILE_TEXT
}

pub(super) fn starters(vars: &serde_json::Value, daily: bool) -> Vec<Starter> {
    // General starters can interpret raw selections as active Markdown.
    // PDF passages only offer the source-preserving built-in. Workspace
    // templates remain an explicit choice with access to the raw selection.
    if vars["pdf"]["reference"].is_string() {
        return vec![READING];
    }
    let mut list = vec![MEETING, DAY, READING, PROJECT, LOG];
    if vars["tasks"].as_array().is_some_and(|t| !t.is_empty()) {
        list.insert(2, TASKS);
    }
    if daily {
        list.swap(0, 1);
    } else if vars["selection"].as_str().is_some_and(|s| !s.is_empty()) {
        let i = list.iter().position(|s| s.title == READING.title).unwrap();
        list.swap(0, i);
    }
    if vars["data"].is_array() {
        list.insert(0, JSON_LIST);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::{icons, starters, workspace_icon};
    use crate::standalone::knap;
    use serde_json::json;

    #[test]
    fn workspace_icons_match_whole_words_and_starter_copies() {
        assert_eq!(workspace_icon("Field report"), icons::FILE_TEXT);
        assert_eq!(workspace_icon("Observation report"), icons::IMAGE);
        assert_eq!(workspace_icon("Catalog"), icons::FILE_TEXT);
        assert_eq!(workspace_icon("2026-MEETING_notes"), icons::BOARD);
        let all = starters(&json!({"tasks": [{}], "data": []}), false);
        for starter in all {
            assert_eq!(workspace_icon(starter.title), starter.icon);
        }
    }

    #[test]
    fn reading_notes_keep_the_checked_pdf_link_outside_the_literal_quote() {
        use obim_native_editor::markdown::{PdfFocus, PdfReference};

        let focus = PdfFocus::Quote {
            start: (0, 0),
            end: (1, 7),
            check: [3; 16],
        };
        let link = PdfReference::passage_link("A/Paper.pdf", 2, Some(&focus)).unwrap();
        let quote = "> Study \\[A\\] found a difference.\n> Follow-up was \\*brief\\*.";
        let vars = json!({
            "title": "Competing claims",
            "new_note": true,
            "file": { "path": "A/Paper.pdf" },
            "selection": "Study [A] found a difference.\nFollow-up was *brief*.",
            "pdf": { "page": 2, "quote": quote, "reference": &link },
        });
        let all = starters(&vars, false);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].title, "Reading notes");
        let text = knap::render(all[0].source, &vars).unwrap();
        assert!(text.starts_with("## Passage\n") && !text.contains("Competing claims"));
        assert!(text.contains(&format!("{quote}\n\n{link}\n\n## My take")));
        assert!(text.contains("## Limitations"));
        assert_eq!(text.matches("A/Paper.pdf").count(), 1);
        assert!(!text.contains("By ") && !text.contains("From [["));
        assert_eq!(
            knap::render("{{ file.path }} · {{ pdf.page }}", &vars).unwrap(),
            "A/Paper.pdf · 2"
        );
    }

    #[test]
    fn templates_use_real_knap_for_each_starter() {
        let vars = json!({"title":"Study", "new_note":true, "date":"2026-03-19", "weekday":"Thursday",
            "time":"10:05", "selection":"Light\nColour", "properties":{"author":"Toni"}, "file":{"path":"Book.md"},
            "tasks":[{"text":"Read", "completed":true}], "tasks_truncated":false, "data":["a","b"]});
        let all = starters(&vars, false);
        assert_eq!(all.len(), 7);
        for starter in all {
            let text = knap::render(starter.source, &vars)
                .unwrap_or_else(|e| panic!("{}: {e}", starter.title));
            assert!(!text.contains("{{") && !text.contains("{%"));
            match starter.title {
                "Task review" => {
                    assert!(text.contains(
                        "2026-03-19\nFrom [[Book.md]]\n\n- Read (completed)\n\n### Next step"
                    ));
                    let mut truncated = vars.clone();
                    truncated["tasks_truncated"] = true.into();
                    truncated["new_note"] = false.into();
                    let insert = knap::render(starter.source, &truncated).unwrap();
                    assert!(insert.contains("Read (completed)\n\n_Check the original note for the full list._\n\n### Next step"));
                }
                "Reading notes" => assert!(text.contains("> Light") && text.contains("Book.md")),
                "Daily plan" => assert!(text.contains("Thursday, March 19")),
                "Project brief" => assert!(text.starts_with("---\n")),
                "Meeting notes" => assert!(text.contains("Light\nColour")),
                "JSON list" => assert!(text.contains("- a")),
                _ => {}
            }
        }
    }
}
