//! Exercise the public API from a small host with no disk or UI dependency.
use chrono::NaiveDate;
use obim_core::Session;
use obim_search::{
    Backlink, Citation, Constraint, Draft, FILTER_BUDGET, Filter, Hit, Index, Indexer, Item, Kind,
    Match, NoteKey, NoteVersion, Query, RESULTS, ReferenceTarget, ReferenceVersion, Source, Status,
    can_move,
    property::{PropertyQuery, Scalar, extract_saved_frontmatter},
};
use std::{
    collections::BTreeMap,
    io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    revision: u64,
    bytes: u64,
}

impl NoteVersion for Stamp {
    fn size(&self) -> u64 {
        self.bytes
    }
}

struct Workspace {
    id: u64,
    parent: AtomicU64,
    files: BTreeMap<Arc<Path>, (Stamp, String)>,
    reads: AtomicUsize,
    retired: AtomicBool,
    partial: bool,
}

impl Workspace {
    fn new(files: &[(&str, &str)]) -> Self {
        let mut ws = Self {
            id: 1,
            parent: AtomicU64::new(1),
            files: BTreeMap::new(),
            reads: AtomicUsize::new(0),
            retired: AtomicBool::new(false),
            partial: false,
        };
        for &(name, source) in files {
            ws.put(name, source);
        }
        ws
    }

    fn put(&mut self, name: &str, text: &str) {
        let stamp = Stamp {
            revision: self.files.len() as u64 + 1,
            bytes: text.len() as u64,
        };
        self.files
            .insert(Path::new(name).into(), (stamp, text.to_owned()));
    }

    fn catalog(self: &Arc<Self>) -> Index<Stamp> {
        let (index, mut worker) =
            Indexer::prepare(self.clone(), None, Arc::default(), FILTER_BUDGET).unwrap();
        while !worker.pending().is_empty() {
            worker.batch();
        }
        index
    }

    fn draft(&self, id: u128, text: &str) -> Draft {
        let snapshot = Session::new("Live".into(), text).snapshot();
        Draft::new(Uuid::from_u128(id), snapshot, Some(self.root_identity()))
    }
}

impl Source for Workspace {
    type Version = Stamp;

    fn root_identity(&self) -> (u64, u64) {
        (self.id, 1)
    }
    fn is_current(&self) -> bool {
        !self.retired.load(Relaxed)
    }
    fn directory_identity(&self, _: &Path) -> Option<(u64, u64)> {
        Some((self.id, self.parent.load(Relaxed)))
    }
    fn file_id(&self, path: &Path) -> Option<u64> {
        Some(self.files.get(path)?.0.revision)
    }
    fn walk_for_search(
        &self,
        mut visit: impl FnMut(Item, Option<Stamp>) -> bool,
    ) -> io::Result<()> {
        // Deliberately supply reverse order. The engine owns traversal ties.
        for (path, (stamp, _)) in self.files.iter().rev() {
            let item = Item::file(path.clone(), Some(stamp.revision));
            let version = (item.kind == Kind::Note).then_some(*stamp);
            if !visit(item, version) {
                break;
            }
        }
        if self.partial {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    fn read_note(&self, path: &Path, expected: Option<u64>) -> Option<String> {
        self.reads.fetch_add(1, Relaxed);
        let (stamp, text) = self.files.get(path)?;
        expected
            .is_none_or(|id| id == stamp.revision)
            .then(|| text.clone())
    }

    fn read_version(&self, path: &Path, version: Stamp) -> Option<String> {
        let (stamp, text) = self.files.get(path)?;
        (*stamp == version).then(|| text.clone())
    }
}

fn labels(rows: &[Hit]) -> Vec<String> {
    rows.iter().map(Hit::label).collect()
}

#[test]
fn preview_then_verified_content_is_stable_across_index_batches() {
    let ws = Arc::new(Workspace::new(&[
        ("Moon.md", "🌖 Moonrise"),
        ("A.md", "Look at the MOON"),
        ("B.md", "---\ntitle: moon\n---\nNight"),
        ("Noise.md", "moo oon"),
        ("Clip.png", "moon"),
    ]));
    let query = Query::new(ws.clone(), "moon");
    let (index, mut worker) =
        Indexer::prepare(ws.clone(), None, Arc::default(), FILTER_BUDGET).unwrap();
    let preview = query.filename_page(Some(index.clone()), false, 0);
    assert_eq!(labels(&preview.1), ["Moon"]);
    assert_eq!(preview.1[0].matched, Match::Direct);
    let cold = query.finish_page(preview).1;
    assert_eq!(cold.len(), 3);
    assert_eq!(cold[0].matched, Match::Both("🌖 Moonrise".into()));
    assert!(
        cold.iter()
            .any(|hit| hit.matched == Match::Content("Look at the MOON".into()))
    );
    assert!(cold.iter().any(|hit| matches!(hit.matched, Match::Yaml(_))));
    worker.batch();
    assert_eq!(index.notes().unwrap().ready().count(), 4);
    let warm = query.run(Some(index.clone()), false).1;
    assert_eq!(labels(&cold), labels(&warm));
    assert!(warm.iter().zip(&cold).all(|(a, b)| a.matched == b.matched));
    ws.reads.store(0, Relaxed);
    let accepted = query.run(Some(index), true).1;
    assert_eq!(accepted[0].matched, Match::Direct);
    assert_eq!(ws.reads.load(Relaxed), 0);
}

#[test]
fn narrowing_respects_draft_identity_and_parent_replacement() {
    let ws = Arc::new(Workspace::new(&[
        ("Folder/A.md", "quartz on disk"),
        ("B.md", "sand"),
    ]));
    let mut query = Query::new(ws.clone(), "qua");
    let path: Arc<Path> = Path::new("Folder/A.md").into();
    query.drafts.insert(path.clone(), ws.draft(1, "ink"));
    let (index, hits, _) = query.run(Some(ws.catalog()), false);
    assert!(hits.is_empty());
    // A reopened document can have the same revision and a different UUID.
    query.drafts.insert(path, ws.draft(2, "Quartz in draft"));
    query.text = "quar".into();
    let (index, hits, _) = query.run(index, false);
    assert_eq!(hits[0].matched, Match::Content("Quartz in draft".into()));
    ws.parent.store(2, Relaxed);
    assert!(query.run(index.clone(), false).1.is_empty());
    query.drafts.clear();
    assert_eq!(
        query.run(index, false).1[0].matched,
        Match::Content("quartz on disk".into())
    );
}

#[test]
fn property_pages_narrow_the_full_scope_and_ignore_stale_overlays() {
    let mut ws = Workspace::new(&[]);
    for n in 0..RESULTS + 2 {
        ws.put(
            &format!("Note {n:02}.md"),
            &format!("---\nproject: [Optics, Lens]\n---\nItem {n:02}"),
        );
    }
    let ws = Arc::new(ws);
    let mut query = Query::new(ws.clone(), "");
    query.constraint = Some(Constraint::Property(
        PropertyQuery::key("project").with_value(Scalar::string("Optics")),
    ));
    let (index, hits, _) = query.filename_page(Some(ws.catalog()), false, 0);
    assert_eq!(hits.len(), RESULTS);
    assert_eq!(index.as_ref().unwrap().scope_count(), Some(RESULTS + 2));
    let (index, last, _) = query.filename_page(index, false, usize::MAX);
    assert_eq!(labels(&last), ["Note 30", "Note 31"]);
    query.text = "Item 31".into();
    let (index, hits, _) = query.run(index, false);
    assert_eq!(labels(&hits), ["Note 31"]);
    query.text.clear();
    query.drafts.insert(
        Path::new("Note 31.md").into(),
        ws.draft(3, "---\nproject: Optics\n---\nLive"),
    );
    let (index, hits, _) = query.filename_page(index, false, RESULTS);
    assert_eq!(hits.len(), 2);
    ws.parent.store(2, Relaxed);
    let (index, hits, _) = query.filename_page(index, false, RESULTS);
    assert_eq!(labels(&hits), ["Note 30"]);
    assert_eq!(index.unwrap().scope_count(), Some(RESULTS + 1));
}

#[test]
fn days_filters_templates_and_recent_entries_share_one_catalog() {
    let ws = Arc::new(Workspace::new(&[
        ("Daily/2028-03-01.md", "today"),
        ("Daily/2028-02-29.md", "---\nproject: optics\n---\nDraw 🪐"),
        ("Daily/2028-02-28.md", "older"),
        ("Daily/2028-02-27.md", "too early"),
        ("Done.md", "---\ntype: task\ntask-status: done\n---\nReview"),
        (
            "Seed.Knap.md",
            "---\ntype: task\ntask-status: done\n---\nReview",
        ),
        ("View.pdf", ""),
        ("View.png", ""),
    ]));
    let mut query = Query::new(ws.clone(), "");
    query.constraint = Some(Constraint::Days {
        folder: "Daily".into(),
        before: NaiveDate::from_ymd_opt(2028, 3, 1).unwrap(),
        span: Some(2),
    });
    let (index, days, _) = query.run(Some(ws.catalog()), false);
    assert_eq!(labels(&days), ["2028-02-29", "2028-02-28"]);
    assert_eq!(days[0].matched, Match::Day("Draw 🪐".into()));
    query.constraint = None;
    query.hide_done = true;
    query.text = "Review".into();
    let (index, hits, _) = query.run(index, false);
    assert_eq!(labels(&hits), ["Seed.Knap"]);
    assert_eq!(hits[0].status, Status::Plain);
    query.text.clear();
    query.filter = Filter::Pdfs;
    query.recent = ["Done.md", "View.png", "View.pdf", "Missing.pdf"]
        .map(|s| Arc::from(Path::new(s)))
        .into();
    let (_, recent, _) = query.run(index, false);
    assert_eq!(labels(&recent), ["View.pdf"]);
    let pdf = Item::file(Path::new("View.pdf"), None);
    assert!(!can_move(&[pdf], Path::new("View.pdf.notes/Pages")));
}

#[test]
fn caches_are_scoped_to_the_root_even_with_identical_names_and_stamps() {
    let a = Arc::new(Workspace::new(&[("Saved.md", "dawn")]));
    let mut b = Workspace::new(&[("Saved.md", "dusk")]);
    b.id = 2;
    let b = Arc::new(b);
    let first = a.catalog();
    let (index, _) = Indexer::prepare(
        b.clone(),
        first.notes().map(Arc::as_ref),
        Arc::default(),
        FILTER_BUDGET,
    )
    .unwrap();
    assert_eq!(index.notes().unwrap().ready().count(), 0);
    let preview = Query::new(a.clone(), "Saved").filename_page(Some(first.clone()), false, 0);
    assert!(
        Query::new(b.clone(), "Saved")
            .finish_page(preview)
            .1
            .is_empty()
    );
    let (prior, hits, _) = Query::new(a, "dus").run(Some(first), false);
    assert!(hits.is_empty());
    let query = Query::new(b.clone(), "dusk");
    assert_eq!(labels(&query.run(prior, false).1), ["Saved"]);
    b.retired.store(true, Relaxed);
    assert!(query.run(Some(index), false).0.is_none());
}

#[test]
fn cancelled_and_partial_work_never_publishes_a_complete_lookup() {
    let mut ws = Workspace::new(&[("A.md", "[[Idea]]"), ("Idea.md", "note")]);
    ws.partial = true;
    let ws = Arc::new(ws);
    let partial = ws.catalog();
    assert!(partial.warning().is_some());
    assert!(partial.links(|| false).is_none());
    let query = Query::new(ws.clone(), "Idea");
    let page = query.filename_page(Some(partial), false, 0);
    assert!(!page.1.is_empty());
    query.cancel.store(true, Relaxed);
    let (catalog, rows, _) = query.finish_page(page);
    assert!(catalog.is_none() && rows.is_empty());
    let ws = Arc::new(Workspace::new(&[("A.md", "text")]));
    let index = ws.catalog();
    assert!(index.links(|| true).is_none());
    assert!(index.links(|| false).unwrap().contains(Path::new("A.md")));
}

#[test]
fn incoming_links_use_rendered_ranges_and_only_refresh_changed_drafts() {
    let body = "\u{feff}# Work\nSee [[Idea|sketch]] and `[[Idea]]`.";
    let ws = Arc::new(Workspace::new(&[
        ("Idea.md", "[[Idea]]"),
        ("Journal.md", body),
        ("Other.md", "nothing"),
    ]));
    let catalog = ws.catalog();
    let generation = Arc::new(AtomicBool::new(false));
    let target = ReferenceTarget::Note(Path::new("Idea.md").into());
    let (mut version, sources) = ReferenceVersion::begin::<Backlink>(
        generation.clone(),
        target.clone(),
        BTreeMap::new(),
        None,
    );
    let scan = sources.backlinks(ws.clone(), &catalog).unwrap();
    assert_eq!(scan.reads, 1);
    assert!(!scan.incomplete);
    assert_eq!(scan.rows.len(), 1);
    let row = &scan.rows[0];
    assert_eq!(&body[row.resolve(body).unwrap()], "[[Idea|sketch]]");
    assert!(row.resolve(&body.replace("# Work", "# Another")).is_none());
    version.published(true);
    let saved: Arc<[_]> = scan.rows.into();
    let changed = BTreeMap::from([
        (
            NoteKey::File(Path::new("Journal.md").into()),
            ws.draft(1, ""),
        ),
        (
            NoteKey::File(Path::new("Other.md").into()),
            ws.draft(2, "[[Idea]]"),
        ),
    ]);
    let (next, refresh) = ReferenceVersion::begin(
        generation.clone(),
        target,
        changed,
        Some((&version, &saved)),
    );
    let updated = refresh.backlinks(ws.clone(), &catalog).unwrap();
    assert_eq!(updated.reads, 0);
    assert_eq!(updated.rows.len(), 1);
    assert_eq!(updated.rows[0].note.as_ref(), Path::new("Other.md"));
    generation.store(true, Relaxed);
    assert!(!next.same_catalog());
    assert!(saved[0].resolve(body).is_none());
    assert!(refresh.backlinks(ws, &catalog).is_none());
}

#[test]
fn citations_separate_pdf_targets_and_pathless_drafts() {
    let a = "[first](One.pdf#page=1&selection=0,0,0,3)";
    let b = "[second](Two.pdf#page=2&annotation=1R)";
    let ws = Arc::new(Workspace::new(&[
        ("One.pdf", ""),
        ("Two.pdf", ""),
        ("A.md", a),
        ("Untitled.md", b),
    ]));
    let catalog = ws.catalog();
    let generation = Arc::new(AtomicBool::new(false));
    let pdf = |path: &str| ReferenceTarget::Pdf(Arc::from(Path::new(path)));
    let (mut first, sources) = ReferenceVersion::begin::<Citation>(
        generation.clone(),
        pdf("One.pdf"),
        BTreeMap::new(),
        None,
    );
    let scan = sources.citations(&*ws, &catalog).unwrap();
    assert_eq!(scan.rows.len(), 1);
    assert_eq!(scan.rows[0].page, 0);
    assert_eq!(&a[scan.rows[0].resolve(a).unwrap()], a);
    first.published(true);
    let saved: Arc<[_]> = scan.rows.into();
    let id = Uuid::from_u128(42);
    let drafts = BTreeMap::from([(NoteKey::Draft(id), ws.draft(42, b))]);
    let (second, sources) =
        ReferenceVersion::begin(generation, pdf("Two.pdf"), drafts, Some((&first, &saved)));
    let scan = sources.citations(&*ws, &catalog).unwrap();
    assert_eq!(scan.rows.len(), 2);
    assert!(
        scan.rows
            .iter()
            .all(|row| row.page == 1 && row.note.as_ref() == Path::new("Untitled.md"))
    );
    assert_eq!(scan.rows[0].draft, None);
    assert_eq!(scan.rows[1].draft, Some(id));
    drop(second);
    assert!(sources.citations(&*ws, &catalog).is_none());
}

#[test]
fn no_property_space_still_reuses_the_filter_and_falls_back_to_exact_values() {
    let ws = Arc::new(Workspace::new(&[(
        "Note.md",
        "---\nproject: Ink\n---\nSketch",
    )]));
    let prepare = |previous| {
        Indexer::prepare_with(
            ws.clone(),
            previous,
            Arc::default(),
            FILTER_BUDGET,
            0,
            extract_saved_frontmatter,
        )
        .unwrap()
    };
    let (index, mut worker) = prepare(None);
    worker.batch();
    let notes = index.notes().unwrap();
    let path = Path::new("Note.md");
    assert_eq!(notes.ready().count(), 1);
    assert!(notes.properties(path).is_none());
    let (refreshed, worker) = prepare(Some(notes.as_ref()));
    assert!(worker.pending().is_empty());
    let mut query = Query::new(ws.clone(), "");
    query.constraint = Some(Constraint::Property(
        PropertyQuery::key("project").with_value(Scalar::string("Ink")),
    ));
    assert_eq!(labels(&query.run(Some(refreshed), false).1), ["Note"]);
    assert_eq!(ws.reads.load(Relaxed), 1);
}
