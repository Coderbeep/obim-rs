//! Match Obim's parent PDF affordance on a companion note tab. Resolve only
//! physical sibling PDFs within the admitted folder, nearest ancestor first.
use super::*;
use crate::standalone::{chrome::KeyTarget, explorer::Folder, ui::*};
use accesskit::Role;
use std::{path::PathBuf, time::Duration};

#[derive(Default)]
pub(super) struct Parents {
    generation: u64,
    notes: Vec<(EntityId, PathBuf)>,
    files: HashMap<EntityId, Source>,
    scan: Option<Task<()>>,
    timer: Option<(EntityId, Task<()>)>,
    pub(super) shown: Option<EntityId>,
    keyboard: Option<EntityId>,
    focused: bool,
    hovered: [Option<EntityId>; 2],
}

impl Parents {
    pub(super) fn source(&self) -> Option<&Source> {
        self.files.get(&self.shown?)
    }
    fn clear(&mut self) {
        self.timer = None;
        self.shown = None;
        self.focused = false;
        self.hovered = [None, None];
    }
}

fn candidates(note: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    note.ancestors()
        .skip(1)
        .filter(|dir| dir.extension().is_some_and(|ext| ext == "notes"))
        .map(|dir| dir.with_extension(""))
        .filter(|path| super::super::is_pdf(path))
}

fn parent(folder: &Folder, note: &Path) -> Option<Source> {
    // Check the whole companion path. Neither a redirected folder nor a
    // missing note supplies a valid preview, even if the PDF still exists.
    folder.regular(note).ok()?;
    candidates(note).find_map(|file| {
        let handle = folder.regular(&file).ok()?;
        let source = Source::probe(folder.path.join(&file), handle).ok()?;
        folder.check().ok()?;
        Some(source)
    })
}

impl AppView {
    pub(in crate::standalone) fn prepare_pdf_parents(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = self.explorer.folder.clone();
        let notes = self
            .tabs
            .order()
            .filter_map(|id| {
                let path = self.tab_file(id).path.as_deref()?;
                if !path.extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown")
                }) {
                    return None;
                }
                let relative = path.strip_prefix(&folder.as_ref()?.path).ok()?;
                candidates(relative)
                    .next()
                    .map(|_| (id, relative.to_owned()))
            })
            .collect::<Vec<_>>();
        let generation = self.explorer.scan_id;
        let cancel = self.chrome.single()
            || self.tabs.dragging()
            || self.tabs.menu_open()
            || self.explorer.menu_open()
            || self.explorer.opening.is_some()
            || self.chrome.sheet_open()
            || self.busy
            || cx.has_active_drag();
        let keys = (self.chrome.keyboard(w) == Some(KeyTarget::Tabs) && !self.tasks.shown)
            .then_some(self.editor.entity_id());
        let parents = &mut self.pdf.parents;
        if parents.notes != notes || generation != parents.generation {
            parents.generation = generation;
            parents.notes = notes.clone();
            parents.scan = None;
            parents.files.retain(|id, source| {
                notes.iter().any(|(i, note)| {
                    i == id
                        && folder.as_ref().is_some_and(|dir| {
                            candidates(note).any(|p| dir.path.join(p) == source.path)
                        })
                })
            });
            if !notes.is_empty()
                && let Some(folder) = folder
            {
                let check = cx.background_executor().spawn(async move {
                    notes
                        .iter()
                        .filter_map(|(id, note)| parent(&folder, note).map(|p| (*id, p)))
                        .collect::<HashMap<_, _>>()
                });
                parents.scan = Some(cx.spawn(async move |app, cx| {
                    let files = check.await;
                    let _ = app.update(cx, |app, cx| {
                        let parents = &mut app.pdf.parents;
                        parents.scan = None;
                        if parents.files != files {
                            parents.files = files;
                            parents.keyboard = None;
                            cx.notify();
                        }
                    });
                }));
            }
        }
        if cancel
            || parents
                .shown
                .is_some_and(|id| !parents.files.contains_key(&id))
        {
            parents.clear();
        } else if keys != parents.keyboard {
            parents.clear();
            parents.shown = keys.filter(|id| parents.files.contains_key(id));
        }
        parents.keyboard = keys;
    }

    pub(in crate::standalone) fn pdf_parent_label(&self, id: EntityId) -> Option<String> {
        self.pdf
            .parents
            .files
            .get(&id)?
            .path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
    }

    pub(in crate::standalone) fn pdf_parent_hover(
        &mut self,
        id: EntityId,
        inside: bool,
        card: bool,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.pdf.parents;
        if !state.files.contains_key(&id) {
            return;
        }
        // The tab and preview are separate hitboxes. Enter on one can
        // arrive before leave on the other in the same mouse dispatch.
        let slot = &mut state.hovered[usize::from(card)];
        if inside {
            *slot = Some(id);
        } else if *slot == Some(id) {
            *slot = None;
        } else {
            return;
        }
        let hovered = state.hovered[0].or(state.hovered[1]);
        let Some(id) = hovered.or(state.shown) else {
            state.timer = None;
            return;
        };
        let inside = hovered.is_some();
        if state.shown == hovered || (!inside && state.keyboard == Some(id)) {
            state.timer = None;
            return;
        }
        let delay = cx
            .background_executor()
            .timer(Duration::from_millis(if inside { 50 } else { 60 }));
        state.timer = Some((
            id,
            cx.spawn(async move |app, cx| {
                delay.await;
                let _ = app.update(cx, |app, cx| {
                    let parents = &mut app.pdf.parents;
                    if parents.timer.as_ref().is_none_or(|(owner, _)| *owner != id) {
                        return;
                    }
                    parents.timer = None;
                    parents.shown = None;
                    parents.focused = false;
                    if inside && parents.files.contains_key(&id) {
                        parents.shown = Some(id);
                    }
                    cx.notify();
                });
            }),
        ));
    }

    pub(in crate::standalone) fn pdf_parent_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = self.editor.entity_id();
        let state = &mut self.pdf.parents;
        if !state.files.contains_key(&id) {
            return false;
        }
        match key {
            "down" => {
                state.timer = None;
                state.shown = Some(id);
                state.focused = true;
            }
            "up" if state.focused => state.focused = false,
            "escape" if state.shown == Some(id) => state.clear(),
            "enter" | "space" | " " if state.focused && state.shown == Some(id) => {
                self.open_parent(id, w, cx)
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn open_parent(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.pdf.parents.files.get(&id).cloned() else {
            return;
        };
        let shown = self.pdf.parents.shown;
        self.pdf.parents.clear();
        cx.notify();
        if shown != Some(id) || !self.can_change_tab(cx) || self.tabs.position(id).is_none() {
            return;
        }
        let Some(folder) = self.explorer.folder.as_ref() else {
            return;
        };
        let Ok(path) = source.path.strip_prefix(&folder.path) else {
            return;
        };
        if folder.check().is_err() || source.validate().is_err() {
            self.pdf.parents.notes.clear();
            self.refresh_files(w, cx);
            return;
        }
        if let Some(existing) = self.tab_by_path(&source.path) {
            self.select_tab(existing, true, w, cx);
        } else {
            if id != self.editor.entity_id() || self.tasks.shown {
                self.select_tab(id, true, w, cx);
            }
            if self.editor.entity_id() == id {
                self.open_another_tab(path.into(), true, Some(source.stamp.inode()), w, cx);
            }
        }
    }

    pub(in crate::standalone) fn pdf_parent_preview(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let state = &self.pdf.parents;
        let id = state.shown?;
        let source = state.source()?;
        let (pane, index) = if self.tabs.combined() {
            (0, self.tabs.order().position(|tab| tab == id)?)
        } else {
            self.tabs.position(id)?
        };
        let scroll = &self.tabs.panes[pane].scroll;
        let mut bounds = scroll.bounds_for_item(index)?;
        bounds.origin += scroll.offset();
        let strip = scroll.bounds();
        if bounds.right() <= strip.left() || bounds.left() >= strip.right() {
            return None;
        }
        let width = (f32::from(w.viewport_size().width) - 16.).clamp(96., 218.);
        let left = f32::from(bounds.left().max(strip.left()))
            .min(f32::from(w.viewport_size().width) - width - 8.)
            .max(8.);
        let name = self.pdf_parent_label(id)?;
        let image = self.pdf.page(source.stamp, 0, 320);
        let mut thumbnail = div()
            .flex()
            .justify_center()
            .items_center()
            .bg(rgb(p.outside))
            .overflow_hidden()
            .w_full()
            .h(px(136.))
            .rounded(px(5.));
        if let Some(page) = image {
            thumbnail = thumbnail.child(
                img(page.image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        } else {
            thumbnail = thumbnail.child(mask(icons::PDF, p.muted).size(px(28.)));
        }
        Some(
            div()
                .id(("pdf-companion", id.as_u64()))
                .role(Role::Button)
                .aria_label(format!("Open parent PDF {name}"))
                .when(state.focused, |b| b.aria_active_descendant())
                .absolute()
                .left(px(left))
                .top(bounds.bottom())
                .w(px(width))
                .flex()
                .flex_col()
                .p(px(7.))
                .gap(px(5.))
                .occlude()
                .bg(rgb(p.panel))
                .rounded(px(9.))
                .shadow_md()
                .border_1()
                .border_color(rgb(if state.focused { p.accent } else { p.line }))
                .font_family(metrics::FONT)
                .text_color(rgb(p.text))
                .text_size(px(metrics::BODY))
                .cursor_pointer()
                .hover(move |e| e.border_color(rgb(p.ring)))
                .on_hover(cx.listener(move |app, inside: &bool, _, cx| {
                    app.pdf_parent_hover(id, *inside, true, cx)
                }))
                .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                    app.pdf.parents.clear();
                    cx.notify();
                }))
                .on_click(cx.listener(move |app, _, w, cx| app.open_parent(id, w, cx)))
                .child(
                    div()
                        .h(px(25.))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .px(px(4.))
                        .child(icons::pdf_icon(px(16.)))
                        .child(div().min_w_0().flex_1().truncate().child(name)),
                )
                .child(thumbnail),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Folder, Path, parent};
    #[test]
    fn closest_admitted_parent_with_nested_groups_and_redirects() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let folder = Folder::open(&root).unwrap();
        let note = Path::new("Main.pdf.notes/Sub/Inner.PDF.notes/More/Note.md");
        let inner = root.join("Main.pdf.notes/Sub/Inner.PDF");
        let outer = root.join("Main.pdf");
        std::fs::create_dir_all(root.join(note.parent().unwrap())).unwrap();
        std::fs::write(root.join(note), "text").unwrap();
        let bytes = crate::standalone::pdf::fixture::document("Stars", 1, false);
        assert!(parent(&folder, note).is_none());
        std::fs::write(&outer, &bytes).unwrap();
        assert_eq!(parent(&folder, note).unwrap().path, outer);
        std::fs::write(&inner, &bytes).unwrap();
        assert_eq!(parent(&folder, note).unwrap().path, inner);
        std::fs::remove_file(&inner).unwrap();
        std::os::unix::fs::symlink(&outer, &inner).unwrap();
        assert_eq!(parent(&folder, note).unwrap().path, outer);
        std::fs::remove_file(&outer).unwrap();
        assert!(parent(&folder, note).is_none());
    }
}
