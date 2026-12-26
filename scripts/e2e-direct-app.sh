#!/bin/sh
# End-to-end test of direct connections in the desktop app, on virtual X11 screens and with
# no server anywhere. The app is used with the mouse and the keyboard, like a person does.
#
#   sh scripts/e2e-direct-app.sh
#
#   1. On a first start the person chooses to use the app without a server, turns direct
#      connections on with a password of their own, and another computer connects with it.
#      The banner shows, and removing the computer ends its session.
#   2. The app types another computer's address and password and shows its screen. The
#      next time one click is enough. A wrong password and an address where nothing answers
#      are said.
#   3. Started again, the app goes on as it was left.
#
# Needs: apps/desktop/build.sh and core/build.sh (the test agent). Starts the containers
# remvanta-e2e-dapp-a and -b and the network remvanta-e2e-dapp, publishes no ports, and
# removes all of it afterwards. REMVANTA_E2E_SHOTS=<folder> keeps the screenshots.
# shellcheck disable=SC2119  # app_start needs no options here
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
NAME=remvanta-e2e-dapp
A=$NAME-a # the computer that runs the app
B=$NAME-b # the other computer, which runs the test agent
# shellcheck disable=SC2034  # read by app-window.sh
APP=/target/debug/remvanta
AGENT=/target/debug/remvanta-agent
WORD=meadow-lamp-river

a() { docker exec -e DISPLAY=:7 "$A" "$@"; }
b() { docker exec "$B" "$@"; }
fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        a import -window root /work/shots/failed.png 2>/dev/null || true
        echo "---- the page" >&2
        a cat /work/page.txt >&2 2>/dev/null || true
        echo "---- the app's log" >&2
        a sh -c 'grep -v "Gtk-\|dbind\|OpenH264" /work/app.log | tail -12 | cut -c1-400' >&2 2>/dev/null || true
        echo "---- the other computer" >&2
        b sh -c 'tail -qn 4 /work/*.log | cut -c1-400' >&2 2>/dev/null || true
    fi
    if [ -n "${REMVANTA_E2E_SHOTS:-}" ]; then
        mkdir -p "$REMVANTA_E2E_SHOTS"
        docker cp -q "$A:/work/shots/." "$REMVANTA_E2E_SHOTS/" 2>/dev/null || true
    fi
    docker rm -fv "$A" "$B" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$A" "$B" >/dev/null 2>&1 || true
docker network rm "$NAME" >/dev/null 2>&1 || true

docker network create "$NAME" >/dev/null
docker run -d --name "$A" --hostname den-pc --network "$NAME" -v remvanta-desktop-target:/target:ro remvanta-desktop-build sh -c '
    mkdir -p /work/shots /work/run && chmod 700 /work/run
    Xvfb :7 -screen 0 1280x800x24 >/dev/null 2>&1 &
    sleep infinity' >/dev/null
docker run -d --name "$B" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sh -c 'mkdir -p /work && sleep infinity' >/dev/null
b test -x "$AGENT" || fail "the test agent is missing: run core/build.sh"
a test -x "$APP" || fail "the desktop app is missing: run apps/desktop/build.sh"
address() { docker inspect -f "{{(index .NetworkSettings.Networks \"$NAME\").IPAddress}}" "$1"; }
APP_IP=$(address "$A")
B_IP=$(address "$B")
printf '%s\n' "$WORD" | docker exec -i "$B" sh -c 'cat > /work/word'
until_b() { # what, text, file: waits until the other computer's file holds the text
    i=0
    until b grep -q "$2" "$3" 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le 60 ] || fail "$1"
        sleep 0.5
    done
}
# Replaces what a field that has the keyboard holds.
type_over() { a xdotool key ctrl+a && a xdotool type --delay 5 "$1"; }

# shellcheck source=scripts/lib/app-window.sh
. "$ROOT/scripts/lib/app-window.sh"
# shellcheck disable=SC2034  # read by app-window.sh
STATE=direct

# ---------------------------------------------------------------- 1. the app is the far computer
app_start
id=$(window "Remvanta Dev") || fail "the app did not open its window"
a xdotool windowfocus --sync "$id"
press "$id" /work/page.txt "Use without a server" || fail "the first page does not offer to go without a server"
# The bar gets another first page: wait for it, or the press lands on what was there before.
page 'control "Computers"' || fail "the other pages do not appear"
sleep 1
this_computer || fail "there is no page about this computer"
page "This computer is on no Remvanta server" || fail "the page does not say that there is no server"
press "$id" /work/page.txt "Direct connections" || fail "there is no switch for direct connections"
page "Write it down" || fail "no password is asked for before the switch goes on"
type_over short
page "Use 10 characters or more" || fail "a short password is not refused"
type_over "$WORD"
press "$id" /work/page.txt "Turn on" || fail "the password cannot be set"
page "$APP_IP" || fail "the page does not show this computer's address"
sleep 1
shot "$id" 09-direct-this-computer
docker exec -d -e REMVANTA_AGENT_NAME="Travel laptop" "$B" sh -c "$AGENT --state /work/near connect --direct $APP_IP --direct-password-file /work/word --control --frames 100000 > /work/near.log 2>&1"
banner=$(window "Remvanta sharing banner" 40) || fail "no banner while someone is connected directly"
until_b "the other computer did not see this screen" '"state":"connected"' /work/near.log
b grep '"state":"connected"' /work/near.log | tail -1 | grep -q '"width":1280,"height":800' || fail "the picture is not this screen"
page "Travel laptop" || fail "the list does not show the computer that connected"
press "$id" /work/page.txt "Remove Travel laptop" || fail "the computer cannot be removed"
press "$id" /work/page.txt "Remove computer" || fail "removing is not confirmed"
until_b "removing the computer did not end its session" '"state":"ended"' /work/near.log
sleep 1
a xdotool search --onlyvisible --name '^Remvanta sharing banner$' >/dev/null 2>&1 && fail "the banner is still there"
[ -n "$banner" ] || fail "the banner has no window"
pass "without a server the app takes a connection by address and password, and removing the computer ends it"

# ---------------------------------------------------------------- 2. the app is the near computer
docker exec -d -e REMVANTA_AGENT_NAME="Office PC" "$B" sh -c "$AGENT --state /work/far host --direct --direct-password-file /work/word --test-pattern --input-log /work/far.input > /work/far.log 2>&1"
until_b "the other computer does not wait for callers" '"listening":true' /work/far.log
press "$id" /work/page.txt "Computers" || fail "there is no page for other computers"
page "Address of a computer that has Remvanta" || fail "the page does not ask for an address"
# The other computer shows itself: no address is typed.
page "Connect to Office PC at $B_IP" 30 || fail "the other computer was not found on the network"
sleep 1
shot "$id" 12-direct-found
press "$id" /work/page.txt "Connect to Office PC at $B_IP" || fail "a found computer has no Connect"
page "Password of Office PC" || fail "no password is asked for a found computer"
press "$id" /work/page.txt "Cancel" || fail "the question cannot be closed"
i=0
while a grep -qF "Password of Office PC" /work/page.txt; do
    i=$((i + 1))
    [ "$i" -le 20 ] || fail "the question stays after Cancel"
    sleep 0.5
done
# What is below it has moved up.
sleep 1
pass "a computer on the network is found without its address"
# The field is next to its button.
field() { a sed -n 's/^control "Connect by address" \([0-9]*\) \([0-9]*\).*$/\1 \2/p' /work/page.txt | head -1; }
spot=$(field)
a xdotool mousemove --window "$id" $((${spot% *} - 250)) "${spot#* }" click 1
type_over "$B_IP"
a xdotool key Return
page "Password of $B_IP" || fail "no password is asked for the first time"
a xdotool type --delay 5 "not-the-password"
a xdotool key Return
page "The password is not right" 40 || fail "a wrong password is not said"
sleep 1
type_over "$WORD"
a xdotool key Return
session=$(window "Office PC" 40) || fail "the window of the session did not open"
session_page "You control it" 60 || fail "the session did not connect with control"
i=0
until a grep -q '^picture [0-9]' /work/page.txt.session 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the window shows no picture"
    sleep 0.5
done
sleep 1
shot "$session" 11-direct-session
# In a wide, a tall and a small window the whole other screen is seen, with nothing cut off below or beside it.
for size in "1280 560" "560 780" "1100 720"; do
    # shellcheck disable=SC2086  # two numbers
    a xdotool windowsize "$session" $size
    i=0
    while :; do
        # shellcheck disable=SC2046  # left, top, width and height of the picture, and its own size
        set -- $(a sed -n 's/^picture \([-0-9 ]*\) of \([0-9]*\) \([0-9]*\)$/\1 \2 \3/p' /work/page.txt.session | tail -1)
        # It touches two sides of the room below the bar, stays inside it, and keeps its shape.
        if [ "$#" -eq 6 ] && [ "$1" -ge 0 ] && [ "$2" -ge 40 ] && [ $(($1 + $3)) -le "${size% *}" ] && [ $(($2 + $4)) -le "${size#* }" ] &&
            { [ "$3" -ge $((${size% *} - 2)) ] || [ $(($2 + $4)) -ge $((${size#* } - 2)) ]; } &&
            [ $(($3 * $6 - $4 * $5)) -le $(($5 + $6)) ] && [ $(($4 * $5 - $3 * $6)) -le $(($5 + $6)) ]; then break; fi
        i=$((i + 1))
        [ "$i" -le 20 ] || fail "in a window of $size the picture is not wholly inside: $*"
        sleep 0.5
    done
done
pass "the whole other screen fits in a wide, a tall and a small window"
press "$session" /work/page.txt.session "End" || fail "there is no End button"
until_b "End did not end the session" '"state":"ended"' /work/far.log
press "$session" /work/page.txt.session "Close" || fail "the ended session's window has no Close"
page "Office PC" || fail "the computer was not saved"
page 'control "Connect to Office PC"' || fail "the saved computer has no Connect"
a grep -q "Connect to Office PC at" /work/page.txt && fail "a saved computer is still among the new ones"
sleep 1
shot "$id" 10-direct-computers
pass "an address and its password open the other computer's screen, and a wrong password is said"

press "$id" /work/page.txt "Connect to Office PC" || fail "the saved computer has no Connect"
session=$(window "Office PC" 40) || fail "one click did not open the saved computer"
session_page "You control it" 60 || fail "the saved computer did not connect"
a grep -q "Password of" /work/page.txt && fail "the password was asked for again"
press "$session" /work/page.txt.session "End" || fail "there is no End button"
press "$session" /work/page.txt.session "Close" || fail "the ended session's window has no Close"
b pkill -f 'state /work/far ' || true
sleep 1
press "$id" /work/page.txt "Connect to Office PC" || fail "the saved computer has no Connect"
page "Nothing answered at this address" 40 || fail "a computer that is off is not said"
pass "the second time one click is enough, and a computer that is off is said"

# ---------------------------------------------------------------- 3. started again
app_stop
app_start
window "Remvanta Dev" >/dev/null || fail "the app did not open its window again"
page 'control "Computers"' || fail "after a restart the app asks for a server again"
docker exec -d "$B" sh -c "$AGENT --state /work/near connect --direct $APP_IP --direct-password-file /work/word --frames 5 > /work/again.log 2>&1"
until_b "after a restart the app does not take connections" '"result":"frames"' /work/again.log
app_stop
a grep -rqF "$WORD" /work/direct && fail "the password is written in the app's folder"
pass "started again, the app goes on as it was left, and the password is in none of its files"
echo "PASS: direct connections in the app"
