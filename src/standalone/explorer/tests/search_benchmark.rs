use super::*;
use std::time::Instant;

fn fixture(dir: &Path, count: usize) {
    let mut bytes = 0;
    for i in 0..count {
        let path = format!("Group {}/Sheet {i}.md", i / 80);
        let mut note = format!("# Observation {i}\n\n");
        for j in 0..48 {
            let name = ["Orion", "Saturn", "Cassiopeia", "Andromeda"][(i + j) % 4];
            let reading = (i * 13 + j * 7) % 101;
            note.push_str(&format!(
                "{i:04}-{j:02} An ordinary night at the telescope. The moon is bright. {name} Reading {reading}\n"
            ));
        }
        if i % 1000 == 0 {
            note.push_str("The starlight shines brightly. Звёздное небо. 月の光。\n");
        }
        if i % 500 == 0 {
            note.push_str("We packed a red torch, a jacket and a compass.\n");
        }
        bytes += note.len();
        put(dir, &path, &note);
    }
    put(dir, "Star.md", "visible");
    println!("Library, {} notes, {} bytes", count + 1, bytes + 7);
}

// Run explicitly in a release build. The virtual clock skips the typing
// delay. Search timings include drawing the GPUI host.
#[test]
#[ignore = "generates a temporary 4,001-note library for timing"]
fn quick_open_search_benchmark() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), 4000);
    let mut host = Host::new();
    for run in 1..=5 {
        let start = Instant::now();
        host.choose(dir.path());
        let index = host.update(|app, _, _| app.explorer.library.sample.get().unwrap().clone());
        assert_eq!((index.scheduled, index.ready), (4001, 4001));
        println!(
            "Build {run}, folder to scheduling {} µs, paths {} µs, first batch {} µs, half {} µs, full {} µs, {} filter bytes",
            index.start.duration_since(start).as_micros(),
            index.names_us,
            index.first_batch_us,
            index.half_us,
            index.total_us,
            index.filter_bytes
        );
        if run < 5 {
            host = Host::new();
        }
    }
    let queries = [
        ("starlight", 4),
        ("nothing-like-this", 0),
        ("red torch", 8),
        ("tor", 8),
        ("ЗВЁЗДНОЕ", 4),
        ("月の光", 4),
        ("Sheet 100", 30),
        ("ordinary", 30),
        ("moon is bright", 30),
    ];
    let mut reference = vec![vec![]; queries.len()];
    for mode in ["indexed", "scan"] {
        let mut records = vec![vec![]; queries.len()];
        for _ in 0..5 {
            for (index, (query, expected)) in queries.iter().enumerate() {
                host.keys(if index == 0 { "cmd-p" } else { "cmd-a" });
                let start = Instant::now();
                host.update(|app, _, cx| {
                    app.explorer
                        .picker
                        .as_ref()
                        .unwrap()
                        .field
                        .update(cx, |field, cx| {
                            field.input.replace(None, query).unwrap();
                            cx.notify();
                        });
                });
                host.draw();
                host.search_delay();
                records[index].push(start.elapsed().as_micros());
                let paths = host.matches();
                assert_eq!(paths.len(), *expected, "query {query}");
                if mode == "indexed" {
                    reference[index] = paths;
                } else {
                    assert_eq!(
                        paths, reference[index],
                        "indexed and scan disagree for {query}"
                    );
                }
            }
            host.keys("escape");
        }
        for ((query, _), mut runs) in queries.into_iter().zip(records) {
            runs.sort();
            println!(
                "Search {mode:>7} {query:>19}, median {:>7} µs, range {}–{} µs",
                runs[2], runs[0], runs[4]
            );
        }
        if mode == "indexed" {
            for run in 1..=5 {
                put(dir.path(), "Star.md", &format!("updated {run}"));
                host.update(|app, w, cx| app.refresh_picker(w, cx));
                host.draw();
                let index =
                    host.update(|app, _, _| app.explorer.library.sample.get().unwrap().clone());
                assert_eq!((index.scheduled, index.ready), (1, 4001));
                println!(
                    "Refresh {run}, {} µs, 1 rebuilt, 4000 reused",
                    index.total_us
                );
            }
            // Compare both modes against exactly the same bytes.
            put(dir.path(), "Star.md", "visible");
            host.update(|app, _, _| app.explorer.library = Default::default());
        }
    }
}

#[test]
#[ignore = "times incremental startup on small and large disposable libraries"]
fn quick_open_startup_benchmark() {
    for count in [1_000, 10_000, 40_000] {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path(), count);
        for run in 1..=3 {
            let mut host = Host::new();
            let start = Instant::now();
            host.choose(dir.path());
            let index = host.update(|app, _, _| app.explorer.library.sample.get().unwrap().clone());
            assert_eq!(index.ready, count + 1);
            assert!(index.filter_bytes <= 32 * 1024 * 1024);
            println!(
                "Build {run}, folder to scheduling {} µs, paths {} µs, first batch {} µs, half {} µs, full {} µs, {} filter bytes",
                index.start.duration_since(start).as_micros(),
                index.names_us,
                index.first_batch_us,
                index.half_us,
                index.total_us,
                index.filter_bytes
            );
            host.keys("cmd-p");
            let start = Instant::now();
            host.keys("q q q x x x");
            host.search_delay();
            assert!(host.matches().is_empty());
            println!(
                "Missing query including 6 key events, {} µs",
                start.elapsed().as_micros()
            );
            host.keys("escape");
            put(dir.path(), "Star.md", &format!("new version {run}"));
            host.update(|app, w, cx| app.refresh_picker(w, cx));
            host.draw();
            let change =
                host.update(|app, _, _| app.explorer.library.sample.get().unwrap().clone());
            assert_eq!((change.scheduled, change.ready), (1, count + 1));
            println!(
                "Refresh {run}, {} µs, 1 rebuilt, {count} reused",
                change.total_us
            );
        }
    }
}
