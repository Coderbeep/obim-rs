# Shared workspace rules

Extracted · 2026-12-28 · Related [editing core](shared-core.md)

## Purpose and scope

Obim interprets the same workspace paths and note contents consistently
across hosts. The shared library preserves the desktop editor's public
imports, Markdown spellings, on-disk filenames and recovery data. Sync,
mobile UI and changes to the workspace format are outside this extraction.

## Ownership

- [`obim-core`](shared-core.md) owns snapshots, transactions, Markdown syntax
  and three-way text merging. Editing a single document needs only this crate.
- [`obim-workspace`](../../crates/obim-workspace/src/lib.rs) uses the core with
  its `frontmatter` feature. It owns path and naming rules, bookmark data,
  resource lookup, link repair, passage extraction, attachment staging and
  decisions about external changes.
- Hosts supply admitted paths, file contents and format validators. They
  retain access and identity checks, file watching, rendering, image
  decoding, writes and rollback. A successful lookup never grants file access.
  The Mac [file adapter](../../src/standalone/explorer/directory/links.rs)
  and [external-change handler](../../src/standalone/external.rs) show where
  these checks run.

## Using the workspace library

1. Supply a complete set of root-relative file paths to
   [`links::Index`](../../crates/obim-workspace/src/links/mod.rs). Keep
   unchanged files in the index because they can shadow a moved resource.
   For an untitled draft, only workspace PDF references can be repaired.
2. Record moves in [`Changes`](../../crates/obim-workspace/src/paths.rs)
   using the original paths. A path is mapped once, including swaps. Apply
   the same changes to [bookmarks](../../crates/obim-workspace/src/bookmarks.rs).
   Use `Index::plan_moves` for renames and moves. Removals have no replacement
   target. [`plan_repair`](../../crates/obim-workspace/src/links/moves.rs)
   evaluates the saved file and working copy independently. Check the
   supplied revision again before applying edits.
3. For [passage extraction](../../crates/obim-workspace/src/links/extract.rs),
   check both sibling links and preserve the selected bytes. The host writes
   the complete sibling, rechecks both notes and uses the actual published
   filename before editing the source.
4. Stage [attachments](../../crates/obim-workspace/src/attachments.rs) in
   memory. Persist the files referenced by the snapshot being saved. Keep
   the other bytes available for Undo. Validate names and content again
   when restoring a checkpoint.
5. Give [`external::plan`](../../crates/obim-workspace/src/external.rs) the
   saved text, working snapshot, recovery state and observed version. The
   host checks whether referenced attachments still need saving and
   supplies the [task validator](shared-tasks.md) or the canvas validator.
   Deliver accepted changes to
   every current view without adding remote edits to local Undo.

## Acceptance

- [x] A headless host can resolve links and plan source-preserving repairs
  across renames, moves, ambiguous names, PDF companions and draft buffers.
- [x] A host can stage and recover attachments and identify which bytes a
  note still references. Invalid paths and conflicting data remain rejected.
- [x] External changes preserve local edits, prior conflicts and recovery
  state. The desktop app uses the same workspace rules.
- [x] The standalone workspace tests, desktop checks and packaging fixtures
  cover the new crate. Dependencies point from the host to the workspace
  and editing core, and from the workspace to the core.

## D-001 · A library with explicit inputs · 2026-12-28 · Active

The requested module is a sibling of `obim-core`. Keep file and UI handles
out of its public API. The existing editor works without a workspace, so
placing folder policy there would add dependencies to standalone editing.
Prefer decisions over supplied paths, bytes and snapshots to a general
filesystem abstraction. Revisit this boundary if a second host needs new
inputs. Keep task and canvas validation with their respective owners.

## Validation

Run [the iteration helper](../../scripts/iterate.sh) with `--coordinator`
in an agent session.

- `workspace` passed 35 checks including the runnable rename example,
  [link and path cases](../../crates/obim-workspace/tests/workspace_links.rs),
  [attachments and bookmarks](../../crates/obim-workspace/tests/workspace_files.rs)
  and [external updates](../../crates/obim-workspace/tests/workspace_updates.rs).
- `core` passed 90 checks without optional features and 105 with all
  features. Both `workspace` and `core` reject desktop dependencies in the
  corresponding library's dependency tree.
- `drivers` passed the dependency and package receipt fixtures.
  `check-app` and `ui-lib` passed, including 12 UI-only tests.
- `lint` passed with warnings denied. `verify` passed 1,438 tests across the
  three packages. Two opt-in timing benchmarks were ignored. All existing
  tests in the touched modules were retained, with 21 new integration tests.
- `ui all` passed the catalog and eight virtual desktop checks. They covered
  file moves with live links, saving and reopening dropped attachments,
  PDF companions, and external edits, conflicts and recovery in two views.

The [macOS packaging receipt](../../scripts/package-macos.sh) includes the
workspace manifest and all library sources. A future host still needs its
own file access, format validation and event delivery. This extraction has
been tested on macOS only. It adds no iOS target or Swift bindings.
