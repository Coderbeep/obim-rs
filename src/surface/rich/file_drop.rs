//! Both kinds of file drag use the painted note, never the active selection,
//! to find their insertion point. Only an OS drop reads attachment bytes.
use super::*;
use images::Input;
use std::path::{Component, Path};
use std::sync::Arc;

pub(super) struct Hover {
    position: Point<Pixels>,
    _scroll: Task<()>,
}

#[derive(Clone, Copy)]
pub(super) struct Location {
    hit: TextPoint,
    pub edge: Option<bool>,
}

impl Location {
    pub fn range(self) -> Range<usize> {
        self.hit.offset.0..self.hit.offset.0
    }
}

fn workspace_link(path: &Path, nested: bool) -> Option<String> {
    workspace_link_to_section(path, nested, None).map(|(link, _)| link)
}

fn workspace_link_to_section(
    path: &Path,
    nested: bool,
    section: Option<&crate::markdown::Section>,
) -> Option<(String, Option<String>)> {
    let raw = path.to_str()?;
    if raw.len() > 4096
        || raw.contains(['\\', ':'])
        || raw.contains(char::is_control)
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let label = path.file_stem()?.to_str()?;
    let image = Input::file(path).is_some();
    // The folder resolver prefers note-local images. Pin the workspace
    // path when a sibling could shadow the dragged file. A leading www.
    // must also stay local when clicked.
    let web = raw.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("www."));
    let raw = if nested && (image || web) {
        format!("/{raw}")
    } else if web {
        format!("./{raw}")
    } else {
        raw.to_owned()
    };
    Some(resources::file_link_to_section(label, &raw, image, section))
}

impl PlainTextEditor {
    pub const MAX_FILE_DROP: usize = images::MAX_FILES;

    /// Make the same link as dropping this workspace note into another
    /// document. Only use an already indexed selection for a section link.
    /// Also return a literal filename which could shadow the encoded URI.
    /// The caller checks for that file in the workspace on a worker.
    pub fn source_note_link(&self, path: &Path, nested: bool) -> Option<(String, Option<String>)> {
        let selection = self.input.session.selection().bytes();
        let section = self
            .markdown
            .as_ref()
            .and_then(|state| state.doc.as_ref())
            .filter(|doc| {
                !selection.is_empty()
                    && doc.revision == self.input.session.snapshot().revision
                    && doc.source.len() <= 128 * 1024
                    && doc.headings.len() <= 256
                    && path.to_str().is_some_and(resources::allowed_sections)
            })
            .and_then(|doc| {
                doc.sections()
                    .into_iter()
                    .rev()
                    .find(|heading| heading.offset <= selection.start)
            })
            .filter(|heading| heading.slug.len() <= 256);
        workspace_link_to_section(path, nested, section.as_ref())
    }

    fn file_location(&self, p: Point<Pixels>) -> Option<Location> {
        let state = self.markdown.as_ref()?;
        let view = self.viewport.borrow();
        if !self.accepts_files()
            || state.interaction.viewer.is_some()
            || state.interaction.menu.is_some()
            || self.gripping()
            || self.dragging_thumb()
            || self.scrollbar.dragging()
            || !view.bounds?.contains(&p)
            || view.rows.is_empty()
        {
            return None;
        }
        let snapshot = self.input.session.snapshot();
        // Never apply geometry left over from an older revision.
        if self.notified?.0 != snapshot.revision {
            return None;
        }
        let mut edge = self.table_margin(p);
        let mut hit = match edge {
            Some(false) => TextPoint::new(0, Affinity::Right),
            Some(true) => TextPoint::new(snapshot.len_bytes(), Affinity::Left),
            None => view.hit(p),
        };
        if let Some(doc) = &state.doc
            && let Some(header) = &doc.frontmatter
            && hit.offset.0 <= header.end
        {
            hit = TextPoint::new(header.end, Affinity::Right);
            if header.end == doc.source.len() && !doc.source.ends_with(['\n', '\r']) {
                edge = Some(true);
            }
        }
        Some(Location { hit, edge })
    }

    /// The host owns the drag payload. Pass None when leaving a valid target,
    /// including when switching folders or cancelling the drag.
    pub fn preview_file_drop(
        &mut self,
        position: Option<Point<Pixels>>,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // GPUI delivers drag motion to every listener, including those
        // behind a compact sidebar, a modal or an image viewer.
        let Some(p) = position.filter(|&p| {
            self.file_location(p).is_some()
                && self
                    .viewport
                    .borrow()
                    .file_target
                    .as_ref()
                    .is_some_and(|hitbox| hitbox.is_hovered_at(p, w))
        }) else {
            self.leave_drop(cx);
            return false;
        };
        let state = self.markdown.as_mut().unwrap();
        if let Some(hover) = &mut state.file_hover {
            hover.position = p;
        } else {
            // A stationary pointer near the edge must keep scrolling. Retain
            // the pointer, not a byte offset that will move out of the viewport.
            let scroll = cx.spawn(async move |entity, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(40))
                        .await;
                    if !matches!(entity.update(cx, |e, cx| e.scroll_file_drop(cx)), Ok(true)) {
                        break;
                    }
                }
            });
            state.file_hover = Some(Hover {
                position: p,
                _scroll: scroll,
            });
        }
        cx.notify();
        true
    }

    fn scroll_file_drop(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(hover) = self.markdown.as_ref().and_then(|s| s.file_hover.as_ref()) else {
            return false;
        };
        let p = hover.position;
        if !cx.has_active_drag() || self.file_location(p).is_none() {
            self.leave_drop(cx);
            return false;
        }
        let view = self.viewport.borrow();
        let bounds = view.bounds.unwrap();
        let line = view
            .rows
            .iter()
            .find_map(|(&i, row)| row.bounds.contains(&p).then_some(i));
        drop(view);
        if p.y < bounds.top() + px(22.) {
            self.list.scroll_by(-px(HEIGHT));
            cx.notify();
        } else if p.y > bounds.bottom() - px(22.) {
            self.list.scroll_by(px(HEIGHT));
            cx.notify();
        } else if let Some(line) = line {
            self.pan_at_edge(line, p, cx);
        }
        true
    }

    /// True while the editor is showing a file insertion caret.
    pub fn hovering_files(&self) -> bool {
        self.markdown
            .as_ref()
            .is_some_and(|s| s.file_hover.is_some())
    }

    pub fn leave_drop(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.markdown
            && s.file_hover.take().is_some()
        {
            cx.notify();
        }
    }

    pub(in crate::surface) fn paint_drop(&self, w: &mut Window) {
        let Some(state) = &self.markdown else { return };
        let Some(site) = state
            .file_hover
            .as_ref()
            .and_then(|h| self.file_location(h.position))
        else {
            return;
        };
        let view = self.viewport.borrow();
        let position = if let Some(below) = site.edge {
            let row = if below {
                view.rows.last_key_value()
            } else {
                view.rows.first_key_value()
            };
            row.and_then(|(_, row)| {
                let Content::Rich(content) = &row.content else {
                    return None;
                };
                Some(row.bounds.origin + content.margin_caret(below))
            })
        } else {
            view.position(site.hit)
        };
        if let Some(p) = position {
            w.paint_quad(
                fill(rect(p, -1., 0., 3., 22.), rgb(state.palette.link)).corner_radii(px(1.5)),
            );
        }
    }

    /// Restore pointer hit testing for native drops immediately after
    /// keyboard navigation, including drops on non-text document surfaces.
    pub fn track_file_drag(e: &DragMoveEvent<ExternalPaths>, w: &mut Window, cx: &mut App) {
        // GPUI translates FileDrop to mouse events *after* updating input
        // modality. Immediately after typing, on_drop would see no hovered
        // hitbox. Replay the first move once, outside the current dispatch,
        // so GPUI still decides which visible drop target gets the files.
        if w.last_input_was_keyboard() {
            let motion = e.event.clone();
            w.defer(cx, move |w, cx| {
                if w.last_input_was_keyboard()
                    && cx.has_active_drag()
                    && w.mouse_position() == motion.position
                {
                    w.dispatch_event(PlatformInput::MouseMove(motion), cx);
                }
            });
        }
    }

    pub(in crate::surface) fn file_drag(
        &mut self,
        e: &DragMoveEvent<ExternalPaths>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        Self::track_file_drag(e, w, cx);
        let count = e.drag(cx).0.len();
        self.preview_file_drop(
            (1..=images::MAX_FILES)
                .contains(&count)
                .then_some(e.event.position),
            w,
            cx,
        );
    }

    pub(in crate::surface) fn drop_files(
        &mut self,
        files: &ExternalPaths,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_drop(cx);
        let Some(site) = self.file_location(w.mouse_position()) else {
            return;
        };
        if files.0.is_empty() {
            return;
        }
        let inputs = files
            .0
            .iter()
            .take(images::MAX_FILES + 1)
            .cloned()
            .map(Input::Dropped)
            .collect();
        self.focus(w, cx);
        self.import_files(inputs, Some(site), cx);
    }

    /// Insert references to files the host has verified under its selected
    /// root. Never import or move the originals. Undo restores all selections.
    pub fn drop_file_links(
        &mut self,
        root: &Path,
        paths: &[Arc<Path>],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_drop(cx);
        let Some(site) = self.file_location(w.mouse_position()) else {
            return;
        };
        if paths.is_empty() || paths.len() > Self::MAX_FILE_DROP {
            return;
        }
        let base = self
            .markdown
            .as_ref()
            .unwrap()
            .cache
            .borrow()
            .assets
            .base
            .clone();
        if base.as_ref().is_some_and(|dir| !dir.starts_with(root)) {
            self.error = "Save this note in the open folder to link its files.".into();
            cx.notify();
            return;
        }
        let nested = base.as_deref().is_some_and(|dir| dir != root);
        let Some(links) = paths
            .iter()
            .map(|path| workspace_link(path, nested))
            .collect::<Option<Vec<_>>>()
        else {
            self.error =
                "One of these filenames can’t be represented by a local Markdown link.".into();
            cx.notify();
            return;
        };
        let cell = !self.is_source_mode() && site.edge.is_none() && self.in_cell(&site.range());
        if base.is_none() {
            // An untitled note has no parent yet. Resolve these references
            // from the chosen folder until Save supplies the real note path.
            self.set_resource_base(Some(root.to_owned()), cx);
        }
        self.focus(w, cx);
        if let Err(error) =
            self.insert_file_text(site.range(), cell, site.edge, links.join("\n"), true, cx)
        {
            self.error = error.to_string();
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Markdown, Path, Session, workspace_link};

    #[test]
    fn explorer_paths_are_links_or_embeds_with_literal_labels() {
        for (file, expected) in [
            ("notes/plan.md", "[plan](notes/plan.md)"),
            ("assets/diagram.png", "![diagram](assets/diagram.png)"),
            ("a.b.pdf", "[a.b](a.b.pdf)"),
            ("archive.zip", "[archive](archive.zip)"),
            ("Images/雪 (v2).JPEG", "![雪 (v2)](<Images/雪 (v2).JPEG>)"),
            ("a [b]&c.md", r"[a \[b\]&c](<a \[b\]\&c.md>)"),
            ("Case #1?.md", "[Case #1?](<Case %231%3F.md>)"),
            ("100%25.md", "[100%25](100%25.md)"),
            ("100%25.pdf", "[100%25](100%2525.pdf)"),
            ("www.example.md", "[www.example](./www.example.md)"),
            (
                "not-previewable.psd",
                "[not-previewable](not-previewable.psd)",
            ),
            ("readme", "[readme](readme)"),
        ] {
            let link = workspace_link(Path::new(file), false).unwrap();
            assert_eq!(link, expected);
            let doc = Markdown::parse(&Session::new("test".into(), &link).snapshot());
            assert!(doc.spans.iter().any(|span| {
                matches!(span.kind, crate::markdown::Kind::Link { image, .. } if image == expected.starts_with('!'))
                    && span.range == (0..link.len())
            }), "{file}: {link}");
        }
        assert_eq!(
            workspace_link(Path::new("x.png"), true).as_deref(),
            Some("![x](/x.png)")
        );
        assert_eq!(
            workspace_link(Path::new("www.example.md"), true).as_deref(),
            Some("[www.example](/www.example.md)")
        );
        for file in [
            "",
            "/tmp/file.md",
            "../file",
            "a/../b",
            "a\nb.md",
            "data:x",
            r"a\b",
        ] {
            assert!(workspace_link(Path::new(file), false).is_none(), "{file}");
        }
    }
}
