//! Focus is temporary presentation. Keep the saved pane arrangement, widths,
//! sidebar visibility and editor entities intact, including on quit.
use super::*;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(in crate::standalone) enum Layout {
    #[default]
    AllPanes,
    ActivePane,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::standalone) enum Edge {
    Files,
    Inspector,
    Bottom,
}

pub(super) struct Focus {
    pane: uuid::Uuid,
    edge: Option<Edge>,
    hide: Option<Task<()>>,
    escape: Option<Task<()>>,
}

impl Focus {
    fn new(pane: uuid::Uuid) -> Self {
        Self {
            pane,
            edge: None,
            hide: None,
            escape: None,
        }
    }
}

impl Chrome {
    #[cfg(all(test, feature = "markdown-check"))]
    pub(in crate::standalone) fn layout_choice(&self) -> Layout {
        self.layout
    }
    pub(in crate::standalone) fn focused(&self) -> bool {
        self.focus.is_some()
    }
    pub(in crate::standalone) fn single(&self) -> bool {
        self.focused() && self.layout == Layout::ActivePane
    }
    pub(in crate::standalone) fn edge(&self) -> Option<Edge> {
        self.focus.as_ref().and_then(|f| f.edge)
    }
    pub(in crate::standalone) fn reveal(&mut self, edge: Option<Edge>) {
        if let Some(state) = &mut self.focus {
            state.edge = edge;
            state.hide = None;
            state.escape = None;
        }
    }
    pub(in crate::standalone) fn clear_focus(&mut self) {
        self.focus = None;
    }
    pub(in crate::standalone) fn disarm_escape(&mut self) {
        if let Some(state) = &mut self.focus {
            state.escape = None;
        }
    }
    pub(in crate::standalone) fn load_layout(&mut self, store: &explorer::Store) {
        self.layout = store.load("focus.json");
    }
    pub(in crate::standalone) fn footer_height(&self) -> f32 {
        if self.focused() { 0. } else { STATUS_HEIGHT }
    }
}

impl AppView {
    fn current_pane(&self) -> uuid::Uuid {
        let (i, _) = self
            .tabs
            .position(self.editor.entity_id())
            .expect("active pane");
        self.tabs.panes[i].id
    }
    pub(in crate::standalone) fn prepare_chrome(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.chrome.sheet.as_ref().is_some_and(|s| !s.current(self)) {
            self.dismiss_commands(w, cx);
        }
        if self.chrome.focused() {
            let pane = self.current_pane();
            if self
                .chrome
                .focus
                .as_ref()
                .is_some_and(|focus| focus.pane != pane)
            {
                self.chrome.focus = (!self.chrome.single()).then(|| Focus::new(pane));
            }
        }
        if !self.chrome.errors.is_empty() {
            self.chrome.errors.retain(|id, _| {
                *id == self.file.id || self.tabs.parked.values().any(|d| *id == d.file.id)
            });
        }
    }

    pub(in crate::standalone) fn set_focus_layout(
        &mut self,
        layout: Layout,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(cx) || self.tabs.dragging() {
            return;
        }
        self.choose_focus_layout(layout, true, w, cx);
    }

    pub(in crate::standalone::chrome) fn choose_focus_layout(
        &mut self,
        layout: Layout,
        enter: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.explorer.store.save("focus.json", &layout) {
            Self::error("Couldn’t save the focus layout", &error.to_string(), w, cx);
            return;
        }
        self.chrome.layout = layout;
        if enter || self.chrome.focused() {
            self.chrome.focus = Some(Focus::new(self.current_pane()));
        }
        if enter {
            self.return_to_editor(w, cx);
        }
        cx.notify();
    }

    pub(in crate::standalone) fn toggle_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_change_tab(cx) || self.tabs.dragging() || self.external.reviewing() {
            return;
        }
        self.chrome.focus = (!self.chrome.focused()).then(|| Focus::new(self.current_pane()));
        self.return_to_editor(w, cx);
    }

    fn keep_edge(&self, w: &Window, cx: &App) -> bool {
        self.explorer.focus.is_focused(w)
            || self.inspector.focus.is_focused(w)
            || self
                .backlink_field()
                .is_some_and(|f| f.read(cx).has_focus(w))
            || self.chrome.sheet_open()
            || self.external.reviewing()
            || self.tabs.dragging()
            || self.inspector.resizing()
            || !self.can_change_tab(cx)
    }

    fn focus_pointer(&mut self, event: &MouseMoveEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.chrome.focused() || event.pressed_button.is_some() || self.keep_edge(w, cx) {
            return;
        }
        let pos = zoom::base_point(event.position);
        let x = f32::from(pos.x);
        let y = f32::from(pos.y);
        let right = zoom::base(w.viewport_size().width) - x;
        let bottom = zoom::base(w.viewport_size().height) - y;
        let inside = x >= 0. && right >= 0. && y >= 0. && bottom >= 0.;
        let (files, inspector) = if self.explorer.right {
            (right, x)
        } else {
            (x, right)
        };
        let current = self.chrome.edge();
        let near = inside
            && match current {
                Some(Edge::Files) => files <= self.focus_files_width(w) + 24.,
                Some(Edge::Inspector) => {
                    inspector <= self.inspector.width().unwrap_or_default() + 24.
                }
                Some(Edge::Bottom) => bottom <= STATUS_HEIGHT + 24.,
                None => false,
            };
        let next = if near {
            current
        } else if !inside {
            None
        } else if bottom <= 48. {
            Some(Edge::Bottom)
        } else if files <= 48. {
            Some(Edge::Files)
        } else if inspector <= 48. && !self.tasks.shown && self.file.is_text() {
            Some(Edge::Inspector)
        } else {
            None
        };
        let state = self.chrome.focus.as_mut().unwrap();
        if next.is_some() || current.is_none() {
            state.hide = None;
            if next != current {
                state.edge = next;
                cx.notify();
            }
        } else if state.hide.is_none() {
            state.hide = Some(cx.spawn_in(w, async move |app, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                let _ = app.update_in(cx, |app, w, cx| {
                    let keep = app.keep_edge(w, cx);
                    if let Some(state) = &mut app.chrome.focus {
                        state.hide = None;
                        if !keep && state.edge == current {
                            state.edge = None;
                            cx.notify();
                        }
                    }
                });
            }));
        }
    }

    // Only unhandled Escapes bubble from the editor. Find, composition,
    // multiple selections, preview controls and dialogs get first refusal.
    fn focus_escape(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !plain_escape(event) {
            return;
        }
        if self.chrome.shortcut_card {
            self.set_shortcut_card(false, cx);
            cx.stop_propagation();
            return;
        }
        if self.keep_edge(w, cx) {
            return;
        }
        let Some(state) = &mut self.chrome.focus else {
            return;
        };
        if state.escape.take().is_some() {
            self.toggle_focus(w, cx);
        } else {
            state.escape = Some(cx.spawn(async move |app, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;
                let _ = app.update(cx, |app, _| app.chrome.disarm_escape());
            }));
        }
        cx.stop_propagation();
    }

    pub(in crate::standalone) fn focus_events(&self, root: Div, cx: &Context<Self>) -> Div {
        let root = root.when(self.chrome.focused() || self.chrome.shortcut_card, |el| {
            el.on_key_down(cx.listener(Self::focus_escape))
        });
        if !self.chrome.focused() {
            return root;
        }
        root.on_mouse_move(cx.listener(Self::focus_pointer))
            .capture_any_mouse_down(cx.listener(|app, _, _, _| app.chrome.disarm_escape()))
            .capture_key_down(cx.listener(|app, event, w, cx| {
                if !plain_escape(event)
                    || app.keep_edge(w, cx)
                    || app.editor.read(cx).find_has_focus(w, cx)
                {
                    app.chrome.disarm_escape();
                }
            }))
    }
}
fn plain_escape(event: &KeyDownEvent) -> bool {
    !event.is_held
        && event.keystroke.key == "escape"
        && event.keystroke.modifiers == Modifiers::default()
}
