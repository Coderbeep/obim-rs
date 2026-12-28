//! Edit only a verified top-level value. Parsing the result again guards
//! against ambiguous YAML (including aliases, multiline scalars and comments).
use super::*;
use std::ops::Range;

pub enum Change {
    Repair,
    AssignId(Uuid),
    Fields(Fields),
    Agent {
        fields: Fields,
        status: Option<Status>,
        body: Option<String>,
    },
    Reminder {
        fields: Fields,
        status: Option<Status>,
        body: Option<String>,
        uuid: String,
    },
    Project(Option<String>),
    Status(Status),
    Due(Option<Date>),
    /// Only created by the task undo API for a specific note version.
    Undo(crate::undo::Inverse),
    NextDay,
    Move(Stage),
    Toggle(usize),
    Append(String),
}

fn quoted(value: &str) -> String {
    // JSON double-quoted strings and arrays are legal YAML flow values.
    serde_json::to_string(value).unwrap()
}

fn validate(fields: &Fields, id: Option<Uuid>) -> io::Result<()> {
    if fields.title.trim().is_empty() || fields.title.contains(char::is_control) {
        return Err(io::Error::other("Enter a task title on one line."));
    }
    if fields.project.trim().is_empty() {
        return Err(io::Error::other("Enter a project or use Inbox."));
    }
    if let Some(reason) = fields.blocked_by.as_deref() {
        blocker(reason)?;
    }
    if !valid_dependencies(&fields.dependencies, id) {
        return Err(io::Error::other(DEPENDENCY_ERROR));
    }
    Ok(())
}

/// Candidate note names in collision order. Leave checking availability
/// and exclusively creating the chosen file to the host.
pub fn filenames(title: &str) -> impl Iterator<Item = String> {
    let mut stem = filename(title);
    if stem.to_ascii_lowercase().ends_with(".knap") {
        stem.push_str(" task");
    }
    (0..100_000).map(move |n| {
        if n == 0 {
            format!("{stem}.md")
        } else {
            format!("{stem} {n}.md")
        }
    })
}

pub fn filename(title: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let stem: String = normalize(&clean).chars().take(80).collect();
    let mut name = stem.trim_matches(['.', ' ']).to_string();
    if name.to_lowercase().ends_with(".md") {
        name.truncate(name.len() - 3);
    }
    while name.len() > 180 {
        name.pop();
    }
    let stem = name.trim_matches(['.', ' ']);
    if stem.is_empty() {
        "Task".to_string()
    } else {
        stem.to_owned()
    }
}

fn checked_size(source: String) -> io::Result<String> {
    if source.len() > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "This change would exceed the board’s 2 MiB limit. Shorten the task note and try again.",
        ));
    }
    Ok(source)
}

pub fn create(fields: &Fields, body: &str, today: Date) -> io::Result<String> {
    validate(fields, None)?;
    let mut source = format!(
        "---\ntype: task\ntask-project: {}\ntask-status: open\ntask-created: {today}\ntask-title: {}\n",
        quoted(&fields.project),
        quoted(fields.title.trim())
    );
    for (key, value) in optional(fields) {
        if let Some(value) = value {
            source.push_str(&format!("{key}: {value}\n"));
        }
    }
    source.push_str("---\n");
    if !body.is_empty() {
        source.push('\n');
    }
    source.push_str(body);
    checked_size(source)
}

fn optional(fields: &Fields) -> [(&'static str, Option<String>); 6] {
    [
        (
            "task-stage",
            (fields.stage != Stage::Backlog).then(|| fields.stage.label().to_lowercase()),
        ),
        ("task-due", fields.due.map(|v| v.to_string())),
        ("task-blocked-by", fields.blocked_by.as_deref().map(quoted)),
        (
            "task-depends-on",
            (!fields.dependencies.is_empty()).then(|| {
                let ids: Vec<_> = fields.dependencies.iter().map(Uuid::to_string).collect();
                serde_json::to_string(&ids).unwrap()
            }),
        ),
        (
            "task-priority",
            fields.priority.map(|v| v.label().to_lowercase()),
        ),
        (
            "tags",
            (!fields.tags.is_empty()).then(|| serde_json::to_string(&fields.tags).unwrap()),
        ),
    ]
}

fn protected(key: &str) -> io::Error {
    io::Error::other(format!(
        "Edit {key} in the note to preserve its YAML or comments."
    ))
}

fn commented(value: &str) -> bool {
    if !value.contains('#') {
        return false;
    }
    // A literal # inside a quoted title isn't a YAML comment.
    let mut quote = None;
    let mut escaped = false;
    let mut after_space = true;
    for c in value.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match quote {
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            None if matches!(c, '"' | '\'') && after_space => quote = Some(c),
            None if c == '#' && after_space => return true,
            _ => {}
        }
        after_space = c.is_whitespace() || c == '[' || c == ',';
    }
    false
}

fn property_span(yaml: &str, key: &str, old: &Value) -> io::Result<Range<usize>> {
    let mut lines = yaml.split_inclusive('\n');
    let mut start = 0;
    while let Some(line) = lines.next() {
        let end = start + line.len();
        if let Some(value) = line.strip_prefix(key).and_then(|s| s.strip_prefix(':')) {
            let value = value.trim();
            if commented(value) || value.starts_with(['|', '>', '&', '*', '!']) {
                return Err(protected(key));
            }
            let mut end = end;
            if value.is_empty() && old.is_sequence() {
                for next in lines {
                    let bullet = next.trim_start();
                    if !bullet.starts_with("- ") {
                        break;
                    }
                    if commented(bullet) {
                        return Err(protected(key));
                    }
                    end += next.len();
                }
            }
            let part =
                serde_yaml::from_str::<Mapping>(&yaml[start..end]).map_err(|_| protected(key))?;
            if part.get(key) != Some(old) || part.len() != 1 {
                return Err(protected(key));
            }
            return Ok(start..end);
        }
        start = end;
    }
    Err(protected(key))
}

fn set(source: &mut String, key: &str, value: Option<String>) -> io::Result<()> {
    assign(source, key, value, false)
}

fn assign(source: &mut String, key: &str, value: Option<String>, repair: bool) -> io::Result<()> {
    let header = envelope(source).ok_or_else(|| protected(key))?;
    let mut map: Mapping = serde_yaml::from_str(header.yaml).map_err(|_| protected(key))?;
    let range = if let Some(old) = map.get(key) {
        if !(old.as_str().is_some_and(|s| !s.contains(['\n', '\r']))
            || (key == "tags" && tag_list(old).is_some())
            || (key == "task-depends-on" && dependency_ids(old).is_some())
            || (repair && old.as_sequence().is_some_and(|seq| seq.len() == 1)))
        {
            return Err(protected(key));
        }
        property_span(header.yaml, key, old)?
    } else {
        if value.is_none() {
            return Ok(());
        }
        header.yaml.len()..header.yaml.len()
    };
    let replacement = if let Some(value) = value {
        let parsed = serde_yaml::from_str(&value).map_err(|_| protected(key))?;
        map.insert(Value::String(key.into()), parsed);
        format!("{key}: {value}{}", header.newline)
    } else {
        map.remove(key);
        String::new()
    };
    let start = header.start;
    source.replace_range(start + range.start..start + range.end, &replacement);
    let next = envelope(source).ok_or_else(|| protected(key))?;
    if serde_yaml::from_str::<Mapping>(next.yaml).ok().as_ref() != Some(&map) {
        return Err(protected(key));
    }
    Ok(())
}

/// Obim only unwraps a single, unambiguous list element. Prove the whole
/// repair succeeds before publishing anything, including the first field.
fn repair(task: &TaskNote, source: &str) -> io::Result<String> {
    let manual =
        || io::Error::other("Open the task note to fix conflicting or invalid YAML manually.");
    let header = envelope(source).ok_or_else(manual)?;
    let map: Mapping = serde_yaml::from_str(header.yaml).map_err(|_| manual())?;
    let mut next = source.to_owned();
    for key in [
        "task-status",
        "task-created",
        "task-closed",
        "task-project",
        "task-stage",
        "task-due",
        "task-priority",
    ] {
        let Some(values) = map.get(key).and_then(Value::as_sequence) else {
            continue;
        };
        let [Value::String(value)] = values.as_slice() else {
            return Err(manual());
        };
        if value.contains(['\n', '\r']) {
            return Err(manual());
        }
        let scalar = match key {
            "task-status" if matches!(value.as_str(), "open" | "done" | "cancelled") => {
                value.clone()
            }
            "task-project" => quoted(value),
            "task-stage" => value.trim().to_lowercase(),
            "task-priority" if value.trim().eq_ignore_ascii_case("urgent") => "high".into(),
            "task-priority" => value.trim().to_lowercase(),
            "task-due" | "task-closed" | "task-created" if date(value).is_some() => value.clone(),
            _ => return Err(manual()),
        };
        if matches!(key, "task-stage" | "task-priority")
            && !matches!(
                scalar.as_str(),
                "high" | "low" | "medium" | "doing" | "review" | "backlog"
            )
        {
            return Err(manual());
        }
        assign(&mut next, key, Some(scalar), true)?;
    }
    if parse(task.path.clone(), &next, task.modified).is_none_or(|t| !t.issues.is_empty()) {
        return Err(manual());
    }
    Ok(next)
}

fn lifecycle(source: &mut String, status: Status, today: Date) -> io::Result<()> {
    let next = match status {
        Status::Open => "open",
        Status::Done => "done",
        Status::Cancelled => "cancelled",
    };
    set(source, "task-status", Some(next.into()))?;
    set_closed(source, status, today)
}

fn set_closed(source: &mut String, status: Status, today: Date) -> io::Result<()> {
    set(
        source,
        "task-closed",
        (status != Status::Open).then(|| today.to_string()),
    )
}

/// Details already edited the requested field, including a possible rename
/// or removal. Apply the companion date before dispatching a single edit.
pub fn sync_lifecycle(
    source: &str,
    updated: &mut String,
    previous: Option<&str>,
    next: Option<&str>,
    today: Date,
) -> Result<(), &'static str> {
    let Some(task) = candidate(updated) else {
        return Ok(());
    };
    let status = read_status(&task.map).map_err(|_| "Choose open, done or cancelled.")?;
    if next == Some("task-closed") {
        if status == Status::Open {
            return Err("Close this task before adding a closing date.");
        }
        if task
            .map
            .get("task-closed")
            .and_then(Value::as_str)
            .and_then(date)
            .is_none()
        {
            return Err("Use a valid closing date in YYYY-MM-DD format.");
        }
    } else if previous == Some("task-status") || next == Some("task-status") {
        let before = candidate(source).and_then(|c| read_status(&c.map).ok());
        if status == Status::Open
            || before == Some(Status::Open)
            || (before != Some(status) && !task.map.contains_key("task-closed"))
        {
            set_closed(updated, status, today)
                .map_err(|_| "Use Edit YAML to preserve the closing date or its comments.")?;
        }
    }
    Ok(())
}

impl TaskNote {
    /// Adding a link target must never replace a user-authored identity.
    pub fn assign_id(&self, source: &str, id: Uuid) -> io::Result<String> {
        self.verify(source)?;
        if let Some(issue) = self.issues.first() {
            return Err(io::Error::other(issue.clone()));
        }
        if id.is_nil() || self.fields.dependencies.contains(&id) {
            return Err(io::Error::other(
                "Choose a nonzero ID outside this task’s dependencies.",
            ));
        }
        if let Some(current) = self.id {
            if current != id {
                return Err(io::Error::other("This task already has an ID."));
            }
            return Ok(source.to_owned());
        }
        let mut next = source.to_owned();
        set(&mut next, "obim-task-id", Some(quoted(&id.to_string())))?;
        checked_size(next)
    }
}

impl Change {
    /// Closing a task from the board also removes its pin. Other providers
    /// handle their own publication and undo policies.
    pub fn closes_on_board(&self, task: &TaskNote) -> bool {
        task.status == Status::Open
            && matches!(
                self,
                Self::Status(Status::Done | Status::Cancelled) | Self::Move(Stage::Done)
            )
    }

    /// Apply to the same source used to parse the task. Revalidate the
    /// editor revision or file identity again when publishing the result.
    pub fn apply(&self, task: &TaskNote, source: &str, today: Date) -> io::Result<String> {
        if let Self::AssignId(id) = self {
            return task.assign_id(source, *id);
        }
        task.verify(source)?;
        if matches!(self, Self::Repair) {
            return checked_size(repair(task, source)?);
        }
        if let Some(issue) = task.issues.first() {
            return Err(io::Error::other(issue.clone()));
        }
        let mut next = source.to_owned();
        match self {
            Self::Repair | Self::AssignId(_) => unreachable!(),
            Self::Fields(fields) | Self::Agent { fields, .. } | Self::Reminder { fields, .. } => {
                validate(fields, task.id)?;
                if fields.title != task.fields.title {
                    set(&mut next, "task-title", Some(quoted(fields.title.trim())))?;
                }
                if fields.project != task.fields.project {
                    set(&mut next, "task-project", Some(quoted(&fields.project)))?;
                }
                for ((key, before), (_, after)) in
                    optional(&task.fields).into_iter().zip(optional(fields))
                {
                    if before != after {
                        set(&mut next, key, after)?;
                    }
                }
            }
            Self::Due(date) => {
                if task.fields.due != *date {
                    set(&mut next, "task-due", date.map(|d| d.to_string()))?;
                }
            }
            Self::Undo(inverse) => inverse.apply(task, &mut next)?,
            Self::NextDay => {
                let date = task
                    .next_day()
                    .filter(|_| task.status == Status::Open)
                    .ok_or_else(|| {
                        io::Error::other("Choose an open task with a valid due date.")
                    })?;
                set(&mut next, "task-due", Some(date.to_string()))?;
            }
            Self::Project(project) => {
                set(&mut next, "task-project", project.as_deref().map(quoted))?;
            }
            Self::Status(status) => {
                if (*status == Status::Open) != (task.status == Status::Open) {
                    lifecycle(&mut next, *status, today)?;
                }
            }
            Self::Move(stage) => {
                if task.status == Status::Cancelled {
                    return Err(io::Error::other(
                        "Reopen the cancelled task before moving it.",
                    ));
                }
                if *stage == Stage::Done {
                    if task.status != Status::Done {
                        lifecycle(&mut next, Status::Done, today)?;
                    }
                } else {
                    if task.fields.stage != *stage {
                        set(
                            &mut next,
                            "task-stage",
                            (*stage != Stage::Backlog).then(|| stage.label().to_lowercase()),
                        )?;
                    }
                    if task.status != Status::Open {
                        lifecycle(&mut next, Status::Open, today)?;
                    }
                }
            }
            Self::Toggle(_) | Self::Append(_) => next = self.checklist(source, &task.checks)?,
        }
        if let Self::Agent { .. } = self {
            // Legacy receipts belong only in the local store. Preserve
            // unrelated properties and refuse ambiguous YAML edits.
            for key in ["obim-agent-request-id", "obim-agent-input-hash"] {
                if task.keys.iter().any(|name| name == key) {
                    set(&mut next, key, None)?;
                }
            }
        }
        if let Self::Reminder { uuid, .. } = self {
            let (existing, _) = reminder_metadata(source).map_err(io::Error::other)?;
            if uuid::Uuid::parse_str(uuid).is_err()
                || existing.as_ref().is_some_and(|id| id != uuid)
            {
                return Err(io::Error::other(
                    "The reminder identity changed. Retry sync.",
                ));
            }
            if existing.is_none() {
                set(&mut next, "reminders-id", Some(quoted(uuid)))?;
            }
        }
        if let Self::Agent { status, body, .. } | Self::Reminder { status, body, .. } = self {
            if let Some(status) = status
                && *status != task.status
            {
                lifecycle(&mut next, *status, today)?;
            }
            if let Some(body) = body {
                let header = envelope(&next).ok_or_else(|| protected("type"))?;
                let (end, newline) = (header.end, header.newline);
                next.truncate(end);
                if !body.is_empty() && !next.ends_with('\n') {
                    next.push_str(newline);
                }
                next.push_str(body);
            }
        }
        checked_size(next)
    }

    pub(super) fn checklist(&self, source: &str, checks: &[Check]) -> io::Result<String> {
        let mut next = source.to_string();
        match self {
            Self::Toggle(index) => {
                let item = checks
                    .get(*index)
                    .ok_or_else(|| io::Error::other("Checkbox no longer exists."))?;
                if !matches!(
                    (
                        item.checked,
                        source.get(item.at..).and_then(|tail| tail.get(..3))
                    ),
                    (true, Some("[x]" | "[X]")) | (false, Some("[ ]"))
                ) {
                    return Err(io::Error::other("The checkbox has changed."));
                }
                next.replace_range(
                    item.at..item.at + 3,
                    if item.checked { "[ ]" } else { "[x]" },
                );
            }
            Self::Append(label) => {
                let text = label.trim();
                if text.is_empty() || text.contains(['\r', '\n']) {
                    return Err(io::Error::other("Enter a subtask on one line."));
                }
                let nl = if source.contains("\r\n") {
                    "\r\n"
                } else {
                    "\n"
                };
                let last_is_item = checks.last().is_some_and(|item| {
                    source
                        .get(item.at..)
                        .and_then(|tail| tail.get(3..))
                        .is_some_and(|tail| tail.trim() == item.text)
                });
                if !next.is_empty() {
                    if !next.ends_with('\n') {
                        next.push_str(nl);
                    }
                    if !last_is_item && !next.ends_with(&format!("{nl}{nl}")) {
                        next.push_str(nl);
                    }
                }
                next.push_str(&format!("- [ ] {text}{nl}"));
                let after = checklist(&next);
                if after.len() != checks.len() + 1
                    || after.last().is_none_or(|item| item.at < source.len())
                {
                    return Err(io::Error::other(
                        "Close the unfinished block before adding a subtask.",
                    ));
                }
            }
            _ => return Err(io::Error::other("Choose a checkbox action.")),
        }
        Ok(next)
    }
}

/// Use the minimal UTF-8 replacement so selections in the unchanged body
/// travel with the source. Apply it only to the same editor revision.
pub fn source_edit(before: &str, after: &str) -> obim_core::Edit {
    let start = before
        .chars()
        .zip(after.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let tail = before[start..]
        .chars()
        .rev()
        .zip(after[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    obim_core::Edit::new(
        start..before.len() - tail,
        &after[start..after.len() - tail],
    )
}
