#!/bin/sh
# End-to-end test of the desktop app (Tauri), in containers, on a virtual X11 screen.
# It grows with the app until it covers what e2e-linux-app.sh covers for the Qt app,
# and then replaces it.
#
#   sh scripts/e2e-desktop.sh remvanta:test
#
# So far:
#   1. A first start shows the page that asks for the console's line.
#   2. The line is typed into that page with the keyboard and Enter is pressed: this
#      computer is added, with its switch for connecting when nobody is here turned on.
#   3. Started again, the app still knows the computer and no longer asks.
#
# Needs: apps/desktop/build.sh, the server image, Go.
# Starts the containers remvanta-e2e-desk and remvanta-e2e-desk-a and the network
# remvanta-e2e-desk, publishes no ports, and removes all of it afterwards.
# REMVANTA_E2E_SHOTS=<folder> keeps the screenshots.
set -eu

IMAGE="${1:?usage: scripts/e2e-desktop.sh <image>}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-desk
A=remvanta-e2e-desk-a # the computer that runs the app
APP=/target/debug/remvanta
WORK=$(mktemp -d)

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        docker exec -e DISPLAY=:7 "$A" import -window root /work/shots/failed.png 2>/dev/null || true
        echo "---- the app's log" >&2
        docker exec "$A" sh -c 'grep -v "Gtk-\|dbind\|OpenH264" /work/app.log | tail -12 | cut -c1-400' >&2 2>/dev/null || true
        echo "---- the page" >&2
        docker exec "$A" sh -c 'cat /work/page.txt' >&2 2>/dev/null || true
    fi
    if [ -n "${REMVANTA_E2E_SHOTS:-}" ]; then
        mkdir -p "$REMVANTA_E2E_SHOTS"
        docker cp -q "$A:/work/shots/." "$REMVANTA_E2E_SHOTS/" 2>/dev/null || true
    fi
    docker rm -fv "$A" "$NAME" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$A" "$NAME" >/dev/null 2>&1 || true
docker network rm "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
a() { docker exec -e DISPLAY=:7 "$A" "$@"; }

gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux "$(docker version --format '{{.Server.Arch}}')"
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://$NAME:8080"

docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$NAME" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
docker run -d --name "$A" --network "$NAME" -v remvanta-desktop-target:/target:ro remvanta-desktop-build sh -c '
    mkdir -p /work/shots /work/run && chmod 700 /work/run
    Xvfb :7 -screen 0 1280x800x24 >/dev/null 2>&1 &
    sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$A:/work/testowner"
a test -x "$APP" || fail "the desktop app is missing: run apps/desktop/build.sh"
i=0
until a curl -fsS "$URL/readyz" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 120 ] || fail "the server did not become ready"
    sleep 0.5
done

owner() { a /work/testowner -state /work/owner.json "$@"; }
owner -server "$URL" -password "$PASSWORD" setup
owner allow view control

# The app, started and stopped by its own process id. Extra arguments are test options.
# What its page shows is written to /work/page.txt after each change.
# shellcheck disable=SC2120  # later parts of this test pass options
app_start() {
    a rm -f /work/page.txt
    docker exec -d -e DISPLAY=:7 -e LANG=C.UTF-8 -e XDG_RUNTIME_DIR=/work/run -e WEBKIT_DISABLE_COMPOSITING_MODE=1 \
        -e REMVANTA_STATE_DIR="/work/$STATE" -e REMVANTA_WINDOW_DUMP=/work/page.txt "$@" \
        "$A" sh -c "echo \$\$ > /work/app.pid; exec $APP >> /work/app.log 2>&1"
}
app_stop() {
    # shellcheck disable=SC2016  # the container's shell expands this, not this one
    a sh -c 'kill "$(cat /work/app.pid)" 2>/dev/null; rm -f /work/app.pid' || true
    sleep 1
}
# The X window with this exact title, once it is on screen.
window() {
    i=0
    while :; do
        id=$(a xdotool search --onlyvisible --name "^$1\$" 2>/dev/null | tail -1)
        [ -n "$id" ] && { echo "$id"; return 0; }
        i=$((i + 1))
        [ "$i" -le "${2:-60}" ] || return 1
        sleep 0.5
    done
}
# Waits until the page shows this text.
page() {
    i=0
    until a grep -qF "$1" /work/page.txt 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le "${2:-40}" ] || return 1
        sleep 0.5
    done
}
shot() { a import -window "$1" "/work/shots/$2.png"; }

# ---------------------------------------------------------------- a first start
STATE=joined
app_start
id=$(window "Remvanta Dev") || fail "the app did not open its window"
page "Line from the console" || fail "the first page does not ask for the console's line"
shot "$id" 01-first-page
pass "the app starts and asks for the line from the console"

# ---------------------------------------------------------------- the typed line
# The field has the keyboard when the page opens. The line is typed and Enter is pressed,
# as a person does after pasting it.
a xdotool windowfocus --sync "$id"
a xdotool type --delay 5 "$URL#$(owner code)"
a xdotool key Return
i=0
until a grep -q '"device_id": *"[0-9a-f-]\{36\}"' /work/joined/identity.json 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the typed line did not add this computer"
    sleep 0.5
done
a grep -q '"unattended": *true' /work/joined/identity.json || fail "the line did not turn on the switch for connecting when nobody is here"
page "This computer is added" || fail "the page does not say that this computer is added"
shot "$id" 02-added
app_stop
pass "one line typed on the first page adds this computer and turns its switch on"

# ---------------------------------------------------------------- started again
app_start
window "Remvanta Dev" >/dev/null || fail "the app did not open its window again"
page "This computer is added" || fail "after a restart the app no longer knows this computer"
a grep -q "Line from the console" /work/page.txt && fail "after a restart the app asks for the line again"
app_stop
pass "started again, the app still knows this computer"

echo "PASS: the desktop app"
