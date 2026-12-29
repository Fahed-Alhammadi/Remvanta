#!/bin/sh
# Test of the app's icon in the tray of Linux desktops and of the panel it opens, in a container.
#
#   sh scripts/e2e-tray.sh
#
# A small program (lib/tray-stand-in.py) stands in for the desktop's tray:
#   1. KDE: the icon has no menu. A click with either button opens the panel, on the screen; another click or
#      Escape closes it; a double click opens the window, also as the very first click; Settings opens that page.
#   2. A tray that starts again gets the icon again.
#   3. GNOME: the icon has the short menu, whose first line says how the computer stands. Its lines work, Quit too.
#   4. Another desktop: the app runs with Tauri's icon.
#
# Needs: apps/desktop/build.sh. Starts the container remvanta-e2e-tray and removes it.
# REMVANTA_E2E_SHOTS=<folder> keeps the screenshots.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
A=remvanta-e2e-tray
APP=/target/debug/remvanta
cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        docker exec -e DISPLAY=:7 "$A" import -window root /work/shots/failed.png 2>/dev/null || true
        docker exec "$A" sh -c 'grep -v "Gtk-\|dbind" /work/app.log | tail -12 | cut -c1-400; tail -n 40 /work/page.txt.panel /work/page.txt' >&2 2>/dev/null || true
    fi
    if [ -n "${REMVANTA_E2E_SHOTS:-}" ]; then
        mkdir -p "$REMVANTA_E2E_SHOTS"
        docker cp -q "$A:/work/shots/." "$REMVANTA_E2E_SHOTS/" 2>/dev/null || true
    fi
    docker rm -fv "$A" >/dev/null 2>&1 || true
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$A" >/dev/null 2>&1 || true
fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
a() { docker exec -e DISPLAY=:7 "$A" "$@"; }

docker run -d --name "$A" --network none -v remvanta-desktop-target:/target:ro remvanta-desktop-build sh -c '
    mkdir -p /work/shots /work/run && chmod 700 /work/run
    Xvfb :7 -screen 0 1280x800x24 >/work/xvfb.log 2>&1 &
    sleep infinity' >/dev/null
a test -x "$APP" || fail "the desktop app is missing: run apps/desktop/build.sh"
docker cp -q "$ROOT/scripts/lib/tray-stand-in.py" "$A:/work/tray.py"
# shellcheck source=scripts/lib/screen.sh
. "$ROOT/scripts/lib/screen.sh"
screen_ready "$A" :7 /work/xvfb.log || fail "the virtual screen did not start"
# shellcheck source=scripts/lib/app-window.sh
. "$ROOT/scripts/lib/app-window.sh"
BUS=$(a sh -c 'dbus-daemon --session --fork --print-address' | head -1)
[ -n "$BUS" ] || fail "no message bus for the test"

tray() { docker exec -d -e DBUS_SESSION_BUS_ADDRESS="$BUS" "$A" sh -c 'echo $$ > /work/tray.pid; exec python3 /work/tray.py /work/items'; }
# The icon that came to the tray last, once there are this many.
item() {
    i=0
    # shellcheck disable=SC2016  # the container's shell expands this, not this one
    until [ "$(a sh -c 'cat /work/items 2>/dev/null | wc -l')" -ge "$1" ]; do
        i=$((i + 1))
        [ "$i" -le 60 ] || return 1
        sleep 0.25
    done
    a tail -1 /work/items
}
bus() { docker exec -e DBUS_SESSION_BUS_ADDRESS="$BUS" "$A" gdbus "$@"; }
# The clicks come from one command, so that two of them are as quick as a person's.
click() { # method, how often
    docker exec -e DBUS_SESSION_BUS_ADDRESS="$BUS" "$A" sh -c "n=0; while [ \$n -lt $2 ]; do n=\$((n + 1))
        gdbus call --session --dest $ITEM --object-path /StatusNotifierItem --method org.kde.StatusNotifierItem.$1 -- 1200 790 >/dev/null; done"
}
get() { bus call --session --dest "$ITEM" --object-path "$1" --method org.freedesktop.DBus.Properties.Get "$2" "$3"; }
shown() { a xdotool search --onlyvisible --name "^$1\$" >/dev/null 2>&1; }
gone() {
    i=0
    while shown "$1"; do
        i=$((i + 1))
        [ "$i" -le 20 ] || return 1
        sleep 0.25
    done
}
says() {
    i=0
    until a grep -qF "$1" /work/page.txt.panel 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le 40 ] || return 1
        sleep 0.25
    done
}
start() { APP_ARGS=--background; app_start -e DBUS_SESSION_BUS_ADDRESS="$BUS" -e XDG_CURRENT_DESKTOP="$1"; }
STATE=tray
tray

# ---------------------------------------------------------------- KDE
start KDE
ITEM=$(item 1) || fail "the icon did not come to the tray"
get /StatusNotifierItem org.kde.StatusNotifierItem Menu | grep -q /NO_DBUSMENU || fail "KDE would open a menu of its own"
shown "Remvanta menu" && fail "the panel came without a click"
click Activate 1
panel=$(window "Remvanta menu" 20) || fail "a click did not open the panel"
says "This computer is not added yet" || fail "the panel does not say how this computer stands"
sleep 1
spot=$(a xdotool getwindowgeometry --shell "$panel" | tr '\n' ' ')
eval "$(echo "$spot" | grep -o '\(X\|Y\|WIDTH\|HEIGHT\)=-\{0,1\}[0-9]*' | tr '\n' ' ')"
{ [ "$X" -ge 0 ] && [ $((X + WIDTH)) -le 1280 ] && [ "$Y" -ge 0 ] && [ $((Y + HEIGHT)) -le 800 ]; } || fail "the panel is not on the screen: $spot"
[ "$WIDTH" = 360 ] && [ "$HEIGHT" -lt 400 ] || fail "the panel has the wrong size: $spot"
shot "$panel" tray-kde
click Activate 1
gone "Remvanta menu" || fail "a click on the icon did not close the panel"
sleep 1
click ContextMenu 1
panel=$(window "Remvanta menu" 20) || fail "the right button did not open the panel"
a xdotool windowfocus --sync "$panel" key Escape
gone "Remvanta menu" || fail "Escape did not close the panel"
sleep 1
click Activate 1
panel=$(window "Remvanta menu" 20) || fail "the panel did not come again"
sleep 1
press "$panel" /work/page.txt.panel "Settings" || fail "the panel has no way to Settings"
window "Remvanta Dev" 20 >/dev/null || fail "Settings did not open the window"
page "Update automatically" || fail "the window does not show Settings"
gone "Remvanta menu" || fail "the panel stayed over the window"
app_stop
pass "on KDE both buttons open the panel, a click or Escape closes it, and Settings opens"

a rm -f /work/items
start KDE
ITEM=$(item 1) || fail "the icon did not come to the tray"
click Activate 2
window "Remvanta Dev" 20 >/dev/null || fail "a double click did not open the window"
sleep 2
shown "Remvanta menu" && fail "after a double click the panel came as well"
pass "a double click opens the window, also as the very first click"

# shellcheck disable=SC2016
a sh -c 'kill $(cat /work/tray.pid)'
sleep 0.5
tray
item 2 >/dev/null || fail "a tray that started again did not get the icon"
app_stop
pass "a tray that starts again gets the icon again"

# ---------------------------------------------------------------- GNOME
a rm -f /work/items
start ubuntu:GNOME
ITEM=$(item 1) || fail "the icon did not come to the tray"
get /StatusNotifierItem org.kde.StatusNotifierItem Menu | grep -q /MenuBar || fail "GNOME would hide an icon without a menu"
i=0
until menu=$(bus call --session --dest "$ITEM" --object-path /MenuBar --method com.canonical.dbusmenu.GetLayout -- 0 -1 '[]') && echo "$menu" | grep -q "This computer is not added yet"; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the menu does not say how this computer stands: $menu"
    sleep 0.25
done
for line in "Open Remvanta Dev" "Open the server" "Settings" "Quit Remvanta Dev"; do echo "$menu" | grep -q "$line" || fail "the menu has no line '$line': $menu"; done
choose() { bus call --session --dest "$ITEM" --object-path /MenuBar --method com.canonical.dbusmenu.Event -- "$1" clicked '<0>' 0 >/dev/null; }
choose 3
window "Remvanta Dev" 20 >/dev/null || fail "Open in the menu did not open the window"
choose 5
page "Update automatically" || fail "Settings in the menu did not open that page"
choose 7
i=0
# shellcheck disable=SC2016
while a sh -c 'kill -0 "$(cat /work/app.pid)" 2>/dev/null'; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "Quit in the menu did not stop the app"
    sleep 0.25
done
app_stop
pass "on GNOME the icon has the short menu, and its lines work"

# ---------------------------------------------------------------- another desktop
a rm -f /work/items
start XFCE
item 1 >/dev/null || fail "on another desktop no icon came to the tray"
a grep -q "no tray icon" /work/app.log && fail "on another desktop the app has no icon: $(a grep "no tray icon" /work/app.log)"
# shellcheck disable=SC2016
a sh -c 'kill -0 "$(cat /work/app.pid)"' || fail "on another desktop the app did not keep running"
app_stop
pass "on another desktop the app runs with the icon it had"
