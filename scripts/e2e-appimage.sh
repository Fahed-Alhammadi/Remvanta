#!/bin/sh
# Runs the Linux AppImage on a machine that has no Qt, and takes it through a whole update
# (docs/adr/0010): it finds a newer version, downloads and checks it, offers the restart,
# and after "Restart to update" the new version is the one running.
#
#   sh scripts/e2e-appimage.sh
#
# Needs Docker, Go and openssl. Builds two development AppImages (this version, and one
# that says it is 99.0.0) with apps/linux/package.sh, which takes a while the first time.
# The feed is a file on 127.0.0.1 inside the one container, signed with a key made for
# this run. It never reads Keys/ and never reaches the internet. Starts one container
# named remvanta-e2e-appimage and removes it. REMVANTA_E2E_SHOTS=<dir> keeps the pictures.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-appimage
WORK=$(mktemp -d)
PORT=18087

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        echo "---- app.log"
        docker exec "$NAME" sh -c 'tail -15 /work/app.log' 2>/dev/null || true
    fi
    docker exec "$NAME" sh -c 'rm -rf /work/state /work/app /work/feed /work/shots /work/run /work/*.log' >/dev/null 2>&1 || true
    docker rm -fv "$NAME" >/dev/null 2>&1 || true
    rm -rf "$WORK"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }

sh "$ROOT/apps/linux/package.sh" debug >"$WORK/package.log" 2>&1 || { tail -20 "$WORK/package.log" >&2; fail "the AppImage was not built"; }
REMVANTA_TEST_VERSION=99.0.0 sh "$ROOT/apps/linux/package.sh" debug >"$WORK/package-new.log" 2>&1 || { tail -20 "$WORK/package-new.log" >&2; fail "the newer AppImage was not built"; }
docker build -q -t remvanta-appimage-test -f "$ROOT/scripts/lib/appimage-test.Dockerfile" "$ROOT/scripts/lib" >/dev/null

gobuild "$WORK/updatesign" ./cmd/remvanta-updatesign
openssl genpkey -algorithm ed25519 -out "$WORK/test.pem" 2>/dev/null
PUBLIC=$("$WORK/updatesign" public -key "$WORK/test.pem")

ARCH=$(docker version --format '{{.Server.Arch}}' | sed 's/amd64/x86_64/; s/arm64/aarch64/')
OLD="Remvanta-Dev-$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/core/Cargo.toml" | head -1)-$ARCH.AppImage"
NEW="Remvanta-Dev-99.0.0-$ARCH.AppImage"
mkdir -p "$WORK/feed" "$WORK/app"
chmod -R a+rwX "$WORK" # the containers write here as their own user
docker run --rm -v remvanta-linux-target:/target:ro -v "$WORK":/out remvanta-linux-build \
    sh -c "cp /target/appimage/$OLD /out/app/Remvanta.AppImage && cp /target/appimage/$NEW /out/feed/$NEW && chmod -R a+rwX /out/app /out/feed"
"$WORK/updatesign" sign -key "$WORK/test.pem" -public "$PUBLIC" -version 99.0.0 -notes "A test release." -out "$WORK/feed/latest.json" \
    "linux-$ARCH,appimage,http://127.0.0.1:$PORT/$NEW,$WORK/feed/$NEW"
NEW_SUM=$(sha256sum "$WORK/feed/$NEW" | cut -d' ' -f1)
chmod a+r "$WORK/feed/latest.json"

docker run -d --name "$NAME" -v "$WORK:/work" remvanta-appimage-test sh -c '
    mkdir -p /work/shots /work/run /work/state && chmod 700 /work/run
    Xvfb :7 -screen 0 1280x800x24 -nolisten tcp >/dev/null 2>&1 &
    exec python3 -m http.server '"$PORT"' --bind 127.0.0.1 --directory /work/feed' >/dev/null
sleep 2
# Inside an AppImage the program is called AppRun.wrapped.
c() { docker exec -e DISPLAY=:7 "$NAME" "$@"; }
# No FUSE in a container: the AppImage unpacks itself to run. It still knows its own file.
app_start() {
    docker exec -d -e DISPLAY=:7 -e QT_QPA_PLATFORM=xcb -e QT_QUICK_BACKEND=software -e LANG=C.UTF-8 -e XDG_RUNTIME_DIR=/work/run \
        -e APPIMAGE_EXTRACT_AND_RUN=1 -e REMVANTA_STATE_DIR=/work/state -e REMVANTA_OPEN_PANE=settings \
        -e REMVANTA_UPDATE_FEED="http://127.0.0.1:$PORT/latest.json" -e REMVANTA_UPDATE_KEY="$PUBLIC" "$@" \
        "$NAME" sh -c '/work/app/Remvanta.AppImage >> /work/app.log 2>&1'
}
app_stop() {
    c sh -c 'pkill -x AppRun.wrapped; pkill -f /work/app/Remvanta.AppImage' || true
    sleep 1
}
window() {
    i=0
    while :; do
        id=$(c xdotool search --onlyvisible --name '^Remvanta Dev$' 2>/dev/null | tail -1)
        [ -n "$id" ] && { echo "$id"; return 0; }
        i=$((i + 1))
        [ "$i" -le "${1:-60}" ] || return 1
        sleep 0.5
    done
}
sum() { c sha256sum /work/app/Remvanta.AppImage | cut -d' ' -f1; }
OLD_SUM=$(sum)
[ "$OLD_SUM" != "$NEW_SUM" ] || fail "the two AppImages are the same file"

app_start
id=$(window) || fail "the AppImage did not open a window on a machine without Qt"
c grep -q "^started Remvanta Dev $(echo "$OLD" | cut -d- -f3)\$" /work/app.log || fail "the old version did not say it started"
pass "the AppImage starts on a machine without Qt"
sleep 14 # the look is five seconds after the start; then the download
c import -window "$id" /work/shots/12-restart-to-update.png
[ "$(sum)" = "$OLD_SUM" ] || fail "the app replaced itself without being asked"
c pgrep -x AppRun.wrapped >/dev/null || fail "the app is not running any more"
pass "a newer version was downloaded and the app did not restart or replace itself unasked"
app_stop

# REMVANTA_AUTOUPDATE presses "Restart to update" for the test.
before=$(date +%s)
app_start -e REMVANTA_AUTOUPDATE=1
i=0
until [ "$(sum)" = "$NEW_SUM" ]; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the new version was not put in place"
    sleep 1
done
pass "after Restart to update the AppImage file is the new version"
sleep 6
id=$(window) || fail "the new version did not start"
c grep -q '^started Remvanta Dev 99.0.0$' /work/app.log || fail "the version that started after the update is not 99.0.0"
c pgrep -x AppRun.wrapped >/dev/null || fail "the new version is not running"
sleep 8
c import -window "$id" /work/shots/13-after-update.png
[ "$(sum)" = "$NEW_SUM" ] || fail "the file changed again"
pass "the new version started by itself after the restart (took $(($(date +%s) - before)) s in all)"
app_stop

c sh -c "grep -i 'error\|warning\|is not a type\|unavailable\|undefined' /work/app.log" >"$WORK/problems" || true
[ -s "$WORK/problems" ] && { cat "$WORK/problems" >&2; fail "the app logged problems"; }
pass "the app logged no errors or warnings"
[ -n "${REMVANTA_E2E_SHOTS:-}" ] && docker cp -q "$NAME:/work/shots/." "$REMVANTA_E2E_SHOTS/"
echo "PASS: the AppImage runs without Qt installed and updates itself"
