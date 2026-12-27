//! Only saved task inputs or provider invalidations should start reconciliation.
use super::{AppView, Reminders, Result, Watch, provider::WatchEvent};
use crate::standalone::explorer::TaskIndex;
use gpui::{prelude::*, *};
use std::{collections::BTreeSet, sync::Arc, time::Duration};

impl Reminders {
    /// Task scans are sorted by path. Timestamps, board order, colors, pins
    /// and unrelated Markdown edits do not affect a reminder or section.
    pub(in crate::standalone) fn inputs_changed(
        &self,
        before: &TaskIndex,
        after: &TaskIndex,
    ) -> bool {
        if !self.enabled() {
            return false;
        }
        let projects = |index: &TaskIndex| {
            index
                .layout
                .projects
                .iter()
                .map(|project| project.name.clone())
                .collect::<BTreeSet<_>>()
        };
        before.skipped != after.skipped
            || before.layout_error != after.layout_error
            || before.notes.len() != after.notes.len()
            || before
                .notes
                .iter()
                .zip(&after.notes)
                .any(|(a, b)| !Arc::ptr_eq(a, b) && (a.path != b.path || a.version != b.version))
            || projects(before) != projects(after)
    }
}

impl AppView {
    pub(in crate::standalone) fn resume_reminders(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.reminders.enabled() {
            return;
        }
        // The host wakes even when the passive EventKit process has failed.
        // Capture neither the window nor the view strongly.
        if self.reminders.wake.is_none() {
            let owner = cx.weak_entity();
            let window = w.window_handle();
            let generation = self.reminders.generation.clone();
            self.reminders.wake = Some(cx.on_system_wake(move |cx| {
                let _ = cx.update_window(window, |_, w, cx| {
                    let _ = owner.update(cx, |app, cx| {
                        if Arc::ptr_eq(&generation, &app.reminders.generation) {
                            app.resume_reminders(w, cx);
                        }
                    });
                });
            }));
        }
        #[cfg(test)]
        if self.reminders.setup_provider.is_some() {
            self.queue_reminder_sync(w, cx);
            return;
        }
        if self.reminders.watcher.is_none() {
            match Watch::start() {
                Ok((watch, events)) => {
                    let generation = self.reminders.generation.clone();
                    let handle = cx.spawn_in(w, async move |app, cx| {
                        while let Ok(event) = events.recv().await {
                            let Ok(true) = app.update_in(cx, |app, w, cx| {
                                app.reminder_watch_event(&generation, event, w, cx)
                            }) else {
                                break;
                            };
                        }
                    });
                    self.reminders.watcher = Some((watch, handle));
                }
                Err(error) => {
                    self.reminders.watch_error = Some(error);
                    self.refresh_provider_settings(cx);
                    cx.notify();
                }
            }
        }
        // A failed watcher must not prevent a manual or activation refresh.
        self.queue_reminder_sync(w, cx);
    }

    pub(super) fn reminder_watch_event(
        &mut self,
        generation: &Arc<()>,
        event: Result<WatchEvent>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !Arc::ptr_eq(generation, &self.reminders.generation) || !self.reminders.enabled() {
            return false;
        }
        match event {
            Ok(WatchEvent::Changed) => (),
            Ok(WatchEvent::Ready) => {
                // Starting the process is not proof that the subscription
                // succeeded. Catch changes between the snapshot and readiness.
                if self.reminders.watch_error.take().is_some() {
                    self.refresh_provider_settings(cx);
                    cx.notify();
                }
            }
            Err(error) => {
                self.reminders.watch_error = Some(error);
                self.reminders.watcher = None;
                self.refresh_provider_settings(cx);
                cx.notify();
                return false;
            }
        }
        self.queue_reminder_sync(w, cx);
        true
    }

    /// Discarding a protected draft can leave the file byte-for-byte unchanged.
    /// Retry once when it is safe, without scheduling sync on each keystroke.
    pub(in crate::standalone) fn resume_saved_reminders(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reminders.blocked_drafts.is_empty() || !self.reminders.enabled() {
            return;
        }
        let protected = self.protected_reminders(cx);
        if !self.reminders.blocked_drafts.is_subset(&protected) {
            self.reminders
                .blocked_drafts
                .retain(|path| protected.contains(path));
            self.queue_reminder_sync(w, cx);
        }
    }

    pub(in crate::standalone) fn queue_reminder_sync(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.reminders.enabled() {
            return;
        }
        if self.reminders.running {
            self.reminders.queued = true;
            return;
        }
        if !self.reminders.pending() {
            cx.notify();
        }
        let generation = self.reminders.generation.clone();
        let wait = cx.background_executor().timer(Duration::from_secs(1));
        self.reminders.debounce = Some(cx.spawn_in(w, async move |app, cx| {
            wait.await;
            let _ = app.update_in(cx, |app, w, cx| {
                if Arc::ptr_eq(&generation, &app.reminders.generation) {
                    app.sync_reminders(w, cx);
                }
            });
        }));
    }
}
