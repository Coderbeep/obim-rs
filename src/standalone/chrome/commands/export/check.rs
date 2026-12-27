//! Exercise the real options, keyboard focus and PDF thumbnail in virtual
//! windows. No native save panel, file opener or printer is involved.
use super::{controls::Field, options::Paper, *};
use explorer::check::Check;

const NOTE: &str = r#"---
date: 2026-03-20
---
# Spring equinox

An **observing guide** for the [March sky](https://example.org/sky).
The moon will rise above the western ridge at 19:45.

> [!tip] Observatory
> Start with the finder scope, then switch to higher magnification.

## Field notes

- [x] Check the telescope
- [ ] Photograph the horizon

Measure the angle using $\theta = \frac{D}{d}$ and record the time.

| Target | Exposure |
| ------ | -------- |
| Venus  | 0.1 s    |
| Mars   | 0.4 s    |

Review [[Star atlas.pdf#page=42|Atlas, p. 42]] or use `focus` mode."#;

fn setup(output: Option<PathBuf>, root: &Path, compact: bool) -> Check {
    let (width, height) = if compact { (438., 576.) } else { (1140., 764.) };
    let mut h = Check::new(output, width, height);
    h.choose(root);
    h.row("Field guide.md");
    h.advance(160);
    h.update(|app, _, cx| {
        app.explorer.store = explorer::Store::at(&root.join(".preferences"));
        app.appearance(Some(compact), cx);
    });
    h.key("cmd-shift-p");
    super::super::check::filter(&mut h, "Export as PDF");
    h.key("enter");
    h.update(|app, _, cx| {
        assert!(app.chrome.sheet.is_none());
        assert!(app.chrome.sheet_open());
        assert!(!app.can_change_tab(cx));
    });
    h.draw();
    h.advance(160);
    h.update(|app, _, _| {
        let p = &app.chrome.export.dialog.as_ref().unwrap().preview;
        assert!(p.image.is_some(), "{:?}", p.error);
    });
    h
}

pub(in crate::standalone::chrome::commands) fn run(output: Option<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("Field guide.md"), NOTE).unwrap();
    let mut h = setup(output.clone(), &root, false);
    h.capture("pdf-export-preview.png");
    // Reset selects Scale even when the displayed value is already 100%.
    let reset = h.update(|app, _, _| {
        let d = app.chrome.export.dialog.as_ref().unwrap();
        assert_eq!(d.options.scale_percent, 100.);
        d.controls.reset.get().center()
    });
    h.click(f32::from(reset.x), f32::from(reset.y));
    h.key("right");
    h.update(|app, _, _| {
        let d = app.chrome.export.dialog.as_ref().unwrap();
        assert_eq!(d.options.scale_percent, 105.);
    });
    h.key("r");
    h.key("down");
    h.key("r");
    h.update(|app, _, _| {
        let d = app.chrome.export.dialog.as_ref().unwrap();
        assert!(d.controls.row == Some(Field::Scale));
    });
    h.key("down");
    h.key("down");
    h.update(|app, _, _| {
        let d = app.chrome.export.dialog.as_ref().unwrap();
        assert_eq!(d.options.scale_percent, 100.);
        // A single column has no editable gap between columns.
        assert!(d.controls.row == Some(Field::Title));
    });
    h.key("tab");
    h.key("right");
    h.key("down");
    h.key("right");
    h.key("down");
    h.key("right");
    h.key("down");
    h.key("left");
    h.key("down");
    let bar = h.update(|app, _, _| {
        let d = app.chrome.export.dialog.as_ref().unwrap();
        assert_eq!(d.options.page_size, Paper::Letter);
        assert_eq!(d.options.columns, 2);
        assert!(d.controls.row == Some(Field::Scale));
        d.controls.bar.get()
    });
    h.drag(
        bar.center(),
        bar.center() + point(bar.size.width * 0.25, px(0.)),
    );
    h.update(|app, _, _| {
        let d = app.chrome.export.dialog.as_ref().unwrap();
        assert_eq!(d.options.scale_percent, 125.);
        assert!(!d.controls.dragging);
    });
    h.key("r");
    h.key("down");
    h.key("2");
    h.key("5");
    h.key("down");
    h.key("left");
    h.key("down");
    h.key("space");
    h.advance(160);
    let options = h.update(|app, _, _| {
        let d = app.chrome.export.dialog.as_ref().unwrap();
        assert_eq!(d.options.margin_mm, 25.);
        assert_eq!(d.options.column_gap_mm, 9.);
        assert_eq!(d.options.scale_percent, 100.);
        assert!(!d.options.include_title && d.preview.image.is_some());
        d.options
    });
    h.capture("pdf-export-columns.png");
    h.key("escape");
    h.update(|app, _, cx| {
        assert!(!app.chrome.sheet_open() && app.can_change_tab(cx));
        assert_eq!(app.editor.read(cx).input.text(), NOTE);
    });
    let mut small = setup(output, &root, true);
    small.update(|app, _, _| {
        assert_eq!(app.chrome.export.dialog.as_ref().unwrap().options, options)
    });
    small.capture("pdf-export-compact.png");
    small.key("p");
    small.update(|app, _, _| assert!(app.chrome.export.dialog.as_ref().unwrap().controls.preview));
    small.capture("pdf-export-compact-preview.png");
    small.key("escape");
    assert_eq!(
        fs::read_to_string(root.join("Field guide.md")).unwrap(),
        NOTE
    );
}
