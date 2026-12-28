#!/bin/sh
# Compile only. Calendar access is requested by Connect in the running app.
set -eu
cd "$(dirname "$0")/.."
scripts/build-guard.sh --helper
target="${CARGO_TARGET_DIR:-target}"
output="${1:-$target/release/apple-calendar}"
cache="${2:-$target/swift-cache}"
mkdir -p "$(dirname "$output")" "$cache"
plutil -lint packaging/Calendar.plist
xcrun swiftc -parse-as-library -swift-version 5 -O \
    -target "$(uname -m)-apple-macosx12.0" \
    -module-cache-path "$cache" -framework EventKit \
    -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __info_plist \
    -Xlinker packaging/Calendar.plist \
    src/standalone/calendar/apple-calendar.swift -o "$output"
codesign --force --sign - --timestamp=none "$output"
codesign --verify --strict "$output"
