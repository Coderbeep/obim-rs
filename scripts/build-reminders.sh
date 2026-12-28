#!/bin/sh
# Compile and sign the helper without opening Reminders or requesting access.
set -eu
cd "$(dirname "$0")/.."
scripts/build-guard.sh --helper
target="${CARGO_TARGET_DIR:-target}"
output="${1:-$target/release/apple-reminders}"
cache="${2:-$target/swift-reminders-cache}"
source_dir=src/standalone/reminders
arch="$(uname -m)-apple-macosx12.0"
mkdir -p "$(dirname "$output")" "$cache"
plutil -lint packaging/Reminders.plist
xcrun clang -fobjc-arc -Wall -Wextra -Werror -target "$arch" \
    -c "$source_dir/apple-reminders-metadata.m" -o "$cache/apple-reminders-metadata.o"
xcrun swiftc -parse-as-library -swift-version 5 -O -target "$arch" \
    -module-cache-path "$cache" -framework EventKit \
    -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __info_plist \
    -Xlinker packaging/Reminders.plist \
    -import-objc-header "$source_dir/apple-reminders-metadata.h" \
    "$source_dir/apple-reminders.swift" "$cache/apple-reminders-metadata.o" -o "$output"
codesign --force --sign - --timestamp=none "$output"
codesign --verify --strict "$output"
