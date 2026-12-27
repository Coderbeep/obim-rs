#[cfg(feature = "markdown-check")]
use super::{AppView, Arc, Document, PathBuf, TestAppContext, TestDispatcher, px, size};
use super::{Destination, fs, pdf, render};
use objc2::AnyThread;
use objc2_foundation::NSData;
use objc2_pdf_kit::PDFDocument;

#[cfg(feature = "markdown-check")]
#[test]
fn export_controls_preview_and_persistence() {
    super::check::run(None)
}

fn read_pdf(bytes: &[u8]) -> (usize, String) {
    objc2::rc::autoreleasepool(|_| {
        let data = NSData::with_bytes(bytes);
        // SAFETY: immutable bytes and the PDFKit objects stay on this thread.
        unsafe {
            let doc = PDFDocument::initWithData(PDFDocument::alloc(), &data).unwrap();
            (doc.pageCount(), doc.string().unwrap().to_string())
        }
    })
}

#[test]
fn export_pages_preserve_reading_order_unicode_and_hide_yaml() {
    let mut source = String::from(
        "---\r\nsecret: private\r\n---\r\n# First page\n\n**Café** 東京 *naïve* [Moon](https://example.com)\n\n",
    );
    source.push_str(&"A full line of body text.\n\n".repeat(155));
    source.push_str("Last line");
    let bytes = render::pdf(
        "Observations",
        &source,
        Default::default(),
        false,
        &Default::default(),
        false,
    )
    .unwrap();
    let (pages, text) = read_pdf(&bytes);
    assert!(pages >= 3);
    assert!(!text.contains("secret") && !text.contains("private"));
    assert!(text.contains("Observations") && text.contains("First page"));
    assert!(
        text.contains("Café") && text.contains("東京") && text.contains("naïve"),
        "{text}"
    );
    assert!(text.contains("Moon") && !text.contains("example.com"));
    assert_eq!(text.matches("A full line").count(), 155);
    assert!(text.ends_with("Last line"));
}

#[test]
fn export_refuses_open_linked_implicit_or_changed_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().canonicalize().unwrap().join("Book.pdf");
    let original = pdf::fixture::document("Original", 1, false);
    let late = Destination::new(dest.clone(), &[]).unwrap();
    fs::write(&dest, &original).unwrap();
    assert!(late.write(&original).is_err());
    assert!(Destination::new(dest.clone(), std::slice::from_ref(&dest)).is_err());
    assert!(Destination::new(dest.with_extension(""), &[]).is_err());
    let link = dir.path().join("Link.pdf");
    std::os::unix::fs::symlink(&dest, &link).unwrap();
    assert!(Destination::new(link, &[]).is_err());
    let hard = dir.path().join("Hard.pdf");
    fs::hard_link(&dest, &hard).unwrap();
    assert!(Destination::new(dest.clone(), &[]).is_err());
    fs::remove_file(hard).unwrap();
    let permissions = fs::metadata(&dest).unwrap().permissions();
    let mut locked = permissions.clone();
    locked.set_readonly(true);
    fs::set_permissions(&dest, locked).unwrap();
    assert!(Destination::new(dest.clone(), &[]).is_err());
    fs::set_permissions(&dest, permissions).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), original);
    let earlier = Destination::new(dest.clone(), &[]).unwrap();
    fs::write(&dest, "other file").unwrap();
    assert!(earlier.write(&original).is_err());
    assert!(Destination::new(dest.clone(), &[]).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"other file");
}

#[cfg(feature = "markdown-check")]
#[test]
fn export_dialog_uses_the_draft_and_cancelling_leaves_disk_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("Article.md");
    let dest = dir.path().join("Printed");
    fs::write(&note, "on disk").unwrap();
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(73),
        None,
        Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    let win = cx.open_window(size(px(860.), px(650.)), |w, cx| {
        AppView::new(Document::load(&note, false).unwrap(), w, cx)
    });
    let export = |cx: &mut TestAppContext, selection: Option<PathBuf>| {
        let cancelled = selection.is_none();
        win.update(cx, |app, w, cx| {
            if !app.chrome.export.open() {
                app.export_note_pdf(w, cx);
            }
            assert!(app.chrome.export.open() && !app.busy);
            app.confirm_export(w, cx);
            assert!(app.busy);
        })
        .unwrap();
        cx.simulate_new_path_selection(|_| selection);
        cx.run_until_parked();
        win.update(cx, |app, _, cx| {
            assert!(!app.busy && app.changed(cx));
            assert_eq!(app.chrome.export.open(), cancelled);
            assert_eq!(app.chrome.export.notice.is_some(), !cancelled);
            assert_eq!(app.editor.read(cx).input.text(), "draft on disk");
        })
        .unwrap();
        assert_eq!(fs::read_to_string(&note).unwrap(), "on disk");
    };
    win.update(&mut cx, |app, _, cx| {
        app.editor.update(cx, |editor, cx| {
            editor.input.replace(None, "draft ").unwrap();
            cx.notify();
        });
    })
    .unwrap();
    export(&mut cx, None);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    export(&mut cx, Some(dest.clone()));
    let output = dest.with_extension("pdf");
    let (pages, text) = read_pdf(&fs::read(&output).unwrap());
    assert_eq!(pages, 1);
    assert!(text.contains("Article") && text.contains("draft on disk"));
    export(&mut cx, Some(output.clone()));
    assert_eq!(read_pdf(&fs::read(output).unwrap()).1, text);
    cx.quit();
}

#[test]
fn remembered_layout_migrates_legacy_type_and_limits_invalid_values() {
    use super::{
        Options,
        options::{Direction, Paper, Theme},
    };
    let o = Options::read(&serde_json::json!({
        "pageSize":"letter","orientation":"landscape","columns":3,
        "columnGapMm":55,"marginMm":-1,"fontSizePx":18,"theme":"dark","includeTitle":false,
    }));
    assert_eq!(
        o,
        Options {
            page_size: Paper::Letter,
            orientation: Direction::Landscape,
            columns: 3,
            column_gap_mm: 30.,
            margin_mm: 5.,
            scale_percent: 120.,
            theme: Theme::Dark,
            include_title: false,
        }
    );
    let persisted = serde_json::to_value(o).unwrap();
    assert_eq!(Options::read(&persisted), o);
    assert_eq!(
        Options::read(
            &serde_json::json!({"pageSize":true,"theme":123,"columns":4,"includeTitle":null})
        ),
        Options::default()
    );
    assert_eq!(
        Options::read(&serde_json::json!({"scalePercent":99,"fontSizePx":90})).scale_percent,
        99.
    );
}

#[test]
fn three_columns_landscape_preview_matches_the_exported_first_page_in_both_themes() {
    use super::{
        Options,
        options::{Direction, Paper, Theme},
    };
    let mut source = String::new();
    for index in 0..250 {
        source.push_str(&format!("Row {index:03}\n\n"));
    }
    for dark in [false, true] {
        let options = Options {
            page_size: Paper::Letter,
            orientation: Direction::Landscape,
            columns: 3,
            column_gap_mm: 18.,
            margin_mm: 22.,
            scale_percent: 95.,
            theme: Theme::Current,
            include_title: false,
        };
        let draw = |preview| {
            render::pdf(
                "Hidden",
                &source,
                options,
                dark,
                &Default::default(),
                preview,
            )
            .unwrap()
        };
        let exported = draw(false);
        let sample = draw(true);
        assert_eq!(read_pdf(&sample).0, 1);
        let (pages, body) = read_pdf(&exported);
        assert!(pages >= 3);
        assert!(!body.contains("Hidden"));
        assert_eq!(body.matches("Row ").count(), 250);
        let raster = pdf::preview_page(&sample, 792).unwrap();
        assert_eq!(raster.dimensions(), (792, 612));
        let bg = raster.get_pixel(1, 1);
        assert_eq!(bg[0] < 128, dark);
        assert_eq!(
            raster.as_raw(),
            pdf::preview_page(&exported, 792).unwrap().as_raw()
        );
        // All three reading columns carry text and the margins remain empty.
        let ink = |x: u32| (0..612).any(|y| raster.get_pixel(x, y)[0].abs_diff(bg[0]) > 100);
        assert!(!(0..58).any(ink));
        for start in [62, 302, 542] {
            assert!((start..start + 65).any(ink), "empty column near {start}");
        }
    }
}

#[test]
fn markup_preserves_literal_aliases_and_restricts_clickable_annotations() {
    let source = r#"> [!tip] Check altitude

- [x] Observe
- [ ] Record

| Sky | UTC |
| --- | --- |
| Vega | 18h |

[[Atlas 50%.pdf#page=42|*literal* & p.42]] and [[ordinary|note]].
[Website](https://example.org/stars) [No](javascript:alert) [Local](file:///tmp/other)
See https://example.org/atlas.
<script>visible()</script>"#;
    let bytes = render::pdf(
        "Title",
        source,
        Default::default(),
        false,
        &Default::default(),
        false,
    )
    .unwrap();
    let (_, body) = read_pdf(&bytes);
    for part in [
        "TIP",
        "Check altitude",
        "Observe",
        "Record",
        "Sky",
        "18h",
        "*literal* & p.42",
        "[[ordinary|note]]",
        "Website",
        "<script>visible()</script>",
    ] {
        assert!(body.contains(part), "missing {part} in {body}");
    }
    assert!(!body.contains("[!tip]") && !body.contains("Atlas 50"));
    let file = lopdf::Document::load_mem(&bytes).unwrap();
    let page = file.get_pages()[&1];
    let annotations = file.get_page_annotations(page).unwrap();
    let targets: Vec<_> = annotations
        .iter()
        .filter_map(|annotation| {
            let raw = annotation.get(b"A").ok()?;
            let (_, action) = file.dereference(raw).ok()?;
            Some(
                String::from_utf8_lossy(
                    action
                        .as_dict()
                        .ok()?
                        .get_deref(b"URI", &file)
                        .ok()?
                        .as_str()
                        .ok()?,
                )
                .to_string(),
            )
        })
        .collect();
    assert!(
        targets.iter().any(|url| url == "https://example.org/stars"),
        "{targets:?} {annotations:?}"
    );
    assert!(
        targets.iter().any(|url| url == "Atlas%2050%25.pdf#page=42"),
        "{targets:?}"
    );
    assert!(
        targets.iter().any(|url| url == "https://example.org/atlas"),
        "{targets:?}"
    );
    assert!(
        !targets
            .iter()
            .any(|url| url.starts_with("javascript:") || url.starts_with("file:"))
    );
}

#[test]
fn math_renders_inline_parenthesized_and_display_equations_while_leaving_code_literal() {
    let source = r#"Before $a^2$ then \(b^2\) after.

$$
\frac{1}{2}
$$

`\(literal\)` and `$cost$`."#;
    let bytes = render::pdf(
        "Title",
        source,
        Default::default(),
        true,
        &Default::default(),
        false,
    )
    .unwrap();
    let (_, body) = read_pdf(&bytes);
    assert!(
        body.contains("Before")
            && body.contains("after.")
            && body.contains(r"\(literal\)")
            && body.contains("$cost$"),
        "{body}"
    );
    assert!(
        !body.contains("a^2") && !body.contains("b^2") && !body.contains("frac"),
        "{body}"
    );
    let file = lopdf::Document::load_mem(&bytes).unwrap();
    let images = file.get_page_images(file.get_pages()[&1]).unwrap();
    assert!(images.len() >= 3, "missing equation images");
}

#[test]
fn open_is_a_single_use_expiring_receipt_bound_to_the_exported_revision() {
    use super::{Notice, OPEN_LIFETIME, State};
    use std::time::Instant;
    use uuid::Uuid;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().canonicalize().unwrap().join("Book #50%.pdf");
    let bytes = pdf::fixture::document("Original", 1, false);
    let source = Destination::new(dest.clone(), &[])
        .unwrap()
        .write(&bytes)
        .unwrap();
    let id = Uuid::new_v4();
    let now = Instant::now();
    let make = || State {
        dialog: None,
        notice: Some(Notice {
            id,
            source: source.clone(),
            expires: now + OPEN_LIFETIME,
        }),
    };
    let mut state = make();
    assert!(state.take_open_url(Uuid::new_v4(), now).is_err());
    let url = state.take_open_url(id, now).unwrap();
    assert_eq!(url.to_file_path().unwrap(), dest);
    assert!(state.take_open_url(id, now).is_err());
    assert!(make().take_open_url(id, now + OPEN_LIFETIME).is_err());
    fs::write(
        &dest,
        pdf::fixture::document("Edited by another app", 2, false),
    )
    .unwrap();
    assert!(make().take_open_url(id, now).is_err());
}

#[cfg(feature = "markdown-check")]
#[test]
fn export_includes_only_approved_local_and_staged_images() {
    use obim_native_editor::surface::StagedAttachments;
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let note = root.join("Article.md");
    let file = root.join("chart.png");
    image::RgbaImage::from_pixel(100, 54, image::Rgba([241, 53, 12, 255]))
        .save(&file)
        .unwrap();
    let image = fs::read(&file).unwrap();
    let staged = format!(
        "attachments/plot-{}.png",
        &format!("{:x}", Sha256::digest(&image))[..24]
    );
    let staged_image = StagedAttachments::recover(vec![(staged.clone(), image.into())]).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let other = outside.path().join("outside.png");
    fs::copy(&file, &other).unwrap();
    std::os::unix::fs::symlink(&other, root.join("link.png")).unwrap();
    let source = format!(
        "![local](chart.png)\n\n![staged]({staged})\n\n![remote](https://example.com/image.png)\n\n![redirect](link.png)"
    );
    fs::write(&note, &source).unwrap();
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(73),
        None,
        Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    let win = cx.open_window(size(px(860.), px(650.)), |w, cx| {
        AppView::new(Document::load(&note, false).unwrap(), w, cx)
    });
    let assets = win
        .update(&mut cx, |app, _, cx| {
            app.editor.update(cx, |editor, _| {
                editor.set_staged_attachments(staged_image);
                editor.print_resources()
            })
        })
        .unwrap();
    assert!(assets.picture("chart.png", false).is_some());
    assert!(assets.picture(&staged, false).is_some());
    assert!(assets.picture("link.png", false).is_none());
    assert!(
        assets
            .picture("https://example.com/image.png", false)
            .is_none()
    );
    let bytes = render::pdf("Title", &source, Default::default(), false, &assets, false).unwrap();
    let (_, body) = read_pdf(&bytes);
    assert!(
        !body.contains("local")
            && !body.contains("staged")
            && body.contains("remote")
            && body.contains("redirect"),
        "{body}"
    );
    let rendered = pdf::preview_page(&bytes, 600).unwrap();
    // The preview uses little-endian premultiplied BGRA, including its inline images.
    assert!(
        rendered
            .pixels()
            .filter(|pixel| pixel[2] > 220 && pixel[1] < 80 && pixel[0] < 55)
            .count()
            > 4000
    );
    assert!(!root.join(&staged).exists());
    cx.quit();
}

#[cfg(feature = "markdown-check")]
#[test]
fn save_panel_cannot_publish_after_owner_change() {
    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("Article.md");
    let output = dir.path().join("Book.pdf");
    fs::write(&note, "on disk").unwrap();
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(33),
        None,
        Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    let win = cx.open_window(size(px(860.), px(650.)), |w, cx| {
        AppView::new(Document::load(&note, false).unwrap(), w, cx)
    });
    win.update(&mut cx, |app, w, cx| {
        app.export_note_pdf(w, cx);
        app.confirm_export(w, cx);
        assert!(app.busy);
        app.file.id = uuid::Uuid::new_v4();
    })
    .unwrap();
    cx.simulate_new_path_selection(|_| Some(output.clone()));
    cx.run_until_parked();
    win.update(&mut cx, |app, w, cx| {
        assert!(!app.busy);
        assert!(app.chrome.export.dialog.as_ref().unwrap().error.is_some());
        assert!(app.chrome.export.notice.is_none());
        app.close_export(w, cx);
    })
    .unwrap();
    assert!(!output.exists());
    cx.quit();
}

#[test]
fn table_rows_keep_selectable_text_and_continue_oversized_cells() {
    let source = format!(
        "| Quantity | Comments |\n| ---: | :--- |\n| 42 | {} **Done** |\n| 60 | Last |\n\nAfter table",
        "word ".repeat(1200)
    );
    let bytes = render::pdf(
        "Measurements",
        &source,
        Default::default(),
        false,
        &Default::default(),
        false,
    )
    .unwrap();
    let (pages, body) = read_pdf(&bytes);
    assert!(pages >= 3);
    assert_eq!(body.matches("word").count(), 1200);
    for text in [
        "Measurements",
        "Quantity",
        "Comments",
        "42",
        "Done",
        "60",
        "Last",
        "After table",
    ] {
        assert_eq!(body.matches(text).count(), 1, "{text}");
    }
}

#[cfg(feature = "markdown-check")]
#[test]
fn retry_keeps_options_and_captures_the_draft_after_the_save_panel() {
    let dir = tempfile::tempdir().unwrap();
    let note = dir.path().join("Article.md");
    let output = dir.path().join("Book.pdf");
    fs::write(&note, "on disk").unwrap();
    fs::write(&output, "Unrelated content").unwrap();
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(93),
        None,
        Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    let win = cx.open_window(size(px(860.), px(650.)), |w, cx| {
        AppView::new(Document::load(&note, false).unwrap(), w, cx)
    });
    win.update(&mut cx, |app, w, cx| {
        app.export_note_pdf(w, cx);
        app.set_export_option(super::controls::Field::Title, 0., w, cx);
        app.confirm_export(w, cx);
    })
    .unwrap();
    cx.simulate_new_path_selection(|_| Some(output.clone()));
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(&output).unwrap(), "Unrelated content");
    let retry = dir.path().join("Revised.pdf");
    win.update(&mut cx, |app, w, cx| {
        assert!(!app.busy);
        let dialog = app.chrome.export.dialog.as_ref().unwrap();
        assert!(dialog.error.is_some() && !dialog.options.include_title);
        app.confirm_export(w, cx);
        app.editor.update(cx, |editor, cx| {
            editor.input.replace(None, "Latest draft ").unwrap();
            cx.notify();
        });
    })
    .unwrap();
    cx.simulate_new_path_selection(|_| Some(retry.clone()));
    cx.run_until_parked();
    let (_, body) = read_pdf(&fs::read(&retry).unwrap());
    assert_eq!(body, "Latest draft on disk");
    assert_eq!(fs::read_to_string(&note).unwrap(), "on disk");
    cx.quit();
}
