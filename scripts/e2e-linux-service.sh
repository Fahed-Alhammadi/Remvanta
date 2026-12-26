#!/bin/sh
# End-to-end test of the system service on Linux, in containers, on an X11 screen that is
# started the way a display manager starts one (as root, with a secret file).
#
#   sh scripts/e2e-linux-service.sh remvanta:test
#
# A container has no systemd and no login service, so this test starts the service by hand
# and says through a test file whose desktop is in front. Installing the service as a unit,
# a real sign-in screen and an update are tested on a real system: scripts/e2e-linux-pc.sh.
#
#   1. The service finds the screen and starts its helper on it.
#   2. A PC the app had added hands over to the service: same name, the app's entry stays
#      as an app only.
#   3. Another computer controls the PC with nobody asked. The banner shows; a click on it
#      ends the session.
#   4. Clipboard text goes both ways and a file arrives, on a person's own desktop. At the
#      sign-in screen the clipboard stays shut.
#   5. With "connect when nobody is here" off, the person at the PC is asked: Yes lets the
#      session in, No does not, and at the sign-in screen nobody is asked. When the server
#      restarts meanwhile the question does not show twice.
#   6. A program a normal user names like an X server does not take the screen away, nor
#      does a link of that name to a system program that becomes root.
#   8. Direct connections, with the words the app says to the administrator's program: a
#      password alone lets another computer in at the sign-in screen. The service takes over
#      from an app, and a computer that knew the app gets in with no password. (Done before 7.)
#   7. When the screen goes, the helper stops and the app is told; when it is back, so is
#      the helper. When the service stops, its helper ends by itself.
#
# Needs: apps/desktop/build.sh, core/build.sh (the test agent), the server image, Go.
# Starts the containers remvanta-e2e-lsvc, -a and -b and the network remvanta-e2e-lsvc,
# publishes no ports, and removes all of it afterwards.
# REMVANTA_E2E_SHOTS=<folder> keeps the screenshots.
set -eu

IMAGE="${1:?usage: scripts/e2e-linux-service.sh <image>}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-lsvc
A=remvanta-e2e-lsvc-a # the PC the service shares
B=remvanta-e2e-lsvc-b # the other computer, which runs the test agent
APP=/target/debug/remvanta
AGENT=/target/debug/remvanta-agent
STATE=/var/lib/remvanta-dev
STATUS=/run/remvanta-dev/status.json
WORK=$(mktemp -d)

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        docker exec -e DISPLAY=:7 -e XAUTHORITY=/work/xauth "$A" import -window root /work/shots/failed.png 2>/dev/null || true
        echo "---- the service's log" >&2
        docker exec "$A" sh -c "tail -8 $STATE/service/logs/remvanta.log; tail -3 /work/service.log" 2>/dev/null | cut -c1-300 >&2 || true
        echo "---- the helper's log" >&2
        docker exec "$A" sh -c "tail -12 $STATE/logs/remvanta.log" 2>/dev/null | cut -c1-300 >&2 || true
        echo "---- what the app is told" >&2
        docker exec "$A" cat "$STATUS" >&2 2>/dev/null || true
        echo >&2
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
a() { docker exec -e DISPLAY=:7 -e XAUTHORITY=/work/xauth "$A" "$@"; }
b() { docker exec "$B" "$@"; }
# Tries a command once a second until it succeeds, for at most $1 seconds.
within() {
    left=$1
    shift
    until "$@" >/dev/null 2>&1; do
        left=$((left - 1))
        [ "$left" -gt 0 ] || return 1
        sleep 1
    done
}

gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux "$(docker version --format '{{.Server.Arch}}')"
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://$NAME:8080"

docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$NAME" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
docker run -d --name "$A" --network "$NAME" --hostname den-pc -v remvanta-desktop-target:/target:ro remvanta-desktop-build sh -c '
    mkdir -p /work/shots
    cat > /work/x.conf <<CONF
Section "Device"
    Identifier "dummy"
    Driver "dummy"
    VideoRam 64000
EndSection
Section "Monitor"
    Identifier "monitor"
    HorizSync 5.0-1000.0
    VertRefresh 5.0-200.0
EndSection
Section "Screen"
    Identifier "screen"
    Device "dummy"
    Monitor "monitor"
    DefaultDepth 24
    SubSection "Display"
        Depth 24
        Virtual 1280 800
    EndSubSection
EndSection
CONF
    xauth -f /work/xauth add :7 . "$(mcookie)" 2>/dev/null
    sleep infinity' >/dev/null
docker run -d --name "$B" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sh -c 'mkdir -p /work && sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$B:/work/testowner"
b test -x "$AGENT" || fail "the test agent is missing: run core/build.sh"
a test -x "$APP" || fail "the desktop app is missing: run apps/desktop/build.sh"
within 60 b curl -fsS "$URL/readyz" || fail "the server did not become ready"

# The screen, started as a display manager starts one: by root, with a file that holds the
# secret a program needs to draw on it. Something to look at, and a note of every key and
# click that arrives.
screen_start() {
    docker exec -d "$A" sh -c 'echo $$ > /work/x.pid; exec Xorg :7 -noreset -config /work/x.conf -auth /work/xauth -logfile /work/x.log >/dev/null 2>&1'
    within 20 a xdpyinfo || fail "the screen did not start"
    a xsetroot -solid "#3b6ea5"
    docker exec -d -e DISPLAY=:7 -e XAUTHORITY=/work/xauth "$A" xclock -geometry 300x300+100+200
    docker exec -d -e DISPLAY=:7 -e XAUTHORITY=/work/xauth "$A" sh -c 'xev -root -event keyboard -event button > /work/xev.log 2>&1'
}
screen_start

owner() { b /work/testowner -state /work/owner.json "$@"; }
agent() { b "$AGENT" --state /work/controller "$@"; }
owner -server "$URL" -password "$PASSWORD" setup >/dev/null
owner allow view control clipboard files >/dev/null
owner unattended on >/dev/null
agent server "$URL" >/dev/null 2>&1
agent enroll "$(owner code)" "Test controller" >/dev/null 2>&1
docker exec -d "$B" sh -c "$AGENT --state /work/controller sign-in > /work/sign-in 2>&1"
sleep 3
owner approve "$(b sed -n 's/^OPEN //p' /work/sign-in)" >/dev/null
sleep 2
# The PC as its app added it before. It hands its place over: the line the server gives
# for that is what the service is added with.
old() { b "$AGENT" --state /work/old "$@"; }
old join "$URL#$(owner code)" "PC in the den" >/dev/null 2>&1 || fail "the app's own entry could not be made"
LINE=$(old handover 2>/dev/null | grep '^http') || fail "the server gave no line for the hand-over"

# 1. The service, started as root. Nobody but root may start it.
a sh -c 'useradd -m tester 2>/dev/null'
if docker exec -u tester "$A" "$APP" service >/dev/null 2>&1; then fail "a normal user started the service"; fi
docker exec -d "$A" sh -c "echo \$\$ > /work/service.pid; exec $APP service >> /work/service.log 2>&1"
within 20 a grep -q "a helper is started on screen :7" "$STATE/service/logs/remvanta.log" || fail "the service started no helper on the screen"
[ "$(a stat -c '%U %a' "$STATE")" = "root 700" ] || fail "the PC's own folder is open to others: $(a stat -c '%U %a' "$STATE")"
pass "the service found the screen and started its helper on it; only root may open the PC's folder"

# 2. The hand-over.
ADDED=$(a "$APP" service-join "$LINE" 2>&1) || fail "the PC was not added: $ADDED"
case $ADDED in *'added as "PC in the den"'*) ;; *) fail "the PC was added in another way: $ADDED" ;; esac
within 20 a grep -q '"online":true' "$STATUS" || fail "the service does not say it is connected"
a grep -q '"unattended":true' "$STATUS" || fail "the service does not say that nobody is asked"
LIST=$(owner devices)
case "$LIST" in *'PC in the den|pc'*) ;; *) fail "the PC is not listed under its name: $LIST" ;; esac
case "$LIST" in *'PC in the den (app)|app'*) ;; *) fail "the app's own entry is not kept as an app only: $LIST" ;; esac
DEVICE=$(a sed -n 's/.*"device_id" *: *"\([^"]*\)".*/\1/p' "$STATE/identity.json")
[ -n "$DEVICE" ] || fail "the PC has no device id"
pass "the service took the PC over from its app: same name, and the app's entry stays as an app only"

# 3. Controlled with nobody asked. A key, a look at the banner, then a click on it.
docker exec -d "$B" sh -c "timeout 60 $AGENT --state /work/controller connect $DEVICE --unattended --keys KeyA,wait:5000,click:0.5:0.012,wait:4000 --frames 100000 > /work/session.log 2>&1"
within 20 a xdotool search --name '^Remvanta sharing banner$' || fail "no banner shows while someone is connected: $(b sh -c 'grep -v OpenH264 /work/session.log | tail -2' | cut -c1-300)"
a import -window root /work/shots/01-banner.png
within 10 a grep -q 'keysym 0x61, a' /work/xev.log || fail "the key typed from far did not arrive"
within 30 b grep -q ended_by_host /work/session.log || fail "the click on the banner did not end the session: $(b sh -c 'grep -v OpenH264 /work/session.log | tail -2' | cut -c1-300)"
within 10 sh -c "! docker exec -e DISPLAY=:7 -e XAUTHORITY=/work/xauth $A xdotool search --name '^Remvanta sharing banner\$' | grep -q ." || fail "the banner stays after the session"
pass "the other computer controlled the PC with nobody asked; the banner showed, and a click on it ended the session"

# 4. Clipboard and a file. The test says whose desktop is in front.
desk() { a sh -c "printf 'Class=$1\nLockedHint=$2\n' > $STATE/service/desk-test"; sleep 2; }
desk user no
TEXT="sent by the test $(date +%s)"
FILE="remvanta-test-$(date +%s).txt"
b sh -c "printf %s '$TEXT' > /work/clip; echo hello > /work/$FILE"
b sh -c "timeout 60 $AGENT --state /work/controller connect $DEVICE --unattended --frames 5 --clipboard-file /work/clip --clipboard-send > /work/clip.log 2>&1" ||
    fail "the clipboard text was not sent: $(b sh -c 'grep -v OpenH264 /work/clip.log | tail -2' | cut -c1-300)"
[ "$(a xclip -o -selection clipboard)" = "$TEXT" ] || fail "the clipboard text did not arrive on the PC's screen"
docker exec -d -e DISPLAY=:7 -e XAUTHORITY=/work/xauth "$A" sh -c 'printf %s "copied on the PC" | xclip -i -selection clipboard -loops 0'
sleep 1
b sh -c "timeout 60 $AGENT --state /work/controller connect $DEVICE --unattended --frames 5 --clipboard-file /work/taken --clipboard-fetch > /work/fetch.log 2>&1" ||
    fail "the PC's clipboard text was not fetched: $(b sh -c 'grep -v OpenH264 /work/fetch.log | tail -2' | cut -c1-300)"
[ "$(b cat /work/taken)" = "copied on the PC" ] || fail "the PC's clipboard text did not arrive"
b sh -c "timeout 60 $AGENT --state /work/controller connect $DEVICE --unattended --frames 5 --files-dir /work/files --send-file /work/$FILE > /work/file.log 2>&1" ||
    fail "the file was not sent: $(b sh -c 'grep -v OpenH264 /work/file.log | tail -2' | cut -c1-300)"
[ "$(a cat "/srv/remvanta-dev/$FILE")" = hello ] || fail "the file did not arrive"
[ "$(a stat -c '%U %a' /srv/remvanta-dev)" = "root 755" ] || fail "the folder for received files: $(a stat -c '%U %a' /srv/remvanta-dev)"
[ "$(docker exec -u tester "$A" cat "/srv/remvanta-dev/$FILE" 2>&1)" = hello ] || fail "a normal user of the PC cannot read the received file: $(a stat -c '%U %a' "/srv/remvanta-dev/$FILE")"
pass "clipboard text goes both ways and a file arrives in the folder every user can read"
desk greeter no
b rm -f /work/taken
if b sh -c "timeout 60 $AGENT --state /work/controller connect $DEVICE --unattended --frames 5 --clipboard-file /work/taken --clipboard-fetch > /work/shut.log 2>&1"; then
    fail "the clipboard was read at the sign-in screen: $(b cat /work/taken | cut -c1-80)"
fi
case $(b sh -c 'grep -v OpenH264 /work/shut.log | tail -1') in *CLIPBOARD* | *clipboard*) ;; *) fail "the clipboard request at the sign-in screen ended in another way: $(b sh -c 'grep -v OpenH264 /work/shut.log | tail -1' | cut -c1-200)" ;; esac
desk user yes
if b sh -c "timeout 60 $AGENT --state /work/controller connect $DEVICE --unattended --frames 5 --clipboard-file /work/taken --clipboard-fetch > /work/shut.log 2>&1"; then
    fail "the clipboard was read at the lock screen"
fi
# A lock screen that tells the login service nothing still holds the keyboard.
desk user no
# (The little lock refuses an account without a password: the test user gets one for it.)
a sh -c 'echo "tester:only-for-this-test" | chpasswd && cp /work/xauth /home/tester/xauth && chown tester /home/tester/xauth'
docker exec -d -u tester -e DISPLAY=:7 -e XAUTHORITY=/home/tester/xauth "$A" sh -c 'echo $$ > /tmp/lock.pid; exec xtrlock'
sleep 3
# shellcheck disable=SC2016  # the container's shell expands this, not this one
a sh -c '[ "$(cat /proc/"$(cat /tmp/lock.pid)"/comm)" = xtrlock ]' || fail "the test's own lock screen did not start"
if b sh -c "timeout 60 $AGENT --state /work/controller connect $DEVICE --unattended --frames 5 --clipboard-file /work/taken --clipboard-fetch > /work/shut.log 2>&1"; then
    fail "the clipboard was read behind a lock screen that holds the keyboard"
fi
# shellcheck disable=SC2016  # the container's shell expands this, not this one
a sh -c 'kill "$(cat /tmp/lock.pid)"'
sleep 2
b sh -c "timeout 60 $AGENT --state /work/controller connect $DEVICE --unattended --frames 5 --clipboard-file /work/taken --clipboard-fetch > /work/open.log 2>&1" ||
    fail "the clipboard stays shut after the lock screen is gone: $(b sh -c 'grep -v OpenH264 /work/open.log | tail -2' | cut -c1-300)"
pass "the clipboard stays shut at the sign-in screen and at the lock screen, also one that only holds the keyboard"

# 5. The administrator's switch, and the question a person answers with the mouse.
SAID=$(a "$APP" service-unattended off) || fail "the switch: $SAID"
within 10 a grep -q '"unattended":false' "$STATUS" || fail "the service does not say that a person is asked now"
# Where on the question the mouse goes: $1 is how far across, in quarters.
answer() {
    within 20 a xdotool search --name '^Remvanta question$' || fail "no question shows"
    id=$(a xdotool search --name '^Remvanta question$' | tail -1)
    [ -z "${2:-}" ] || a import -window root "/work/shots/$2"
    eval "$(a xdotool getwindowgeometry --shell "$id")"
    a xdotool mousemove $((X + WIDTH * $1 / 4)) $((Y + HEIGHT - 34)) click 1
}
ask() { docker exec -d "$B" sh -c "timeout 60 $AGENT --state /work/controller connect $DEVICE --frames 5 > /work/asked.log 2>&1; echo \$? > /work/asked.code"; }
desk user no
b rm -f /work/asked.code
ask
answer 1 02-question.png
within 30 b test -s /work/asked.code || fail "the session a person said yes to did not end"
[ "$(b cat /work/asked.code)" = 0 ] || fail "a yes did not let the session in: $(b sh -c 'grep -v OpenH264 /work/asked.log | tail -2' | cut -c1-300)"
a grep -q "the person here said yes" "$STATE/logs/remvanta.log" || fail "the PC's log does not show the yes"
b rm -f /work/asked.code
ask
answer 3
within 30 b test -s /work/asked.code || fail "the session a person said no to did not end"
[ "$(b cat /work/asked.code)" != 0 ] || fail "a no let the session in"
# The server goes away and comes back while the question is open, and passes it on again.
b rm -f /work/asked.code
ask
within 20 a xdotool search --name '^Remvanta question$' || fail "no question shows before the server restarts"
docker restart -t 5 "$NAME" >/dev/null
within 20 a grep -q '"online":false' "$STATUS" || fail "the service did not notice that the server was away"
within 30 a grep -q '"online":true' "$STATUS" || fail "the service did not come back to the server"
sleep 2
OPEN=$(a xdotool search --name '^Remvanta question$' | wc -l)
[ "$OPEN" -eq 1 ] || fail "$OPEN questions show for one request after a reconnect"
answer 1
within 30 b test -s /work/asked.code || fail "the session a person said yes to after a reconnect did not end"
[ "$(b cat /work/asked.code)" = 0 ] || fail "a yes after a reconnect did not let the session in: $(b sh -c 'grep -v OpenH264 /work/asked.log | tail -2' | cut -c1-300)"
if a xdotool search --name '^Remvanta question$' >/dev/null 2>&1; then fail "a question is left after the answer"; fi
pass "a reconnect while the question is open does not ask a second time, and the answer still counts"
desk greeter no
b rm -f /work/asked.code
ask
within 30 b test -s /work/asked.code || fail "the request at the sign-in screen did not end"
[ "$(b cat /work/asked.code)" != 0 ] || fail "a request that needs a person got in at the sign-in screen"
a grep -q "nobody can be asked here" "$STATE/logs/remvanta.log" || fail "the PC's log does not show the refusal"
a "$APP" service-unattended on >/dev/null || fail "the switch back"
within 10 a grep -q '"unattended":true' "$STATUS" || fail "the service does not say that nobody is asked again"
pass "with nobody-is-here off the person is asked: Yes lets the session in, No does not, and at the sign-in screen nobody is asked"

# 6. Any user can start a program that is named like an X server and says it is a screen:
# one of their own making, and a link to a system program that becomes root and waits.
a sh -c 'cp /usr/bin/tail /home/tester/Xorg && : > "/home/tester/:9" && mkdir -p /home/tester/link && ln -s /usr/bin/su /home/tester/link/Xorg && chown -R tester /home/tester'
HELPER=$(a pgrep -f "$APP helper" | head -1)
docker exec -d -u tester -w /home/tester "$A" sh -c 'echo $$ > /tmp/fake.pid; exec ./Xorg -f :9'
docker exec -d -u tester -w /home/tester/link "$A" sh -c 'sleep 60 | ./Xorg -s :9 root & echo $! > /tmp/link.pid; wait'
sleep 6
[ "$(a cat /proc/"$(a cat /tmp/fake.pid)"/comm)" = Xorg ] || fail "the test's own pretend screen did not start"
LINKED=$(a pgrep -u root -f '^\./Xorg -s :9 root$' | head -1)
[ -n "$LINKED" ] || fail "the test's link to a program that becomes root did not start: $(a ps -eo user,comm,args | grep '[X]org' | tr '\n' ' ')"
[ "$(a pgrep -f "$APP helper" | head -1)" = "$HELPER" ] || fail "a user's program named like an X server took the helper away"
a grep -q '"online":true' "$STATUS" || fail "the PC went away when a user started a pretend screen"
a grep -q no_screen "$STATUS" && fail "the service lost its screen to a pretend one"
# shellcheck disable=SC2016  # the container's shell expands this, not this one
[ "$(a cat /proc/"$LINKED"/comm)" = Xorg ] || fail "the test's link does not carry an X server's name"
# shellcheck disable=SC2016  # the container's shell expands this, not this one
a sh -c 'kill "$(cat /tmp/fake.pid)" "$(cat /tmp/link.pid)" '"$LINKED"' 2>/dev/null' || true
pass "a program a normal user names like an X server does not take the screen away, nor does a link to one that becomes root"

# 8. Direct connections, by the PC's address.
IP=$(docker inspect -f "{{(index .NetworkSettings.Networks \"$NAME\").IPAddress}}" "$A")
B_IP=$(docker inspect -f "{{(index .NetworkSettings.Networks \"$NAME\").IPAddress}}" "$B")
# One command of the core on each line, as the app says them; the answers come back.
admin() { docker exec -i "$A" "$APP" service-direct; }
if printf '{"cmd":"state"}\n' | docker exec -i -u tester "$A" "$APP" service-direct 2>/dev/null | grep -q '"ok":true'; then fail "a normal user changed the service's direct connections"; fi
SAID=$(printf '%s\n' '{"cmd":"direct_password","password":"meadow-lamp-river"}' '{"cmd":"direct_host","enabled":true}' '{"cmd":"set_unattended","enabled":false}' | admin)
[ "$(echo "$SAID" | grep -c '"ok":true')" = 2 ] || fail "the password and the switch were not taken: $(echo "$SAID" | cut -c1-300)"
echo "$SAID" | tail -1 | grep -q '"ok":false' || fail "another setting could be changed this way"
within 10 a grep -q '"listening":true' "$STATUS" || fail "the status does not say that the PC can be reached directly"
desk greeter no
b sh -c 'echo meadow-lamp-river > /work/word'
b timeout 30 "$AGENT" --state /work/finder find 2>/dev/null | grep -q "\"address\":\"$IP\"" || fail "the PC is not found on the network at its sign-in screen"
b sh -c "timeout 60 $AGENT --state /work/visitor connect --direct $IP --direct-password-file /work/word --frames 5 > /work/direct.log 2>&1" ||
    fail "the PC cannot be reached directly at its sign-in screen: $(b sh -c 'grep -v OpenH264 /work/direct.log | tail -2' | cut -c1-300)"
b sh -c "timeout 60 $AGENT --state /work/visitor connect --direct $IP --frames 5 > /work/direct.log 2>&1" || fail "the second time a password is needed"
# An app that had direct connections of its own, and a computer that knew it.
docker exec -d "$B" sh -c "echo \$\$ > /work/before.pid; exec $AGENT --state /work/before host --direct --direct-password-file /work/word --test-pattern > /work/before.log 2>&1"
within 20 b grep -q '"listening":true' /work/before.log || fail "the app of before did not start"
b sh -c "timeout 60 $AGENT --state /work/friend connect --direct $B_IP --direct-password-file /work/word --frames 5 > /work/friend.log 2>&1" || fail "the app of before was not reached"
# shellcheck disable=SC2016  # the container's shell expands this, not this one
b sh -c 'kill "$(cat /work/before.pid)"'
# Asked while the helper is only starting, as right after the setup: the answer is still the key.
a sh -c "kill \$(pgrep -f '$APP helper' | head -1)"
KEY=$(echo '{"cmd":"direct_key"}' | admin | sed -n 's/.*"public_key":"\([^"]*\)".*/\1/p')
[ -n "$KEY" ] || fail "the service gave no key"
GIVEN=$(b "$AGENT" --state /work/before tell "{\"cmd\":\"direct_give\",\"public_key\":\"$KEY\"}" 2>/dev/null | sed -n 's/^{"event":"direct_given","given":\(.*\)}$/\1/p')
[ -n "$GIVEN" ] || fail "the app handed nothing over"
echo "{\"cmd\":\"direct_take\",\"given\":$GIVEN}" | admin | grep -q '"ok":true' || fail "the service did not take over"
APP_ID=$(b sed -n 's/^  "device_id": "\([0-9a-f-]*\)".*/\1/p' /work/before/direct/book.json)
b "$AGENT" --state /work/friend tell "{\"cmd\":\"direct_saved\",\"device_id\":\"$APP_ID\",\"address\":\"$IP\"}" >/dev/null 2>&1
b sh -c "timeout 60 $AGENT --state /work/friend connect --direct $IP --frames 5 > /work/friend.log 2>&1" ||
    fail "a computer that knew the app was not let in by the service: $(b sh -c 'grep -v OpenH264 /work/friend.log | tail -2' | cut -c1-300)"
a grep -q "192.168\|$B_IP" "$STATUS" && fail "the status shows other computers' addresses"
a sh -c "grep -rqF meadow-lamp-river $STATE /run/remvanta-dev /work/service.log" && fail "the password is written somewhere on the PC"
pass "the service is reached by address and password at the sign-in screen, and took over from an app without the other computer noticing"

# 7. The screen goes and comes back; then the service stops.
# shellcheck disable=SC2016  # the container's shell expands this, not this one
a sh -c 'kill "$(cat /work/x.pid)"'
within 30 a grep -q '"no_screen":true' "$STATUS" || fail "the app is not told that there is no screen to share"
a grep -q '"online":false' "$STATUS" || fail "the app is told the PC is connected with no screen"
screen_start
within 60 sh -c "docker exec $A grep -q '\"online\":true' $STATUS && ! docker exec $A grep -q no_screen $STATUS" || fail "the helper did not come back with the screen"
b sh -c "timeout 60 $AGENT --state /work/controller connect $DEVICE --unattended --frames 5 > /work/back.log 2>&1" ||
    fail "the PC cannot be reached after its screen came back: $(b sh -c 'grep -v OpenH264 /work/back.log | tail -2' | cut -c1-300)"
# shellcheck disable=SC2016  # the container's shell expands this, not this one
a sh -c 'kill "$(cat /work/service.pid)"'
within 15 sh -c "! docker exec $A pgrep -f '$APP helper' | grep -q ." || fail "the helper stays when its service is gone"
pass "the helper follows the screen, the app is told when there is none, and the helper ends with its service"

echo "all checks passed"
