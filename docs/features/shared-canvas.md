# Shared canvas and handwriting

Completed · 2026-12-28 · Related [canvas guide](../canvas.md) and
[shared workspace](shared-workspace.md)

## Purpose and scope

Make the board usable from another host without copying the Mac editor.
Move JSON Canvas parsing, indexing, geometry, edits, search, card previews
and Excalidraw conversion to `obim-canvas`. Prepare for handwritten notes
and sketches on iPad by accepting precise stylus samples independently of
any input framework. Preserve existing desktop controls and file formats.

## Invariants and ownership

- The `obim-core` session owns text, revisions and undo history. Each host
  owns its camera, selection, gestures and transient feedback. The scene
  is a derived view of a specific document snapshot.
- Edits preserve unaffected rows and opaque field values. Only a successful
  write to the matching snapshot can advance the projection. A gesture
  commits as a single undo step.
- The host resolves workspace paths, loads assets, enforces resource limits
  and paints the result. The library has no windowing or Apple framework
  dependency. Existing Excalidraw files remain read-only.
- Measured pen samples and speculative input have different lifetimes.
  Preserve the measured positions, elapsed time and optional sensor values.
  Predictions must never enter a finished stroke.

## Acceptance

- [x] The library builds and tests independently, including a consumer
  using only the public API and an editor session.
- [x] Moves, edits, insertion, deletion, stacking, clipboard operations,
  file repairs and search retain desktop behavior. Stale or malformed
  edits cannot corrupt the board.
- [x] A host can capture a precise stroke across pan and zoom, replace a
  predicted tail, cancel, finish and hit-test a stroke without platform APIs.
- [x] The Mac app uses the shared implementation. Workspace, virtual UI,
  packaging and signing checks pass.

## D-001 · A snapshot owns the edit coordinates · 2026-12-28 · Active

JSON byte ranges and spatial indexes belong to a single source. Keep
localized edits and incremental updates together in the library. Let
the host apply a batch through its existing editor so composition,
notifications and undo continue to work across views.

## D-002 · Keep stroke capture independent of storage · 2026-12-28 · Active

A pen drawing might become a note attachment or a layer on a board.
Expose world-space samples and transient predictions first. Defer the
storage format, brush rendering, platform bindings and an iPad UI until
the drawing workflow and interoperability requirements are specified.
Do not add private ink fields to existing JSON Canvas files.

## Using the shared library

Start with the [runnable board example](../../crates/obim-canvas/src/lib.rs).
For inspection, use `Scene::parse`. For an editable board, call
`Scene::from_snapshot(session.snapshot())`. The library retains the
immutable rope and decodes card text previews on demand. A second pane
can have its own camera and selection over the same document.

1. Query `scene.cards()` and `scene.wires()` in world coordinates. For
   a move, call `begin_move` once. Pass local points to `Gesture::drag` and
   the resulting gesture to `Scene::visible`. The [preview geometry](../../crates/obim-canvas/src/interaction.rs)
   accounts for wires crossing the selection and returns items in paint
   order. Drop the gesture to discard an uncommitted move.
2. Use `NewCard` for new rows, supplying an ID from the host. For copy and
   paste, pair `Scene::copy` with `paste` and an ID generator. Only internal
   connections travel with the copied cards. The destination checks IDs.
3. Build a [plan](../../crates/obim-canvas/src/plan.rs) for the action.
   A host can reject `len_after()` over its file size limit or skip an
   empty plan. Apply once with `HistoryGroup::Isolated`. Use a stable
   `HistoryGroup::Continue` ID for keystrokes in a single active field.
4. Rebuild from the new snapshot after undo, redo or a peer's change.
   Discard selections and gestures that relied on old row indices.
   `same_source` checks the document ID, revision and rope identity before
   accepting background results. Rebuild a rejected edit from current
   state only after confirming the user's intent.

For an Excalidraw preview, read a bounded file through the host's normal
path checks. [Drawing conversion](../../crates/obim-canvas/src/drawing.rs)
returns SVG and paper color. The host rasterizes the SVG. Embedded files
and links in drawing data are never loaded by the library.

## Pen input on a future iPad

The [ink module](../../crates/obim-canvas/src/ink.rs) includes a runnable
example. The [capture tests](../../crates/obim-canvas/tests/ink.rs) cover
updates, corrections and hit testing.

- Track one `StrokeBuilder` per contact. The host decides whether each
  contact draws, pans or is ignored. Convert local points to world
  positions with `Camera::world` at capture time. Keep fractional values
  through zoom changes. Board card snapping is separate.
- Provide elapsed time from contact start. Pressure is optional and
  normalized to the inclusive range 0–1. Zero is a real measurement.
  Tilt uses altitude above the plane and azimuth from positive x toward
  positive y, in radians. Supply values in the drawing's coordinate system.
- Pass each batch of new measured points in order, including coalesced
  samples once. The second slice passed to `extend` replaces predictions
  even when empty. Save the returned index range if pressure or tilt
  estimates can be refined later. `correct` replaces both sensor values
  at an index, including after pen-up.
- Render the provisional tail separately. Drop the builder to cancel.
  `finish` retains measured samples only, including a one-point tap.
  `Stroke::hit_test` tests the centerline between points with a world-space
  radius supplied by the brush or eraser.

The current API holds strokes in memory. An iPad client still needs native
input handling, a bridge to Rust and a brush renderer. Decide how to save,
share and undo strokes before exposing the pen tool. Existing board files,
Markdown notes and drawing previews keep their formats.

## Verification

Run the following checks serially through `scripts/iterate.sh --coordinator`.

- `canvas` passed the dependency check and 34 isolated checks. These include
  18 existing unit tests, seven [public API flows](../../crates/obim-canvas/tests/flows.rs),
  two [gesture tests](../../crates/obim-canvas/tests/interaction.rs), five
  pen tests and two runnable examples.
- `drivers`, `check-app`, `test canvas`, `ui-lib` and `lint` passed. The driver
  fixtures reject Apple framework dependencies and check that canvas
  source or manifest changes invalidate the signed build receipt.
- `verify` passed 1,490 workspace tests. The two existing Quick Open timing
  benchmarks were ignored.
- `ui all` passed all nine virtual checks. The [board check](../../src/standalone/canvas/check.rs)
  covers text editing, undo, source fidelity, file previews, saving, dragging
  10,000 selected cards, and removing one card and its two connections
  from a board with 9,900 wires. The wide, compact, text editing and
  Excalidraw captures were inspected.
- `package --final` ran once on the integrated Mac app. The command-line
  check and both Apple helper self-tests passed. The installed bundle in
  `dist` passed strict ad hoc signature and property list checks, and its
  arm64 executable UUID matched the release binary.

Pen input was simulated on macOS. An iPad build, physical Apple Pencil
latency, pressure calibration and palm rejection remain unverified.
