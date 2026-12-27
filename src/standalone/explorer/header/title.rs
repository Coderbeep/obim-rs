//! The Markdown title is a filename, separate from the note's first line.
//! File identity, link repair and conflict handling stay in the explorer.
use super::*;
use crate::standalone::PlainTextEditor;
use obim_native_editor::{frontmatter::Status, surface::EditorMode};

const SIZE: f32 = 24.;
const HEIGHT: f32 = 34.;

impl AppView {
    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) const NOTE_HEADING_HEIGHT: f32 = 52. + HEIGHT + 12.;

    pub(in crate::standalone::explorer) fn has_note_heading(&self, id: EntityId, cx: &App) -> bool {
        let file = self.tab_file(id);
        file.is_text()
            && file
                .path
                .as_deref()
                .is_some_and(|path| Kind::file(path) == Kind::Note)
            && self.tab_editor(id).read(cx).mode() == EditorMode::Markdown
            && self.daily_date(id).is_none()
    }

    pub(in crate::standalone) fn note_heading(
        &self,
        id: EntityId,
        width: f32,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if !self.has_note_heading(id, cx) {
            return None;
        }
        let file = self.tab_file(id);
        let title = file
            .path
            .as_ref()?
            .file_stem()?
            .to_string_lossy()
            .to_string();
        let col = if self.chrome.single() {
            width.min(696.)
        } else {
            width
        };
        let height = zoom::base(w.viewport_size().height);
        let top = if height < 480. || col < 200. {
            16.
        } else {
            28. + (height * 0.03).clamp(20., 36.)
        };
        let mut line = div()
            .id(("note-heading", id.as_u64()))
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(title.clone())
            .relative()
            .w_full()
            .min_h(px(HEIGHT))
            .pb(px(12.))
            .line_height(px(HEIGHT))
            .font_family(metrics::FONT)
            .font_weight(FontWeight(650.))
            .text_size(px(if col < 108. { 17. } else { SIZE }))
            .text_color(rgb(p.text));
        if let Some(edit) = self
            .explorer
            .creation
            .as_ref()
            .filter(|edit| edit.inline && edit.header == Some(id))
        {
            let field = edit.field.clone();
            let owner = field.entity_id();
            let mut input = row()
                .id(("edit-note-title", id.as_u64()))
                .role(Role::Group)
                .aria_label(format!("Rename {title}"))
                .w_full()
                .h(px(HEIGHT))
                .child(field_content(field).h_full())
                .on_key_down(cx.listener(Self::explorer_key))
                .on_mouse_down_out(cx.listener(move |app, _, w, cx| {
                    if app.explorer.name_field().is_some_and(|field| {
                        field.entity_id() == owner && !field.read(cx).context_menu_open(cx)
                    }) {
                        app.name_key("blur", w, cx);
                    }
                }));
            if let Some(error) = &edit.error {
                line = line.text_color(rgb(p.error));
                input = input
                    .aria_description(error.clone())
                    .tooltip(tip(error.clone(), p))
                    .child(
                        div()
                            .text_size(px(metrics::BODY))
                            .text_color(rgb(p.error))
                            .child("!"),
                    );
            }
            line = line.child(input);
        } else {
            let target = self
                .note_target(id)
                .filter(|target| self.can_rename_target(target, cx));
            let text = StyledText::new(title.clone());
            let layout = text.layout().clone();
            let content = div()
                .id(("note-title", id.as_u64()))
                .w_full()
                .min_h(px(HEIGHT))
                .line_clamp(if col < 108. { 1 } else { 2 })
                .child(text)
                .when(target.is_none(), |el| el.tooltip(tip(title.clone(), p)))
                .when_some(target, |el, target| {
                    el.cursor_text()
                        .role(Role::Button)
                        .aria_label(format!("Rename {title}"))
                        .tooltip(tip(format!("Rename {title}   F2"), p))
                        .on_click(cx.listener(move |app, e: &ClickEvent, w, cx| {
                            let action = if let Some(at) = e.mouse_position() {
                                // The displayed layout also knows the line
                                // breaks of a wrapped title in a split pane.
                                let index =
                                    layout.index_for_position(at).unwrap_or_else(|index| index);
                                NoteAction::RenameAt(index.min(title.len()))
                            } else {
                                NoteAction::Rename
                            };
                            app.run_note_action(target.clone(), action, w, cx);
                        }))
                        .on_context_menu(cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                            app.show_note_menu(id, Some(e.position), w, cx);
                        }))
                });
            line = line.child(content);
        }
        Some(
            div()
                .w_full()
                .pt(px(top))
                .pl(px(PlainTextEditor::markdown_page_inset(col)))
                .pr(px(PlainTextEditor::markdown_end_inset(col)))
                .flex_shrink_0()
                .bg(rgb(PlainTextEditor::markdown_paper(p.dark())))
                .child(line),
        )
    }

    // Enter submits the title and starts writing just past any valid YAML
    // envelope and its separating blank line. Blur keeps the user's caret.
    pub(in crate::standalone::explorer) fn focus_note_body(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.return_to_editor(w, cx);
        self.editor.update(cx, |editor, cx| {
            let mut offset = 0;
            if let Some(parsed) = editor.properties()
                && let Status::Valid { envelope, .. } = &parsed.status
            {
                offset = envelope.range.end;
                let snapshot = editor.input.session.snapshot();
                let body = snapshot.text().byte_slice(offset..);
                offset += match (body.get_byte(0), body.get_byte(1)) {
                    (Some(b'\r'), Some(b'\n')) => 2,
                    (Some(b'\r' | b'\n'), _) => 1,
                    _ => 0,
                };
            }
            editor.go_to_offset(offset, cx);
        });
    }
}
