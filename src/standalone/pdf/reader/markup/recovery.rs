//! A recovery record belongs to a comment field, even when two readers share
//! one PDF. Only the original edition can accept the recovered annotation.
use super::*;
use crate::standalone::pdf::annotations::{COLORS, Identity};
use obim_native_editor::Snapshot;
use ropey::Rope;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::standalone) struct CommentTarget {
    source: Source,
    page: usize,
    boxes: Vec<Quad>,
    hit: Option<(Identity, usize)>,
    color: Option<usize>,
    stale: bool,
}

impl CommentTarget {
    pub(in crate::standalone) fn detach(&mut self) {
        self.stale = true;
        self.boxes.clear();
    }
}

pub(in crate::standalone) struct RecoveredComment {
    pub id: Uuid,
    pub target: CommentTarget,
    pub saved: Rope,
    pub session: Session,
}

impl Picker {
    pub(super) fn edit_comment(
        &mut self,
        session: Session,
        recovered: Option<Uuid>,
        dark: Option<bool>,
        w: &mut Window,
        cx: &mut Context<AppView>,
    ) {
        let saved = Rope::from_str(self.hit().map_or("", |h| h.comment.as_str()));
        let editor = cx.new(|cx| {
            let mut e = PlainTextEditor::markdown(session, None, w, cx);
            e.set_mode(EditorMode::PlainText, cx);
            e.set_host_handles_escape(true);
            e.set_dark_mode(dark, cx);
            if recovered.is_none() {
                e.focus(w, cx);
            }
            e
        });
        let watch = cx.observe_in(&editor, w, |app, _, w, cx| {
            w.set_window_edited(app.any_dirty(cx));
            app.schedule_workspace(cx);
            cx.notify();
        });
        self.field = Some(CommentField {
            id: recovered.unwrap_or_else(Uuid::new_v4),
            editor,
            saved,
            recovered: recovered.is_some(),
            _watch: watch,
        });
    }
}

impl Host {
    pub(in crate::standalone) fn comment_image(
        &self,
        id: EntityId,
        source: &Source,
        cx: &App,
    ) -> Option<(CommentTarget, Rope, Snapshot)> {
        let reader = self.readers.get(&id)?;
        let picker = reader.picker.as_ref()?;
        let field = picker.field.as_ref()?;
        let hit = picker.hit();
        // Files can flush the new path before the next render relocates
        // the reader. A change of edition must remain stale across restarts.
        let moved =
            reader.source.path != source.path && reader.source.stamp.same_revision(source.stamp);
        let target = CommentTarget {
            source: source.clone(),
            page: picker.page,
            boxes: if picker.boxes.len() <= obim_pdf::MAX_QUADS {
                picker.boxes.clone()
            } else {
                Vec::new()
            },
            hit: hit.map(|h| (h.id, h.color)),
            color: picker.color,
            stale: picker.stale || (reader.source != *source && !moved),
        };
        Some((
            target,
            field.saved.clone(),
            field.editor.read(cx).input.session.snapshot(),
        ))
    }
}

impl AppView {
    pub(in crate::standalone) fn restore_pdf_comment(
        &mut self,
        id: EntityId,
        source: &Source,
        comment: RecoveredComment,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = comment.target;
        let stale = target.stale
            || target.source != *source
            || target.color.is_some_and(|c| c >= COLORS.len())
            || target.hit.is_some_and(|(_, c)| c >= COLORS.len())
            || target.boxes.len() > obim_pdf::MAX_QUADS
            || !target.boxes.iter().all(|q| q.valid())
            || geometry::bounds(&target.boxes).is_none();
        let hit = target.hit.map(|(id, color)| Highlight {
            id,
            color,
            quads: target.boxes.clone(),
            comment: comment.saved.to_string(),
            visible: true,
            locked: false,
        });
        let mut picker = Picker::new(target.page, target.boxes, hit.into_iter().collect(), 0);
        picker.color = target.color;
        picker.edit_comment(comment.session, Some(comment.id), self.dark, w, cx);
        let mut reader = Reader::new(source.clone());
        reader.picker = Some(picker);
        if stale {
            reader.invalidate_picker();
        }
        self.pdf.readers.insert(id, reader);
    }
}
