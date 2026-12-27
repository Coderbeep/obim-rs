//! Website thumbnails are requested by their own button. Following a link,
//! projecting the Links panel and jumping to its source never call fetch.
#[cfg(feature = "markdown-check")]
pub(super) mod check;
mod preview;
mod request;
#[cfg(any(test, feature = "markdown-check"))]
mod simulated;
#[cfg(test)]
mod tests;

use super::*;
use accesskit::Role;
use obim_native_editor::file_type::FileType;
use request::{Curl, Request, Transport, website};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use uuid::Uuid;

const MAX_PENDING: usize = 20;
const MAX_ENTRIES: usize = 100;

#[derive(Clone, PartialEq, Eq)]
struct Owner {
    editor: EntityId,
    document: Uuid,
    revision: Revision,
    path: Option<PathBuf>,
}

struct Loading {
    request: Arc<Request>,
    _job: Task<()>,
    _timeout: Task<()>,
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.request.cancel();
    }
}

enum Status {
    Loading(Loading),
    Loaded(Arc<RenderImage>),
    Failed,
}

struct Entry {
    id: u64,
    status: Status,
}

pub(super) struct State {
    owner: Option<Owner>,
    entries: BTreeMap<usize, Entry>,
    next_id: u64,
    transport: Arc<dyn Transport>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            owner: None,
            entries: Default::default(),
            next_id: 0,
            transport: Arc::new(Curl),
        }
    }
}

impl State {
    /// Scope every request and image to a single mounted document revision.
    /// Drop releases the worker and cancels any in-flight network operation.
    fn bind(&mut self, next: Option<Owner>, w: &mut Window) {
        if self.owner != next {
            for (_, entry) in std::mem::take(&mut self.entries) {
                if let Status::Loaded(image) = entry.status {
                    let _ = w.drop_image(image);
                }
            }
            self.owner = next;
        }
    }

    fn reserve(&mut self, index: usize, w: &mut Window) -> Option<u64> {
        if self
            .entries
            .get(&index)
            .is_some_and(|e| !matches!(e.status, Status::Failed))
        {
            return None;
        }
        if self.entries.len() >= MAX_ENTRIES && !self.entries.contains_key(&index) {
            let (&oldest, _) = self
                .entries
                .iter()
                .filter(|(_, entry)| !matches!(entry.status, Status::Loading(_)))
                .min_by_key(|(_, entry)| entry.id)?;
            if let Status::Loaded(image) = self.entries.remove(&oldest)?.status {
                let _ = w.drop_image(image);
            }
        }
        self.next_id += 1;
        Some(self.next_id)
    }

    pub(super) fn icon(
        &self,
        target: Target,
        item: &model::Row,
        p: Palette,
        cx: &Context<AppView>,
    ) -> AnyElement {
        let Detail::Link {
            destination,
            image,
            wiki,
            ..
        } = &item.detail
        else {
            unreachable!("only link rows have a website icon")
        };
        let label = &item.label;
        let tile = view::link_tile(p);
        if *image || *wiki || website(destination).is_none() {
            let path = destination.split(['?', '#']).next().unwrap_or_default();
            let icon = if *image {
                icons::IMAGE
            } else if !path.is_empty()
                && (*wiki
                    || !model::has_scheme(path)
                        && FileType::of(path.as_ref()) == FileType::Markdown)
            {
                icons::FILE_TEXT
            } else {
                icons::LINK
            };
            return tile
                .child(mask(icon, p.muted).size(px(18.)))
                .into_any_element();
        }
        let status = self.entries.get(&target.index).map(|entry| &entry.status);
        let (action, help, enabled) = match status {
            Some(Status::Loading(_)) => ("Loading", "Loading website preview…", false),
            Some(Status::Loaded(_)) => ("Loaded", "Website preview", false),
            Some(Status::Failed) => ("Retry", "Preview unavailable. Click to retry.   P", true),
            None => ("Load", "Load preview (contacts this website)   P", true),
        };
        let tile = tile
            .id("load-website-preview")
            .role(Role::Button)
            .aria_label(format!("{action} preview for {label}"))
            .on_click_if(
                enabled,
                cx.listener(move |app, _, w, cx| {
                    cx.stop_propagation();
                    app.inspector_action(target, Action::Preview, w, cx);
                }),
            )
            .tooltip(tip(help, p))
            .when(enabled, |el| el.hover(move |el| el.bg(rgb(p.line))))
            // A loaded preview is still useful at full contrast.
            .when(!enabled, |el| el.opacity(1.));
        match status {
            Some(Status::Loaded(image)) => tile.child(
                img(image.clone())
                    .size_full()
                    .rounded(px(metrics::CONTROL_RADIUS)),
            ),
            Some(Status::Loading(_)) => tile.text_color(rgb(p.muted)).child("…"),
            Some(Status::Failed) => tile.child(mask(icons::REFRESH, p.muted)),
            None => tile.child(mask(icons::LINK, p.muted).size(px(18.))),
        }
        .into_any_element()
    }
}

impl AppView {
    fn website_owner(&self) -> Option<Owner> {
        let state = &self.inspector;
        if !state.visible
            || state.calendar_only
            || state.backlinks.incoming
            || !state.settings.shows(Tab::Links)
        {
            return None;
        }
        Some(Owner {
            editor: state.owner?,
            document: self.file.id,
            path: self.file.path.clone(),
            revision: state.doc.as_ref()?.revision,
        })
    }

    pub(super) fn prepare_website_previews(&mut self, w: &mut Window) {
        self.inspector.web.bind(self.website_owner(), w);
    }

    pub(super) fn load_website_preview(
        &mut self,
        target: Target,
        destination: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chrome.sheet_open() || self.external.reviewing() || self.calendar.modal() {
            return;
        }
        let Some(url) = website(destination) else {
            return;
        };
        let Some(owner) = self
            .website_owner()
            .filter(|o| o.editor == target.owner && o.revision == target.revision)
        else {
            return;
        };
        let state = &mut self.inspector.web;
        state.bind(Some(owner.clone()), w);
        let Some(id) = state.reserve(target.index, w) else {
            return;
        };
        if state
            .entries
            .values()
            .filter(|e| matches!(&e.status, Status::Loading(job) if !job.request.stopped()))
            .count()
            >= MAX_PENDING
        {
            state.entries.insert(
                target.index,
                Entry {
                    id,
                    status: Status::Failed,
                },
            );
            self.inspector.error = Some((
                Tab::Links,
                "Too many previews are loading. Try again shortly.",
            ));
            cx.notify();
            return;
        }
        let request = Arc::new(Request::new());
        let worker = request.clone();
        let transport = state.transport.clone();
        let timeout = cx.spawn(async move |app, cx| {
            cx.background_executor().timer(request::TIMEOUT).await;
            let _ = app.update(cx, |app, cx| {
                if let Some(entry) = app.inspector.web.entries.get_mut(&target.index)
                    && entry.id == id
                    && matches!(entry.status, Status::Loading(_))
                {
                    // This also drops the task and signals the active worker.
                    // A timed-out job cannot publish over an explicit retry.
                    entry.status = Status::Failed;
                    cx.notify();
                }
            });
        });
        let job = cx.spawn_in(w, async move |app, cx| {
            let image = cx
                .background_executor()
                .spawn(async move {
                    if worker.stopped() {
                        return None;
                    }
                    preview::load(&*transport, url, &worker)
                })
                .await;
            let _ = app.update(cx, |app, cx| {
                if app.website_owner().as_ref() != Some(&owner)
                    || app.editor.entity_id() != owner.editor
                    || app.editor.read(cx).input.session.snapshot().revision != owner.revision
                {
                    return;
                }
                let Some(entry) = app
                    .inspector
                    .web
                    .entries
                    .get_mut(&target.index)
                    .filter(|entry| entry.id == id && matches!(entry.status, Status::Loading(_)))
                else {
                    return;
                };
                entry.status = if let Some(pixels) = image {
                    Status::Loaded(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
                } else {
                    Status::Failed
                };
                cx.notify();
            });
        });
        state.entries.insert(
            target.index,
            Entry {
                id,
                status: Status::Loading(Loading {
                    request,
                    _job: job,
                    _timeout: timeout,
                }),
            },
        );
        cx.notify();
    }
}
