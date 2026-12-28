#!/bin/sh
# Looks at the Mac app of a release as macOS does, then opens it, once as a new app and once in the place of the
# published version before.
#
#   scripts/release-mac.sh <zip> <app.tar.gz> <version>                only looks, starts nothing
#   scripts/release-mac.sh <zip> <app.tar.gz> <version> <zip before>   also opens it
#
# The zip is what a person downloads, the .app.tar.gz what the app's updater takes: both must hold the same app,
# signed, notarized and stapled. Opening it uses the real app's name and data folder, so that part refuses to run on
# a Mac that has Remvanta or its data: it is for a clean CI runner. Used by .github/workflows/release-check.yml with
# exactly the files that are published afterwards. Needs Xcode's command line tools.
set -eu

usage="usage: scripts/release-mac.sh <zip> <app.tar.gz> <version> [<zip of the version before>]"
ZIP="${1:?$usage}"
TAR="${2:?$usage}"
VERSION="${3:?$usage}"
BEFORE="${4:-}"
WORK=$(mktemp -d)
APP=/Applications/Remvanta.app
STATE="$HOME/Library/Application Support/Remvanta"
LOG="$STATE/logs/remvanta.log"
OPENED=""

cleanup() {
    status=$?
    if [ -n "$OPENED" ]; then
        [ "$status" -eq 0 ] || tail -40 "$LOG" >&2 || true
        for pid in $(pids); do kill "$pid" 2>/dev/null || true; done
        rm -rf "$APP" "$STATE"
    fi
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
within() { # seconds, command
    left=$1
    shift
    until "$@" >/dev/null 2>&1; do
        left=$((left - 1))
        [ "$left" -gt 0 ] || return 1
        sleep 1
    done
}
pids() { pgrep -f "^$APP/Contents/MacOS/" || true; }

look() { # app
    codesign --verify --deep --strict --verbose=2 "$1" || fail "the signature does not hold"
    said=$(codesign -d --verbose=2 "$1" 2>&1)
    case "$said" in *flags=*runtime*) ;; *) fail "not signed with the hardened runtime" ;; esac
    case "$said" in *"Authority=Developer ID Application: "*) ;; *) fail "not signed with a Developer ID" ;; esac
    xcrun stapler validate "$1" || fail "Apple's ticket is not in the app"
    said=$(spctl --assess --type execute --verbose=2 "$1" 2>&1) || fail "macOS would not open it: $said"
    case "$said" in *"source=Notarized Developer ID"*) ;; *) fail "not notarized: $said" ;; esac
    [ "$(plutil -extract CFBundleIdentifier raw "$1/Contents/Info.plist")" = io.remvanta.desktop ] || fail "it has another identifier"
    said=$(plutil -extract CFBundleShortVersionString raw "$1/Contents/Info.plist")
    [ "$said" = "$VERSION" ] || fail "the app says it is $said, not $VERSION"
}
mkdir "$WORK/zip" "$WORK/tar" "$WORK/before"
ditto -x -k "$ZIP" "$WORK/zip"
tar -xzf "$TAR" -C "$WORK/tar"
for from in zip tar; do
    [ "$(ls -A "$WORK/$from")" = Remvanta.app ] || fail "the $from holds something else than the app: $(ls -A "$WORK/$from")"
    look "$WORK/$from/Remvanta.app"
done
diff -r "$WORK/zip/Remvanta.app" "$WORK/tar/Remvanta.app" || fail "the download and the update package hold different apps"
pass "the download and the update package hold the same app: $VERSION, signed, notarized and stapled"
[ -n "$BEFORE" ] || exit 0

# It removes the app and its data again at the end, so never on a person's Mac.
[ "${RUNNER_ENVIRONMENT:-}" = github-hosted ] || fail "the app of a release is opened only on a runner of GitHub"
if [ -e "$APP" ] || [ -e "$STATE" ]; then fail "this Mac has Remvanta or its data: open a release only on a clean one"; fi
OPENED=1
# A window of the app that is on the screen. Reading its size needs no permission of the Mac.
cat >"$WORK/window.swift" <<'SWIFT'
import CoreGraphics
import Foundation
let pids = Set(CommandLine.arguments.dropFirst().compactMap { Int($0) })
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
let shown = list.contains { window in
    let bounds = window[kCGWindowBounds as String] as? [String: Any] ?? [:]
    return pids.contains(window[kCGWindowOwnerPID as String] as? Int ?? 0) && window[kCGWindowLayer as String] as? Int == 0
        && (bounds["Width"] as? Double ?? 0) > 300 && (bounds["Height"] as? Double ?? 0) > 300
}
exit(shown ? 0 : 1)
SWIFT
xcrun swiftc -o "$WORK/window" "$WORK/window.swift"
# shellcheck disable=SC2046 # one word for each process
window() { "$WORK/window" $(pids); }
starts() { grep -c "Remvanta $1 starting" "$LOG" 2>/dev/null || true; }
begun() { [ "$(starts "$1")" = "$2" ]; }
open_it() { # version, how often it has started then
    open "$APP"
    within 60 begun "$1" "$2" || fail "$1 does not say in its log that it starts"
    within 60 window || fail "$1 shows no window"
    first=$(pids)
    sleep 20
    [ "$(pids)" = "$first" ] || fail "$1 did not stay open"
    window || fail "the window of $1 went away"
}
ended() { [ -z "$(pids)" ]; }
quit() {
    for pid in $(pids); do kill "$pid"; done
    within 20 ended || fail "the app does not end"
}

ditto "$WORK/zip/Remvanta.app" "$APP"
open_it "$VERSION" 1
quit
pass "$VERSION opens as a new app, shows its window and stays open"
rm -rf "$APP" "$STATE"

ditto -x -k "$BEFORE" "$WORK/before"
OLD=$(plutil -extract CFBundleShortVersionString raw "$WORK/before/Remvanta.app/Contents/Info.plist")
[ "$OLD" != "$VERSION" ] || fail "the version before is $VERSION too"
ditto "$WORK/before/Remvanta.app" "$APP"
open_it "$OLD" 1
quit
# What a person turned off, in the words of the app itself (src-tauri/src/settings.rs).
printf '{"automatic_updates":false,"start_with_computer":false}' >"$STATE/app.json"
rm -rf "$APP"
ditto "$WORK/zip/Remvanta.app" "$APP"
open_it "$VERSION" 1
quit
[ "$(starts "$OLD")" = 1 ] || fail "the log of the version before is gone"
for name in automatic_updates start_with_computer; do
    [ "$(plutil -extract "$name" raw "$STATE/app.json")" = false ] || fail "the settings from before the update are gone"
done
pass "$VERSION opens in the place of $OLD, with its data folder and its settings"
