# Obim Editor

Obim is a native Markdown editor for macOS, built with Rust and GPUI. Open a folder to write notes, read PDFs and plan tasks. Notes and tasks live in Markdown files, and boards use JSON Canvas.

![A selected passage in a PDF alongside a Markdown reading note that cites it](docs/images/reading.png)

## Build and run

Use an Apple Silicon Mac with a recent stable Rust toolchain, Git and either Xcode or the macOS Command Line Tools. The first build downloads the dependencies pinned in `Cargo.lock`, including GPUI. Metal shaders compile at runtime.

Run these commands from the repository root to build the app and open a blank note.

```sh
scripts/iterate.sh package --final
"dist/Obim Editor.app/Contents/MacOS/obim-editor" --empty
```

The build produces `dist/Obim Editor.app` with an ad hoc signature and the Calendar and Reminders helpers. Launch it from Finder or pass a file or directory to the executable.

Press **⇧⌘O** to open a folder, **⌘P** to find a file and **⇧⌘P** to find a command. **⌘/** shows the keyboard shortcuts. [Autosave](docs/editor.md#autosave) is on by default for existing editable files in the workspace.

## Guides

| Guide | Topics |
| --- | --- |
| [Editor and workspace](docs/editor.md) | Markdown, search, daily notes, backlinks, templates, split views and draft recovery |
| [PDF reader](docs/editor.md#reading-pdfs) | Imports, highlights, comments, reading notes and citations |
| [Tasks and Calendar](docs/tasks.md) | Projects, dependencies, reminders and two-way sync |
| [Canvas](docs/canvas.md) | Cards, connectors, gestures and file compatibility |
| [Context menus](docs/menus.md) | Commands and keyboard navigation by view |
| [Obim MCP](docs/mcp.md) | Optional agent access, workspace permissions and client setup |

## Lower-load development on macOS

Run [the iteration helper](scripts/iterate.sh) from one checkout. It reuses the Cargo target directory, runs a single build job and serializes tests. For agent-assisted changes, follow [AGENTS.md](AGENTS.md) and put `--coordinator` immediately after the script name. The commands below are for an ordinary terminal.

```sh
scripts/iterate.sh check-app
scripts/iterate.sh suite input oracle
scripts/iterate.sh test research_saved_quote_links_survive
scripts/iterate.sh ui editor
```

| Command | What it checks |
| --- | --- |
| `check-app` / `check` | The packaged app's feature set or all development features |
| `test FILTER` / `lib FILTER` / `suite NAME FILTER` | Matching tests in the app, library or named integration suite |
| `ui-lib` / `ui catalog` | The standalone UI feature and the [component catalog](docs/ui.md) |
| `ui VIEW` | A virtual window for `editor`, `explorer`, `explorer-watch`, `inspector`, `details`, `tasks`, `pdf` or `canvas`. Use `all` for every view and the catalog. |
| `drivers` | Build and packaging scripts with temporary test tools |
| `lint` / `verify` | Clippy or the complete Rust test suite |

For a quick manual check, run `scripts/iterate.sh preview` once and launch `target/preview/obim-editor --empty`. The preview uses the normal editor settings and omits the packaged Apple helpers. Virtual checks can save screenshots to a directory, for example `scripts/iterate.sh ui canvas artifacts/canvas`.

The [editing core](src/lib.rs) uses Ropey snapshots, byte-range transactions and [per-view undo history](src/session/views.rs). Run `cargo test --locked` in an ordinary terminal for the headless tests. The [Markdown layer](src/markdown/mod.rs) plans edits, the [GPUI surface](src/surface/rich/mod.rs) handles layout and input, and the [standalone app](src/standalone.rs) manages files and workspaces. [Reference scripts](scripts/reference) capture comparison data for the [regression data](tests/data).

## License

The project's original code is available under the [MIT license](LICENSE). Parts of the native input code are adapted from GPUI under [Apache 2.0](LICENSE-APACHE). See [NOTICE](NOTICE) and [third-party licenses](licenses) for attributions.
