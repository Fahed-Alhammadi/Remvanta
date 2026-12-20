#!/bin/sh
# Runs the AppImage of the desktop app on a machine that has no WebKitGTK and no GTK, and
# takes it through a whole update: it finds a newer version, downloads and checks it,
# offers the restart, and after "Restart to update" the new version is the one running.
#
#   sh scripts/e2e-appimage.sh
#
# Needs Docker, Go and openssl. Builds two development AppImages (this version, and one
# that says it is 99.0.0) with apps/desktop/package.sh, which takes a while the first time.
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
        echo "---- the app's log"
        docker exec "$NAME" sh -c 'tail -15 /work/app.log' 2>/dev/null || true
        echo "---- the page"
        docker exec "$NAME" sh -c 'cat /work/page.txt' 2>/dev/null || true
        [ -n "${REMVANTA_E2E_SHOTS:-}" ] && docker exec -e DISPLAY=:7 "$NAME" import -window root /work/shots/failed.png 2>/dev/null \
            && docker cp -q "$NAME:/work/shots/." "$REMVANTA_E2E_SHOTS/" 2>/dev/null
    fi
    # What the container wrote belongs to its user: it removes it itself.
    docker exec "$NAME" sh -c 'rm -rf /work/state /work/app /work/feed /work/shots /work/run /work/*.log /work/page.txt' >/dev/null 2>&1 || true
    docker rm -fv "$NAME" >/dev/null 2>&1 || true
    rm -rf "$WORK"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/apps/desktop/src-tauri/Cargo.toml" | head -1)
# The newer one is built first, so the program left in the build volume is this version's.
REMVANTA_TEST_VERSION=99.0.0 sh "$ROOT/apps/desktop/package.sh" debug >"$WORK/package-new.log" 2>&1 || { tail -20 "$WORK/package-new.log" >&2; fail "the newer AppImage was not built"; }
sh "$ROOT/apps/desktop/package.sh" debug >"$WORK/package.log" 2>&1 || { tail -20 "$WORK/package.log" >&2; fail "the AppImage was not built"; }
docker build -q -t remvanta-appimage-test -f "$ROOT/scripts/lib/appimage-test.Dockerfile" "$ROOT/scripts/lib" >/dev/null

gobuild "$WORK/updatesign" ./cmd/remvanta-updatesign
openssl genpkey -algorithm ed25519 -out "$WORK/test.pem" 2>/dev/null
PUBLIC=$("$WORK/updatesign" public -key "$WORK/test.pem")

ARCH=$(docker version --format '{{.Server.Arch}}' | sed 's/amd64/x86_64/; s/arm64/aarch64/')
OLD="Remvanta-Dev-$VERSION-$ARCH.AppImage"
NEW="Remvanta-Dev-99.0.0-$ARCH.AppImage"
mkdir -p "$WORK/feed" "$WORK/app"
chmod -R a+rwX "$WORK" # the containers write here as their own user
docker run --rm -v remvanta-desktop-target:/target:ro -v "$WORK":/out remvanta-desktop-build \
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
c() { docker exec -e DISPLAY=:7 "$NAME" "$@"; }
# No FUSE in a container: the AppImage unpacks itself to run. It still knows its own file.
app_start() {
    c rm -f /work/page.txt
    docker exec -d -e DISPLAY=:7 -e LANG=C.UTF-8 -e XDG_RUNTIME_DIR=/work/run -e WEBKIT_DISABLE_COMPOSITING_MODE=1 \
        -e APPIMAGE_EXTRACT_AND_RUN=1 -e REMVANTA_STATE_DIR=/work/state -e REMVANTA_WINDOW_DUMP=/work/page.txt \
        -e REMVANTA_UPDATE_FEED="http://127.0.0.1:$PORT/latest.json" -e REMVANTA_UPDATE_KEY="$PUBLIC" \
        "$NAME" sh -c '/work/app/Remvanta.AppImage >> /work/app.log 2>&1'
}
# Inside the AppImage the program is called remvanta or AppRun.wrapped, as the packager
# made it. The container holds nothing else.
running() { c pgrep -x 'remvanta|AppRun.wrapped' >/dev/null; }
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
page() { # text, tries
    i=0
    until c grep -qF "$1" /work/page.txt 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le "${2:-40}" ] || return 1
        sleep 0.5
    done
}
# Clicks the control with this name, where the page says it is, turning the wheel first
# when it is outside what the window shows.
press() { # window, name
    i=0
    while :; do
        spot=$(c sed -n "s/^control \"$2\" \(-\{0,1\}[0-9]*\) \(-\{0,1\}[0-9]*\)\$/\1 \2/p" /work/page.txt 2>/dev/null | head -1)
        i=$((i + 1))
        [ "$i" -le 30 ] || return 1
        if [ -n "$spot" ]; then
            tall=$(c xdotool getwindowgeometry "$1" | sed -n 's/.*Geometry: [0-9]*x\([0-9]*\).*/\1/p')
            if [ "${spot#* }" -gt "$((tall - 12))" ]; then
                c xdotool mousemove --window "$1" 300 300 click 5 click 5
            elif [ "${spot#* }" -lt 12 ]; then
                c xdotool mousemove --window "$1" 300 300 click 4 click 4
            else
                break
            fi
            sleep 1
            continue
        fi
        sleep 0.5
    done
    # shellcheck disable=SC2086  # two numbers
    c xdotool mousemove --window "$1" $spot click 1
}
sum() { c sha256sum /work/app/Remvanta.AppImage | cut -d' ' -f1; }
OLD_SUM=$(sum)
[ "$OLD_SUM" != "$NEW_SUM" ] || fail "the two AppImages are the same file"

app_start
id=$(window) || fail "the AppImage did not open a window on a machine without WebKitGTK"
page "Line from the console" || fail "the app's first page did not appear"
press "$id" "Settings" || fail "a copy that is not added yet has no Settings"
page "Version $VERSION" || fail "the old version does not say it is $VERSION"
pass "the AppImage starts on a machine without WebKitGTK, and Settings is there before a computer is added"

page "Version 99.0.0 is ready." 80 || fail "the newer version was not found and downloaded by itself"
[ "$(sum)" = "$OLD_SUM" ] || fail "the app replaced itself without being asked"
running || fail "the app is not running any more"
sleep 1
c import -window "$id" /work/shots/11-restart-to-update.png
pass "a newer version was downloaded and the app did not restart or replace itself unasked"

press "$id" "About Remvanta Dev" || fail "Settings has no About row"
press "$id" "Third-party licenses" || fail "the package has no third-party licenses in About"
page "libwebrtc" || fail "the licenses do not name libwebrtc"
page "WebKitGTK" || fail "the licenses do not name the libraries inside the package"
c grep -q "^react " /work/page.txt || fail "the licenses do not name the packages in the pages"
press "$id" "Back to About" || fail "there is no way back"
press "$id" "Back to Settings" || fail "there is no way back"
pass "About in the package shows the licenses of what is inside it"

before=$(date +%s)
press "$id" "Restart to update" || fail "Settings does not offer the restart"
i=0
until [ "$(sum)" = "$NEW_SUM" ]; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the new version was not put in place"
    sleep 1
done
c test -x /work/app/Remvanta.AppImage || fail "the new file cannot be started"
pass "after Restart to update the AppImage file is the new version"
sleep 3
id=$(window) || fail "the new version did not start by itself"
page "Line from the console" || fail "the new version's first page did not appear"
press "$id" "Settings" || fail "the new version has no Settings"
page "Version 99.0.0" || fail "the version that started after the update is not 99.0.0"
page "This is the newest version." 60 || fail "the new version does not find itself to be the newest"
running || fail "the new version is not running"
[ "$(sum)" = "$NEW_SUM" ] || fail "the file changed again"
c import -window "$id" /work/shots/12-after-update.png
pass "the new version started by itself after the restart (took $(($(date +%s) - before)) s in all)"
app_stop

[ -n "${REMVANTA_E2E_SHOTS:-}" ] && docker cp -q "$NAME:/work/shots/." "$REMVANTA_E2E_SHOTS/"
echo "PASS: the AppImage runs without WebKitGTK installed and updates itself"
