#!/bin/sh
# Called only by the coordinator's final iteration. Never open a window.
set -eu
cd "$(dirname "$0")/.."
scripts/build-guard.sh --package

app="dist/Obim Editor.app"
mkdir -p dist
stage="$(mktemp -d dist/.obim-package.XXXXXXXX)"
cleanup() {
    # Restore the previous app if publication was interrupted between moves.
    if [ -e "$stage/previous.app" ] && [ ! -e "$app" ]; then
        mv "$stage/previous.app" "$app" || return 1
    fi
    rm -rf "$stage"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP

# A receipt inside the signed app survives cache cleanup. Include embedded
# resources, helper sources and toolchain inputs, independent of file mtimes.
developer="${DEVELOPER_DIR:-$(xcode-select -p)}"
snapshot() {
    find src crates/obim-core/src crates/obim-core/Cargo.toml \
        crates/obim-workspace/src crates/obim-workspace/Cargo.toml \
        crates/obim-tasks/src crates/obim-tasks/Cargo.toml \
        crates/obim-calendar/src crates/obim-calendar/Cargo.toml \
        crates/obim-canvas/src crates/obim-canvas/Cargo.toml \
        crates/obim-pdf/src crates/obim-pdf/Cargo.toml \
        crates/obim-search/src crates/obim-search/Cargo.toml \
        packaging licenses Cargo.toml Cargo.lock LICENSE LICENSE-APACHE NOTICE \
        .cargo/config.toml scripts/build-calendar.sh scripts/build-reminders.sh \
        scripts/package-macos.sh -type f -print0 > "$stage/paths"
    xargs -0 shasum -a 256 < "$stage/paths" > "$stage/hashes"
    LC_ALL=C sort "$stage/hashes" > "$stage/inputs"
    {
        uname -m
        "${RUSTC:-rustc}" -Vv
        xcrun --show-sdk-version
        printf '%s\n' "$developer" "${RUSTFLAGS:-}" "${CARGO_ENCODED_RUSTFLAGS:-}" \
            "${MACOSX_DEPLOYMENT_TARGET:-}" "${SDKROOT:-}"
    } >> "$stage/inputs"
    shasum -a 256 < "$stage/inputs" > "$1"
}

snapshot "$stage/before"
receipt=Contents/Resources/ObimBuildInputs.sha256
if cmp -s "$stage/before" "$app/$receipt" &&
    [ -x "$app/Contents/MacOS/obim-editor" ] &&
    [ -x "$app/Contents/MacOS/apple-calendar" ] &&
    [ -x "$app/Contents/MacOS/apple-reminders" ] &&
    codesign --verify --deep --strict "$app"; then
    echo "Signed app already matches these inputs. Skipping package."
    exit 0
fi

# Keep Cargo's environment identical to check, test and preview. The
# Objective-C bridge tracks even a change from unset to the Xcode default.
cargo build --jobs 1 --locked --release --features markdown-editor --bin obim-editor
export DEVELOPER_DIR="$developer"
# Swift records absolute paths in precompiled modules. A relocated target
# can reuse Cargo artifacts, but needs a fresh Swift module directory.
target="$(cd "${CARGO_TARGET_DIR:-target}" && pwd -P)"
location="$(printf '%s' "$target" | shasum -a 256 | cut -d ' ' -f 1)"
swift_cache="$target/swift-modules/$location"
candidate="$stage/Obim Editor.app"
bundle="$candidate/Contents"
resources="$bundle/Resources"
mkdir -p "$bundle/MacOS" "$resources/licenses"
install -m 755 "$target/release/obim-editor" "$bundle/MacOS/obim-editor"
scripts/build-calendar.sh "$bundle/MacOS/apple-calendar" "$swift_cache/calendar"
cp packaging/Info.plist "$bundle/"
cp packaging/Obim.icns LICENSE LICENSE-APACHE NOTICE "$resources/"
cp licenses/* "$resources/licenses/"
scripts/build-reminders.sh "$bundle/MacOS/apple-reminders" "$swift_cache/reminders"
cp "$stage/before" "$candidate/$receipt"
plutil -lint "$bundle/Info.plist"
codesign --force --sign - --timestamp=none "$candidate"
codesign --verify --deep --strict --verbose=2 "$candidate"
"$bundle/MacOS/obim-editor" --help
"$bundle/MacOS/apple-calendar" --self-test
"$bundle/MacOS/apple-reminders" --self-test

snapshot "$stage/after"
if ! cmp -s "$stage/before" "$stage/after"; then
    echo "Package inputs changed during the build. Keeping the previous app." >&2
    exit 1
fi
if [ -e "$app" ]; then mv "$app" "$stage/previous.app"; fi
mv "$candidate" "$app"
du -sh "$app"
