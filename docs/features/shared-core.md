# Shared Rust editing core

Extracted · 2026-12-28

## Purpose and scope

Obim shares document editing across hosts so a change to selection, undo
or Markdown behavior has one implementation. This first step preserves the
desktop app, its file formats and its Rust import paths. An iPad app, sync
service and changes to the workspace format are outside this step.

## Ownership

- [`obim-core`](../../crates/obim-core/src/lib.rs) owns source snapshots,
  selections, transactions, undo, Unicode input, clipboard edits, search,
  Markdown commands and projection, file classification and text merges.
  An indexed command must match the source, document and revision. Each
  view keeps its own history. A grouped edit is undone in one step.
- [`obim-workspace`](shared-workspace.md) uses the core for decisions about
  paths, links, bookmarks, attachment recovery and external edits. A host
  that only edits one buffer can depend on the core alone.
- [`obim-tasks`](shared-tasks.md) uses the core's Markdown parser, snapshots
  and edits for task notes, checklists, project changes and agenda results.
- The [surface](../../src/surface/rich/mod.rs) owns layout, focus, event
  routing and native clipboard access. For example, the surface reads
  clipboard data and the core decides how to paste it at multiple carets.
- The [app](../../src/standalone.rs) owns file access, saves, recovery journals,
  Calendar and Reminders integration and OS services. It supplies
  [file-specific validation](../../src/standalone/external/merge.rs) for
  the core's three-way text merge.

## Using the core

Depend on `crates/obim-core` directly from a Rust host. The crate example
shows how to start a `Session`, parse a snapshot, apply a command and undo
it. Rebuild the Markdown index after the source changes. The
[input tests](../../crates/obim-core/tests/host_input.rs) show how to handle
UTF-16 input, tables and deferred edits without a window.

The default core includes Markdown. Enable `frontmatter` for YAML
properties, `json` for JSON edits and `html-tables` for pasting HTML
tables. The desktop `markdown-editor` feature enables all three.

## Acceptance

- [x] A host can depend directly on `obim-core` and test the editor without
  GPUI, Objective-C or the application package.
- [x] Existing `obim_native_editor` callers use the same Rust types. The
  headless, UI-only and desktop release configurations compile.
- [x] Shared editing tests and desktop regressions pass. Development checks
  include the app and core, and packaging observes changes in the core.

## Decision D-001 · 2026-12-28 · Active

The shared core is useful regardless of the next platform. Use a Cargo
workspace with a one-way dependency from `obim-native-editor` to `obim-core`.
The former desktop feature flag also gated portable behavior such as view
history. A separate crate gives that code an independent dependency list
and test target. The [existing library](../../src/lib.rs) re-exports the
same types so hosts can migrate incrementally. Revisit further splits when
another host needs a distinct capability.

## Verification

Use `scripts/iterate.sh --coordinator` with the following checks.

- `core` passed with no optional features and with all three. Both `core`
  and `verify` check the dependency tree for desktop frameworks.
- `drivers` passed, including changes to the core source and manifest
  invalidating the macOS package receipt. `ui-lib` and `check-app` passed.
- `lint` and `verify` passed across the workspace. Of 1,419 tests, 1,417
  passed and two timing benchmarks were ignored. The [compatibility
  test](../../tests/foundation.rs) sends edits and undo between a native
  session and a core view.
- `ui all` passed all nine virtual checks on macOS, including table input,
  clipboard, file changes with multiple open views and reopening attachments.
  A future platform still needs its own build and device checks.
