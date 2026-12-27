//! Exercise the real key, paste, drop and deferred publication handlers on a
//! private TestPlatform pasteboard. Never consult the system pasteboard.
use super::*;
use std::io::Cursor;

fn pixel(red: u8, format: ::image::ImageFormat) -> Vec<u8> {
    let image = ::image::RgbaImage::from_pixel(4, 3, ::image::Rgba([red, 100, 120, 255]));
    let mut buffer = Cursor::new(Vec::new());
    image.write_to(&mut buffer, format).unwrap();
    buffer.into_inner()
}

fn image(red: u8) -> ClipboardEntry {
    ClipboardEntry::Image(Image {
        format: ImageFormat::Png,
        bytes: pixel(red, ::image::ImageFormat::Png),
        id: red.into(),
    })
}

fn paste_without_drawing(
    e: &mut PlainTextEditor,
    w: &mut Window,
    cx: &mut Context<PlainTextEditor>,
    red: u8,
) {
    cx.write_to_clipboard(image(red).into());
    e.menu_key("cmd-v", w, cx);
    assert!(e.importing_files());
}

fn path(link: &str) -> &str {
    assert!(link.starts_with("![](attachments/pasted-image-"), "{link}");
    link.strip_prefix("![](")
        .unwrap()
        .strip_suffix(')')
        .unwrap()
}

impl Check {
    fn paste_entries(&mut self, entries: Vec<ClipboardEntry>, key: &'static str) {
        self.with(|_, _, cx| cx.write_to_clipboard(ClipboardItem { entries }));
        self.key(key);
        self.frame();
        assert!(!self.with(|e, _, _| e.importing_files()));
    }

    pub(super) fn image_paste() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let note = base.join("note.md");
        let mut t = Self::new("one\r\nreplace\r\nthree", 780., 420.);
        t.select(12, 5);
        let before = t.state();
        t.paste_entries(vec![], "cmd-v");
        t.paste_entries(vec![image(9)], "cmd-shift-v");
        let non_image = ExternalPaths([base.join("item.txt")].into_iter().collect());
        t.paste_entries(vec![ClipboardEntry::ExternalPaths(non_image)], "cmd-v");
        assert_eq!(t.state(), before);
        t.key("ctrl-cmd-r");
        t.paste_entries(vec![image(9)], "cmd-v");
        t.key("ctrl-cmd-r");
        assert_eq!(t.state(), before);
        t.paste_entries(vec![image(9), "literal".to_string().into()], "cmd-shift-v");
        assert_eq!(t.text(), "one\r\nliteral\r\nthree");
        t.key("cmd-z");
        t.paste_entries(
            vec![image(9), image(2), image(9), "literal".to_string().into()],
            "cmd-v",
        );
        let after = t.state();
        let pieces = after.0.split("\r\n").collect::<Vec<_>>();
        assert_eq!(pieces.len(), 5);
        assert_eq!((pieces[0], pieces[4]), ("one", "three"));
        let a = path(pieces[1]);
        let b = path(pieces[2]);
        assert_eq!(a, path(pieces[3]));
        assert_ne!(a, b);
        assert_eq!(t.range().start, after.0.rfind("\r\n").unwrap());
        assert!(!base.join("attachments").exists());
        t.key("cmd-z");
        assert_eq!(t.state(), before);
        t.with(|e, _, _| e.save_attachments(&note)).unwrap();
        assert!(!base.join("attachments").exists());
        t.key("cmd-shift-z");
        assert_eq!(t.state(), after);
        t.select(0, 0);
        assert!(
            !t.visible(1).contains("attachments"),
            "local preview before first save"
        );
        t.with(|e, _, _| e.save_attachments(&note)).unwrap();
        t.with(|e, _, _| e.save_attachments(&note)).unwrap();
        assert_eq!(
            std::fs::read(base.join(a)).unwrap(),
            pixel(9, ::image::ImageFormat::Png)
        );
        assert_eq!(
            std::fs::read(base.join(b)).unwrap(),
            pixel(2, ::image::ImageFormat::Png)
        );
        assert_eq!(
            std::fs::read_dir(base.join("attachments")).unwrap().count(),
            2
        );
        t.with(|e, _, cx| e.set_resource_base(Some(base.clone()), cx));
        t.frame();
        let other = base.join("other");
        std::fs::create_dir(&other).unwrap();
        t.with(|e, _, _| e.save_attachments(&other.join("other.md")))
            .unwrap();
        assert!(other.join(b).is_file());

        let mut t = Self::new("one two", 600., 300.);
        t.select(4, 7);
        t.key("cmd-/");
        t.paste_entries(vec![image(2)], "cmd-v");
        assert_eq!(t.text(), format!("one {}", pieces[2]));
        t.key("cmd-z");
        t.with(|e, _, cx| e.set_mode(EditorMode::PlainText, cx));
        let before = t.state();
        t.paste_entries(vec![image(2)], "cmd-v");
        assert_eq!(t.state(), before);
        t.paste_entries(vec![image(2), "plain text".to_string().into()], "cmd-v");
        assert_eq!(t.text(), "one plain text");
        println!(
            "Passed private clipboard images, mixed payloads, plain paste, CRLF, read-only, undo, staged previews, Save and Save As"
        );
    }

    pub(super) fn delayed_paste() {
        let mut ordered = Self::new("text", 520., 280.);
        ordered.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 1);
            paste_without_drawing(e, w, cx, 2);
            e.complete_image(1, pixel(2, ::image::ImageFormat::Png), cx);
            assert_eq!(
                e.input.text(),
                "text",
                "second image must wait for the first"
            );
            e.complete_image(0, pixel(1, ::image::ImageFormat::Png), cx);
            assert!(!e.importing_files());
        });
        ordered.frame();
        let text = ordered.text();
        let joined = text.strip_suffix("text").unwrap();
        assert_eq!(joined.matches("![](").count(), 2);
        ordered.key("cmd-z");
        let first = ordered.text();
        let first = first.strip_suffix("text").unwrap();
        assert!(joined.starts_with(first));
        ordered.key("cmd-z");
        assert_eq!(ordered.text(), "text");
        ordered.select(4, 0);
        let original = ordered.state();
        ordered.with(|e, w, cx| {
            cx.write_to_clipboard(ClipboardItem {
                entries: vec![
                    image(2),
                    ClipboardEntry::Image(Image {
                        format: ImageFormat::Png,
                        bytes: b"damaged".to_vec(),
                        id: 7,
                    }),
                ],
            });
            e.menu_key("cmd-v", w, cx);
        });
        draw(&mut ordered.cx, ordered.window);
        ordered.with(|e, _, _| {
            assert!(!e.importing_files());
            assert!(std::mem::take(&mut e.error).contains("Couldn’t import image"));
        });
        assert_eq!(ordered.state(), original);
        ordered.key("cmd-shift-z");
        assert_eq!(
            ordered.text(),
            format!("{first}text"),
            "a failed import must preserve redo"
        );
        println!(
            "Passed out-of-order image workers, duplicate callback suppression, failed batch selection and redo preservation"
        );
        let mut t = Self::new("left right", 660., 380.);
        t.select(5, 10);
        t.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 1);
            e.input.select(0, false).unwrap();
            e.replace(None, "前 ", cx);
        });
        t.frame();
        let note = t.text();
        let link = note.strip_prefix("前 left ").unwrap();
        assert_eq!(first, link);
        path(link);
        assert_eq!(t.range(), 4..4);
        t.key("cmd-z");
        assert_eq!(t.text(), "前 left right");
        t.key("cmd-z");
        assert_eq!(t.text(), "left right");
        t.select(5, 10);
        t.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 1);
            e.replace(None, "other", cx);
        });
        t.frame();
        assert_eq!(t.text(), "left other");
        t.select(5, 5);
        t.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 2);
            e.menu_key("backspace", w, cx);
        });
        t.frame();
        assert_eq!(t.text(), "leftother");
        t.select(0, 0);
        t.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 1);
            paste_without_drawing(e, w, cx, 2);
            e.replace(None, "!", cx);
        });
        t.frame();
        assert!(t.text().starts_with(&format!("!{link}![](")));
        t.key("cmd-z");
        assert_eq!(t.text(), format!("!{link}leftother"));
        t.key("cmd-z");
        assert_eq!(t.text(), "!leftother");
        t.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 2);
            e.menu_key("ctrl-cmd-r", w, cx);
        });
        t.frame();
        assert_eq!(t.text(), "!leftother");
        assert!(!t.with(|e, _, _| e.importing_files()));
        for dispose in [false, true] {
            let mut t = Self::new("one", 420., 250.);
            t.with(|e, w, cx| {
                paste_without_drawing(e, w, cx, 2);
                if dispose {
                    e.input.session.dispose();
                } else {
                    e.input
                        .session
                        .replace_document("probe".into(), "two")
                        .unwrap();
                }
            });
            t.frame();
            assert!(!t.with(|e, _, _| e.importing_files()));
            assert_eq!(t.text(), if dispose { "one" } else { "two" });
        }

        let source = "top\n\n| A | B |\n| - | - |\n| Cat | Dog |\n\nend";
        let cat = source.find("Cat").unwrap();
        let mut t = Self::new(source, 820., 500.);
        t.select(cat, cat + 3);
        t.paste_entries(vec![image(1), image(2)], "cmd-v");
        assert!(t.cell(1, 0).starts_with(&format!("{link}\n![](")));
        assert_eq!(t.cell(1, 1), "Dog");
        assert!(t.text().contains(")<br>![]("));
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        t.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 1);
            e.input.select(source.len(), false).unwrap();
        });
        t.frame();
        assert_eq!(t.cell(1, 0), link);
        assert_eq!(t.range().start, t.text().len());
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        let dog = source.find("Dog").unwrap();
        t.select(cat, cat + 3);
        t.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 1);
            e.input.select(dog, false).unwrap();
            assert!(e.markdown_input("Little ", cx));
        });
        t.frame();
        assert_eq!(t.cell(1, 0), link);
        assert_eq!(t.cell(1, 1), "Little Dog");
        assert_eq!(t.range().start, t.text().find("Dog").unwrap());
        t.key("cmd-z");
        assert_eq!(t.cell(1, 0), "Cat");
        assert_eq!(t.cell(1, 1), "Little Dog");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        t.select(cat, cat);
        t.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 1);
            paste_without_drawing(e, w, cx, 2);
            assert!(e.markdown_input("朝", cx));
        });
        t.frame();
        assert!(t.cell(1, 0).starts_with(&format!("朝{link}![](")));
        assert_eq!(t.range().start, t.text().find("Cat").unwrap());
        t.key("cmd-z");
        assert_eq!(t.cell(1, 0), format!("朝{link}Cat"));
        t.key("cmd-z");
        assert_eq!(t.cell(1, 0), "朝Cat");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        t.select(cat, cat);
        t.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 1);
            e.markdown_command(crate::markdown::Command::MoveColumnRight, cx);
        });
        t.frame();
        assert_eq!(t.cell(1, 0), "Dog");
        assert_eq!(t.cell(1, 1), "Cat");
        t.key("cmd-z");
        assert_eq!(t.text(), source);
        let mut t = Self::new("|A|B|\n|-|-|\n|Cat|Dog|", 650., 440.);
        t.with(|e, w, cx| {
            paste_without_drawing(e, w, cx, 1);
            paste_without_drawing(e, w, cx, 2);
        });
        t.frame();
        assert!(t.text().starts_with(&format!("{link}![](")), "{}", t.text());
        assert_eq!(t.cell(1, 0), "Cat");
        t.key("cmd-z");
        assert_eq!(t.text(), format!("{link}\n\n|A|B|\n|-|-|\n|Cat|Dog|"));
        println!(
            "Passed deferred paste ordering, rebasing, replacement cancellation, lock, cell encoding, repadding, reordered columns, virtual edges and blur without stealing the caret"
        );
    }

    pub(super) fn drop_images() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let a = base.join("a photo.TIFF");
        let b = base.join("b.png");
        std::fs::write(&a, pixel(72, ::image::ImageFormat::Tiff)).unwrap();
        std::fs::write(&b, pixel(20, ::image::ImageFormat::Png)).unwrap();
        // A directory in a mixed selection must not be read or copied.
        let paths = ExternalPaths([a, base.join("empty"), b].into_iter().collect());
        std::fs::create_dir(base.join("empty")).unwrap();
        let mut t = Self::new("start\nend", 740., 380.);
        t.select(0, 3);
        let position = t.point(6) + point(px(0.), px(7.));
        let before = t.state();
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Entered {
            position,
            paths: paths.clone(),
        }));
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Pending { position }));
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Exited));
        assert_eq!(t.state(), before);
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Entered {
            position,
            paths: paths.clone(),
        }));
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Pending { position }));
        t.mouse(PlatformInput::FileDrop(FileDropEvent::Submit { position }));
        t.frame();
        let text = t.text();
        let links = text
            .strip_prefix("start\n")
            .unwrap()
            .strip_suffix("end")
            .unwrap();
        let (first, second) = links.split_once('\n').unwrap();
        assert!(path(first).ends_with(".png"));
        assert_ne!(path(first), path(second));
        assert_eq!(t.range(), 0..3);
        t.with(|e, _, _| e.save_attachments(&base.join("note.md")))
            .unwrap();
        assert_eq!(
            ::image::guess_format(&std::fs::read(base.join(path(first))).unwrap()).unwrap(),
            ::image::ImageFormat::Png
        );
        t.key("cmd-z");
        assert_eq!(t.state(), before);
        t.paste_entries(vec![ClipboardEntry::ExternalPaths(paths)], "cmd-v");
        assert_eq!(t.text(), format!("{links}rt\nend"));
        t.key("cmd-z");
        assert_eq!(t.state(), before);
        println!(
            "Passed native file drag, exit, drop at pointer, mixed paths, TIFF conversion, pasted files and isolated undo"
        );
    }
}

// The same macOS graphics services used for Metal snapshots are required
// for hardware AVIF decoding. Keep these checks in the native rendering run.
#[cfg(target_os = "macos")]
impl Check {
    pub(super) fn native_image_paste() {
        // Two bands of solid color encoded on macOS, red above blue.
        const AVIF: &[u8] = include_bytes!("../../../tests/data/clipboard.avif");
        let (pixels, _) = rich::images::decode(AVIF, true).unwrap();
        let rgba = pixels.into_rgba8();
        assert_eq!(rgba.dimensions(), (24, 18));
        assert!(rgba.get_pixel(4, 4).0[0] > 170);
        assert!(rgba.get_pixel(4, 14).0[2] > 170);

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("bands.avif");
        std::fs::write(&source, AVIF).unwrap();
        let files = ExternalPaths([source].into_iter().collect());
        let mut t = Self::new("original", 420., 300.);
        t.select(8, 0);
        let before = t.state();
        t.paste_entries(vec![ClipboardEntry::ExternalPaths(files)], "cmd-v");
        let link = t.text();
        let saved = path(&link);
        assert!(saved.ends_with(".avif"));
        t.with(|e, _, _| e.save_attachments(&dir.path().join("image.md")))
            .unwrap();
        assert_eq!(std::fs::read(dir.path().join(saved)).unwrap(), AVIF);
        t.key("cmd-z");
        assert_eq!(t.state(), before);
        println!("Passed macOS AVIF color, orientation, original attachment bytes and paste undo");
    }
}
