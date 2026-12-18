#!/bin/sh
# End-to-end test between two operating systems: this computer controls a Linux computer.
#
#   sh scripts/e2e-linux.sh remvanta:test <this computer's LAN address>
#
# The Linux computer is a container with a virtual X11 screen (Xvfb, 1280x800) that runs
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
(cd "$ROOT/server" && go build -o "$WORK/testowner" ./cmd/remvanta-testowner)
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
owner allow view control

# The Linux computer: a virtual screen with two windows on it, and a recorder of what the
# X server receives.
docker run -d --name "$HOSTBOX" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sh -c '
    mkdir -p /work && Xvfb :7 -screen 0 1280x800x24 >/dev/null 2>&1 &
    sleep 1; export DISPLAY=:7
    xclock -geometry 300x300+100+60 & xeyes -geometry 300x200+800+120 &
    xev -root -event keyboard -event button > /work/xev.log 2>&1 &
    sleep infinity' >/dev/null
linux() { docker exec -e DISPLAY=:7 "$HOSTBOX" "$@"; }
sleep 2
linux test -x /target/debug/remvanta-agent || fail "the Linux build is missing: run apps/linux/build.sh core"
linux /target/debug/remvanta-agent --state /work/host server "http://$NAME:8080" >/dev/null 2>&1 || fail "the Linux computer could not reach the server"
linux /target/debug/remvanta-agent --state /work/host enroll "$(owner code)" "Linux test host" >/dev/null 2>&1 || fail "the Linux computer could not enroll"
HOST_ID=$(linux sed -n 's/.*"device_id": *"\([0-9a-f-]*\)".*/\1/p' /work/host/identity.json)
[ -n "$HOST_ID" ] || fail "the Linux computer has no device id"
docker exec -d -e DISPLAY=:7 "$HOSTBOX" sh -c '/target/debug/remvanta-agent --state /work/host host --approve --system-input > /work/host.log 2>&1'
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
echo "PASS: a session from $(uname -s) to Linux ($size)"
