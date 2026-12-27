//! A missing file is never a request to delete an Apple reminder. Record
//! the owning UUID before Trash and acknowledge only successful removals.
use super::*;
use state::Deletion;
use std::io;

impl Connection {
    pub(super) fn remap_files(&mut self, map: impl Fn(&Key) -> Option<Key>) -> bool {
        let moved = |path: &mut Key| {
            if let Some(next) = map(path)
                && next != *path
                && state::valid_path(&next)
            {
                *path = next;
                return true;
            }
            false
        };
        let mut changed = false;
        for (uuid, pair) in &mut self.pairs {
            if !pair.deleted && !self.trash.contains_key(uuid) {
                changed |= moved(&mut pair.path);
            }
        }
        if let Some(state::Pending::Export { path, approval, .. }) = &mut self.pending
            && moved(path)
        {
            *approval = None;
            changed = true;
        }
        changed
    }

    pub(super) fn stage_trash(
        &mut self,
        folder: &Folder,
        includes: impl Fn(&Key) -> bool,
        protected: &BTreeSet<Key>,
    ) -> Result<Vec<String>> {
        if let Some(state::Pending::Export { path, .. }) = &self.pending
            && includes(path)
        {
            return Err(format!(
                "Review the interrupted reminder for {} in Settings before moving it to Trash.",
                path.display()
            ));
        }
        let mut staged = vec![];
        for (uuid, pair) in &self.pairs {
            if pair.deleted || !includes(&pair.path) {
                continue;
            }
            if protected.contains(&pair.path) {
                return Err("Save the linked task before moving it to Trash.".into());
            }
            let (_, input) = folder
                .read_bounded_note(&pair.path, None, note::MAX_BYTES as u64)
                .map_err(|e| e.to_string())?;
            let text = input.snapshot().text().to_string();
            let (id, _) = note::reminder_metadata(&text)?;
            if id.as_ref() != Some(uuid) {
                continue;
            }
            self.trash.insert(
                uuid.clone(),
                Deletion {
                    revision: pair.revision.clone(),
                    confirmed: false,
                },
            );
            staged.push(uuid.clone());
        }
        Ok(staged)
    }

    pub(super) fn settle_trash(&mut self, staged: Vec<String>, removed: impl Fn(&Key) -> bool) {
        for uuid in staged {
            if self
                .pairs
                .get(&uuid)
                .is_some_and(|pair| removed(&pair.path))
            {
                if let Some(receipt) = self.trash.get_mut(&uuid) {
                    receipt.confirmed = true;
                }
            } else {
                self.trash.remove(&uuid);
            }
        }
    }
}

impl AppView {
    /// Record Files moves immediately, including while paused. A user can
    /// Trash the moved task before the next background pass runs. The Trash
    /// action still has to verify the UUID at the destination before staging.
    pub(in crate::standalone) fn remap_reminder_files(
        &mut self,
        map: impl Fn(&Key) -> Option<Key>,
    ) {
        let Some(mut state) = self
            .reminders
            .connection
            .clone()
            .filter(|s| s.connected && s.removal.is_none())
        else {
            return;
        };
        if state.remap_files(map) {
            match self
                .reminder_storage()
                .and_then(|store| store.save(&mut state))
            {
                Ok(()) => self.reminders.connection = Some(state),
                Err(error) => self.reminders.error = Some(error),
            }
        }
    }

    pub(in crate::standalone) fn reminder_trash_warning(&self) -> &'static str {
        if self
            .reminders
            .connection
            .as_ref()
            .is_some_and(|state| state.connected)
        {
            " Sync will also remove unchanged paired reminders from Apple Reminders."
        } else {
            ""
        }
    }

    pub(in crate::standalone) fn stage_reminder_trash(
        &mut self,
        includes: impl Fn(&Key) -> bool,
        cx: &App,
    ) -> io::Result<()> {
        self.reminders.staging_trash.clear();
        let Some(mut state) = self
            .reminders
            .connection
            .clone()
            .filter(|state| state.connected)
        else {
            return Ok(());
        };
        let folder = self
            .explorer
            .folder
            .as_ref()
            .ok_or_else(|| io::Error::other("Workspace changed."))?;
        let staged = state
            .stage_trash(folder, includes, &self.protected_reminders(cx))
            .map_err(io::Error::other)?;
        if !staged.is_empty() {
            self.reminder_storage()
                .and_then(|store| store.save(&mut state))
                .map_err(io::Error::other)?;
            self.reminders.connection = Some(state);
            self.reminders.staging_trash = staged;
        }
        Ok(())
    }

    pub(in crate::standalone) fn finish_reminder_trash(
        &mut self,
        removed: impl Fn(&Key) -> bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let staged = std::mem::take(&mut self.reminders.staging_trash);
        if staged.is_empty() {
            return;
        }
        let Some(mut state) = self.reminders.connection.clone() else {
            return;
        };
        state.settle_trash(staged, removed);
        match self
            .reminder_storage()
            .and_then(|store| store.save(&mut state))
        {
            Ok(()) => self.reminders.connection = Some(state),
            Err(error) => self.reminders.error = Some(error),
        }
        self.queue_reminder_sync(w, cx);
    }
}
