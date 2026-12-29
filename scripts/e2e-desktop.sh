#!/bin/sh
# End-to-end test of the desktop app (Tauri), in containers, on a virtual X11 screen.
#
#   sh scripts/e2e-desktop.sh remvanta:test
#
# So far:
#   1. A first start shows the page that asks for the server's address.
#   2. The address is typed with the keyboard and Enter is pressed: the app shows the code
#      the server shows, and once accepted this computer is added, with access turned on.
#   3. Started again, the app still knows the computer and no longer asks.
#   4. Another computer asks to connect: the app asks in a window of its own, nothing is
#      shared before the answer, Allow is given with the keyboard, the banner shows, the
#      other computer receives this screen (view only), and the banner goes when it ends.
#   5. With the switch for connecting when nobody is here, the same happens with no
#      question, and the banner's Stop button ends the session. The panel of the tray icon
#      names who is connected, its Stop ends them too, and its switch turns access off and on.
#   6. Used from far, the pointer, a click and a key arrive on this computer's screen and
#      clipboard text goes both ways. The switch in the window turns access off and on. A
#      person's sign-in that an older version kept is ended, here and on the server.
#   7. Once added, the app registers itself to start when its user signs in (a
#      development build only when the test asks, under its own name). Started with
#      --background it shows no window and still serves. Started a second time, the
#      second copy leaves and the first one shows its window.
#   8. Settings and About: the switch for starting with the computer removes the entry and
#      is remembered; About shows the version, the license and what is new. Updates, against a feed and a key made for this run: a new version is found,
#      downloaded in the background and put in place only after "Restart to update"; with
#      the switch off nothing is looked for until asked; a changed download and a release
#      this app's own key did not sign are refused. A computer its group may use when nobody
#      is here installs the version by itself; one whose person said no waits for them.
#
# Needs: apps/desktop/build.sh, core/build.sh (the test agent), the server
# image, Go and openssl. It never reads Keys/.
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
URL="http://remvanta.home:8080" # a name on the test's own network

docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" --network-alias remvanta.home \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$NAME" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
docker run -d --name "$A" --hostname study-pc --network "$NAME" -v remvanta-desktop-target:/target:ro remvanta-desktop-build sh -c '
    mkdir -p /work/shots /work/run && chmod 700 /work/run
    Xvfb :7 -screen 0 1280x800x24 >/work/xvfb.log 2>&1 &
    sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$A:/work/testowner"
docker run -d --name "$B" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sh -c 'mkdir -p /work && sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$B:/work/testowner"
b test -x "$AGENT" || fail "the test agent is missing: run core/build.sh"
docker cp -q "$B:$AGENT" "$WORK/agent" && docker cp -q "$WORK/agent" "$A:/work/agent"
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

# shellcheck source=scripts/lib/screen.sh
. "$ROOT/scripts/lib/screen.sh"
screen_ready "$A" :7 /work/xvfb.log || fail "the virtual screen did not start"
# shellcheck source=scripts/lib/app-window.sh
. "$ROOT/scripts/lib/app-window.sh"

# ---------------------------------------------------------------- a first start
STATE=joined
app_start
id=$(window "Remvanta Dev") || fail "the app did not open its window"
page "Your server's address" || fail "the first page does not ask for the server's address"
shot "$id" 01-first-page
pass "the app starts and asks for the server's address"

# ---------------------------------------------------------------- the app asks, the owner accepts
# The field has the keyboard when the page opens.
a xdotool windowfocus --sync "$id"
a xdotool type --delay 5 "$URL"
a xdotool key Return
page "Waiting for you to accept" || fail "the app does not say that it waits"
page "same code" || fail "the app shows no code"
shot "$id" 01b-waiting
if [ -n "${REMVANTA_E2E_SHOTS:-}" ]; then
    # The same request on the web page, for the README: both pictures show one code.
    docker cp -q "$A:/work/owner.json" "$WORK/owner.json"
    cp "$ROOT/scripts/lib/accept-picture.mjs" "$WORK/accept-picture.mjs"
    PLAYWRIGHT=$(sed -n 's/.*"@playwright\/test": *"\([^"]*\)".*/\1/p' "$ROOT/apps/console/package.json")
    docker run --rm --network "$NAME" -v "$WORK":/w -e URL="$URL" -e OWNER=/w/owner.json -e PASSWORD="$PASSWORD" -e FILE=/t/22-accept.png \
        "mcr.microsoft.com/playwright:v$PLAYWRIGHT-noble" sh -c "mkdir /t && cd /t && npm init -y >/dev/null && npm install playwright@$PLAYWRIGHT >/dev/null 2>&1 &&
            cp /w/accept-picture.mjs . && timeout 100 node accept-picture.mjs >&2 && cat 22-accept.png" >"$WORK/22-accept.png" || fail "no picture of the request on the web page"
    docker cp -q "$WORK/22-accept.png" "$A:/work/shots/22-accept.png"
fi
CODE=$(owner accept) || fail "the app did not ask the server"
# Without https the person at the app has the last word, with the same code in front of them.
page "Did you accept" || fail "without https the app does not ask again"
page "$CODE" || fail "the app shows another code than the server ($CODE)"
! a grep -q '"device_id": *"' /work/joined/identity.json 2>/dev/null || fail "the app believed the server before the person did"
press "$id" /work/page.txt "Yes, the same code" || fail "the app has no button to confirm"
i=0
until a grep -q '"device_id": *"[0-9a-f-]\{36\}"' /work/joined/identity.json 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the accepted computer was not added"
    sleep 0.5
done
# The switch is written a moment after the computer was added.
i=0
until a grep -q '"unattended": *true' /work/joined/identity.json || [ "$i" -ge 20 ]; do
    i=$((i + 1))
    sleep 0.5
done
a grep -q '"unattended": *true' /work/joined/identity.json || fail "being accepted did not turn on the switch for connecting when nobody is here"
page "study-pc is connected to remvanta.home" || fail "the window does not say that this computer is connected"
shot "$id" 02-added
app_stop
pass "the app asks, shows the code the server shows, is added once it is accepted, and turns its switch on"

# ---------------------------------------------------------------- started again
app_start
window "Remvanta Dev" >/dev/null || fail "the app did not open its window again"
page "study-pc is connected to remvanta.home" || fail "after a restart the app no longer knows this computer"
a grep -q "Your server's address" /work/page.txt && fail "after a restart the app asks for the server again"
app_stop
pass "started again, the app still knows this computer"

# ---------------------------------------------------------------- 4. the app is asked
APP_ID=$(a sed -n 's/.*"device_id": *"\([0-9a-f-]*\)".*/\1/p' /work/joined/identity.json)
b "$AGENT" --state /work/controller server "$URL" >/dev/null 2>&1
b "$AGENT" --state /work/controller enroll "$(owner code)" "Office PC" >/dev/null 2>&1 || fail "the controller could not enroll"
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
page "is connected to" || fail "the window does not show this computer"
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
a rm -f /work/quit
app_start -e REMVANTA_UNATTENDED=1 -e REMVANTA_QUIT_FILE=/work/quit -e REMVANTA_PANEL=open -e REMVANTA_PANEL_STAY=1
window "Remvanta Dev" >/dev/null || fail "the app did not open its window"
page "is connected to" || fail "the window does not show this computer"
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
pass "Stop on the banner ends the session, and the banner goes"

# The same from the panel.
panel_says() {
    i=0
    until a grep -qF "$1" /work/page.txt.panel 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le "${2:-60}" ] || return 1
        sleep 0.5
    done
}
panel=$(window "Remvanta menu") || fail "the panel did not open"
docker exec -d "$B" sh -c "$AGENT --state /work/controller connect $APP_ID --unattended --frames 100000 > /work/panel.log 2>&1"
panel_says "Somebody is using this computer" || fail "the panel does not say that somebody is connected"
panel_says 'control "Stop"' || fail "the panel has no Stop"
sleep 1
shot "$panel" 05-panel-used
press "$panel" /work/page.txt.panel "Stop" || fail "Stop in the panel cannot be pressed"
i=0
until b grep -q '"state":"ended"' /work/panel.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "Stop in the panel did not end the session"
    sleep 0.5
done
panel_says "It can be used with nobody here" || fail "the panel still names somebody after Stop"
sleep 1
shot "$panel" 05-panel
unattended() { # true or false
    i=0
    until a grep -q "\"unattended\": *$1" /work/joined/identity.json; do
        i=$((i + 1))
        [ "$i" -le 40 ] || return 1
        sleep 0.25
    done
}
press "$panel" /work/page.txt.panel "Access on" || fail "the panel has no switch for access"
unattended false || fail "the panel did not turn access off"
press "$panel" /work/page.txt.panel "Access off" || fail "the panel does not show that access is off"
panel_says "Allow access?" || fail "the panel does not ask before it turns access on"
unattended false || fail "access was on before the answer"
shot "$panel" 05-panel-question
press "$panel" /work/page.txt.panel "Allow access" || fail "the question has no button"
unattended true || fail "the panel did not turn access on"
pass "the panel names who is connected, its Stop ends the session, and its switch asks before it turns access on"
sleep 4 # the server hears of the switch with the next report

# Quit while someone is connected (the file stands in for Quit in the tray menu): the app
# must stop, and the other computer must hear that the session is over.
docker exec -d "$B" sh -c "$AGENT --state /work/controller connect $APP_ID --frames 100000 > /work/quit.log 2>&1"
i=0
until b grep -q '"state":"connected"' /work/quit.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the controller did not connect again: $(b grep -v '"event":"state"' /work/quit.log | tail -2 | cut -c1-300)"
    sleep 0.5
done
a touch /work/quit
i=0
# shellcheck disable=SC2016  # the container's shell expands this, not this one
while a sh -c 'kill -0 "$(cat /work/app.pid)" 2>/dev/null'; do
    i=$((i + 1))
    [ "$i" -le 30 ] || fail "Quit while someone is connected did not stop the app"
    sleep 0.5
done
i=0
until b grep -q '"state":"ended"' /work/quit.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the other computer did not hear that the app was quit"
    sleep 0.5
done
app_stop
pass "Quit while someone is connected stops the app, and the other computer is told"

# ---------------------------------------------------------------- 6. used from far
# Control, with nobody asked: the pointer, a click and a key arrive on this app's screen, and clipboard
# text goes both ways. The clipboard is a file in this test. The click is beside the app's own window.
owner allow view control clipboard
docker exec -d -e DISPLAY=:7 "$A" sh -c 'xev -root -event keyboard -event button > /work/xev.log 2>&1'
a sh -c 'printf "from this computer" > /work/app.clip'
b sh -c 'printf "from far" > /work/far.clip'
app_start -e REMVANTA_UNATTENDED=1 -e REMVANTA_CLIPBOARD_FILE=/work/app.clip
window "Remvanta Dev" >/dev/null || fail "the app did not open its window"
page "is connected to" || fail "the app is not connected"
from_far() { # log, options
    log=$1
    shift
    tries=0
    until b timeout 60 "$AGENT" --state /work/controller connect "$APP_ID" --unattended "$@" >"$WORK/$log" 2>&1; do
        tries=$((tries + 1))
        [ "$tries" -le 5 ] || fail "the computer could not be used from far: $(grep -v '"event":"state"' "$WORK/$log" | tail -2 | cut -c1-300)"
        sleep 2
    done
}
from_far use.log --control --keys "click:0.75:0.5,wait:500,KeyA,wait:1000" --frames 5
after=$(a xdotool getmouselocation --shell | tr '\n' ' ')
echo "    pointer on this app's screen: $after"
x=$(echo "$after" | sed -n 's/.*X=\([0-9]*\).*/\1/p')
y=$(echo "$after" | sed -n 's/.*Y=\([0-9]*\).*/\1/p')
[ "$x" -ge 954 ] && [ "$x" -le 966 ] && [ "$y" -ge 394 ] && [ "$y" -le 406 ] || fail "the pointer is not where it was sent"
a cat /work/xev.log >"$WORK/xev.log"
grep -A3 'KeyPress' "$WORK/xev.log" | grep -q 'keycode 38 ' || fail "the key did not arrive as the A key"
[ "$(grep -c 'KeyPress' "$WORK/xev.log" || true)" = "$(grep -c 'KeyRelease' "$WORK/xev.log" || true)" ] || fail "a key was left held down"
pass "used from far, the pointer and the A key arrive on this computer, and nothing is left held down"
from_far fetch.log --frames 5 --clipboard-file /work/far.clip --clipboard-fetch
[ "$(b cat /work/far.clip)" = "from this computer" ] || fail "this computer's clipboard text did not arrive"
sleep 1.5
b sh -c 'printf "from far" > /work/far.clip'
from_far send.log --frames 5 --clipboard-file /work/far.clip --clipboard-send
[ "$(a cat /work/app.clip)" = "from far" ] || fail "the clipboard text from far did not arrive"
app_stop
pass "clipboard text goes both ways"

# The switch in the window: off, and nobody gets in without a yes from here.
app_start
id=$(window "Remvanta Dev") || fail "the app did not open its window"
page 'control "Allow access to this computer"' || fail "the window has no switch for access"
press "$id" /work/page.txt "Allow access to this computer" || fail "the switch cannot be pressed"
i=0
until a grep -q '"unattended": *false' /work/joined/identity.json; do
    i=$((i + 1))
    [ "$i" -le 20 ] || fail "the switch did not turn access off"
    sleep 0.5
done
sleep 2
if b timeout 30 "$AGENT" --state /work/controller connect "$APP_ID" --unattended --frames 1 >"$WORK/off.log" 2>&1; then fail "somebody got in although access is off"; fi
press "$id" /work/page.txt "Allow access to this computer" || fail "the switch cannot be pressed"
i=0
until a grep -q '"unattended": *true' /work/joined/identity.json; do
    # Turning it on is asked once more.
    a grep -q '^control "Allow access" ' /work/page.txt && press "$id" /work/page.txt "Allow access"
    i=$((i + 1))
    [ "$i" -le 20 ] || fail "the switch did not turn access on again"
    sleep 0.5
done
app_stop
pass "the switch in the window turns access off and on"

# A sign-in of a person that an older version kept is ended, here and on the server.
docker exec -d "$A" sh -c "/work/agent --state /work/joined sign-in > /work/app.signin 2>&1"
i=0
until a grep -q '^OPEN ' /work/app.signin 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 100 ] || fail "no sign-in page was asked for"
    sleep 0.2
done
owner approve "$(a sed -n 's/^OPEN //p' /work/app.signin)"
i=0
until a test -s /work/joined/refresh.token; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the test could not sign a person in"
    sleep 0.5
done
sleep 1
app_start
i=0
while a test -e /work/joined/refresh.token; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the app kept the sign-in of a person"
    sleep 0.5
done
owner audit auth.app_signed_out | grep -q . || fail "the server was not told that the sign-in is over"
page "is connected to" || fail "signing the person out took this computer off its server"
app_stop
pass "a person's sign-in left by an older version is ended, and the computer stays connected"

# ---------------------------------------------------------------- 7. starting with the computer
# A development build registers nothing: the place is shared with an installed Remvanta.
# The test turns it on for this build, under the build's own name, in this container only.
ENTRY=/work/config/autostart/remvanta-dev.desktop
app_start -e XDG_CONFIG_HOME=/work/config
id=$(window "Remvanta Dev") || fail "the app did not open its window"
page "is connected to" || fail "the app no longer knows this computer"
a test ! -e /work/config/autostart || fail "a development build registered itself to start with the computer"
app_stop
app_start -e XDG_CONFIG_HOME=/work/config -e REMVANTA_AUTOSTART_TEST=1
window "Remvanta Dev" >/dev/null || fail "the app did not open its window"
i=0
until a test -f "$ENTRY" 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 20 ] || fail "the app did not register itself to start with the computer"
    sleep 0.5
done
a grep -q '^Type=Application$' "$ENTRY" || fail "the entry is not an application entry: $(a cat "$ENTRY")"
a grep -q "^Exec=$APP --background\$" "$ENTRY" || fail "the entry does not start the app in the background: $(a cat "$ENTRY")"
app_stop
a test -f "$ENTRY" || fail "the entry went away when the app was closed"
pass "once added, the app registers itself to start with the computer, and a development build does so only when asked"

# In the background, as the entry starts it: no window, and the computer is reachable.
# One running copy is kept through the session's message bus, so the test starts one.
BUS=$(a sh -c 'dbus-daemon --session --fork --print-address' | head -1)
[ -n "$BUS" ] || fail "no message bus for the test"
APP_ARGS=--background
app_start -e DBUS_SESSION_BUS_ADDRESS="$BUS"
APP_ARGS=
sleep 5
a xdotool search --onlyvisible --name '^Remvanta Dev$' >/dev/null 2>&1 && fail "started in the background, the app showed its window"
# shellcheck disable=SC2016
a sh -c 'kill -0 "$(cat /work/app.pid)"' || fail "started in the background, the app did not keep running"
tries=0
while :; do
    docker exec -d "$B" sh -c "$AGENT --state /work/controller connect $APP_ID --unattended --frames 20 > /work/background.log 2>&1"
    sleep 6
    b grep -q '"result":"frames"' /work/background.log 2>/dev/null && break
    tries=$((tries + 1))
    [ "$tries" -le 6 ] || fail "the app in the background could not be reached: $(b grep -v '"event":"state"' /work/background.log | tail -2 | cut -c1-300)"
done
pass "started in the background the app shows no window, and the computer is reached with nobody there"

# A second start: that copy leaves, and the first one shows its window.
docker exec -d -e DISPLAY=:7 -e LANG=C.UTF-8 -e XDG_RUNTIME_DIR=/work/run -e WEBKIT_DISABLE_COMPOSITING_MODE=1 -e DBUS_SESSION_BUS_ADDRESS="$BUS" \
    -e REMVANTA_STATE_DIR="/work/$STATE" "$A" sh -c "$APP > /work/second.log 2>&1; echo \$? > /work/second.exit"
i=0
until a test -s /work/second.exit 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the second copy of the app kept running"
    sleep 0.5
done
[ "$(a cat /work/second.exit)" = 0 ] || fail "the second copy did not leave cleanly: $(a cat /work/second.exit) $(a tail -2 /work/second.log)"
window "Remvanta Dev" 20 >/dev/null || fail "the first copy did not show its window when the app was started again"
# shellcheck disable=SC2016
a sh -c 'kill -0 "$(cat /work/app.pid)"' || fail "the first copy is gone"
app_stop
pass "started a second time, the second copy leaves and the first one shows its window"

# ---------------------------------------------------------------- 8. Settings, About, updates
settings() { page 'control "Settings"' && press "$id" /work/page.txt "Settings"; }
app_start -e XDG_CONFIG_HOME=/work/config -e REMVANTA_AUTOSTART_TEST=1
id=$(window "Remvanta Dev") || fail "the app did not open its window"
settings || fail "the app has no Settings page"
SWITCH="Start Remvanta Dev when I sign in to this computer"
page "$SWITCH" || fail "Settings does not offer to start with the computer"
a test -f "$ENTRY" || fail "the entry is not there although the switch is on"
press "$id" /work/page.txt "$SWITCH" || fail "the switch cannot be pressed"
i=0
while a test -e "$ENTRY"; do
    i=$((i + 1))
    [ "$i" -le 20 ] || fail "turning the switch off left the entry in place"
    sleep 0.5
done
page "Off: after a restart nobody can connect" || fail "Settings does not say what turning it off means"
app_stop
app_start -e XDG_CONFIG_HOME=/work/config -e REMVANTA_AUTOSTART_TEST=1
id=$(window "Remvanta Dev") || fail "the app did not open its window"
settings || fail "the app has no Settings page"
page "Off: after a restart nobody can connect" || fail "the switch was not remembered"
a test ! -e "$ENTRY" || fail "the switch was not remembered: the entry came back"
press "$id" /work/page.txt "$SWITCH" || fail "the switch cannot be pressed"
i=0
until a test -f "$ENTRY"; do
    i=$((i + 1))
    [ "$i" -le 20 ] || fail "turning the switch on again did not bring the entry back"
    sleep 0.5
done
pass "the switch for starting with the computer removes the entry, is remembered, and brings it back"

# The page moves when the line under the switch goes: wait for that before the next press.
i=0
while a grep -q "Off: after a restart" /work/page.txt; do
    i=$((i + 1))
    [ "$i" -le 20 ] || fail "the line about the switch being off stayed although it is on"
    sleep 0.5
done
sleep 1
a grep -q "newest version" /work/page.txt && fail "a development build asked the real update feed by itself"

press "$id" /work/page.txt "About Remvanta Dev" || fail "Settings has no About row"
page "Developed by Fahed Alhammadi" || fail "About does not name the developer"
page "Version $(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/apps/desktop/src-tauri/Cargo.toml" | head -1)" || fail "About does not show this build's version"
sleep 1
shot "$id" 10-about
press "$id" /work/page.txt "Software license" || fail "About has no license row"
page "Permission is hereby granted" || fail "the license text is not in the app"
press "$id" /work/page.txt "Back to About" || fail "there is no way back (Back to About)"
press "$id" /work/page.txt "What's new" || fail "About has no What's new row"
page "0.3.0 (2026-12-20)" || fail "What's new does not show the changelog"
a grep -q "Nothing yet" /work/page.txt && fail "What's new shows the empty Unreleased part"
page 'control "Closing port 3478, opens in your browser"' || fail "What's new does not show a link to the docs as a link"
press "$id" /work/page.txt "Back to About" || fail "there is no way back (Back to About)"
press "$id" /work/page.txt "Back to Settings" || fail "there is no way back (Back to Settings)"
sleep 1
shot "$id" 09-settings
app_stop
pass "About shows the version, the license and what is new, all from inside the app"

# Updates. The feed is served on the app's own computer (the release tool signs an
# address that is not https only when it is the computer itself). The "installed app" is a file the
# test names as the AppImage this app was started from; the new version is this very app
# saying it is 99.0.0 while it is tried. The updater replaces one with the other.
gobuild "$WORK/updatesign" ./cmd/remvanta-updatesign
openssl genpkey -algorithm ed25519 -out "$WORK/test.pem" 2>/dev/null
PUBLIC=$("$WORK/updatesign" public -key "$WORK/test.pem")
FEED="http://127.0.0.1:18085"
mkdir -p "$WORK/feed"
docker cp -q -L "$A:$APP" "$WORK/feed/Remvanta-99.0.0.AppImage"
publish() {
    "$WORK/updatesign" sign -key "$WORK/test.pem" -public "$PUBLIC" -version 99.0.0 -notes "A test release." -out "$WORK/feed/latest.json" \
        "linux-x86_64,appimage,$FEED/Remvanta-99.0.0.AppImage,$WORK/feed/Remvanta-99.0.0.AppImage" "linux-aarch64,appimage,$FEED/Remvanta-99.0.0.AppImage,$WORK/feed/Remvanta-99.0.0.AppImage"
    a rm -rf /work/feed
    docker cp -q "$WORK/feed" "$A:/work/feed"
}
publish
docker exec -d "$A" python3 -m http.server 18085 --bind 127.0.0.1 --directory /work/feed
old() { a sh -c 'mkdir -p /work/app && rm -f /work/app/Remvanta.AppImage && cp /usr/bin/false /work/app/Remvanta.AppImage'; }
installed() { a cmp -s /work/app/Remvanta.AppImage "$APP"; }
# How the version that is tried behaves (hooks.rs), and how patient the one that tries is.
trial() { printf 'says 99.0.0\nstart 40\nreach 10\nsteady 3\n%s\n' "${1:-}" | docker exec -i "$A" sh -c 'cat > /work/trial-test'; }
trial
# The copy that started by itself after an update or a failed trial.
# It is stopped only once it has started for good.
after_stop() {
    i=0
    # shellcheck disable=SC2016
    until a awk '/ starting on / { up = 0 } /connected to the server/ { up = 1 } END { exit !up }' "/work/$STATE/logs/remvanta.log"; do
        i=$((i + 1))
        [ "$i" -le 60 ] || fail "the app that started again did not connect"
        sleep 0.5
    done
    sleep 3
    # shellcheck disable=SC2016
    a sh -c 'for p in /proc/[0-9]*; do
        case "$(readlink "$p/exe")" in /work/app/*|*/debug/remvanta) kill "${p#/proc/}" ;; esac
    done; sleep 2' || true
    a rm -f /work/app.pid
}
saved() { a sh -c "cd /work/$STATE && sha256sum identity.json device.key"; }
update_start() { app_start -e APPIMAGE=/work/app/Remvanta.AppImage -e REMVANTA_UPDATE_FEED="$FEED/latest.json" -e REMVANTA_TRIAL_TEST=/work/trial-test "$@"; }
gone() { # the app ended by itself
    i=0
    # shellcheck disable=SC2016
    while a sh -c 'kill -0 "$(cat /work/app.pid)" 2>/dev/null'; do
        i=$((i + 1))
        [ "$i" -le 160 ] || return 1
        sleep 0.5
    done
}

# The app's own switches, as the file in its state folder holds them. "none" takes the
# person's choice away again.
choose() { # name, true|false|none
    a python3 -c '
import json, sys
path, name, value = sys.argv[1:]
try:
    held = json.load(open(path))
except Exception:
    held = {}
held.pop(name, None)
if value != "none":
    held[name] = value == "true"
json.dump(held, open(path, "w"))' "/work/$STATE/app.json" "$1" "$2"
}

# This computer lets its group in when nobody is here, so it would install by itself.
# First the person who said no to that: the version waits for them.
choose install_updates_alone false
old
update_start -e REMVANTA_UPDATE_KEY="$PUBLIC"
id=$(window "Remvanta Dev") || fail "the app did not open its window"
settings || fail "the app has no Settings page"
page "Version 99.0.0 is ready." 60 || fail "the new version was not found and downloaded by itself"
if installed; then fail "the new version was put in place before the person said so"; fi
page 'control "Restart to update"' || fail "Settings does not offer the restart"
pass "a new version is found and downloaded in the background, and waits for the person"
press "$id" /work/page.txt "Update automatically" || fail "there is no switch for automatic updates"
page "looks for a new version only when you ask" || fail "Settings does not say what the switch does when off"
app_stop

update_start -e REMVANTA_UPDATE_KEY="$PUBLIC"
id=$(window "Remvanta Dev") || fail "the app did not open its window"
settings || fail "the app has no Settings page"
sleep 9
a grep -q "99.0.0" /work/page.txt && fail "with automatic updates off, the app looked for a version by itself"
press "$id" /work/page.txt "Check for updates" || fail "there is no Check for updates button"
page "Version 99.0.0 is ready." 60 || fail "asked to look, the app did not find the new version"
press "$id" /work/page.txt "Restart to update" || fail "Settings does not offer the restart"
gone || fail "the app did not restart after the update"
installed || fail "the new version is not in place after Restart to update"
a test -x /work/app/Remvanta.AppImage || fail "the new file cannot be started"
a grep -q "version 99.0.0 works on this computer" "/work/$STATE/logs/remvanta.log" || fail "the new version was put in place without being tried"
after_stop
pass "with the switch off nothing is looked for until asked; Restart to update puts the new version in place"

# A download changed after it was signed.
old
printf 'x' >>"$WORK/feed/Remvanta-99.0.0.AppImage"
a rm -rf /work/feed
docker cp -q "$WORK/feed" "$A:/work/feed"
update_start -e REMVANTA_UPDATE_KEY="$PUBLIC"
id=$(window "Remvanta Dev") || fail "the app did not open its window"
settings || fail "the app has no Settings page"
press "$id" /work/page.txt "Check for updates" || fail "there is no Check for updates button"
page "Could not look for a new version" 60 || fail "a download changed after signing was not refused: $(a grep -i version /work/page.txt | head -3 | tr '\n' ' ')"
if installed; then fail "a download changed after signing was put in place"; fi
app_stop
pass "a download that was changed after signing is refused and nothing is replaced"

# A release signed with a key that is not this app's own.
docker cp -q -L "$A:$APP" "$WORK/feed/Remvanta-99.0.0.AppImage"
publish
update_start
id=$(window "Remvanta Dev") || fail "the app did not open its window"
settings || fail "the app has no Settings page"
press "$id" /work/page.txt "Check for updates" || fail "there is no Check for updates button"
page "Could not look for a new version" 60 || fail "the app's own key accepted a release signed with a test key"
if installed; then fail "a release the app's key does not know was put in place"; fi
pass "the key built into the app refuses a release it did not sign"

app_stop

# Nobody chose anything: a computer that lets its group in when nobody is here installs
# the version by itself and starts again, with no button pressed.
choose install_updates_alone none
choose automatic_updates true
# First a version that starts and cannot reach the server: it never gets in.
trial "break offline"
a rm -f "/work/$STATE/trial.json"
old
BEFORE=$(saved)
update_start -e REMVANTA_UPDATE_KEY="$PUBLIC"
gone || fail "the app did not start again after a version that does not work"
if installed; then fail "a version that cannot reach the server was put in place"; fi
a grep -q "99.0.0 does not work on this computer and is not installed: it did not connect to the server" "/work/$STATE/logs/remvanta.log" || fail "the log does not say why the version was not installed"
[ "$(saved)" = "$BEFORE" ] || fail "the trial changed what this computer saved"
a test ! -e "/work/$STATE/trial" || fail "the trial left its folder, with a copy of the key"
[ "$(a sh -c "grep -o '\"tries\":[0-9]*' /work/$STATE/trial.json")" = '"tries":1' ] || fail "the try was not remembered"
sleep 12
[ "$(a grep -c "trying version 99.0.0" "/work/$STATE/logs/remvanta.log")" = 2 ] || fail "a version that failed a moment ago was tried again at once"
after_stop
pass "a new version that cannot reach the server is not installed, changes nothing, and is left alone for now"
trial
a rm -f "/work/$STATE/trial.json"
old
update_start -e REMVANTA_UPDATE_KEY="$PUBLIC"
gone || fail "a computer nobody sits at did not install the waiting version by itself"
installed || fail "the app restarted, but the new version is not in place"
a grep -q "installing version 99.0.0, then starting again" "/work/$STATE/logs/remvanta.log" || fail "the log does not say that the version was installed"
after_stop
pass "a computer its group may use when nobody is here installs a new version by itself"

echo "PASS: the desktop app"
