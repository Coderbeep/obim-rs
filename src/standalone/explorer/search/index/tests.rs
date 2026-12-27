use super::*;

#[derive(Clone, Debug)]
pub(in crate::standalone::explorer) struct Sample {
    pub start: std::time::Instant,
    pub names_us: u128,
    pub first_batch_us: u128,
    pub half_us: u128,
    pub total_us: u128,
    pub scheduled: usize,
    pub ready: usize,
    pub filter_bytes: usize,
}

impl Sample {
    pub(super) fn begin(start: std::time::Instant, worker: &Worker) -> Self {
        Self {
            start,
            names_us: start.elapsed().as_micros(),
            first_batch_us: 0,
            half_us: 0,
            total_us: 0,
            scheduled: worker.pending.len(),
            ready: 0,
            filter_bytes: 0,
        }
    }

    pub(super) fn record(&mut self, remaining: usize) {
        let t = self.start.elapsed().as_micros();
        if self.first_batch_us == 0 {
            self.first_batch_us = t;
        }
        if remaining <= self.scheduled / 2 && self.half_us == 0 {
            self.half_us = t;
        }
    }

    pub(super) fn finish(mut self, worker: &Worker) -> Self {
        self.total_us = self.start.elapsed().as_micros();
        for saved in worker.notes.0.values().filter_map(|s| s.saved.get()) {
            self.ready += 1;
            self.filter_bytes += saved.signature.bytes();
        }
        self
    }
}

use super::super::{
    Filter, Match,
    engine::Query,
    property::{
        self, FieldType, FrontmatterValue, IndexedFieldSet, NoteProperties, OpenBuffer,
        ParsedFrontmatter, ParsedProperty, PropertyPageRequest, PropertyQuery, Scalar,
        TASK_PRIORITIES, TASK_PRIORITY_KEY, TASK_PROJECT_KEY,
    },
};
use std::{fs, path::PathBuf};

impl Library {
    // Keep an otherwise empty publication pending until the test drops the
    // sender. The UI can advance virtual time without depending on disk speed.
    pub(in crate::standalone::explorer) fn hold_catalog(&mut self) -> async_channel::Sender<()> {
        let (sender, receiver) = async_channel::bounded(1);
        *self = Self::default();
        self.publishing = Some(receiver);
        sender
    }
}

fn build(folder: &Arc<Folder>, previous: Option<&Notes>, budget: usize) -> (Index, Worker) {
    let cancel = Arc::new(AtomicBool::new(false));
    let current = OnceLock::new();
    let worker = Build::prepare(folder, previous, &cancel, budget)
        .unwrap()
        .publish(folder.clone(), cancel, &current);
    (current.into_inner().unwrap(), worker)
}

fn file_query(folder: &Arc<Folder>, text: &str) -> Query {
    Query {
        folder: folder.clone(),
        text: text.into(),
        filter: Filter::All,
        constraint: None,
        hide_done: false,
        moving: Vec::new(),
        recent: Vec::new(),
        drafts: Default::default(),
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

fn search(folder: &Arc<Folder>, index: Option<&Index>, text: &str) -> Vec<(String, Status, Match)> {
    file_query(folder, text)
        .run(index.cloned(), false)
        .1
        .into_iter()
        .map(|hit| (hit.label(), hit.status, hit.matched))
        .collect()
}

#[test]
fn editor_and_search_share_the_ten_mib_boundary_and_large_notes_only_supply_keys() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let header = "---\ntype: task\ntask-status: done\nobservatory: Zenith\n---\n";
    let tail = "\nTelescopeAfterEightMiB\n";
    let mut source = String::with_capacity(MAX_NOTE as usize + 1);
    source.push_str(header);
    source.extend(std::iter::repeat_n(
        'x',
        MAX_NOTE as usize - header.len() - tail.len(),
    ));
    source.push_str(tail);
    assert_eq!(source.len(), 10 * 1024 * 1024);
    fs::write(root.join("Full.md"), &source).unwrap();
    source.push('\n');
    fs::write(root.join("Large.md"), &source).unwrap();
    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) = build(&folder, None, FILTER_BUDGET);
    let query = "TelescopeAfterEightMiB";
    let expected = search(&folder, None, query);
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[0].0, "Full");
    while !worker.pending.as_slice().is_empty() {
        worker.batch();
    }
    assert_eq!(search(&folder, Some(&index), query), expected);
    assert_eq!(search(&folder, Some(&index), "Zenith").len(), 1);
    let notes = index.notes.as_ref().unwrap();
    let large = notes.saved(Path::new("Large.md")).unwrap();
    assert_eq!(large.status, Status::Plain);
    assert_eq!(
        large
            .properties
            .match_query(&PropertyQuery::key("observatory")),
        Some(vec![])
    );
    assert_eq!(
        notes
            .field_observations()
            .iter()
            .find(|f| f.key == "observatory")
            .unwrap()
            .count,
        2
    );
    assert!(!large.pdf_candidate);
    let (refreshed, worker) = build(&folder, Some(notes), FILTER_BUDGET);
    assert_eq!(worker.pending.len(), 0);
    assert_eq!(search(&folder, Some(&refreshed), query), expected);
}

#[test]
fn task_templates_are_plain_hits_even_when_late_content_matches_replace_a_full_page() {
    use obim_native_editor::Session;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // Force the template through both content checks, including the late
    // reread for a result that outranks the first thirty cached excerpts.
    for i in 0..32 {
        fs::write(
            root.join(format!("Note {i:02}.md")),
            format!("quasar {}", "x".repeat(200)),
        )
        .unwrap();
    }
    let path = Path::new("Z seed.Knap.md");
    let source = "---\ntype: task\ntask-status: done\n---\nquasar quasar quasar\n";
    fs::write(root.join(path), source).unwrap();
    fs::write(root.join("Generated.md"), source).unwrap();
    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) = build(&folder, None, FILTER_BUDGET);
    while !worker.pending.as_slice().is_empty() {
        worker.batch();
    }
    assert_eq!(
        index.notes.as_ref().unwrap().status(path),
        Some(Status::Plain)
    );
    for page in [None, Some(index)] {
        for text in ["seed", "quasar", "unsaved"] {
            let mut query = file_query(&folder, text);
            query.hide_done = true;
            if text == "unsaved" {
                let draft = Session::new("draft".into(), &format!("{source}unsaved")).snapshot();
                query
                    .drafts
                    .insert(path.into(), super::super::Draft::fixture(draft, &folder));
            }
            let (_, hits, _) = query.run(page.clone(), false);
            assert_eq!(hits[0].item.path.as_ref(), path);
            assert_eq!(hits[0].status, Status::Plain);
            assert!(hits.iter().all(|hit| hit.label() != "Generated"));
        }
    }
}

#[test]
fn growing_index_matches_full_scans_before_during_and_after_population() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // The title is only in YAML. The body also matches "planet" and should supply
    // that excerpt even before the long task header has been indexed.
    let task = format!(
        "---\ntype: task\n# {}\ntask-status: done\ntask-title: Vermilion planet\n---\nLook at the planet",
        "x".repeat(17_000)
    );
    for i in 0..150 {
        let text = match i {
            0 => "the telescope points at the planet",
            1 => "pla lan ane net", // All trigrams, but no contiguous match.
            45 => task.as_str(),
            125 => "月の光 in the sky",
            149 => "a distant planet and KELVIN",
            _ => "no relevant words",
        };
        fs::write(root.join(format!("Note {i:03}.md")), text).unwrap();
    }
    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) = build(&folder, None, FILTER_BUDGET);
    let cloned_before_first_batch = index.clone();
    let ready = || {
        index
            .notes
            .as_ref()
            .unwrap()
            .0
            .values()
            .filter(|s| s.saved.get().is_some())
            .count()
    };
    let queries = [
        "planet",
        "note 045",
        "月の光",
        "kelvin",
        "absent",
        "ot 014",
        "vermilion",
    ];
    let expected = queries.map(|q| search(&folder, None, q));
    assert_eq!(
        expected[0].iter().map(|h| h.0.as_str()).collect::<Vec<_>>(),
        ["Note 149", "Note 000", "Note 045"]
    );
    assert_eq!(expected[0][2].1, Status::Done);
    assert_eq!(
        expected[0][2].2,
        Match::Content("Look at the planet".into())
    );
    assert_eq!(expected[3].len(), 1);
    assert_eq!(expected[6].len(), 1);
    assert_eq!(expected[6][0].1, Status::Done);
    assert!(matches!(&expected[6][0].2, Match::Yaml(text) if text.contains("Vermilion")));
    for expected_size in [0, 64, 128, 150] {
        assert_eq!(ready(), expected_size);
        for (q, reference) in queries.into_iter().zip(&expected) {
            assert_eq!(
                &search(&folder, Some(&cloned_before_first_batch), q),
                reference,
                "at {expected_size} for {q}"
            );
        }
        worker.batch();
    }
    assert!(
        index
            .notes
            .as_ref()
            .unwrap()
            .allows(Path::new("Note 001.md"), &Probe::new("planet"))
    );
}

#[test]
fn literal_phrases_rank_between_direct_and_fuzzy_names_with_nocase_path_ties() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Needle")).unwrap();
    for (path, body) in [
        ("Needle.md", "unrelated"),
        ("Needle/Readme.md", "unrelated"),
        ("N e e d l e.md", "unrelated"),
        ("Z.md", "needle!"),
        ("a.md", "needles"),
        ("Y.md", "needle NEEDLE"),
        ("B.md", "mention a single needle in a much longer sentence"),
    ] {
        fs::write(root.join(path), body).unwrap();
    }
    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) = build(&folder, None, FILTER_BUDGET);
    worker.batch();
    let hits = search(&folder, Some(&index), "needle");
    assert_eq!(hits, search(&folder, None, "needle"));
    assert_eq!(
        hits.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(),
        ["Needle", "Readme", "Y", "a", "Z", "B", "N e e d l e"]
    );
    assert_eq!(hits[2].2, Match::Content("needle NEEDLE".into()));
    assert_eq!(hits[3].2, Match::Content("needles".into()));
    assert_eq!(hits[6].2, Match::Fuzzy);
}

#[test]
fn weighted_title_page_precedes_direct_path_promotion_even_on_queued_return() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let pdf = Path::new("archive/sky night/irrelevant.pdf");
    fs::create_dir_all(root.join(pdf.parent().unwrap())).unwrap();
    fs::write(root.join(pdf), b"").unwrap();
    for i in 0..29 {
        fs::write(root.join(format!("Night Sky {i:02}.md")), "agenda").unwrap();
    }
    let folder = Arc::new(Folder::open(root).unwrap());
    let query = file_query(&folder, "sky night");
    // At 30 visible names the literal path qualifies for promotion.
    for queued in [false, true] {
        let (_, hits, _) = query.run(None, queued);
        assert_eq!(hits.len(), 30);
        assert_eq!(hits[0].item.path.as_ref(), pdf);
    }
    // The stronger 30th title displaces the PDF before promotion.
    fs::write(root.join("Night Sky 29.md"), "agenda").unwrap();
    let (index, _) = build(&folder, None, FILTER_BUDGET);
    for queued in [false, true] {
        let (_, hits, _) = query.run(Some(index.clone()), queued);
        assert_eq!(hits.len(), 30);
        assert_eq!(hits[0].label(), "Night Sky 00");
        assert!(hits.iter().all(|h| matches!(h.matched, Match::Fuzzy)));
    }
}

#[test]
fn filename_case_is_independent_of_the_extension_for_greek_final_sigma() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("ΟΔΟΣ.md"), "unrelated").unwrap();
    let folder = Arc::new(Folder::open(dir.path()).unwrap());
    let hits = search(&folder, None, "οδος");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].2, Match::Direct);
}

#[test]
fn weighted_title_outside_the_name_page_can_win_the_indexed_page() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for i in 0..30 {
        fs::write(root.join(format!("Night Sky {i:02}.md")), "agenda").unwrap();
    }
    // Both words match all the strong names, but only the weaker, longer
    // title and the note body contain the literal phrase in the right order.
    let title = "A much longer title about sky night";
    fs::write(root.join(format!("{title}.md")), "agenda").unwrap();
    fs::write(root.join("B.md"), "sky night").unwrap();
    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) = build(&folder, None, FILTER_BUDGET);
    worker.batch();
    for queued in [false, true] {
        let (_, hits, highlight) =
            file_query(&folder, "sky night").run(Some(index.clone()), queued);
        assert!(
            highlight.is_some(),
            "no qualifying direct name before content search"
        );
        assert_eq!(hits.len(), 30);
        assert_eq!(hits[0].label(), title);
        assert_eq!(hits[0].matched, Match::Direct);
        assert_eq!(hits[1].label(), "B");
        assert_eq!(hits[1].matched, Match::Content("sky night".into()));
        assert_eq!(hits[2].label(), "Night Sky 00");
        assert!(hits[2..].iter().all(|hit| hit.matched == Match::Fuzzy));
    }
}

#[test]
fn rank_uses_scalar_counts_in_unrelated_notes_and_live_drafts() {
    use obim_native_editor::Session;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("A.md"), "sky").unwrap();
    fs::write(root.join("B.md"), "sky sky").unwrap();
    fs::write(root.join("C.md"), "雪".repeat(15)).unwrap();
    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) = build(&folder, None, FILTER_BUDGET);
    // A wins when the average trigram count is below nine. Counting the
    // unrelated note in bytes rather than scalars reverses that order.
    assert_eq!(search(&folder, None, "sky")[0].0, "A");
    assert_eq!(search(&folder, Some(&index), "sky")[0].0, "A");
    worker.batch();
    let mut query = file_query(&folder, "sky");
    let (narrow, hits, _) = query.run(Some(index), false);
    assert_eq!(hits[0].label(), "A");
    let path: Arc<Path> = Arc::from(Path::new("C.md"));
    let draft = Session::new("draft".into(), &"x".repeat(30)).snapshot();
    query
        .drafts
        .insert(path, super::super::Draft::fixture(draft, &folder));
    let (narrow, hits, _) = query.run(narrow, false);
    assert_eq!(hits[0].label(), "B");
    query.drafts.clear();
    assert_eq!(query.run(narrow, false).1[0].label(), "A");
}

#[test]
fn dense_overlapping_phrase_counts_do_not_saturate() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("A.md"), "a".repeat(2048)).unwrap();
    fs::write(dir.path().join("B.md"), "a".repeat(4096)).unwrap();
    let folder = Arc::new(Folder::open(dir.path()).unwrap());
    let hits = search(&folder, None, "aaa");
    assert_eq!(hits[0].0, "B");
    assert_eq!(hits[1].0, "A");
}

#[test]
fn a_stronger_late_match_displaces_a_full_page_without_retaining_note_bodies() {
    let dir = tempfile::tempdir().unwrap();
    // More than a page plus 512 *matching* notes, the previous cutoff.
    for i in 0..575 {
        fs::write(dir.path().join(format!("Entry {i:03}.md")), "a sky chart").unwrap();
    }
    for i in 0..8 {
        fs::write(dir.path().join(format!("Other {i:03}.md")), "unrelated").unwrap();
    }
    fs::write(dir.path().join("Z.md"), "sky sky sky").unwrap();
    let folder = Arc::new(Folder::open(dir.path()).unwrap());
    let (index, mut worker) = build(&folder, None, FILTER_BUDGET);
    while !worker.pending.as_slice().is_empty() {
        worker.batch();
    }
    let hits = search(&folder, Some(&index), "sky");
    use super::super::engine::SOURCE_READS;
    SOURCE_READS.set(0);
    assert_eq!(hits, search(&folder, None, "sky"));
    // The full page is displaced by exactly one late source. The other
    // 575 matches must not each cost a second full read on a cold search.
    assert_eq!(SOURCE_READS.get(), 584 + 1);
    assert_eq!(hits[0].2, Match::Content("sky sky sky".into()));
    assert_eq!(hits.len(), 30);
    assert_eq!(hits[0].0, "Z");
    assert_eq!(hits[1].0, "Entry 000");
    assert_eq!(hits[29].0, "Entry 028");
}

#[test]
fn changed_notes_and_files_beyond_the_budget_use_exact_verification() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("A.md"), "old note").unwrap();
    fs::write(root.join("B.md"), "found in a later note").unwrap();
    fs::write(root.join("Binary.md"), b"found but invalid\0").unwrap();
    fs::create_dir(root.join(".private")).unwrap();
    fs::write(root.join(".private/Secret.md"), "found but hidden").unwrap();
    symlink("B.md", root.join("Link.md")).unwrap();
    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) = build(&folder, None, 64);
    assert_eq!(worker.pending.len(), 1);
    fs::write(root.join("staged"), "found after a replacement").unwrap();
    fs::rename(root.join("staged"), root.join("A.md")).unwrap();
    worker.batch();
    let notes = index.notes.as_ref().unwrap();
    assert!(notes.saved(Path::new("A.md")).is_none());
    assert!(!notes.0.contains_key(Path::new("B.md")));
    let hits = search(&folder, Some(&index), "found");
    assert_eq!(
        hits.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(),
        ["B", "A"]
    );
    assert_eq!(hits, search(&folder, None, "found"));
}

#[test]
fn refresh_reuses_only_verified_entries_and_stops_obsolete_batches() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["A.md", "B.md", "C.md"] {
        fs::write(root.join(name), "old data").unwrap();
    }
    let folder = Arc::new(Folder::open(root).unwrap());
    let (first, mut worker) = build(&folder, None, FILTER_BUDGET);
    worker.batch();
    let prior = first.notes.as_deref().unwrap();
    fs::write(root.join("B.md"), "new data").unwrap();
    fs::remove_file(root.join("C.md")).unwrap();
    fs::write(root.join("D.md"), "new data").unwrap();
    let (next, mut update) = build(&folder, Some(prior), FILTER_BUDGET);
    assert_eq!(update.pending.len(), 2);
    let notes = next.notes.as_deref().unwrap();
    assert!(std::ptr::eq(
        prior.saved(Path::new("A.md")).unwrap(),
        notes.saved(Path::new("A.md")).unwrap()
    ));
    assert!(!notes.0.contains_key(Path::new("C.md")));
    assert_eq!(search(&folder, Some(&next), "new data").len(), 2);
    update
        .cancel
        .store(true, std::sync::atomic::Ordering::Relaxed);
    update.batch();
    assert!(notes.saved(Path::new("B.md")).is_none());
    assert!(notes.saved(Path::new("D.md")).is_none());
    assert!(Build::prepare(&folder, None, &update.cancel, FILTER_BUDGET).is_none());
}

#[test]
fn growing_past_the_budget_shrinks_filters_without_rereading_old_notes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let text = format!("{} moon landing", "an observing session ".repeat(120));
    fs::write(
        root.join("A.md"),
        format!("{text} [Read](Moon.pdf#%70age=3&selection=0,0,0,5)"),
    )
    .unwrap();
    let folder = Arc::new(Folder::open(root).unwrap());
    let (one, mut worker) = build(&folder, None, 1024);
    worker.batch();
    let first = one.notes.as_deref().unwrap();
    assert_eq!(
        first.saved(Path::new("A.md")).unwrap().signature.bytes(),
        1024
    );
    for name in ["B.md", "C.md", "D.md"] {
        fs::write(root.join(name), &text).unwrap();
    }
    let (four, mut update) = build(&folder, Some(first), 1024);
    assert_eq!(update.pending.len(), 3);
    let all = four.notes.as_deref().unwrap();
    assert!(all.pdf_candidate(Path::new("A.md")));
    assert!(all.pdf_candidate(Path::new("B.md"))); // Still unindexed.
    update.batch();
    assert!(!all.pdf_candidate(Path::new("B.md")));
    assert!(
        all.0
            .values()
            .all(|slot| slot.saved.get().unwrap().signature.bytes() == 256)
    );
    assert_eq!(search(&folder, Some(&four), "moon landing").len(), 4);
}

/// Test-only frontmatter codec. Production extraction stays behind
/// `FrontmatterParser` until handoff 01 provides the shared parser.
fn test_frontmatter(source: &str) -> ParsedFrontmatter {
    let Some(rest) = source.strip_prefix("FM;") else {
        return ParsedFrontmatter::None;
    };
    let Some((head, _)) = rest.split_once("\n---\n") else {
        return ParsedFrontmatter::Invalid;
    };
    let mut properties = Vec::new();
    for line in head.lines().filter(|line| !line.is_empty()) {
        let Some((key, value)) = line.split_once('=') else {
            return ParsedFrontmatter::Invalid;
        };
        let value = if let Some(items) = value
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
        {
            FrontmatterValue::List(
                items
                    .split('|')
                    .map(|item| FrontmatterValue::String {
                        value: item.to_owned(),
                        multiline: false,
                    })
                    .collect(),
            )
        } else {
            FrontmatterValue::String {
                value: value.to_owned(),
                multiline: false,
            }
        };
        properties.push(ParsedProperty {
            key: key.to_owned(),
            value,
        });
    }
    ParsedFrontmatter::Valid(properties)
}

fn note(body: &str, properties: &str) -> String {
    format!("FM;{properties}\n---\n{body}")
}

fn library_with(index: Index) -> Library {
    let library = Library::default();
    let _ = library.current.set(index);
    library
}

fn build_with(
    folder: &Arc<Folder>,
    previous: Option<&Notes>,
    property_budget: usize,
    extractor: FrontmatterParser,
) -> (Index, Worker) {
    let cancel = Arc::new(AtomicBool::new(false));
    let current = OnceLock::new();
    let worker = Build::prepare_with(
        folder,
        previous,
        &cancel,
        FILTER_BUDGET,
        property_budget,
        extractor,
    )
    .unwrap()
    .publish(folder.clone(), cancel, &current);
    (current.into_inner().unwrap(), worker)
}

fn ready_notes(index: &Index) -> usize {
    index
        .notes
        .as_ref()
        .unwrap()
        .0
        .values()
        .filter(|slot| slot.saved.get().is_some())
        .count()
}

#[test]
fn frontmatter_properties_collect_in_background_and_reuse_verified_entries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for index in 0..70 {
        fs::write(
            root.join(format!("A-{index:03}.md")),
            note(
                &format!("found body {index}"),
                &format!("Author=Author {index}\nTags=[one|two]"),
            ),
        )
        .unwrap();
    }
    let folder = Arc::new(Folder::open(root).unwrap());
    let (first, mut worker) =
        build_with(&folder, None, property::PROPERTY_BUDGET, test_frontmatter);
    let notes = first.notes.as_deref().unwrap();
    assert_eq!(ready_notes(&first), 0);
    assert!(notes.field_observations().is_empty());
    assert!(
        property::query_workspace_property_matches(&PropertyQuery::key("Author"), |request| {
            notes.query_property_page(request)
        })
        .is_empty()
    );

    worker.batch();
    assert_eq!(ready_notes(&first), 64);
    assert_eq!(
        notes.field_observations(),
        vec![
            FieldObservation {
                key: "Author".into(),
                field_type: FieldType::Text,
                count: 64,
            },
            FieldObservation {
                key: "Tags".into(),
                field_type: FieldType::List,
                count: 64,
            },
        ]
    );
    let indexed = notes.indexed_fields(&[Path::new("A-000.md"), Path::new("A-069.md")]);
    assert_eq!(
        indexed,
        vec![IndexedFieldSet {
            path: PathBuf::from("A-000.md"),
            observations: vec![
                FieldObservation {
                    key: "Author".into(),
                    field_type: FieldType::Text,
                    count: 1,
                },
                FieldObservation {
                    key: "Tags".into(),
                    field_type: FieldType::List,
                    count: 1,
                },
            ],
        }]
    );

    worker.batch();
    assert_eq!(ready_notes(&first), 70);
    let library = library_with(first.clone());
    let matches = library.property_matches(&PropertyQuery::key("Author"));
    assert_eq!(matches.len(), 70);
    assert_eq!(matches[0].file.relative_path, "A-000.md");
    assert_eq!(matches[69].file.relative_path, "A-069.md");

    let (second, mut refresh) = build_with(
        &folder,
        Some(notes),
        property::PROPERTY_BUDGET,
        test_frontmatter,
    );
    assert_eq!(refresh.pending.len(), 0);
    let next = second.notes.as_deref().unwrap();
    assert!(std::ptr::eq(
        notes.saved(Path::new("A-000.md")).unwrap(),
        next.saved(Path::new("A-000.md")).unwrap()
    ));
    assert_eq!(next.field_observations(), notes.field_observations());
    assert_eq!(
        library_with(second.clone())
            .property_matches(&PropertyQuery::key("Author"))
            .len(),
        70
    );
    refresh.batch();
    assert_eq!(ready_notes(&second), 70);
}

static TEST_PARSE_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn counting_test_frontmatter(source: &str) -> ParsedFrontmatter {
    TEST_PARSE_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    test_frontmatter(source)
}

#[test]
fn frontmatter_extraction_runs_only_for_pending_background_notes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["A.md", "B.md", "C.md"] {
        fs::write(root.join(name), note("body", "Author=Ada")).unwrap();
    }
    let folder = Arc::new(Folder::open(root).unwrap());
    TEST_PARSE_CALLS.store(0, std::sync::atomic::Ordering::Relaxed);
    let (first, mut worker) = build_with(
        &folder,
        None,
        property::PROPERTY_BUDGET,
        counting_test_frontmatter,
    );
    assert_eq!(
        TEST_PARSE_CALLS.load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    worker.batch();
    assert_eq!(
        TEST_PARSE_CALLS.load(std::sync::atomic::Ordering::Relaxed),
        3
    );

    let (unchanged, mut refresh) = build_with(
        &folder,
        first.notes.as_deref(),
        property::PROPERTY_BUDGET,
        counting_test_frontmatter,
    );
    assert_eq!(refresh.pending.len(), 0);
    refresh.batch();
    assert_eq!(
        TEST_PARSE_CALLS.load(std::sync::atomic::Ordering::Relaxed),
        3
    );
    assert_eq!(
        unchanged
            .notes
            .as_deref()
            .unwrap()
            .field_observations()
            .len(),
        1
    );

    fs::write(
        root.join("B.md"),
        note("changed length body", "Author=Grace"),
    )
    .unwrap();
    let (changed, mut update) = build_with(
        &folder,
        unchanged.notes.as_deref(),
        property::PROPERTY_BUDGET,
        counting_test_frontmatter,
    );
    assert_eq!(update.pending.len(), 1);
    update.batch();
    assert_eq!(
        TEST_PARSE_CALLS.load(std::sync::atomic::Ordering::Relaxed),
        4
    );
    let notes = changed.notes.as_deref().unwrap();
    assert_eq!(
        notes.query_property_page(&PropertyPageRequest {
            key: "Author".into(),
            value: None,
            scalar_only: false,
            limit: 100,
            offset: 0,
        }),
        vec![
            property::PropertyMatch {
                file: property::IndexedFile::from_path(PathBuf::from("A.md")),
                values: vec![Scalar::string("Ada")],
            },
            property::PropertyMatch {
                file: property::IndexedFile::from_path(PathBuf::from("B.md")),
                values: vec![Scalar::string("Grace")],
            },
            property::PropertyMatch {
                file: property::IndexedFile::from_path(PathBuf::from("C.md")),
                values: vec![Scalar::string("Ada")],
            },
        ]
    );
}

#[test]
fn property_budget_omits_excess_properties_without_affecting_search_or_readiness() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = note("planet body with enough words", "Author=Ada");
    for name in ["A.md", "B.md", "C.md"] {
        fs::write(root.join(name), &source).unwrap();
    }
    let folder = Arc::new(Folder::open(root).unwrap());
    let one = NoteProperties::from_parsed(&test_frontmatter(&source)).heap_bytes();
    assert!(one > 0);
    let (index, mut worker) = build_with(&folder, None, one * 2, test_frontmatter);
    worker.batch();
    assert_eq!(ready_notes(&index), 3);
    let notes = index.notes.as_deref().unwrap();
    assert!(
        !notes
            .saved(Path::new("A.md"))
            .unwrap()
            .properties
            .observations()
            .is_empty()
    );
    assert!(
        !notes
            .saved(Path::new("B.md"))
            .unwrap()
            .properties
            .observations()
            .is_empty()
    );
    assert!(
        notes
            .saved(Path::new("C.md"))
            .unwrap()
            .properties
            .observations()
            .is_empty()
    );
    assert_eq!(
        notes.field_observations(),
        vec![FieldObservation {
            key: "Author".into(),
            field_type: FieldType::Text,
            count: 2,
        }]
    );
    assert_eq!(
        library_with(index.clone())
            .property_matches(&PropertyQuery::key("Author"))
            .len(),
        2
    );
    assert_eq!(
        search(&folder, Some(&index), "planet"),
        search(&folder, None, "planet")
    );

    let (refresh, update) = build_with(&folder, Some(notes), one * 2, test_frontmatter);
    assert_eq!(update.pending.len(), 0);
    assert_eq!(
        refresh.notes.as_deref().unwrap().field_observations(),
        vec![FieldObservation {
            key: "Author".into(),
            field_type: FieldType::Text,
            count: 2,
        }]
    );
}

#[test]
fn changed_removed_and_renamed_paths_invalidate_or_reuse_properties() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("A.md"), note("alpha body", "Author=Ada")).unwrap();
    fs::write(root.join("B.md"), note("bravo body", "Author=Beta")).unwrap();
    fs::write(root.join("C.md"), note("charlie body", "Author=Cara")).unwrap();
    fs::write(root.join("E.md"), note("echo body", "Author=Echo")).unwrap();
    let folder = Arc::new(Folder::open(root).unwrap());
    let (first, mut worker) =
        build_with(&folder, None, property::PROPERTY_BUDGET, test_frontmatter);
    worker.batch();
    let prior = first.notes.as_deref().unwrap();
    let library = library_with(first.clone());
    assert_eq!(
        library
            .property_matches(&PropertyQuery::key("Author"))
            .into_iter()
            .map(|matched| matched.file.relative_path)
            .collect::<Vec<_>>(),
        ["A.md", "B.md", "C.md", "E.md"]
    );

    fs::write(
        root.join("B.md"),
        note("changed bravo body", "Author=Grace"),
    )
    .unwrap();
    fs::remove_file(root.join("C.md")).unwrap();
    fs::rename(root.join("A.md"), root.join("D.md")).unwrap();
    let (second, mut update) = build_with(
        &folder,
        Some(prior),
        property::PROPERTY_BUDGET,
        test_frontmatter,
    );
    assert_eq!(
        update
            .pending
            .as_slice()
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        ["B.md", "D.md"]
    );
    let next = second.notes.as_deref().unwrap();
    assert!(!next.0.contains_key(Path::new("A.md")));
    assert!(!next.0.contains_key(Path::new("C.md")));
    assert!(next.saved(Path::new("B.md")).is_none());
    assert!(next.saved(Path::new("D.md")).is_none());
    assert!(std::ptr::eq(
        prior.saved(Path::new("E.md")).unwrap(),
        next.saved(Path::new("E.md")).unwrap()
    ));
    let refreshed = library_with(second.clone());
    assert_eq!(
        refreshed
            .property_matches(&PropertyQuery::key("Author"))
            .into_iter()
            .map(|matched| matched.file.relative_path)
            .collect::<Vec<_>>(),
        ["E.md"]
    );

    update.batch();
    assert_eq!(ready_notes(&second), 3);
    let matches = refreshed.property_matches(&PropertyQuery::key("Author"));
    assert_eq!(
        matches
            .iter()
            .map(|matched| { (matched.file.relative_path.clone(), matched.values.clone(),) })
            .collect::<Vec<_>>(),
        [
            ("B.md".to_owned(), vec![Scalar::string("Grace")]),
            ("D.md".to_owned(), vec![Scalar::string("Ada")]),
            ("E.md".to_owned(), vec![Scalar::string("Echo")]),
        ]
    );
    assert_eq!(
        search(&folder, Some(&second), "changed bravo"),
        search(&folder, None, "changed bravo")
    );
}

#[test]
fn library_pages_stably_beyond_100_and_overlays_live_buffers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut expected_paths = Vec::new();
    for index in 0..123 {
        let name = if index % 2 == 0 {
            format!("Match-{index:03}.md")
        } else {
            format!("match-{index:03}.md")
        };
        fs::write(
            root.join(&name),
            note("body", &format!("Status=[Open]\nAuthor=Author {index:03}")),
        )
        .unwrap();
        expected_paths.push(name);
    }
    for (name, index) in [("Zeta.md", 123), ("alpha.md", 124)] {
        fs::write(
            root.join(name),
            note("body", &format!("Status=[Open]\nAuthor=Author {index:03}")),
        )
        .unwrap();
        expected_paths.push(name.to_owned());
    }
    fs::write(root.join("Wrong-key.md"), note("body", "status=[Open]")).unwrap();
    fs::write(root.join("Wrong-value.md"), note("body", "Status=[Closed]")).unwrap();
    expected_paths.sort_by(|left, right| {
        left.to_ascii_lowercase()
            .cmp(&right.to_ascii_lowercase())
            .then_with(|| left.cmp(right))
    });

    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) =
        build_with(&folder, None, property::PROPERTY_BUDGET, test_frontmatter);
    worker.batch();
    worker.batch();
    assert_eq!(ready_notes(&index), 127);
    let library = library_with(index);

    let query = PropertyQuery::key("Status").with_value(Scalar::string(" open "));
    let matches = library.property_matches(&query);
    assert_eq!(matches.len(), 125);
    assert_eq!(
        matches
            .iter()
            .map(|matched| matched.file.relative_path.clone())
            .collect::<Vec<_>>(),
        expected_paths
    );
    assert!(
        matches
            .iter()
            .all(|matched| { matched.values == vec![Scalar::String("Open".into())] })
    );
    let page = |offset| {
        library.property_page(&PropertyPageRequest {
            key: "Status".into(),
            value: Some(Scalar::string("open")),
            scalar_only: false,
            limit: 100,
            offset,
        })
    };
    assert_eq!(page(0).len(), 100);
    assert_eq!(page(100).len(), 25);
    assert!(page(125).is_empty());
    assert_eq!(page(100)[0].file.relative_path, expected_paths[100]);

    let values = library.workspace_suggestions(&PropertyQuery::key("Author"), &[], &[]);
    assert_eq!(values.len(), 125);
    assert_eq!(
        values,
        (0..125)
            .map(|index| format!("Author {index:03}"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn library_overlays_live_markdown_buffers_and_ignores_non_markdown() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("A.md"), note("disk a", "Author=Ada")).unwrap();
    fs::write(root.join("B.md"), note("disk b", "Author=stale")).unwrap();
    fs::write(root.join("C.md"), note("disk c", "Author=invalid")).unwrap();
    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) =
        build_with(&folder, None, property::PROPERTY_BUDGET, test_frontmatter);
    worker.batch();
    let library = library_with(index);

    // Library index keys are folder-relative, matching explorer item paths.
    let edited = Path::new("B.md");
    let removed = Path::new("C.md");
    let draft = Path::new("D.md");
    let plain = Path::new("Fake.txt");
    let property = |key: &str, value: &str| ParsedProperty {
        key: key.into(),
        value: FrontmatterValue::String {
            value: value.into(),
            multiline: false,
        },
    };
    let buffers = vec![
        OpenBuffer::new(
            edited,
            "live b",
            ParsedFrontmatter::Valid(vec![property("Author", "  Grace  ")]),
        ),
        OpenBuffer::new(removed, "live c", ParsedFrontmatter::Invalid),
        OpenBuffer::new(
            draft,
            "live d",
            ParsedFrontmatter::Valid(vec![property("Author", "Draft")]),
        ),
        OpenBuffer::new(
            plain,
            "plain",
            ParsedFrontmatter::Valid(vec![property("Author", "Wrong")]),
        ),
    ];

    let observations = library.workspace_fields(&buffers);
    assert_eq!(
        observations,
        vec![FieldObservation {
            key: "Author".into(),
            field_type: FieldType::Text,
            count: 3,
        }]
    );
    let options = library.workspace_field_options(&buffers);
    assert_eq!(
        options,
        vec![property::FieldOption {
            key: "Author".into(),
            field_type: FieldType::Text,
        }]
    );
    let suggestions = library.workspace_suggestions(
        &PropertyQuery::key("Author"),
        &buffers,
        &["  Ada  ".into(), "Custom".into()],
    );
    assert_eq!(suggestions, ["Ada", "Custom", "Draft", "Grace"]);

    // A stale indexed value matched by a value query disappears when the live
    // buffer no longer satisfies that value.
    let stale = library.workspace_suggestions(
        &PropertyQuery::key("Author").with_value(Scalar::string("stale")),
        &buffers,
        &[],
    );
    assert!(stale.is_empty());
}

#[test]
fn library_task_project_and_priority_value_suggestions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("Tasks.md"),
        note(
            "body",
            &format!("{TASK_PROJECT_KEY}=[research|Research  Notes|Inbox|Zeta]"),
        ),
    )
    .unwrap();
    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) =
        build_with(&folder, None, property::PROPERTY_BUDGET, test_frontmatter);
    worker.batch();
    let library = library_with(index);

    let configured_calls = std::cell::Cell::new(0usize);
    let priorities = library.workspace_value_suggestions(TASK_PRIORITY_KEY, &[], &[], || {
        configured_calls.set(configured_calls.get() + 1);
        Some(vec!["ignored".into()])
    });
    assert_eq!(
        priorities,
        TASK_PRIORITIES
            .iter()
            .map(|priority| (*priority).to_owned())
            .collect::<Vec<_>>()
    );
    assert_eq!(configured_calls.get(), 0);

    let merged = library.workspace_value_suggestions(TASK_PROJECT_KEY, &[], &[], || {
        configured_calls.set(configured_calls.get() + 1);
        Some(vec!["Research".into(), "Research notes".into()])
    });
    assert_eq!(merged, ["Research", "Research notes", "Inbox", "Zeta"]);
    assert_eq!(configured_calls.get(), 1);

    let fallback = library.workspace_value_suggestions(TASK_PROJECT_KEY, &[], &[], || None);
    assert_eq!(fallback, ["Inbox", "research", "Research  Notes", "Zeta"]);
    assert_eq!(configured_calls.get(), 1);
}

#[test]
fn sqlite_rounding_and_real_path_ties_match_across_index_generations() {
    use super::super::engine::SOURCE_READS;
    for (documents, expected) in [(3, ["B", "A"]), (5, ["B", "A"]), (35, ["A", "B"])] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("A.md"), "sky").unwrap();
        fs::write(root.join("B.md"), "sky.sky...").unwrap();
        fs::write(root.join("C.md"), "x".repeat(18 * documents - 7)).unwrap();
        for n in 3..documents {
            let folder = root.join(format!("Folder {n}"));
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("D.md"), "x").unwrap();
        }
        let folder = Arc::new(Folder::open(root).unwrap());
        SOURCE_READS.set(0);
        let cold = search(&folder, None, "sky");
        assert_eq!(SOURCE_READS.get(), documents);
        assert_eq!(
            cold.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(),
            expected
        );
        let (index, mut worker) = build(&folder, None, FILTER_BUDGET);
        assert_eq!(search(&folder, Some(&index), "sky"), cold);
        worker.batch();
        assert_eq!(search(&folder, Some(&index), "sky"), cold);
    }
}

#[test]
fn property_scope_checks_all_paths_before_ranking_cold_warm_and_over_budget() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for i in 0..140 {
        let phrase = if i == 139 {
            "Warm quartz prism"
        } else {
            "No hint"
        };
        fs::write(
            root.join(format!("Note {i:03}.md")),
            format!("---\ntags: [field, Café, CAFÉ]\n---\n{phrase}"),
        )
        .unwrap();
    }
    fs::write(
        root.join("Quartz.md"),
        "---\nTags: [Café]\n---\nQuartz prism",
    )
    .unwrap();
    fs::write(root.join("Literal.md"), "tags: Café\nQuartz prism").unwrap();
    let folder = Arc::new(Folder::open(root).unwrap());
    for budget in [property::PROPERTY_BUDGET, 0] {
        let (index, mut worker) =
            build_with(&folder, None, budget, property::extract_saved_frontmatter);
        let mut q = file_query(&folder, "");
        q.constraint = Some(super::super::scope::Constraint::Property(
            PropertyQuery::key("tags").with_value(Scalar::string("Cafe\u{301}")),
        ));
        for _ in 0..4 {
            super::super::engine::SOURCE_READS.set(0);
            let (page, hits, _) = q.run(Some(index.clone()), false);
            let reads = super::super::engine::SOURCE_READS.get();
            let page = page.unwrap();
            assert_eq!(hits.len(), 30);
            assert_eq!(page.scope_count(), Some(140));
            assert!(matches!(&hits[0].matched, Match::Property(s) if s.contains("Café")));
            assert_eq!(
                reads,
                if budget == 0 {
                    142
                } else {
                    142 - ready_notes(&index)
                }
            );
            // Browse cached matches past the first thirty, including a
            // refresh that contracts the set below the requested offset.
            let (page, last, _) = q.filename_page(Some(page), false, 150);
            assert_eq!(last.len(), 20);
            assert_eq!(last[0].label(), "Note 120");
            assert_eq!(last[19].label(), "Note 139");
            assert!(matches!(&last[19].matched, Match::Property(s) if s.contains("Café")));
            let (page, middle, _) = q.filename_page(page, false, 60);
            assert_eq!(middle[0].label(), "Note 060");
            assert_eq!(middle.len(), 30);
            q.text = "quartz".into();
            let (narrowed, hits, _) = q.run(page, true);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].label(), "Note 139");
            assert!(matches!(&hits[0].matched, Match::Content(s) if s == "Warm quartz prism"));
            let property = q.constraint.take();
            let (_, all, _) = q.run(narrowed, false);
            assert_eq!(all.len(), 3);
            assert_eq!(all[0].label(), "Quartz");
            q.constraint = property;
            q.text.clear();
            worker.batch();
        }
    }
}

#[test]
fn property_scope_replaces_indexed_values_with_unsaved_drafts_and_never_coerces_types() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (name, value) in [("A", "true"), ("B", "\"true\""), ("C", "false")] {
        fs::write(
            root.join(format!("{name}.md")),
            format!("---\nreviewed: {value}\n---\nBody"),
        )
        .unwrap();
    }
    let folder = Arc::new(Folder::open(root).unwrap());
    let (index, mut worker) = build(&folder, None, FILTER_BUDGET);
    worker.batch();
    let mut q = file_query(&folder, "");
    q.constraint = Some(super::super::scope::Constraint::Property(
        PropertyQuery::key("reviewed").with_value(Scalar::Boolean(true)),
    ));
    let (first, hits, _) = q.run(Some(index), false);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].label(), "A");
    for (name, text) in [
        ("A.md", "No header"),
        ("C.md", "---\nreviewed: true\n---\nLive"),
    ] {
        let draft = obim_native_editor::Session::new(name.into(), text);
        q.drafts.insert(
            Arc::from(Path::new(name)),
            super::super::Draft::fixture(draft.snapshot(), &folder),
        );
    }
    let (updated, hits, _) = q.run(first, false);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].label(), "C");
    q.constraint = Some(super::super::scope::Constraint::Property(
        PropertyQuery::key("reviewed"),
    ));
    assert_eq!(q.run(updated, false).1.len(), 2);
    assert!(
        fs::read_to_string(root.join("C.md"))
            .unwrap()
            .contains("false")
    );
}

#[test]
fn property_scope_respects_completed_visibility_before_capping_the_page() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..40 {
        fs::write(
            dir.path().join(format!("A-{i}.md")),
            "---\ntype: task\ntask-status: done\nproject: Survey\n---\nDone",
        )
        .unwrap();
    }
    fs::write(dir.path().join("Z.md"), "---\nproject: Survey\n---\nOpen").unwrap();
    let folder = Arc::new(Folder::open(dir.path()).unwrap());
    let (index, mut worker) = build(&folder, None, FILTER_BUDGET);
    worker.batch();
    let mut q = file_query(&folder, "");
    q.constraint = Some(super::super::scope::Constraint::Property(
        PropertyQuery::key("project"),
    ));
    let (index, hits, _) = q.run(Some(index), false);
    assert_eq!(hits.len(), 30);
    q.hide_done = true;
    let (_, hits, _) = q.run(index, false);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].label(), "Z");
}

#[test]
fn property_scope_distinguishes_direct_title_plus_header_from_a_body_passage() {
    let dir = tempfile::tempdir().unwrap();
    for (name, body) in [
        ("Quartz", "Only the header"),
        ("Quartz prism", "Quartz in the body"),
    ] {
        fs::write(
            dir.path().join(format!("{name}.md")),
            format!("---\nproject: Quartz\n---\n{body}"),
        )
        .unwrap();
    }
    let folder = Arc::new(Folder::open(dir.path()).unwrap());
    let mut q = file_query(&folder, "quartz");
    q.constraint = Some(super::super::scope::Constraint::Property(
        PropertyQuery::key("project").with_value(Scalar::string("Quartz")),
    ));
    for queued in [false, true] {
        let (_, hits, _) = q.run(None, queued);
        assert_eq!(hits.len(), 2);
        assert!(matches!(&hits[0].matched, Match::Yaml(s) if s.contains("project: Quartz")));
        assert!(matches!(&hits[1].matched, Match::Both(s) if s == "Quartz in the body"));
    }
}
