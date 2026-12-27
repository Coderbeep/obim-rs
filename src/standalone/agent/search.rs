//! Discovery uses the same no-follow catalog and compact content filters as
//! Quick Open. Capture dirty ropes once, and do all text matching off the UI.
use super::{AppView, Command, Failure, Folder, Result, note, schema};
use crate::standalone::{disk::Stamp, explorer::NoteFilter};
use gpui::App;
use obim_native_editor::Snapshot;
use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    time::Instant,
};

const DEFAULT: usize = 25;
const MAX: usize = 100;

pub(super) struct Search {
    folder: PathBuf,
    after: Option<PathBuf>,
    limit: usize,
    query: Option<String>,
    page: Option<Value>,
}

pub(super) struct Sources {
    filter: NoteFilter,
    drafts: HashMap<note::Key, Snapshot>,
}

impl AppView {
    pub(super) fn agent_workspace(&self, folder: &Folder, cx: &App) -> Value {
        let active = Self::note_key(&self.file, &folder.path)
            .filter(|key| !self.tasks.shown && key.to_str().is_some_and(schema::valid_path) && folder.contains_file(key))
            .map(|key| {
                let session = &self.editor.read(cx).input.session;
                let selection = session.selection();
                let snapshot = session.snapshot();
                let text = snapshot.text();
                json!({"path":key, "hasUnsavedEdits":self.changed(cx),
                    "selection":{"start":text.byte_to_char(selection.start()),"end":text.byte_to_char(selection.end())}})
            });
        let today = note::today();
        json!({
            "today":today,
            "dailyNoteFolder":self.explorer.daily_directory,
            "todayNotePath":self.explorer.daily_directory.join(format!("{today}.md")),
            "taskFolder":self.explorer.task_directory,
            "activeNote":active
        })
    }

    pub(super) fn search_sources(&self, search: &Search, cx: &App) -> Sources {
        Sources {
            filter: self.explorer.note_filter(search.query.as_deref()),
            drafts: self
                .workspace_notes()
                .filter(|(_, id)| self.tab_changed(*id, cx))
                .map(|(key, id)| (key, self.tab_editor(id).read(cx).input.session.snapshot()))
                .collect(),
        }
    }
}

fn input_schema(tool: &str) -> Value {
    let mut properties = json!({});
    let mut required = json!([]);
    if tool != "get_workspace" {
        properties = json!({
            "folder":{"type":"string","maxLength":8192,"description":"Relative folder, searched recursively. Omit for the entire workspace."},
            "after":{"type":"string","maxLength":8192,"description":"Pass nextAfter from the previous page."},
            "limit":{"type":"integer","minimum":1,"maximum":MAX,"default":DEFAULT}
        });
    }
    if tool == "search_notes" {
        properties["query"] = json!({"type":"string","minLength":1,"maxLength":512});
        required = json!(["query"]);
    }
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

pub(super) fn tools() -> Vec<Value> {
    [
        ("get_workspace","Find the active Markdown note and selection, today's local date and daily note path, and the configured task and daily folders. Selection offsets are Unicode characters, end exclusive. Use get_note to read the current source."),
        ("list_notes","Browse workspace Markdown paths in order, including tasks and unsaved draft flags. Optional folder. Use nextAfter to continue until null."),
        ("search_notes","Find a literal phrase in Markdown or paths, ignoring case. Includes unsaved edits. Returns the first excerpt and character offset per content hit. Pass nextAfter as after until null, even after an empty page. Use get_note before editing."),
    ].into_iter().map(|(name,description)| json!({
        "name":name,"description":description,"inputSchema":input_schema(name),
        "annotations":{"readOnlyHint":true,"destructiveHint":false}
    })).collect()
}

pub(super) fn parse_workspace(input: &Value) -> std::result::Result<Command, &'static str> {
    schema::object(input, &input_schema("get_workspace"))?;
    Ok(Command::Workspace)
}

pub(super) fn parse(tool: &str, input: &Value) -> std::result::Result<Search, &'static str> {
    let args = schema::object(input, &input_schema(tool))?;
    let folder = args
        .get("folder")
        .map(|v| schema::string(v, 8192))
        .transpose()?
        .unwrap_or("");
    if !folder.is_empty() && !schema::valid_path(&format!("{folder}/a.md")) {
        return Err("Use a workspace-relative folder without hidden components.");
    }
    let after = args
        .get("after")
        .map(|v| schema::string(v, 8192))
        .transpose()?;
    if after.is_some_and(|s| !schema::valid_path(s)) {
        return Err("Use nextAfter from the previous page.");
    }
    let limit = match args.get("limit") {
        Some(n) => n
            .as_u64()
            .filter(|n| (1..=MAX as u64).contains(n))
            .ok_or("Choose a limit between 1 and 100.")? as usize,
        None => DEFAULT,
    };
    let query = args
        .get("query")
        .map(|v| schema::string(v, 512))
        .transpose()?;
    if query.is_some_and(|s| s.trim().is_empty()) {
        return Err("Enter a nonempty search phrase.");
    }
    Ok(Search {
        folder: folder.into(),
        after: after.map(PathBuf::from),
        limit,
        query: query.map(str::to_owned),
        page: None,
    })
}

// Accept a single complete UTF-8 revision. Avoid constructing an editor for
// each candidate or returning diagnostics containing native paths.
fn read(root: &Folder, path: &Path) -> Option<String> {
    let file = root.regular(path).ok()?;
    let meta = file.metadata().ok()?;
    if meta.len() > note::MAX_BYTES as u64 {
        return None;
    }
    let mut text = String::new();
    file.take(note::MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 == meta.len()
        && !text.contains('\0')
        && Stamp::current(&root.path.join(path)) == Some(Stamp::of(&meta)))
    .then_some(text)
}

fn hit(pattern: &Regex, text: &str, row: &mut Value) -> bool {
    let Some(found) = pattern.find(text) else {
        return false;
    };
    let prefix = &text[..found.start()];
    let start = prefix.char_indices().rev().nth(59).map_or(0, |(i, _)| i);
    row["excerpt"] = json!(text[start..].chars().take(240).collect::<String>());
    row["offset"] = json!(prefix.chars().count());
    true
}

impl Search {
    pub(super) fn run(&mut self, root: &Folder, sources: Sources, deadline: Instant) {
        let pattern = self.query.as_ref().map(|q| {
            RegexBuilder::new(&regex::escape(q))
                .case_insensitive(true)
                .build()
                .expect("bounded literal")
        });
        let path_hit = |path: &Path| {
            pattern
                .as_ref()
                .is_some_and(|re| re.is_match(path.to_str().unwrap_or_default()))
        };
        let (paths, complete) = sources.filter.candidates(
            root,
            |path| {
                path.starts_with(&self.folder)
                    && self.after.as_deref().is_none_or(|after| path > after)
                    && path.to_str().is_some_and(schema::valid_path)
            },
            |path| sources.drafts.contains_key(path) || path_hit(path),
            || Instant::now() < deadline,
        );
        let mut rows = Vec::new();
        let mut bytes = 0;
        let mut next = None;
        let mut partial = !complete;
        for (i, path) in paths.iter().enumerate() {
            if Instant::now() >= deadline {
                return;
            }
            // Bound one worker turn even for broad queries on a cold library.
            if i >= 2000 || rows.len() == self.limit || bytes >= 32 * 1024 * 1024 {
                next = Some(&paths[i - 1]);
                break;
            }
            let draft = sources.drafts.get(path);
            let mut row = json!({"path":path,"hasUnsavedEdits":draft.is_some()});
            if let Some(re) = &pattern {
                let source = match draft {
                    Some(s) if s.len_bytes() <= note::MAX_BYTES => Some(s.text().to_string()),
                    Some(_) => None,
                    None => read(root, path),
                };
                let found = if let Some(text) = source {
                    bytes += text.len();
                    hit(re, &text, &mut row)
                } else {
                    partial = true;
                    false
                };
                if !found && !path_hit(path) {
                    continue;
                }
            }
            rows.push(row);
        }
        self.page = Some(json!({"notes":rows,"nextAfter":next,"partial":partial}));
    }

    pub(super) fn result(self) -> Result<Value> {
        self.page.ok_or(Failure::Message(
            "Search timed out. Narrow the folder or query.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_rejects_ambiguous_scopes_and_unsupported_arguments() {
        for args in [
            json!({"folder":".."}),
            json!({"folder":"a/.hidden"}),
            json!({"folder":"/private"}),
            json!({"after":"../a.md"}),
            json!({"limit":0}),
            json!({"limit":101}),
            json!({"name":"A"}),
        ] {
            assert!(parse("list_notes", &args).is_err());
        }
        assert!(parse("search_notes", &json!({"query":"  "})).is_err());
        assert!(parse("search_notes", &json!({})).is_err());
        assert!(parse_workspace(&json!({"path":"A.md"})).is_err());
    }
}
