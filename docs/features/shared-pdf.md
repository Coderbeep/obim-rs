# Shared PDF reader and annotations

Completed · 2026-12-28 · Related [reader guide](../editor.md#reading-pdfs),
[editing core](shared-core.md) and [canvas](shared-canvas.md)

## Purpose and scope

Make Obim’s PDF reading and annotation rules reusable from another host.
Keep existing page links, quotations, saved views, highlights and comments
compatible while the Mac reader adopts the library. A future iPad host
will need to place selections and pen input consistently on cropped,
rotated and zoomed pages. This step does not introduce a new renderer,
a freehand annotation format or an iPad app.

## Invariants and ownership

- The PDF bytes are authoritative. A PDF never becomes an editable
  Markdown buffer. The host owns authorized file access, password prompts,
  native documents, rendering, text extraction sessions and their lifetimes.
- The library owns layout, page coordinates, search, text mapping, passage
  verification, highlight identities and incremental PDF updates. Keep
  native search offsets separate from saved text item and UTF-16 offsets.
- A quotation belongs to a document edition, page, text layer and range.
  An ordinary highlight change preserves valid quote links. Unverifiable
  text, ambiguous targets and invalid geometry must fail safely.
- Reading a PDF never saves it. Editing must retain existing restrictions
  on protected, signed, malformed or locked content. The host checks the
  rendered candidate and original file identity before replacing bytes.
  The original remains intact on failure.

## Acceptance

- [x] The library builds without Apple or UI frameworks and is exercised
  through a headless client.
- [x] Layout and persisted positions, UTF-16 search results, selection
  geometry and quotes remain compatible. Page coordinates round-trip at
  every quarter turn and across changes of zoom.
- [x] Highlight creation, edits and comments preserve unrelated content,
  stable links and the existing safety checks. Stale input is rejected.
- [x] The Mac reader uses the shared implementation. Workspace, virtual PDF
  interactions, release packaging and signing checks pass.

## D-001 · A host supplies the native document · 2026-12-28 · Active

The current reader uses PDFKit, Core Graphics and a serial JavaScriptCore
session for PDF.js text. Keep these objects on the Mac worker. Share
bounded page data and decisions so another host can reuse them without
constructing a window or adopting the same rendering engine.

## D-002 · Page space survives changes of view · 2026-12-28 · Active

Keep PDF user space, normalized top-left page coordinates and viewport
points distinct. Use the actual crop and rotation transform in both
directions. Future drawing input can map points through this transform
without tying saved geometry to pixel density, scroll or zoom.

## D-003 · Keep quotation checks tied to a snapshot · 2026-12-28 · Active

Use an immutable backend per open PDF. Each decoded page belongs to that
open document and page number. Reopen after saving and resolve the saved
reference again. A cached page from another open book cannot supply a
quotation for this one. Saved references retain the existing edition
and text checks, independent of the lifetime of the in-memory cache.

## D-004 · A backlink is independent of the sidebar · 2026-12-28 · Active

Use the visible page's unique highlight match when grouping note targets.
The list of stored marks loads only when Highlights opens. Requiring a
sidebar row removed the draft backlink from the picker immediately after a
save. A capture comparison exposed this case. It now has a headless test
and [Mac picker assertions](../../src/standalone/pdf/reader/check/markup.rs)
after creating the highlight and saving its comment. If note discovery
changes, test both open and closed panels.

## Using the library

The [runnable example](../../crates/obim-pdf/src/lib.rs) needs only a page
size and crop transform. For a complete reader, the
[in-memory backend](../../crates/obim-pdf/tests/reader/main.rs) shows the
same interface used by the [Mac worker](../../src/standalone/pdf/engine.rs).

1. Open a single immutable snapshot. Implement
   [`Backend`](../../crates/obim-pdf/src/document.rs) with its bytes, page
   count, copy and comment permissions, protection state, transforms and
   lazy text extraction. Create a fresh `Document` for each replacement.
   Keep the native handle on its owning thread. The Rust object borrows
   bytes from its backend and needs no additional copy of the whole PDF.
2. Use `Document::sizes` to measure the opening page and the first 32 pages.
   Replace estimates when later pages render. Use
   [`Layout`](../../crates/obim-pdf/src/layout.rs) for spreads, scrolling,
   hit testing and passage navigation. All Rust page indexes start at zero.
   Convert to one-based page numbers at the Markdown or user interface boundary.
3. For Find, pass the native page string to
   [`Query::ranges`](../../crates/obim-pdf/src/search.rs) and ask the same
   native service to select the returned UTF-16 ranges. A single result can
   have multiple pieces when it crosses a hyphenated line break.
4. For portable links, return [text items](../../crates/obim-pdf/src/text.rs)
   in extraction order. Each carries its text, end-of-line flag and glyphs
   with half-open UTF-16 ranges and four PDF-space corners. A host can
   supply typed items or decode the existing PDF.js bridge output. Matching
   the original item boundaries is essential for cross-device links.
   Native Find offsets cannot replace those item coordinates.
5. Use [`Prepared::new`](../../crates/obim-pdf/src/quote.rs) to compare a
   native selection with a mapped passage and produce quoted Markdown.
   Store the returned focus using
   [`PdfReference`](../../crates/obim-core/src/markdown/pdf.rs). Resolve
   it again when opening a link. A quote must still match its edition,
   page, text layer and range. Plain selection links have no edition check.
6. Keep note discovery, filenames, draft labels and asynchronous job
   cancellation in the host. Pass targets to
   [citation grouping and measurement](../../crates/obim-pdf/src/citations.rs).
   The overlay has a separate budget from the list of notes. Only a
   unique matching set of corners can associate a selection with a mark.
   Different sloping highlights can occupy the same bounding rectangle.

### Saving a highlight

Use an [`Edit`](../../crates/obim-pdf/src/annotations/edit.rs) with raw PDF
quads and a palette index for a new mark. For a comment-only change, provide
the existing identity and new comment. A direct dictionary has only a local
slot until edited. An indirect object's number and generation identify it in
a portable link.

Call `Document::prepare_edit` with a host-supplied UTC time. It validates
the PDF, produces an incremental revision and reopens the bytes to verify
the annotation. The original bytes remain a prefix of the result, so clearing
a comment cannot redact its history. Before writing, the host must reopen and
render the candidate, verify page count, size and highlight identity, and
recheck the source file against the original snapshot. The
[Mac file adapter](../../src/standalone/pdf/mod.rs) applies these checks with
the worker and publishes through the workspace's guarded replacement path.
Discard the candidate if a check fails.

### A future iPad host

Use the actual transform for the displayed crop. Call `Layout::hit` with
strict hit testing to reject a pencil-down event in a gap. Feed the page's
normalized coordinates to
[`Projection::pdf_point`](../../crates/obim-pdf/src/geometry.rs).
For replay, map the PDF point through `Projection::view_point` and
`Layout::viewport_point` using the current layout. The [rotation tests](../../crates/obim-pdf/tests/layout.rs)
exercise the round trip in two-page spreads at several zoom levels.

This is a coordinate contract. The iPad host still needs touch and Pencil
events, rendering, file access and a choice of how to persist ink. Keep
predicted points temporary, as in the
[canvas capture workflow](shared-canvas.md). A text highlight does not
represent a freehand stroke.

## Verification

Run the following checks with `scripts/iterate.sh --coordinator` from the
[development guide](../../README.md#lower-load-development-on-macos).

- `drivers` exercised the portable dependency guard and verified that changes
  to the library source or manifest invalidate the signed app receipt.
- `pdf` passed 30 tests and the documentation example without GPUI or PDFKit.
  The suite includes [in-memory PDF revisions](../../crates/obim-pdf/tests/reader/annotations.rs)
  and [citation matching](../../crates/obim-pdf/tests/reader/citations.rs).
- `test pdf` passed all 102 matching Mac tests. They cover PDFKit selection
  and rendering, PDF.js extraction, protected files, file conflicts,
  restored comments, long documents and links after a cold open.
- `check-app` passed with the feature set used to package Obim.
- `ui-lib` checked the headless workspace and passed all 12 standalone UI tests.
- `lint` passed for all targets and features with warnings denied.
- `ui all` passed all nine virtual checks, including a 144-page reader,
  offscreen citations, closed-panel backlinks, protected PDFs and
  replacement and recovery while watching files. Compared with the build
  before extraction, 60 of 63 PDF captures were byte-identical. The other
  three differed only in temporary folder labels and the template clock.
- `verify` passed 1,508 tests across seven packages, including the closed-panel
  regression. Two existing Quick Open timing benchmarks were ignored.
- `package --final` produced the local arm64 app. The packaging guard
  stopped the first invocation before building. The approved retry
  completed, including the Calendar and Reminders self-tests. Strict
  signature verification and property list validation passed in place.
  The ad-hoc signed executable and release binary have the same build UUID.

Checks ran on macOS with generated PDFs and simulated input. The projection
tests cover point placement. An iPad build, physical Pencil input, ink
persistence and interoperability with another text extractor remain untested.
