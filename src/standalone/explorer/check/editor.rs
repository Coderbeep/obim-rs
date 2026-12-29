//! Exercise the editor inside its actual workspace, with two scroll owners
//! and transient menus. The optional screenshots contain only fixture notes.
use super::*;
use obim_native_editor::surface::markdown_check::visible_menu_bounds;

const NOTE: &str = r#"# Field notes

Bring **warm layers**, *red light* and `sky-map` for tonight.
Check [[Sky atlas]] and [the forecast](https://example.org/forecast).

## Before sunset

- [x] Pack the red torch
- [ ] Charge the batteries
  - Check the spare set
- [ ] Set up the telescope

> Keep the tripod steady.
> > The ground may be soft after rain.

> [!WARNING] Weather
> Keep optics dry overnight.

---

### Recording an exposure

```js
// Each exposure lasts 15 seconds.
function exposure(count) {
  const name = "Orion"
  return count * 15
}
```

| Target | Filter | Seconds |
| :----- | :----: | ------: |
| Orion | Red | 15 |
| Pleiades | Blue | 30 |

#### Record the results

Use $E = mc^2$ and ~~discard this~~.
"#;
const LINKS: &str = "# Field guide\n\nSee [[Sky]] before the trip.\n\n## Setup\n\n## Session one\n\n### Session two\n\n[Jump](#se)\n\nMore notes\n";
const PLAN: &str = "Observing plan.md";

fn select(host: &mut Check, at: usize, len: usize) {
    host.update(|app, _, cx| {
        app.editor.update(cx, |e, cx| {
            e.go_to_offset(at, cx);
            if len > 0 {
                e.input.select(at + len, true).unwrap();
            }
        });
    });
    host.draw();
}

fn verify_menu(host: &mut Check) -> Bounds<Pixels> {
    host.update(|app, w, cx| {
        let bounds = visible_menu_bounds(app.editor.read(cx)).expect("open editor menu");
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
        assert!(
            bounds.top() >= px(0.) && bounds.left() >= px(0.),
            "{bounds:?}"
        );
        assert!(
            bounds.right() <= w.viewport_size().width
                && bounds.bottom() <= w.viewport_size().height,
            "{bounds:?}"
        );
        bounds
    })
}

pub(in crate::standalone) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap().join("Observatory");
    fs::create_dir_all(folder.join("Maps")).unwrap();
    fs::create_dir_all(folder.join("Archive")).unwrap();
    for (name, source) in [
        (PLAN, NOTE),
        ("Field guide.md", LINKS),
        ("Sky atlas.md", "# Atlas"),
        ("Maps/Sky chart.md", "# Chart"),
        ("Archive/Sky report.md", "# Weather"),
        ("Winter sky.md", "# Winter"),
    ] {
        fs::write(folder.join(name), source).unwrap();
    }
    let mut host = Check::new(output.clone(), 1280., 800.);
    host.update(|_, w, _| w.activate_window());
    host.choose(&folder);
    host.row(PLAN);
    host.key("cmd-alt-i");
    host.advance(200);
    for dark in [false, true] {
        host.update(|app, _, cx| {
            app.appearance(Some(dark), cx);
            app.editor.update(cx, |e, cx| {
                e.restore_scroll_position(0, 0.);
                cx.notify();
            });
        });
        host.advance(1200);
        host.capture(if dark {
            "editor-blocks-dark.png"
        } else {
            "editor-blocks.png"
        });
        let start = NOTE[..NOTE.find("### Recording").unwrap()].lines().count();
        host.update(|app, _, cx| {
            app.editor.update(cx, |e, cx| {
                e.restore_scroll_position(start, 0.);
                cx.notify();
            })
        });
        host.advance(1200);
        host.capture(if dark {
            "editor-code-table-dark.png"
        } else {
            "editor-code-table.png"
        });
        host.update(|app, _, cx| {
            assert_eq!(app.editor.read(cx).input.text(), NOTE);
            assert!(!app.changed(cx));
        });
    }
    host.update(|app, _, cx| {
        app.appearance(Some(false), cx);
        app.editor.update(cx, |e, cx| {
            e.restore_scroll_position(0, 0.);
            cx.notify();
        });
    });
    host.draw();
    let start = NOTE.find("Bring").unwrap();
    select(&mut host, start, 5);
    host.key("shift-f10");
    verify_menu(&mut host);
    host.capture("editor-context.png");
    for key in ["end", "up", "right"] {
        host.key(key);
    }
    host.capture("editor-context-format.png");
    host.key("enter");
    host.update(|app, _, cx| {
        assert_eq!(
            app.editor.read(cx).input.text(),
            NOTE.replacen("Bring", "**Bring**", 1)
        )
    });
    host.key("cmd-z");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), NOTE));

    select(&mut host, 0, 0);
    for key in ["cmd-f", "t", "h", "e", "enter"] {
        host.key(key);
    }
    host.advance(180);
    host.capture("editor-find.png");
    host.update(|app, w, cx| {
        let e = app.editor.read(cx);
        assert!(e.find_has_focus(w, cx));
        assert_eq!(&NOTE[e.input.range()], "the");
    });
    host.key("escape");
    host.row("Field guide.md");
    for (term, name) in [
        ("[[Sky", "editor-links.png"),
        ("#se", "editor-sections.png"),
    ] {
        let at = LINKS.find(term).unwrap() + term.len();
        select(&mut host, at, 0);
        host.key("ctrl-space");
        host.advance(200);
        verify_menu(&mut host);
        host.key("down");
        host.capture(name);
        host.key("escape");
        host.update(|app, w, cx| {
            let e = app.editor.read(cx);
            assert!(e.has_focus(w));
            assert_eq!(e.input.text(), LINKS);
            assert_eq!(e.input.range(), at..at);
        });
    }

    select(&mut host, LINKS.find("[[Sky").unwrap() + 5, 0);
    host.key("z");
    host.advance(200);
    verify_menu(&mut host);
    host.capture("editor-links-empty.png");
    host.key("escape");
    host.key("cmd-z");
    host.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), LINKS));

    crate::standalone::selection_actions::check::run(output.clone());

    let mut compact = Check::new(output, 344., 466.);
    compact.update(|app, w, cx| {
        app.appearance(Some(true), cx);
        w.activate_window();
    });
    compact.choose(&folder);
    compact.row("Field guide.md");
    select(&mut compact, LINKS.find("[[Sky").unwrap() + 5, 0);
    compact.key("ctrl-space");
    compact.advance(200);
    verify_menu(&mut compact);
    compact.capture("editor-links-compact.png");
    // Inline completion leaves Home and End with the Markdown field.
    for _ in 0..3 {
        compact.key("down");
    }
    compact.draw();
    let bounds = verify_menu(&mut compact);
    compact.update(|app, _, cx| {
        let last = app
            .editor
            .read(cx)
            .menu_row("Winter sky, Workspace root")
            .expect("last note");
        assert!(
            last.top() >= bounds.top() && last.bottom() <= bounds.bottom(),
            "last picker result {last:?}, visible list {bounds:?}"
        );
    });
    compact.key("escape");
    select(&mut compact, LINKS.find("before").unwrap(), 6);
    compact.key("shift-f10");
    verify_menu(&mut compact);
    for key in ["end", "up", "right"] {
        compact.key(key);
    }
    compact.capture("editor-context-compact.png");
    compact.key("escape");
    compact.key("escape");
    compact.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), LINKS));
    assert_eq!(fs::read_to_string(folder.join(PLAN)).unwrap(), NOTE);
    println!(
        "Passed both themes, formatting and Undo, Find, link and heading menus and compact keyboard navigation."
    );
}
