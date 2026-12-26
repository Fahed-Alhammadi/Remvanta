#!/bin/sh
# End-to-end test of the desktop app (Tauri), in containers, on a virtual X11 screen.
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
#   6. The app signs in through the server's page and lists the other computer. Connect
#      opens a window with that computer's screen. The pointer, a click and a key arrive
#      there, its second screen can be chosen, clipboard text goes both ways, a file is
#      sent, End ends it, and when the other computer stops, the window says so. Reached by
#      its address too, that computer stays one entry, whose Connect uses the address while
#      the server is away.
#   7. Once added, the app registers itself to start when its user signs in (a
#      development build only when the test asks, under its own name). Started with
#      --background it shows no window and still serves. Started a second time, the
#      second copy leaves and the first one shows its window.
#   8. Settings and About: the switch for starting with the computer removes the entry and
#      is remembered; About shows the version, the license and what is new; Account signs
#      out. Updates, against a feed and a key made for this run: a new version is found,
#      downloaded in the background and put in place only after "Restart to update"; with
#      the switch off nothing is looked for until asked; a changed download and a release
#      this app's own key did not sign are refused. A computer its group may use when nobody
#      is here installs the version by itself; one whose person said no waits for them.
#
# Needs: apps/desktop/build.sh, core/build.sh (the test agent), the server
# image, Go and openssl. It never reads Keys/.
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
        echo "---- the window of the session" >&2
        docker exec "$A" sh -c 'cat /work/page.txt.session' >&2 2>/dev/null || true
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
bx() { docker exec -e DISPLAY=:7 "$B" "$@"; } # on the other computer's screen

gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux "$(docker version --format '{{.Server.Arch}}')"
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://remvanta.home:8080" # a name on the test's own network

docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" --network-alias remvanta.home \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$NAME" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
docker run -d --name "$A" --hostname study-pc --network "$NAME" -v remvanta-desktop-target:/target:ro remvanta-desktop-build sh -c '
    mkdir -p /work/shots /work/run && chmod 700 /work/run
    Xvfb :7 -screen 0 1280x800x24 >/dev/null 2>&1 &
    sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$A:/work/testowner"
docker run -d --name "$B" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sh -c 'mkdir -p /work && sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$B:/work/testowner"
b test -x "$AGENT" || fail "the test agent is missing: run core/build.sh"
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
# Once added, the app turns to its list of computers by itself. Wait for that, or the
# press below can land just before it.
page 'control "Computers"' || fail "the app does not show the list of computers after this one was added"
this_computer || fail "the app does not open its page about this computer"
page "This computer is added" || fail "the page does not say that this computer is added"
shot "$id" 02-added
app_stop
pass "the app asks, shows the code the server shows, is added once it is accepted, and turns its switch on"

# ---------------------------------------------------------------- started again
app_start
window "Remvanta Dev" >/dev/null || fail "the app did not open its window again"
this_computer || fail "the app does not open its page about this computer"
page "This computer is added" || fail "after a restart the app no longer knows this computer"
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
this_computer || fail "the app does not open its page about this computer"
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
a rm -f /work/quit
app_start -e REMVANTA_UNATTENDED=1 -e REMVANTA_QUIT_FILE=/work/quit
window "Remvanta Dev" >/dev/null || fail "the app did not open its window"
this_computer || fail "the app does not open its page about this computer"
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
pass "Stop on the banner ends the session, and the banner goes"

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

# ---------------------------------------------------------------- 6. the app controls
# The other computer now has two screens, 1280x800 and to its right 1024x768, black, with
# a white clock near the top left of the first. The test agent shares them and answers
# requests by itself; its clipboard is a file, and so is the app's in this test.
owner allow view control clipboard files
docker cp -q "$ROOT/scripts/lib/two-screens.sh" "$B:/two-screens.sh"
docker exec -d "$B" sh /two-screens.sh black
i=0
until b test -f /work/ready 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the other computer's two screens did not start"
    sleep 0.5
done
host_start() {
    docker exec -d -e DISPLAY=:7 "$B" sh -c "echo \$\$ > /work/host.pid; exec $AGENT --state /work/controller host --approve --system-input --clipboard-file /work/host.clip --files-dir /work/host-files > /work/host.log 2>&1"
}
host_start
a sh -c 'mkdir -p /work/outbox && printf "a note from the app\n" > /work/outbox/note.txt'

# Signing in: the button asks the core, the core hands the app the server's page (a test
# option writes its address to a file instead of opening a browser), the owner approves.
app_start -e REMVANTA_SIGN_IN_FILE=/work/signin.url -e REMVANTA_CLIPBOARD_FILE=/work/app.clip -e REMVANTA_SEND_FILE=/work/outbox/note.txt
id=$(window "Remvanta Dev") || fail "the app did not open its window"
page "Sign in to Remvanta" || fail "the app does not ask to sign in"
press "$id" /work/page.txt "Sign in" || fail "there is no Sign in button"
i=0
until a test -s /work/signin.url 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the app did not hand over the server's sign-in page"
    sleep 0.5
done
owner approve "$(a cat /work/signin.url)"
page "Office PC" 60 || fail "the list does not show the other computer after signing in"
page "Someone there is asked" || fail "the list does not say that someone there is asked"
a grep -q "^Joined\|$(a hostname)" /work/page.txt && fail "the list shows this computer itself"
sleep 1
shot "$id" 05-computers
pass "the app signs in through the server's page and lists the other computer"

# Connect.
press "$id" /work/page.txt "Connect to Office PC" || fail "there is no Connect button"
session=$(window "Office PC" 40) || fail "the window of the session did not open"
session_page "You control it" 60 || fail "the session did not connect with control"
i=0
until a grep -q '^picture [0-9]' /work/page.txt.session 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the window shows no picture"
    sleep 0.5
done
sleep 2
# Where the picture is inside the window: left, top, width, height, and its own size.
box() { a sed -n 's/^picture \([0-9 ]*\) of \([0-9]*\) \([0-9]*\)$/\1 \2 \3/p' /work/page.txt.session | tail -1; }
# shellcheck disable=SC2046  # six numbers
set -- $(box)
[ "$5 $6" = "1280 800" ] || fail "the picture is not the other computer's first screen: $5 x $6"
shot "$session" 06-session
# The clock's white face is around 130 across and 100 down on that screen; far from it the screen is black.
light=$(a convert /work/shots/06-session.png -crop "1x1+$(($1 + 130 * $3 / 1280))+$(($2 + 100 * $4 / 800))" -format '%[fx:int(100*mean)]' info:)
dark=$(a convert /work/shots/06-session.png -crop "1x1+$(($1 + 640 * $3 / 1280))+$(($2 + 600 * $4 / 800))" -format '%[fx:int(100*mean)]' info:)
[ "$light" -ge 80 ] && [ "$dark" -le 20 ] || fail "the window does not show the other screen (clock $light%, background $dark%)"
pass "Connect opens a window that shows the other computer's screen"

# A real pointer, button and key. A quarter across and half way down the picture.
a xdotool mousemove --window "$session" $(($1 + $3 / 4)) $(($2 + $4 / 2))
sleep 0.7
a xdotool click 1
sleep 0.3
a xdotool windowfocus "$session" key a
sleep 1.5
after=$(bx xdotool getmouselocation --shell | tr '\n' ' ')
echo "    pointer on the other computer: $after"
x=$(echo "$after" | sed -n 's/.*X=\([0-9]*\).*/\1/p')
y=$(echo "$after" | sed -n 's/.*Y=\([0-9]*\).*/\1/p')
[ "$x" -ge 314 ] && [ "$x" -le 326 ] && [ "$y" -ge 394 ] && [ "$y" -le 406 ] || fail "the pointer on the other screen is not where the mouse is in the picture"
b cat /work/xev.log >"$WORK/xev.log"
grep -q 'ButtonPress' "$WORK/xev.log" || fail "the click did not reach the other computer"
grep -A3 'KeyPress' "$WORK/xev.log" | grep -q 'keycode 38 ' || fail "the key did not arrive as the A key"
pass "the pointer, a click and the A key arrive on the other computer"

# Clipboard text, both ways.
a sh -c 'printf "from the app" > /work/app.clip'
press "$session" /work/page.txt.session "Send clipboard" || fail "there is no Send clipboard button"
session_page "Your clipboard text is now on the other computer" || fail "the window does not say the clipboard was sent"
[ "$(b cat /work/host.clip)" = "from the app" ] || fail "the clipboard text did not arrive on the other computer"
sleep 1.5
b sh -c 'printf "from the other computer" > /work/host.clip'
press "$session" /work/page.txt.session "Get clipboard" || fail "there is no Get clipboard button"
session_page "clipboard text is now on this computer" || fail "the window does not say the clipboard was fetched"
[ "$(a cat /work/app.clip)" = "from the other computer" ] || fail "the other computer's clipboard text did not arrive"
pass "clipboard text goes to the other computer and comes from it"

# A file. (The test option stands in for the dialog in which a person picks it.)
press "$session" /work/page.txt.session "Send file" || fail "there is no Send file button"
session_page "note.txt was sent." || fail "the window does not say the file was sent"
[ "$(b cat /work/host-files/note.txt)" = "a note from the app" ] || fail "the file did not arrive whole"
shot "$session" 07-session-file
pass "a file is sent to the other computer"

# The second screen.
press "$session" /work/page.txt.session "Screen 2" || fail "the window does not offer the second screen"
i=0
until [ "$(box | cut -d' ' -f5-6)" = "1024 768" ]; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the picture did not change to the second screen: $(box)"
    sleep 0.5
done
sleep 1
# shellcheck disable=SC2046
set -- $(box)
a xdotool mousemove --window "$session" $(($1 + $3 / 2)) $(($2 + $4 / 2))
sleep 1.5
after=$(bx xdotool getmouselocation --shell | tr '\n' ' ')
echo "    pointer on the second screen: $after"
x=$(echo "$after" | sed -n 's/.*X=\([0-9]*\).*/\1/p')
y=$(echo "$after" | sed -n 's/.*Y=\([0-9]*\).*/\1/p')
[ "$x" -ge 1784 ] && [ "$x" -le 1800 ] && [ "$y" -ge 376 ] && [ "$y" -le 392 ] || fail "the pointer is not in the middle of the second screen"
pass "the second screen is shown, and the pointer lands in its middle"

# End.
press "$session" /work/page.txt.session "End" || fail "there is no End button"
session_page "The session ended." || fail "the window does not say that the session ended"
i=0
until b grep -q '"state":"ended"' /work/host.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 20 ] || fail "the other computer does not know the session ended"
    sleep 0.5
done
presses=$(b grep -c 'KeyPress' /work/xev.log || true)
releases=$(b grep -c 'KeyRelease' /work/xev.log || true)
[ "$presses" = "$releases" ] || fail "a key was left held down ($presses pressed, $releases released)"
press "$session" /work/page.txt.session "Close" || fail "there is no Close button after the end"
sleep 1
a xdotool search --onlyvisible --name '^Office PC$' >/dev/null 2>&1 && fail "the window stayed open after Close"
pass "End ends the session, nothing is left held down, and Close closes the window"

# View only, and the other computer stops in the middle.
a rm -f /work/page.txt.session
press "$id" /work/page.txt "View Office PC only" || fail "there is no View only button"
session=$(window "Office PC" 40) || fail "the window of the second session did not open"
session_page "View only" 60 || fail "the second session is not view only"
a grep -q '^control "Send clipboard"' /work/page.txt.session && fail "a view only session offers the clipboard"
# shellcheck disable=SC2016
b sh -c 'kill "$(cat /work/host.pid)"'
session_page "Close" 60 || fail "the window does not notice that the other computer stopped"
a grep -q 'The app on that computer was closed\|The connection was lost\|stopped on the other computer' /work/page.txt.session \
    || fail "the window does not say why the session ended: $(a head -3 /work/page.txt.session | tr '\n' ' ')"
shot "$session" 08-session-ended
press "$session" /work/page.txt.session "Close" || fail "the ended session's window has no Close"
pass "a view only session offers no control, and the window says why when the other computer stops"

# The same computer by its address as well. It is on the list once, before it was ever reached that way and after.
WORD=meadow-lamp-river
B_IP=$(docker inspect -f "{{(index .NetworkSettings.Networks \"$NAME\").IPAddress}}" "$B")
printf '%s\n' "$WORD" | docker exec -i "$B" sh -c 'cat > /work/word'
docker exec -d -e DISPLAY=:7 -e REMVANTA_AGENT_NAME="Office PC" "$B" sh -c "echo \$\$ > /work/host.pid; exec $AGENT --state /work/controller host --approve --system-input --direct --direct-password-file /work/word > /work/host.log 2>&1"
i=0
until b grep -q '"listening":true' /work/host.log 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the other computer does not wait for callers"
    sleep 0.5
done
rows() { a grep -c '^control "Connect to ' /work/page.txt || true; }
[ "$(rows)" = 1 ] || fail "the list does not begin with one computer"
page 'control "Connect by address"' || fail "the page does not ask for an address"
# The field is next to its button, which is off while the field is empty.
# shellcheck disable=SC2046  # two numbers
set -- $(a sed -n 's/^control "Connect by address" \([0-9]*\) \([0-9]*\).*$/\1 \2/p' /work/page.txt | head -1)
a xdotool mousemove --window "$id" $(($1 - 250)) "$2" click 1
a xdotool type --delay 5 "$B_IP"
a xdotool key Return
page "Password of $B_IP" || fail "no password is asked for"
a xdotool type --delay 5 "$WORD"
a xdotool key Return
session=$(window "Office PC" 40) || fail "the address did not open the computer"
session_page "You control it" 60 || fail "the session by address did not connect"
press "$session" /work/page.txt.session "End" || fail "there is no End button"
press "$session" /work/page.txt.session "Close" || fail "the ended session's window has no Close"
page " · $B_IP" || fail "the computer's entry does not show its address"
[ "$(rows)" = 1 ] || fail "the same computer is on the list twice: $(a grep '^control "Connect to ' /work/page.txt | tr '\n' ' ')"
sleep 1
shot "$id" 19-one-entry
pass "a computer of the server that is also reached by its address is on the list once"

# With the server away, the same button uses the address.
docker pause "$NAME" >/dev/null
i=0
until a grep -qF "By address" /work/page.txt && ! a grep -qF "Someone there is asked" /work/page.txt; do
    i=$((i + 1))
    [ "$i" -le 160 ] || fail "the entry does not go over to the address when the server is away"
    sleep 0.5
done
a rm -f /work/page.txt.session
press "$id" /work/page.txt "Connect to Office PC" || fail "the entry has no Connect while the server is away"
session=$(window "Office PC" 40) || fail "Connect did not use the address while the server was away"
session_page "You control it" 60 || fail "the session by address did not connect while the server was away"
press "$session" /work/page.txt.session "End" || fail "there is no End button"
press "$session" /work/page.txt.session "Close" || fail "the ended session's window has no Close"
docker unpause "$NAME" >/dev/null
page "Someone there is asked" 160 || fail "the entry does not go back to the server when that is there again"
[ "$(rows)" = 1 ] || fail "the same computer is on the list twice after the server came back"
# shellcheck disable=SC2016
b sh -c 'kill "$(cat /work/host.pid)"'
app_stop
pass "while the server is away the same Connect uses the address, and goes back to the server after"

# ---------------------------------------------------------------- 7. starting with the computer
# A development build registers nothing: the place is shared with an installed Remvanta.
# The test turns it on for this build, under the build's own name, in this container only.
ENTRY=/work/config/autostart/remvanta-dev.desktop
app_start -e XDG_CONFIG_HOME=/work/config
id=$(window "Remvanta Dev") || fail "the app did not open its window"
this_computer || fail "the app does not open its page about this computer"
page "This computer is added" || fail "the app no longer knows this computer"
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
# It is stopped only once it has started for good: ended while it renews the person's sign-in,
# whose token works once, it would be signed out.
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

# Account: everything about the sign-in, and the way out.
press "$id" /work/page.txt "Account: admin" || fail "Settings has no account card"
page "User name" || fail "the Account page does not show the account"
press "$id" /work/page.txt "Sign out" || fail "the Account page has no Sign out"
page "Not signed in" || fail "Sign out did not sign out"
app_stop
pass "the Account page shows the account and signs out"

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
