//! Repeatable end-to-end timings for the virtual host. These include work
//! drained by the deterministic executor and exclude wall time for timers.
use super::*;
use std::time::Instant;

pub(super) fn run(out: &Path) {
    const NEEDLE: &str = "quartz shard";
    const HIT: &str = "Logs/Scope 63/Record 63.md";
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::write(root.join(TARGET), NOTE.replace("Atlas", "Scope 63")).unwrap();
    let body =
        "We sampled the boulder field under moonlight. The instrument was kept cool.\n".repeat(8);
    for project in 0..64 {
        let project_path = root.join(format!("Logs/Scope {project:02}"));
        fs::create_dir_all(&project_path).unwrap();
        for row in 0..64 {
            let at = project_path.join(format!("Record {row:02}.md"));
            let mention = if row == 63 && project % 4 == 3 {
                MENTION
            } else {
                ""
            };
            let fragment = if at == root.join(HIT) { NEEDLE } else { "" };
            fs::write(at, format!("---\nproject: Scope {project:02}\n---\n# Night {row:02}\n\n{body}\n{fragment} {mention}\n")).unwrap();
        }
    }

    let mut h = Check::new(None, 1280., 744.);
    let started = Instant::now();
    h.choose(&root);
    h.advance(200);
    let load = started.elapsed();
    h.row(TARGET);
    let started = Instant::now();
    h.update(|app, w, cx| app.show_backlinks(w, cx));
    h.advance(120);
    h.draw();
    let scan = started.elapsed();
    h.update(|app, _, _| assert_eq!(app.inspector.backlinks.page().unwrap().rows.len(), 16));
    h.key("/");
    let started = Instant::now();
    for key in ["s", "c", "o", "p", "e", "space", "6", "3"] {
        h.key(key);
    }
    let narrow = started.elapsed();
    h.update(|app, w, cx| {
        assert!(app.backlink_field().unwrap().read(cx).has_focus(w));
        assert_eq!(
            app.inspector.backlinks.page().unwrap().scroll.item_count(),
            1
        );
    });
    let started = Instant::now();
    h.key("enter");
    let jump = started.elapsed();
    selection(&mut h, HIT, MENTION);
    h.key("cmd-alt-left");
    for key in ["ctrl-cmd-i", "right", "down"] {
        h.key(key);
    }
    let started = Instant::now();
    h.key("alt-enter");
    h.advance(125);
    let subset = started.elapsed();
    assert_eq!(h.scope_count(), Some(65));
    let started = Instant::now();
    h.query(NEEDLE);
    h.key("enter");
    let scoped = started.elapsed();
    selection(&mut h, HIT, NEEDLE);
    h.key("cmd-alt-left");
    h.key("cmd-p");
    let mut typing = Vec::new();
    let mut text = String::new();
    for key in [
        "q", "u", "a", "r", "t", "z", "space", "s", "h", "a", "r", "d",
    ] {
        let started = Instant::now();
        h.key(key);
        typing.push(started.elapsed().as_micros());
        if key == "space" {
            text.push(' ');
        } else {
            text.push_str(key);
        }
        h.update(|app, w, cx| {
            let field = app.explorer.name_field().unwrap().read(cx);
            assert!(field.has_focus(w));
            assert_eq!(field.input.text(), text);
        });
        h.advance(25);
    }
    let started = Instant::now();
    h.advance(100);
    let finish = started.elapsed();
    h.key("enter");
    selection(&mut h, HIT, NEEDLE);
    let mut samples = typing.clone();
    samples.sort_unstable();
    let report = format!(
        "4,097 generated Markdown notes. 64 folders with duplicate filenames, 16 references, one unique phrase.\nGPUI headless virtual window 1280 × 744, deterministic scheduling, Apple fonts. No screenshot renderer in timed sections.\nWall time including all work drained by each action. Virtual clock advances do not sleep. No OS compositing or real typing latency.\nLoad folder and drain indexing {load:?}\nOpen Backlinks and drain {scan:?}\nNarrow 16 mentions to the right folder with 8 keys and redraws {narrow:?}\nReturn on final incoming mention incl. revalidation {jump:?}\nOpen project filter and show 65 matching notes {subset:?}\nNarrow scoped results and visit the passage {scoped:?}\nDispatch + redraw each character of 'quartz shard' (microseconds) {typing:?}\nMedian of 12 key events {} μs, slowest {} μs\nFinal query settle + redraw after virtual debounce {finish:?}\nCorrect field text and focus after 12/12 keys. All three routes landed in {HIT} on the expected text.\n",
        (samples[5] + samples[6]) / 2,
        samples[11]
    );
    fs::create_dir_all(out).unwrap();
    fs::write(out.join("knowledge-timing.txt"), &report).unwrap();
    print!("{report}");
}
