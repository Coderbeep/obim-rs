use crate::*;
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug)]
pub struct WorkspaceToken {
    owner: Arc<()>,
    generation: u64,
}

#[derive(Clone, Debug)]
pub enum HostEvent {
    Content { snapshot: Snapshot, commit: Commit },
    Selection(Selection),
    Permission(bool),
    Replaced(Snapshot),
    Renamed(PathBuf),
    Disposed,
}
/// Fake host only: path and saved disk version are independent of text revision.
/// No disk I/O, autosave, synchronization, or workspace migration is performed.
pub struct MemoryHost {
    session: Session,
    workspace_owner: Arc<()>,
    workspace_generation: u64,
    path: PathBuf,
    saved_disk_version: Option<String>,
    events: Vec<HostEvent>,
}
impl MemoryHost {
    pub fn new(id: DocumentId, path: impl Into<PathBuf>, text: &str) -> Self {
        Self {
            session: Session::new(id, text),
            workspace_owner: Arc::new(()),
            workspace_generation: 0,
            path: path.into(),
            saved_disk_version: None,
            events: Vec::new(),
        }
    }
    pub fn workspace_token(&self) -> WorkspaceToken {
        WorkspaceToken {
            owner: self.workspace_owner.clone(),
            generation: self.workspace_generation,
        }
    }
    pub fn accepts_workspace(&self, token: &WorkspaceToken) -> bool {
        !self.session.is_disposed()
            && Arc::ptr_eq(&self.workspace_owner, &token.owner)
            && self.workspace_generation == token.generation
    }
    /// Cancel workspace-owned pending work without changing text or disk version.
    pub fn invalidate_workspace(&mut self) -> Result<(), EditorError> {
        if self.session.is_disposed() {
            return Err(EditorError::Disposed);
        }
        self.workspace_generation = self
            .workspace_generation
            .checked_add(1)
            .ok_or(EditorError::Overflow)?;
        Ok(())
    }
    pub fn session(&self) -> &Session {
        &self.session
    }
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
    pub fn saved_disk_version(&self) -> Option<&str> {
        self.saved_disk_version.as_deref()
    }
    pub fn mark_saved(&mut self, disk_version: String) -> Result<(), EditorError> {
        if self.session.is_disposed() {
            return Err(EditorError::Disposed);
        }
        self.saved_disk_version = Some(disk_version);
        Ok(())
    }
    pub fn drain_events(&mut self) -> Vec<HostEvent> {
        std::mem::take(&mut self.events)
    }
    fn publish(&mut self, commit: &Commit) {
        if commit.before_revision != commit.after_revision {
            self.events.push(HostEvent::Content {
                snapshot: self.session.snapshot(),
                commit: commit.clone(),
            });
        }
        self.events.push(HostEvent::Selection(commit.selection));
    }
    pub fn apply(&mut self, tx: Transaction) -> Result<Commit, EditorError> {
        let commit = self.session.apply(tx)?;
        self.publish(&commit);
        Ok(commit)
    }
    pub fn select(&mut self, expected: Revision, selection: Selection) -> Result<(), EditorError> {
        self.session.select(expected, selection)?;
        self.events.push(HostEvent::Selection(selection));
        Ok(())
    }
    pub fn cancel_history_group(&mut self, group: GroupId) -> Result<Option<Commit>, EditorError> {
        let commit = self.session.cancel_history_group(group)?;
        if let Some(c) = &commit {
            self.publish(c);
        }
        Ok(commit)
    }
    pub fn undo(&mut self) -> Result<Option<Commit>, EditorError> {
        let commit = self.session.undo()?;
        if let Some(c) = &commit {
            self.publish(c);
        }
        Ok(commit)
    }
    pub fn redo(&mut self) -> Result<Option<Commit>, EditorError> {
        let commit = self.session.redo()?;
        if let Some(c) = &commit {
            self.publish(c);
        }
        Ok(commit)
    }
    pub fn close_history_group(&mut self) {
        self.session.close_history_group();
    }
    pub fn set_read_only(&mut self, value: bool) -> Result<(), EditorError> {
        self.session.set_read_only(value)?;
        self.events.push(HostEvent::Permission(value));
        Ok(())
    }
    pub fn rename(&mut self, path: impl Into<PathBuf>) -> Result<(), EditorError> {
        if self.session.is_disposed() {
            return Err(EditorError::Disposed);
        }
        self.path = path.into();
        self.events.push(HostEvent::Renamed(self.path.clone()));
        Ok(())
    }
    pub fn replace_document(&mut self, id: DocumentId, text: &str) -> Result<(), EditorError> {
        self.session.replace_document(id, text)?;
        self.saved_disk_version = None;
        self.events
            .push(HostEvent::Replaced(self.session.snapshot()));
        Ok(())
    }
    pub fn dispose(&mut self) {
        if !self.session.is_disposed() {
            self.session.dispose();
            self.events.push(HostEvent::Disposed);
        }
    }
}
