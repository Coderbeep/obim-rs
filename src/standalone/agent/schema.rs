//! The public tools only accept workspace-relative Markdown paths and a
//! bounded set of task fields. A missing value differs from an explicit null.
use super::{digest, note, notes, search};
use crate::standalone::tasks::board::Dependencies;
use note::{Fields, Key, Priority, Stage, Status};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

pub(super) enum Command {
    Workspace,
    Note(notes::NoteCommand),
    Search(search::Search),
    RemindersStatus,
    Projects,
    CreateProject(String),
    Tasks(TaskFilter),
    Get(Key),
    Create {
        request: String,
        hash: String,
        changes: Changes,
    },
    Update {
        path: Key,
        version: String,
        changes: Changes,
    },
}

pub(super) struct Changes {
    title: Option<String>,
    project: Option<String>,
    stage: Option<Stage>,
    due: Option<Option<note::Date>>,
    blocked_by: Option<Option<String>>,
    priority: Option<Option<Priority>>,
    tags: Option<Vec<String>>,
    pub require_reminders: bool,
    pub status: Option<Status>,
    pub body: Option<String>,
}

type Result<T> = std::result::Result<T, &'static str>;
pub(super) type Args = Map<String, Value>;

pub(super) fn string(value: &Value, limit: usize) -> Result<&str> {
    value
        .as_str()
        .filter(|s| !s.contains('\0') && s.encode_utf16().count() <= limit)
        .ok_or("Expected a text value within the field limit.")
}

fn name(value: &Value, limit: usize) -> Result<String> {
    let name = string(value, limit)?.trim();
    if name.is_empty() || name.contains(char::is_control) {
        return Err("Enter a nonempty single-line name.");
    }
    Ok(name.into())
}

pub(super) fn valid_path(path: &str) -> bool {
    !path.contains(['\\', ':'])
        && !path.contains(char::is_control)
        && path
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
        && Path::new(path)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
            })
}

pub(super) fn path(args: &Args) -> Result<Key> {
    let s = string(&args["path"], 8192)?;
    if !valid_path(s) {
        return Err("Use a workspace-relative Markdown path.");
    }
    Ok(Path::new(s).into())
}

pub(super) fn expected_version(args: &Args) -> Result<String> {
    let version = string(&args["expectedVersion"], 64)?;
    if version.len() != 64
        || !version
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err("Supply the version returned when you read this note or task.");
    }
    Ok(version.into())
}

fn stage(value: &Value) -> Result<Stage> {
    match value.as_str() {
        Some("backlog") => Ok(Stage::Backlog),
        Some("doing") => Ok(Stage::Doing),
        Some("review") => Ok(Stage::Review),
        _ => Err("Choose backlog, doing or review."),
    }
}

fn status(value: &Value) -> Result<Status> {
    match value.as_str() {
        Some("open") => Ok(Status::Open),
        Some("done") => Ok(Status::Done),
        Some("cancelled") => Ok(Status::Cancelled),
        _ => Err("Choose open, done or cancelled."),
    }
}

fn date(value: &Value) -> Result<note::Date> {
    note::date(string(value, 10)?).ok_or("Use a valid YYYY-MM-DD date.")
}

fn require_reminders(args: &Args) -> Result<bool> {
    args.get("requireReminders")
        .map(|v| v.as_bool().ok_or("requireReminders must be a boolean."))
        .unwrap_or(Ok(false))
}

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;

pub(super) struct TaskFilter {
    project: Option<String>,
    query: Option<String>,
    tag: Option<String>,
    status: Option<Status>,
    stage: Option<Stage>,
    from: Option<note::Date>,
    through: Option<note::Date>,
    undated: Option<bool>,
    blocked: Option<bool>,
    pub offset: usize,
    pub limit: usize,
}

impl TaskFilter {
    fn parse(args: &Args) -> Result<Self> {
        let from = args.get("dueFrom").map(date).transpose()?;
        let through = args.get("dueThrough").map(date).transpose()?;
        if from.zip(through).is_some_and(|(start, end)| start > end) {
            return Err("dueFrom must be on or before dueThrough.");
        }
        let flag = |key: &str| {
            args.get(key)
                .map(|v| v.as_bool().ok_or("Use a boolean for undated and blocked."))
                .transpose()
        };
        let undated = flag("undated")?;
        if undated == Some(true) && (from.is_some() || through.is_some()) {
            return Err("Remove the due date bounds when looking for undated tasks.");
        }
        let number = |key: &str, default| {
            args.get(key)
                .map(|v| {
                    v.as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or("Use nonnegative integers for offset and limit.")
                })
                .unwrap_or(Ok(default))
        };
        let limit = number("limit", DEFAULT_LIMIT)?;
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err("Use a limit from 1 to 200.");
        }
        let key = |v: &Value| name(v, 256).map(|s| note::normalize(&s).to_lowercase());
        Ok(Self {
            project: args.get("project").map(key).transpose()?,
            query: args
                .get("query")
                .map(|v| string(v, 1000).map(str::to_lowercase))
                .transpose()?,
            tag: args.get("tag").map(key).transpose()?,
            status: args.get("status").map(status).transpose()?,
            stage: args.get("stage").map(stage).transpose()?,
            from,
            through,
            undated,
            blocked: flag("blocked")?,
            limit,
            offset: number("offset", 0)?,
        })
    }

    pub(super) fn matches(&self, task: &note::TaskNote, dependencies: &Dependencies) -> bool {
        let fields = &task.fields;
        self.status.is_none_or(|s| task.status == s)
            && self.stage.is_none_or(|s| fields.stage == s)
            && self.undated.is_none_or(|v| fields.due.is_none() == v)
            && self.blocked.is_none_or(|blocked| {
                if blocked {
                    dependencies.blocked(task)
                } else {
                    dependencies.ready(task)
                }
            })
            && self
                .from
                .is_none_or(|date| fields.due.is_some_and(|d| d >= date))
            && self
                .through
                .is_none_or(|date| fields.due.is_some_and(|d| d <= date))
            && self
                .project
                .as_ref()
                .is_none_or(|key| fields.project.to_lowercase() == *key)
            && self
                .tag
                .as_ref()
                .is_none_or(|key| fields.tags.iter().any(|tag| tag.to_lowercase() == *key))
            && self.query.as_ref().is_none_or(|query| task.matches(query))
    }
}

impl Changes {
    fn parse(args: &Args, require_reminders: bool) -> Result<Self> {
        if args.is_empty() {
            return Err("Specify at least one change.");
        }
        let title = args.get("title").map(|v| name(v, 1000)).transpose()?;
        let project = args.get("project").map(|v| name(v, 256)).transpose()?;
        let body = args
            .get("body")
            .map(|v| string(v, 512 * 1024).map(str::to_owned))
            .transpose()?;
        let stage = args.get("stage").map(stage).transpose()?;
        let status = args.get("status").map(status).transpose()?;
        let due = match args.get("dueDate") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => Some(Some(date(value)?)),
        };
        let blocked_by = match args.get("blockedBy") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(value)) => Some(
                note::blocker(value)
                    .map_err(|_| "Use one line of up to 500 characters for blockedBy.")?,
            ),
            Some(_) => return Err("Use text or null for blockedBy."),
        };
        let priority = match args.get("priority") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => Some(Some(match value.as_str() {
                Some("high") => Priority::High,
                Some("medium") => Priority::Medium,
                Some("low") => Priority::Low,
                _ => return Err("Choose high, medium or low priority."),
            })),
        };
        let tags = args
            .get("tags")
            .map(|value| {
                let list = value
                    .as_array()
                    .filter(|list| list.len() <= 100)
                    .ok_or("Specify up to 100 tags.")?;
                let values = list
                    .iter()
                    .map(|tag| string(tag, 256))
                    .collect::<Result<Vec<_>>>()?;
                Result::Ok(note::tags(values))
            })
            .transpose()?;
        Ok(Self {
            require_reminders,
            title,
            project,
            body,
            stage,
            status,
            due,
            blocked_by,
            priority,
            tags,
        })
    }

    pub(super) fn fields(&self, mut fields: Fields, projects: &[super::Project]) -> Result<Fields> {
        if let Some(title) = &self.title {
            fields.title.clone_from(title);
        }
        if let Some(project) = &self.project {
            let key = note::normalize(project).to_lowercase();
            fields.project = if key == "inbox" {
                "Inbox".to_owned()
            } else {
                projects
                    .iter()
                    .find(|p| p.name.to_lowercase() == key)
                    .ok_or("Choose an existing project from list_projects.")?
                    .name
                    .clone()
            };
        }
        if let Some(stage) = self.stage {
            fields.stage = stage;
        }
        if let Some(priority) = self.priority {
            fields.priority = priority;
        }
        if let Some(due) = self.due {
            fields.due = due;
        }
        if let Some(reason) = &self.blocked_by {
            fields.blocked_by.clone_from(reason);
        }
        if let Some(tags) = &self.tags {
            fields.tags.clone_from(tags);
        }
        Ok(fields)
    }
}

pub(super) fn object<'a>(input: &'a Value, schema: &Value) -> Result<&'a Args> {
    let args = input.as_object().ok_or("Expected an object.")?;
    if args
        .keys()
        .any(|key| schema["properties"].get(key).is_none())
        || schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|key| !args.contains_key(key.as_str().unwrap()))
    {
        return Err("Missing or unsupported tool arguments.");
    }
    Ok(args)
}

impl Command {
    pub(super) fn parse(tool: &str, input: &Value) -> Result<Self> {
        match tool {
            "get_workspace" => return search::parse_workspace(input),
            "get_note" | "create_note" | "update_note" => {
                return notes::parse(tool, input).map(Self::Note);
            }
            "list_notes" | "search_notes" => return search::parse(tool, input).map(Self::Search),
            _ => {}
        }
        let schema = schema(tool).ok_or("Unknown Obim tool.")?;
        let args = object(input, &schema)?;
        Ok(match tool {
            "get_reminders_status" => Self::RemindersStatus,
            "list_projects" => Self::Projects,
            "create_project" => Self::CreateProject(note::normalize(&name(&args["name"], 256)?)),
            "list_tasks" => Self::Tasks(TaskFilter::parse(args)?),
            "get_task" => Self::Get(path(args)?),
            "create_task" => {
                let id = string(&args["requestId"], 256)?;
                if id.trim().is_empty() {
                    return Err("Supply a requestId for creation retries.");
                }
                let changes = Changes::parse(args, require_reminders(args)?)?;
                let fields: BTreeMap<_, _> =
                    args.iter().filter(|(k, _)| *k != "requestId").collect();
                Self::Create {
                    request: digest(id.as_bytes()),
                    hash: digest(&serde_json::to_vec(&fields).unwrap()),
                    changes,
                }
            }
            "update_task" => Self::Update {
                path: path(args)?,
                version: expected_version(args)?,
                changes: Changes::parse(
                    object(&args["changes"], &schema["properties"]["changes"])?,
                    require_reminders(args)?,
                )?,
            },
            _ => unreachable!(),
        })
    }
}

fn schema(tool: &str) -> Option<Value> {
    let path = json!({"type":"string","maxLength":8192,"description":"Workspace-relative Markdown task path"});
    let project = json!({"type":"string","minLength":1,"maxLength":256});
    let stage = json!({"type":"string","enum":["backlog","doing","review"]});
    let status = json!({"type":"string","enum":["open","done","cancelled"]});
    let date = json!({"type":"string","pattern":"^[0-9]{4}-[0-9]{2}-[0-9]{2}$"});
    let require_reminders = json!({"type":"boolean","default":false,"description":"Set true for Apple Reminders requests. Require an active connection with no known errors. Sync runs after the local save."});
    let fields = || {
        json!({
            "title":{"type":"string","minLength":1,"maxLength":1000,"description":"For Reminders, use stage instead of [Doing] or [Review] title prefixes."},
            "body":{"type":"string","maxLength":524288,"description":"Markdown. Replaces the entire body. Shared with Apple only when Sync notes is on."},
            "project":project,
            "stage":stage,
            "status":status,
            "dueDate":{"type":["string","null"],"pattern":date["pattern"]},
            "blockedBy":{"type":["string","null"],"maxLength":500,"description":"One-line reason or reference. Null clears only this text. Task dependencies are read-only. Neither is sent to Apple Reminders."},
            "priority":{"enum":["high","medium","low",null]},
            "tags":{"type":"array","maxItems":100,"items":{"type":"string","maxLength":256},"description":"Use distinct single words without # for Reminders."}
        })
    };
    let (properties, required) = match tool {
        "list_projects" | "get_reminders_status" => (json!({}), json!([])),
        "create_project" => (json!({"name":project}), json!(["name"])),
        "list_tasks" => (
            json!({
                "project":project,"query":{"type":"string","maxLength":1000,"description":"Case-insensitive match in title, preview, project, blocker, tags or checklist."},
                "tag":{"type":"string","minLength":1,"maxLength":256},"stage":stage,"status":status,
                "dueFrom":date,"dueThrough":date,
                "undated":{"type":"boolean","description":"True for tasks without a due date, false for dated tasks. Omit for either. Do not combine true with date bounds."},
                "blocked":{"type":"boolean","description":"True for a written blocker or a dependency without a unique, valid, completed target. False requires valid task metadata and no blockers. Independent of the task’s own status and stage."},
                "limit":{"type":"integer","minimum":1,"maximum":MAX_LIMIT,"default":DEFAULT_LIMIT},
                "offset":{"type":"integer","minimum":0,"default":0}
            }),
            json!([]),
        ),
        "get_task" => (json!({"path":path}), json!(["path"])),
        "create_task" => {
            let mut props = fields();
            props["requestId"] = json!({"type":"string","minLength":1,"maxLength":256});
            props["requireReminders"] = require_reminders;
            (props, json!(["requestId", "title"]))
        }
        "update_task" => (
            json!({
                "path":path,"expectedVersion":{"type":"string","pattern":"^[a-f0-9]{64}$"},
                "requireReminders":require_reminders,
                "changes":{"type":"object","properties":fields(),"minProperties":1,"additionalProperties":false}
            }),
            json!(["path", "expectedVersion", "changes"]),
        ),
        _ => return None,
    };
    Some(
        json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}),
    )
}

pub(super) fn tools() -> Value {
    let descriptions = [
        (
            "get_reminders_status",
            "Check Apple Reminders sync for this workspace without contacting Apple. One list syncs with Obim tasks. Projects map to sections, Inbox to no section. Changes save locally first. Sync is asynchronous and may need review in Settings.",
        ),
        (
            "list_projects",
            "List task projects, including hidden ones. Use their names or Inbox as destinations for tasks and synced reminders.",
        ),
        (
            "create_project",
            "Create a task project or return the existing match by name. With Apple Reminders sync enabled, projects map to sections in the connected list.",
        ),
        (
            "list_tasks",
            "Find Obim tasks across projects, including read-only taskId, dependencies, blocked and ready. Combine inclusive YYYY-MM-DD due bounds or use undated. For actionable work, use status open and blocked false. Pass nextOffset as offset for the next page.",
        ),
        (
            "get_task",
            "Read a task or synced reminder with its body, unsaved edits flag, version and local pairing state. Each dependency reports its taskId and status, with a path unless missing or ambiguous. Only done satisfies it. reminder.matchesLastSync compares this revision to the last sync checkpoint.",
        ),
        (
            "create_task",
            "Save an Obim task locally. For an Apple reminder, set requireReminders to true. Sync follows the local save. Choose a project (section) or default to Inbox. Retry with the same unique requestId and identical input.",
        ),
        (
            "update_task",
            "Edit a task using the version from list_tasks or get_task. Set project to move sections, status to done to complete or open to reopen, and dueDate to reschedule. Null clears dueDate, priority or blockedBy. Unspecified fields stay unchanged. Saves the current draft locally. After stale_version, reread before retrying.",
        ),
    ];
    let mut tools: Vec<_> = descriptions
        .into_iter()
        .map(|(name, description)| {
            let read_only = matches!(
                name,
                "list_projects" | "list_tasks" | "get_task" | "get_reminders_status"
            );
            json!({
                "name":name,"description":description,"inputSchema":schema(name).unwrap(),
                "annotations":{"readOnlyHint":read_only, "destructiveHint":name=="update_task"}
            })
        })
        .collect();
    tools.extend(search::tools());
    tools.extend(notes::tools());
    Value::Array(tools)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn filters_combine_case_insensitively_with_inclusive_due_bounds() {
        let task = note::parse(
            Path::new("Follow up.md").into(),
            "---\ntype: task\ntask-project: Summer plans\ntask-due: 2028-02-29\ntags: [Sky, blue]\n---\n- [ ] Verify telescope\n",
            SystemTime::now(),
        ).unwrap();
        let parse = |input| match Command::parse("list_tasks", &input).unwrap() {
            Command::Tasks(filter) => filter,
            _ => unreachable!(),
        };
        let filter = parse(json!({
            "project":" summer  Plans ", "query":"TELESCOPE", "tag":"sky",
            "stage":"backlog", "status":"open", "dueFrom":"2028-02-29",
            "dueThrough":"2028-02-29", "limit":2, "offset":4
        }));
        let dependencies = Dependencies::default();
        assert!(filter.matches(&task, &dependencies));
        assert_eq!((filter.limit, filter.offset), (2, 4));
        for other in [
            json!({"status":"done"}),
            json!({"stage":"doing"}),
            json!({"tag":"sk"}),
            json!({"dueThrough":"2028-02-28"}),
            json!({"dueFrom":"2028-03-01"}),
        ] {
            assert!(!parse(other).matches(&task, &dependencies));
        }
    }

    #[test]
    fn dependency_metadata_is_read_only_for_task_tools() {
        for field in ["taskId", "dependencies", "blocked", "ready"] {
            let mut create = json!({"requestId":"x","title":"Review"});
            create[field] = Value::Null;
            assert!(Command::parse("create_task", &create).is_err());
            let mut edit = json!({
                "path":"Review.md","expectedVersion":"a".repeat(64),"changes":{"title":"Edited"}
            });
            edit["changes"][field] = Value::Null;
            assert!(Command::parse("update_task", &edit).is_err());
        }
    }

    #[test]
    fn invalid_filters_projects_and_provider_requests_fail_before_dispatch() {
        for input in [
            json!({"limit":0}),
            json!({"limit":201}),
            json!({"offset":-1}),
            json!({"offset":1.5}),
            json!({"status":"closed"}),
            json!({"tag":null}),
            json!({"stage":"done"}),
            json!({"dueFrom":"2027-02-29"}),
            json!({"dueFrom":"2028-03-01","dueThrough":"2028-02-29"}),
            json!({"undated":"true"}),
            json!({"blocked":null}),
            json!({"undated":true,"dueFrom":"2028-02-29"}),
            json!({"undated":true,"dueThrough":"2028-02-29"}),
        ] {
            assert!(Command::parse("list_tasks", &input).is_err(), "{input}");
        }
        for reason in [json!(false), json!("two\nlines"), json!("x".repeat(501))] {
            let args = json!({"requestId":"x","title":"Review","blockedBy":reason});
            assert!(Command::parse("create_task", &args).is_err(), "{args}");
        }
        assert!(Command::parse("create_project", &json!({"name":"   "})).is_err());
        assert!(Command::parse("get_reminders_status", &json!({"list":"Other"})).is_err());
        assert!(
            Command::parse(
                "create_task",
                &json!({"title":"Call","requestId":"x","requireReminders":"yes"})
            )
            .is_err()
        );
        let misplaced = json!({
            "path":"A.md","expectedVersion":"a".repeat(64),
            "changes":{"requireReminders":true}
        });
        assert!(Command::parse("update_task", &misplaced).is_err());
    }
}
