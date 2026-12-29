# Shared workspace search

Completed · 2026-12-29 · Related [editing core](shared-core.md),
[workspace](shared-workspace.md) and [tasks](shared-tasks.md)

## Purpose and scope

Give Mac and future mobile hosts one implementation of workspace search.
Share Quick Open ranking, content matching, note indexing, property and day
queries, backlink discovery and citation lookup. Preserve current behaviour
and the on-disk workspace. This change adds no search service, persistent
index, sync protocol, mobile UI or new search syntax.

## Invariants and ownership

- The host grants access to a workspace, checks file and directory identities,
  schedules work, cancels outdated requests and presents results.
- The library owns matching, ordering, limits and cache decisions. It must
  remain usable without a window or an Apple framework.
- Live drafts take priority over saved text. Stale identities and incomplete
  indexes must never authorize a cached result. Excerpts respect managed
  frontmatter, and offsets retain the editor’s text semantics.

## Acceptance

- [x] A headless host can search by name, content, property and day, page
  results, cancel work and apply drafts without a desktop dependency.
- [x] Quick Open keeps its filename preview, ranking, filtering and recent
  items. Cached searches and cold searches agree across edits.
- [x] Backlinks and citations retain their resolution, excerpts and limits.
- [x] Mac uses the library and passes focused, workspace and virtual UI
  checks. The signed release contains the verified inputs.

## D-001 · A host supplies workspace access · 2026-12-29 · Active

The desktop editor already validates root and parent identities and reads
notes in bounded batches. Keep those permissions and worker lifetimes in
the host so a second client can supply its own authorized storage.

## D-002 · Share catalog identities and verify versions · 2026-12-29 · Active

`obim-workspace` owns a catalog entry and the distinction between saved
paths and pathless drafts. `obim-search` accepts opaque document and folder
identities and a host-defined saved version. Reuse requires the same root
and file version. A different parent suppresses the live overlay instead
of silently reading a replacement file. A PDF change also changes the
identity of the citation request.

## D-003 · Allow immediate search while indexing · 2026-12-29 · Active

A complete directory walk is useful before a worker reads a single note.
Publish that catalog immediately. Add compact filters in batches and check
unindexed notes directly. All consumers share one link resolver. A partial
walk may display results with a warning but cannot establish link uniqueness.

## Adding a host

See the [in-memory host and tests](../../crates/obim-search/tests/workspace_search.rs)
and [Mac storage adapter](../../src/standalone/explorer/search/source.rs).
The public [storage interface](../../crates/obim-search/src/source.rs) has
no window, filesystem handle, event loop or native framework types.

1. Implement `Source` over an authorized workspace. Return root-relative
   `Item` values, a stable root identity and a version for each indexable
   note. Its equality must distinguish replacements and edits of equal
   length. Check the version again after reading. A missing version makes
   that file eligible for direct reads. The host enforces size limits
   before allocating, rejects unsafe paths and supplies locale rules.
2. Run `Indexer::prepare` on a worker. Make the returned `Index` available
   immediately. Schedule `batch` while work remains and yield between calls.
   A batch stops after 64 notes or after the first note that brings input
   to at least 1 MiB. Default budgets are 32 MiB for signatures and 8 MiB
   for properties. These limits cover projections, not total process memory.
   A note larger than 10 MiB can contribute keys from a bounded preview.
3. Build a `Query` from the current input. Supply recent paths, a file filter,
   a property or day constraint and `Draft` snapshots keyed by relative path
   as needed. For one response call `run`. For an early preview display
   `filename_page` and pass that page unchanged to `finish_page` on the same
   request. Set the request’s cancellation flag on replacement. Never
   display the result of an obsolete request.
4. Keep each picker’s returned index for narrowing within that generation.
   `PropertyIndex` overlays open buffers for key and value suggestions,
   including while the initial directory walk is pending. For a full
   property search use `Constraint::Property` so notes missing a projection
   get an exact check.
5. For incoming links or PDF passages, call `ReferenceVersion::begin` with
   a `ReferenceTarget`, the generation flag and current drafts. Keep the
   handle alive while `backlinks` or `citations` runs. Reuse published rows
   only with their matching handle. On activation revalidate the file,
   document and selection, then resolve the passage in fresh text. Ranges
   are UTF-8 bytes in the original buffer, including any leading BOM.
6. Retire the shared generation on disk changes. Start a new walk and pass
   the last index’s notes for verified reuse. Releasing a single reference
   handle cancels only its own scan.

A future iPad host can supply coordinated document reads and native result
views. This library searches the Markdown workspace, including links to PDF
passages. The [PDF library](shared-pdf.md) owns search within a PDF’s pages.

## Execution

- 2026-12-29 · Traced the picker, workspace index and reference scans.
  Confirmed the starting file tree matches GitHub main.
- 2026-12-29 · Shared workspace catalog identities. All 36 workspace tests
  and the iteration helper fixtures passed. Moved the query engine, compact
  index, property operations, backlinks and citation scans into the new
  library. Connected the Mac explorer to the storage interface.
- 2026-12-29 · Exercised the public API from memory, including changing
  workspaces, switching PDFs and reopening a draft at the same revision.
  A Mac refresh test caught an unnecessary reread after the property budget
  filled. Omitted projections now consume no budget on refresh. The note’s
  signature stays available and property queries fall back to verified text.
- 2026-12-29 · The portable check passed 22 unit tests, nine public API
  tests and one documentation example. All 79 enabled Mac tests matching
  `search` passed. The two opt-in timing benchmarks stayed excluded.
- 2026-12-29 · Clippy passed with warnings denied. The combined workspace
  suite passed 1,519 tests with two timing benchmarks excluded. The build
  without optional editor features and all 12 standalone UI tests passed.
- 2026-12-29 · All nine virtual UI checks passed. Compared 565 captures
  with the previous build. All 15 explorer search captures, nine inspector
  property captures and five dedicated note and PDF backlink captures
  matched byte for byte. Checked differences in generated folder paths,
  daily dates and the order of two draft IDs separately.
- 2026-12-29 · The release feature check finished without warnings.
  Packaged once on main and verified the ad-hoc signature, property list,
  new input receipt and matching arm64 executable UUID. Calendar and
  Reminders helper self-tests passed. Source and test files matched
  the verified snapshot after packaging. No mobile build was attempted.
