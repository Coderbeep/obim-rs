#!/bin/sh
# A low-load macOS edit loop. Run this from one checkout for the whole team.
set -eu
cd "$(dirname "$0")/.."

usage() {
    echo 'Usage: scripts/iterate.sh [--coordinator] [core | workspace | tasks | calendar | canvas | pdf | search | check | check-app | ui-lib | drivers | kev-bench | kev-install-check | preview | test FILTER | lib FILTER | suite NAME FILTER | integration | lint | verify]'
    echo '       scripts/iterate.sh [--coordinator] ui {catalog|editor|details|explorer|explorer-watch|inspector|pdf|tasks|canvas|all} [OUTPUT_DIR]'
    echo '       scripts/iterate.sh [--coordinator] package --final'
}

role=""
if [ "${1:-}" = --coordinator ]; then
    role="$1"
    shift
fi
case "${1:-check}" in
    -h|--help) usage; exit 0 ;;
    package)
        if [ "$#" -ne 2 ] || [ "$2" != --final ]; then usage >&2; exit 2; fi ;;
    core|workspace|tasks|calendar|canvas|pdf|search|check|check-app|ui-lib|drivers|kev-bench|kev-install-check|preview|integration|lint|verify) if [ "$#" -gt 1 ]; then usage >&2; exit 2; fi ;;
    test|lib)
        if [ "$#" -ne 2 ]; then usage >&2; exit 2; fi
        case "$2" in ''|-*) usage >&2; exit 2 ;; esac ;;
    suite)
        if [ "$#" -ne 3 ]; then usage >&2; exit 2; fi
        case "$2" in ''|*[!a-zA-Z0-9_-]*|-*) usage >&2; exit 2 ;; esac
        case "$3" in ''|-*) usage >&2; exit 2 ;; esac ;;
    ui)
        if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then usage >&2; exit 2; fi
        case "$2" in catalog|editor|details|explorer|explorer-watch|inspector|pdf|tasks|canvas|all) ;; *) usage >&2; exit 2 ;; esac ;;
    *) usage >&2; exit 2 ;;
esac

scripts/build-guard.sh --iteration "$role"

# Cargo serializes just one target directory. Cover separate worktrees and
# the time spent running a test binary or signing a package as well.
lock="${TMPDIR:-/tmp}/obim-native-iterate-$(id -u).lock"
if ! /usr/bin/shlock -p "$$" -f "$lock"; then
    echo "Cannot acquire the Obim build lock. Check for a running iteration." >&2
    exit 1
fi
trap 'unlink "$lock"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP

unset OBIM_FINAL_PACKAGE
export OBIM_BUILD_LOCK="$lock" OBIM_BUILD_OWNER="$$"
export CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1 RAYON_NUM_THREADS=1
background() {
    /usr/sbin/taskpolicy -b /usr/bin/nice -n 15 "$@"
}
# Keep the release dependency cache (especially GPUI), but skip expensive
# optimization and retain incremental state for the workspace packages.
iterate() {
    background cargo \
        --config 'profile.release.package.obim-core.opt-level=0' \
        --config 'profile.release.package.obim-core.incremental=true' \
        --config 'profile.release.package.obim-workspace.opt-level=0' \
        --config 'profile.release.package.obim-workspace.incremental=true' \
        --config 'profile.release.package.obim-tasks.opt-level=0' \
        --config 'profile.release.package.obim-tasks.incremental=true' \
        --config 'profile.release.package.obim-calendar.opt-level=0' \
        --config 'profile.release.package.obim-calendar.incremental=true' \
        --config 'profile.release.package.obim-canvas.opt-level=0' \
        --config 'profile.release.package.obim-canvas.incremental=true' \
        --config 'profile.release.package.obim-pdf.opt-level=0' \
        --config 'profile.release.package.obim-pdf.incremental=true' \
        --config 'profile.release.package.obim-search.opt-level=0' \
        --config 'profile.release.package.obim-search.incremental=true' \
        --config 'profile.release.package.obim-native-editor.opt-level=0' \
        --config 'profile.release.package.obim-native-editor.incremental=true' \
        "$@"
}

check_portable_dependencies() {
    # Check transitive dependencies too, including optional formats and tests.
    tree="$(iterate tree --locked --package "$1" --all-features --prefix none)"
    if printf '%s\n' "$tree" | grep -E '^(obim-native-editor|gpui(_[^ ]+)?|accesskit|objc2(-[^ ]+)?|core-text|core-graphics|core-foundation) '; then
        echo "Keep UI and Apple framework dependencies outside $1." >&2
        exit 1
    fi
}

case "${1:-check}" in
    drivers) background /bin/sh tests/iteration.sh ;;
    core)
        # Select only the shared library, without features from the desktop host.
        check_portable_dependencies obim-core
        iterate test --locked --release --package obim-core --no-default-features
        iterate test --locked --release --package obim-core --all-features ;;
    workspace|tasks|calendar|canvas|pdf|search)
        check_portable_dependencies "obim-$1"
        iterate test --locked --release --package "obim-$1" --all-features ;;
    check) iterate check --locked --release --all-features --bin obim-editor ;;
    # Match the packaged binary's feature set without building a bundle.
    check-app) iterate check --locked --release --features markdown-editor --bin obim-editor ;;
    ui-lib)
        # Keep the headless core usable and prove the public UI works without
        # the Markdown surface, GPUI platform adapter or application binary.
        iterate check --locked --release --no-default-features --all-targets
        iterate test --locked --release --no-default-features --features ui --test ui ;;
    preview)
        # Reuse the virtual-check executable. Keep a stable path when other
        # Cargo profiles replace target/release/obim-editor later.
        iterate build --locked --release --all-features --bin obim-editor
        target="${CARGO_TARGET_DIR:-target}"
        mkdir -p "$target/preview"
        install -m 755 "$target/release/obim-editor" "$target/preview/obim-editor.next"
        mv -f "$target/preview/obim-editor.next" "$target/preview/obim-editor"
        printf 'Preview ready. Run "%s/preview/obim-editor" --demo\n' "$target"
        ;;
    kev-install-check) iterate test --locked --release --all-features --bin obim-editor -- \
        --ignored --nocapture standalone::decisions::setup::tests::live_install ;;
    kev-bench) iterate test --locked --release --all-features --bin obim-editor -- \
        --ignored --nocapture standalone::decisions::bench::compare_local_kev ;;
    test) iterate test --locked --release --all-features --bin obim-editor -- "$2" ;;
    lib) iterate test --locked --release --all-features --lib -- "$2" ;;
    suite) iterate test --locked --release --all-features --test "$2" -- "$3" ;;
    integration) iterate test --locked --release --all-features --test '*' --no-fail-fast ;;
    lint) iterate clippy --locked --release --workspace --all-features --all-targets -- -D warnings ;;
    ui)
        views="$2"
        if [ "$views" = all ]; then
            views="catalog explorer inspector tasks details pdf editor canvas explorer-watch"
        fi
        shift 2
        for view in $views; do
            if [ "$view" = catalog ]; then
                OBIM_UI_CATALOG_OUTPUT="${1:-}" iterate test --locked --release \
                    --no-default-features --features ui-catalog --test ui_catalog -- --nocapture
            else
                iterate run --locked --release --all-features --bin obim-editor -- "--$view-check" "$@"
            fi
        done ;;
    verify)
        for package in obim-core obim-workspace obim-tasks obim-calendar obim-canvas obim-pdf obim-search; do
            check_portable_dependencies "$package"
        done
        iterate test --locked --release --workspace --all-features --all-targets --no-fail-fast ;;
    # Never carry the per-package development overrides into the app.
    package)
        export OBIM_FINAL_PACKAGE=1
        background scripts/package-macos.sh ;;
esac
