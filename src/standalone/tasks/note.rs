//! One Obim task is a Markdown note. The filename is its identity, never
//! rewritten when the title changes. Checkboxes in the body are subtasks.
use chrono::{Local, NaiveDate};
use obim_native_editor::{Session, markdown::Markdown};
use serde_yaml::{Mapping, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, io, path::Path, sync::Arc, time::SystemTime};
use uuid::Uuid;

mod fields;
pub(in crate::standalone) use fields::sync_lifecycle;
pub use fields::{Change, create, filename};

pub type Date = NaiveDate;
pub type Key = Arc<Path>;

/// The task board admits complete notes up to this size, including the body.
pub(in crate::standalone) const MAX_BYTES: usize = 2 * 1024 * 1024;

pub fn today() -> Date {
    Local::now().date_naive()
}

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

    pub fn color(self, dark: bool) -> u32 {
        match (self, dark) {
            (Self::Backlog, _) => 0x929292,
            (Self::Doing, false) => 0x2b7fff,
            (Self::Doing, true) => 0x8ec5ff,
            (Self::Review, false) => 0xff6900,
            (Self::Review, true) => 0xffb86a,
            (Self::Done, false) => 0x00b95c,
            (Self::Done, true) => 0x7bf1a8,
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

pub(in crate::standalone) const BLOCKER_ERROR: &str =
    "Use one line of up to 500 characters for the blocker.";

/// A human explanation, independent of lifecycle, stage and provider state.
pub(in crate::standalone) fn blocker(value: &str) -> io::Result<Option<String>> {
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
    pub(super) fn blocker_link(&self) -> Option<url::Url> {
        web_url(self.fields.blocked_by.as_deref()?)
    }

    pub(super) fn next_day(&self) -> Option<Date> {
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
pub(super) fn web_url(value: &str) -> Option<url::Url> {
    let (scheme, _) = value.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || value.contains(char::is_whitespace)
    {
        return None;
    }
    obim_native_editor::surface::web_link(value)
}

struct Envelope<'a> {
    yaml: &'a str,
    start: usize,
    end: usize,
    newline: &'static str,
}

/// Cheap rejection for ordinary prose and list items. The first disk read or
/// rope chunk can end in the middle of a BOM or the opening marker.
pub(in crate::standalone) fn possible_header(mut prefix: &[u8]) -> bool {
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
pub(in crate::standalone) fn fence(line: impl Iterator<Item = char>, opening: bool) -> bool {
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
pub(in crate::standalone) fn body(source: &str) -> Option<&str> {
    Some(&source[envelope(source)?.end..])
}

/// Sync must distinguish absent tags from unreadable authored tags. The
/// ordinary board projection intentionally normalizes and deduplicates them.
pub(in crate::standalone) fn reminder_metadata(
    source: &str,
) -> Result<(Option<String>, Vec<String>), &'static str> {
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
pub(crate) fn status(source: &str) -> Option<Status> {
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
pub(in crate::standalone) fn valid_merge(path: &Path, base: &str, merged: &str) -> bool {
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
    if crate::standalone::knap::is_template(&path) {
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
mod tests {
    use super::*;
    fn task(source: &str) -> TaskNote {
        parse(
            Path::new("Tasks/Fallback.md").into(),
            source,
            SystemTime::UNIX_EPOCH,
        )
        .unwrap()
    }
    const DAY: &str = "2026-12-19";

    #[test]
    fn dependency_target_ids_are_opt_in_versioned_and_never_replaced() {
        let day = date(DAY).unwrap();
        let source = "\u{feff}---\r\ntype: task\r\ntask-status: done\r\ntask-closed: 2026-11-01\r\nteam: [x, y] # keep\r\n---\r\nBody\r\n";
        let original = task(source);
        assert!(original.id.is_none());
        let id = Uuid::new_v4();
        let change = Change::AssignId(id);
        let next = change.apply(&original, source, day).unwrap();
        assert_eq!(
            next,
            source.replace(
                "---\r\nBody",
                &format!("obim-task-id: \"{id}\"\r\n---\r\nBody")
            )
        );
        let assigned = task(&next);
        assert_eq!(assigned.id, Some(id));
        assert_eq!(change.apply(&assigned, &next, day).unwrap(), next);
        assert!(change.apply(&original, &next, day).is_err());
        assert!(assigned.assign_id(&next, Uuid::new_v4()).is_err());
        assert!(original.assign_id(source, Uuid::nil()).is_err());
        for field in [
            "obim-task-id: old".to_owned(),
            "task-status: unknown".to_owned(),
            format!("task-depends-on: {id}"),
        ] {
            let source = format!("---\ntype: task\n{field}\n---\n");
            assert!(change.apply(&task(&source), &source, day).is_err());
        }
    }

    #[test]
    fn dependency_lists_round_trip_alongside_freeform_blockers() {
        let day = date(DAY).unwrap();
        let mut fields = Fields::new("Checkout");
        fields.title = "Record walkthrough".into();
        let plain = create(&fields, "", day).unwrap();
        assert!(!plain.contains("obim-task-id"));
        assert!(!plain.contains("task-depends-on"));
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        fields.blocked_by = Some("External review".into());
        fields.dependencies = vec![a, b];
        let source = create(&fields, "Body", day).unwrap();
        assert!(source.contains(&format!("task-depends-on: [\"{a}\",\"{b}\"]")));
        assert_eq!(task(&source).fields, fields);
        fields.dependencies.remove(0);
        let source = Change::Fields(fields.clone())
            .apply(&task(&source), &source, day)
            .unwrap();
        assert_eq!(task(&source).fields, fields);
        fields.dependencies.clear();
        let next = Change::Fields(fields.clone())
            .apply(&task(&source), &source, day)
            .unwrap();
        assert!(!next.contains("task-depends-on"));
        assert_eq!(task(&next).fields, fields);
        assert_eq!(body(&next), Some("\nBody"));
    }

    #[test]
    fn dependency_edits_preserve_authored_yaml_and_protect_comments() {
        let day = date(DAY).unwrap();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        for list in [format!(" '{a}'"), format!("\n  - {a}\n  - {b}")] {
            let source = format!("---\ntype: task\ntask-depends-on:{list}\nteam: QA # keep\n---\n");
            let original = task(&source);
            assert_eq!(original.fields.dependencies[0], a);
            let mut fields = original.fields.clone();
            fields.title = "Changed".into();
            let renamed = Change::Fields(fields.clone())
                .apply(&original, &source, day)
                .unwrap();
            assert!(renamed.contains(&format!("task-depends-on:{list}\nteam: QA # keep")));
            fields.dependencies.clear();
            let clear = Change::Fields(fields);
            let cleared = clear.apply(&original, &source, day).unwrap();
            assert!(!cleared.contains("task-depends-on"));
            assert!(cleared.contains("team: QA # keep"));
            let commented = source.replace("\nteam", " # required\nteam");
            assert!(clear.apply(&task(&commented), &commented, day).is_err());
        }
    }

    #[test]
    fn dependency_parser_and_writes_reject_broken_duplicate_and_self_links() {
        let day = date(DAY).unwrap();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let source = format!("---\ntype: task\nobim-task-id: {a}\n---\n");
        let original = task(&source);
        for ids in [vec![Uuid::nil()], vec![b, b], vec![a]] {
            let mut fields = original.fields.clone();
            fields.dependencies = ids;
            assert!(
                Change::Fields(fields)
                    .apply(&original, &source, day)
                    .is_err()
            );
        }
        for bad in [
            format!("obim-task-id: {}", Uuid::nil()),
            format!("task-depends-on: [{b}, broken]"),
            format!("task-depends-on: [{b}, {b}]"),
            format!("obim-task-id: {a}\ntask-depends-on: [{a}]"),
            "task-depends-on: [null]".into(),
        ] {
            let source = format!("---\ntype: task\n{bad}\n---\n");
            let parsed = task(&source);
            assert!(!parsed.issues.is_empty(), "{bad}");
            assert!(Change::Due(Some(day)).apply(&parsed, &source, day).is_err());
        }
    }

    #[test]
    fn blocking_reason_is_independent_of_stage_closure_and_unrelated_yaml() {
        let day = date(DAY).unwrap();
        let original = "---\r\ntype: task\r\ntask-status: open\r\ntask-stage: review\r\nteam: [x, y] # keep\r\n---\r\nBody\r\n";
        let mut fields = task(original).fields;
        fields.blocked_by = blocker("  API #24: \"auth\"  ").unwrap();
        let mut source = Change::Fields(fields)
            .apply(&task(original), original, day)
            .unwrap();
        assert!(task(&source).matches("api #24"));
        assert!(source.contains("task-blocked-by: \"API #24: \\\"auth\\\"\"\r\n"));
        for status in [Status::Done, Status::Open] {
            source = Change::Status(status)
                .apply(&task(&source), &source, day)
                .unwrap();
            let current = task(&source);
            assert_eq!(current.status, status);
            assert_eq!(current.fields.stage, Stage::Review);
            assert_eq!(
                current.fields.blocked_by.as_deref(),
                Some("API #24: \"auth\"")
            );
        }
        let mut fields = task(&source).fields;
        fields.blocked_by = blocker("").unwrap();
        assert_eq!(
            Change::Fields(fields)
                .apply(&task(&source), &source, day)
                .unwrap(),
            original
        );
    }

    #[test]
    fn blocker_edits_preserve_comments_and_cannot_overwrite_a_different_revision() {
        let day = date(DAY).unwrap();
        let original = "---\ntype: task\ntask-blocked-by: review # keep\n---\n";
        let before = task(original);
        let mut fields = before.fields.clone();
        fields.blocked_by = None;
        let clear = Change::Fields(fields);
        assert!(clear.apply(&before, original, day).is_err());
        assert!(
            clear
                .apply(&before, &original.replace(" # keep", ""), day)
                .is_err()
        );
        assert!(blocker(&"é".repeat(500)).is_ok());
        assert!(blocker(&"é".repeat(501)).is_err());
        assert!(blocker("a\nb").is_err());
        assert!(blocker("a\u{2028}b").is_err());
        assert!(blocker("a\u{2029}b").is_err());
        assert!(web_url("https://example.test/issue/22#review").is_some());
        for text in [
            "file:///tmp/test",
            "https://a@b.test/1",
            "https://b.test/1 and 2",
            "www.test",
        ] {
            assert!(web_url(text).is_none());
        }
    }

    #[test]
    fn board_edits_check_the_final_utf8_size_including_the_closing_date() {
        let day = date(DAY).unwrap();
        let complete = Change::Status(Status::Done);
        let mut source = "---\ntype: task\n---\n".to_owned();
        let header_len = complete.apply(&task(&source), &source, day).unwrap().len();
        source.push_str(&"x".repeat(MAX_BYTES - header_len));
        let next = complete.apply(&task(&source), &source, day).unwrap();
        assert_eq!(next.len(), MAX_BYTES);
        source.pop();
        source.push('é');
        let error = complete.apply(&task(&source), &source, day).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
        assert!(error.to_string().contains("2 MiB"));
    }

    #[test]
    fn template_headers_do_not_create_live_tasks() {
        let header = "---\ntype: task\n---\n";
        assert!(
            parse(
                Path::new("Follow up.knap.md").into(),
                header,
                SystemTime::UNIX_EPOCH
            )
            .is_none()
        );
        assert!(
            parse(
                Path::new("Follow up.md").into(),
                header,
                SystemTime::UNIX_EPOCH
            )
            .is_some()
        );
    }

    #[test]
    fn only_task_notes_and_repairable_candidates() {
        for s in [
            "type: Task",
            "type: [task]",
            "type: ' task '",
            "tags: [task]",
            "nested:\n  type: task\nbroken: [",
        ] {
            let input = format!("---\n{s}\n---\ntype: task");
            assert!(parse(Path::new("x").into(), &input, SystemTime::now()).is_none());
        }
        let source = "---\ntype: 'task' # keep\nbroken: [\n---\n";
        let bad = task(source);
        assert!(!bad.issues.is_empty());
        assert_eq!(bad.fields.title, "Fallback");
        assert!(
            Change::Status(Status::Done)
                .apply(&bad, source, today())
                .is_err()
        );
        assert!(
            parse(
                Path::new("x.md").into(),
                "---\ntype: task\nbroken: [",
                SystemTime::now()
            )
            .is_none()
        );
    }

    #[test]
    fn metadata_issue_wording_matches_obim() {
        let issues =
            |properties: &str| task(&format!("---\ntype: task\n{properties}\n---\n")).issues;
        assert_eq!(
            issues("task-status: waiting"),
            ["“task-status” must be open, done, or cancelled."]
        );
        assert_eq!(
            issues("task-status: [open]"),
            ["“task-status” must be open, done, or cancelled."]
        );
        assert_eq!(
            issues("task-stage: planning"),
            ["“task-stage” must be backlog, doing, or review."]
        );
        assert_eq!(
            issues("task-priority: custom"),
            ["“task-priority” must be high, medium, or low."]
        );
        assert_eq!(
            issues("task-project: [Research]"),
            ["“task-project” must be a project name."]
        );
        for key in ["task-created", "task-closed", "task-due"] {
            assert_eq!(
                issues(&format!("{key}: soon")),
                [format!("“{key}” must be a YYYY-MM-DD date.")]
            );
            assert_eq!(
                issues(&format!("{key}: [2026-08-10]")),
                [format!("“{key}” must be a YYYY-MM-DD date.")]
            );
        }
        assert_eq!(
            issues("task-closed: 2026-08-10"),
            ["Open tasks cannot have “task-closed”."]
        );
        assert_eq!(
            issues(
                "task-status: waiting\ntask-closed: 2026-08-10\ntask-project: [x]\ntask-stage: nope\ntask-due: soon\ntask-priority: custom"
            ),
            [
                "“task-status” must be open, done, or cancelled.",
                "Open tasks cannot have “task-closed”.",
                "“task-project” must be a project name.",
                "“task-stage” must be backlog, doing, or review.",
                "“task-due” must be a YYYY-MM-DD date.",
                "“task-priority” must be high, medium, or low.",
            ]
        );
        let quoted = task("---\ntype: \"task\" # keep\ntask-status: 'done' # note\n---\n");
        assert_eq!(quoted.status, Status::Done);
        assert!(quoted.issues.is_empty());
    }

    #[test]
    fn authored_fields_survive_complete_and_reopen() {
        let s = "\u{feff}---\r\ntype: task\r\n# metadata\r\ncustom: {abc: [123]}\r\ntask-stage: doing\r\ntask-project: ' A   B '\r\ntask-priority: Urgent\r\ntask-status: open\r\ntags: [Deep, deep, work]\r\n---\r\n# Fallback\r\n\r\nBody.\r\n";
        let before = task(s);
        assert_eq!(before.preview, "Body.");
        assert_eq!(before.fields.tags, ["Deep", "work"]);
        assert_eq!(before.fields.priority, Some(Priority::High));
        assert_eq!(before.fields.project, "A B");
        let done = Change::Status(Status::Done)
            .apply(&before, s, date(DAY).unwrap())
            .unwrap();
        assert_eq!(
            done,
            s.replace("status: open", "status: done")
                .replace("\r\n---\r\n#", "\r\ntask-closed: 2026-12-19\r\n---\r\n#")
        );
        assert_eq!(task(&done).column(), Stage::Done);
        let reopened = Change::Status(Status::Open)
            .apply(&task(&done), &done, today())
            .unwrap();
        assert_eq!(reopened, s);
        assert_eq!(task(&reopened).column(), Stage::Doing);
    }

    #[test]
    fn deferral_and_date_only_changes_preserve_other_fields_and_require_the_same_source() {
        let source = "---\r\ntype: task\r\ntask-due: 2024-02-28\r\n# keep\r\ncustom: [one, two]\r\n---\r\nBody\r\n";
        let initial = task(source);
        let moved = Change::NextDay.apply(&initial, source, today()).unwrap();
        assert_eq!(moved, source.replace("2024-02-28", "2024-02-29"));
        let after = task(&moved);
        let restore = Change::Due(initial.fields.due);
        assert!(
            restore
                .apply(&after, &format!("{moved}edit"), today())
                .is_err()
        );
        assert_eq!(restore.apply(&after, &moved, today()).unwrap(), source);
        assert_eq!(
            Change::Due(None).apply(&after, &moved, today()).unwrap(),
            source.replace("task-due: 2024-02-28\r\n", "")
        );
        for field in [
            "",
            "task-due: 2024-02-28 # protect",
            "task-due: 9999-12-31",
            "task-due: 2024-02-28\ntask-status: done",
        ] {
            let text = format!("---\ntype: task\n{field}\n---\n");
            assert!(Change::NextDay.apply(&task(&text), &text, today()).is_err());
        }
    }

    #[test]
    fn editable_fields_tags_and_literal_titles() {
        let mut f = Fields::new("A: #1");
        f.title = "📚 Who: \"you\" / me?".into();
        f.due = date("2028-02-29");
        f.tags = tags(["x", " X ", "a  b", "#1"]);
        f.stage = Stage::Review;
        let s = create(&f, "a\n", today()).unwrap();
        assert_eq!(task(&s).fields, f);
        assert_eq!(filename(&f.title), "📚 Who you me");
        assert_eq!(filename("..//\\*"), "Task");
        assert!(filename(&"😀".repeat(90)).len() <= 180);
        assert!(date("2026-02-29").is_none());
        let s = "---\ntype: task\ntags:\n  - hello\n  - there\ncustom: 10\n---\n# Intro";
        let next = Change::Fields(f.clone())
            .apply(&task(s), s, today())
            .unwrap();
        assert_eq!(task(&next).fields, f);
        assert!(next.contains("custom: 10\n"));
        assert!(next.ends_with("---\n# Intro"));
        let moved = Change::Move(Stage::Backlog)
            .apply(&task(&next), &next, today())
            .unwrap();
        assert!(!moved.contains("task-stage:"));
    }

    #[test]
    fn rejects_stale_comments_and_ambiguous_values() {
        for field in [
            "task-status: open # important",
            "task-status: [open]",
            "task-due: 2026-02-29",
            "task-closed: 2026-01-03",
        ] {
            let s = format!("---\ntype: task\n{field}\n---\n");
            let change = Change::Status(Status::Done);
            assert!(change.apply(&task(&s), &s, today()).is_err());
        }
        let before = "---\ntype: task\n---\n";
        assert!(
            Change::Status(Status::Cancelled)
                .apply(&task(before), &format!("{before}x"), today())
                .is_err()
        );
    }

    #[test]
    fn repair_is_all_or_nothing_and_only_unwraps_authored_singletons() {
        let s = "---\ntype: task\n# keep\ntask-priority: [Urgent]\ntask-status: [done]\ntask-closed:\n  - 2024-02-29\ntags: [paper] # shared\ncustom: { x: y }\n---\n\nBody\n";
        let repaired = Change::Repair.apply(&task(s), s, today()).unwrap();
        assert_eq!(
            repaired,
            s.replace("[Urgent]", "high")
                .replace("[done]", "done")
                .replace("\n  - 2024", " 2024")
        );
        assert_eq!(
            Change::Repair
                .apply(&task(&repaired), &repaired, today())
                .unwrap(),
            repaired
        );
        for field in [
            "task-status: [open, done]",
            "task-status: [open] # keep",
            "task-status: [lost]",
            "task-due: soon",
            "task-status: open\ntask-closed: [2024-02-29]",
            "broken: [",
        ] {
            let source = format!("---\ntype: task\ntask-priority: [high]\n{field}\n---\n");
            assert!(
                Change::Repair
                    .apply(&task(&source), &source, today())
                    .is_err()
            );
        }
    }

    #[test]
    fn card_previews_show_labels_and_excerpt_without_losing_searchable_links() {
        let task = task(
            "---\ntype: task\n---\n[PR 42](https://example.test/commit/abc)\n\nSource: [Plan](Specs/Plan.md#retry)\n\n~~~text\nKeep the\nsame ID\n~~~\n\n- [ ] Follow up\n",
        );
        assert_eq!(task.card_text, "PR 42. Source: Plan. Keep the same ID");
        assert!(task.matches("commit/abc"));
        assert_eq!(task.checks.len(), 1);
        assert!(card_text(&"🪐".repeat(1500)).chars().count() <= 180);
    }

    #[test]
    fn previews_keep_indented_examples_and_skip_the_first_title_and_real_tasks() {
        for prefix in ["    ", "\t"] {
            let s = format!("---\ntype: task\n---\n\n{prefix}# Fallback\n\n- [ ] Real\n");
            assert_eq!(task(&s).preview, format!("{prefix}# Fallback"));
        }
    }

    #[test]
    fn obim_and_native_tasks_roundtrip_with_the_same_fields_and_exact_lifecycle_edits() {
        // scripts/reference/obim-tasks.cjs checks the other direction with Obim’s
        // actual TypeScript reader and writer. No Node dependency in Rust tests.
        let data: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/data/task-interchange.json"))
                .unwrap();
        let original = data["obim"].as_str().unwrap();
        let before = task(original);
        assert!(before.issues.is_empty());
        assert_eq!(before.fields.title, "Publish: #1");
        assert_eq!(before.fields.project, "Sky Map");
        assert_eq!(before.fields.stage, Stage::Review);
        assert_eq!(before.fields.due, date("2028-02-29"));
        assert_eq!(before.fields.priority, Some(Priority::Medium));
        assert_eq!(before.fields.tags, ["North", "field work"]);
        assert_eq!(before.checks[1].depth, 1);
        assert!(before.checks[1].checked);
        let today = date(data["today"].as_str().unwrap()).unwrap();
        let tomorrow = date(data["tomorrow"].as_str().unwrap()).unwrap();
        let native = create(
            &before.fields,
            data["input"]["initialBody"].as_str().unwrap(),
            today,
        )
        .unwrap();
        assert_eq!(data["native"], native);
        let closed = Change::Status(Status::Done)
            .apply(&before, original, tomorrow)
            .unwrap();
        assert_eq!(data["done"], closed);
        assert_eq!(
            Change::Status(Status::Open)
                .apply(&task(&closed), &closed, tomorrow)
                .unwrap(),
            original
        );
    }

    #[test]
    fn labels_use_display_text_but_commands_retain_the_original_markdown() {
        let s = "- [ ] Check the **sky** and [forecast](weather.md)\n";
        let checks = checklist(s);
        assert_eq!(checks[0].label(), "Check the sky and forecast");
        assert_eq!(
            Change::Toggle(0).checklist(s, &checks).unwrap(),
            s.replace("[ ]", "[x]")
        );
    }

    #[test]
    fn checks_use_real_markers_and_exact_utf8_offsets() {
        let s = "---\ntype: task\nexample: |\n  - [x] yaml\n---\n🪴\n\n- [ ] one\n  - [X] two\n\n```\n- [ ] skipped\n```\n";
        let note = task(s);
        assert_eq!(note.checks.len(), 2);
        assert_eq!(note.checks[1].depth, 1);
        assert_eq!(note.checks[1].text, "two");
        assert!(note.checks[1].checked);
        assert_eq!(
            Change::Toggle(1).apply(&note, s, today()).unwrap(),
            s.replace("[X]", "[ ]")
        );
        let add = Change::Append("three".to_owned());
        assert!(
            add.apply(&note, s, today())
                .unwrap()
                .ends_with("\n\n- [ ] three\n")
        );
        assert!(add.checklist("```md\n", &[]).is_err());
    }
}
