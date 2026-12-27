//! Pointer geometry and file-drop transactions in a virtual editor window.
use super::*;
use std::{fs, path::Path};

impl Check {
    fn drop_references(&mut self, root: &Path, position: Point<Pixels>, files: &[&str]) {
        self.mouse(PlatformInput::MouseMove(MouseMoveEvent {
            position,
            ..Default::default()
        }));
        let files = files
            .iter()
            .map(|name| Arc::from(Path::new(name)))
            .collect::<Vec<_>>();
        self.with(|e, w, cx| e.drop_file_links(root, &files, w, cx));
        self.frame();
    }

    fn finder_drag(&mut self, position: Point<Pixels>, files: &[PathBuf]) {
        self.mouse(PlatformInput::FileDrop(FileDropEvent::Entered {
            position,
            paths: ExternalPaths(files.iter().cloned().collect()),
        }));
    }

    pub(super) fn file_drops() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let files = [
            "Notes/Plan [1].md",
            "Images/Moon (1).png",
            "Field guide.pdf",
        ];
        let links = [
            r"[Plan \[1\]](<Notes/Plan \[1\].md>)",
            "![Moon (1)](<Images/Moon (1).png>)",
            "[Field guide](<Field guide.pdf>)",
        ];
        let source = "selected\r\nAn observing note with wrapped text, 星 and a target here.";
        let at = source.find("target").unwrap();
        for mode in [EditorMode::Markdown, EditorMode::Source] {
            let mut t = Self::new(source, 305., 380.);
            t.with(|e, _, cx| e.set_mode(mode, cx));
            t.select_many(vec![Selection::range(7, 1), Selection::caret(13)], 1);
            let selections = t.selections();
            let original = t.state();
            let position = t.point(at) + point(px(0.), px(8.));
            t.drop_references(&root, position, &files);
            let mut expected = source.to_owned();
            let joined = links.join("\r\n");
            expected.insert_str(at, &joined);
            assert_eq!(t.text(), expected);
            let end = at + joined.len();
            assert_eq!(t.range(), end..end);
            assert!(!t.selections().is_multiple());
            let dropped = t.state();
            t.key("cmd-z");
            assert_eq!(t.state(), original);
            assert_eq!(t.selections(), selections);
            t.key("cmd-shift-z");
            assert_eq!(t.state(), dropped);
            t.key("cmd-z");
            t.key("ctrl-cmd-r");
            t.drop_references(&root, position, &files);
            assert_eq!(t.state(), original);
        }

        let table = "|A|B|\n|-|-|\n|Cat|Dog|";
        let mut t = Self::new(table, 610., 350.);
        let position = t.point(table.find("Dog").unwrap() + 1) + point(px(0.), px(9.));
        t.drop_references(&root, position, &["a|b.md", "Field guide.pdf"]);
        assert_eq!(t.cell(1, 0), "Cat");
        assert_eq!(t.cell(1, 1), format!("D[a|b](a|b.md)\n{}og", links[2]));
        t.key("cmd-z");
        assert_eq!(t.text(), table);
        t.drop_references(&root, point(px(100.), px(3.)), &files[2..]);
        assert_eq!(t.text(), format!("{}\n\n{table}", links[2]));
        t.key("cmd-z");
        t.drop_references(&root, point(px(100.), px(300.)), &files[2..]);
        assert_eq!(t.text(), format!("{table}\n\n{}", links[2]));
        t.key("cmd-z");
        assert_eq!(t.text(), table);

        for (text, suffix) in [
            ("---\ntitle: Plan\n---", "\n\n"),
            ("---\ntitle: Plan\n---\n", ""),
        ] {
            for mode in [EditorMode::Markdown, EditorMode::Source] {
                let mut t = Self::new(text, 520., 280.);
                t.with(|e, _, cx| e.set_mode(mode, cx));
                t.frame();
                let p = t.point(1) + point(px(0.), px(9.));
                t.drop_references(&root, p, &files[2..]);
                assert_eq!(t.text(), format!("{text}{suffix}{}", links[2]));
                t.key("cmd-z");
                assert_eq!(t.text(), text);
            }
        }
        println!(
            "Passed Explorer links, embeds, wraps, CRLF, source, table cells and margins, metadata, read-only and undo/redo"
        );

        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let pdf = base.join("The [Moon].pdf");
        let png = base.join("Star.png");
        let note = base.join("Draft.md");
        fs::write(&pdf, b"%PDF-1.6").unwrap();
        ::image::RgbaImage::new(4, 3).save(&png).unwrap();
        let mut pending = Self::new("x", 510., 230.);
        let position = pending.point(1) + point(px(0.), px(8.));
        pending.mouse(PlatformInput::MouseMove(MouseMoveEvent {
            position,
            ..Default::default()
        }));
        pending.with(|e, w, cx| {
            let files = ExternalPaths([pdf.clone()].into_iter().collect());
            e.drop_files(&files, w, cx);
            assert!(e.importing_files());
            assert!(e.save_attachments(&note).is_err());
            e.set_mode(EditorMode::Source, cx);
            assert!(e.importing_files());
        });
        pending.frame();
        assert!(
            pending
                .text()
                .starts_with(r"x[The \[Moon\]](./attachments/")
        );
        pending.key("cmd-z");
        assert_eq!(pending.text(), "x");
        pending.with(|e, w, cx| {
            let files = ExternalPaths([png.clone(), base.join("missing.md")].into_iter().collect());
            e.drop_files(&files, w, cx);
        });
        draw(&mut pending.cx, pending.window);
        pending.with(|e, _, _| {
            assert!(!e.importing_files());
            assert!(std::mem::take(&mut e.error).contains("Couldn’t import files"));
        });
        assert_eq!(pending.text(), "x");
        assert!(!base.join("attachments").exists());
        println!(
            "Passed Save during import, switching to source while loading and all-or-nothing Finder failure"
        );

        let mut t = Self::new("one\r\ntwo", 610., 350.);
        t.select(3, 0);
        let before = t.state();
        let to = t.point(6) + point(px(0.), px(7.));
        let from = t.point(0);
        t.finder_drag(to, std::slice::from_ref(&pdf));
        assert!(t.with(|e, _, _| e.hovering_files()));
        t.key("escape");
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Submit {
            position: to,
        }));
        assert!(!t.with(|e, _, cx| e.hovering_files() || cx.has_active_drag()));
        assert_eq!(t.state(), before);
        t.finder_drag(from, &[pdf.clone(), png.clone()]);
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Pending {
            position: to,
        }));
        assert_eq!(t.state(), before);
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Submit {
            position: to,
        }));
        let after = t.state();
        assert!(
            after
                .0
                .starts_with("one\r\nt[The \\[Moon\\]](./attachments/The-"),
            "{}",
            after.0
        );
        assert!(after.0.contains(".pdf)\r\n![](attachments/pasted-image-"));
        assert!(after.0.ends_with(".png)wo"));
        assert_eq!(after.1, before.1);
        t.key("cmd-z");
        assert_eq!(t.state(), before);
        t.with(|e, _, _| e.save_attachments(&note)).unwrap();
        assert!(!base.join("attachments").exists());
        t.key("cmd-shift-z");
        assert_eq!(t.state(), after);
        t.with(|e, _, _| e.save_attachments(&note)).unwrap();
        let (_, tail) = after.0.split_once("](./").unwrap();
        assert_eq!(
            fs::read(base.join(tail.split_once(')').unwrap().0)).unwrap(),
            fs::read(&pdf).unwrap()
        );
        assert_eq!(fs::read_dir(base.join("attachments")).unwrap().count(), 2);
        t.key("cmd-z");
        t.key("ctrl-cmd-r");
        t.finder_drag(to, std::slice::from_ref(&pdf));
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Submit {
            position: to,
        }));
        assert_eq!(t.state(), before);
        t.key("ctrl-cmd-r");
        t.with(|e, _, cx| e.set_mode(EditorMode::PlainText, cx));
        t.frame();
        t.finder_drag(to, std::slice::from_ref(&pdf));
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Submit {
            position: to,
        }));
        assert_eq!(t.state(), before);

        let source = "a line of text\n".repeat(90);
        let mut t = Self::new(&source, 510., 230.);
        let edge = point(px(62.), px(227.));
        t.finder_drag(edge, &[pdf]);
        for _ in 0..10 {
            t.cx.advance_clock(Duration::from_millis(45));
            t.frame();
        }
        let top = t.with(|e, _, _| e.list.logical_scroll_top().item_ix);
        assert!(top > 0);
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Exited));
        t.cx.advance_clock(Duration::from_millis(200));
        t.frame();
        assert_eq!(t.with(|e, _, _| e.list.logical_scroll_top().item_ix), top);
        assert_eq!(t.text(), source);
        println!(
            "Passed mixed Finder drops, deferred save, explicit undo, rejection, edge scrolling and cancellation"
        );
    }
}
