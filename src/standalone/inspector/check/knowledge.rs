//! Follow the result through the real dock, picker and per-tab history.
mod profile;
use super::*;
use std::path::{Path, PathBuf};

const TARGET: &str = "Field memory.md";
const NOTE: &str = "---\nproject: Atlas\nstage: testing\n---\n\n# Field memory\n\nA night walk changes what we remember.\n\n## Design\n\nKeep a quiet moment for a sketch after the walk.\n\nSee the [field kit](Kit.md).\n";
const JOURNAL: &str = "Observatory/Review.md";
const MENTION: &str = "[[Field memory#Design|dark adaptation]]";
const PHRASE: &str = "faint green afterimage";

fn fixtures(root: &Path) {
    for sub in ["Archive", "Observatory"] {
        fs::create_dir(root.join(sub)).unwrap();
    }
    fs::write(root.join(TARGET), NOTE).unwrap();
    fs::write(
        root.join("Kit.md"),
        "# Kit\n\nBring red paper and a pencil.",
    )
    .unwrap();
    fs::write(root.join("Archive/Review.md"), "---\nproject: Borealis\n---\n\n# Field reports\n\n## Route notes\n\nThe map in [Field memory](../Field%20memory.md) needs a scale.\n").unwrap();
    let record = "# Review\n\n## Arrival\n\nThe survey team took the north trail after sunset.\n\n";
    let log = "Trail notes from the approach to the ridge.\n\n".repeat(30)
        + "The temperature dropped as we climbed past the last pines.\n\n"
        + "We reached the marker just as the first stars appeared.\n\n"
        + "No lights on the ridge. We could hear the river.\n\n"
        + "The first group kept their screens off for the entire walk.\n\n"
        + "We compared their sketches at the overlook.\n\n"
        + "The faintest lines were easier to read on warm paper.\n\n";
    fs::write(root.join(JOURNAL), format!("---\nproject: Atlas\n---\n\n{record}{log}## Night vision\n\n🌕 A {PHRASE} after reading the map made {MENTION} the first thing to test.\n\nTurn off the phone before leaving the road.\n")).unwrap();
}

fn selection(h: &mut Check, file: &str, expected: &str) {
    h.draw();
    h.update(|app, w, cx| {
        assert_eq!(app.explorer.current.as_deref(), Some(Path::new(file)));
        let editor = app.editor.read(cx);
        assert!(editor.has_focus(w), "{file}");
        if !expected.is_empty() {
            let pt = obim_native_editor::surface::markdown_check::text_position(
                editor,
                editor.input.range().start,
            )
            .expect("passage laid out");
            let body = app.tabs.panes[0].body.get();
            assert!(
                body.contains(&pt),
                "passage {pt:?} should be visible inside {body:?}"
            );
        }
        assert_eq!(
            &editor.input.text()[editor.input.range()],
            expected,
            "{file}"
        );
    });
}

fn ready(h: &mut Check) {
    h.advance(125);
    h.draw();
    h.update(|app, w, _| {
        let panel = &app.inspector;
        assert!(panel.focus.is_focused(w));
        assert!(panel.backlinks.incoming && panel.settings.shows(Tab::Links));
        let list = panel.backlinks.page().unwrap();
        assert_eq!(list.rows.len(), 2);
        let link = &list.rows[1];
        assert_eq!(link.heading, "Night vision");
        assert!(link.excerpt.contains(PHRASE));
    });
}

// Click just to either side of the divider. Clicking the centre of each
// button would miss a sideways jump when the filter icon appears.
fn check_link_directions(h: &mut Check, compact: bool) {
    let bounds = group(h, 0);
    let mid = f32::from(bounds.center().x) - (metrics::CONTROL + 4.) / 2.;
    let y = f32::from(bounds.top()) + dock::HEADER + 15.;
    for pass in 0..2 {
        h.click(mid - 4., y);
        h.update(|app, _, _| assert!(!app.inspector.backlinks.incoming));
        if pass == 1 {
            h.capture(if compact {
                "knowledge-outgoing-compact.png"
            } else {
                "knowledge-outgoing.png"
            });
        }
        h.click(mid + 4., y);
        h.update(|app, _, _| {
            assert!(
                app.inspector.backlinks.incoming,
                "Backlinks moved away from its click target"
            )
        });
        ready(h);
        assert_eq!(group(h, 0), bounds);
    }
}

fn click_back(h: &mut Check) {
    let b = h.update(|app, _, _| app.tabs.panes[0].bounds.get());
    h.click(f32::from(b.left()) + 21., f32::from(b.top()) + 20.);
}

// Match the title and second line exactly so the render comparison catches
// changes to either type size, weight, baseline or horizontal positioning.
fn compare_link_text(output: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("Field.md"), "[Kit](Kit.md)").unwrap();
    fs::write(root.join("Empty.md"), "No references here.").unwrap();
    fs::write(root.join("Kit.md"), "# Kit.md\n\nSee [[Field]].").unwrap();
    for (dark, width, outgoing, incoming) in [
        (
            false,
            DEFAULT,
            "links-row-outgoing.png",
            "links-row-incoming.png",
        ),
        (
            true,
            MIN,
            "links-row-outgoing-narrow.png",
            "links-row-incoming-narrow.png",
        ),
    ] {
        let mut h = Check::new(Some(output.to_owned()), 1320., 790.);
        h.choose(&root);
        h.row("Field.md");
        h.update(|app, _, cx| {
            app.appearance(Some(dark), cx);
            app.inspector.settings.width = width;
        });
        for key in ["ctrl-cmd-i", "right", "right"] {
            h.key(key);
        }
        let bounds = group(&mut h, 0);
        // The virtual window renders at 2x. Isolate the two text lines,
        // excluding the leading tile, trailing action and passage below.
        let x = (f32::from(bounds.left()) + 45.) * 2.;
        let y = (f32::from(bounds.top()) + dock::HEADER + 36.) * 2.;
        let sample = |frame: &::image::RgbaImage| {
            ::image::imageops::crop_imm(frame, x as u32, y as u32, 132, 88).to_image()
        };
        let mut expected = None;
        h.capture_checked(outgoing, |frame| expected = Some(sample(frame)));
        let expected = expected.unwrap();
        for top in [0, 44] {
            let strip = ::image::imageops::crop_imm(&expected, 0, top, 132, 44).to_image();
            let bg = strip.get_pixel(0, 0);
            assert!(
                strip.pixels().filter(|pixel| *pixel != bg).count() > 80,
                "missing link text"
            );
        }
        h.key("b");
        h.advance(125);
        h.update(|app, _, _| {
            let page = app.inspector.backlinks.page().unwrap();
            assert_eq!(page.rows[0].heading, "Kit.md");
            assert_eq!(page.rows[0].excerpt, "See Field.");
        });
        h.capture_checked(incoming, |frame| {
            let actual = sample(frame);
            let changed = expected
                .pixels()
                .zip(actual.pixels())
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(
                changed, 0,
                "link title or subtitle shifted at {width} points"
            );
        });

        // Both empty messages begin with “No”. Compare this shared prefix
        // independently of their different lengths and wrapping.
        h.row("Empty.md");
        h.update(|app, w, cx| app.show_backlinks(w, cx));
        h.advance(160);
        h.update(|app, _, _| assert!(app.backlink_page().unwrap().is_empty()));
        let prefix = |frame: &::image::RgbaImage| {
            let left = (f32::from(bounds.left()) + 12.) * 2.;
            ::image::imageops::crop_imm(frame, left as u32, y as u32 + 12, 40, 48).to_image()
        };
        let mut first = None;
        h.capture_checked(
            if dark {
                "links-empty-incoming-narrow.png"
            } else {
                "links-empty-incoming.png"
            },
            |frame| first = Some(prefix(frame)),
        );
        let first = first.unwrap();
        assert!(first.pixels().any(|pixel| pixel != first.get_pixel(0, 0)));
        h.key("b");
        h.update(|app, _, _| {
            assert!(!app.inspector.backlinks.incoming);
            assert!(app.inspector.panel().rows.visible.is_empty());
        });
        h.capture_checked(
            if dark {
                "links-empty-outgoing-narrow.png"
            } else {
                "links-empty-outgoing.png"
            },
            |frame| {
                assert!(
                    prefix(frame) == first,
                    "empty link messages shifted at {width} points"
                );
            },
        );
    }
    println!(
        "Passed identical titles, subtitles and empty message alignment in both link directions at normal and minimum width."
    );
}

pub(super) fn run(output: Option<PathBuf>) {
    if let Some(dir) = output.as_deref() {
        compare_link_text(dir);
        profile::run(dir);
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("Field notes");
    fs::create_dir(&root).unwrap();
    fixtures(&root);
    let mut h = Check::new(output.clone(), 1320., 790.);
    h.choose(&root);
    h.row(TARGET);
    let at = NOTE.find("quiet moment").unwrap();
    h.update(|app, _, cx| {
        app.editor.update(cx, |ed, cx| {
            ed.go_to_offset(at, cx);
            ed.input.select(at + 12, true).unwrap();
            cx.notify();
        });
    });
    h.click(1300., 20.);
    let tab = tab_bounds(&mut h, Tab::Links).center();
    h.click(tab.x.into(), tab.y.into());
    let panel = group(&mut h, 0);
    check_link_directions(&mut h, false);
    h.capture("knowledge-backlinks.png");
    h.click(
        f32::from(panel.right()) - 21.,
        f32::from(panel.top()) + dock::HEADER + 15.,
    );
    for key in ["a", "f", "t", "e", "r"] {
        h.key(key);
    }
    let row = h.update(|app, w, cx| {
        let field = app.backlink_field().expect("filter button").read(cx);
        assert!(field.has_focus(w));
        let list = app.inspector.backlinks.page().unwrap();
        assert_eq!(list.scroll.item_count(), 1);
        list.scroll.bounds_for_item(0).expect("filtered mention")
    });
    h.capture("knowledge-backlinks-filtered.png");
    h.click(row.center().x.into(), row.center().y.into());
    selection(&mut h, JOURNAL, MENTION);
    h.capture("knowledge-passage.png");
    click_back(&mut h);
    selection(&mut h, TARGET, "quiet moment");

    // Click through an inspector property. Search within the resulting
    // scope, then verify both directions in the same history stack.
    let tab = tab_bounds(&mut h, Tab::Properties).center();
    h.click(tab.x.into(), tab.y.into());
    let bounds = h.update(|app, _, _| {
        let panel = app.inspector.panel();
        let i = panel.property_index(Cursor::Row(0)).unwrap();
        panel.wrapped.as_ref().unwrap().bounds_for_item(i).unwrap()
    });
    h.capture("knowledge-property.png");
    h.click(f32::from(bounds.left()) + 80., bounds.center().y.into());
    h.update(|app, w, cx| {
        assert!(app.explorer.name_field().unwrap().read(cx).has_focus(w));
    });
    h.query("green afterimage");
    h.capture("knowledge-filter.png");
    h.key("enter");
    selection(&mut h, JOURNAL, "green afterimage");
    h.key("cmd-alt-left");
    selection(&mut h, TARGET, "quiet moment");
    h.key("cmd-alt-right");
    selection(&mut h, JOURNAL, "green afterimage");

    let mut small = Check::new(output, 590., 512.);
    small.choose(&root);
    small.row(TARGET);
    small.update(|app, _, cx| app.appearance(Some(true), cx));
    small.key("cmd-shift-p");
    for key in ["b", "a", "c", "k", "l", "i", "n", "k", "s", "enter"] {
        small.key(key);
    }
    ready(&mut small);
    small.key("b");
    small.update(|app, _, _| assert!(!app.inspector.backlinks.incoming));
    small.key("b");
    ready(&mut small);
    check_link_directions(&mut small, true);
    for key in ["/", "m", "i", "s", "s"] {
        small.key(key);
    }
    small.update(|app, w, cx| {
        assert!(app.backlink_field().unwrap().read(cx).has_focus(w));
        assert_eq!(
            app.inspector.backlinks.page().unwrap().scroll.item_count(),
            0
        );
    });
    small.key("cmd-z");
    small.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.text(), NOTE));
    small.key("escape");
    ready(&mut small);
    for key in ["down", "down", "up", "down"] {
        small.key(key);
    }
    small.capture("knowledge-backlinks-compact.png");
    for key in ["/", "n", "i", "g", "h", "t"] {
        small.key(key);
    }
    small.capture("knowledge-backlinks-filtered-compact.png");
    small.key("tab");
    small.update(|app, w, cx| {
        assert!(app.inspector.focus.is_focused(w));
        assert_eq!(app.backlink_field().unwrap().read(cx).input.text(), "night");
        assert!(app.inspector.cursor == Some(Cursor::Row(0)));
    });
    small.key("enter");
    selection(&mut small, JOURNAL, MENTION);
    small.update(|app, _, _| assert!(!app.inspector.visible));
    small.key("cmd-alt-left");
    selection(&mut small, TARGET, "");
    // A compact Inspector must return on cancellation, and make room
    // for the selected passage when the picker succeeds.
    for key in ["ctrl-cmd-i", "right", "down", "alt-enter"] {
        small.key(key);
    }
    small.update(|app, _, _| assert!(app.explorer.picker_open()));
    small.key("escape");
    small.update(|app, w, _| {
        assert!(app.inspector.visible && app.inspector.focus.is_focused(w));
    });
    small.key("alt-enter");
    small.query("green afterimage");
    small.key("enter");
    selection(&mut small, JOURNAL, "green afterimage");
    small.update(|app, _, _| assert!(!app.inspector.visible));
    small.capture("knowledge-passage-compact.png");
    small.key("cmd-alt-left");
    selection(&mut small, TARGET, "");
    small.key("cmd-p");
    small.query(PHRASE);
    small.key("enter");
    selection(&mut small, JOURNAL, PHRASE);
    println!(
        "Passed both backlink routes, typed filtering, exact passages, focus and Back/Forward."
    );
}

#[cfg(test)]
mod tests {
    use super::{
        Check, EditorMode, JOURNAL, MENTION, NOTE, TARGET, Tab, dock, fixtures, group, px, ready,
        selection, tab_bounds,
    };

    fn with_links(plain: bool) -> (tempfile::TempDir, Check) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fixtures(&root);
        let mut h = Check::new(None, 1160., 660.);
        h.choose(&root);
        h.row(TARGET);
        h.update(|app, w, cx| {
            if plain {
                app.editor
                    .update(cx, |ed, cx| ed.set_mode(EditorMode::PlainText, cx));
            }
            app.show_backlinks(w, cx);
        });
        ready(&mut h);
        (dir, h)
    }

    #[test]
    fn knowledge_backlinks_ignore_target_parse_mode_and_queue_the_same_row_before_return() {
        let (_tmp, mut h) = with_links(true);
        h.key("down");
        h.key("down");
        h.key("enter");
        selection(&mut h, JOURNAL, MENTION);

        for (fast, enter) in [(true, "enter"), (false, "enter"), (true, "alt-enter")] {
            let (_tmp, mut h) = with_links(true);
            let before = h.update(|app, _, _| app.tabs.order().count());
            h.key("/");
            h.queue_key("r");
            if fast {
                h.update(|app, _, _| assert!(app.inspector.backlinks.filtering()));
                h.queue_key("down");
                h.queue_key(enter);
                h.draw();
            } else {
                h.draw();
                h.key("down");
                h.key(enter);
            }
            selection(&mut h, JOURNAL, MENTION);
            h.update(|app, _, _| {
                assert_eq!(
                    app.tabs.order().count(),
                    before + usize::from(enter == "alt-enter")
                )
            });
        }
    }

    #[test]
    fn knowledge_link_directions_keep_the_filter_slot_at_minimum_width() {
        let (_tmp, mut h) = with_links(false);
        h.update(|app, _, cx| {
            app.inspector.settings.width = super::MIN;
            cx.notify();
        });
        h.draw();
        super::check_link_directions(&mut h, false);
        let bounds = group(&mut h, 0);
        let y = f32::from(bounds.top()) + dock::HEADER + 15.;
        let search = f32::from(bounds.right()) - 21.;
        h.click(search, y);
        h.key("n");
        h.update(|app, w, cx| {
            assert!(app.backlink_field().unwrap().read(cx).has_focus(w));
        });
        // The same switch positions also work while the filter is open.
        let mid = f32::from(bounds.center().x) - (super::metrics::CONTROL + 4.) / 2.;
        h.click(mid - 4., y);
        h.click(search, y);
        h.update(|app, _, _| {
            assert!(!app.inspector.backlinks.incoming);
            assert!(app.backlink_field().is_none());
        });
        h.click(mid + 4., y);
        ready(&mut h);
    }

    #[test]
    fn knowledge_link_directions_share_the_same_split_height() {
        let (_tmp, mut h) = with_links(false);
        h.key("ctrl-shift-down");
        h.update(|app, _, cx| {
            let settings = &mut app.inspector.settings;
            settings.resize_pair(0, &settings.heights(600.), 900.);
            cx.notify();
        });
        h.draw();
        let before = [group(&mut h, 0), group(&mut h, 1)];
        assert!(before[1].size.height >= px(216.));
        for incoming in [false, true, false, true] {
            h.key("b");
            h.update(|app, _, _| assert_eq!(app.inspector.backlinks.incoming, incoming));
            assert_eq!([group(&mut h, 0), group(&mut h, 1)], before);
        }
    }

    #[test]
    fn knowledge_split_backlinks_refocus_does_not_target_a_background_selection() {
        let (_tmp, mut h) = with_links(false);
        h.update(|app, _, cx| {
            app.editor.update(cx, |ed, cx| {
                let at = NOTE.find("quiet moment").unwrap();
                ed.go_to_offset(at, cx);
                ed.input.select(at + 12, true).unwrap();
                assert!(ed.can_extract_text());
            });
        });
        h.key("ctrl-shift-down");
        h.key("/");
        h.key("r");
        h.update(|app, w, cx| {
            assert!(app.backlink_field().unwrap().read(cx).has_focus(w));
            assert!(!app.can_offer_extraction(w, cx));
        });
        h.key("cmd-shift-p");
        h.update(|app, w, cx| {
            assert!(app.chrome.sheet_open());
            assert!(!app.can_offer_extraction(w, cx));
        });
        h.key("escape");
        let outline = tab_bounds(&mut h, Tab::Outline).center();
        h.click(outline.x.into(), outline.y.into());
        h.update(|app, _, _| {
            assert_eq!(app.inspector.settings.tab, Tab::Outline);
            let settings = &mut app.inspector.settings;
            settings.resize_pair(0, &settings.heights(600.), 900.);
            assert!((settings.heights(600.)[1] - dock::MIN_PANE).abs() < 0.01);
        });
        h.draw();
        let bounds = group(&mut h, 1);
        assert!(bounds.size.height >= px(216.));
        h.click(
            f32::from(bounds.left()) + 64.,
            f32::from(bounds.top()) + dock::HEADER + 54.,
        );
        h.update(|app, w, cx| {
            assert!(app.backlink_field().unwrap().read(cx).has_focus(w));
            assert_eq!(app.inspector.settings.tab, Tab::Links);
        });
        h.key("cmd-a");
        h.key("r");
        h.update(|app, _, cx| {
            assert_eq!(app.backlink_field().unwrap().read(cx).input.text(), "r");
            assert_eq!(
                app.inspector.backlinks.page().unwrap().scroll.item_count(),
                2
            );
        });
        h.key("down");
        h.update(|app, _, _| assert!(app.inspector.cursor == Some(super::Cursor::Row(1))));
        h.key("enter");
        selection(&mut h, JOURNAL, MENTION);
        h.key("cmd-alt-left");
        selection(&mut h, TARGET, "quiet moment");
        h.key("cmd-f");
        h.update(|app, w, cx| {
            assert!(app.editor.read(cx).find_has_focus(w, cx));
            assert!(!app.can_offer_extraction(w, cx));
        });
    }

    #[test]
    fn knowledge_pending_passage_yields_to_an_edit_in_the_restored_backlink_filter() {
        let (_tmp, mut h) = with_links(false);
        h.key("/");
        h.key("cmd-p");
        h.query(super::PHRASE);
        h.queue_key("enter");
        h.update(|app, w, cx| {
            assert!(app.tabs.navigating.contains_key(&app.editor.entity_id()));
            assert!(app.backlink_field().unwrap().read(cx).has_focus(w));
        });
        h.queue_key("r");
        h.draw();
        h.update(|app, w, cx| {
            assert_eq!(
                app.explorer.current.as_deref(),
                Some(std::path::Path::new(TARGET))
            );
            let field = app.backlink_field().unwrap().read(cx);
            assert!(field.has_focus(w));
            assert_eq!(field.input.text(), "r");
        });
    }

    #[test]
    fn knowledge_pending_passage_yields_to_find_even_with_an_unchanged_caret() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fixtures(&root);
        let mut h = Check::new(None, 1160., 660.);
        h.choose(&root);
        h.row(TARGET);
        h.key("cmd-p");
        h.query(super::PHRASE);
        h.queue_key("enter");
        h.update(|app, _, _| assert!(app.tabs.navigating.contains_key(&app.editor.entity_id())));
        h.queue_key("cmd-f");
        h.draw();
        h.update(|app, w, cx| {
            assert!(app.editor.read(cx).find_has_focus(w, cx));
            assert_eq!(
                app.explorer.current.as_deref(),
                Some(std::path::Path::new(TARGET))
            );
            assert!(!app.tabs.navigating.contains_key(&app.editor.entity_id()));
        });
        h.key("escape");
        h.key("cmd-p");
        h.query(super::PHRASE);
        h.key("enter");
        selection(&mut h, JOURNAL, super::PHRASE);
        h.key("cmd-alt-left");
        selection(&mut h, TARGET, "");
    }

    #[test]
    fn knowledge_failed_backlink_stays_in_the_filter_and_escape_cancels_an_inflight_visit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fixtures(&root);
        let mut h = Check::new(None, 590., 512.);
        h.choose(&root);
        h.row(TARGET);
        h.update(|app, w, cx| app.show_backlinks(w, cx));
        ready(&mut h);
        for key in ["/", "n", "i", "g", "h", "t"] {
            h.key(key);
        }
        // Keep the inode and rewrite the source before the watcher has
        // published a new catalog. Neither the old row nor its offset is safe.
        std::fs::write(root.join(JOURNAL), "A different review").unwrap();
        h.key("enter");
        h.advance(125);
        h.update(|app, w, cx| {
            assert_eq!(
                app.explorer.current.as_deref(),
                Some(std::path::Path::new(TARGET))
            );
            assert!(app.inspector.visible);
            let field = app.backlink_field().unwrap().read(cx);
            assert!(field.has_focus(w));
            assert_eq!(field.input.text(), "night");
            assert_eq!(
                app.inspector.backlinks.page().unwrap().scroll.item_count(),
                0
            );
        });
        for key in ["cmd-a", "a", "r", "c"] {
            h.key(key);
        }
        h.queue_key("enter");
        h.queue_key("escape");
        h.draw();
        h.update(|app, w, _| {
            assert_eq!(
                app.explorer.current.as_deref(),
                Some(std::path::Path::new(TARGET))
            );
            assert!(app.inspector.visible && app.inspector.focus.is_focused(w));
            assert!(app.backlink_field().is_none());
        });
        h.key("down");
        h.key("enter");
        selection(
            &mut h,
            "Archive/Review.md",
            "[Field memory](../Field%20memory.md)",
        );
    }

    #[test]
    fn knowledge_passage_round_trip_by_mouse_and_keyboard() {
        super::run(None);
    }
}
