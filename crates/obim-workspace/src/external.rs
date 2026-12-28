//! Decisions about a verified external version. Hosts recheck the document
//! identity, baseline, revision and pending input before accepting an update.
use obim_core::{Snapshot, ViewChange, reconcile};
use ropey::Rope;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Recovery {
    Draft,
    Conflict,
    Changed,
    Unavailable,
    Attachments,
    Detached(String),
}

/// A recovered draft is clean when it matches the baseline. Unresolved
/// conflicts and unpublished attachments require attention even on equal text.
pub fn dirty(note: &Snapshot, saved: &Rope, recovery: Option<&Recovery>) -> bool {
    matches!(
        recovery,
        Some(
            Recovery::Conflict
                | Recovery::Changed
                | Recovery::Unavailable
                | Recovery::Attachments
                | Recovery::Detached(_)
        )
    ) || (!note.text().is_instance(saved) && note.text() != saved)
}

/// Only Accept supplies a new saved baseline. The optional change can be
/// delivered to every live view without becoming a local undo operation.
pub enum Update {
    Ignore,
    Unavailable,
    Conflict,
    Accept {
        base: Rope,
        change: Option<ViewChange>,
        recovery: Option<Recovery>,
    },
}

/// Compare an open snapshot, its last saved text and the newly observed text.
/// None denotes an unavailable file. Validate only newly combined documents,
/// and check attachment publication only when the text would otherwise be clean.
pub fn plan(
    before: &Snapshot,
    base: &Rope,
    recovery: Option<&Recovery>,
    remote: Option<&str>,
    validate: impl FnOnce(&str, &str) -> bool,
    pending_attachments: impl FnOnce(&Snapshot) -> bool,
) -> Update {
    let Some(remote) = remote else {
        return Update::Unavailable;
    };
    let accept = |changed_base: Option<Rope>, change: Option<ViewChange>| {
        let current = change.as_ref().map_or(before, ViewChange::snapshot);
        let recovery = if changed_base.is_some() {
            matches!(recovery, Some(Recovery::Draft | Recovery::Conflict))
                .then_some(Recovery::Draft)
        } else {
            pending_attachments(current).then_some(Recovery::Attachments)
        };
        // Clean editors and their saved baseline should share the same rope.
        let base = changed_base.unwrap_or_else(|| current.text().clone());
        Update::Accept {
            base,
            change,
            recovery,
        }
    };

    let local = before.text();
    let issue = matches!(
        recovery,
        Some(Recovery::Conflict | Recovery::Changed | Recovery::Unavailable)
    );
    if remote == base {
        return if issue {
            accept((local != base).then(|| base.clone()), None)
        } else {
            Update::Ignore
        };
    }
    if remote == local {
        return accept(None, None);
    }
    // Never reinterpret a previously unresolved draft as a clean reload.
    if recovery == Some(&Recovery::Conflict) {
        return Update::Conflict;
    }
    let text = local.to_string();
    let merged;
    let next = if local == base && !issue {
        remote
    } else {
        if local == base && recovery == Some(&Recovery::Changed) {
            return Update::Conflict;
        }
        let base = base.to_string();
        let Some(result) =
            reconcile::merge(&base, &text, remote, |combined| validate(&base, combined))
        else {
            return Update::Conflict;
        };
        merged = result;
        &merged
    };
    let change = if next == text {
        None
    } else {
        let edits = reconcile::edits(&text, next);
        let Ok(change) = ViewChange::from_external(before.clone(), &edits) else {
            return Update::Conflict;
        };
        Some(change)
    };
    accept((next != remote).then(|| Rope::from_str(remote)), change)
}
