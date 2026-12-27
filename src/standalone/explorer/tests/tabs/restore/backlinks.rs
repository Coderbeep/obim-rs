use super::*;
use crate::standalone::explorer::{Backlink, BacklinkVersion};

type Page = (BacklinkVersion, Arc<[Backlink]>);

fn incoming(h: &mut Host, target: &Path, previous: Option<&Page>) -> Page {
    let (mut version, scan) = h.update(|app, _, cx| {
        let previous = previous.map(|(version, rows)| (version, rows));
        app.backlinks(target, previous, cx).unwrap()
    });
    let result = h.cx.foreground_executor.block_test(scan).unwrap();
    assert!(!result.incomplete);
    assert!(h.update(|app, _, cx| version.current(app, cx)));
    version.published(true);
    (version, result.rows.into())
}

#[test]
fn backlinks_follow_visible_occurrences_and_preserve_aliases_utf8_and_crlf_offsets() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = put(&root, "A/Same.md", "# Aperture\n\n[[A/Same]]");
    put(&root, "B/Same.markdown", "Another note");
    put(&root, "Series.knap.md", "Example [[A/Same]]");
    put(&root, ".private/Hidden.md", "[[A/Same]]");
    let wiki = "[[A/Same#Aperture|星光]]";
    let inline = "[focus](../A/Same.md#aperture \"Title\")";
    let reference = "[read][design]";
    let source = format!(
        "\u{feff}---\r\nexample: '[[A/Same]]'\r\n---\r\n# Review\r\n\
        🌔 Observe {wiki} tonight.\r\nThrough {inline} or {reference}.\r\n\r\n\
        [design]: /A/Same.md#aperture\r\n\r\n\
        [[Same]] [[B/Same]] [[Missing]] [[#Aperture]]\r\n\
        ![[A/Same]] ![image](../A/Same.md) \\[[A/Same]]\r\n\
        `[[A/Same]]` <!-- [[A/Same]] -->\r\n\
        [[Missing|[nested](../A/Same.md)]]\r\n\r\n\
        ```md\r\n[[A/Same]]\r\n{reference}\r\n```\r\n"
    );
    put(&root, "B/Journal.md", &source);
    let mut h = Host::new();
    h.choose(&root);
    h.open("A/Same.md");
    let (_, rows) = incoming(&mut h, &target, None);
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows[0].excerpt.contains("Observe 星光 tonight"));
    for (row, (syntax, line)) in rows.iter().zip([(wiki, 5), (inline, 6), (reference, 6)]) {
        assert_eq!(row.note.as_ref(), Path::new("B/Journal.md"));
        assert_eq!(row.line, line);
        assert_eq!(row.heading, "Review");
        assert_eq!(row.offset, source.find(syntax).unwrap());
        assert_eq!(&source[row.resolve(&source).unwrap()], syntax);
    }
    let edited = source
        .replace("# Review", "# Earlier\n\n# Review")
        .replace("\r\n", "\n");
    assert_eq!(&edited[rows[2].resolve(&edited).unwrap()], reference);
    assert!(
        rows[2]
            .resolve(&source.replace("/A/Same.md", "/B/Same.markdown"))
            .is_none()
    );
    assert!(
        rows[0]
            .resolve(&source.replace("# Review", "# Different"))
            .is_none()
    );
    assert!(rows[0].resolve(&source.replace(wiki, "")).is_none());
}

#[test]
fn backlinks_distinguish_root_sibling_literal_percent_and_unicode_paths() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = "[root](Plan.md) [sibling](./Plan.md) [[Plan]] [[./Plan|qualified]]\n\
        [literal](A%20B.md) [[A B]] [[空#Ideas|Moon]] [encoded](%E7%A9%BA.md)";
    put(&root, "Notes/Source.md", source);
    let mut h = Host::new();
    let cases: [(&str, &[&str]); 5] = [
        ("Plan.md", &["[root](Plan.md)", "[[./Plan|qualified]]"]),
        ("Notes/Plan.md", &["[sibling](./Plan.md)"]),
        ("A%20B.md", &["[literal](A%20B.md)"]),
        ("A B.md", &["[[A B]]"]),
        ("空.md", &["[[空#Ideas|Moon]]", "[encoded](%E7%A9%BA.md)"]),
    ];
    for (file, _) in cases {
        put(&root, file, "# Ideas");
    }
    h.choose(&root);
    for (file, expected) in cases {
        h.open(file);
        let (_, rows) = incoming(&mut h, &root.join(file), None);
        let found = rows
            .iter()
            .map(|r| &source[r.resolve(source).unwrap()])
            .collect::<Vec<_>>();
        assert_eq!(found, expected, "{file}");
    }
}

#[test]
fn backlinks_replace_saved_links_with_one_mirrored_draft_and_restore_it_after_restart() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("notes");
    let store = Store::at(&temp.path().join("prefs"));
    store.save_autosave(false).unwrap();
    let target = put(&root, "Idea.md", "Target");
    let source = put(&root, "Draft.md", "On disk [[Idea]]");
    put(&root, "Other.md", "Unchanged [[Idea]]");
    let mut h = Host::restart(&root, &store);
    h.open("Draft.md");
    h.mirror();
    let draft_id = h.update(|app, _, _| app.editor.entity_id());
    h.another("Idea.md");
    let target_id = h.update(|app, _, _| app.editor.entity_id());
    let initial = incoming(&mut h, &target, None);
    assert_eq!(initial.1.len(), 2);
    h.update(|app, w, cx| app.select_tab(draft_id, true, w, cx));
    h.keys("cmd-a backspace");
    h.same_note("", true);
    h.update(|app, w, cx| app.select_tab(target_id, true, w, cx));
    h.draw();
    assert!(!h.update(|app, _, cx| initial.0.current(app, cx)));
    let removed = incoming(&mut h, &target, Some(&initial));
    assert_eq!(removed.1.len(), 1);
    assert_eq!(removed.1[0].note.as_ref(), Path::new("Other.md"));
    h.update(|app, w, cx| app.select_tab(draft_id, true, w, cx));
    let live = "Live context [[Idea|新しい]]";
    h.update(|app, _, cx| {
        app.editor.update(cx, |ed, cx| {
            ed.input.replace(None, live).unwrap();
            cx.notify();
        });
    });
    h.draw();
    h.same_note(live, true);
    h.update(|app, w, cx| app.select_tab(target_id, true, w, cx));
    h.draw();
    let restored = incoming(&mut h, &target, Some(&removed));
    assert_eq!(restored.1.len(), 2);
    assert_eq!(restored.1[0].excerpt, "Live context 新しい");
    assert!(restored.1[0].resolve("On disk [[Idea]]").is_none());
    h.persist();
    drop(h);
    let mut h = Host::restart(&root, &store);
    h.open("Idea.md");
    let restarted = incoming(&mut h, &target, None);
    assert_eq!(restarted.1.len(), 2);
    assert_eq!(restarted.1[0].excerpt, "Live context 新しい");
    assert_eq!(fs::read_to_string(source).unwrap(), "On disk [[Idea]]");
}

#[test]
fn backlinks_reject_changed_names_old_generations_and_other_workspaces() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let root = dir.join("first");
    let other = dir.join("second");
    let target = put(&root, "Topics/Idea.md", "First");
    let source = put(&root, "Log.md", "Original [[Idea]]");
    let second = put(&other, "Topics/Idea.md", "Second");
    put(&other, "Log.md", "Unrelated");
    let mut h = Host::new();
    h.choose(&root);
    h.open("Topics/Idea.md");
    let page = incoming(&mut h, &target, None);
    assert_eq!(page.1.len(), 1);
    let row = &page.1[0];
    put(&root, "Elsewhere/Idea.md", "Conflicting name");
    // Simulate the interval before the watcher refreshes the catalog.
    assert!(row.resolve("Original [[Idea]]").is_none());
    h.keys("cmd-r");
    assert!(!row.current());
    let ambiguous = incoming(&mut h, &target, Some(&page));
    assert!(ambiguous.1.is_empty());
    fs::write(&source, "Revised [[Topics/Idea]]").unwrap();
    h.keys("cmd-r");
    let revised = incoming(&mut h, &target, Some(&ambiguous));
    assert_eq!(revised.1.len(), 1);
    assert_eq!(revised.1[0].excerpt, "Revised Topics/Idea");
    let (version, pending) = h.update(|app, w, cx| {
        app.refresh_picker(w, cx);
        app.backlinks(&target, None, cx).unwrap()
    });
    h.choose(&other);
    assert!(!revised.1[0].current());
    assert!(!version.same_catalog());
    assert!(h.cx.foreground_executor.block_test(pending).is_none());
    h.open("Topics/Idea.md");
    assert_eq!(h.text(), "Second");
    assert!(incoming(&mut h, &second, Some(&revised)).1.is_empty());
}

#[test]
fn backlinks_follow_folder_moves_and_live_repairs_without_saving_unrelated_text() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let old = put(&root, "Old/Idea.md", "# Detail");
    let journal = put(&root, "Journal.md", "See [reason](Old/Idea.md#detail)");
    let mut h = Host::new();
    h.choose(&root);
    h.open("Journal.md");
    h.keys("x");
    h.another("Old/Idea.md");
    let before = incoming(&mut h, &old, None);
    assert_eq!(before.1[0].excerpt, "xSee reason");
    h.update(|app, w, cx| {
        let tree = &app.explorer.tree;
        let item = tree.rows[tree.position(Path::new("Old")).unwrap()]
            .item()
            .unwrap()
            .clone();
        app.relocate(vec![item], Destination::Rename("Archive".into()), w, cx);
    });
    h.draw();
    assert!(!before.1[0].current());
    let after = incoming(&mut h, &root.join("Archive/Idea.md"), Some(&before));
    assert_eq!(after.1.len(), 1);
    assert_eq!(after.1[0].excerpt, "xSee reason");
    let saved = fs::read_to_string(journal).unwrap();
    assert_eq!(saved, "See [reason](Archive/Idea.md#detail)");
    assert!(after.1[0].resolve(&format!("x{saved}")).is_some());
}

#[test]
fn backlinks_filter_a_large_library_and_cancel_pending_scans() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = put(&root, "Observatory.md", "A target");
    for i in 0..1024 {
        let body = if i % 2 == 0 {
            "Notes without links"
        } else {
            "[[Other]]"
        };
        put(&root, &format!("Records/{i:04}.md"), body);
    }
    put(&root, "Records/Last.md", "A real [[observatory]]");
    put(&root, "Encoded.md", "[A](%4Fbservatory.md)");
    let mut h = Host::new();
    h.choose(&root);
    h.open("Observatory.md");
    let (mut version, scan) = h.update(|app, _, cx| app.backlinks(&target, None, cx).unwrap());
    let result = h.cx.foreground_executor.block_test(scan).unwrap();
    assert_eq!(result.rows.len(), 2);
    assert_eq!(result.reads, 2);
    let rows = result.rows.into();
    version.published(true);
    h.keys("x");
    assert!(h.update(|app, _, cx| version.current(app, cx)));
    let (next, scan) =
        h.update(|app, _, cx| app.backlinks(&target, Some((&version, &rows)), cx).unwrap());
    let incremental = h.cx.foreground_executor.block_test(scan).unwrap();
    assert_eq!(incremental.rows.len(), 2);
    assert_eq!(incremental.reads, 0);
    drop(next);
    let (cancelled, scan) = h.update(|app, _, cx| app.backlinks(&target, None, cx).unwrap());
    drop(cancelled);
    assert!(h.cx.foreground_executor.block_test(scan).is_none());
}

#[test]
fn backlinks_reopening_the_same_root_refuses_a_newly_ambiguous_short_name() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let first = put(&root, "Books/Light.md", "First");
    put(&root, "Source.md", "Start\n\n[[Light]]");
    let mut h = Host::new();
    h.choose(&root);
    h.open("Source.md");
    put(&root, "New/Light.md", "Second");
    h.choose(&root);
    h.keys("escape f6 enter");
    assert_eq!(h.current().unwrap(), Path::new("Source.md"));
    h.open("Books/Light.md");
    assert!(incoming(&mut h, &first, None).1.is_empty());
}

#[test]
fn backlinks_keep_encoded_entities_escaped_names_and_mixed_unicode_when_warm() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = put(&root, "Field (notes).md", "");
    let mixed = put(&root, "Field 天.md", "");
    put(&root, "Encoded.md", "[A](%46ield%20%28notes%29.md)");
    put(&root, "Escaped.md", "[B](<Field \\(notes\\).md>)");
    put(
        &root,
        "Entity.md",
        "[C][ref]\n\n[ref]: <&#70;ield (notes).md>",
    );
    put(&root, "Mixed.md", "[[Field 天|D]]");
    let mut h = Host::new();
    h.choose(&root);
    h.open("Field (notes).md");
    let (_, rows) = incoming(&mut h, &target, None);
    assert_eq!(
        rows.iter().map(|r| r.excerpt.as_str()).collect::<Vec<_>>(),
        ["A", "C", "B"]
    );
    h.open("Field 天.md");
    let (_, rows) = incoming(&mut h, &mixed, None);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].excerpt, "D");
}

#[test]
fn backlinks_surface_unreadable_or_oversized_candidates_without_losing_later_hits() {
    for large in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let target = put(&root, "Idea.md", "Target");
        if large {
            let path = put(&root, "A.md", "partial [[Idea]]");
            fs::OpenOptions::new()
                .write(true)
                .open(path)
                .unwrap()
                .set_len(crate::standalone::media::TEXT_LIMIT + 1)
                .unwrap();
        } else {
            fs::write(root.join("A.md"), b"binary\0[[Idea]]").unwrap();
        }
        put(&root, "Z.md", "Visible [[Idea]]");
        let mut h = Host::new();
        h.choose(&root);
        h.open("Idea.md");
        let (_version, scan) = h.update(|app, _, cx| app.backlinks(&target, None, cx).unwrap());
        let result = h.cx.foreground_executor.block_test(scan).unwrap();
        assert!(result.incomplete);
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0].note.as_ref(), Path::new("Z.md"));
    }
}

#[test]
fn backlinks_reject_a_draft_changed_before_the_catalog_publishes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = put(&root, "Idea.md", "Target");
    let source = put(&root, "Log.md", "No links on disk");
    let mut h = Host::new();
    h.choose(&root);
    h.open("Log.md");
    let draft = h.update(|app, _, _| app.editor.entity_id());
    h.another("Idea.md");
    let (version, pending) = h.update(|app, w, cx| {
        // Queue the folder walk and take the old snapshot, then change the
        // parked source in the same foreground turn before either can finish.
        app.refresh_picker(w, cx);
        let pending = app.backlinks(&target, None, cx).unwrap();
        app.tab_editor(draft).update(cx, |ed, cx| {
            ed.input.replace(None, "[[Idea|Live]]\n").unwrap();
            cx.notify();
        });
        pending
    });
    h.draw();
    assert!(!h.update(|app, _, cx| version.current(app, cx)));
    drop(version);
    assert!(h.cx.foreground_executor.block_test(pending).is_none());
    let (_, rows) = incoming(&mut h, &target, None);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].excerpt, "Live");
    assert_eq!(fs::read_to_string(source).unwrap(), "No links on disk");
}

#[test]
fn backlinks_only_count_local_spellings_of_a_web_shaped_note() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let target = put(&root, "www.example.md", "local document");
    put(
        &root,
        "Source.md",
        "[web](www.example.md)\n\n[local](./www.example.md)\n\n[[www.example.md|wiki]]",
    );
    let mut h = Host::new();
    h.choose(&root);
    h.open("www.example.md");
    let rows = incoming(&mut h, &target, None).1;
    assert_eq!(rows.iter().map(|r| r.line).collect::<Vec<_>>(), [3, 5]);
}

#[test]
fn backlinks_replaced_parent_cannot_attach_the_old_draft_to_a_new_source() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let target = put(&root, "Target.md", "target");
    put(&root, "A/Source.md", "Before [[Target]]");
    let mut h = Host::new();
    h.choose(&root);
    h.open("A/Source.md");
    h.keys("x");
    let source = h.update(|app, _, _| app.editor.entity_id());
    h.another("Target.md");
    let page = incoming(&mut h, &target, None);
    assert_eq!(page.1.len(), 1);
    fs::rename(root.join("A"), root.join(".retired")).unwrap();
    put(&root, "A/Source.md", "Another file");
    h.keys("cmd-r");
    assert!(!page.0.same_catalog());
    let (_version, scan) = h.update(|app, _, cx| app.backlinks(&target, None, cx).unwrap());
    let result = h.cx.foreground_executor.block_test(scan).unwrap();
    assert!(result.rows.is_empty() && result.incomplete);
    // Even a pending action which still names a live editor must not visit
    // that editor as though it belonged to the new directory.
    h.update(|app, w, cx| app.open_backlink(page.1[0].clone(), false, w, cx));
    h.draw();
    h.answer("OK");
    assert_eq!(h.current().unwrap(), Path::new("Target.md"));
    h.update(|app, _, cx| {
        assert_eq!(
            app.tab_editor(source).read(cx).input.text(),
            "xBefore [[Target]]"
        );
        assert!(app.tab_changed(source, cx));
    });
    h.keys("cmd-p b e f o r e");
    h.search_delay();
    assert!(h.matches().is_empty());
    assert_eq!(
        fs::read_to_string(root.join("A/Source.md")).unwrap(),
        "Another file"
    );
}

#[test]
fn backlinks_share_live_content_but_keep_the_other_panes_caret_and_return_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let target = put(&root, "Target.md", "An original location");
    let source = put(&root, "Source.md", "Body [[Target|context]]");
    let mut h = Host::new();
    h.choose(&root);
    h.open("Source.md");
    h.keys("x");
    let other = h.update(|app, _, _| app.editor.entity_id());
    h.another("Target.md");
    h.split(1);
    h.keys("shift-right shift-right");
    let page = incoming(&mut h, &target, None);
    h.update(|app, w, cx| app.open_backlink(page.1[0].clone(), false, w, cx));
    h.draw();
    h.columns(&["Source.md", "Source.md"], "Source.md");
    h.same_note("xBody [[Target|context]]", true);
    h.update(|app, _, cx| {
        let ed = app.editor.read(cx);
        assert_ne!(other, app.editor.entity_id());
        assert_eq!(&ed.input.text()[ed.input.range()], "[[Target|context]]");
        assert_eq!(app.tab_editor(other).read(cx).input.range(), 1..1);
    });
    h.keys("cmd-alt-left");
    h.columns(&["Source.md", "Target.md"], "Target.md");
    h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.range(), 0..2));
    assert_eq!(
        fs::read_to_string(&source).unwrap(),
        "Body [[Target|context]]"
    );
    // A changed target stays open, with no silent save or discarded edits.
    h.keys("q");
    let page = incoming(&mut h, &target, None);
    h.update(|app, w, cx| app.open_backlink(page.1[0].clone(), false, w, cx));
    h.draw();
    h.tabs(&["Source.md", "Target.md", "Source.md"]);
    h.same_note("xBody [[Target|context]]", true);
    assert_eq!(fs::read_to_string(&target).unwrap(), "An original location");
}

#[test]
fn knowledge_daily_review_and_scoped_yaml_keep_history_even_when_the_day_is_open() {
    use chrono::{Days, Local};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let yesterday = format!("{}.md", Local::now().date_naive() - Days::new(1));
    let day = "---\nproject: Atlas\n---\n\nLook for the owl.";
    put(&root, &yesterday, day);
    put(&root, "Plan.md", "Start here");
    let mut h = Host::new();
    h.choose(&root);
    h.open(&yesterday);
    h.keys("cmd-down");
    let other = h.update(|app, _, _| app.editor.entity_id());
    h.another("Plan.md");
    h.split(1);
    h.keys("shift-right");
    for (keys, range) in [
        ("", day.find("Look").unwrap()..day.find("Look").unwrap()),
        ("a t l a s", 13..18),
        (
            "o w l",
            day.find("owl").unwrap()..day.find("owl").unwrap() + 3,
        ),
    ] {
        h.update(|app, w, cx| app.review_days(w, cx));
        h.draw();
        if !keys.is_empty() {
            h.keys(keys);
            h.search_delay();
        }
        assert_eq!(h.matches(), [yesterday.as_str()]);
        h.keys("enter");
        h.columns(&[&yesterday, &yesterday], &yesterday);
        h.update(|app, w, cx| {
            assert_ne!(other, app.editor.entity_id());
            assert!(app.editor.read(cx).has_focus(w));
            assert_eq!(app.editor.read(cx).input.range(), range, "{keys}");
            assert_eq!(
                app.tab_editor(other).read(cx).input.range(),
                day.len()..day.len()
            );
        });
        h.keys("cmd-alt-left");
        h.columns(&[&yesterday, "Plan.md"], "Plan.md");
        h.update(|app, _, cx| assert_eq!(app.editor.read(cx).input.range(), 0..1));
    }
}
