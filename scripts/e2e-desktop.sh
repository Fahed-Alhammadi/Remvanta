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
#   4. Another computer asks to connect: the app asks in a window of its own, nothing is
#      shared before the answer, Allow is given with the keyboard, the banner shows, the
#      other computer receives this screen (view only), and the banner goes when it ends.
#   5. With the switch for connecting when nobody is here, the same happens with no
#      question, and the banner's Stop button ends the session.
#
# Needs: apps/desktop/build.sh, apps/linux/build.sh core (the test agent), the server
# image, Go.
# Starts the containers remvanta-e2e-desk, remvanta-e2e-desk-a and -b and the network
# remvanta-e2e-desk, publishes no ports, and removes all of it afterwards.
# REMVANTA_E2E_SHOTS=<folder> keeps the screenshots.
set -eu

IMAGE="${1:?usage: scripts/e2e-desktop.sh <image>}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-desk
A=remvanta-e2e-desk-a # the computer that runs the app
B=remvanta-e2e-desk-b # the other computer, which runs the test agent
APP=/target/debug/remvanta
AGENT=/target/debug/remvanta-agent
WORK=$(mktemp -d)

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        docker exec -e DISPLAY=:7 "$A" import -window root /work/shots/failed.png 2>/dev/null || true
        echo "---- the app's log" >&2
        docker exec "$A" sh -c 'grep -v "Gtk-\|dbind\|OpenH264" /work/app.log | tail -12 | cut -c1-400' >&2 2>/dev/null || true
        echo "---- the page" >&2
        docker exec "$A" sh -c 'cat /work/page.txt' >&2 2>/dev/null || true
        echo "---- the other computer" >&2
        docker exec "$B" sh -c 'grep -v OpenH264 /work/controller.log | tail -6 | cut -c1-400' >&2 2>/dev/null || true
    fi
    if [ -n "${REMVANTA_E2E_SHOTS:-}" ]; then
        mkdir -p "$REMVANTA_E2E_SHOTS"
        docker cp -q "$A:/work/shots/." "$REMVANTA_E2E_SHOTS/" 2>/dev/null || true
    fi
    docker rm -fv "$A" "$B" "$NAME" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$A" "$B" "$NAME" >/dev/null 2>&1 || true
docker network rm "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
a() { docker exec -e DISPLAY=:7 "$A" "$@"; }
b() { docker exec "$B" "$@"; }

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
docker run -d --name "$B" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sh -c 'mkdir -p /work && sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$B:/work/testowner"
b test -x "$AGENT" || fail "the test agent is missing: run apps/linux/build.sh core"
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

# ---------------------------------------------------------------- 4. the app is asked
APP_ID=$(a sed -n 's/.*"device_id": *"\([0-9a-f-]*\)".*/\1/p' /work/joined/identity.json)
b "$AGENT" --state /work/controller server "$URL" >/dev/null 2>&1
b "$AGENT" --state /work/controller enroll "$(owner code)" "Test controller" >/dev/null 2>&1 || fail "the controller could not enroll"
docker cp -q "$A:/work/owner.json" "$WORK/owner.json" && docker cp -q "$WORK/owner.json" "$B:/work/owner.json"
# The agent prints the page to open, the owner approves it.
docker exec -d "$B" sh -c "$AGENT --state /work/controller sign-in > /work/controller.signin 2>&1"
i=0
until b grep -q '^OPEN ' /work/controller.signin 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 100 ] || fail "no sign-in page was asked for"
    sleep 0.2
done
b /work/testowner -state /work/owner.json approve "$(b sed -n 's/^OPEN //p' /work/controller.signin)"
sleep 2

# With the switch for "nobody is here" off (a test option turns it off, as the switch on
# the page does), a connection is asked.
app_start -e REMVANTA_UNATTENDED=0
id=$(window "Remvanta Dev") || fail "the app did not open its window"
page "This computer is added" || fail "the page does not show this computer"
# The server learns of the switch with the app's next report. Until then it still starts
# the session as one where nobody is asked, and the app refuses that: try again.
tries=0 # window() uses i
while :; do
    docker exec -d "$B" sh -c "$AGENT --state /work/controller connect $APP_ID --control --frames 150 > /work/controller.log 2>&1"
    if question=$(window "Connection request" 16); then break; fi
    b grep -q 'unattended_refused' /work/controller.log || fail "the app did not ask before sharing"
    tries=$((tries + 1))
    [ "$tries" -le 6 ] || fail "the server never learned that the switch is off"
done
sleep 1.5
shot "$question" 03-request
b grep -q '"state":"connected"' /work/controller.log && fail "the session connected before anyone answered"
pass "the app asks in a window of its own, and nothing is shared before the answer"
# Decline has the keyboard. One Tab reaches Allow; control stays off unless it is ticked.
a xdotool windowfocus --sync "$question" key Tab key space
banner=$(window "Remvanta sharing banner" 40) || fail "no banner while the computer is shared"
a xdotool search --onlyvisible --name '^Connection request$' >/dev/null 2>&1 && fail "the question stayed open after the answer"
sleep 1
a import -window root -crop 1280x400+0+0 +repage /work/shots/04-banner.png
i=0
until b grep -q '"result":"frames"' /work/controller.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 120 ] || fail "the controller did not receive the app's screen"
    sleep 0.5
done
connected=$(b grep '"state":"connected"' /work/controller.log | tail -1)
echo "$connected" | grep -q '"width":1280,"height":800' || fail "the picture is not the app's screen: $connected"
echo "$connected" | grep -q '"capabilities":\["view"\]' || fail "the session allows more than was answered: $connected"
pass "after Allow the banner shows and the controller receives the screen, view only"
sleep 3
a xdotool search --onlyvisible --name '^Remvanta sharing banner$' >/dev/null 2>&1 && fail "the banner is still there after the session ended"
pass "the banner goes away when the session ends"
app_stop

# ---------------------------------------------------------------- 5. nobody is asked, and Stop
# The switch is on again (a person gets a confirmation first), the policy of a new server
# allows it, and the owner signed in with two steps.
app_start -e REMVANTA_UNATTENDED=1
window "Remvanta Dev" >/dev/null || fail "the app did not open its window"
page "On. The people in this computer" || fail "the page does not say that the switch is on"
# Asked for by name, so that the server refuses until it has learned of the switch.
tries=0
while :; do
    docker exec -d "$B" sh -c "$AGENT --state /work/controller connect $APP_ID --unattended --frames 100000 > /work/unattended.log 2>&1"
    if banner=$(window "Remvanta sharing banner" 16); then break; fi
    tries=$((tries + 1))
    [ "$tries" -le 6 ] || fail "the session with nobody asked did not start: $(b grep -v '"event":"state"' /work/unattended.log | tail -2 | cut -c1-300)"
done
a xdotool search --onlyvisible --name '^Connection request$' >/dev/null 2>&1 && fail "the app asked although connecting when nobody is here is on"
i=0
until b grep -q '"state":"connected"' /work/unattended.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the controller did not connect with nobody asked"
    sleep 0.5
done
b grep '"state":"connected"' /work/unattended.log | tail -1 | grep -q '"unattended":true' || fail "the session is not marked unattended"
pass "with the switch on, a controller connects without a question, and the banner still shows"
# Stop is at the right end of the banner, in the middle of its height. (A bare X server
# has no window manager, and the window comes out taller there than on a desktop.)
height=$(a xdotool getwindowgeometry --shell "$banner" | sed -n 's/^HEIGHT=//p')
a xdotool mousemove --window "$banner" 478 $((height / 2)) click 1
i=0
until b grep -q '"state":"ended"' /work/unattended.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "Stop on the banner did not end the session"
    sleep 0.5
done
sleep 1
a xdotool search --onlyvisible --name '^Remvanta sharing banner$' >/dev/null 2>&1 && fail "the banner is still there after Stop"
app_stop
pass "Stop on the banner ends the session, and the banner goes"

echo "PASS: the desktop app"
