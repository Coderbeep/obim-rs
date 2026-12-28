# Default workflow for native editor upgrades

The top-level agent coordinates every upgrade, including work begun in the obim repository. Only the coordinator may run builds, tests, Clippy, virtual UI checks, previews or packaging. Keep one checkout and its warm Cargo target directory for all verification.

## When delegating

Use at most three subagents. Include this instruction in every handoff, even in a separate worktree.

> Edit or review only. Do not start builds, tests, Cargo, Rust or Swift compilers, previews, watchers, packaging or more agents. Leave `target` and `dist` alone. Return the changed files, risks and exact checks the coordinator should run.

Subagents may write tests, run `git diff --check` and use file-local `rustfmt --check`. Never claim the coordinator role or bypass a build guard. If a delegated task asks for validation, report the suggested checks to the coordinator.

## Coordinator

1. Collect and integrate all edits. Run one command at a time through [the iteration helper](README.md#lower-load-development-on-macos) with `--coordinator`. Keep the same target directory, toolchain and Xcode selection. Never start parallel builds or clean a working cache to switch tasks.
2. Choose a focused check such as `scripts/iterate.sh --coordinator test reminders::list_picker` or `scripts/iterate.sh --coordinator ui explorer`. Use `scripts/iterate.sh --coordinator drivers` for changes to this workflow. It runs only the shell fixtures. Reuse the executable in `target/preview` for repeated manual checks. Build it with `scripts/iterate.sh --coordinator preview` only when needed.
3. Run broader checks once on the combined changes. Resolve failures before packaging. Integrate the verified changes into local main and confirm it contains the same inputs.
4. For an app upgrade, run `scripts/iterate.sh --coordinator package --final` **once, at the end**. Check or reopen that signed app in place. Skip packaging for documentation, tooling and test-only changes. Never package in a worker checkout or invoke the underlying build scripts directly.
5. Publish every completed Obim change to [Coderbeep/obim-rs](https://github.com/Coderbeep/obim-rs) on GitHub. Give each distinct change a descriptive commit, including documentation and tooling changes. Verify the remote branch and file tree after pushing, and include the GitHub commit links in the handoff. If publication fails, say which changes remain local.

## GitHub history

The original development checkout has a longer history than GitHub. Fetch GitHub `main` and compare file trees before publishing. When histories differ, start from the matching GitHub snapshot and replay only the new commits in order, preserving the repository's GitHub noreply identity. Keep the local development history intact. Never force-push or publish the older archive. If GitHub has new changes, reconcile them and verify the combined result before pushing.
