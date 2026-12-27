//! Use the same live document for a card and every existing tab that shows
//! it. A temporary view can be retired only after its edits have been saved.
use super::*;
use crate::standalone::{Document, OpenAt, disk::Recovery, ui::*};
use accesskit::Role;
use obim_native_editor::Session;

const MARGIN: f32 = 16.;
const MIN_WIDTH: f32 = 360.;
const MIN_HEIGHT: f32 = 280.;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Frame {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

fn viewport(w: &Window) -> (f32, f32) {
    let size = w.viewport_size();
    (zoom::base(size.width), zoom::base(size.height))
}

impl Frame {
    fn new((width, height): (f32, f32)) -> Self {
        let w = 768_f32.min(width - 2. * MARGIN);
        let h = 760_f32
            .min((height * 0.85).round())
            .min(height - 2. * MARGIN);
        Self {
            x: ((width - w) / 2.).round(),
            y: ((height - h) / 2.).round(),
            width: w,
            height: h,
        }
        .fit((width, height))
    }

    fn fit(mut self, (width, height): (f32, f32)) -> Self {
        self.width = self.width.max(MIN_WIDTH).min((width - 2. * MARGIN).max(1.));
        self.height = self
            .height
            .max(MIN_HEIGHT)
            .min((height - 2. * MARGIN).max(1.));
        self.x = self.x.min(width - self.width - MARGIN).max(MARGIN);
        self.y = self.y.min(height - self.height - MARGIN).max(MARGIN);
        self
    }

    fn adjust(mut self, area: (f32, f32), resize: bool, dx: f32, dy: f32) -> Self {
        if resize {
            self.width = (self.width + dx)
                .max(MIN_WIDTH)
                .min(area.0 - self.x - MARGIN);
            self.height = (self.height + dy)
                .max(MIN_HEIGHT)
                .min(area.1 - self.y - MARGIN);
        } else {
            self.x += dx;
            self.y += dy;
        }
        self.fit(area)
    }
}

struct Origin {
    board: bool,
    previous: EntityId,
}

pub(super) struct TaskWindow {
    owner: EntityId,
    origin: Origin,
    temporary: bool,
    borrowed_revision: Option<Revision>,
    frame: Frame,
    drag: Option<(Point<Pixels>, Frame, bool)>,
    grip: FocusHandle,
}

impl Tasks {
    pub(in crate::standalone) fn floating(&self) -> bool {
        self.window.is_some()
    }

    pub(in crate::standalone) fn temporary_view(&self, id: EntityId) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.temporary && window.owner == id)
    }

    #[cfg(feature = "markdown-check")]
    pub(in crate::standalone) fn task_frame(&self) -> Option<(f32, f32, f32, f32)> {
        self.window.as_ref().map(|window| {
            let frame = window.frame;
            (frame.x, frame.y, frame.width, frame.height)
        })
    }

    pub(in crate::standalone) fn board_visible(&self) -> bool {
        self.shown
            || self
                .window
                .as_ref()
                .is_some_and(|window| window.origin.board)
    }

    /// The floating editor already owns its GPUI entity. Keep the original
    /// pane mounted behind it instead of drawing the same entity twice.
    pub(in crate::standalone) fn task_background(&self, id: EntityId) -> EntityId {
        self.window
            .as_ref()
            .filter(|window| !window.origin.board && window.owner == id)
            .map_or(id, |window| window.origin.previous)
    }

    pub(in crate::standalone) fn open_in_window(&self) -> bool {
        self.prefs.hover
    }

    pub(in crate::standalone) fn hide_days(&self) -> u64 {
        self.prefs.hide_days
    }
}

impl AppView {
    pub(in crate::standalone) fn configure_task_behavior(
        &mut self,
        hover: bool,
        days: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut prefs = self.tasks.saved_view().into_owned();
        prefs.hover = hover;
        prefs.hide_days = days;
        if let Err(error) = self.explorer.save_task_preferences(&prefs) {
            Self::error(
                "Couldn’t save Task Board preferences",
                &error.to_string(),
                w,
                cx,
            );
            return;
        }
        self.tasks.prefs.hover = hover;
        self.tasks.prefs.hide_days = days;
        if self.tasks.loaded {
            self.project_tasks(cx);
        }
        cx.notify();
    }

    pub(super) fn open_task_editor(
        &mut self,
        path: Key,
        target: Option<Check>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx)
            || self.tasks.floating()
            || !(self.tasks.shown || self.calendar_visible())
            || self.explorer.opening.is_some()
        {
            return;
        }
        let floating = self.tasks.prefs.hover;
        if let Some(id) = self.open_note_id(&path) {
            self.open_existing_task(id, floating, target, w, cx);
        } else {
            self.explorer.cancel_open();
            self.read_note(
                path,
                !floating,
                Some(OpenAt::Task { floating, target }),
                None,
                w,
                cx,
            );
        }
    }

    pub(in crate::standalone) fn present_task(
        &mut self,
        note: (Document, Session),
        floating: bool,
        target: Option<Check>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !(self.tasks.shown || self.calendar_visible())
            || self.tasks.floating()
            || self.tasks.editing()
            || !note.0.is_text()
        {
            return;
        }
        if let Some(id) = note.0.resource().and_then(|path| self.tab_by_path(path)) {
            self.open_existing_task(id, floating, target, w, cx);
            return;
        }
        let origin = Origin {
            previous: self.editor.entity_id(),
            board: self.tasks.shown,
        };
        self.add_tab(note, !floating, w, cx);
        self.enter_task_editor(origin, true, floating, target, w, cx);
    }

    fn open_existing_task(
        &mut self,
        id: EntityId,
        floating: bool,
        target: Option<Check>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = Origin {
            previous: self.editor.entity_id(),
            board: self.tasks.shown,
        };
        // tab_by_path already prefers this pane. A match in a different
        // split needs a short-lived shared view so neither pane is displaced.
        let temporary = floating
            && !origin.board
            && (id == origin.previous
                || self.tabs.position(id).map(|p| p.0)
                    != self.tabs.position(origin.previous).map(|p| p.0));
        if temporary && id == origin.previous {
            self.fork_active_task(w, cx);
        } else if temporary {
            self.copy_to_active_pane(id, w, cx);
        } else {
            self.select_tab(id, !floating, w, cx);
        }
        if !origin.board && self.editor.entity_id() == origin.previous {
            self.leave_inspector(w, cx);
            return;
        }
        self.enter_task_editor(origin, temporary, floating, target, w, cx);
    }

    fn enter_task_editor(
        &mut self,
        origin: Origin,
        temporary: bool,
        floating: bool,
        target: Option<Check>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(check) = target {
            self.jump_to_check(check, cx);
        }
        if floating && self.file.is_text() {
            self.tasks.window = Some(TaskWindow {
                owner: self.editor.entity_id(),
                origin,
                temporary,
                borrowed_revision: (temporary && self.shared_tab(self.editor.entity_id()))
                    .then(|| self.editor.read(cx).input.session.snapshot().revision),
                frame: Frame::new(viewport(w)),
                drag: None,
                grip: cx.focus_handle(),
            });
            cx.notify();
        } else if self.calendar_visible() {
            // In compact layouts Calendar overlays the destination. Keep
            // it mounted through the async read and dismiss only on success.
            self.leave_inspector(w, cx);
        }
    }

    /// A pending navigation can replace a parked tab while the task is
    /// floating. Retire only the overlay; the task is now an ordinary tab.
    pub(in crate::standalone) fn prepare_task_window(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(window) = &self.tasks.window else {
            return;
        };
        let owner = window.owner;
        let previous = window.origin.previous;
        let valid = owner == self.editor.entity_id()
            && (previous == owner || self.tabs.parked.contains_key(&previous))
            && self
                .tabs
                .position(owner)
                .zip(self.tabs.position(previous))
                .is_some_and(|((active, _), (origin, _))| {
                    window.origin.board || (active == origin && previous != owner)
                });
        if !valid {
            self.tasks.window = None;
            if owner == self.editor.entity_id() {
                self.return_to_editor(w, cx);
            }
            cx.notify();
        }
    }

    pub(in crate::standalone) fn finish_task_window(
        &mut self,
        in_tab: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_task_window(w, cx);
        let Some(window) = self.tasks.window.as_ref() else {
            return;
        };
        let id = self.editor.entity_id();
        if window.owner != id
            || !self.can_change_tab(cx)
            || self.external.reviewing()
            || self.chrome.sheet_open()
            || self.held_for_changes(id, cx)
        {
            return;
        }
        // Closing an untouched shared view must not save a pre-existing
        // unsaved draft belonging to another tab.
        let borrowed_unchanged = window.borrowed_revision.is_some_and(|original| {
            self.shared_tab(id)
                && self.editor.read(cx).input.session.snapshot().revision == original
        });
        if self.changed(cx) && !borrowed_unchanged {
            let key = self
                .explorer
                .root()
                .and_then(|root| Self::note_key(&self.file, root));
            if key.is_none()
                || !matches!(self.file.recovery, None | Some(Recovery::Draft))
                || self.editor.read(cx).input.session.is_read_only()
            {
                Self::error(
                    "Save the task before closing",
                    "Review external changes or use Save As to keep your draft.",
                    w,
                    cx,
                );
                return;
            }
            if let Err(error) = self.save_workspace_draft(id, key, w, cx) {
                Self::error("Couldn’t save the task", &error.to_string(), w, cx);
                return;
            }
            self.rescan(false, w, cx);
        }
        let Some(window) = self.tasks.window.take() else {
            return;
        };
        if in_tab {
            if window.temporary
                && self
                    .tabs
                    .parked
                    .get(&window.origin.previous)
                    .is_some_and(|d| d.file.id == self.file.id)
            {
                self.select_tab(window.origin.previous, false, w, cx);
                self.tabs.forget(id);
            }
            self.sync_explorer(true, w, cx);
            self.leave_inspector(w, cx);
        } else {
            if self.tabs.position(window.origin.previous).is_some() && window.origin.previous != id
            {
                self.select_tab(window.origin.previous, false, w, cx);
                if window.temporary {
                    self.tabs.forget(id);
                }
            }
            if window.origin.board {
                self.toggle_tasks(w, cx);
            } else if self.calendar_visible() {
                w.focus(&self.inspector.focus, cx);
                self.sync_calendar_tasks(w, cx);
            } else {
                self.return_to_editor(w, cx);
            }
        }
        self.schedule_workspace(cx);
        cx.notify();
    }

    fn begin_task_drag(
        &mut self,
        resize: bool,
        event: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(window) = self.tasks.window.as_mut() else {
            return;
        };
        window.drag = Some((event.position, window.frame.fit(viewport(w)), resize));
        if resize {
            w.focus(&window.grip, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn move_task_window(
        &mut self,
        position: Point<Pixels>,
        pressed: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(window) = &mut self.tasks.window else {
            return;
        };
        let Some((origin, start, resize)) = window.drag else {
            return;
        };
        let delta = position - origin;
        window.frame = start.adjust(
            viewport(w),
            resize,
            zoom::base(delta.x),
            zoom::base(delta.y),
        );
        if !pressed {
            window.drag = None;
        }
        cx.notify();
    }

    pub(in crate::standalone) fn task_window(
        &self,
        p: Palette,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let window = self.tasks.window.as_ref()?;
        let id = window.owner;
        let frame = window.frame.fit(viewport(w));
        let grip = window.grip.clone();
        let title = row()
            .id("floating-task-title")
            .h(px(42.))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(4.))
            .border_b_1()
            .border_color(rgb(p.line))
            .child(
                row()
                    .id("move-task-window")
                    .cursor(CursorStyle::OpenHand)
                    .gap(px(8.))
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .child(mask(icons::TASK, p.muted))
                    .child(
                        div()
                            .truncate()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.file.name()),
                    )
                    .when(self.changed(cx), |el| el.child("Unsaved"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, e, w, cx| app.begin_task_drag(false, e, w, cx)),
                    ),
            )
            .child(
                icon_button(
                    "floating-task-actions",
                    "Current file options",
                    icons::ELLIPSIS,
                    p,
                )
                .on_click(cx.listener(move |app, _, w, cx| app.show_note_menu(id, None, w, cx))),
            )
            .child(
                icon_button("floating-task-tab", "Open in tab", icons::ARROW_UP_RIGHT, p)
                    .on_click(cx.listener(|app, _, w, cx| app.finish_task_window(true, w, cx))),
            )
            .child(
                icon_button("floating-task-close", "Close", icons::CLOSE, p)
                    .on_click(cx.listener(|app, _, w, cx| app.finish_task_window(false, w, cx))),
            );
        let handle = div()
            .id("resize-task-window")
            .role(Role::Button)
            .aria_label("Resize task window")
            .tooltip(tip("Resize with arrow keys or Shift + arrow keys", p))
            .track_focus(&grip)
            .tab_index(0)
            .absolute()
            .right(px(2.))
            .bottom(px(2.))
            .size(px(19.))
            .rounded(px(metrics::SMALL_RADIUS))
            .text_color(rgb(p.muted))
            .text_center()
            .when(grip.is_focused(w), |el| el.bg(rgb(p.line)))
            .cursor(CursorStyle::ResizeUpLeftDownRight)
            .child("◢")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, e, w, cx| app.begin_task_drag(true, e, w, cx)),
            )
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, w, cx| {
                let step = if e.keystroke.modifiers.shift {
                    48.
                } else {
                    16.
                };
                let (dx, dy) = match e.keystroke.key.as_str() {
                    "left" => (-step, 0.),
                    "right" => (step, 0.),
                    "up" => (0., -step),
                    "down" => (0., step),
                    _ => return,
                };
                if let Some(window) = &mut app.tasks.window {
                    window.frame = window
                        .frame
                        .fit(viewport(w))
                        .adjust(viewport(w), true, dx, dy);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        let surface = dialog("task-note-surface", self.file.name(), p)
            .absolute()
            .top(px(frame.y))
            .left(px(frame.x))
            .w(px(frame.width))
            .h(px(frame.height))
            .occlude()
            .rounded(px(14.))
            .text_size(px(metrics::BODY))
            .on_key_down(cx.listener(|app, event: &KeyDownEvent, w, cx| {
                if event.keystroke.key == "escape" {
                    app.finish_task_window(false, w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(title)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.editor_with_recovery(id, frame.width, p, cx)),
            )
            .child(handle);
        Some(
            backdrop()
                .id("floating-task")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _, w, cx| {
                        app.finish_task_window(false, w, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(surface)
                .when_some(window.drag, |body, (_, _, resize)| {
                    // Once the pointer is down, collect movement over the
                    // editor as well as over the rest of the workspace.
                    body.child(
                        div()
                            .absolute()
                            .inset_0()
                            .occlude()
                            .cursor(if resize {
                                CursorStyle::ResizeUpLeftDownRight
                            } else {
                                CursorStyle::ClosedHand
                            })
                            .on_mouse_move(cx.listener(|app, e: &MouseMoveEvent, w, cx| {
                                app.move_task_window(
                                    e.position,
                                    e.pressed_button == Some(MouseButton::Left),
                                    w,
                                    cx,
                                );
                            }))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|app, e: &MouseUpEvent, w, cx| {
                                    app.move_task_window(e.position, false, w, cx);
                                }),
                            ),
                    )
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Frame;
    #[test]
    fn drag_and_resize_stay_inside_compact_and_wide_viewports() {
        let wide = (1240., 800.);
        let frame = Frame::new(wide);
        assert_eq!((frame.width, frame.height), (768., 680.));
        let left = frame.adjust(wide, false, -3000., 5000.);
        assert_eq!((left.x, left.y), (16., 104.));
        let tiny = left.adjust(wide, true, -3000., -5000.);
        assert_eq!((tiny.width, tiny.height), (360., 280.));
        let compact = frame.fit((320., 212.));
        assert_eq!((compact.width, compact.height), (288., 180.));
        assert_eq!((compact.x, compact.y), (16., 16.));
        assert_eq!(compact.adjust((320., 212.), true, 80., 200.), compact);
    }
}
