# Canvas

To start a new board, choose **File → New Canvas**, hover over **+** above Files, or right-click a folder and select **New canvas**.

![A coastal illustration and a tide chart connected to field observations and a checklist](images/canvas.png)

To compare two papers, drag both PDFs from Files onto the board. Write your claim and [checked PDF quotations](editor.md#write-from-a-passage) in a Markdown note. Drag the note onto the board and connect it to both papers. Label the connections with the disagreement or missing evidence. Open the note to follow each passage. The PDF reader finds citations in Markdown notes. It does not scan text stored only in Canvas cards.

## Working on a board

| To | Use |
| --- | --- |
| Move around | Drag empty space, scroll in either direction, drag with the middle button, or hold Space and drag over a card. **H** toggles the hand tool. |
| Zoom | Pinch or hold **⌘** or **Control** while scrolling. The point under the pointer stays in place. **+**, **−** and **0** adjust or reset the scale. |
| Find your way back | **⇧1** fits the board. **⇧2** fits the selection. **F** fits the selection when there is one, otherwise the whole board. |
| Add text | Double-click the background or press **T**. The editor supports multiline Markdown. **⌘Return**, Escape or a click outside finishes editing. |
| Add a web link | Press **L** or paste a web address. **E** edits the address. Double-clicking a valid web link opens it in your browser. |
| Add files | Drag from Files or Finder, paste, or use the file button. Files from outside the workspace are copied to its root with a unique name. |
| Select | Click a card. Shift-click to toggle a card or Shift-drag from empty space to extend the selection. Tab and Shift-Tab step through cards. **⌘A** selects all cards. |
| Move or resize | Drag the card body to move it. Hold near an edge to pan beyond the current view. Shift during movement constrains the axis. Drag a square corner to resize and hold Shift to preserve proportions. Arrow keys move selected cards by one unit, or ten with Shift. |
| Group | Press **G** to surround selected cards or create a blank group. Drag a group's title or border to carry cards fully inside its bounds. |
| Connect | Drag a round side handle from a selected card to another card. Double-click the line to label it. Select the line and drag either end to reconnect it. The toolbar changes arrowheads and color. |
| Open or edit | Double-click or press Return. Text and labels edit on the board. Files open in a tab. **E** edits a label or URL without navigating. |
| Arrange and duplicate | Right-click a card for **Arrange**. **⌘D** duplicates the selection. Option-drag positions a copy. Copy and paste also carry connections inside the selection. |
| Find | **⌘F** searches text, file paths, URLs, group names and connection labels. Use Return and Shift-Return to step through matches. Escape closes Find. |
| Undo or remove | Escape cancels a drag. Delete removes a selection and its attached lines. Source files stay on disk. **⌘Z** and **⇧⌘Z** undo and redo. |
| View the file | Choose **… → Edit JSON source**. Click **Show canvas** to return. A malformed board offers source editing and retains the original text. |
| See controls | Press **?** or use **… → Canvas controls**. |

## Storage and compatibility

Boards use [JSON Canvas 1.0](https://jsoncanvas.org/spec/1.0/). The file stores text, file, link and group nodes, their positions, sizes and stacking order, and labeled edges with endpoint sides and arrowheads. Color presets and six-digit hex colors display on the board. Missing optional arrays are created as needed. Empty files can start a board. Unrecognized node types display as placeholders. Unresolved edges and third-party fields are retained.

Paths are relative to the workspace root. When a board is opened on its own, its parent folder is the root. Open the whole vault for boards in subfolders that reference files elsewhere in the vault. Hidden entries, traversal and symlinks are excluded. Explorer moves repair matching file and background paths. Markdown previews use available open drafts and understand heading and block subpaths. Images use a static thumbnail. Web links are displayed without fetching remote pages.

The local Excalidraw reader accepts scene JSON and Obsidian Markdown drawings with `json` or `compressed-json` fences. It draws common shapes, lines, arrows, freehand strokes and text from the scene. The preview approximates typography, stroke and fill styles. Embedded media and unsupported elements can be omitted. Move, resize, connect and open the file card here. Use Excalidraw to edit the drawing itself.

The host's editable text limit is 10 MiB. Larger files use a read-only text preview. Drawing input and expanded scenes are limited to 8 MiB, 10,000 elements and 100,000 points. Very distant zoom levels show simplified cards. Each pane remembers its own center and zoom when you navigate back, reopen a closed tab or restart the editor. Navigation and selection leave the board file unchanged.

## How it works

The [shared canvas library](features/shared-canvas.md) projects the editor’s document into cards and connections. Each [Mac pane](../src/standalone/canvas/mod.rs) keeps its own camera, selection and temporary gesture. Each release commits one [revision-checked batch](../crates/obim-canvas/src/plan.rs). Keystrokes in a field share one undo group. Changes arriving from another view invalidate stale geometry.

The [reader](../crates/obim-canvas/src/model.rs) tracks UTF-8 ranges in the original JSON. [Edits](../crates/obim-canvas/src/edits.rs) change affected fields, retain opaque extension data and remap byte ranges. Existing value edits decode only the changed rows. A [spatial index](../crates/obim-canvas/src/geometry.rs) filters cards and curves before hit testing and painting. Moving a card refits its leaf and ancestors and updates the incident connections.

The [drawing surface](../src/standalone/canvas/paint.rs) uses one clipped GPUI canvas with a world-aligned grid. Only the active control needs a native editor. [Preview loading](../src/standalone/canvas/assets.rs) runs off the UI thread, with up to three jobs, a 96-entry cache and a 64 MiB image budget. Closing or parking the board releases its textures.

The library also supports [in-memory pen samples](features/shared-canvas.md#pen-input-on-a-future-ipad). The current app has no freehand tool. Existing files keep their formats.

## Verification

Run the coordinator commands in sequence from the native editor checkout with its warm target directory.

```sh
scripts/iterate.sh --coordinator canvas
scripts/iterate.sh --coordinator test canvas
scripts/iterate.sh --coordinator ui canvas /tmp/obim-canvas
```

The [virtual interaction check](../src/standalone/canvas/check.rs) uses a private workspace and GPUI pasteboard. Its timings include event dispatch and drawing in a development build. They measure a repeatable workload and do not predict display frame rate.
