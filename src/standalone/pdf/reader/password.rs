//! An unlock prompt belongs to a single reader and the exact file revision
//! that requested it. The field has no connection to workspace text editors.
use super::*;
use accesskit::Role;
use obim_native_editor::ui::{Palette, tool_button};
mod field;
use field::Field;

struct Entry {
    field: Entity<Field>,
    submit: FocusHandle,
    cancel: FocusHandle,
    _watch: Subscription,
}

impl Entry {
    fn new(cx: &mut Context<AppView>) -> Self {
        let field = cx.new(|cx| Field::new(cx));
        let watch = cx.observe(&field, |_, _, cx| cx.notify());
        Self {
            field,
            submit: cx.focus_handle(),
            cancel: cx.focus_handle(),
            _watch: watch,
        }
    }

    fn cycle(&self, back: bool, w: &mut Window, cx: &mut App) {
        let stops = [
            self.field.read(cx).focus.clone(),
            self.submit.clone(),
            self.cancel.clone(),
        ];
        let at = stops
            .iter()
            .position(|f| f.is_focused(w))
            .unwrap_or_default();
        w.focus(&stops[(at + if back { 2 } else { 1 }) % 3], cx);
    }
}

pub(super) struct Challenge {
    pub source: Source,
    kind: Required,
    entry: Option<Entry>,
}

impl Challenge {
    pub(super) fn clear(&self, cx: &mut App) {
        if let Some(entry) = &self.entry
            && entry.field.read(cx).active()
        {
            entry.field.update(cx, |field, _| drop(field.take()));
        }
    }

    pub(super) fn view(
        &self,
        id: EntityId,
        refresh: bool,
        width: f32,
        p: Palette,
        cx: &Context<AppView>,
    ) -> Div {
        let width = (width - 24.).clamp(120., 370.);
        let title = if self.entry.is_some() {
            self.kind.to_string()
        } else {
            Required::Needed.to_string()
        };
        let mut card = div()
            .id(("pdf-password-prompt", id.as_u64()))
            .role(Role::Group)
            .aria_label(title.clone())
            .occlude()
            .flex()
            .flex_col()
            .gap(px(10.))
            .w(px(width))
            .max_w_full()
            .p(px(16.))
            .rounded(px(10.))
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.line))
            .shadow_md()
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .when(
                        self.kind == Required::Incorrect && self.entry.is_some(),
                        |el| el.text_color(rgb(p.error)),
                    )
                    .child(title),
            );
        let button =
            |key: &'static str,
             label: &'static str,
             enabled: bool,
             primary: bool,
             action: fn(&mut AppView, EntityId, &mut Window, &mut Context<AppView>)| {
                tool_button(
                    key,
                    label,
                    size(px(0.), px(29.)),
                    if primary { p.primary_hover } else { p.hover },
                    enabled,
                    cx.listener(move |app, _, w, cx| action(app, id, w, cx)),
                )
                .px(px(11.))
                .rounded(px(6.))
                .bg(rgb(if primary { p.text } else { p.line }))
                .when(primary, |el| el.text_color(rgb(p.panel)))
                .border_1()
                .border_color(rgb(p.line))
                .focus(|el| el.border_color(rgb(p.ring)))
                .child(label)
            };
        if let Some(entry) = &self.entry {
            let field = entry.field.read(cx);
            let accepted = field.ready();
            let detail = if field.invalid {
                "Use a single-line password up to 16 KiB."
            } else if refresh {
                "Enter the password to view the replacement. The last readable version is still open."
            } else {
                "Enter the document password to continue."
            };
            let focus = field.focus.clone();
            let input = entry.field.clone();
            let target = focus.clone();
            let text = div()
                .id(("pdf-password", id.as_u64()))
                .role(Role::PasswordInput)
                .aria_label("PDF password")
                .track_focus(&field.focus)
                .relative()
                .h(px(33.))
                .w_full()
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .overflow_hidden()
                .bg(rgb(p.outside))
                .border_1()
                .border_color(rgb(p.line))
                .focus(|el| el.border_color(rgb(p.ring)))
                .cursor_text()
                .on_mouse_down(MouseButton::Left, move |_, w, cx| w.focus(&target, cx))
                .child(field.masked(p, width - 32.))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, w, cx| {
                            w.handle_input(&focus, ElementInputHandler::new(bounds, input), cx);
                        },
                    )
                    .absolute()
                    .inset_0(),
                );
            let cancel = button(
                "cancel-password",
                "Cancel",
                true,
                false,
                AppView::cancel_pdf_password,
            )
            .track_focus(&entry.cancel);
            let unlock = button(
                "unlock-password",
                "Unlock PDF",
                accepted,
                true,
                AppView::submit_pdf_password,
            )
            .track_focus(&entry.submit);
            card = card
                .child(div().text_color(rgb(p.muted)).child(detail))
                .child(text)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .gap(px(7.))
                        .child(cancel)
                        .child(unlock),
                );
        } else {
            card = card.child(button(
                "retry-password",
                "Enter password…",
                true,
                false,
                AppView::retry_pdf_password,
            ));
        }
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(if refresh { 10. } else { 0. }))
            .when(!refresh, |el| el.top_0())
            .flex()
            .items_center()
            .justify_center()
            .child(card)
    }
}

impl Reader {
    pub(super) fn release_password(&mut self, cx: &mut App) {
        if let Some(challenge) = self.password.take() {
            challenge.clear(cx);
            self.error = None;
        }
        if self.source.access.take().is_none() {
            return;
        }
        // Parked tabs retain navigation in File::position only. Don't
        // display old pages, selection or search results before re-entry.
        self.info = None;
        self.layout = None;
        self.loading = None;
        self.error = None;
        self.selection = Selection::default();
        self.passage = Passage::default();
        self.invalidate_picker();
        self.selecting = None;
        self.selection_action = None;
        self.page_field = None;
        self.search = None;
        self.panel = Default::default();
        self.drag = None;
    }
}

impl AppView {
    pub(super) fn request_pdf_password(
        &mut self,
        id: EntityId,
        source: Source,
        kind: Required,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reader) = self.pdf.readers.get_mut(&id).filter(|r| r.mounted) else {
            return;
        };
        let entry = Entry::new(cx);
        if id == self.editor.entity_id() && !self.tasks.shown {
            let focus = entry.field.read(cx).focus.clone();
            w.focus(&focus, cx);
        }
        reader.loading = None;
        reader.error = Some(kind.to_string());
        reader.password = Some(Challenge {
            source,
            kind,
            entry: Some(entry),
        });
        cx.notify();
    }

    fn submit_pdf_password(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || id != self.editor.entity_id() || self.tasks.shown {
            return;
        }
        let Some(reader) = self.pdf.readers.get_mut(&id) else {
            return;
        };
        let Some(prompt) = &reader.password else {
            return;
        };
        let Some(entry) = &prompt.entry else {
            return;
        };
        if !entry.field.read(cx).ready() {
            return;
        }
        let source = prompt.source.clone();
        let value = entry.field.update(cx, |field, _| field.take());
        reader.password = None;
        reader.error = None;
        w.focus(&self.editor.focus_handle(cx), cx);
        self.open_pdf_with(id, Some((source, value)), w, cx);
        cx.notify();
    }

    fn cancel_pdf_password(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self
            .pdf
            .readers
            .get_mut(&id)
            .and_then(|r| r.password.as_mut())
        else {
            return;
        };
        prompt.clear(cx);
        prompt.entry = None;
        if id == self.editor.entity_id() {
            w.focus(&self.editor.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn retry_pdf_password(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.pdf.readers.get(&id).and_then(|r| r.password.as_ref()) else {
            return;
        };
        self.request_pdf_password(id, prompt.source.clone(), Required::Needed, w, cx);
    }

    pub(super) fn pdf_password_menu(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = self.editor.entity_id();
        let Some(entry) = self
            .pdf
            .readers
            .get(&id)
            .and_then(|r| r.password.as_ref()?.entry.as_ref())
        else {
            return false;
        };
        if entry.field.read(cx).focus.is_focused(w) {
            entry.field.update(cx, |field, cx| field.edit(key, w, cx));
            return true;
        }
        entry.submit.is_focused(w) || entry.cancel.is_focused(w)
    }

    pub(super) fn pdf_password_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = self.editor.entity_id();
        let Some(prompt) = self.pdf.readers.get(&id).and_then(|r| r.password.as_ref()) else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if let Some(entry) = &prompt.entry {
            let field = entry.field.read(cx);
            let editing = field.focus.is_focused(w);
            if editing && field.composing() {
                return true;
            }
            let controls = entry.submit.is_focused(w) || entry.cancel.is_focused(w);
            if !editing && !controls {
                return false;
            }
            match key {
                "escape" => self.cancel_pdf_password(id, w, cx),
                "enter" if entry.cancel.is_focused(w) => self.cancel_pdf_password(id, w, cx),
                "enter" => self.submit_pdf_password(id, w, cx),
                "tab" if !modifiers.control && !modifiers.platform => {
                    entry.cycle(modifiers.shift, w, cx)
                }
                _ if editing => {
                    let key = if modifiers.platform {
                        match key {
                            "v" => "cmd-v",
                            "c" => "cmd-c",
                            "x" => "cmd-x",
                            "a" => "cmd-a",
                            "z" => "cmd-z",
                            "left" => "home",
                            "right" => "end",
                            _ => return true,
                        }
                    } else {
                        key
                    };
                    if !entry.field.update(cx, |field, cx| field.edit(key, w, cx)) {
                        return true;
                    }
                }
                _ => return true,
            }
        } else if key == "enter" && !modifiers.platform {
            self.retry_pdf_password(id, w, cx);
        } else {
            return false;
        }
        cx.stop_propagation();
        w.prevent_default();
        true
    }
}

#[cfg(all(test, feature = "markdown-check"))]
mod tests;
