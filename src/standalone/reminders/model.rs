//! Shared fields are compared independently. Local Markdown identity,
//! filenames and Apple-only metadata stay outside this projection.
use super::{Result, note};
use note::{Date, Priority, Stage, Status, TaskNote};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

fn identifier(value: &str) -> bool {
    !value.is_empty() && value.encode_utf16().count() <= 1024 && !value.contains(char::is_control)
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct List {
    pub id: String,
    pub title: String,
    pub source_id: String,
    pub source_title: String,
    pub writable: bool,
}

impl List {
    pub fn same(&self, other: &Self) -> bool {
        self.id == other.id && self.source_id == other.source_id
    }

    pub fn identifiable(&self) -> bool {
        identifier(&self.id) && identifier(&self.source_id) && !self.title.trim().is_empty()
    }

    pub fn check(&self) -> Result<()> {
        if !self.identifiable() || !self.writable {
            return Err("Select a writable Apple Reminders list.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(super) struct Section {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Snapshot {
    pub list: List,
    pub sections: Vec<Section>,
    pub reminders: Vec<Value>,
    pub metadata_revision: String,
    #[serde(skip)]
    by_id: BTreeMap<String, usize>,
    #[serde(skip)]
    by_external: BTreeMap<String, usize>,
}

pub(super) fn required<'a>(row: &'a Value, key: &str) -> Result<&'a str> {
    row[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing Reminders {key}. Refresh before syncing."))
}

pub(super) fn key(name: &str) -> String {
    note::normalize(name).to_lowercase()
}

impl Snapshot {
    pub fn decode(response: &Value, list: &List) -> Result<Self> {
        let mut snapshot: Self = serde_json::from_value(response["sectionSnapshot"].clone())
            .map_err(|_| "Apple did not return this list’s sections and reminders.")?;
        snapshot.list.check()?;
        if !snapshot.list.same(list) || snapshot.metadata_revision.is_empty() {
            return Err(
                "The selected Reminders list or account changed. Reconnect before syncing.".into(),
            );
        }
        let mut sections = BTreeSet::new();
        let mut names = BTreeSet::from(["inbox".to_owned()]);
        for section in &snapshot.sections {
            if !identifier(&section.id)
                || key(&section.title).is_empty()
                || !sections.insert(&section.id)
                || !names.insert(key(&section.title))
            {
                return Err(
                    "Use distinct section names. Inbox is reserved for unsectioned reminders."
                        .into(),
                );
            }
        }
        // Build both indexes in the same pass that rejects ambiguous rows.
        // Each response is a fresh snapshot, including after a guarded write.
        for (index, row) in snapshot.reminders.iter().enumerate() {
            let id = required(row, "id")?;
            if !identifier(id)
                || snapshot.by_id.insert(id.to_owned(), index).is_some()
                || required(row, "calendarId")? != list.id
                || row.get("externalId").is_some_and(|external_id| {
                    external_id.as_str().is_none_or(|id| {
                        !identifier(id)
                            || snapshot.by_external.insert(id.to_owned(), index).is_some()
                    })
                })
                || row.get("sectionId").is_none_or(|id| {
                    !id.is_null()
                        && !id
                            .as_str()
                            .is_some_and(|id| sections.iter().any(|known| *known == id))
                })
                || !row["tags"].is_array()
                || row["notes"].as_str().is_none_or(|s| s.contains('\0'))
                || !row["completed"].is_boolean()
            {
                return Err(
                    "The selected list contains incomplete or ambiguous reminder metadata.".into(),
                );
            }
            required(row, "revision")?;
        }
        Ok(snapshot)
    }

    pub fn request(&self, kind: &str) -> Value {
        json!({"type":kind, "sourceId":self.list.source_id,"calendarId":self.list.id,
            "expectedMetadataRevision":self.metadata_revision,"expectedSections":self.sections})
    }

    pub fn find(&self, id: &str, external: Option<&str>) -> Result<Option<&Value>> {
        if self.by_id.len() != self.reminders.len() {
            return Err("The Apple Reminders list changed. Refresh before syncing.".into());
        }
        let direct = self.by_id.get(id);
        let Some(index) = direct.or_else(|| external.and_then(|key| self.by_external.get(key)))
        else {
            return Ok(None);
        };
        let row = &self.reminders[*index];
        if direct.is_some() && row["id"] != id
            || external.is_some_and(|key| row["externalId"] != key)
        {
            return Err(
                "The Apple reminder identity changed. Review the pairing before retrying.".into(),
            );
        }
        Ok(Some(row))
    }
}

fn prefix(title: &str) -> Option<(Stage, &str)> {
    [("[Doing]", Stage::Doing), ("[Review]", Stage::Review)]
        .into_iter()
        .find_map(|(prefix, stage)| {
            let rest = title.strip_prefix(prefix)?;
            (rest.is_empty() || rest.starts_with(' ')).then_some((stage, rest.trim()))
        })
}

fn check_title(title: &str, stage: Stage) -> Result<()> {
    let prefix_len = match stage {
        Stage::Doing => "[Doing] ".len(),
        Stage::Review => "[Review] ".len(),
        _ => 0,
    };
    if title.encode_utf16().count() + prefix_len > 4096 {
        return Err("Shorten the reminder title to 4,096 characters including its stage.".into());
    }
    if title.trim().is_empty()
        || title.contains(char::is_control)
        || prefix(title.trim_start()).is_some()
    {
        return Err("Use a nonempty title without a reserved [Doing] or [Review] prefix.".into());
    }
    Ok(())
}

pub(super) fn tags(values: Vec<String>) -> Result<Vec<String>> {
    let mut sorted = BTreeMap::new();
    if values.len() <= 128
        && values.into_iter().all(|tag| {
            !tag.is_empty()
                && tag.encode_utf16().count() <= 500
                && !tag.contains('#')
                && !tag.contains(char::is_whitespace)
                && !tag.contains(char::is_control)
                && sorted.insert(tag.to_lowercase(), tag).is_none()
        })
    {
        return Ok(sorted.into_values().collect());
    }
    Err("Reminders tags must be distinct single words without #. No tags were removed.".into())
}

#[derive(Clone, Debug, Eq, Deserialize, Serialize)]
pub(super) struct Shared {
    pub title: String,
    pub stage: Stage,
    pub section: Option<String>,
    pub completed: bool,
    pub priority: Option<Priority>,
    pub due: Option<Date>,
    pub tags: Vec<String>,
    // Store just a hash in the pair. Raw task bodies stay out of device state.
    #[serde(skip)]
    pub body: Option<String>,
}

// Both inputs have already been validated and sorted by the tag key.
// Apple may retain an existing tag’s display case after an upsert.
impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title
            && self.stage == other.stage
            && self.section == other.section
            && self.completed == other.completed
            && self.priority == other.priority
            && self.due == other.due
            && self.body == other.body
            && self
                .tags
                .iter()
                .map(|tag| tag.to_lowercase())
                .eq(other.tags.iter().map(|tag| tag.to_lowercase()))
    }
}

pub(super) fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

impl Shared {
    pub fn local(
        task: &TaskNote,
        section: Option<String>,
        body: Option<String>,
        local_tags: Vec<String>,
    ) -> Result<Self> {
        if !task.issues.is_empty() {
            return Err("Repair the task metadata before syncing.".into());
        }
        let fields = &task.fields;
        check_title(&fields.title, fields.stage)?;
        if body.as_deref().is_some_and(|text| text.contains('\0')) {
            return Err("The task notes contain unsupported text. Both copies were kept.".into());
        }
        Ok(Self {
            title: fields.title.clone(),
            stage: fields.stage,
            section,
            completed: task.status != Status::Open,
            priority: fields.priority,
            due: fields.due,
            tags: tags(local_tags)?,
            body,
        })
    }

    pub fn remote(row: &Value, notes: bool) -> Result<Self> {
        let title = required(row, "title")?;
        let (stage, title) = prefix(title).unwrap_or((Stage::Backlog, title));
        check_title(title, stage)?;
        let priority = match row.get("priority") {
            None => None,
            Some(v) => Some(match v.as_str() {
                Some("high") => Priority::High,
                Some("medium") => Priority::Medium,
                Some("low") => Priority::Low,
                _ => return Err("Invalid Apple reminder priority.".into()),
            }),
        };
        let due = row
            .get("dueDate")
            .map(|day| {
                day.as_str()
                    .and_then(note::date)
                    .ok_or("Invalid Apple due date.")
            })
            .transpose()?;
        let values = serde_json::from_value(row["tags"].clone())
            .map_err(|_| "The reminder tags are unavailable.")?;
        Ok(Self {
            title: title.into(),
            stage,
            section: row["sectionId"].as_str().map(str::to_owned),
            completed: row["completed"]
                .as_bool()
                .ok_or("Missing completion state.")?,
            priority,
            due,
            tags: tags(values)?,
            body: if notes {
                Some(
                    row["notes"]
                        .as_str()
                        .ok_or("Missing reminder notes.")?
                        .to_owned(),
                )
            } else {
                None
            },
        })
    }

    pub fn native(&self, list: &List) -> Value {
        let title = match self.stage {
            Stage::Doing => format!("[Doing] {}", self.title),
            Stage::Review => format!("[Review] {}", self.title),
            _ => self.title.clone(),
        };
        let mut row = json!({"calendarId":list.id, "sectionId":self.section,"title":title,
            "tags":self.tags,"completed":self.completed});
        if let Some(priority) = self.priority {
            row["priority"] = json!(priority.label().to_lowercase());
        }
        if let Some(day) = self.due {
            row["dueDate"] = json!(day.to_string());
        }
        if let Some(body) = &self.body {
            row["notes"] = json!(body);
        }
        row
    }

    pub fn merge(&self, body_hash: Option<&str>, local: &Self, remote: &Self) -> Result<Self> {
        fn field<T: Eq + Clone>(
            conflicts: &mut Vec<&'static str>,
            name: &'static str,
            base: &T,
            local: &T,
            remote: &T,
        ) -> T {
            if local == base {
                return remote.clone();
            }
            if remote != base && local != remote {
                conflicts.push(name);
            }
            local.clone()
        }
        let mut conflicts = Vec::new();
        let body = match (&local.body, &remote.body) {
            (None, None) => None,
            (Some(left), Some(right)) if left == right => Some(left.clone()),
            (Some(left), Some(right)) => Some(
                if body_hash.map_or(left.is_empty(), |base| hash(left) == base) {
                    right.clone()
                } else if body_hash.map_or(right.is_empty(), |base| hash(right) == base) {
                    left.clone()
                } else {
                    conflicts.push("notes");
                    left.clone()
                },
            ),
            _ => return Err("The notes are unavailable. Neither copy was changed.".into()),
        };
        let index = |list: &[String]| {
            list.iter()
                .map(|tag| (tag.to_lowercase(), tag.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        let base = index(&self.tags);
        let left = index(&local.tags);
        let right = index(&remote.tags);
        let merged_tags = left
            .keys()
            .chain(right.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|tag| {
                !base.contains_key(*tag) || left.contains_key(*tag) && right.contains_key(*tag)
            })
            .filter_map(|tag| left.get(tag).or_else(|| right.get(tag)).cloned())
            .collect();
        let merged = Self {
            title: field(
                &mut conflicts,
                "title",
                &self.title,
                &local.title,
                &remote.title,
            ),
            stage: field(
                &mut conflicts,
                "stage",
                &self.stage,
                &local.stage,
                &remote.stage,
            ),
            section: field(
                &mut conflicts,
                "project",
                &self.section,
                &local.section,
                &remote.section,
            ),
            completed: field(
                &mut conflicts,
                "completion",
                &self.completed,
                &local.completed,
                &remote.completed,
            ),
            priority: field(
                &mut conflicts,
                "priority",
                &self.priority,
                &local.priority,
                &remote.priority,
            ),
            due: field(
                &mut conflicts,
                "due date",
                &self.due,
                &local.due,
                &remote.due,
            ),
            tags: tags(merged_tags)?,
            body,
        };
        if conflicts == ["notes"] {
            return Err("The notes differ in both apps. Review both copies.".into());
        }
        if let Some(last) = conflicts.pop() {
            let fields = if conflicts.is_empty() {
                last.to_owned()
            } else {
                format!("{} and {last}", conflicts.join(", "))
            };
            return Err(format!(
                "The {fields} changed in both apps. Review both copies before retrying."
            ));
        }
        check_title(&merged.title, merged.stage)?;
        Ok(merged)
    }
}
