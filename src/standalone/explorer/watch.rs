//! Treat OS events as invalidations. The directory reader, never an event path,
//! decides which entries can be shown. One queued signal covers a whole burst.
use super::{AppView, Folder};
use async_channel::Receiver;
use gpui::{Context, Task, Window};
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Default)]
struct Invalidated {
    all: bool,
    paths: HashSet<PathBuf>,
}

impl Invalidated {
    fn record(&mut self, root: &Path, event: &notify::Result<Event>) {
        if self.all {
            return;
        }
        let Ok(event) = event else {
            self.all = true;
            return;
        };
        if event.need_rescan() || event.paths.is_empty() {
            self.all = true;
            return;
        }
        for path in &event.paths {
            if !path.starts_with(root) || self.paths.len() >= 256 {
                self.all = true;
                break;
            }
            self.paths.insert(path.clone());
        }
    }

    fn includes(&self, path: &Path) -> bool {
        self.all
            || path
                .ancestors()
                .any(|ancestor| self.paths.contains(ancestor))
    }
}

pub(super) struct Changes {
    _watch: RecommendedWatcher,
    events: Receiver<()>,
    changed: Arc<Mutex<Invalidated>>,
}

fn relevant(root: &Path, event: &Event) -> bool {
    if event.need_rescan() {
        return true;
    }
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    event.paths.is_empty()
        || event.paths.iter().any(|path| {
            let Ok(path) = path.strip_prefix(root) else {
                return true;
            };
            if matches!(
                path.to_str(),
                Some(".obim" | ".obim/bookmarks.json" | ".todo" | ".todo/taskboard.json")
            ) {
                return true;
            }
            // Keep ordinary dotfiles visible but skip noise inside hidden directories.
            path.file_name().is_none_or(|name| name != ".DS_Store")
                && !path.parent().is_some_and(|parent| {
                    parent
                        .iter()
                        .any(|name| name.as_encoded_bytes().starts_with(b"."))
                })
        })
}

impl Changes {
    pub fn start(root: &Path) -> notify::Result<Self> {
        let (sender, events) = async_channel::bounded(1);
        let path = root.to_owned();
        let changed = Arc::new(Mutex::new(Invalidated::default()));
        let pending = changed.clone();
        let config = Config::default()
            .with_follow_symlinks(false)
            .with_fsevent_latency(Duration::from_millis(80));
        let mut watcher = RecommendedWatcher::new(
            move |result: notify::Result<Event>| {
                if result.as_ref().is_err()
                    || result.as_ref().is_ok_and(|event| relevant(&path, event))
                {
                    pending.lock().unwrap().record(&path, &result);
                    let _ = sender.try_send(());
                }
            },
            config,
        )?;
        watcher.watch(root, RecursiveMode::Recursive)?;
        Ok(Self {
            _watch: watcher,
            events,
            changed,
        })
    }
}

/// Keep the watcher alive only for the admitted root. If the OS cannot watch
/// this volume, poll just the open directories instead of walking the vault.
pub(super) fn listen(
    folder: Arc<Folder>,
    changes: Option<Changes>,
    w: &mut Window,
    cx: &mut Context<AppView>,
) -> Task<()> {
    cx.spawn_in(w, async move |app, cx| {
        let mut changes = changes;
        loop {
            if let Some(watch) = &changes {
                if watch.events.recv().await.is_err() {
                    changes = None;
                    continue;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(140))
                    .await;
                while watch.events.try_recv().is_ok() {}
            } else {
                cx.background_executor().timer(Duration::from_secs(4)).await;
            }
            let changed = changes
                .as_ref()
                .map(|watch| std::mem::take(&mut *watch.changed.lock().unwrap()));
            if !matches!(
                app.update_in(cx, |app, w, cx| {
                    let panel = &mut app.explorer;
                    if !panel
                        .folder
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(current, &folder))
                    {
                        return false;
                    }
                    app.check_documents(
                        false,
                        |path| {
                            path.starts_with(&folder.path)
                                && changed.as_ref().is_none_or(|set| set.includes(path))
                        },
                        w,
                        cx,
                    );
                    let panel = &mut app.explorer;
                    if panel.refreshing || panel.opening.is_some() {
                        panel.refresh_again = true;
                    } else {
                        app.rescan(false, w, cx);
                    }
                    true
                }),
                Ok(true)
            ) {
                break;
            }
        }
    })
}
