//! Exercise the real command sheet, simulated macOS file chooser and
//! workspace tab routing. No actual network, browser or clipboard is used.
use super::super::{AppView, INVALID, Kind, LOCAL, Operation, menus};
use super::*;
use crate::standalone::Document;
use gpui::{
    AnyWindowHandle, ClipboardItem, Context, MouseButton, MouseDownEvent, MouseUpEvent,
    PlatformInput, Window, WindowHandle, point,
};
use gpui::{TestAppContext, TestDispatcher, px, size};
use std::{path::Path, sync::Arc, time::Duration};

struct Host {
    cx: TestAppContext,
    window: WindowHandle<AppView>,
}

impl Host {
    fn new(root: &Path, width: f32, height: f32) -> Self {
        let mut cx = TestAppContext::build_with_text_system(
            TestDispatcher::new(73),
            None,
            Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        cx.update(menus::install);
        let window = cx.open_window(size(px(width), px(height)), |w, cx| {
            AppView::new(Document::blank(), w, cx)
        });
        let mut host = Self { cx, window };
        host.update(|app, w, cx| {
            app.explorer.folder = Some(Arc::new(Folder::open(root).unwrap()));
            app.show_sheet(Kind::Commands, w, cx);
        });
        host.draw();
        host.keys("a r x i v enter");
        host.update(|app, w, cx| {
            let sheet = app.chrome.sheet.as_ref().unwrap();
            assert!(sheet.kind == Kind::Article && sheet.field.read(cx).has_focus(w));
        });
        host
    }

    fn update<R>(
        &mut self,
        f: impl FnOnce(&mut AppView, &mut Window, &mut Context<AppView>) -> R,
    ) -> R {
        self.window.update(&mut self.cx, f).unwrap()
    }

    fn draw(&mut self) {
        self.cx.run_until_parked();
        AnyWindowHandle::from(self.window)
            .update(&mut self.cx, |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        self.cx.run_until_parked();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(self.window.into(), keys);
        self.draw();
    }

    fn paste(&mut self, query: &str) {
        self.cx
            .update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(query.to_owned())));
        self.keys("cmd-a cmd-v");
    }

    fn pick(&mut self, paths: Option<Vec<PathBuf>>) {
        self.cx.simulate_path_prompt_response(|options| {
            assert!(options.files && options.multiple && !options.directories);
            paths
        });
        self.draw();
    }

    fn unavailable(&mut self) {
        self.paste("10.1234/Article");
        self.update(|app, w, cx| {
            app.download_article(
                Reference::parse("10.1234/Article").unwrap(),
                |reference, _| {
                    reference.download(|_, _| {
                        Ok(br#"{"message":{"URL":"https://publisher.test/record"}}"#.to_vec())
                    })
                },
                w,
                cx,
            );
            assert!(app.importing_article());
            assert!(
                app.chrome
                    .sheet
                    .as_ref()
                    .unwrap()
                    .field
                    .read(cx)
                    .input
                    .session
                    .is_read_only()
            );
        });
        self.draw();
        self.update(|app, _, cx| {
            let sheet = app.chrome.sheet.as_ref().unwrap();
            assert!(!app.importing_article());
            assert_eq!(sheet.article.error.as_deref(), Some(NO_PDF));
            assert_eq!(sheet.hits.len(), 4);
            assert!(!sheet.field.read(cx).input.session.is_read_only());
        });
    }

    fn click(&mut self, x: f32, y: f32) {
        let position = point(px(x), px(y));
        for event in [
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
        ] {
            AnyWindowHandle::from(self.window)
                .update(&mut self.cx, |_, w, cx| {
                    w.dispatch_event(event, cx);
                })
                .unwrap();
            self.draw();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.cx.quit();
    }
}

#[test]
fn validation_browser_retry_picker_cancel_and_input_reset_work_at_both_widths() {
    for (width, height) in [(1020., 670.), (340., 320.)] {
        let dir = tempfile::tempdir().unwrap();
        let mut h = Host::new(dir.path(), width, height);
        h.paste("https://example.test/untrusted.pdf");
        h.keys("enter");
        h.update(|app, _, _| {
            let sheet = app.chrome.sheet.as_ref().unwrap();
            assert_eq!(sheet.article.error.as_deref(), Some(INVALID));
            assert!(sheet.article.landing.is_none());
        });
        h.unavailable();
        for success in [false, true] {
            h.update(|app, w, cx| {
                app.open_article_page(
                    move |url| {
                        assert_eq!(url.as_str(), "https://publisher.test/record");
                        if success {
                            Ok(())
                        } else {
                            Err(io::Error::other("browser unavailable"))
                        }
                    },
                    w,
                    cx,
                );
            });
            h.draw();
            h.update(|app, _, cx| {
                let sheet = app.chrome.sheet.as_ref().unwrap();
                assert_eq!(
                    sheet.article.error.as_deref(),
                    (!success).then_some("browser unavailable")
                );
                assert!(sheet.article.landing.is_some());
                assert_eq!(sheet.field.read(cx).input.text(), "10.1234/Article");
            });
        }
        h.keys("shift-tab");
        h.update(|app, _, _| {
            let scroll = &app.chrome.sheet.as_ref().unwrap().article.scroll;
            let position = scroll.bounds_for_item(3).unwrap().center() + scroll.offset();
            assert!(
                scroll.bounds().contains(&position),
                "recovery must stay visible at {width}"
            );
        });
        h.keys("enter");
        h.keys("escape cmd-shift-p a");
        h.update(|app, _, cx| {
            assert!(app.importing_article());
            assert_eq!(
                app.chrome
                    .sheet
                    .as_ref()
                    .unwrap()
                    .field
                    .read(cx)
                    .input
                    .text(),
                "10.1234/Article"
            );
        });
        h.pick(None);
        h.update(|app, _, cx| {
            let sheet = app.chrome.sheet.as_ref().unwrap();
            assert_eq!(sheet.field.read(cx).input.text(), "10.1234/Article");
            assert!(sheet.article.landing.is_some());
        });
        h.paste("another");
        h.update(|app, _, _| {
            let sheet = app.chrome.sheet.as_ref().unwrap();
            assert!(sheet.article.landing.is_none() && sheet.article.error.is_none());
            assert_eq!(sheet.hits.len(), 2);
        });
        h.keys("escape");
        h.update(|app, _, cx| {
            let parent = app.chrome.sheet.as_ref().unwrap();
            assert!(parent.kind == Kind::Commands);
            assert_eq!(parent.field.read(cx).input.text(), "arxiv");
        });
        assert!(!h.cx.has_pending_prompt());
    }
}

#[test]
fn local_selection_validates_all_extensions_and_preserves_partial_success_with_open_action() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace");
    fs::create_dir(&workspace).unwrap();
    let source = dir.path().join("Study.PDF");
    fs::write(&source, fixture::document("Study", 1, false)).unwrap();
    let mut h = Host::new(&workspace, 1020., 670.);
    h.unavailable();
    h.keys("shift-tab enter");
    h.pick(Some(vec![source.clone(), dir.path().join("notes.md")]));
    h.update(|app, _, _| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.article.error.as_deref(), Some(LOCAL));
        assert!(sheet.article.landing.is_some());
        assert!(app.chrome.articles.is_empty());
    });
    assert!(!workspace.join("Study.PDF").exists());
    h.keys("enter");
    h.pick(Some(vec![source, dir.path().join("missing.pdf")]));
    h.update(|app, _, cx| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        assert_eq!(sheet.field.read(cx).input.text(), "10.1234/Article");
        assert!(
            sheet
                .article
                .error
                .as_ref()
                .unwrap()
                .contains("missing.pdf")
        );
        assert!(sheet.article.landing.is_some());
        assert_eq!(sheet.article.partial, Some(app.chrome.articles[0].id));
        assert!(app.file.pdf.is_none());
    });
    h.keys("tab enter");
    h.update(|app, _, _| {
        assert!(app.chrome.sheet.is_none());
        assert!(app.chrome.articles.is_empty());
        assert!(app.file.pdf.is_some());
        assert_eq!(
            app.file.resource().unwrap().file_name().unwrap(),
            "Study.PDF"
        );
    });
}

#[test]
fn multiple_local_pdfs_report_the_count_without_opening_a_reader() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("workspace");
    fs::create_dir(&workspace).unwrap();
    let sources: Vec<_> = ["One.pdf", "Two.pdf"]
        .iter()
        .map(|name| {
            let path = dir.path().join(name);
            fs::write(&path, fixture::document(name, 1, false)).unwrap();
            path
        })
        .collect();
    let mut h = Host::new(&workspace, 1020., 670.);
    h.keys("tab enter");
    h.pick(Some(sources));
    h.update(|app, _, _| {
        assert!(app.chrome.sheet.is_none());
        assert!(app.file.pdf.is_none());
        let notice = &app.chrome.articles[0];
        assert_eq!(notice.message, "2 PDFs added to this workspace.");
        assert!(notice.source.is_none());
    });
    assert!(workspace.join("One.pdf").exists() && workspace.join("Two.pdf").exists());
    h.cx.dispatcher.advance_clock(Duration::from_secs(7));
    h.draw();
    h.update(|app, _, _| assert!(app.chrome.articles.is_empty()));
}

#[test]
fn late_completion_only_belongs_to_the_original_dialog_and_workspace() {
    for scenario in [
        "same",
        "reopened",
        "switched",
        "switch-cancelled",
        "unmounted",
        "offline",
        "late-failure",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut h = Host::new(root, 1020., 670.);
        h.paste("1706.03762");
        let failed = matches!(scenario, "offline" | "late-failure");
        h.update(|app, w, cx| {
            app.download_article(
                Reference::parse("1706.03762").unwrap(),
                move |_, _| {
                    if failed {
                        Err(io::Error::other("offline").into())
                    } else {
                        Ok(fixture::document("Study", 1, false))
                    }
                },
                w,
                cx,
            );
            assert!(app.importing_article());
            match scenario {
                "switch-cancelled" => app.explorer.cancel_open(),
                "reopened" => app.explorer.folder = Some(Arc::new(Folder::open(root).unwrap())),
                "switched" => {
                    let other = root.join("New workspace");
                    fs::create_dir(&other).unwrap();
                    app.explorer.folder = Some(Arc::new(Folder::open(&other).unwrap()));
                }
                "unmounted" | "late-failure" => {
                    app.dismiss_commands(w, cx);
                    app.show_sheet(Kind::Article, w, cx);
                }
                _ => {}
            }
        });
        h.draw();
        assert_eq!(root.join("1706.03762.pdf").is_file(), scenario == "same");
        assert!(!root.join("New workspace/1706.03762.pdf").exists());
        assert!(!h.cx.has_pending_prompt());
        h.update(|app, _, _| {
            assert!(!app.importing_article());
            assert!(app.file.pdf.is_none());
            assert_eq!(app.chrome.articles.len(), usize::from(scenario == "same"));
            // The command host also dismisses a sheet if its root was replaced.
            assert_eq!(
                app.chrome.sheet.is_none(),
                matches!(scenario, "same" | "reopened" | "switched"),
                "{scenario}"
            );
            assert_eq!(
                app.chrome
                    .sheet
                    .as_ref()
                    .and_then(|s| s.article.error.as_deref()),
                (scenario == "offline").then_some("offline")
            );
        });
    }
}

#[test]
fn retry_publishes_a_unique_pdf_and_only_an_explicit_action_can_open_the_original_revision() {
    for scenario in ["open", "switched", "replaced"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("10.1234-article.pdf"), b"original").unwrap();
        let mut h = Host::new(root, 1020., 670.);
        h.unavailable();
        h.update(|app, w, cx| {
            app.download_article(
                Reference::parse("10.1234/article").unwrap(),
                |_, _| Ok(fixture::document("Study", 1, false)),
                w,
                cx,
            );
        });
        h.draw();
        let path = root.join("10.1234-article 1.pdf");
        assert!(path.is_file());
        assert_eq!(
            fs::read(root.join("10.1234-article.pdf")).unwrap(),
            b"original"
        );
        h.update(|app, _, _| {
            assert!(app.chrome.sheet.is_none() && app.file.pdf.is_none());
            let notice = &app.chrome.articles[0];
            assert_eq!(notice.title, "PDF downloaded");
            assert!(notice.message.contains("10.1234-article 1.pdf"));
            if scenario == "switched" {
                let other = root.join("other");
                fs::create_dir(&other).unwrap();
                app.explorer.folder = Some(Arc::new(Folder::open(&other).unwrap()));
            } else if scenario == "replaced" {
                fs::write(&path, fixture::document("Changed", 2, false)).unwrap();
            }
        });
        h.click(905., 599.);
        h.update(|app, _, _| {
            assert!(app.chrome.articles.is_empty());
            assert_eq!(app.file.pdf.is_some(), scenario == "open");
            if scenario == "open" {
                assert_eq!(app.file.resource().unwrap(), path.canonicalize().unwrap());
            }
        });
        assert_eq!(h.cx.has_pending_prompt(), scenario != "open");
        if scenario != "open" {
            h.cx.simulate_prompt_answer("OK");
        }
    }
}

#[test]
fn late_picker_and_partial_batch_do_not_publish_into_a_new_dialog() {
    for picked in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        let source = dir.path().join("Study.pdf");
        fs::write(&source, fixture::document("Study", 1, false)).unwrap();
        let mut h = Host::new(&workspace, 1020., 670.);
        let paths = vec![source, dir.path().join("missing.pdf")];
        if !picked {
            h.keys("tab enter");
        }
        h.update(|app, w, cx| {
            if picked {
                let paths = paths.clone();
                app.import_article_pdfs(
                    Operation::Copying,
                    move |folder, transfer| Ok(Batch::copy(folder, paths, transfer)),
                    w,
                    cx,
                );
            }
            assert!(app.importing_article());
            app.dismiss_commands(w, cx);
            app.show_sheet(Kind::Article, w, cx);
        });
        if !picked {
            h.pick(Some(paths));
        }
        h.draw();
        assert!(!workspace.join("Study.pdf").exists());
        h.update(|app, _, _| {
            let sheet = app.chrome.sheet.as_ref().unwrap();
            assert!(sheet.article.error.is_none() && sheet.article.report.is_none());
            assert!(app.chrome.articles.is_empty());
            assert!(!app.importing_article());
        });
    }
}

#[test]
fn cancel_by_escape_or_pointer_keeps_the_query_and_rejects_late_results_after_retry() {
    for (width, height) in [(1020., 670.), (340., 320.)] {
        for pointer in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut h = Host::new(dir.path(), width, height);
            let query = "https://arxiv.org/abs/2501.12345v2";
            h.paste(query);
            // Hold the original request between network start and completion.
            let request =
                h.update(|app, _, cx| app.begin_article(Operation::Downloading, cx).unwrap());
            h.draw();
            if pointer {
                let position = h.update(|app, _, _| {
                    let scroll = &app.chrome.sheet.as_ref().unwrap().article.scroll;
                    let row = scroll.bounds_for_item(2).unwrap();
                    let x = if width > 500. {
                        row.right() - px(46.)
                    } else {
                        row.left() + px(42.)
                    };
                    let at = point(x, row.bottom() - px(16.)) + scroll.offset();
                    assert!(scroll.bounds().contains(&at));
                    at
                });
                h.click(position.x.into(), position.y.into());
            } else {
                h.keys("escape");
            }
            assert!(request.transfer.cancelled(), "{width} / pointer={pointer}");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
            h.update(|app, w, cx| {
                let sheet = app.chrome.sheet.as_ref().unwrap();
                assert!(!app.importing_article());
                assert!(sheet.field.read(cx).has_focus(w));
                assert_eq!(sheet.field.read(cx).input.text(), query);
                assert!(!sheet.field.read(cx).input.session.is_read_only());
                app.download_article(
                    Reference::parse(query).unwrap(),
                    |reference, _| {
                        reference.download(|url, kind| {
                            assert_eq!(kind, Content::Pdf);
                            assert_eq!(url, "https://arxiv.org/pdf/2501.12345v2");
                            Ok(fixture::document("Revised", 1, false))
                        })
                    },
                    w,
                    cx,
                );
                assert!(!app.finish_article(&request, cx));
                assert!(app.importing_article());
            });
            h.draw();
            assert!(dir.path().join("2501.12345v2.pdf").is_file());
            assert!(!dir.path().join("2501.12345.pdf").exists());
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
            h.update(|app, _, _| {
                assert!(app.chrome.sheet.is_none());
                assert_eq!(app.chrome.articles.len(), 1);
                assert_eq!(app.chrome.articles[0].title, "PDF downloaded");
            });
        }
    }
}

#[test]
fn duplicate_download_receipt_reuses_the_existing_file_but_rejects_a_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Host::new(dir.path(), 1020., 670.);
    let path = dir.path().join("10.5555-study.pdf");
    fs::write(&path, fixture::document("Original", 1, false)).unwrap();
    for query in ["10.5555/study", "https://doi.org/10.5555/STUDY"] {
        h.update(|app, w, cx| {
            if app.chrome.sheet.is_none() {
                app.show_sheet(Kind::Article, w, cx);
            }
            app.download_article(
                Reference::parse(query).unwrap(),
                |_, _| Ok(fixture::document("Original", 1, false)),
                w,
                cx,
            );
        });
        h.draw();
        h.update(|app, _, _| {
            assert_eq!(app.chrome.articles.len(), 1);
            assert_eq!(app.chrome.articles[0].title, "Already in workspace");
        });
        assert!(!dir.path().join("10.5555-study 1.pdf").exists());
    }
    fs::write(&path, fixture::document("Replaced", 1, false)).unwrap();
    h.click(905., 599.);
    h.update(|app, _, _| assert!(app.file.pdf.is_none()));
    assert!(h.cx.has_pending_prompt());
    h.cx.simulate_prompt_answer("OK");
}

#[test]
fn article_receipt_refuses_in_place_rewrite_before_background_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Host::new(dir.path(), 1020., 670.);
    h.update(|app, w, cx| {
        app.download_article(
            Reference::parse("2501.12345v2").unwrap(),
            |_, _| Ok(fixture::document("First", 1, false)),
            w,
            cx,
        );
    });
    h.draw();
    let path = dir.path().join("2501.12345v2.pdf");
    assert!(path.is_file());
    h.keys("cmd-shift-p");
    h.paste("Open imported PDF");
    h.update(|app, w, cx| {
        let sheet = app.chrome.sheet.as_ref().unwrap();
        let index = sheet.cursor;
        assert_eq!(sheet.entries[sheet.hits[index]].label, "Open imported PDF");
        app.run_command(index, w, cx);
        // Keep the inode. The queued read has not yet been dispatched.
        fs::write(&path, fixture::document("Other edition", 2, false)).unwrap();
    });
    h.draw();
    assert!(h.cx.has_pending_prompt());
    h.cx.simulate_prompt_answer("OK");
    h.update(|app, _, _| assert!(app.file.pdf.is_none() && app.chrome.articles.is_empty()));
}

#[test]
fn receipt_is_removed_on_workspace_switch_before_it_can_offer_a_stale_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Host::new(dir.path(), 1020., 670.);
    let other = tempfile::tempdir().unwrap();
    h.update(|app, w, cx| {
        app.download_article(
            Reference::parse("10.5555/study").unwrap(),
            |_, _| Ok(fixture::document("Study", 1, false)),
            w,
            cx,
        );
    });
    h.draw();
    h.update(|app, w, cx| {
        assert_eq!(app.chrome.articles.len(), 1);
        app.choose_folder(other.path().to_owned(), w, cx);
    });
    h.draw();
    h.update(|app, _, _| {
        assert_eq!(
            app.explorer.root(),
            Some(other.path().canonicalize().unwrap().as_path())
        );
        assert!(app.chrome.articles.is_empty());
    });
    assert!(dir.path().join("10.5555-study.pdf").exists());
    assert!(!other.path().join("10.5555-study.pdf").exists());
}
