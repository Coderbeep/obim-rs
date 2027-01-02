<h1 align="center">
  <img src="docs/images/obim.png" width="88" height="88" alt=""><br>
  Obim Editor
</h1>

<p align="center">
  <strong>A native Markdown editor for macOS.</strong><br>
  Write notes, cite PDF passages and track tasks in plain text.
</p>

<p align="center">
  <a href="#build-and-run"><img src="docs/images/mac.svg" alt="Apple Silicon"></a>
  <a href="#development"><img src="docs/images/rust.svg" alt="Rust and GPUI"></a>
  <a href="LICENSE"><img src="docs/images/license.svg" alt="MIT license"></a>
</p>

<p align="center">
  <a href="#build-and-run"><strong>Get started</strong></a> &nbsp;·&nbsp;
  <a href="docs/editor.md">User guide</a> &nbsp;·&nbsp;
  <a href="docs/editor.md#everyday-controls">Shortcuts</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/editor-dark.png">
  <img src="docs/images/editor.png" alt="Obim Editor showing a field journal with a coastal illustration, linked observations and a checklist beside the workspace files">
</picture>

Open a folder on your Mac and start writing. Obim edits your Markdown files in place and stores tasks as Markdown notes. Reading notes live beside their PDFs, and visual boards use [JSON Canvas](docs/canvas.md#storage-and-compatibility).

## Build and run

Build Obim from source on an **Apple Silicon Mac** with Git, a recent stable Rust toolchain and Xcode or the macOS Command Line Tools.

```sh
git clone https://github.com/Coderbeep/obim-rs.git
cd obim-rs
make build
open "dist/Obim Editor.app"
```

The first build downloads the dependencies pinned in `Cargo.lock`, bundles the Apple Calendar and Reminders helpers, and signs the app locally with an ad hoc signature. You can move **Obim Editor.app** from `dist` to Applications.

Run `make` to list shortcuts or `make run` to build and open the app. Quit Obim before running `make uninstall`. It moves recognized copies of **Obim Editor.app** and the older **Obim Native.app** launcher in `/Applications` and `~/Applications` to Trash. `make clean` moves only the app in `dist` to Trash. Both keep your notes, settings and Cargo cache.

On first launch, try the welcome note or press <kbd>⇧⌘O</kbd> to open a folder. Use <kbd>⌘P</kbd> to find a file, <kbd>⇧⌘P</kbd> to search commands and <kbd>⌘/</kbd> to see shortcuts. [Autosave](docs/editor.md#autosave) is on by default for existing editable files in your workspace.

## Write with your sources open

Select a passage in a workspace PDF and press <kbd>⌃⌘N</kbd> to preview a [reading note](docs/editor.md#write-from-a-passage). Press Return to save the quote and its citation beside the paper. To quote the passage in an existing draft, press <kbd>⇧⌘C</kbd> and paste it into the draft.

![A field report and its Markdown reading note side by side, with a highlighted passage and a link back to the source](docs/images/reading.png)

Click a citation to return to the selected words. For quotes copied this way, Obim checks the PDF edition, page text and selection. If it can’t verify the passage, it leaves your reading position unchanged.

## Notes, tasks and canvases

### [Write and connect notes](docs/editor.md#reading-and-editing-markdown)

Edit tables, equations and Mermaid diagrams in place. Switch to Markdown source with <kbd>⌃⌘/</kbd>. When a paragraph grows into a topic of its own, [extract it into a new note](docs/editor.md#extract-a-linked-note). Obim links the two notes in both directions.

<details>
<summary>See backlinks in the note inspector</summary>

![The note inspector showing references to the field journal with the surrounding text from each source](docs/images/backlinks.png)

</details>

### [Plan work on the Task Board](docs/tasks.md)

Select text and press <kbd>⌃⌘T</kbd> to create a task. Include the selection and a link to the source note if you need the context later. Open the board with <kbd>⌥⌘T</kbd> to track progress, see blockers and review deadlines.

<details>
<summary>See the Task Board</summary>

![A survey project with tasks grouped by stage, due dates, priorities and subtasks](docs/images/tasks.png)

</details>

### [Arrange ideas on a canvas](docs/canvas.md)

Drag notes, images and PDFs onto a board. Label the connections between cards. Open a note card to edit the original, then return to the board to see the updated preview.

<details>
<summary>See a project canvas</summary>

![A canvas connecting a coastal illustration and a tide chart to field observations and a plan for the next survey](docs/images/canvas.png)

</details>

## Guides

| Guide | Topics |
| --- | --- |
| [Writing](docs/editor.md) | [Daily notes](docs/editor.md#daily-notes) · [Templates](docs/editor.md#knap-templates) · [Links and images](docs/editor.md#links-and-images) · [Draft recovery](docs/editor.md#draft-recovery) |
| [Research](docs/editor.md#reading-pdfs) | [Import a paper](docs/editor.md#import-a-paper) · [Highlights](docs/editor.md#passages-and-highlights) · [Companion notes](docs/editor.md#companion-notes) |
| [Planning](docs/tasks.md) | [Task dependencies](docs/tasks.md#link-tasks) · [Calendar](docs/tasks.md#task-calendar) · [Apple Reminders](docs/tasks.md#apple-reminders) |
| Reference | [Context menus](docs/menus.md) · [Canvas controls](docs/canvas.md#working-on-a-board) · [Optional MCP access](docs/mcp.md) |

## Development

Seven Rust libraries build independently of GPUI and macOS.

- [`obim-core`](crates/obim-core/src/lib.rs) owns document snapshots, selections, [per-view undo history](crates/obim-core/src/session/views.rs), [Markdown commands](crates/obim-core/src/markdown/mod.rs) and text reconciliation. See [editing core responsibilities and tests](docs/features/shared-core.md).
- [`obim-workspace`](crates/obim-workspace/src/lib.rs) uses the core to resolve and repair links, plan passage extraction, track bookmarks, stage attachments and reconcile external file changes. Its [workspace guide](docs/features/shared-workspace.md) explains what a host must supply.
- [`obim-tasks`](crates/obim-tasks/src/lib.rs) uses the core to read and edit task notes, overlay drafts, resolve dependencies, plan project changes and build board, agenda and calendar results. The [task library guide](docs/features/shared-tasks.md) covers the host's responsibilities and a runnable example.
- [`obim-calendar`](crates/obim-calendar/src/lib.rs) turns provider events into an agenda and plans changes to individual occurrences. The [provider guide](docs/features/shared-calendar.md) covers read-only feeds, time zones, revisions and recovery. The [Mac adapter](src/standalone/calendar/apple.rs) connects to Apple Calendar.
- [`obim-canvas`](crates/obim-canvas/src/lib.rs) reads and edits JSON Canvas boards, indexes cards and connections, prepares drawing previews and captures stylus samples. The [canvas guide](docs/features/shared-canvas.md) covers the editor session, host responsibilities and future pen input.
- [`obim-pdf`](crates/obim-pdf/src/lib.rs) lays out PDF pages, maps text selections, checks quotations, groups citations and stages highlight and comment revisions. The [PDF library guide](docs/features/shared-pdf.md) covers the host interface, page transforms and safe saves.
- [`obim-search`](crates/obim-search/src/lib.rs) ranks filenames, verifies content, filters notes by property or date and finds backlinks and PDF citations. The [search guide](docs/features/shared-search.md) explains how a host supplies files, live drafts and cancellation.

The [native editor](src/lib.rs) re-exports the editing types. Its [GPUI surface](src/surface/rich/mod.rs) handles layout and native events. The [macOS app](src/standalone.rs) opens and watches files, checks their identity, applies writes and integrates with system services.

```sh
scripts/iterate.sh core
scripts/iterate.sh workspace
scripts/iterate.sh tasks
scripts/iterate.sh calendar
scripts/iterate.sh canvas
scripts/iterate.sh pdf
scripts/iterate.sh search
scripts/iterate.sh check-app
scripts/iterate.sh lint
scripts/iterate.sh verify
```

<details>
<summary>Focused tests, virtual UI checks and local previews</summary>

### Lower-load development on macOS

Run [the iteration helper](scripts/iterate.sh) from one checkout. It reuses the Cargo target directory, runs a single build job and serializes tests. For agent-assisted changes, follow [AGENTS.md](AGENTS.md) and put `--coordinator` immediately after the script name.

| Command after `scripts/iterate.sh` | What it checks |
| --- | --- |
| `core` | Only `obim-core`, first with no optional features and then with all of them |
| `workspace` | Only `obim-workspace`, including a check for desktop dependencies |
| `tasks` | Only `obim-tasks`, including a check for desktop dependencies and an example that runs without a window |
| `calendar` | Only `obim-calendar`, including a check for desktop dependencies, simulated providers and civil time tests |
| `canvas` | Only `obim-canvas`, including a check for desktop dependencies, document edits, spatial queries and stylus input |
| `pdf` | Only `obim-pdf`, including a check for desktop dependencies, headless reading, citation matching and annotation edits |
| `search` | Only `obim-search`, including the desktop dependency check and searches against an in-memory workspace |
| `check-app` / `check` | The packaged app's feature set or all development features |
| `test FILTER` / `lib FILTER` / `suite NAME FILTER` | Matching tests in the app, workspace libraries or named integration suite |
| `ui-lib` / `ui catalog` | The standalone UI feature and the [component catalog](docs/ui.md) |
| `ui VIEW` | A virtual window for `editor`, `explorer`, `explorer-watch`, `inspector`, `details`, `tasks`, `pdf` or `canvas`. Use `all` for every view and the catalog. |
| `drivers` | Build and packaging scripts with temporary test tools |
| `lint` / `verify` | Clippy or the complete Rust test suite |

```sh
scripts/iterate.sh suite input oracle
scripts/iterate.sh test research_saved_quote_links_survive
scripts/iterate.sh ui canvas artifacts/canvas
```

For a manual check, run `scripts/iterate.sh preview` once and launch `target/preview/obim-editor --empty`. The preview uses the normal editor settings and omits the packaged Apple helpers.

Run `cargo test --locked` in an ordinary terminal for headless tests across all eight packages. The [reference scripts](scripts/reference) capture expected results for [core editing](crates/obim-core/tests/data), [task interchange](crates/obim-tasks/tests/data) and [host behavior](tests/data).

</details>

## License

Obim Editor’s original code is available under the [MIT license](LICENSE). Parts of the native input code are adapted from GPUI under [Apache 2.0](LICENSE-APACHE). See [NOTICE](NOTICE) and [third-party licenses](licenses) for attributions.
