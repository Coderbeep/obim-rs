//! Exercise actual keyboard dispatch, clipboard and document selection through
//! the shared component, including the plain source path without a rich frame.
use super::*;

impl Check {
    pub(super) fn context_menus() {
        let source = "Read the star map.\n\nBring a compass.";
        let mut t = Self::new(source, 560., 420.);
        t.select(9, 17);
        let before = t.state();
        let word = t.point(12) + point(px(0.), px(5.));
        t.click_with(
            word,
            Modifiers {
                control: true,
                ..Default::default()
            },
        );
        assert!(t.with(|e, _, _| e.menu_visible()));
        t.key("escape");
        assert_eq!(t.state(), before);
        t.key("shift-f10");
        for key in ["end", "up", "right", "escape"] {
            t.key(key);
        }
        assert!(t.with(|e, _, _| e.menu_visible()));
        assert_eq!(t.state(), before);
        t.key("right");
        t.key("enter");
        assert_eq!(t.text(), "Read the **star map**.\n\nBring a compass.");
        t.key("cmd-z");
        assert_eq!(t.state(), before);
        for mode in [EditorMode::Source, EditorMode::PlainText] {
            t.with(|e, _, cx| e.set_mode(mode, cx));
            t.frame();
            t.select(9, 17);
            let p = t.point(12) + point(px(0.), px(5.));
            t.right_click(p);
            assert!(t.with(|e, _, _| e.menu_visible()));
            assert_eq!(t.range(), 9..17);
            for k in ["end", "up", "up", "up", "up", "enter"] {
                t.key(k);
            }
            assert_eq!(t.text(), "Read the .\n\nBring a compass.");
            assert_eq!(
                t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
                "star map"
            );
            for k in ["shift-f10", "home", "enter"] {
                t.key(k);
            }
            assert_eq!(t.state(), before);
            t.key("ctrl-cmd-r");
            t.key("shift-f10");
            t.key("home");
            t.key("enter");
            assert_eq!(t.state(), before);
            assert_eq!(
                t.with(|_, _, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
                "star map"
            );
            t.key("ctrl-cmd-r");
            t.key("shift-f10");
            t.click(point(px(545.), px(410.)));
            assert!(!t.with(|e, _, _| e.menu_visible()));
            assert_eq!(t.state(), before);
        }
        let mut q = Self::new(source, 420., 320.);
        for k in [
            "cmd-f",
            "s",
            "t",
            "a",
            "r",
            "cmd-a",
            "shift-f10",
            "end",
            "enter",
        ] {
            q.key(k);
        }
        q.with(|e, w, cx| {
            let query = e.query.as_ref().unwrap().read(cx);
            assert_eq!(query.input.range(), 0..4);
            assert!(query.has_focus(w));
            assert!(!query.menu_visible());
        });
        assert_eq!(q.text(), source);
        println!(
            "Passed nested formatting, source and plain-text menus, read-only copy, Cut, Undo, Find focus and outside dismissal"
        );
    }
}
