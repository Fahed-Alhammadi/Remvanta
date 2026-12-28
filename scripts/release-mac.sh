#!/bin/sh
# Looks at the Mac app of a release as macOS does, then opens it and uses it, once as a new app and once in the place
# of the published version before.
#
#   scripts/release-mac.sh <zip> <app.tar.gz> <version>                only looks, starts nothing
#   scripts/release-mac.sh <zip> <app.tar.gz> <version> <zip before>   also opens it
#
# The zip is what a person downloads, the .app.tar.gz what the app's updater takes: both must hold the same app,
# signed, notarized and stapled.
#
# Opened, its page must be there: a server's address is typed into it, the owner accepts the Mac on that server, and the
# Mac comes online and says it runs the new version. Then the old version is added like that and the new one takes its
# place: it must come online as the same computer with nobody asked, and with the settings from before. The server is
# built from this folder, because a Mac runner has no Docker for the image; release-appimage.sh uses the image. No
# session is started: that needs permissions only a person can give.
#
# Opening it uses the real app's name and data folder, so that part refuses to run on
# a Mac that has Remvanta or its data: it is for a clean CI runner. Used by .github/workflows/release-check.yml with
# exactly the files that are published afterwards. Needs Xcode's command line tools, and to open it Go, PostgreSQL 17
# from Homebrew (postgresql@17), and the permission "Accessibility", with which it reads and uses the page.
set -eu

usage="usage: scripts/release-mac.sh <zip> <app.tar.gz> <version> [<zip of the version before>]"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
ZIP="${1:?$usage}"
TAR="${2:?$usage}"
VERSION="${3:?$usage}"
BEFORE="${4:-}"
WORK=$(mktemp -d)
APP=/Applications/Remvanta.app
STATE="$HOME/Library/Application Support/Remvanta"
LOG="$STATE/logs/remvanta.log"
OPENED=""
SERVER=""
DATABASE=""
PORT=18099
URL="http://127.0.0.1:$PORT"

cleanup() {
    status=$?
    if [ -n "$OPENED" ]; then
        if [ "$status" -ne 0 ]; then
            for pid in $(pids); do "$WORK/page" "$pid" show >&2 || true; done
            tail -40 "$LOG" >&2 || true
            tail -10 "$WORK/server.log" >&2 || true
        fi
        for pid in $(pids); do kill "$pid" 2>/dev/null || true; done
        rm -rf "$APP" "$STATE"
    fi
    [ -z "$SERVER" ] || kill "$SERVER" 2>/dev/null || true
    [ -z "$DATABASE" ] || "$DATABASE/pg_ctl" -D "$WORK/db" -m immediate stop >/dev/null 2>&1 || true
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
xcrun swiftc -o "$WORK/page" "$ROOT/scripts/lib/page.swift"

# A server of this version on this Mac only, with an owner.
DATABASE="$(brew --prefix postgresql@17)/bin"
"$DATABASE/initdb" -D "$WORK/db" -U remvanta --auth=trust --encoding=UTF8 --locale=C >/dev/null
# PostgreSQL on a Mac does not start with a language it does not know.
LC_ALL=C "$DATABASE/pg_ctl" -D "$WORK/db" -w -l "$WORK/db.log" -o "-c listen_addresses='' -c unix_socket_directories='$WORK'" start >/dev/null || fail "the database does not start"
"$DATABASE/createdb" -h "$WORK" -U remvanta remvanta
CGO_ENABLED=0 gobuild "$WORK/remvanta" ./cmd/remvanta
CGO_ENABLED=0 gobuild "$WORK/testowner" ./cmd/remvanta-testowner
PASSWORD="release-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
mkdir "$WORK/data"
REMVANTA_LISTEN="127.0.0.1:$PORT" REMVANTA_DATA_DIR="$WORK/data" REMVANTA_DATABASE_URL="postgres://remvanta@/remvanta?host=$WORK" \
    REMVANTA_ADMIN_USERNAME=admin REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$WORK/remvanta" serve >"$WORK/server.log" 2>&1 &
SERVER=$!
within 60 curl -fsS "$URL/readyz" || fail "the server does not start"
owner() { "$WORK/testowner" -state "$WORK/owner.json" "$@"; }
owner -server "$URL" -password "$PASSWORD" setup >/dev/null

# One line for each computer: id, status and the version of its app.
list() { owner call GET /devices | python3 -c 'import json, sys
for d in json.load(sys.stdin)["items"]: print(d["id"], d["status"], d.get("agent_version"))'; }
# Nobody has allowed this app to record the screen, so that is what the server says of a Mac that is connected.
online() { list | grep -qE " (ONLINE|NEEDS_PERMISSION) $1\$"; }
id_of() { list | sed -nE "s/ (ONLINE|NEEDS_PERMISSION) $1\$//p"; }
page() { # words of page.swift
    pid=$(pids)
    "$WORK/page" "${pid:-0}" "$@"
}
starts() { grep -c "Remvanta $1 starting" "$LOG" 2>/dev/null || true; }
begun() { [ "$(starts "$1")" = "$2" ]; }
open_it() { # version, how often it has started then
    open "$APP"
    within 60 begun "$1" "$2" || fail "$1 does not say in its log that it starts"
}
stays() { # version
    first=$(pids)
    sleep 20
    [ "$(pids)" = "$first" ] || fail "$1 did not stay open"
    # Not at the first look: a web view gives its page only after somebody has asked for it once.
    within 30 page has "is connected to" || fail "$1 did not stay connected: $(page show 2>&1)"
}
add() { # version
    within 60 page has "Add this Mac to Remvanta" || fail "$1 does not show its first page: $(page show 2>&1)"
    page send "$URL" Connect || fail "the address of a server cannot be typed into the page of $1"
    owner accept >/dev/null || fail "$1 does not ask the server to add this Mac"
    within 60 online "$1" || fail "$1 does not come online: $(list)"
}
ended() { [ -z "$(pids)" ]; }
quit() {
    for pid in $(pids); do kill "$pid"; done
    within 20 ended || fail "the app does not end"
}

ditto "$WORK/zip/Remvanta.app" "$APP"
open_it "$VERSION" 1
add "$VERSION"
stays "$VERSION"
quit
pass "$VERSION opens as a new app, shows its page, asks the server, and is online once it is accepted"
rm -rf "$APP" "$STATE"
# The server goes on calling it online for a while: it must not be taken for the next one.
owner revoke "$(id_of "$VERSION")" || fail "the first computer cannot be taken off the server"

ditto -x -k "$BEFORE" "$WORK/before"
OLD=$(plutil -extract CFBundleShortVersionString raw "$WORK/before/Remvanta.app/Contents/Info.plist")
[ "$OLD" != "$VERSION" ] || fail "the version before is $VERSION too"
ditto "$WORK/before/Remvanta.app" "$APP"
# What a person turned off, in the words of the app itself (src-tauri/src/settings.rs). From the start: the old version
# must not update itself here.
mkdir -p "$STATE"
printf '{"automatic_updates":false,"start_with_computer":false}' >"$STATE/app.json"
open_it "$OLD" 1
add "$OLD"
ID=$(id_of "$OLD")
quit
rm -rf "$APP"
ditto "$WORK/zip/Remvanta.app" "$APP"
open_it "$VERSION" 1
within 60 online "$VERSION" || fail "in the place of $OLD, $VERSION does not come online: $(list)"
[ "$(id_of "$VERSION")" = "$ID" ] || fail "after the update it is another computer: $(list)"
stays "$VERSION"
quit
[ "$(starts "$OLD")" = 1 ] || fail "the log of the version before is gone"
for name in automatic_updates start_with_computer; do
    [ "$(plutil -extract "$name" raw "$STATE/app.json")" = false ] || fail "the settings from before the update are gone"
done
pass "in the place of $OLD, $VERSION is the same computer, online with nobody asked, with its settings"
