//! One Obim task is a Markdown note. The filename is its identity, never
//! rewritten when the title changes. Checkboxes in the body are subtasks.
use chrono::NaiveDate;
use obim_core::{Session, markdown::Markdown};
use serde_yaml::{Mapping, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, io, path::Path, sync::Arc, time::SystemTime};
use uuid::Uuid;

mod drafts;
mod fields;
pub use drafts::{snapshot_status, with_drafts};
pub use fields::{Change, create, filename, filenames, source_edit, sync_lifecycle};

pub type Date = NaiveDate;
pub type Key = Arc<Path>;

/// The task board admits complete notes up to this size, including the body.
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

pub fn date(value: &str) -> Option<Date> {
    (value.len() == 10 && value.as_bytes()[4] == b'-' && value.as_bytes()[7] == b'-')
        .then(|| value.parse().ok())
        .flatten()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Status {
    #[default]
    Open,
    Done,
    Cancelled,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Stage {
    #[default]
    Backlog,
    Doing,
    Review,
    Done,
}

impl Stage {
    pub const COLUMNS: [Self; 4] = [Self::Backlog, Self::Doing, Self::Review, Self::Done];

    pub fn label(self) -> &'static str {
        match self {
            Self::Backlog => "Backlog",
            Self::Doing => "Doing",
            Self::Review => "Review",
            Self::Done => "Done",
        }
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum Priority {
    High,
    Medium,
    Low,
}

impl Priority {
    pub const OPTIONS: [Option<Self>; 4] =
        [None, Some(Self::High), Some(Self::Medium), Some(Self::Low)];

    pub fn label(self) -> &'static str {
        match self {
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low",
        }
    }
}

pub fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub const BLOCKER_ERROR: &str = "Use one line of up to 500 characters for the blocker.";

/// A human explanation, independent of lifecycle, stage and provider state.
pub fn blocker(value: &str) -> io::Result<Option<String>> {
    let value = value.trim();
    if value.contains(char::is_control)
        || value.contains(['\u{2028}', '\u{2029}'])
        || value.chars().count() > 500
    {
        return Err(io::Error::other(BLOCKER_ERROR));
    }
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

pub fn tags<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen = HashSet::new();
    values
        .into_iter()
        .map(normalize)
        .filter(|s| !s.is_empty() && seen.insert(s.to_lowercase()))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fields {
    pub title: String,
    pub project: String,
    /// The last active stage survives completion and cancellation.
    pub stage: Stage,
    pub priority: Option<Priority>,
    pub due: Option<Date>,
    pub blocked_by: Option<String>,
    pub dependencies: Vec<Uuid>,
    pub tags: Vec<String>,
}

impl Fields {
    pub fn new(project: &str) -> Self {
        Self {
            title: String::new(),
            project: if project.is_empty() { "Inbox" } else { project }.to_string(),
            stage: Stage::Backlog,
            priority: None,
            due: None,
            blocked_by: None,
            dependencies: vec![],
            tags: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub at: usize,
    pub text: String,
    display: Option<String>,
    pub depth: usize,
    pub checked: bool,
}

impl Check {
    pub fn label(&self) -> &str {
        if let Some(label) = &self.display {
            label
        } else if self.text.is_empty() {
            "Untitled task"
        } else {
            &self.text
        }
    }
}

/// Use the same Markdown grammar as the editor, including quote, list and
/// fence handling. Offsets point at the opening bracket in the original file.
pub fn checklist(source: &str) -> Vec<Check> {
    if !source.contains('[') {
        return vec![];
    }
    let body = envelope(source).map_or(0, |e| e.end);
    let doc = Markdown::parse(&Session::new("checklist".into(), &source[body..]).snapshot());
    doc.lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| {
            let item = line.item.as_ref()?;
            let (marker, checked) = item.task.as_ref()?;
            let mut depth = 0;
            let mut parent = item.parent;
            while let Some(i) = parent {
                depth += 1;
                parent = doc.lines[i].item.as_ref()?.parent;
            }
            let (text, display) = doc.checklist_label(index)?;
            Some(Check {
                at: body + marker.start,
                checked: *checked,
                text: text.to_owned(),
                display,
                depth,
            })
        })
        .collect()
}

#[derive(Debug)]
pub struct TaskNote {
    pub path: Key,
    /// Portable link target, assigned only when another task needs it.
    pub id: Option<Uuid>,
    pub version: [u8; 32],
    pub fields: Fields,
    pub status: Status,
    pub created: Option<Date>,
    pub closed: Option<Date>,
    pub modified: SystemTime,
    pub checks: Vec<Check>,
    // Keep the full source for searching destinations and authored syntax.
    preview: String,
    pub card_text: String,
    pub keys: Vec<String>,
    pub issues: Vec<String>,
}

impl TaskNote {
    pub fn blocker_link(&self) -> Option<url::Url> {
        web_url(self.fields.blocked_by.as_deref()?)
    }

    pub fn next_day(&self) -> Option<Date> {
        self.fields
            .due?
            .succ_opt()
            .filter(|date| chrono::Datelike::year(date) <= 9999)
    }

    pub fn column(&self) -> Stage {
        if self.status == Status::Done {
            Stage::Done
        } else {
            self.fields.stage
        }
    }

    pub fn matches(&self, query: &str) -> bool {
        let f = &self.fields;
        query.is_empty()
            || [&f.title, &self.preview, &f.project]
                .into_iter()
                .chain(&f.tags)
                .chain(&f.blocked_by)
                .chain(self.checks.iter().map(|c| &c.text))
                .any(|value| value.to_lowercase().contains(query))
    }

    pub fn verify(&self, source: &str) -> io::Result<()> {
        if self.version != version(source) {
            return Err(io::Error::other(
                "This note changed. Review the refreshed task and try again.",
            ));
        }
        Ok(())
    }
}

fn version(source: &str) -> [u8; 32] {
    Sha256::digest(source.as_bytes()).into()
}

/// Only an entire, explicitly supplied HTTP(S) URL qualifies. In particular
/// never guess a link from ordinary prose, a workspace path or a username.
pub fn web_url(value: &str) -> Option<url::Url> {
    let (scheme, _) = value.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || value.contains(char::is_whitespace)
    {
        return None;
    }
    obim_core::markdown::web_link(value)
}

struct Envelope<'a> {
    yaml: &'a str,
    start: usize,
    end: usize,
    newline: &'static str,
}

/// Cheap rejection for ordinary prose and list items. The first disk read or
/// rope chunk can end in the middle of a BOM or the opening marker.
pub fn possible_header(mut prefix: &[u8]) -> bool {
    const BOM: &[u8] = "\u{feff}".as_bytes();
    while let Some(rest) = prefix.strip_prefix(BOM) {
        prefix = rest;
    }
    if let Some(tail) = prefix.strip_prefix(b"---") {
        return tail
            .first()
            .is_none_or(|&b| !b.is_ascii() || char::from(b).is_whitespace());
    }
    b"---".starts_with(prefix) || BOM.starts_with(prefix)
}

/// Both streamed headers and contiguous notes use the same fence rules.
pub fn fence(line: impl Iterator<Item = char>, opening: bool) -> bool {
    let mut line = line.skip_while(|&ch| opening && ch == '\u{feff}');
    line.by_ref().take(3).eq("---".chars()) && line.all(char::is_whitespace)
}

fn envelope(source: &str) -> Option<Envelope<'_>> {
    let mut lines = source.split_inclusive('\n');
    let first = lines.next()?;
    if !fence(first.chars(), true) {
        return None;
    }
    let start = first.len();
    let newline = if first.ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut offset = start;
    for line in lines {
        if fence(line.chars(), false) {
            return Some(Envelope {
                yaml: &source[start..offset],
                start,
                end: offset + line.len(),
                newline,
            });
        }
        offset += line.len();
    }
    None
}

/// Preserve the complete body, including authored blank lines and fences.
pub fn body(source: &str) -> Option<&str> {
    Some(&source[envelope(source)?.end..])
}

/// Sync must distinguish absent tags from unreadable authored tags. The
/// ordinary board projection intentionally normalizes and deduplicates them.
pub fn reminder_metadata(source: &str) -> Result<(Option<String>, Vec<String>), &'static str> {
    let candidate = candidate(source)
        .filter(|c| !c.invalid_yaml)
        .ok_or("Repair the task metadata before syncing.")?;
    let map = candidate.map;
    let id = map
        .get("reminders-id")
        .map(|v| {
            v.as_str()
                .and_then(|id| uuid::Uuid::parse_str(id).ok())
                .map(|uuid| uuid.to_string())
                .ok_or("Restore the task’s original reminders-id before syncing.")
        })
        .transpose()?;
    let tags = match map.get("tags") {
        None => vec![],
        Some(Value::String(tag)) => vec![tag.clone()],
        Some(Value::Sequence(values)) => values
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or("Repair the task tags before syncing.")
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err("Repair the task tags before syncing."),
    };
    Ok((id, tags))
}

fn raw_task(yaml: &str) -> bool {
    yaml.lines().any(|line| {
        line.strip_prefix("type:").is_some_and(|s| {
            let value = s.split('#').next().unwrap().trim();
            s.starts_with([' ', '\t']) && matches!(value, "task" | "'task'" | "\"task\"")
        })
    })
}

struct Candidate<'a> {
    envelope: Envelope<'a>,
    map: Mapping,
    invalid_yaml: bool,
}

fn candidate(source: &str) -> Option<Candidate<'_>> {
    let envelope = envelope(source)?;
    match serde_yaml::from_str::<Mapping>(envelope.yaml) {
        Ok(map) if map.get("type").and_then(Value::as_str) == Some("task") => Some(Candidate {
            envelope,
            map,
            invalid_yaml: false,
        }),
        Err(_) if raw_task(envelope.yaml) => Some(Candidate {
            envelope,
            map: Mapping::new(),
            invalid_yaml: true,
        }),
        _ => None,
    }
}

fn read_status(map: &Mapping) -> Result<Status, ()> {
    match map.get("task-status") {
        None => Ok(Status::Open),
        Some(value) => match value.as_str() {
            Some("open") => Ok(Status::Open),
            Some("done") => Ok(Status::Done),
            Some("cancelled") => Ok(Status::Cancelled),
            _ => Err(()),
        },
    }
}

const DEPENDENCY_ERROR: &str =
    "“task-depends-on” must contain unique, nonzero task UUIDs other than this task’s own ID.";

fn read_id(value: &Value) -> Option<Uuid> {
    Uuid::parse_str(value.as_str()?)
        .ok()
        .filter(|id| !id.is_nil())
}

fn dependency_ids(value: &Value) -> Option<Vec<Uuid>> {
    let values = value
        .as_sequence()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
    values.iter().map(read_id).collect()
}

fn valid_dependencies(ids: &[Uuid], own: Option<Uuid>) -> bool {
    let mut seen = HashSet::new();
    ids.iter()
        .all(|id| !id.is_nil() && Some(*id) != own && seen.insert(*id))
}

fn read_date(map: &Mapping, key: &str, issues: &mut Vec<String>) -> Option<Date> {
    map.get(key).and_then(|value| {
        let parsed = value.as_str().and_then(date);
        if parsed.is_none() {
            issues.push(format!("“{key}” must be a YYYY-MM-DD date."));
        }
        parsed
    })
}

/// Task identity and lifecycle only, using the same envelope, YAML and scalar
/// rules as the board parser but without reading checks, previews or hashes.
pub fn status(source: &str) -> Option<Status> {
    let candidate = candidate(source)?;
    Some(read_status(&candidate.map).unwrap_or(Status::Open))
}

fn body_preview(source: &str, start: usize, title: &str, checks: &[Check]) -> String {
    let mut next = checks.iter().peekable();
    let mut preview = String::new();
    let mut offset = start;
    let mut leading = true;
    for line in source[start..].split_inclusive('\n') {
        offset += line.len();
        let left = line.trim_start_matches(' ');
        let heading = leading
            && line.len() - left.len() <= 3
            && left
                .strip_prefix('#')
                .is_some_and(|s| s.starts_with([' ', '\t']) && s.trim() == title);
        if next.next_if(|item| item.at < offset).is_none()
            && !heading
            && !(preview.is_empty() && line.trim().is_empty())
        {
            preview.push_str(line);
        }
        leading &= line.trim().is_empty();
    }
    preview.trim_end().to_owned()
}

/// Bound the work to a prefix at indexing time. Collapsing paragraphs is
/// important because a line clamp alone does not limit hard newlines.
fn card_text(preview: &str) -> String {
    use pulldown_cmark::{Event, Parser, TagEnd};
    let prefix = &preview[..preview.floor_char_boundary(4096)];
    let mut plain = String::new();
    let mut separate = false;
    for event in Parser::new(prefix) {
        match event {
            Event::Text(text) | Event::Code(text) => {
                if separate && !plain.is_empty() {
                    if !plain.trim_end().ends_with(['.', '!', '?', '…', ':']) {
                        plain.push('.');
                    }
                    plain.push(' ');
                }
                separate = false;
                plain.push_str(&text);
            }
            Event::SoftBreak | Event::HardBreak => plain.push(' '),
            Event::End(
                TagEnd::Paragraph | TagEnd::CodeBlock | TagEnd::Item | TagEnd::Heading(_),
            ) => separate = true,
            _ => {}
        }
        if plain.len() >= 720 {
            break;
        }
    }
    normalize(&plain).chars().take(180).collect()
}

fn tag_list(value: &Value) -> Option<Vec<String>> {
    if let Some(s) = value.as_str() {
        return Some(tags([s]));
    }
    let list = value
        .as_sequence()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()?;
    Some(tags(list))
}

// Even non-overlapping line edits can combine into invalid YAML or a
// contradictory task. Only a three-way merge needs this extra check.
pub fn valid_merge(path: &Path, base: &str, merged: &str) -> bool {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
    {
        return true;
    }
    if let Some(header) = envelope(merged) {
        if !header.yaml.trim().is_empty() && serde_yaml::from_str::<Mapping>(header.yaml).is_err() {
            return false;
        }
    } else if merged
        .lines()
        .next()
        .is_some_and(|s| fence(s.chars(), true))
    {
        return false;
    }
    let task = |text| parse(path.into(), text, SystemTime::UNIX_EPOCH);
    match task(merged) {
        Some(parsed) => parsed.issues.is_empty(),
        None => task(base).is_none(),
    }
}

pub fn parse(path: Key, source: &str, modified: SystemTime) -> Option<TaskNote> {
    // A template can contain a complete task header. Its generated notes,
    // rather than the reusable source, belong on the board and in sync.
    if obim_core::file_type::is_template(&path) {
        return None;
    }
    let candidate = candidate(source)?;
    let map = &candidate.map;
    let mut issues = Vec::new();
    if candidate.invalid_yaml {
        issues.push("Repair the YAML in this note before editing its task fields.".to_owned());
    }
    let status = match read_status(map) {
        Ok(status) => status,
        Err(()) => {
            issues.push("“task-status” must be open, done, or cancelled.".into());
            Status::Open
        }
    };
    let created = read_date(map, "task-created", &mut issues);
    let closed = read_date(map, "task-closed", &mut issues);
    if status == Status::Open && closed.is_some() {
        issues.push("Open tasks cannot have “task-closed”.".into());
    }
    let project = match map.get("task-project") {
        None => None,
        Some(value) => match value.as_str() {
            Some(project) => Some(project),
            None => {
                issues.push("“task-project” must be a project name.".into());
                None
            }
        },
    };
    let mut fields = Fields::new(&normalize(project.unwrap_or_default()));
    fields.stage = match map.get("task-stage") {
        None => Stage::Backlog,
        Some(value) => match value.as_str().map(|v| v.trim().to_lowercase()).as_deref() {
            Some("backlog") => Stage::Backlog,
            Some("doing") => Stage::Doing,
            Some("review") => Stage::Review,
            _ => {
                issues.push("“task-stage” must be backlog, doing, or review.".into());
                Stage::Backlog
            }
        },
    };
    fields.due = read_date(map, "task-due", &mut issues);
    let id = map.get("obim-task-id").and_then(|value| {
        let id = read_id(value);
        if id.is_none() {
            issues.push("“obim-task-id” must be a nonzero UUID.".into());
        }
        id
    });
    if let Some(value) = map.get("task-depends-on") {
        match dependency_ids(value).filter(|ids| valid_dependencies(ids, id)) {
            Some(ids) => fields.dependencies = ids,
            None => issues.push(DEPENDENCY_ERROR.into()),
        }
    }
    if let Some(value) = map.get("task-blocked-by") {
        match value.as_str().and_then(|s| blocker(s).ok()) {
            Some(reason) => fields.blocked_by = reason,
            None => issues.push(BLOCKER_ERROR.into()),
        }
    }
    fields.priority = match map.get("task-priority") {
        None => None,
        Some(value) => match value.as_str().map(|v| v.trim().to_lowercase()).as_deref() {
            Some("high" | "urgent") => Some(Priority::High),
            Some("medium") => Some(Priority::Medium),
            Some("low") => Some(Priority::Low),
            _ => {
                issues.push("“task-priority” must be high, medium, or low.".into());
                None
            }
        },
    };
    fields.title = map
        .get("task-title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
    fields.tags = map.get("tags").and_then(tag_list).unwrap_or_default();
    let checks = checklist(source);
    let preview = body_preview(source, candidate.envelope.end, &fields.title, &checks);
    Some(TaskNote {
        path,
        id,
        version: version(source),
        fields,
        status,
        created,
        closed,
        modified,
        checks,
        card_text: card_text(&preview),
        preview,
        issues,
        keys: map
            .keys()
            .filter_map(|key| key.as_str().map(str::to_owned))
            .collect(),
    })
}

#[cfg(test)]
mod tests;
