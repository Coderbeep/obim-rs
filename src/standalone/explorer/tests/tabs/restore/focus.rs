use super::*;
use crate::standalone::chrome::{Edge, Layout};
use gpui::{MouseButton, MouseMoveEvent, PlatformInput, point};

impl Host {
    fn pointer(&mut self, x: f32, y: f32, pressed: bool) {
        AnyWindowHandle::from(self.window)
            .update(&mut self.cx, |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(x), px(y)),
                        pressed_button: pressed.then_some(MouseButton::Left),
                        ..Default::default()
                    }),
                    cx,
                );
            })
            .unwrap();
        self.draw();
    }
    fn focus_state(&mut self, expected: Option<Layout>, edge: Option<Edge>) {
        self.update(|app, _, _| {
            assert_eq!(app.chrome.focused(), expected.is_some());
            assert_eq!(app.chrome.single(), expected == Some(Layout::ActivePane));
            assert_eq!(app.chrome.edge(), edge);
        });
    }
}
#[test]
fn single_pane_follows_same_pane_tabs_exits_on_pane_change_and_persists_only_the_choice() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    let store = Store::at(&dir.path().join("prefs"));
    put(&root, "A.md", "one");
    put(&root, "B.md", "two");
    let mut h = Host::restart(&root, &store);
    h.open("A.md");
    h.mirror();
    h.another("B.md");
    let shares = h.update(|app, _, _| app.tabs.panes.iter().map(|p| p.share).collect::<Vec<_>>());
    h.keys("cmd-shift-p f o c u s space a c t i v e space p a n e enter");
    h.focus_state(Some(Layout::ActivePane), None);
    h.keys("ctrl-shift-tab");
    h.focus_state(Some(Layout::ActivePane), None);
    h.keys("x ctrl-shift-tab");
    h.focus_state(None, None);
    h.same_note("xone", true);
    h.update(|app, _, _| {
        assert_eq!(
            app.tabs.panes.iter().map(|p| p.share).collect::<Vec<_>>(),
            shares
        );
        assert!(app.explorer.shown);
    });
    h.keys("cmd-shift-f");
    h.persist();
    drop(h);
    let mut restored = Host::restart(&root, &store);
    restored.update(|app, _, _| app.chrome.load_layout(&store));
    restored.focus_state(None, None);
    restored.update(|app, _, _| assert_eq!(app.tabs.panes.len(), 2));
    restored.keys("cmd-shift-f");
    restored.focus_state(Some(Layout::ActivePane), None);
    restored.keys("cmd-shift-p f o c u s space a l l enter");
    restored.keys("ctrl-tab");
    restored.focus_state(Some(Layout::AllPanes), None);
    assert_eq!(store.load::<Layout>("focus.json"), Layout::AllPanes);
}
#[test]
fn escape_must_be_unclaimed_twice_within_six_hundred_milliseconds() {
    let mut h = Host::new();
    h.keys("w r i t e cmd-shift-f cmd-f escape escape");
    h.focus_state(Some(Layout::AllPanes), None);
    h.cx.dispatcher.advance_clock(Duration::from_millis(650));
    h.draw();
    h.keys("escape");
    h.focus_state(Some(Layout::AllPanes), None);
    h.keys("cmd-shift-p escape escape");
    h.focus_state(Some(Layout::AllPanes), None);
    h.keys("cmd-a escape escape");
    h.focus_state(Some(Layout::AllPanes), None);
    h.keys("x escape");
    h.focus_state(Some(Layout::AllPanes), None);
    h.keys("escape");
    h.focus_state(None, None);
}
#[test]
fn edge_hover_is_temporary_pinned_for_keyboard_and_excluded_during_drags_or_board() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A.md", "one");
    let mut h = Host::new();
    h.choose(dir.path());
    h.open("A.md");
    h.keys("cmd-alt-e cmd-shift-f");
    let all = Some(Layout::AllPanes);
    h.focus_state(all, None);
    h.pointer(10., 150., true);
    h.focus_state(all, None);
    h.pointer(3., 150., false);
    h.focus_state(all, Some(Edge::Files));
    h.pointer(13., 663., false);
    h.focus_state(all, Some(Edge::Files));
    h.pointer(505., 303., false);
    h.cx.dispatcher.advance_clock(Duration::from_millis(160));
    h.draw();
    h.focus_state(all, Some(Edge::Files));
    h.cx.dispatcher.advance_clock(Duration::from_millis(30));
    h.draw();
    h.focus_state(all, None);
    h.pointer(505., 664., false);
    h.focus_state(all, Some(Edge::Bottom));
    h.pointer(1012., 154., false);
    h.focus_state(all, Some(Edge::Inspector));
    h.keys("ctrl-cmd-i");
    h.pointer(420., 110., false);
    h.persist();
    h.update(|app, w, _| assert!(app.inspector.visible && app.inspector.focus.is_focused(w)));
    h.keys("escape");
    h.focus_state(all, None);
    h.keys("ctrl-cmd-e");
    h.focus_state(all, Some(Edge::Files));
    h.keys("escape cmd-alt-t");
    h.pointer(1012., 154., false);
    h.focus_state(all, None);
    h.update(|app, _, _| assert!(app.tasks.shown && !app.inspector.visible));
    h.keys("escape escape");
    h.focus_state(None, None);
    h.keys("cmd-alt-t");
    h.update(|app, _, _| {
        assert!(!app.tasks.shown && !app.inspector.visible && !app.explorer.shown)
    });
}

#[test]
fn mirrored_sidebar_placement_follows_keyboard_pointer_and_device_preferences() {
    use crate::standalone::chrome::KeyTarget;
    let dir = tempfile::tempdir().unwrap();
    let store = Store::at(&dir.path().join("prefs"));
    let root = dir.path().join("notes");
    put(&root, "A.md", "one");
    let mut h = Host::restart(&root, &store);
    assert!(!store.layout().explorer_right);
    h.open("A.md");
    h.keys("cmd-alt-i cmd-shift-p m i r r o r enter");
    assert!(store.layout().explorer_right);
    h.keys("f8 right");
    h.update(|app, w, _| {
        assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Inspector));
        assert_eq!(app.inspector.width(), Some(330.));
    });
    h.keys("tab right");
    h.update(|app, w, _| {
        assert_eq!(app.chrome.keyboard(w), Some(KeyTarget::Files));
        assert_eq!(app.explorer.width, 290.);
    });
    h.keys("escape cmd-shift-f");
    h.pointer(8., 200., false);
    h.focus_state(Some(Layout::AllPanes), Some(Edge::Inspector));
    h.pointer(1008., 200., false);
    h.focus_state(Some(Layout::AllPanes), Some(Edge::Files));
    h.keys("cmd-alt-t");
    h.pointer(8., 200., false);
    h.persist();
    h.focus_state(Some(Layout::AllPanes), None);
    h.keys("cmd-shift-f cmd-alt-t");
    let layout = store.layout();
    h.update(|app, _, cx| {
        app.explorer.configure(store.clone(), &layout);
        assert!(app.explorer.right);
        assert_eq!(app.explorer.width, 290.);
        cx.notify();
    });
    h.draw();
    h.cx.simulate_window_resize(h.window.into(), size(px(390.), px(560.)));
    h.draw();
    h.keys("ctrl-cmd-e");
    h.update(|app, w, _| assert!(app.explorer.focus.is_focused(w)));
    h.keys("escape cmd-shift-p m i r r o r enter");
    assert!(!store.layout().explorer_right);
}
