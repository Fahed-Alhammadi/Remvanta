#!/bin/sh
# Updates of the desktop app on a real Mac. By hand before a release: CI's Macs have no
# server on their own network, and that is the point here: macOS decides for each app
# whether it may talk to the local network, and a new version that is tried must be allowed
# what the installed one is.
#
# What it shows: a version that cannot reach the server is tried and not installed, and the
# app goes on; one that works is tried, installed and started, with the same identity. After
# both the app goes on, the new version only once macOS has reported the old one as ended: else the
# Dock shows two icons.
# It uses development copies ("Remvanta Dev") in a folder of their own, a throwaway server
# and a key made for the run. An installed Remvanta is not touched.
#
# Before it: the server image on the Linux machine, and here
#   REMVANTA_TEST_VERSION=99.0.0 sh apps/desktop/build-mac.sh
#   COPYFILE_DISABLE=1 tar -C apps/desktop/build/Debug -czf <new.app.tar.gz> "Remvanta Dev.app"
#   sh apps/desktop/build-mac.sh
#
#   REMVANTA_LINUX_HOST=linux-vm REMVANTA_LINUX_ADDRESS=192.168.1.20 sh scripts/e2e-mac-update.sh remvanta:test <new.app.tar.gz>
# REMVANTA_E2E_OLD_APP="<folder of an older release>/apps/desktop/build/Debug/Remvanta Dev.app" starts from that version instead.
# With REMVANTA_LINUX_ADDRESS=127.0.0.1 the server is reached through an SSH tunnel: macOS then asks
# nobody about the local network, and the test says nothing about that permission.
# The values put into the SSH commands are meant to be filled in here, on this side.
# shellcheck disable=SC2029
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
IMAGE=${1:?usage: e2e-mac-update.sh <server image> <new.app.tar.gz>}
NEW=${2:?usage: e2e-mac-update.sh <server image> <new.app.tar.gz>}
LINUX=${REMVANTA_LINUX_HOST:?give REMVANTA_LINUX_HOST: the SSH name of the Linux machine}
ADDRESS=${REMVANTA_LINUX_ADDRESS:?give REMVANTA_LINUX_ADDRESS: its address as this Mac sees it}
PORT=${REMVANTA_E2E_PORT:-18095}
FEED=18097
NAME=remvanta-e2e-mac
WORK=$(mktemp -d)
WORK=$(cd "$WORK" && pwd -P)
APP="$WORK/Applications/Remvanta Dev.app"
LOG="$WORK/state/logs/remvanta.log"

# Only processes that run from this test's own folder.
ours() { pgrep -f "^$WORK/" || true; }
stop() {
    for pid in $(ours); do kill "$pid" 2>/dev/null || true; done
    sleep 2
}
cleanup() {
    status=$?
    [ "$status" -eq 0 ] || tail -12 "$LOG" 2>/dev/null >&2
    stop
    [ -z "${SERVER:-}" ] || kill "$SERVER" 2>/dev/null || true
    [ -z "${TUNNEL:-}" ] || kill "$TUNNEL" 2>/dev/null || true
    ssh "$LINUX" "docker rm -fv $NAME >/dev/null 2>&1; rm -rf ~/Remvanta/_vm/mac" || true
    rm -rf "$WORK"
    exit "$status"
}
trap cleanup EXIT INT TERM
fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
within() {
    left=$1
    shift
    until "$@" >/dev/null 2>&1; do
        left=$((left - 1))
        [ "$left" -gt 0 ] || return 1
        sleep 1
    done
}

mkdir -p "$WORK/Applications" "$WORK/feed" "$WORK/state"
ditto "${REMVANTA_E2E_OLD_APP:-$ROOT/apps/desktop/build/Debug/Remvanta Dev.app}" "$APP"
cp "$NEW" "$WORK/feed/new.app.tar.gz"
ssh "$LINUX" 'mkdir -p ~/Remvanta/_vm/mac'
scp -q "$NEW" "$LINUX:Remvanta/_vm/mac/new.app.tar.gz"
SAID=$(ssh "$LINUX" "IMAGE='$IMAGE' ADDRESS='$ADDRESS' PORT='$PORT' NAME='$NAME' FEED='$FEED' sh -s" <<'REMOTE'
set -eu
cd ~/Remvanta && export PATH=$HOME/tools/go/bin:$PATH
ROOT=$PWD
. scripts/lib/go.sh
WORK=$ROOT/_vm/mac
gobuild "$WORK/testowner" ./cmd/remvanta-testowner
gobuild "$WORK/updatesign" ./cmd/remvanta-updatesign
openssl genpkey -algorithm ed25519 -out "$WORK/test.pem" 2>/dev/null
PUBLIC=$("$WORK/updatesign" public -key "$WORK/test.pem")
"$WORK/updatesign" sign -key "$WORK/test.pem" -public "$PUBLIC" -version 99.0.0 -notes "A test release." -out "$WORK/latest.json" \
    "darwin-aarch64,app,http://127.0.0.1:$FEED/new.app.tar.gz,$WORK/new.app.tar.gz" >&2
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://$ADDRESS:$PORT"
docker rm -fv "$NAME" >/dev/null 2>&1 || true
docker run -d --name "$NAME" -p "$ADDRESS:$PORT:8080" --security-opt no-new-privileges:true \
    --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$ADDRESS" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
i=0
until curl -fsS "$URL/readyz" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 120 ] || { echo "the server did not start" >&2; exit 1; }
    sleep 0.5
done
"$WORK/testowner" -state "$WORK/owner.json" -server "$URL" -password "$PASSWORD" setup >/dev/null
echo "$PUBLIC $URL#$("$WORK/testowner" -state "$WORK/owner.json" code)"
REMOTE
) || fail "the test server"
if [ "$ADDRESS" = 127.0.0.1 ]; then
    ssh -N -L "127.0.0.1:$PORT:127.0.0.1:$PORT" "$LINUX" &
    TUNNEL=$!
    within 20 curl -fsS "http://127.0.0.1:$PORT/readyz" || fail "the tunnel to the test server"
fi
PUBLIC=${SAID%% *}
LINE=${SAID#* }
scp -q "$LINUX:Remvanta/_vm/mac/latest.json" "$WORK/feed/latest.json"
python3 -m http.server "$FEED" --bind 127.0.0.1 --directory "$WORK/feed" >/dev/null 2>&1 &
SERVER=$!

# Started by macOS itself, as a person starts it: only then do its own permissions count.
start() { # test file's last line, extra options of open
    printf 'start 40\nreach 20\nsteady 5\n%s\n' "$1" >"$WORK/trial-test"
    shift
    open -n -g "$APP" --env REMVANTA_STATE_DIR="$WORK/state" --env REMVANTA_UPDATE_FEED="http://127.0.0.1:$FEED/latest.json" \
        --env REMVANTA_UPDATE_KEY="$PUBLIC" --env REMVANTA_TRIAL_TEST="$WORK/trial-test" "$@"
}
# How long after macOS has reported the old copy as ended the new one starts, in milliseconds.
swiftc -O -o "$WORK/restarts" "$ROOT/scripts/lib/restarts.swift" 2>/dev/null || fail "the watcher cannot be built"
watch() {
    : >"$WORK/gaps"
    "$WORK/restarts" "$APP" "$WORK/gaps" &
}
after_the_old_one() {
    gaps=$(tr '\n' ' ' <"$WORK/gaps")
    rm -f "$WORK/gaps"
    echo "    the new copy started this many milliseconds after the old one was reported as ended: ${gaps:-not seen}"
    [ -n "$gaps" ] || fail "the restart was not seen"
    # The old version does the restart. Those before 0.13.0 did it too early: seeing that there shows that this can tell.
    [ -n "${REMVANTA_E2E_OLD_APP:-}" ] && return
    for gap in $gaps; do [ "$gap" -ge 0 ] || fail "the new copy started before the old one had ended: a second icon in the Dock"; done
}
version() { plutil -extract CFBundleShortVersionString raw "$APP/Contents/Info.plist"; }
is_new() { [ "$(version)" = 99.0.0 ]; }
saved() { cat "$WORK/state/device."*key | shasum; grep device_id "$WORK/state/identity.json"; }
joined() { grep -q '"device_id": "' "$WORK/state/identity.json"; }

OLD=$(version)
[ "$OLD" != 99.0.0 ] || fail "the app in apps/desktop/build/Debug is the newer one: build this version again"
echo '{"automatic_updates":false}' >"$WORK/state/app.json"
start "" --env REMVANTA_COMMANDS="[{\"cmd\":\"join\",\"line\":\"$LINE\",\"name\":\"Test Mac\"}]"
within 60 joined || fail "the Mac was not added to the server on the local network"
sleep 3
stop
SAVED=$(saved)
pass "the app is added to a server at $ADDRESS"

echo '{"automatic_updates":true,"install_updates_alone":true}' >"$WORK/state/app.json"
start "break offline" --args --background
within 90 grep -q "99.0.0 does not work on this computer and is not installed: it did not connect" "$LOG" || fail "a version that cannot reach the server was not found to be broken"
sleep 8
[ "$(version)" = "$OLD" ] || fail "a version that cannot reach the server was installed"
[ -n "$(ours)" ] || fail "the app did not go on"
[ "$(saved)" = "$SAVED" ] || fail "the trial changed what the Mac saved"
[ ! -e "$WORK/state/trial" ] || fail "the trial left its folder"
stop
pass "a version that cannot reach the server is not installed, and the app goes on"

rm -f "$WORK/state/trial.json"
# With its window open, so with an icon in the Dock: only then does macOS report the end of an app.
start ""
sleep 2
watch
within 90 is_new || fail "a version that works was not installed"
within 30 grep -q "Remvanta 99.0.0 starting" "$LOG" || fail "the new version did not start"
sleep 5
[ -n "$(ours)" ] || fail "the new version is not running"
after_the_old_one
[ "$(saved)" = "$SAVED" ] || fail "the update changed who this Mac is"
codesign --verify --strict "$APP" || fail "the installed app's signature does not hold"
pass "a version that works reached the server from its trial, was installed and started"
echo "all checks passed"
