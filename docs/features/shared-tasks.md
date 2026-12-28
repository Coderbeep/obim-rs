# Shared task system

Completed · 2026-12-28 · Related [editing core](shared-core.md) and
[workspace rules](shared-workspace.md)

## Purpose

Treat Obim tasks as a reusable system that a host can run without opening
a window, reading a folder or connecting to an Apple account. Keep existing
Markdown task notes, board metadata, preferences and desktop behavior
compatible. A task title change must preserve the identity of its file.
Templates stay out of task results.

## Ownership

- [`obim-tasks`](../../crates/obim-tasks/src/lib.rs) interprets and edits
  task notes and checklists, validates
  merged task data, resolves dependencies and projects, and computes
  board and agenda results from supplied notes, layout, preferences and dates.
- The host owns the clock, folder access, live buffers, revision checks,
  publication and rollback. It renders and operates the board, keeps
  transient drafts and focus, and talks to Calendar and Reminders.
- The editing core supplies source edits and Markdown parsing. The workspace
  library continues to coordinate file changes with host-supplied validators.

## Using the library

The [crate example](../../crates/obim-tasks/src/lib.rs) creates, schedules
and completes a task in memory. Run `scripts/iterate.sh tasks` to test the
example and the public API. In an agent session follow the
[coordinator workflow](../../AGENTS.md).

1. Supply one workspace-relative path per note, the original UTF-8 text
   and modification time to [`note::parse`](../../crates/obim-tasks/src/note.rs).
   Keep the source alongside the parsed task for editing. A repairable
   task can have issues. Expose those issues before offering changes.
   The host enforces the 2 MiB limit before reading complete files.
2. Use [`note::with_drafts`](../../crates/obim-tasks/src/note/drafts.rs)
   to overlay unsaved snapshots from this workspace. A draft can add a
   task or remove its task header. The last draft for a path wins.
3. Decode the optional [layout](../../crates/obim-tasks/src/board/layout.rs)
   from `.todo/taskboard.json`. Use `Projection::workspace` for the
   [calendar and agenda](../../crates/obim-tasks/src/board/agenda.rs).
   Use [`Projection::build`](../../crates/obim-tasks/src/board.rs) for
   project selection, saved filters and visible columns. Supply the same
   local calendar date to all views and to edits that set dates.
4. Apply a [`Change`](../../crates/obim-tasks/src/note/fields.rs) to its
   original source. For open documents, apply `note::source_edit` against
   the original editor revision. For saved files, recheck identity and
   contents before writing. Use `note::valid_merge` when the workspace
   combines external changes with local edits. The Mac app connects these
   pieces in its [writer](../../src/standalone/tasks/write.rs) and
   [merge handler](../../src/standalone/external/merge.rs).
5. Before linking tasks, recheck the selected
   [prerequisite](../../crates/obim-tasks/src/board/dependencies.rs)
   against both disk and live notes. Assign any new IDs before writing the
   referring note. When [Undo](../../crates/obim-tasks/src/undo.rs) would
   restore a link, recheck the graph because other notes may have changed.
6. Preserve [manual order](../../crates/obim-tasks/src/board/order.rs)
   across filtered rows. Keep a dirty note's
   [layout change](../../crates/obim-tasks/src/board/pending.rs) in its
   recovery journal. Recheck the workspace, path and saved text before
   publishing that change. For [project changes](../../crates/obim-tasks/src/board/projects.rs),
   prepare against a fresh scan, mark each successfully edited note and
   publish the manifest last. Retry only the unfinished work.

## Acceptance

- [x] The library builds and tests independently without GPUI, Apple
  frameworks or the desktop editor.
- [x] Creation, field changes, checklists, completion, dates, recovery and
  merge checks preserve unrelated source and reject stale edits.
- [x] Board filters, project metadata, ordering and task relationships work
  independently of the visible view. The same input date gives the same
  agenda in every host.
- [x] The Mac app uses the library. Existing regressions, virtual checks,
  packaging fixtures and a signed app cover the integration.

## D-001 · A task library with explicit inputs · 2026-12-28 · Active

The user requested a distinct task system. Keep the current Markdown files
and board layout as the source of truth. Give the library dates and note
contents explicitly so the same logic works in a different time zone or
without a local file system. Keep UI handles and platform services out of
the public types. Revisit the boundary if a future host requires additional
portable task rules.

## D-002 · Calendar and agenda inputs · 2026-12-28 · Active

An open prerequisite can be outside the visible project. Build the graph,
daily deadlines, agenda and pins from the complete task list, before applying
board filters. The desktop host retains row limits, expansion and focus.
Keep Apple event data and Reminders access outside this library.

## D-003 · Guard changes at publication · 2026-12-28 · Active

A note edit, a layout edit and a project-wide operation can succeed or
fail separately. Keep the task version, layout order and project membership
checks in the library. Keep open-document identity, file access, confirmed
writes and recovery storage in the host. A retry must respect newer edits
and avoid repeating a successful creation or project change.

## Validation

- `tasks` passed 54 checks, including the example, 41 unit tests and 12
  public API tests covering [task edits](../../crates/obim-tasks/tests/task_flows.rs)
  and [board operations](../../crates/obim-tasks/tests/board_flows.rs).
- `core` passed 92 checks without optional features and 107 with all
  features. `workspace` passed 35 checks. The dependency checks cover
  each library in isolation.
- `drivers`, `check-app` and `ui-lib` passed, including 12 UI tests.
- `lint` passed with warnings denied. `verify` passed 1,450 tests. Two
  Quick Open timing benchmarks were ignored by design. All nine `ui all`
  checks passed, including task editing, the agenda, simulated Calendar
  access, project changes and live file updates.
- The final Mac package built once. The CLI, Calendar and Reminders
  helper checks passed. The app in `dist` passed strict signature and
  property list checks, and its executable UUID matched the release binary.

The host integration is tested on macOS. An iPhone or iPad host still
needs Swift bindings, its own interface, storage access and services.

For external events alongside task dates, see the
[shared calendar library and provider guide](shared-calendar.md).
