//! Selection and highlight actions. A picker is transient and scoped to one
//! reader. Only a swatch, a committed resize or Save comment writes a PDF.
mod recovery;
mod save;
use super::super::{
    geometry::{self, Quad},
    layout::Rect,
    text::{Span, TextPage},
};
use super::*;
use obim_native_editor::{
    Session,
    markdown::{PdfFocus, PdfReference},
    surface::EditorMode,
};
pub(in crate::standalone) use recovery::{CommentTarget, RecoveredComment};

#[derive(Clone, Copy)]
pub(in crate::standalone) enum Tool {
    Copy,
    CopyQuote(uuid::Uuid),
    ReadingNote(uuid::Uuid),
    Color(usize),
    Comment,
    Save,
    Cancel,
    Cycle(bool),
}

pub(super) struct CommentField {
    pub id: uuid::Uuid,
    pub editor: Entity<PlainTextEditor>,
    pub saved: ropey::Rope,
    pub recovered: bool,
    _watch: Subscription,
}

pub(super) struct Picker {
    pub page: usize,
    pub hits: Vec<Highlight>,
    pub origin: Option<PdfFocus>,
    pub active: usize,
    pub boxes: Vec<Quad>,
    pub mapping: Option<(Arc<TextPage>, Span)>,
    pub preparing: Option<Task<()>>,
    pub preview: Option<Span>,
    pub field: Option<CommentField>,
    pub color: Option<usize>,
    pub error: Option<String>,
    pub stale: bool,
    pub(super) token: uuid::Uuid,
    pub(super) prepared: Option<excerpt::Prepared>,
    pub(super) copying: Option<Task<()>>,
    pub(super) queued: Option<Tool>,
    #[cfg(feature = "markdown-check")]
    pub bounds: HitBox,
}

impl Picker {
    pub(super) fn new(page: usize, boxes: Vec<Quad>, hits: Vec<Highlight>, active: usize) -> Self {
        Self {
            page,
            boxes,
            hits,
            active,
            origin: None,
            mapping: None,
            preparing: None,
            preview: None,
            field: None,
            color: None,
            error: None,
            token: uuid::Uuid::new_v4(),
            prepared: None,
            copying: None,
            queued: None,
            #[cfg(feature = "markdown-check")]
            bounds: Default::default(),
            stale: false,
        }
    }

    pub fn recovered(&self) -> bool {
        self.field.as_ref().is_some_and(|field| field.recovered)
    }

    pub fn hit(&self) -> Option<&Highlight> {
        self.hits.get(self.active)
    }

    pub fn color(&self) -> Option<usize> {
        self.color
            .or_else(|| self.hit().map(|h| h.color))
            .or_else(|| self.field.as_ref().map(|_| 0))
    }

    fn reference(&self) -> Option<PdfFocus> {
        if let Some(origin) = &self.origin {
            return Some(origin.clone());
        }
        self.hit()
            .and_then(|h| h.id.reference())
            .filter(|id| {
                self.hits
                    .iter()
                    .filter(|h| h.id.reference().as_ref() == Some(id))
                    .count()
                    == 1
            })
            .map(PdfFocus::Annotation)
            .or_else(|| {
                self.mapping
                    .as_ref()
                    .map(|(text, span)| text.reference(*span))
            })
    }

    pub fn regions(&self) -> std::borrow::Cow<'_, [Quad]> {
        if let (Some((text, _)), Some(span)) = (&self.mapping, self.preview) {
            text.quads(span, true).into()
        } else {
            self.boxes.as_slice().into()
        }
    }

    pub fn handles(&self, layout: &Layout) -> Option<[(f32, f32); 2]> {
        if self.field.is_some() || self.hit().is_none() || self.stale {
            return None;
        }
        let (text, span) = self.mapping.as_ref()?;
        let page = layout.rect(self.page);
        let mut points = text.handles(self.preview.unwrap_or(*span));
        for (x, y) in &mut points {
            *x = page.x + *x * page.w;
            *y = page.y + *y * page.h;
        }
        Some(points)
    }

    pub fn anchor(&self, layout: &Layout) -> Option<Rect> {
        if self.stale {
            return Some(Rect {
                x: 12.,
                y: 18.,
                ..Default::default()
            });
        }
        let mut rect = layout
            .rect(self.page)
            .project(geometry::bounds(&self.boxes)?);
        if rect.y > layout.viewport.height
            || rect.y + rect.h < 0.
            || rect.x > layout.viewport.width
            || rect.x + rect.w < 0.
        {
            self.field.as_ref()?;
            rect = Rect {
                x: 12.,
                y: 18.,
                ..Default::default()
            };
        }
        Some(rect)
    }
}

impl Reader {
    pub(super) fn dismiss_picker(&mut self) {
        if let Some(p) = &mut self.picker
            && p.field.is_some()
        {
            p.preview = None;
            return;
        }
        self.picker = None;
    }

    pub(super) fn invalidate_picker(&mut self) {
        self.dismiss_picker();
        if let Some(p) = &mut self.picker {
            p.stale = true;
            p.preparing = None;
            p.mapping = None;
            p.error = Some("The PDF changed. Copy your draft before closing.".into());
        }
    }

    pub(super) fn editable(&self) -> bool {
        self.error.is_none()
            && self.info.as_ref().is_some_and(|i| i.editable)
            && self
                .picker
                .as_ref()
                .is_none_or(|p| !p.stale && !p.hit().is_some_and(|h| h.locked))
    }

    pub(super) fn comment(&self) -> Option<&Entity<PlainTextEditor>> {
        Some(&self.picker.as_ref()?.field.as_ref()?.editor)
    }

    pub(super) fn handle_at(&self, point: Point<Pixels>) -> Option<bool> {
        if !self.editable() {
            return None;
        }
        let (x, y) = self.local(point);
        self.picker
            .as_ref()?
            .handles(self.layout.as_ref()?)?
            .into_iter()
            .enumerate()
            .map(|(i, (a, b))| (i, (a - x).hypot(b - y)))
            .filter(|(_, d)| *d < 10.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i == 0)
    }
}

impl AppView {
    pub(super) fn pdf_selection_actions(
        &mut self,
        id: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reader) = self.pdf.readers.get(&id) else {
            return;
        };
        if reader.drag.is_some() || reader.comment().is_some() || reader.selection.text.is_empty() {
            return;
        }
        let [mark] = reader.selection.marks.as_slice() else {
            if reader.selection.marks.len() > 1 {
                self.pdf.readers.get_mut(&id).unwrap().passage.notice =
                    Some("Select text on one page to copy a reference or highlight it.".into());
                cx.notify();
            }
            return;
        };
        let boxes = mark
            .rects
            .iter()
            .map(|r| Quad::from_rect(*r))
            .collect::<Vec<_>>();
        self.open_pdf_picker(id, Picker::new(mark.page, boxes, vec![], 0), w, cx);
    }

    pub(super) fn pdf_hit_highlight(
        &mut self,
        id: EntityId,
        point: engine::Point,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(reader) = self.pdf.readers.get(&id) else {
            return false;
        };
        let Some(layout) = &reader.layout else {
            return false;
        };
        if let Some((index, regions)) = &reader.passage.linked
            && *index == point.page
            && regions.iter().any(|r| r.contains(point.x, point.y))
            && let Some(origin) = &reader.passage.focus
            && origin.selection_bounds().is_some()
        {
            let mut picker = Picker::new(*index, regions.clone(), vec![], 0);
            picker.origin = Some(origin.clone());
            self.open_pdf_picker(id, picker, w, cx);
            return true;
        }
        let key = reader.key(layout, point.page);
        let Some(page) = self.pdf.page_for(key) else {
            return false;
        };
        let mut hits = page
            .highlights
            .iter()
            .filter(|h| h.quads.iter().any(|q| q.contains(point.x, point.y)))
            .cloned()
            .collect::<Vec<_>>();
        if hits.is_empty() {
            if let Some(quote) = reader
                .panel
                .notes
                .quotes
                .get(&point.page)
                .and_then(|quotes| {
                    quotes.iter().find(|q| {
                        q.stored.is_none() && q.quads.iter().any(|r| r.contains(point.x, point.y))
                    })
                })
            {
                let mut picker = Picker::new(point.page, quote.quads.clone(), vec![], 0);
                picker.origin = Some(quote.focus.clone());
                self.open_pdf_picker(id, picker, w, cx);
                return true;
            }
            return false;
        }
        let area = |h: &Highlight| {
            h.quads
                .iter()
                .map(|q| {
                    let r = q.bounds();
                    r.w * r.h
                })
                .sum::<f32>()
        };
        hits.sort_by(|a, b| area(a).total_cmp(&area(b)));
        let active = if let Some(PdfFocus::Annotation(id)) = &reader.passage.focus {
            hits.iter()
                .position(|h| h.id.reference().as_ref() == Some(id))
                .unwrap_or_default()
        } else {
            0
        };
        self.open_pdf_picker(
            id,
            Picker::new(point.page, hits[active].quads.clone(), hits, active),
            w,
            cx,
        );
        true
    }

    pub(super) fn open_pdf_picker(
        &mut self,
        id: EntityId,
        mut picker: Picker,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        if reader.comment().is_some() {
            return;
        }
        let page = picker.page;
        let token = picker.token;
        let boxes = picker.boxes.clone();
        let origin = picker.origin.clone();
        let source = reader.source.clone();
        let selected = (origin.is_none() && picker.hit().is_none()).then(|| {
            if reader.selection.text.len() > excerpt::LIMIT {
                String::new()
            } else {
                reader.selection.text.clone()
            }
        });
        let job = self.pdf.worker.run_text(source.clone(), page, move |book| {
            let text = book.text(page)?;
            let span = match origin {
                Some(focus) => Some(book.resolve_passage(page, &text, &focus)?),
                None => text.covered(&boxes),
            };
            Ok(span.map(|range| {
                let prepared = excerpt::Prepared::new(book, page, &text, range, selected);
                ((text, range), prepared)
            }))
        });
        picker.preparing = Some(cx.spawn_in(w, async move |app, cx| {
            let mapping = job.await.ok().flatten();
            let _ = app.update_in(cx, |app, w, cx| {
                let Some(picker) = app
                    .pdf
                    .readers
                    .get_mut(&id)
                    .filter(|r| r.source == source)
                    .and_then(|r| r.picker.as_mut())
                    .filter(|p| p.token == token)
                else {
                    return;
                };
                if let Some((mapping, prepared)) = mapping {
                    picker.mapping = Some(mapping);
                    picker.prepared = prepared;
                }
                picker.preparing = None;
                if let Some(tool) = picker.queued.take()
                    && id == app.editor.entity_id()
                    && (!matches!(tool, Tool::CopyQuote(_) | Tool::ReadingNote(_))
                        || (app.editor.read(cx).has_focus(w) && !app.tasks.shown))
                {
                    app.pdf_tool(id, tool, w, cx);
                }
                cx.notify();
            });
        }));
        reader.picker = Some(picker);
        reader.passage = Passage::default();
        cx.notify();
    }

    pub(super) fn pdf_tool(
        &mut self,
        id: EntityId,
        tool: Tool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || id != self.editor.entity_id() {
            return;
        }
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        if !reader.editable()
            && !matches!(
                tool,
                Tool::Copy
                    | Tool::CopyQuote(_)
                    | Tool::ReadingNote(_)
                    | Tool::Cancel
                    | Tool::Cycle(_)
            )
        {
            return;
        }
        let Some(p) = &mut reader.picker else {
            return;
        };
        if p.stale && !matches!(tool, Tool::Cancel) {
            return;
        }
        if matches!(tool, Tool::CopyQuote(token) | Tool::ReadingNote(token) if token != p.token) {
            return;
        }
        if matches!(tool, Tool::Copy | Tool::CopyQuote(_) | Tool::ReadingNote(_)) {
            reader.panel.copying = None;
            reader.passage.confirmation = None;
        }
        if !matches!(tool, Tool::CopyQuote(_)) {
            p.copying = None;
        }
        if p.preparing.is_some()
            && matches!(
                tool,
                Tool::Copy
                    | Tool::CopyQuote(_)
                    | Tool::ReadingNote(_)
                    | Tool::Color(_)
                    | Tool::Save
            )
        {
            p.queued = Some(tool);
            cx.notify();
            return;
        }
        p.error = None;
        match tool {
            Tool::CopyQuote(token) | Tool::ReadingNote(token) => {
                self.capture_pdf_quote(id, token, matches!(tool, Tool::ReadingNote(_)), w, cx);
                return;
            }
            Tool::Copy => {
                let focus = p.reference();
                let page = p.page;
                let Some(root) = self.explorer.root() else {
                    return;
                };
                let Some(path) = reader
                    .source
                    .path
                    .strip_prefix(root)
                    .ok()
                    .and_then(Path::to_str)
                else {
                    return;
                };
                let Some(link) = PdfReference::passage_link(path, page as u64 + 1, focus.as_ref())
                else {
                    return;
                };
                cx.write_to_clipboard(ClipboardItem::new_string(link));
                if focus.is_none() {
                    reader.passage.notice = Some(
                        "Copied a page link. No portable ID or matching text range was available."
                            .into(),
                    );
                }
                reader.dismiss_picker();
            }
            Tool::Cycle(back) => {
                if p.hits.len() < 2 || p.field.is_some() {
                    return;
                }
                let count = p.hits.len();
                let active = (p.active + if back { count - 1 } else { 1 }) % count;
                let new = Picker::new(
                    p.page,
                    p.hits[active].quads.clone(),
                    std::mem::take(&mut p.hits),
                    active,
                );
                self.open_pdf_picker(id, new, w, cx);
            }
            Tool::Comment => {
                let text = p.hit().map_or("", |h| &h.comment);
                let session = Session::new("pdf-comment".into(), text);
                p.edit_comment(session, None, self.dark, w, cx);
            }
            Tool::Cancel => {
                let comment = p.field.take().is_some();
                if !comment || p.stale {
                    reader.picker = None;
                } else {
                    p.color = None;
                }
                w.focus(&self.editor.focus_handle(cx), cx);
                if comment {
                    self.flush_workspace(&self.workspace_focus(), cx);
                }
            }
            Tool::Color(index) if p.field.is_some() => {
                p.color = Some(index);
                w.focus(&p.field.as_ref().unwrap().editor.focus_handle(cx), cx);
                self.schedule_workspace(cx);
            }
            Tool::Color(index) => self.save_pdf_edit(id, Some(index), None, w, cx),
            Tool::Save => {
                let Some(field) = &p.field else {
                    return;
                };
                if field.editor.read(cx).input.marked().is_some() {
                    return;
                }
                let comment = field.editor.read(cx).input.text();
                let color = p.color.or_else(|| p.hit().is_none().then_some(0));
                if color.is_none() && p.hit().is_some_and(|h| h.comment == comment) {
                    p.field = None;
                    w.focus(&self.editor.focus_handle(cx), cx);
                    self.flush_workspace(&self.workspace_focus(), cx);
                } else {
                    self.save_pdf_edit(id, color, Some(comment), w, cx);
                }
            }
        }
        w.set_window_edited(self.any_dirty(cx));
        cx.notify();
    }
}

#[cfg(all(test, feature = "markdown-check"))]
impl AppView {
    // Host prompt tests don't depend on native page rendering or hit testing.
    pub(in crate::standalone) fn stage_comment(
        &mut self,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PlainTextEditor> {
        let id = self.editor.entity_id();
        let reader = self.pdf.readers.get_mut(&id).unwrap();
        let boxes = vec![Quad::from_rect(Rect {
            x: 0.1,
            y: 0.1,
            w: 0.3,
            h: 0.05,
        })];
        let mut picker = Picker::new(0, boxes, vec![], 0);
        picker.edit_comment(
            Session::new("pdf-comment".into(), text),
            None,
            self.dark,
            w,
            cx,
        );
        let field = picker.field.as_ref().unwrap().editor.clone();
        reader.picker = Some(picker);
        self.schedule_workspace(cx);
        field
    }
}
