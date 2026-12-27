//! Keep validation and discovery in step, including nested edit objects.
use super::{Edit, NoteCommand};
use crate::standalone::{
    agent::schema::{expected_version, object, path, string},
    explorer::NewKind,
    tasks::note::MAX_BYTES,
};
use serde_json::{Value, json};

const MAX_INPUT: usize = 512 * 1024;
const MAX_EDITS: usize = 32;
const MAX_PAGE: usize = 64_000;
const PAGE: usize = 16_000;

fn schema(name: &str) -> Option<Value> {
    let path = json!({"type":"string","maxLength":8192,"description":"Workspace-relative .md or .markdown path."});
    let text = json!({"type":"string","maxLength":MAX_INPUT});
    let (properties, required) = match name {
        "get_note" => (
            json!({
                "path":path,
                "offset":{"type":"integer","minimum":0,"maximum":MAX_BYTES,"default":0},
                "limit":{"type":"integer","minimum":1,"maximum":MAX_PAGE,"default":PAGE}
            }),
            json!(["path"]),
        ),
        "create_note" => (
            json!({"path":path,"content":text}),
            json!(["path", "content"]),
        ),
        "update_note" => (
            json!({
                "path":path,"expectedVersion":{"type":"string","pattern":"^[a-f0-9]{64}$"},
                "content":text,
                "append":{"type":"string","minLength":1,"maxLength":MAX_INPUT},
                "edits":{"type":"array","minItems":1,"maxItems":MAX_EDITS,"items":{
                    "type":"object","properties":{
                        "oldText":{"type":"string","minLength":1,"maxLength":MAX_INPUT},
                        "newText":text
                    },
                    "required":["oldText","newText"],"additionalProperties":false
                }}
            }),
            json!(["path", "expectedVersion"]),
        ),
        _ => return None,
    };
    let mut schema = json!({
        "type":"object","properties":properties,"required":required,"additionalProperties":false
    });
    if name == "update_note" {
        schema["minProperties"] = json!(3);
        schema["maxProperties"] = json!(3);
    }
    Some(schema)
}

pub(in crate::standalone::agent) fn tools() -> Vec<Value> {
    [
        ("get_note", "Read Markdown including frontmatter and unsaved edits, up to 2 MiB. Offset and limit count Unicode characters. Continue from nextOffset until null, checking version across pages. Use task tools to change a task."),
        ("create_note", "Create a Markdown note, including missing folders. Never overwrites. If the path exists after a timeout, check get_note. For tasks use create_task."),
        ("update_note", "Save a note and any stable draft using its get_note version. Supply exactly one of edits (each oldText must occur once, without overlap in the original), append (literal text), or content (replace the entire note, including frontmatter). On stale_version, read again. Use update_task for tasks."),
    ].into_iter().map(|(name,description)| json!({
        "name":name,"description":description,"inputSchema":schema(name).unwrap(),
        "annotations":{"readOnlyHint":name=="get_note","destructiveHint":name=="update_note"}
    })).collect()
}

pub(in crate::standalone::agent) fn parse(
    name: &str,
    input: &Value,
) -> Result<NoteCommand, &'static str> {
    let schema = schema(name).ok_or("Unknown note tool.")?;
    let args = object(input, &schema)?;
    let path = path(args)?;
    Ok(match name {
        "get_note" => {
            let number = |name: &str, default, min, max| {
                args.get(name)
                    .map(|v| {
                        v.as_u64()
                            .and_then(|n| usize::try_from(n).ok())
                            .filter(|n| (min..=max).contains(n))
                            .ok_or("Use a valid character offset and limit.")
                    })
                    .transpose()
                    .map(|value| value.unwrap_or(default))
            };
            NoteCommand::Get {
                path,
                offset: number("offset", 0, 0, MAX_BYTES)?,
                limit: number("limit", PAGE, 1, MAX_PAGE)?,
            }
        }
        "create_note" => {
            for part in path.iter() {
                let name = part.to_str().ok_or("Invalid note path.")?;
                if !NewKind::Folder.filename(name).is_ok_and(|s| s == name) {
                    return Err("Use portable note and folder names.");
                }
            }
            NoteCommand::Create {
                path,
                content: string(&args["content"], MAX_INPUT)?.to_owned(),
            }
        }
        "update_note" => {
            let version = expected_version(args)?;
            let edit = match (args.get("content"), args.get("append"), args.get("edits")) {
                (Some(text), None, None) => Edit::Replace(string(text, MAX_INPUT)?.to_owned()),
                (None, Some(text), None) => {
                    let text = string(text, MAX_INPUT)?;
                    if text.is_empty() {
                        return Err("Append at least one character.");
                    }
                    Edit::Append(text.to_owned())
                }
                (None, None, Some(list)) => {
                    let items = list
                        .as_array()
                        .filter(|items| (1..=MAX_EDITS).contains(&items.len()))
                        .ok_or("Supply 1 to 32 edits.")?;
                    let mut edits = Vec::with_capacity(items.len());
                    for item in items {
                        let pair = object(item, &schema["properties"]["edits"]["items"])?;
                        let old = string(&pair["oldText"], MAX_INPUT)?;
                        if old.is_empty() {
                            return Err("Supply nonempty oldText for every edit.");
                        }
                        let new = string(&pair["newText"], MAX_INPUT)?;
                        edits.push((old.to_owned(), new.to_owned()));
                    }
                    Edit::Exact(edits)
                }
                _ => return Err("Specify exactly one of edits, append or content."),
            };
            NoteCommand::Update {
                path,
                version,
                edit,
            }
        }
        _ => unreachable!(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_paths_ranges_and_mixed_edits_before_dispatch() {
        for path in [
            "../A.md",
            "d/.private.md",
            "/A.md",
            "A.json",
            "a//b.md",
            ".todo/A.md",
        ] {
            assert!(parse("get_note", &json!({"path":path})).is_err());
        }
        for path in ["NUL.md", "a/ ../A.md", "a?/Note.md"] {
            assert!(parse("create_note", &json!({"path":path,"content":""})).is_err());
        }
        for args in [
            json!({"path":"A.md","offset":-1}),
            json!({"path":"A.md","limit":0}),
            json!({"path":"A.md","limit":64001}),
            json!({"path":"A.md","offset":0.5}),
            json!({"path":"A.md","other":true}),
        ] {
            assert!(parse("get_note", &args).is_err());
        }
        for mut args in [
            json!({}),
            json!({"content":"new","append":"also"}),
            json!({"append":""}),
            json!({"content":"\0"}),
            json!({"edits":[{"oldText":"","newText":"A"}]}),
            json!({"edits":[{"oldText":"A","newText":"B","other":true}]}),
            json!({"edits":[]}),
            json!({"edits":vec![json!({"oldText":"A","newText":"B"});33]}),
        ] {
            args["path"] = json!("A.md");
            args["expectedVersion"] = json!("0".repeat(64));
            assert!(parse("update_note", &args).is_err());
        }
    }
}
