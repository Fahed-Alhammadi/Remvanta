#!/bin/sh
# End-to-end test between two operating systems: this computer controls a Linux computer.
#
#   sh scripts/e2e-linux.sh remvanta:test <this computer's LAN address>
#
# The Linux computer is a container with an X server that has two screens (1280x800, and
# 1024x768 to its right; the dummy video driver) and runs
# the Linux build of the core. This computer runs its own build as the controller. They
# meet through the server image. Its relay is offered in case the two cannot reach each
# other directly; the test prints which way the pictures went. Input is applied to the
# virtual screen for real (XTEST) and then read back from the X server.
#
# Needs: the Linux build (apps/linux/build.sh core), the server image, Go and Rust.
# Starts the containers remvanta-e2e-linux and remvanta-e2e-linux-host and the network
# remvanta-e2e-linux, on port 18084, and removes them afterwards. For the length of the test
# it publishes the relay ports (3478 and 49160-49179/udp) on every address of this computer.
set -eu

IMAGE="${1:?usage: scripts/e2e-linux.sh <image> <LAN address>}"
RELAY="${2:?usage: scripts/e2e-linux.sh <image> <LAN address>}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-linux
HOSTBOX=remvanta-e2e-linux-host
PORT=18084
WORK=$(mktemp -d)
SIGNIN_PID=""

cleanup() {
    status=$?
    [ -n "$SIGNIN_PID" ] && kill "$SIGNIN_PID" 2>/dev/null || true
    wait 2>/dev/null || true
    if [ "$status" -ne 0 ]; then
        echo "---- linux host" >&2
        docker exec "$HOSTBOX" sh -c 'tail -20 /work/host.log' >&2 2>/dev/null || true
        [ -f "$WORK/controller.log" ] && { echo "---- controller" >&2; tail -20 "$WORK/controller.log" >&2; }
    fi
    docker rm -fv "$HOSTBOX" "$NAME" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$HOSTBOX" "$NAME" >/dev/null 2>&1 || true
docker network rm "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }

(cd "$ROOT/core" && cargo build --quiet -p remvanta-agent)
gobuild "$WORK/testowner" ./cmd/remvanta-testowner
AGENT="$ROOT/core/target/debug/remvanta-agent"
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"

docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" -p "127.0.0.1:$PORT:8080" -p "3478:3478/udp" -p "3478:3478/tcp" \
    -p "49160-49179:49160-49179/udp" \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$RELAY" -e REMVANTA_EXTERNAL_IP="$RELAY" \
    -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
URL="http://127.0.0.1:$PORT"
i=0
until curl -fsS "$URL/readyz" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 120 ] || fail "the server did not become ready"
    sleep 0.5
done

owner() { "$WORK/testowner" -state "$WORK/owner.json" "$@"; }
owner -server "$URL" -password "$PASSWORD" setup
owner allow view control audio

# The Linux computer: a virtual screen with two windows on it, and a recorder of what the
# X server receives.
docker run -d --name "$HOSTBOX" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sleep infinity >/dev/null
docker cp -q "$ROOT/scripts/lib/two-screens.sh" "$HOSTBOX:/two-screens.sh"
docker exec -d "$HOSTBOX" sh /two-screens.sh
docker cp -q "$ROOT/scripts/lib/test-sound.sh" "$HOSTBOX:/test-sound.sh"
docker exec -d "$HOSTBOX" sh /test-sound.sh
linux() { docker exec -e DISPLAY=:7 "$HOSTBOX" "$@"; }
i=0
until linux test -f /work/ready 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 60 ] || fail "the Linux computer's two screens did not start"
    sleep 0.5
done
[ "$(linux xrandr --listmonitors | sed -n 's/^Monitors: //p')" = "2" ] || fail "the Linux computer does not have two screens"
linux test -x /target/debug/remvanta-agent || fail "the Linux build is missing: run apps/linux/build.sh core"
linux /target/debug/remvanta-agent --state /work/host server "http://$NAME:8080" >/dev/null 2>&1 || fail "the Linux computer could not reach the server"
linux /target/debug/remvanta-agent --state /work/host enroll "$(owner code)" "Linux test host" >/dev/null 2>&1 || fail "the Linux computer could not enroll"
HOST_ID=$(linux sed -n 's/.*"device_id": *"\([0-9a-f-]*\)".*/\1/p' /work/host/identity.json)
[ -n "$HOST_ID" ] || fail "the Linux computer has no device id"
linux test -f /work/sound-ready || sleep 3
linux test -f /work/sound-ready || fail "the Linux computer's sound server did not start"
docker exec -d -e DISPLAY=:7 -e XDG_RUNTIME_DIR=/work/run "$HOSTBOX" sh -c '/target/debug/remvanta-agent --state /work/host host --approve --system-input --audio > /work/host.log 2>&1'
pass "the Linux build enrolled and is waiting for requests"

"$AGENT" --state "$WORK/controller" server "$URL" >/dev/null 2>&1
"$AGENT" --state "$WORK/controller" enroll "$(owner code)" "Controller on $(uname -s)" >/dev/null 2>&1 || fail "the controller could not enroll"
"$AGENT" --state "$WORK/controller" sign-in >"$WORK/signin.log" 2>&1 &
SIGNIN_PID=$!
i=0
until grep -q '^OPEN ' "$WORK/signin.log" 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 100 ] || fail "the controller did not ask to sign in"
    sleep 0.2
done
owner approve "$(sed -n 's/^OPEN //p' "$WORK/signin.log")"
wait "$SIGNIN_PID" || fail "sign-in did not finish"
SIGNIN_PID=""
sleep 2

before=$(linux xdotool getmouselocation --shell | tr '\n' ' ')
"$AGENT" --state "$WORK/controller" connect "$HOST_ID" --control --frames 90 --snapshot "$WORK/frame.png" >"$WORK/controller.log" 2>&1 \
    || fail "the session did not work"
result=$(grep '"result":"frames"' "$WORK/controller.log" | tail -1)
size=$(grep '"state":"connected"' "$WORK/controller.log" | tail -1 | sed -n 's/.*"route":"\([a-z]*\)".*"width":\([0-9]*\),"height":\([0-9]*\).*/\2x\3 over \1/p')
echo "    $result"
echo "    picture: $size"
[ "${size%% *}" = "1280x800" ] || fail "the picture is not the Linux screen's size"
colours=$(echo "$result" | sed -n 's/.*"distinct_colours":\([0-9]*\).*/\1/p')
[ "${colours:-0}" -ge 3 ] || fail "the picture is blank"
pass "this computer received 90 pictures of the Linux screen ($size)"

sleep 1
after=$(linux xdotool getmouselocation --shell | tr '\n' ' ')
echo "    pointer before: $before"
echo "    pointer after:  $after"
# The test moves to 25% across and 75% down: 0.25 * 1279 = 320, 0.75 * 799 = 599.
echo "$after" | grep -q 'X=320 Y=599' || fail "the pointer on the Linux screen is not where the controller put it"
pass "the pointer on the Linux screen is where the controller put it"
linux cat /work/xev.log >"$WORK/xev.log"
grep -q 'ButtonPress' "$WORK/xev.log" || fail "the click did not reach the X server"
grep -A3 'KeyPress' "$WORK/xev.log" | grep -q 'keycode 38 ' || fail "the key did not reach the X server as the A key"
presses=$(grep -c 'KeyPress' "$WORK/xev.log" || true)
releases=$(grep -c 'KeyRelease' "$WORK/xev.log" || true)
[ "$presses" = "$releases" ] || fail "a key was left held down ($presses pressed, $releases released)"
pass "the click and the A key reached the X server, and nothing was left held down"

# The Linux computer has a second screen, 1024x768, to the right of the first.
picture() { grep '"result":"frames"' "$1" | tail -1 | sed -n 's/.*"height":\([0-9]*\).*"width":\([0-9]*\).*/\2x\1/p'; }
"$AGENT" --state "$WORK/controller" connect "$HOST_ID" --display 1 --frames 60 --snapshot "$WORK/second.png" >"$WORK/controller.log" 2>&1 \
    || fail "a session that only watches could not change to the second screen: $(tail -1 "$WORK/controller.log")"
[ "$(picture "$WORK/controller.log")" = "1024x768" ] || fail "the picture is not the second screen's size: $(picture "$WORK/controller.log")"
colours=$(grep '"result":"frames"' "$WORK/controller.log" | tail -1 | sed -n 's/.*"distinct_colours":\([0-9]*\).*/\1/p')
[ "${colours:-0}" -ge 3 ] || fail "the picture of the second screen is blank"
pass "a session that only watches changed to the second screen (1024x768)"

"$AGENT" --state "$WORK/controller" connect "$HOST_ID" --frames 30 --snapshot "$WORK/first.png" >"$WORK/controller.log" 2>&1 || fail "the next session did not work"
[ "$(picture "$WORK/controller.log")" = "1280x800" ] || fail "the next session did not start on the first screen: $(picture "$WORK/controller.log")"
pass "the next session starts on the first screen again"

"$AGENT" --state "$WORK/controller" connect "$HOST_ID" --control --display 1 --frames 60 --snapshot "$WORK/second.png" >"$WORK/controller.log" 2>&1 \
    || fail "the session on the second screen did not work"
sleep 1
after=$(linux xdotool getmouselocation --shell | tr '\n' ' ')
echo "    pointer on the second screen: $after"
# 25% across and 75% down the second screen: 1280 + 0.25 * 1023 = 1536, 0.75 * 767 = 575.
echo "$after" | grep -q 'X=1536 Y=575' || fail "the pointer is not where the controller put it on the second screen"
pass "the pointer lands inside the second screen when that one is shared"

# The Linux computer plays a 660 Hz tone into its sound server. The host records what that
# server plays, and the controller measures what arrives. Nothing is played on this computer.
"$AGENT" --state "$WORK/controller" connect "$HOST_ID" --hear --frames 30 >"$WORK/controller.log" 2>&1 \
    || fail "the Linux computer's sound did not arrive: $(grep -v '^{' "$WORK/controller.log" | tail -1)"
hertz=$(sed -n 's/.*"hertz":\([0-9]*\).*"result":"sound".*/\1/p' "$WORK/controller.log" | tail -1)
[ "${hertz:-0}" -ge 650 ] && [ "${hertz:-0}" -le 670 ] || fail "what arrived is not the 660 Hz tone the Linux computer plays: ${hertz:-nothing} Hz"
pass "the sound the Linux computer plays is heard on this one ($hertz Hz)"

if "$AGENT" --state "$WORK/controller" connect "$HOST_ID" --display 5 --frames 5 >"$WORK/controller.log" 2>&1; then
    fail "a screen that does not exist was accepted"
fi
grep -q 'DISPLAY_MISSING' "$WORK/controller.log" || fail "asking for a missing screen failed for another reason: $(tail -1 "$WORK/controller.log")"
pass "a screen that does not exist cannot be chosen"
echo "PASS: a session from $(uname -s) to Linux ($size)"
