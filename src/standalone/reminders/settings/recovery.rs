//! Read-only review options and guarded changes to the saved connection.
//! Applying a choice never creates, moves or deletes an Apple reminder.
use super::{Connection, Key, Pair, Pending, Result, model, note, state::ExportApproval};
use model::{Shared, Snapshot, key, required};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

pub(super) struct Candidate {
    id: String,
    external: Option<String>,
    revision: String,
    reviewed: ExportApproval,
}

pub(super) enum CreationReview {
    Link(Candidate),
    Ambiguous,
    ProjectUnavailable,
    CreateSeparate(ExportApproval),
}

pub(super) struct LocalTask {
    pub path: Key,
    pub source_hash: String,
    // Computed only for the pending export, using the same conversion as
    // the writer. An unmapped project cannot authorize a separate copy.
    pub current: Option<Shared>,
}

pub(super) const PROJECT_UNAVAILABLE: &str = "The task’s Reminders section is missing or unavailable. Check its fields or temporarily move it to Inbox, then review again and reconnect the project.";

fn candidate_label(row: &Value, snapshot: &Snapshot) -> String {
    let title = row["title"].as_str().unwrap_or("Untitled");
    let mut label = format!("“{title}”");
    if let Some(section) = snapshot.sections.iter().find(|s| row["sectionId"] == s.id) {
        label.push_str(&format!(" in “{}”", section.title));
    }
    if let Some(created) = row["createdAt"]
        .as_str()
        .and_then(|date| chrono::DateTime::parse_from_rfc3339(date).ok())
    {
        let local = created.with_timezone(&chrono::Local);
        label.push_str(&format!(
            " created {}",
            local.format("%b %-d, %Y at %H:%M:%S")
        ));
    } else if let Some(due) = row["dueDate"].as_str() {
        label.push_str(&format!(" due {due}"));
    }
    label
}

pub(super) fn creation_choices(
    state: &Connection,
    snapshot: &Snapshot,
    locals: &BTreeMap<String, LocalTask>,
) -> Result<Vec<(String, CreationReview)>> {
    let Some(Pending::Export {
        uuid,
        path,
        common,
        notes_hash,
        ..
    }) = &state.pending
    else {
        return Err("Review the interrupted reminder again.".into());
    };
    if !state.list.same(&snapshot.list) || !state.connected || state.pairs.contains_key(uuid) {
        return Err("The connection changed. Review the reminder again.".into());
    }
    let local = locals
        .get(uuid)
        .filter(|local| local.path == *path)
        .ok_or("Restore the original task note before reviewing its reminder.")?;
    let reviewed = ExportApproval {
        list_revision: snapshot.metadata_revision.clone(),
        source_hash: local.source_hash.clone(),
    };
    let ids: BTreeSet<_> = state
        .pairs
        .values()
        .map(|pair| pair.native.as_str())
        .collect();
    let external: BTreeSet<_> = state
        .pairs
        .values()
        .filter_map(|pair| pair.external.as_deref())
        .collect();
    let mut candidates = BTreeMap::new();
    // Both sides may have changed since the interruption. Compare items
    // with the original payload AND the one that would be sent today.
    // Each can also appear before the separate section and tags write.
    let mut expected = Vec::new();
    let mut include = |fields: &Shared, notes: Option<String>| {
        let mut full = fields.clone();
        full.body = None;
        let mut public = full.clone();
        public.section = None;
        public.tags.clear();
        expected.push((full, public, notes));
    };
    include(common, notes_hash.clone());
    if let Some(current) = &local.current {
        include(current, current.body.as_deref().map(model::hash));
    }
    let mut allow_separate = true;
    for row in &snapshot.reminders {
        let id = required(row, "id")?;
        let ext = row["externalId"].as_str();
        if ids.contains(id) || ext.is_some_and(|id| external.contains(id)) {
            continue;
        }
        let candidate = Candidate {
            id: id.into(),
            external: ext.map(str::to_owned),
            revision: required(row, "revision")?.into(),
            reviewed: reviewed.clone(),
        };
        let mut label = candidate_label(row, snapshot);
        // A matching title affects display order only. An indistinguishable
        // export requires an explicit link or a rename in Apple Reminders.
        let matches = match Shared::remote(row, false) {
            Ok(fields) => {
                if expected.iter().any(|(full, public, _)| full != public)
                    && fields.section.is_none()
                    && fields.tags.is_empty()
                {
                    label.push_str(", keep Obim project and tags");
                }
                if expected.iter().any(|(full, public, notes)| {
                    (&fields == full || &fields == public)
                        && (!state.notes
                            || notes.is_none()
                            || row["notes"]
                                .as_str()
                                .is_none_or(|value| Some(model::hash(value)) == *notes))
                }) {
                    allow_separate = false;
                }
                expected
                    .iter()
                    .any(|(full, _, _)| key(&fields.title) == key(&full.title))
            }
            Err(_) => {
                allow_separate = false;
                false
            }
        };
        candidates
            .entry((!matches, label))
            .and_modify(|choice| *choice = CreationReview::Ambiguous)
            .or_insert(CreationReview::Link(candidate));
    }
    let mut options = candidates
        .into_iter()
        .map(|((_, label), choice)| (label, choice))
        .collect::<Vec<_>>();
    if allow_separate {
        if local.current.as_ref().is_none_or(|current| {
            current
                .section
                .as_ref()
                .is_some_and(|id| !snapshot.sections.iter().any(|s| s.id == *id))
        }) {
            if options.is_empty() {
                return Err(PROJECT_UNAVAILABLE.into());
            }
            options.push((
                "Resolve the task’s project…".into(),
                CreationReview::ProjectUnavailable,
            ));
            return Ok(options);
        }
        // Keep this on the first page even in a long list.
        options.insert(
            options.len().min(4),
            (
                "Create a separate reminder…".into(),
                CreationReview::CreateSeparate(reviewed),
            ),
        );
    }
    Ok(options)
}

pub(super) fn approve_separate_export(
    state: &mut Connection,
    snapshot: &Snapshot,
    approval: ExportApproval,
    locals: &BTreeMap<String, LocalTask>,
) -> Result<()> {
    let eligible = creation_choices(state, snapshot, locals)?.into_iter().any(
        |(_, choice)| matches!(choice, CreationReview::CreateSeparate(next) if next == approval),
    );
    if eligible
        && let Some(Pending::Export {
            approval: saved, ..
        }) = &mut state.pending
    {
        *saved = Some(approval);
        return Ok(());
    }
    Err("The task or list changed. Review the reminder again.".into())
}

pub(super) fn recover_export(
    state: &mut Connection,
    snapshot: &Snapshot,
    candidate: &Candidate,
    locals: &BTreeMap<String, LocalTask>,
) -> Result<()> {
    const CHANGED: &str = "The reminder changed. Review it again before linking.";
    let Some(Pending::Export {
        uuid,
        path,
        common,
        notes_hash,
        ..
    }) = &state.pending
    else {
        return Err(CHANGED.into());
    };
    let Some(local) = locals.get(uuid).filter(|local| &local.path == path) else {
        return Err("Restore the original task note before linking its reminder.".into());
    };
    if local.source_hash != candidate.reviewed.source_hash
        || snapshot.metadata_revision != candidate.reviewed.list_revision
    {
        return Err("The task or list changed. Review the reminder again.".into());
    }
    if !state.list.same(&snapshot.list) || !state.connected || state.pairs.contains_key(uuid) {
        return Err(CHANGED.into());
    }
    let row = snapshot
        .find(&candidate.id, candidate.external.as_deref())?
        .filter(|row| {
            row["id"] == candidate.id
                && row["calendarId"] == state.list.id
                && row["revision"] == candidate.revision
                && row["externalId"].as_str() == candidate.external.as_deref()
        })
        .ok_or(CHANGED)?;
    if state.pairs.values().any(|pair| {
        pair.native == candidate.id
            || pair
                .external
                .as_ref()
                .is_some_and(|id| Some(id) == candidate.external.as_ref())
    }) {
        return Err("This reminder is already linked to another task.".into());
    }
    let remote = Shared::remote(row, state.notes)?;
    // Preserve the interrupted write as the merge base. Both sides may have
    // changed while the user was deciding which reminder to link.
    let mut base = common.clone();
    if remote.section.is_none() && remote.tags.is_empty() {
        // The metadata step may never have run. Compare against the known
        // public-only state so the next guarded sync fills in the missing
        // metadata instead of moving the task to Inbox and deleting its tags.
        base.section = None;
        base.tags.clear();
    }
    let mut pair = Pair::from_row(path.clone(), row, base)?;
    pair.notes_hash = notes_hash.clone();
    state.pairs.insert(uuid.clone(), pair);
    state.pending = None;
    Ok(())
}

pub(super) const SECTION_CHANGED: &str =
    "The section changed. Review the project again before reconnecting.";

pub(super) enum SectionReview {
    Reconnect { old: String, replacement: String },
    Deletion(String),
}

pub(super) fn section_choices(
    state: &Connection,
    snapshot: &Snapshot,
) -> Result<Vec<(String, SectionReview)>> {
    let mut options = Vec::new();
    let mut blocked = None;
    for (id, project) in &state.sections {
        if snapshot.sections.iter().any(|section| section.id == *id) {
            continue;
        }
        if let Some(section) = snapshot
            .sections
            .iter()
            .find(|s| key(&s.title) == key(project))
        {
            if let Some(owner) = state.sections.get(&section.id) {
                blocked = Some(format!(
                    "The “{project}” section is already linked to “{owner}”."
                ));
                continue;
            }
            if note::normalize(&section.title) != *project {
                blocked = Some(format!(
                    "Rename the section to “{project}” before reconnecting."
                ));
                continue;
            }
            options.push((
                format!("Reconnect “{project}”"),
                SectionReview::Reconnect {
                    old: id.clone(),
                    replacement: section.id.clone(),
                },
            ));
        } else {
            options.push((
                format!("Review deletion of “{project}”…"),
                SectionReview::Deletion(id.clone()),
            ));
        }
    }
    if options.is_empty()
        && let Some(message) = blocked
    {
        return Err(message);
    }
    Ok(options)
}

// Changing a section ID must never move a task, claim another project's
// reminders, or turn a missing Apple reminder into a local cancellation.
pub(super) fn reconnect_section(
    state: &mut Connection,
    snapshot: &Snapshot,
    old: &str,
    replacement: &str,
    locals: &BTreeMap<&str, &str>,
) -> Result<()> {
    state.can_change_scope()?;
    let project = state.sections.get(old).ok_or(SECTION_CHANGED)?;
    if !state.enabled
        || !state.connected
        || !snapshot.list.same(&state.list)
        || state.sections.contains_key(replacement)
        || state.renames.contains_key(old)
        || state.renames.values().any(|name| key(name) == key(project))
        || snapshot.sections.iter().any(|s| s.id == old)
        || !snapshot
            .sections
            .iter()
            .any(|s| s.id == replacement && note::normalize(&s.title) == *project)
    {
        return Err(SECTION_CHANGED.into());
    }
    let mut members = BTreeSet::new();
    for (uuid, pair) in &state.pairs {
        if pair.deleted || pair.common.section.as_deref() != Some(old) {
            continue;
        }
        let Some(row) = snapshot
            .find(&pair.native, pair.external.as_deref())?
            .filter(|row| row["sectionId"] == replacement)
            .filter(|_| {
                locals
                    .get(uuid.as_str())
                    .is_some_and(|name| key(name) == key(project))
            })
        else {
            return Err(format!(
                "Restore the paired tasks and reminders to “{project}” before reconnecting."
            ));
        };
        members.insert(required(row, "id")?);
    }
    if snapshot.reminders.iter().any(|row| {
        row["sectionId"] == replacement && row["id"].as_str().is_none_or(|id| !members.contains(id))
    }) {
        return Err(format!(
            "Move unrelated reminders out of “{project}” before reconnecting."
        ));
    }
    let project = state.sections.remove(old).ok_or(SECTION_CHANGED)?;
    state.sections.insert(replacement.to_owned(), project);
    for pair in state.pairs.values_mut() {
        if !pair.deleted && pair.common.section.as_deref() == Some(old) {
            pair.common.section = Some(replacement.to_owned());
        }
    }
    Ok(())
}
