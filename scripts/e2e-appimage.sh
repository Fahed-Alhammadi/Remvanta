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
BARE=$NAME-bare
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
    docker rm -fv "$NAME" "$BARE" >/dev/null 2>&1 || true
    docker volume rm "$BARE" >/dev/null 2>&1 || true
    rm -rf "$WORK"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$NAME" "$BARE" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/apps/desktop/src-tauri/Cargo.toml" | head -1)
# The newer one is built first, so the program left in the build volume is this version's.
# REMVANTA_E2E_BUILT=1 uses the two that were built before.
if [ "${REMVANTA_E2E_BUILT:-0}" != 1 ]; then
    REMVANTA_TEST_VERSION=99.0.0 sh "$ROOT/apps/desktop/package.sh" debug >"$WORK/package-new.log" 2>&1 || { tail -20 "$WORK/package-new.log" >&2; fail "the newer AppImage was not built"; }
    sh "$ROOT/apps/desktop/package.sh" debug >"$WORK/package.log" 2>&1 || { tail -20 "$WORK/package.log" >&2; fail "the AppImage was not built"; }
fi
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
    sh -c "cp /target/appimage/$OLD /out/app/Remvanta.AppImage && cp /target/appimage/$OLD /out/app/old.AppImage && cp /target/appimage/$NEW /out/feed/$NEW && chmod -R a+rwX /out/app /out/feed"
"$WORK/updatesign" sign -key "$WORK/test.pem" -public "$PUBLIC" -version 99.0.0 -notes "A test release." -out "$WORK/feed/latest.json" \
    "linux-$ARCH,appimage,http://127.0.0.1:$PORT/$NEW,$WORK/feed/$NEW"
NEW_SUM=$(sha256sum "$WORK/feed/$NEW" | cut -d' ' -f1)
chmod a+r "$WORK/feed/latest.json"

docker volume create "$BARE" >/dev/null # the socket of the screen, for a second machine
docker run -d --name "$NAME" -v "$WORK:/work" -v "$BARE:/tmp/.X11-unix" remvanta-appimage-test sh -c '
    mkdir -p /work/shots /work/run /work/state && chmod 700 /work/run
    Xvfb :7 -screen 0 1280x800x24 -nolisten tcp >/work/xvfb7.log 2>&1 &
    Xvfb :8 -screen 0 1280x800x24 -nolisten tcp -ac >/work/xvfb8.log 2>&1 &
    exec python3 -m http.server '"$PORT"' --bind 127.0.0.1 --directory /work/feed' >/dev/null
# shellcheck source=scripts/lib/screen.sh
. "$ROOT/scripts/lib/screen.sh"
for n in 7 8; do screen_ready "$NAME" ":$n" "/work/xvfb$n.log" || fail "the virtual screen :$n did not start"; done
c() { docker exec -e DISPLAY=:7 "$NAME" "$@"; }
# No FUSE in a container: the AppImage unpacks itself to run. It still knows its own file.
app_start() {
    c rm -f /work/page.txt
    docker exec -d -e DISPLAY=:7 -e LANG=C.UTF-8 -e XDG_RUNTIME_DIR=/work/run -e WEBKIT_DISABLE_COMPOSITING_MODE=1 \
        -e APPIMAGE_EXTRACT_AND_RUN=1 -e REMVANTA_STATE_DIR=/work/state -e REMVANTA_WINDOW_DUMP=/work/page.txt \
        -e REMVANTA_UPDATE_FEED="http://127.0.0.1:$PORT/latest.json" -e REMVANTA_UPDATE_KEY="$PUBLIC" -e REMVANTA_TRIAL_TEST=/work/run/trial-test \
        "$NAME" sh -c "/work/app/Remvanta.AppImage ${1:-} >> /work/app.log 2>&1"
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
# How the version that is tried behaves (hooks.rs), and how patient the one that tries is.
trial() { printf 'start 60\nreach 10\nsteady 3\n%s\n' "${1:-}" | docker exec -i "$NAME" sh -c 'cat > /work/run/trial-test'; }
trial
sum() { c sha256sum /work/app/Remvanta.AppImage | cut -d' ' -f1; }

# A machine with nothing of a desktop: no sound, font, X11 or graphics library, no font, no
# list of file kinds. Only the screen is lent to it, by the other container.
docker run -d --name "$BARE" -v "$WORK/app:/app:ro" -v "$BARE:/tmp/.X11-unix" debian:13-slim sleep infinity >/dev/null
bare() { docker exec -e DISPLAY=:8 -e APPIMAGE_EXTRACT_AND_RUN=1 -e REMVANTA_STATE_DIR=/root/state -e REMVANTA_WINDOW_DUMP=/root/page.txt "$BARE" "$@"; }
if bare sh -c 'ldconfig -p | grep -q -e libasound -e libfontconfig -e libX11'; then fail "the bare machine is not bare"; fi
SAID=$(bare /app/Remvanta.AppImage service-setup 'http://127.0.0.1#ABCD-EFGH' 2>&1) && fail "the service was set up on a machine without systemd: $SAID"
case "$SAID" in "The Remvanta service cannot run on this PC"*) ;; *) fail "service-setup did not say what the machine lacks: $SAID" ;; esac
[ "$(printf '%s\n' "$SAID" | wc -l)" = 1 ] || fail "service-setup said more than one message: $SAID"
if bare sh -c 'ls -d /opt/remvanta* /var/lib/remvanta* /etc/systemd/system/remvanta* 2>/dev/null' | grep .; then
    docker exec "$BARE" ls -la /var/lib/remvanta-dev >&2 || true
    fail "service-setup left something behind on a machine it cannot run on"
fi
bare sh -c 'mkdir -p -m 700 /root/run && exec env XDG_RUNTIME_DIR=/root/run /app/Remvanta.AppImage >/root/app.log 2>&1' &
i=0
until bare grep -qF "Your server's address" /root/page.txt 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || { bare tail -15 /root/app.log >&2; fail "the app's page did not appear on a machine without any desktop package"; }
    sleep 0.5
done
sleep 2
docker exec -e DISPLAY=:8 "$NAME" import -window root /work/shots/10-bare.png
# Letters are drawn: many shades between the text and its ground, not one flat colour.
[ "$(c identify -format '%k' /work/shots/10-bare.png)" -gt 40 ] || fail "the page on the bare machine is blank"
docker rm -fv "$BARE" >/dev/null
pass "on a machine without any desktop package the app opens its page, and service-setup says what is missing and changes nothing"

OLD_SUM=$(sum)
[ "$OLD_SUM" != "$NEW_SUM" ] || fail "the two AppImages are the same file"

app_start
id=$(window) || fail "the AppImage did not open a window on a machine without WebKitGTK"
page "Your server's address" || fail "the app's first page did not appear"
# This machine has libraries of its own: the package's spare copies stay out of the way.
# shellcheck disable=SC2016  # for the shell in the container
GIVEN=$(c sh -c 'for p in $(pgrep -x "remvanta|AppRun.wrapped"); do tr "\\0" "\\n" <"/proc/$p/environ"; done')
case "$GIVEN" in *GTK_EXE_PREFIX=*) ;; *) fail "what the starter gave the program could not be read" ;; esac
case "$GIVEN" in *remvanta/spare/libX11* | *remvanta/spare/libasound* | *remvanta/fonts.conf*) fail "the package uses its spare copies although the system has its own" ;; esac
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
    [ "$i" -le 90 ] || fail "the new version was not put in place"
    sleep 1
done
c test -x /work/app/Remvanta.AppImage || fail "the new file cannot be started"
pass "after Restart to update the AppImage file is the new version"
sleep 3
id=$(window) || fail "the new version did not start by itself"
page "Your server's address" || fail "the new version's first page did not appear"
press "$id" "Settings" || fail "the new version has no Settings"
page "Version 99.0.0" || fail "the version that started after the update is not 99.0.0"
page "This is the newest version." 60 || fail "the new version does not find itself to be the newest"
running || fail "the new version is not running"
[ "$(sum)" = "$NEW_SUM" ] || fail "the file changed again"
c import -window "$id" /work/shots/12-after-update.png
pass "the new version started by itself after the restart (took $(($(date +%s) - before)) s in all)"
app_stop

# A computer nobody sits at: the person turns on "Install updates without asking" and the
# waiting version goes in by itself. The app comes back as it was: with a window or without.
old_again() {
    app_stop
    c cp /work/app/old.AppImage /work/app/Remvanta.AppImage
    [ "$(sum)" = "$OLD_SUM" ] || fail "the old version could not be put back"
}
no_window() { [ -z "$(c xdotool search --onlyvisible --name '^Remvanta Dev$' 2>/dev/null)" ]; }
old_again
app_start
id=$(window) || fail "the old version did not start again"
press "$id" "Settings" || fail "no Settings"
page "Version 99.0.0 is ready." 80 || fail "the newer version was not downloaded again"
page "It restarts only when you say so." || fail "Settings does not say that the app waits for the person"
sleep 3
[ "$(sum)" = "$OLD_SUM" ] || fail "the app installed the version alone although its switch is off"
before=$(date +%s)
# Only what happens from here on counts: 99.0.0 has been started once already.
c sh -c ': > /work/state/logs/remvanta.log'
press "$id" "Install updates without asking" || fail "Settings has no switch for installing updates without asking"
i=0
until [ "$(sum)" = "$NEW_SUM" ]; do
    i=$((i + 1))
    [ "$i" -le 90 ] || fail "with the switch on the waiting version was not installed"
    sleep 1
done
i=0
until c grep -q "Remvanta 99.0.0 starting" /work/state/logs/remvanta.log && running; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the new version did not start by itself after installing alone"
    sleep 0.5
done
id=$(window) || fail "the window that was open is not there after an update nobody asked for"
running || fail "the new version stopped again"
sleep 3
c test ! -e /work/state/trial.json || fail "the new version did not forget that it was tried"
c test ! -e /work/state/trial || fail "the trial left its folder"
c grep -q "version 99.0.0 works on this computer" /work/state/logs/remvanta.log || fail "the version was installed without being tried"
press "$id" "Settings" || fail "no Settings"
page "Version 99.0.0" || fail "the version installed alone is not 99.0.0"
page "starts again by itself when nobody is connected" || fail "Settings does not say what the switch does, or forgot it"
pass "with its switch on the app installs the waiting version by itself and comes back with the window that was open (took $(($(date +%s) - before)) s)"

# The same with no window open, as on a computer nobody sits at.
old_again
app_start --background
i=0
until [ "$(sum)" = "$NEW_SUM" ]; do
    i=$((i + 1))
    [ "$i" -le 90 ] || fail "started without a window, the app did not install the waiting version"
    sleep 1
done
sleep 8
running || fail "the new version did not start by itself without a window"
no_window || fail "the app opened a window after an update nobody asked for"
app_stop
app_start
id=$(window) || fail "the app does not show its window when a person starts it afterwards"
pass "with no window open it comes back without one, and shows it when a person starts it"

# Broken versions. One ends at once, one never says anything. Neither gets in; the old one
# goes on, with nobody asked, and does not try the same version again right away.
for broken in "break exit" "break hang
start 8"; do
    old_again
    c rm -f /work/state/trial.json
    trial "$broken"
    c sh -c ': > /work/state/logs/remvanta.log'
    app_start
    i=0
    until c grep -q "99.0.0 does not work on this computer and is not installed" /work/state/logs/remvanta.log; do
        i=$((i + 1))
        [ "$i" -le 90 ] || fail "a broken version ($broken) was not found to be broken"
        sleep 1
    done
    sleep 12
    [ "$(sum)" = "$OLD_SUM" ] || fail "a broken version ($broken) was put in place"
    running || fail "the app did not go on after a broken version ($broken)"
    [ "$(c grep -c "trying version 99.0.0" /work/state/logs/remvanta.log)" = 1 ] || fail "a broken version ($broken) was tried again at once"
    c test ! -e /work/state/trial || fail "the trial of a broken version ($broken) left its folder"
done
pass "a version that ends at once or never starts is not installed, and the app goes on as before"
trial
id=$(window) || fail "the app does not show the window that was open before the trial"
press "$id" "Settings" || fail "no Settings"
page "Version 99.0.0 did not work on this computer" 80 || fail "Settings does not say that the version did not work"
c import -window "$id" /work/shots/13-did-not-work.png
press "$id" "Try it again" || fail "Settings does not let the person try again"
page "Checking that version 99.0.0 works on this computer" 20 || fail "Settings does not say that the version is being tried"
i=0
until [ "$(sum)" = "$NEW_SUM" ]; do
    i=$((i + 1))
    [ "$i" -le 90 ] || fail "the version was not installed when the person tried it again and it worked"
    sleep 1
done
pass "Settings says that the version did not work, and a person can try it again"
app_stop

[ -n "${REMVANTA_E2E_SHOTS:-}" ] && docker cp -q "$NAME:/work/shots/." "$REMVANTA_E2E_SHOTS/"
echo "PASS: the AppImage runs without WebKitGTK installed and updates itself, alone when allowed"
