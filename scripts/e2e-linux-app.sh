#!/bin/sh
# End-to-end test of the Linux app (Qt 6), in containers, on virtual X11 screens.
#
#   sh scripts/e2e-linux-app.sh remvanta:test
#
# Two Linux "computers" (containers from the build image, each with its own Xvfb screen)
# and the server image share one Docker network:
#   1. The app controls the other computer: its session window shows the other screen, and
#      a real pointer move, click and key press in that window arrive on the other X server.
#   2. The app is controlled: it asks, the question is answered with the keyboard, the banner
#      shows, and the other computer receives pictures of the app's screen.
#
# Needs: apps/linux/build.sh app, the server image, Go.
# Starts the containers remvanta-e2e-app, remvanta-e2e-app-a and remvanta-e2e-app-b and the
# network remvanta-e2e-app, publishes no ports, and removes all of it afterwards.
# REMVANTA_SCREENSHOTS=1 also rewrites screenshots/desktop/linux/.
set -eu

IMAGE="${1:?usage: scripts/e2e-linux-app.sh <image>}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-app
A=remvanta-e2e-app-a # the computer that runs the app
B=remvanta-e2e-app-b # the other computer, which runs the test agent
APP=/target/linux-app-debug/remvanta
AGENT=/target/debug/remvanta-agent
WORK=$(mktemp -d)

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        if [ -n "${REMVANTA_E2E_SHOTS:-}" ]; then
            docker exec -e DISPLAY=:7 "$A" import -window root /work/shots/failed.png 2>/dev/null || true
            docker cp -q "$A:/work/shots/." "$REMVANTA_E2E_SHOTS/" 2>/dev/null || true
        fi
        docker exec "$A" sh -c 'ps -eo pid,stat,args | grep -v "ps -eo\|sleep\|Xvfb"' >&2 2>/dev/null || true
        for file in "$A:/work/app.log" "$B:/work/host.log" "$B:/work/controller.log"; do
            echo "---- $file" >&2
            docker exec "${file%%:*}" sh -c "grep -v OpenH264 '${file#*:}' | tail -8 | cut -c1-400" >&2 2>/dev/null || true
        done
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
b() { docker exec -e DISPLAY=:7 "$B" "$@"; }

gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux "$(docker version --format '{{.Server.Arch}}')"
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://$NAME:8080"

docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$NAME" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
for box in "$A" "$B"; do
    # The app's computer has one screen (Xvfb). The other one gets two, further down.
    docker run -d --name "$box" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sh -c '
        mkdir -p /work/shots /work/run && chmod 700 /work/run
        [ "$1" = one ] && Xvfb :7 -screen 0 1280x800x24 >/dev/null 2>&1 &
        sleep infinity' sh "$([ "$box" = "$A" ] && echo one || echo two)" >/dev/null
    docker cp -q "$WORK/testowner" "$box:/work/testowner"
done
a test -x "$APP" || fail "the Linux app is missing: run apps/linux/build.sh app"
i=0
until a curl -fsS "$URL/readyz" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 120 ] || fail "the server did not become ready"
    sleep 0.5
done

owner() { a /work/testowner -state /work/owner.json "$@"; }
owner -server "$URL" -password "$PASSWORD" setup
owner allow view control

# Signs an agent's state folder in: the agent prints the page to open, the owner approves it.
signin() { # box, state folder
    docker exec -d "$1" sh -c "$AGENT --state $2 sign-in > $2.signin 2>&1"
    i=0
    until docker exec "$1" grep -q '^OPEN ' "$2.signin" 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le 100 ] || fail "no sign-in page was asked for"
        sleep 0.2
    done
    docker exec "$1" /work/testowner -state /work/owner.json approve "$(docker exec "$1" sed -n 's/^OPEN //p' "$2.signin")"
    sleep 2
}
device_id() { docker exec "$1" sed -n 's/.*"device_id": *"\([0-9a-f-]*\)".*/\1/p' "$2/identity.json"; }

# The app, started and stopped by its own process id. Extra arguments are test options.
app_start() {
    docker exec -d -e DISPLAY=:7 -e QT_QPA_PLATFORM=xcb -e QT_QUICK_BACKEND=software -e LANG=C.UTF-8 \
        -e XDG_RUNTIME_DIR=/work/run -e REMVANTA_STATE_DIR="/work/$STATE" "$@" \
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
shot() { # window id, file name
    a import -window "$1" "/work/shots/$2.png"
}

# ---------------------------------------------------------------- a first start
STATE=empty
app_start
id=$(window "Remvanta Dev") || fail "the app did not open its window"
sleep 2
shot "$id" 01-connect-to-server
a grep -qi 'error\|warning\|is not a type\|unavailable' /work/app.log && { a cat /work/app.log >&2; fail "the app logged a problem at start"; }
app_stop
STATE=app
pass "the app starts and asks for the server"

# ---------------------------------------------------------------- the pasted line
# The first page takes the one line from the console. A test option gives it the line as
# typing it there and pressing the button does. This computer is then added, with its
# switch for connecting when nobody is here turned on.
STATE=joined
app_start -e REMVANTA_AUTOJOIN="$URL#$(owner code)"
i=0
until a grep -q '"device_id": *"[0-9a-f-]\{36\}"' /work/joined/identity.json 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the pasted line did not add this computer: $(a tail -3 /work/app.log)"
    sleep 0.5
done
a grep -q '"unattended": *true' /work/joined/identity.json || fail "the pasted line did not turn on the switch for connecting when nobody is here"
app_stop
STATE=app
pass "one pasted line on the first page adds this computer and turns its switch on"

# ---------------------------------------------------------------- 1. the app controls
# The other computer has two screens: 1280x800, and 1024x768 to its right. Black background.
docker cp -q "$ROOT/scripts/lib/two-screens.sh" "$B:/two-screens.sh"
docker exec -d "$B" sh /two-screens.sh black
i=0
until b test -f /work/ready 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the other computer's two screens did not start"
    sleep 0.5
done
b "$AGENT" --state /work/host server "$URL" >/dev/null 2>&1 || fail "the other computer could not reach the server"
b "$AGENT" --state /work/host enroll "$(owner code)" "Linux test host" >/dev/null 2>&1 || fail "the other computer could not enroll"
HOST_ID=$(device_id "$B" /work/host)
docker exec -d -e DISPLAY=:7 "$B" sh -c "$AGENT --state /work/host host --approve --system-input > /work/host.log 2>&1"

# The app's own state folder is prepared with the test agent: the two share the core.
a "$AGENT" --state /work/app server "$URL" >/dev/null 2>&1
a "$AGENT" --state /work/app enroll "$(owner code)" "Linux app" >/dev/null 2>&1 || fail "the app's computer could not enroll"
signin "$A" /work/app
APP_ID=$(device_id "$A" /work/app)

app_start
id=$(window "Remvanta Dev") || fail "the app did not open its window"
sleep 4
shot "$id" 02-devices
app_stop

app_start -e REMVANTA_AUTOCONNECT="$HOST_ID" -e REMVANTA_AUTOCONTROL=1
session=$(window "Linux test host") || fail "the session window did not open"
sleep 6
shot "$session" 03-session
# The other screen is black with a white clock window near its top left corner. In the
# 1100 wide session window that corner is drawn around 112 across and 116 down.
light=$(a convert /work/shots/03-session.png -crop 1x1+112+116 -format '%[fx:int(100*mean)]' info:)
dark=$(a convert /work/shots/03-session.png -crop 1x1+600+600 -format '%[fx:int(100*mean)]' info:)
[ "$light" -ge 80 ] && [ "$dark" -le 20 ] || fail "the session window does not show the other screen (clock $light%, background $dark%)"
b grep -q '"state":"connected"' /work/host.log || fail "the other computer does not report a connected session"
pass "the app's session window shows the other computer's screen"

# A real pointer, button and key in the session window. The window is 1100 wide and the
# picture fills its width, so 275 across is a quarter of the other screen.
before=$(b xdotool getmouselocation --shell | tr '\n' ' ')
a xdotool windowfocus "$session" mousemove --window "$session" 275 560
sleep 0.5
a xdotool click 1 key a
sleep 1.5
after=$(b xdotool getmouselocation --shell | tr '\n' ' ')
echo "    pointer before: $before"
echo "    pointer after:  $after"
x=$(echo "$after" | sed -n 's/.*X=\([0-9]*\).*/\1/p')
[ "$x" -ge 314 ] && [ "$x" -le 326 ] || fail "the pointer on the other screen is not a quarter of the way across"
pass "the pointer on the other screen followed the pointer in the session window"
b cat /work/xev.log >"$WORK/xev.log"
grep -q 'ButtonPress' "$WORK/xev.log" || fail "the click did not reach the other X server"
grep -A3 'KeyPress' "$WORK/xev.log" | grep -q 'keycode 38 ' || fail "the key did not arrive as the A key"
pass "the click and the A key arrived on the other computer"
app_stop
sleep 2
b grep -q '"state":"ended"' /work/host.log || fail "the session did not end when the app quit"
presses=$(b grep -c 'KeyPress' /work/xev.log || true)
releases=$(b grep -c 'KeyRelease' /work/xev.log || true)
[ "$presses" = "$releases" ] || fail "a key was left held down ($presses pressed, $releases released)"
pass "quitting the app ended the session and left nothing held down"

# The other computer's second screen. The app changes to it by itself here (a development
# option); the list it chooses from is the one the person sees.
app_start -e REMVANTA_AUTOCONNECT="$HOST_ID" -e REMVANTA_AUTOCONTROL=1 -e REMVANTA_AUTODISPLAY=1
session=$(window "Linux test host") || fail "the session window did not open"
sleep 7
shot "$session" 10-second-screen
# The second screen is 1024x768 and begins 1280 across. The pointer in the middle of the
# 1100 wide session window must land in the middle of that screen: 1280 + 512 across, and
# about half way down its 768 lines (the window's bars make the exact line uncertain).
a xdotool windowfocus "$session" mousemove --window "$session" 550 400
sleep 1.5
after=$(b xdotool getmouselocation --shell | tr '\n' ' ')
echo "    pointer on the second screen: $after"
x=$(echo "$after" | sed -n 's/.*X=\([0-9]*\).*/\1/p')
y=$(echo "$after" | sed -n 's/.*Y=\([0-9]*\).*/\1/p')
[ "$x" -ge 1772 ] && [ "$x" -le 1812 ] && [ "$y" -ge 250 ] && [ "$y" -le 520 ] || fail "the pointer is not in the middle of the second screen"
pass "the app shows the other computer's second screen, and the pointer lands inside it"
app_stop
sleep 2

# ---------------------------------------------------------------- 2. the app is controlled
b "$AGENT" --state /work/controller server "$URL" >/dev/null 2>&1
b "$AGENT" --state /work/controller enroll "$(owner code)" "Test controller" >/dev/null 2>&1 || fail "the controller could not enroll"
docker cp -q "$A:/work/owner.json" "$WORK/owner.json" && docker cp -q "$WORK/owner.json" "$B:/work/owner.json"
signin "$B" /work/controller

app_start -e REMVANTA_OPEN_PANE=thisComputer
id=$(window "Remvanta Dev") || fail "the app did not open its window"
sleep 4
shot "$id" 04-this-computer
docker exec -d "$B" sh -c "$AGENT --state /work/controller connect $APP_ID --control --frames 150 > /work/controller.log 2>&1"
question=$(window "Connection request" 40) || fail "the app did not ask before sharing"
sleep 1
shot "$question" 05-request
b grep -q '"state":"connected"' /work/controller.log && fail "the session connected before anyone answered"
pass "the app asks, and nothing is shared before the answer"
# Decline has the focus. One Tab reaches Allow; control stays off unless it is ticked.
a xdotool windowfocus "$question" key Tab key space
banner=$(window "Remvanta sharing banner" 40) || fail "no banner while the computer is shared"
sleep 1
# With the app's window behind it. A plain X server has no compositor, so the banner's
# rounded corners show as a black box here; on a desktop they are see-through.
[ -n "$banner" ] && a import -window root -crop 920x620+0+0 +repage /work/shots/06-banner.png
i=0
until b grep -q '"result":"frames"' /work/controller.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 120 ] || fail "the controller did not receive the app's screen"
    sleep 0.5
done
connected=$(b grep '"state":"connected"' /work/controller.log | tail -1)
echo "$connected" | grep -q '"width":1280,"height":800' || fail "the picture is not the app's screen"
echo "$connected" | grep -q '"capabilities":\["view"\]' || fail "the session allows more than was answered: $connected"
pass "after Allow the banner shows and the controller receives the screen, view only"
sleep 2
a xdotool search --onlyvisible --name '^Remvanta sharing banner$' >/dev/null 2>&1 && fail "the banner is still there after the session ended"
pass "the banner goes away when the session ends"
app_stop

# ---------------------------------------------------------------- 3. unattended
# The policy allows it, the app's own switch is on (set through a test option, a person
# gets a confirmation first), and the person signed in with two steps.
owner unattended on
app_start -e REMVANTA_OPEN_PANE=thisComputer -e REMVANTA_UNATTENDED=1
id=$(window "Remvanta Dev") || fail "the app did not open its window"
sleep 4
shot "$id" 09-unattended-on
tries=0 # window() uses i
while :; do
    docker exec -d "$B" sh -c "$AGENT --state /work/controller connect $APP_ID --unattended --frames 120 > /work/unattended.log 2>&1"
    if window "Remvanta sharing banner" 16 >/dev/null; then break; fi
    tries=$((tries + 1))
    [ "$tries" -le 5 ] || fail "the unattended session did not start: $(b tail -2 /work/unattended.log)"
done
a xdotool search --onlyvisible --name '^Connection request$' >/dev/null 2>&1 && fail "the app asked although unattended access is on"
i=0
until b grep -q '"result":"frames"' /work/unattended.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 120 ] || fail "the controller did not receive the screen unattended: $(b tail -2 /work/unattended.log)"
    sleep 0.5
done
b grep '"state":"connected"' /work/unattended.log | tail -1 | grep -q '"unattended":true' || fail "the session is not marked unattended"
pass "with the switch on, a known controller connects without a question, and the banner still shows"
sleep 2
app_stop

# ---------------------------------------------------------------- starting with the computer
# The app registers itself to start when its user signs in, once this computer is added.
# A development build never does: the entry would be shared with an installed Remvanta.
# The test turns it on for this build, under the build's own name, in this container only.
ENTRY=/work/config/autostart/remvanta-dev.desktop
settled() { # waits until the app has shown its window and read its state
    window "Remvanta Dev" >/dev/null || fail "the app did not open its window"
    sleep 3
}
app_start -e XDG_CONFIG_HOME=/work/config
settled
a test ! -e /work/config/autostart || fail "a development build registered itself to start with the computer"
app_stop
app_start -e XDG_CONFIG_HOME=/work/config -e REMVANTA_AUTOSTART_TEST=1
settled
a test -f "$ENTRY" || fail "the app did not register itself to start with the computer"
a grep -q '^Type=Application$' "$ENTRY" || fail "the entry is not an application entry: $(a cat "$ENTRY")"
a grep -q '^Exec="[^"]*remvanta" --background$' "$ENTRY" || fail "the entry does not start the app in the background: $(a cat "$ENTRY")"
app_stop
a test -f "$ENTRY" || fail "the entry went away when the app was closed"
app_start -e XDG_CONFIG_HOME=/work/config -e REMVANTA_AUTOSTART_TEST=1 -e REMVANTA_AUTOSTART_OFF=1
settled
a test ! -e "$ENTRY" || fail "turning the switch off left the entry in place"
app_stop
app_start -e XDG_CONFIG_HOME=/work/config -e REMVANTA_AUTOSTART_TEST=1
settled
a test ! -e "$ENTRY" || fail "the switch was not remembered: the entry came back"
app_stop
pass "the app registers itself to start with the computer once it is added, the switch removes the entry, and a development build writes none"

# ---------------------------------------------------------------- the other pages
# A development build looks for updates only when a test gives it a feed. This one is a
# file served inside the app's own container: first it names a version no newer than the
# app, then a newer one. The app runs unpacked here, so it can only point to the download.
feed() { # version
    a sh -c "mkdir -p /work/feed && printf '%s' '{\"version\":\"$1\",\"notes\":\"A test release.\",\"platforms\":{\"linux-x86_64\":{\"url\":\"http://127.0.0.1:18086/none\",\"signature\":\"none\",\"format\":\"appimage\"},\"linux-aarch64\":{\"url\":\"http://127.0.0.1:18086/none\",\"signature\":\"none\",\"format\":\"appimage\"}}}' > /work/feed/latest.json"
}
feed 0.0.1
docker exec -d "$A" python3 -m http.server 18086 --bind 127.0.0.1 --directory /work/feed
for page in settings about; do
    app_start -e REMVANTA_OPEN_PANE=settings -e REMVANTA_OPEN_PAGE="$page" -e REMVANTA_UPDATE_FEED=http://127.0.0.1:18086/latest.json
    id=$(window "Remvanta Dev") || fail "the app did not open its window"
    sleep 9 # the first look for an update is five seconds after the start
    shot "$id" "$([ "$page" = about ] && echo 08-about || echo 07-settings)"
    app_stop
done
feed 99.0.0
app_start -e REMVANTA_OPEN_PANE=settings -e REMVANTA_UPDATE_FEED=http://127.0.0.1:18086/latest.json
id=$(window "Remvanta Dev") || fail "the app did not open its window"
sleep 9
shot "$id" 11-update-available
app_stop
pass "the settings page was shown with an update feed that has nothing new, and with one that has a newer version"
# The H.264 encoder prints its own notices while this computer is shared: those are not the app's.
a sh -c "grep -v '^\[OpenH264\]' /work/app.log | grep -i 'error\|warning\|is not a type\|unavailable\|undefined'" >"$WORK/problems" || true
[ -s "$WORK/problems" ] && { cat "$WORK/problems" >&2; fail "the app logged problems"; }
pass "the app logged no errors or warnings"

if [ "${REMVANTA_SCREENSHOTS:-}" = 1 ]; then
    mkdir -p "$ROOT/screenshots/desktop/linux"
    docker cp -q "$A:/work/shots/." "$ROOT/screenshots/desktop/linux/"
    echo "screenshots written to screenshots/desktop/linux/"
fi
[ -n "${REMVANTA_E2E_SHOTS:-}" ] && docker cp -q "$A:/work/shots/." "$REMVANTA_E2E_SHOTS/"
echo "PASS: the Linux app, as controller and as host"
