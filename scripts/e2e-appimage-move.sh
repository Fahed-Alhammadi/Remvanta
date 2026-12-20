#!/bin/sh
# An installed 0.3.0 app for Linux (the Qt one) moves to the new desktop app by its own
# update, and the computer stays added: the Qt AppImage adds the computer to a server,
# finds the new app in its feed, replaces its own file with it and restarts; the new app
# starts by itself and knows the computer.
#
#   sh scripts/e2e-appimage-move.sh <server image>
#
# Needs Docker, Go and openssl. Builds a development AppImage of the Qt app
# (apps/linux/package.sh) and one of the new app that says it is 99.0.0
# (apps/desktop/package.sh); both take a while the first time. The feed is a file on
# 127.0.0.1 inside the app's container, signed with a key made for this run. It never reads
# Keys/. Starts the containers remvanta-e2e-move and remvanta-e2e-move-app on a network of
# their own, no ports, and removes them. This test goes when the Qt app is removed.
set -eu

IMAGE="${1:?usage: scripts/e2e-appimage-move.sh <server image>}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-move
APP=remvanta-e2e-move-app
WORK=$(mktemp -d)
PORT=18087

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        echo "---- the app's log"
        docker exec "$APP" sh -c 'tail -15 /work/app.log' 2>/dev/null || true
        echo "---- the page"
        docker exec "$APP" sh -c 'cat /work/page.txt' 2>/dev/null || true
    fi
    docker exec "$APP" sh -c 'rm -rf /work/state /work/app /work/feed /work/run /work/*.log /work/page.txt /work/owner.json' >/dev/null 2>&1 || true
    docker rm -fv "$APP" "$NAME" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
    rm -rf "$WORK"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$APP" "$NAME" >/dev/null 2>&1 || true
docker network rm "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }

sh "$ROOT/apps/linux/package.sh" debug >"$WORK/package-old.log" 2>&1 || { tail -20 "$WORK/package-old.log" >&2; fail "the Qt AppImage was not built"; }
REMVANTA_TEST_VERSION=99.0.0 sh "$ROOT/apps/desktop/package.sh" debug >"$WORK/package-new.log" 2>&1 || { tail -20 "$WORK/package-new.log" >&2; fail "the new app's AppImage was not built"; }
docker build -q -t remvanta-appimage-test -f "$ROOT/scripts/lib/appimage-test.Dockerfile" "$ROOT/scripts/lib" >/dev/null

gobuild "$WORK/updatesign" ./cmd/remvanta-updatesign
gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux "$(docker version --format '{{.Server.Arch}}')"
openssl genpkey -algorithm ed25519 -out "$WORK/test.pem" 2>/dev/null
PUBLIC=$("$WORK/updatesign" public -key "$WORK/test.pem")
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://$NAME:8080"

ARCH=$(docker version --format '{{.Server.Arch}}' | sed 's/amd64/x86_64/; s/arm64/aarch64/')
OLD="Remvanta-Dev-$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/core/Cargo.toml" | head -1)-$ARCH.AppImage"
NEW="Remvanta-Dev-99.0.0-$ARCH.AppImage"
mkdir -p "$WORK/feed" "$WORK/app"
chmod -R a+rwX "$WORK"
docker run --rm -v remvanta-linux-target:/target:ro -v "$WORK":/out remvanta-linux-build \
    sh -c "cp /target/appimage/$OLD /out/app/Remvanta.AppImage && chmod -R a+rwX /out/app"
docker run --rm -v remvanta-desktop-target:/target:ro -v "$WORK":/out remvanta-desktop-build \
    sh -c "cp /target/appimage/$NEW /out/feed/$NEW && chmod -R a+rwX /out/feed"
"$WORK/updatesign" sign -key "$WORK/test.pem" -public "$PUBLIC" -version 99.0.0 -notes "A test release." -out "$WORK/feed/latest.json" \
    "linux-$ARCH,appimage,http://127.0.0.1:$PORT/$NEW,$WORK/feed/$NEW"
NEW_SUM=$(sha256sum "$WORK/feed/$NEW" | cut -d' ' -f1)
chmod a+r "$WORK/feed/latest.json"

docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$NAME" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
docker run -d --name "$APP" --network "$NAME" -v "$WORK:/work" remvanta-appimage-test sh -c '
    mkdir -p /work/run /work/state && chmod 700 /work/run
    Xvfb :7 -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
    exec python3 -m http.server '"$PORT"' --bind 127.0.0.1 --directory /work/feed' >/dev/null
c() { docker exec -e DISPLAY=:7 "$APP" "$@"; }
i=0
until c python3 -c "import urllib.request; urllib.request.urlopen('$URL/readyz')" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 120 ] || fail "the server did not become ready"
    sleep 0.5
done
owner() { c /work/testowner -state /work/owner.json "$@"; }
owner -server "$URL" -password "$PASSWORD" setup
owner allow view control

# Both apps read the same test options; each ignores the ones it does not know.
app_start() {
    c rm -f /work/page.txt
    docker exec -d -e DISPLAY=:7 -e QT_QPA_PLATFORM=xcb -e QT_QUICK_BACKEND=software -e LANG=C.UTF-8 -e XDG_RUNTIME_DIR=/work/run \
        -e WEBKIT_DISABLE_COMPOSITING_MODE=1 -e APPIMAGE_EXTRACT_AND_RUN=1 -e REMVANTA_STATE_DIR=/work/state \
        -e REMVANTA_WINDOW_DUMP=/work/page.txt "$@" \
        "$APP" sh -c '/work/app/Remvanta.AppImage >> /work/app.log 2>&1'
}
app_stop() {
    c pkill -x 'remvanta|AppRun.wrapped' || true
    sleep 1
}
window() {
    i=0
    while :; do
        id=$(c xdotool search --onlyvisible --name '^Remvanta Dev$' 2>/dev/null | tail -1)
        [ -n "$id" ] && { echo "$id"; return 0; }
        i=$((i + 1))
        [ "$i" -le "${1:-80}" ] || return 1
        sleep 0.5
    done
}
page() {
    i=0
    until c grep -qF "$1" /work/page.txt 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le "${2:-40}" ] || return 1
        sleep 0.5
    done
}
press() { # window, name
    i=0
    until spot=$(c sed -n "s/^control \"$2\" \([0-9]*\) \([0-9]*\)\$/\1 \2/p" /work/page.txt 2>/dev/null | head -1) && [ -n "$spot" ]; do
        i=$((i + 1))
        [ "$i" -le 20 ] || return 1
        sleep 0.5
    done
    # shellcheck disable=SC2086  # two numbers
    c xdotool mousemove --window "$1" $spot click 1
}
sum() { c sha256sum /work/app/Remvanta.AppImage | cut -d' ' -f1; }
[ "$(sum)" != "$NEW_SUM" ] || fail "the two AppImages are the same file"

# The Qt app adds this computer, as pasting the console's line on its first page does.
app_start -e REMVANTA_AUTOJOIN="$URL#$(owner code)"
window >/dev/null || fail "the Qt app did not open a window"
i=0
until c grep -q "connected to the server" /work/state/logs/remvanta.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the Qt app did not add this computer"
    sleep 0.5
done
c test ! -e /work/page.txt || fail "the app that started first is not the Qt app"
app_stop
pass "the 0.3.0 app for Linux added this computer to the server"

# Now its feed has the new app. REMVANTA_AUTOUPDATE presses "Restart to update" for the test.
app_start -e REMVANTA_UPDATE_FEED="http://127.0.0.1:$PORT/latest.json" -e REMVANTA_UPDATE_KEY="$PUBLIC" -e REMVANTA_AUTOUPDATE=1
i=0
until [ "$(sum)" = "$NEW_SUM" ]; do
    i=$((i + 1))
    [ "$i" -le 90 ] || fail "the 0.3.0 app did not put the new app in its place"
    sleep 1
done
pass "the 0.3.0 app downloaded the new app, checked it and put it in its own place"

id=$(window 120) || fail "the new app did not start by itself"
page 'control "This computer"' 80 || fail "the new app did not show its pages"
page 'control "Computers"' || fail "the new app does not know that this computer is added"
press "$id" "This computer" || fail "the new app has no page for this computer"
page "This computer is added" || fail "the new app does not say that this computer is added"
i=0
until [ "$(c grep -c "connected to the server" /work/state/logs/remvanta.log)" -ge 3 ]; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the new app did not connect to the server as this computer"
    sleep 0.5
done
press "$id" "Settings" || fail "the new app has no Settings"
page "Version 99.0.0" || fail "the app that runs now is not the new one"
app_stop
pass "the new app started by itself, is the same computer on the server, and needs nobody to add it again"

echo "PASS: an installed 0.3.0 app for Linux moves to the new app by its own update"
