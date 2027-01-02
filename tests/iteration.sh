#!/bin/sh
# Exercise real drivers with fake tools in a disposable checkout. No Rust,
# Swift, desktop windows, account access or changes to the installed app.
set -eu
cd "$(dirname "$0")/.."
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
mkdir -p "$root/bin" "$root/editor/scripts" "$root/editor/.cargo"
cp scripts/*.sh "$root/editor/scripts/"
cp Makefile "$root/editor/"
cp packaging/Info.plist "$root/Obim.plist"
cp .cargo/config.toml "$root/editor/.cargo/"
cd "$root/editor"
mkdir src packaging licenses
for package in obim-core obim-workspace obim-tasks obim-calendar obim-canvas obim-pdf obim-search; do
    mkdir -p "crates/$package/src"
    touch "crates/$package/Cargo.toml" "crates/$package/src/lib.rs"
done
touch Cargo.toml Cargo.lock LICENSE LICENSE-APACHE NOTICE src/main.rs licenses/example \
    packaging/Info.plist packaging/Calendar.plist packaging/Reminders.plist packaging/Obim.icns
export TMPDIR="$root" PATH="$root/bin:/usr/bin:/bin" CARGO_TARGET_DIR="$root/warm target"
export CODEX_SESSION_ID=lead CODEX_THREAD_ID=lead
unset OBIM_BUILD_ROLE OBIM_BUILD_LOCK OBIM_BUILD_OWNER OBIM_FINAL_PACKAGE DEVELOPER_DIR RUSTC
app="dist/Obim Editor.app"
driver=scripts/iterate.sh

cat > "$root/bin/cargo" <<'STUB'
#!/bin/sh
set -eu
printf '%s|%s|%s|%s|%s\n' "$CARGO_BUILD_JOBS" "$RUST_TEST_THREADS" "$RAYON_NUM_THREADS" \
    "${DEVELOPER_DIR-UNSET}" "$*" >> "$TMPDIR/cargo.log"
printf '%s\n' "${OBIM_UI_CATALOG_OUTPUT:-}" >> "$TMPDIR/catalog.log"
scripts/build-guard.sh rustc --probe
case "$*" in
    *"tree --locked --package obim-core --all-features --prefix none"*)
        printf '%s\n' "${CORE_DEPENDENCY:-ropey v1.6.1}" ;;
    *"tree --locked --package obim-workspace --all-features --prefix none"*)
        printf '%s\n' "${WORKSPACE_DEPENDENCY:-obim-core v0.1.0}" ;;
    *"tree --locked --package obim-tasks --all-features --prefix none"*)
        printf '%s\n' "${TASKS_DEPENDENCY:-obim-core v0.1.0}" ;;
    *"tree --locked --package obim-calendar --all-features --prefix none"*)
        printf '%s\n' "${CALENDAR_DEPENDENCY:-chrono v0.4.45}" ;;
    *"tree --locked --package obim-canvas --all-features --prefix none"*)
        printf '%s\n' "${CANVAS_DEPENDENCY:-obim-core v0.1.0}" ;;
    *"tree --locked --package obim-pdf --all-features --prefix none"*)
        printf '%s\n' "${PDF_DEPENDENCY:-obim-core v0.1.0}" ;;
    *"tree --locked --package obim-search --all-features --prefix none"*)
        printf '%s\n' "${SEARCH_DEPENDENCY:-obim-core v0.1.0}" ;;
    *build*)
        mkdir -p "$CARGO_TARGET_DIR/release"
        cp "$TMPDIR/bin/probe" "$CARGO_TARGET_DIR/release/obim-editor" ;;
esac
STUB
cat > "$root/bin/probe" <<'STUB'
#!/bin/sh
set -eu
printf '%s %s\n' "${0##*/}" "$*" >> "$TMPDIR/probes"
case "${0##*/}" in
    plutil) if [ "$1" = -extract ]; then exec /usr/bin/plutil "$@"; fi ;;
    trash) test "$1" = -v; test "$#" = 2; printf '%s\n' "$2" >> "$TMPDIR/trashed" ;;
    xcode-select) echo /default ;;
    rustc) [ "$1" = --probe ] || echo 'fake rustc' ;;
    xcrun)
        if [ "$1" = --show-sdk-version ]; then echo 1; exit 0; fi
        if [ "$1" = swiftc ]; then
            # Like Swift, reject a precompiled module copied from another path.
            while [ "$1" != -module-cache-path ]; do shift; done
            location="$(cd "$2" && pwd -P)"
            if [ -f "$2/location" ] && [ "$(cat "$2/location")" != "$location" ]; then
                echo "Stale Swift module in $location" >&2
                exit 79
            fi
            printf '%s\n' "$location" > "$2/location"
        fi
        while [ "$1" != -o ]; do shift; done
        cp "$TMPDIR/bin/probe" "$2" ;;
    mv)
        if [ "${FAIL_PUBLISH:-}" = yes ] && [ "$2" = "dist/Obim Editor.app" ] &&
            [ "${1##*/}" = "Obim Editor.app" ]; then exit 77; fi
        exec /bin/mv "$@" ;;
    codesign)
        if [ "${INVALID_INSTALLED_SIGNATURE:-}" = yes ] &&
            [ "$*" = "--verify --deep --strict dist/Obim Editor.app" ]; then exit 78; fi
        if [ "${FAIL_SIGN:-}" = yes ] && [ "$1" = --force ]; then exit 75; fi ;;
    apple-reminders)
        if [ "${EDIT_DURING_BUILD:-}" = yes ]; then echo edit >> src/main.rs; fi
        if [ "${FAIL_SELF_TEST:-}" = yes ]; then exit 76; fi ;;
esac
STUB
chmod +x "$root/bin/cargo" "$root/bin/probe"
for tool in plutil codesign xcode-select xcrun rustc mv trash open; do
    ln -s probe "$root/bin/$tool"
done

reject() {
    message="$1"
    shift
    if "$@" > "$root/out" 2>&1 || ! grep -Fq "$message" "$root/out"; then
        echo "Expected '$message' from $*" >&2
        cat "$root/out" >&2
        exit 1
    fi
}

roles() {
    reject 'top-level agent' "$driver" check
    reject 'Usage:' "$driver" --coordinator package
    reject 'package --final' scripts/package-macos.sh
    reject 'package --final' scripts/build-calendar.sh
    reject 'package --final' scripts/build-reminders.sh
    reject 'active Obim build lock' scripts/build-guard.sh rustc -vV
    reject 'active Obim build lock' env OBIM_FINAL_PACKAGE=1 scripts/package-macos.sh
    reject 'subagents' env OBIM_BUILD_ROLE=worker "$driver" --coordinator check
    (
        export CODEX_THREAD_ID=worker
        for action in core workspace tasks calendar check check-app ui-lib drivers kev-bench kev-install-check preview lint integration verify; do
            reject 'subagents' "$driver" --coordinator "$action"
        done
        reject 'subagents' "$driver" --coordinator test filter
        reject 'subagents' "$driver" --coordinator ui all
        reject 'subagents' "$driver" --coordinator package --final
        reject 'subagents' scripts/package-macos.sh
        reject 'subagents' scripts/build-calendar.sh
        reject 'subagents' scripts/build-reminders.sh
        reject 'subagents' scripts/build-guard.sh rustc -vV
        reject 'subagents' scripts/build-guard.sh "$root/bin/probe" --cached-test
    )
    test ! -f "$root/cargo.log"
    test ! -f "$root/probes"
    test ! -d dist
}

lock() {
    lockfile="$root/obim-native-iterate-$(id -u).lock"
    /usr/bin/shlock -p "$$" -f "$lockfile"
    cp "$lockfile" "$root/owner"
    for action in core workspace tasks calendar check check-app ui-lib kev-bench kev-install-check preview verify; do
        reject 'Obim build lock' "$driver" --coordinator "$action"
    done
    reject 'Obim build lock' "$driver" --coordinator package --final
    cmp "$lockfile" "$root/owner"
    unlink "$lockfile"
    test ! -f "$root/cargo.log"
}

iteration() {
    export CORE_DEPENDENCY='gpui_platform v0.2.2'
    reject 'outside obim-core' "$driver" --coordinator core
    export CORE_DEPENDENCY='objc2-app-kit v0.3.2'
    reject 'outside obim-core' "$driver" --coordinator verify
    unset CORE_DEPENDENCY
    export WORKSPACE_DEPENDENCY='gpui v0.2.2'
    reject 'outside obim-workspace' "$driver" --coordinator workspace
    reject 'outside obim-workspace' "$driver" --coordinator verify
    unset WORKSPACE_DEPENDENCY
    export TASKS_DEPENDENCY='core-foundation v0.10.0'
    reject 'outside obim-tasks' "$driver" --coordinator tasks
    reject 'outside obim-tasks' "$driver" --coordinator verify
    unset TASKS_DEPENDENCY
    "$driver" --coordinator tasks
    grep -Fq -- 'test --locked --release --package obim-tasks --all-features' "$root/cargo.log"
    export CALENDAR_DEPENDENCY='objc2-event-kit v0.3.2'
    reject 'outside obim-calendar' "$driver" --coordinator calendar
    reject 'outside obim-calendar' "$driver" --coordinator verify
    unset CALENDAR_DEPENDENCY
    "$driver" --coordinator calendar
    grep -Fq -- 'test --locked --release --package obim-calendar --all-features' "$root/cargo.log"
    export CANVAS_DEPENDENCY='objc2-pencil-kit v0.3.2'
    reject 'outside obim-canvas' "$driver" --coordinator canvas
    reject 'outside obim-canvas' "$driver" --coordinator verify
    unset CANVAS_DEPENDENCY
    "$driver" --coordinator canvas
    grep -Fq -- 'test --locked --release --package obim-canvas --all-features' "$root/cargo.log"
    export PDF_DEPENDENCY='objc2-pdf-kit v0.3.2'
    reject 'outside obim-pdf' "$driver" --coordinator pdf
    reject 'outside obim-pdf' "$driver" --coordinator verify
    unset PDF_DEPENDENCY
    "$driver" --coordinator pdf
    grep -Fq -- 'test --locked --release --package obim-pdf --all-features' "$root/cargo.log"
    export SEARCH_DEPENDENCY='gpui v0.2.2'
    reject 'outside obim-search' "$driver" --coordinator search
    reject 'outside obim-search' "$driver" --coordinator verify
    unset SEARCH_DEPENDENCY
    "$driver" --coordinator search
    grep -Fq -- 'test --locked --release --package obim-search --all-features' "$root/cargo.log"
    "$driver" --coordinator workspace
    grep -Fq -- 'test --locked --release --package obim-workspace --all-features' "$root/cargo.log"
    "$driver" --coordinator core
    grep -Fq -- 'test --locked --release --package obim-core --no-default-features' "$root/cargo.log"
    grep -Fq -- 'test --locked --release --package obim-core --all-features' "$root/cargo.log"
    "$driver" --coordinator kev-install-check
    grep -Fq -- '--ignored --nocapture standalone::decisions::setup::tests::live_install' "$root/cargo.log"
    "$driver" --coordinator kev-bench
    grep -Fq -- '--ignored --nocapture standalone::decisions::bench::compare_local_kev' "$root/cargo.log"
    "$driver" --coordinator test filter
    "$driver" --coordinator ui editor "$root/visual checks"
    "$driver" --coordinator ui canvas "$root/visual checks"
    grep -Fq -- "--canvas-check $root/visual checks" "$root/cargo.log"
    grep -Fq -- "--bin obim-editor -- --editor-check $root/visual checks" "$root/cargo.log"
    "$driver" --coordinator check-app
    grep -Fq -- 'check --locked --release --features markdown-editor --bin obim-editor' "$root/cargo.log"
    "$driver" --coordinator ui-lib
    grep -Fq -- 'check --locked --release --no-default-features --all-targets' "$root/cargo.log"
    grep -Fq -- 'test --locked --release --no-default-features --features ui --test ui' "$root/cargo.log"
    "$driver" --coordinator ui catalog "$root/UI catalog"
    grep -Fq -- '--no-default-features --features ui-catalog --test ui_catalog -- --nocapture' "$root/cargo.log"
    grep -Fxq "$root/UI catalog" "$root/catalog.log"
    "$driver" --coordinator integration
    grep -Fq -- '--all-features --test * --no-fail-fast' "$root/cargo.log"
    "$driver" --coordinator preview > "$root/preview.log"
    test -x "$CARGO_TARGET_DIR/preview/obim-editor"
    grep -Fq '1|1|1|UNSET|--config profile.release.package.obim-core.opt-level=0 --config profile.release.package.obim-core.incremental=true --config profile.release.package.obim-workspace.opt-level=0 --config profile.release.package.obim-workspace.incremental=true --config profile.release.package.obim-tasks.opt-level=0 --config profile.release.package.obim-tasks.incremental=true --config profile.release.package.obim-calendar.opt-level=0 --config profile.release.package.obim-calendar.incremental=true --config profile.release.package.obim-canvas.opt-level=0 --config profile.release.package.obim-canvas.incremental=true --config profile.release.package.obim-pdf.opt-level=0 --config profile.release.package.obim-pdf.incremental=true --config profile.release.package.obim-search.opt-level=0 --config profile.release.package.obim-search.incremental=true --config profile.release.package.obim-native-editor.opt-level=0 --config profile.release.package.obim-native-editor.incremental=true test' "$root/cargo.log"
    grep -Fq -- '--bin obim-editor -- filter' "$root/cargo.log"
    (unset CODEX_THREAD_ID CODEX_SESSION_ID; "$driver" check)
    test ! -d dist
}

final() {
    : > "$root/cargo.log"
    (unset CODEX_THREAD_ID CODEX_SESSION_ID; make run) > "$root/package.log"
    grep -Fxq "open $app" "$root/probes"
    cp "$app/Contents/Resources/ObimBuildInputs.sha256" "$root/original"
    grep -Fxq '1|1|1|UNSET|build --jobs 1 --locked --release --features markdown-editor --bin obim-editor' "$root/cargo.log"
    grep -Fxq 'apple-calendar --self-test' "$root/probes"
    grep -Fxq 'apple-reminders --self-test' "$root/probes"
    grep -Fxq 'obim-editor --help' "$root/probes"
    touch src/main.rs README.md
    "$driver" --coordinator package --final > "$root/package.log"
    grep -Fq 'Skipping package' "$root/package.log"
    test "$(grep -c '^' "$root/cargo.log")" = 1
    test "$(grep -c '^xcrun swiftc ' "$root/probes")" = 2

    # Carry the warm fixture cache to a new path before the next package.
    mv "$CARGO_TARGET_DIR" "$root/relocated target"
    export CARGO_TARGET_DIR="$root/relocated target"

    # Changes in any workspace package must invalidate the signed receipt.
    for input in crates/obim-core/src/lib.rs crates/obim-core/Cargo.toml \
        crates/obim-workspace/src/lib.rs crates/obim-workspace/Cargo.toml \
        crates/obim-tasks/src/lib.rs crates/obim-tasks/Cargo.toml \
        crates/obim-calendar/src/lib.rs crates/obim-calendar/Cargo.toml \
        crates/obim-canvas/src/lib.rs crates/obim-canvas/Cargo.toml \
        crates/obim-pdf/src/lib.rs crates/obim-pdf/Cargo.toml \
        crates/obim-search/src/lib.rs crates/obim-search/Cargo.toml; do
        echo changed > "$input"
        "$driver" --coordinator package --final > "$root/package.log"
        if cmp -s "$root/original" "$app/Contents/Resources/ObimBuildInputs.sha256"; then exit 1; fi
        cp "$app/Contents/Resources/ObimBuildInputs.sha256" "$root/original"
    done
    echo changed > src/welcome.md
    for failure in FAIL_SIGN FAIL_SELF_TEST EDIT_DURING_BUILD FAIL_PUBLISH; do
        case "$failure" in
            FAIL_SIGN) expected=75 ;;
            FAIL_SELF_TEST) expected=76 ;;
            EDIT_DURING_BUILD) expected=1 ;;
            FAIL_PUBLISH) expected=77 ;;
        esac
        status=0
        env "$failure=yes" "$driver" --coordinator package --final > "$root/package.log" 2>&1 || status=$?
        if [ "$status" -ne "$expected" ]; then
            echo "$failure returned $status instead of $expected" >&2
            cat "$root/package.log" >&2
            exit 1
        fi
        if [ "$failure" = EDIT_DURING_BUILD ]; then grep -Fq 'inputs changed' "$root/package.log"; fi
        cmp "$root/original" "$app/Contents/Resources/ObimBuildInputs.sha256"
        test -x "$app/Contents/MacOS/obim-editor"
    done
    export DEVELOPER_DIR='/alternate developer tools'
    "$driver" --coordinator package --final > "$root/package.log"
    grep -Fq '1|1|1|/alternate developer tools|build --jobs 1' "$root/cargo.log"
    if cmp -s "$root/original" "$app/Contents/Resources/ObimBuildInputs.sha256"; then exit 1; fi
    : > "$root/cargo.log"
    INVALID_INSTALLED_SIGNATURE=yes "$driver" --coordinator package --final > "$root/package.log"
    test "$(grep -c '^' "$root/cargo.log")" = 1
    test "$(ls -A dist)" = 'Obim Editor.app'
}

shortcuts() {
    unset DEVELOPER_DIR
    export HOME="$root/user"
    system="$root/Applications"
    installed="$system/Obim Editor.app"
    launcher="$HOME/Applications/Obim Native.app"
    other="$HOME/Applications/Obim Editor.app"
    mkdir -p "$installed/Contents" "$launcher/Contents" "$other/Contents" "$app"
    cp "$root/Obim.plist" "$installed/Contents/Info.plist"
    sed 's/com.coderbeep.obim.native-editor/local.coderbeep.obim-native.launcher/' "$root/Obim.plist" > "$launcher/Contents/Info.plist"
    sed 's/com.coderbeep.obim.native-editor/example.other/' "$root/Obim.plist" > "$other/Contents/Info.plist"
    make uninstall SYSTEM_APPS="$system" 2> "$root/uninstall.log"
    grep -Fq "Skipping unrecognized app: $other" "$root/uninstall.log"
    printf '%s\n' "$installed" "$launcher" > "$root/expected"
    cmp "$root/expected" "$root/trashed"
    make clean
    echo "$app" >> "$root/expected"
    cmp "$root/expected" "$root/trashed"
}

case "${1:-all}" in
    roles|lock|iteration|final|shortcuts) "$1" ;;
    all) roles; lock; iteration; final; shortcuts ;;
    *) exit 2 ;;
esac
echo "Passed iteration checks (${1:-all})"
