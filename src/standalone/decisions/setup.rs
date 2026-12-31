//! Device-level model management. Only native startup provides a real install
//! path. Opening Settings, running virtual checks and editing notes do no I/O here.
use super::{AppView, Context, Preferences, install, kev, storage, worker};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(in crate::standalone) const VERSION: &str = "Kev 0.8B v1.0";

pub(in crate::standalone) fn supported() -> bool {
    cfg!(all(target_os = "macos", target_arch = "aarch64")) && objc2::available!(macos = 14.0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::standalone) enum Installation {
    #[default]
    Missing,
    Legacy,
    Outdated,
    Current,
    Broken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::standalone) enum Manage {
    Download,
    Update,
    Remove,
    Cancel,
    Restart,
}

#[derive(Clone, Debug)]
pub(in crate::standalone) struct Progress {
    pub message: String,
    pub fraction: Option<f32>,
    pub cancellable: bool,
}

#[derive(Default)]
pub(in crate::standalone) struct Setup {
    pub installation: Installation,
    pub progress: Option<Progress>,
    pub error: Option<String>,
    pub notice: Option<String>,
    root: Option<PathBuf>,
    cancel: Option<Arc<AtomicBool>>,
}

impl Drop for Setup {
    fn drop(&mut self) {
        if let Some(flag) = &self.cancel {
            flag.store(true, Ordering::Release);
        }
    }
}

impl Preferences {
    fn reconcile(&mut self, installation: Installation) {
        if (installation == Installation::Missing) != self.server {
            // A previously managed setup disappeared (or vice versa). Either
            // provider needs a new opt-in before receiving any note content.
            self.kev = false;
            self.server = false;
        }
    }
}

impl AppView {
    pub(in crate::standalone) fn start_decisions(&mut self, cx: &mut Context<Self>) {
        if let Some(home) = std::env::home_dir() {
            let root = home.join("Library/Application Support/Obim/Kev");
            let (state, runtime) = storage::inspect(&root);
            self.kev_setup.root = Some(root);
            self.kev_setup.installation = state;
            worker::set(runtime);
        }
        self.decisions.reconcile(self.kev_setup.installation);
        self.configure_decisions(cx);
    }

    pub(in crate::standalone) fn configure_decisions(&self, cx: &mut Context<Self>) {
        self.configure_worker(false, cx);
    }

    fn configure_worker(&self, restart: bool, cx: &mut Context<Self>) {
        let prefs = self.decisions;
        let enabled =
            prefs.kev && (prefs.selection || prefs.tags) && (worker::installed() != prefs.server);
        kev::set_enabled(enabled);
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .spawn(async move {
                    if restart {
                        kev::restart()
                    } else {
                        kev::configure()
                    }
                })
                .await;
            let _ = app.update(cx, |app, cx| {
                app.refresh_provider_settings(cx);
                app.refresh_tag_suggestions(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::standalone) fn manage_kev(&mut self, action: Manage, cx: &mut Context<Self>) {
        use Manage::*;
        if let Some(progress) = self.kev_setup.progress.as_mut() {
            if action == Cancel
                && progress.cancellable
                && let Some(flag) = &self.kev_setup.cancel
            {
                flag.store(true, Ordering::Release);
                progress.message = "Cancelling download…".into();
                progress.fraction = None;
                progress.cancellable = false;
                cx.notify();
            }
            return;
        }
        let state = self.kev_setup.installation;
        if action == Cancel || (action == Download) != (state == Installation::Missing) {
            return;
        }
        self.kev_setup.error = None;
        self.kev_setup.notice = None;
        if action == Restart {
            self.configure_worker(true, cx);
            self.refresh_provider_settings(cx);
            cx.notify();
            return;
        }
        let Some(root) = self.kev_setup.root.clone() else {
            self.kev_setup.error = Some("The local application folder is unavailable.".into());
            cx.notify();
            return;
        };
        // Pause any explicitly connected server while its controls are
        // hidden. A failed or cancelled download restores the user's choice.
        if action == Download && self.decisions.server {
            kev::set_enabled(false);
        }
        if action == Remove {
            let next = Preferences {
                kev: false,
                server: false,
                ..self.decisions
            };
            // Persist opt-out first. A crash during cleanup must not route
            // future requests to an independently running HTTP service.
            if self.explorer.store.save("suggestions.json", &next).is_err() {
                self.kev_setup.error =
                    Some("Couldn’t save your preference. Kev was left in place.".into());
                cx.notify();
                return;
            }
            self.decisions = next;
            kev::set_enabled(false);
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        self.kev_setup.cancel = Some(cancelled.clone());
        self.kev_setup.progress = Some(Progress {
            message: if action == Remove {
                "Removing Kev…"
            } else {
                "Preparing download…"
            }
            .into(),
            fraction: None,
            cancellable: action != Remove,
        });
        self.refresh_provider_settings(cx);
        cx.notify();
        let (send, recv) = async_channel::unbounded();
        cx.spawn(async move |app, cx| {
            let task = cx.background_executor().spawn(async move {
                let job = install::Job {
                    cancelled: &cancelled,
                    report: &|progress| {
                        let _ = send.try_send(progress);
                    },
                };
                let result = job.run(&root, state, action);
                let (installation, runtime) = storage::inspect(&root);
                if result.is_err() && (installation != state || runtime != worker::current()) {
                    kev::replace(runtime, None);
                }
                (installation, result)
            });
            while let Ok(progress) = recv.recv().await {
                let _ = app.update(cx, |app, cx| {
                    let cancelling = app
                        .kev_setup
                        .cancel
                        .as_ref()
                        .is_some_and(|flag| flag.load(Ordering::Acquire));
                    if !cancelling {
                        app.kev_setup.progress = Some(progress);
                        cx.notify();
                    }
                });
            }
            let (installed, result) = task.await;
            let _ = app.update(cx, |app, cx| app.finish_kev(action, installed, result, cx));
        })
        .detach();
    }

    fn finish_kev(
        &mut self,
        action: Manage,
        installed: Installation,
        result: Result<Option<String>, String>,
        cx: &mut Context<Self>,
    ) {
        self.kev_setup.progress = None;
        self.kev_setup.cancel = None;
        self.kev_setup.installation = installed;
        match result {
            Ok(notice) => {
                self.kev_setup.notice = notice;
                if action == Manage::Download {
                    self.decisions.kev = true;
                    self.decisions.server = false;
                    if self
                        .explorer
                        .store
                        .save("suggestions.json", &self.decisions)
                        .is_err()
                    {
                        self.kev_setup.error = Some(
                            "Installed Kev, but couldn’t save your preference for next launch."
                                .into(),
                        );
                    }
                }
            }
            Err(error) if error == install::CANCELLED => self.kev_setup.notice = Some(error),
            Err(error) => self.kev_setup.error = Some(error),
        }
        self.decisions.reconcile(installed);
        self.configure_decisions(cx);
        self.refresh_provider_settings(cx);
        self.refresh_tag_suggestions(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_provider_requires_explicit_consent() {
        let mut prefs: Preferences =
            serde_json::from_str(r#"{"selection":true,"tags":true,"kev":true}"#).unwrap();
        prefs.reconcile(Installation::Legacy);
        assert!(prefs.kev && !prefs.server);
        prefs.reconcile(Installation::Missing);
        assert!(!prefs.kev && !prefs.server);
        prefs.kev = true;
        prefs.server = true;
        prefs.reconcile(Installation::Missing);
        assert!(prefs.kev && prefs.server);
        prefs.reconcile(Installation::Broken);
        assert!(!prefs.kev && !prefs.server);
    }

    #[test]
    #[ignore = "downloads the complete pinned Kev runtime into an isolated folder"]
    fn live_install() {
        use super::super::storage::Runtime;
        use crate::standalone::{
            explorer::{Host, Store},
            properties, selection_actions,
        };
        use std::{fs, time::Instant};
        assert!(supported());
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Application Support/Obim/Kev");
        let store = Store::at(&temp.path().join("device"));
        let mut host = Host::new();
        host.update(|app, _, _| {
            app.explorer.store = store.clone();
            app.kev_setup.root = Some(root.clone());
        });
        let run = |host: &mut Host, action| {
            let time = Instant::now();
            let label = match action {
                Manage::Download => "Use local Kev",
                Manage::Update => "Update Kev",
                Manage::Remove => "Remove Kev",
                _ => unreachable!(),
            };
            host.update(|app, w, cx| app.show_provider_settings("Suggestions", label, w, cx));
            host.draw();
            host.keys("enter");
            if action == Manage::Remove {
                host.answer("Remove");
            }
            host.keys("escape");
            host.update(|app, _, _| {
                assert!(app.kev_setup.progress.is_none());
                assert_eq!(app.kev_setup.error, None);
            });
            eprintln!(
                "{action:?} completed in {:.1}s",
                time.elapsed().as_secs_f32()
            );
        };
        run(&mut host, Manage::Download);
        let (Installation::Current, Some(Runtime::Managed(first))) = storage::inspect(&root) else {
            panic!("missing private installation")
        };
        let prefs: Preferences = store.load("suggestions.json");
        assert!(prefs.kev && !prefs.server);
        assert_eq!(kev::status(), kev::Status::Ready);
        // Force a cold, offline restart, with no home-directory data.
        kev::set_enabled(false);
        kev::configure();
        host.update(|app, _, cx| app.manage_kev(Manage::Restart, cx));
        host.draw();
        assert_eq!(kev::status(), kev::Status::Ready);
        selection_actions::check::live_kev(None);
        properties::check::live_kev(None);
        eprintln!("Offline restart, selection and tag inference passed");
        // A cancelled update after staging must leave the live worker and
        // the existing receipt usable, with no second runtime left behind.
        let cancelled = AtomicBool::new(false);
        let job = install::Job {
            cancelled: &cancelled,
            report: &|_| cancelled.store(true, Ordering::Release),
        };
        assert_eq!(
            job.run(&root, Installation::Current, Manage::Update),
            Err(install::CANCELLED.into())
        );
        assert_eq!(
            storage::inspect(&root).1,
            Some(Runtime::Managed(first.clone()))
        );
        assert!(kev::scores("a pear", ["Is it a fruit?"].into_iter()).unwrap()[0] > 0.5);
        let marker = root.join("installed");
        let current = fs::read_to_string(&marker).unwrap();
        fs::write(
            &marker,
            current.replace(super::super::RELEASE, "previous-release"),
        )
        .unwrap();
        assert_eq!(storage::inspect(&root).0, Installation::Outdated);
        host.update(|app, _, _| app.kev_setup.installation = Installation::Outdated);
        run(&mut host, Manage::Update);
        assert!(!first.exists());
        assert_eq!(storage::inspect(&root).0, Installation::Current);
        assert_eq!(kev::status(), kev::Status::Ready);
        assert!(kev::scores("a pear", ["Is it a fruit?"].into_iter()).unwrap()[0] > 0.5);
        run(&mut host, Manage::Remove);
        assert_eq!(storage::inspect(&root), (Installation::Missing, None));
        assert!(
            fs::read_dir(&root)
                .unwrap()
                .all(|e| e.unwrap().file_name() == "setup.lock")
        );
        let prefs: Preferences = store.load("suggestions.json");
        assert!(!prefs.kev && !prefs.server && !worker::installed());
        assert_eq!(kev::status(), kev::Status::Idle);
    }
}
