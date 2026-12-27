#!/bin/sh
# Cargo invokes this for rustc and macOS executables. Our drivers call it
# before scheduling any work. Normal terminal builds keep their toolchain.
set -eu

thread="${CODEX_THREAD_ID:-}"
session="${CODEX_SESSION_ID:-}"
if [ "${OBIM_BUILD_ROLE:-}" = worker ] ||
    { [ -n "$thread" ] && [ -n "$session" ] && [ "$thread" != "$session" ]; }; then
    echo "Obim subagents only edit or review. Send proposed checks to the coordinator." >&2
    exit 1
fi

case "$1" in
    --iteration)
        if [ -n "$thread$session" ] && [ "${2:-}" != --coordinator ]; then
            echo "Only the top-level agent may use scripts/iterate.sh --coordinator." >&2
            exit 1
        fi
        exit 0 ;;
    --package|--helper)
        if [ "$1" = --helper ] && [ -z "$thread$session" ]; then exit 0; fi
        if [ "${OBIM_FINAL_PACKAGE:-}" != 1 ]; then
            echo "Use scripts/iterate.sh [--coordinator] package --final once after integration and verification." >&2
            exit 1
        fi ;;
    *)
        if [ -z "$thread$session" ]; then exec "$@"; fi ;;
esac

# A flag alone cannot authorize a direct compiler or packaging invocation.
if [ -z "${OBIM_BUILD_OWNER:-}" ] || [ ! -f "${OBIM_BUILD_LOCK:-}" ] ||
    ! read -r owner < "$OBIM_BUILD_LOCK" || [ "$owner" != "$OBIM_BUILD_OWNER" ] ||
    ! kill -0 "$owner" 2>/dev/null; then
    echo "Use scripts/iterate.sh with the coordinator's active Obim build lock." >&2
    exit 1
fi
case "$1" in --package|--helper) exit 0 ;; *) exec "$@" ;; esac
