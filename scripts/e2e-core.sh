#!/bin/sh
# End-to-end test of the Rust core: a host and a controller, both on this computer, find
# each other through a real server image, verify each other, and the controller receives
# the host's screen and sends it input.
#
#   sh scripts/e2e-core.sh remvanta:test
#   REMVANTA_E2E_RELAY=<this computer's LAN address> sh scripts/e2e-core.sh remvanta:test
#
# The second form forces all media through the image's relay (coturn). For the length of
# the test it publishes the relay ports (3478 and 49160-49179/udp) on every address of this
# computer, because a Docker virtual machine cannot bind the computer's own LAN address.
#
# Without Docker: give "-" as the image and a PostgreSQL the test may use. It then builds and
# runs the server program itself on a database named remvanta_e2e_core that it makes and
# drops. There is no relay in this form, so REMVANTA_E2E_RELAY cannot be used with it.
#   REMVANTA_TEST_DATABASE_URL=postgres://postgres@127.0.0.1:55432/remvanta_test sh scripts/e2e-core.sh -
#
# It starts one container named remvanta-e2e-core on port 18082 and removes it afterwards.
# The host captures this computer's real screen: on macOS the program that runs this script
# needs the Screen Recording permission. With REMVANTA_E2E_PATTERN=1 the host sends a drawn
# picture instead, which needs no permission (for CI). Input goes to a log file, never to
# the computer.
set -eu

IMAGE="${1:?usage: scripts/e2e-core.sh <image>, or - with REMVANTA_TEST_DATABASE_URL set}"
BASE_DB=""
if [ "$IMAGE" = "-" ]; then
    : "${REMVANTA_TEST_DATABASE_URL:?set it to a PostgreSQL the test may use}"
    BASE_DB=${REMVANTA_TEST_DATABASE_URL%/*}
    [ -z "${REMVANTA_E2E_RELAY:-}" ] || { echo "the relay test needs the image" >&2; exit 64; }
fi
SERVER_PID=""
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-core
# REMVANTA_E2E_PORT: another port, when 18082 is in use on the Docker computer.
PORT=${REMVANTA_E2E_PORT:-18082}
RELAY=${REMVANTA_E2E_RELAY:-}
WORK=$(mktemp -d)
HOST_PID=""
SIGNIN_PID=""
APP_PID=""

cleanup() {
    status=$?
    [ -n "$APP_PID" ] && kill "$APP_PID" 2>/dev/null || true
    [ -n "$HOST_PID" ] && kill "$HOST_PID" 2>/dev/null || true
    [ -n "$SIGNIN_PID" ] && kill "$SIGNIN_PID" 2>/dev/null || true
    [ -n "$SERVER_PID" ] && kill "$SERVER_PID" 2>/dev/null || true
    wait 2>/dev/null || true
    if [ "$status" -ne 0 ]; then
        for f in host.log controller.log; do
            [ -f "$WORK/$f" ] && { echo "---- $f" >&2; tail -30 "$WORK/$f" >&2; }
        done
        echo "---- server log" >&2
        if [ -n "$BASE_DB" ]; then tail -30 "$WORK/server.log" >&2 || true; else docker logs "$NAME" 2>&1 | tail -30 >&2 || true; fi
    fi
    if [ -n "$BASE_DB" ]; then
        if [ -x "$WORK/e2edb" ]; then "$WORK/e2edb" drop "$BASE_DB" remvanta_e2e_core || true; fi
    else
        docker rm -fv "$NAME" >/dev/null 2>&1 || true
    fi
    # REMVANTA_E2E_LOGS=<folder> keeps the two devices' logs, to look into a failure.
    if [ -n "${REMVANTA_E2E_LOGS:-}" ]; then
        mkdir -p "$REMVANTA_E2E_LOGS" && cp "$WORK"/*.log "$REMVANTA_E2E_LOGS"/ 2>/dev/null || true
    fi
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
[ -n "$BASE_DB" ] || docker rm -fv "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }

echo "building the agent and the test owner"
(cd "$ROOT/core" && cargo build --quiet -p remvanta-agent)
gobuild "$WORK/testowner" ./cmd/remvanta-testowner
AGENT="$ROOT/core/target/debug/remvanta-agent"
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"

if [ -n "$BASE_DB" ]; then
    mkdir -p "$WORK/data"
    gobuild "$WORK/remvanta" ./cmd/remvanta && gobuild "$WORK/e2edb" ./cmd/remvanta-e2edb && "$WORK/e2edb" create "$BASE_DB" remvanta_e2e_core
    REMVANTA_LISTEN="127.0.0.1:$PORT" REMVANTA_DATABASE_URL="$BASE_DB/remvanta_e2e_core" REMVANTA_DATA_DIR="$WORK/data" \
        REMVANTA_ADMIN_USERNAME=admin REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$WORK/remvanta" serve >"$WORK/server.log" 2>&1 &
    SERVER_PID=$!
elif [ -n "$RELAY" ]; then
    # shellcheck disable=SC2086
    docker run -d --name "$NAME" -p "127.0.0.1:$PORT:8080" -p "3478:3478/udp" -p "3478:3478/tcp" \
        -p "49160-49179:49160-49179/udp" \
        --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
        -e REMVANTA_RELAY_HOST="$RELAY" -e REMVANTA_EXTERNAL_IP="$RELAY" \
        -e REMVANTA_ORGANIZATION="${REMVANTA_E2E_ORGANIZATION:-Remvanta}" \
        -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
    export REMVANTA_RELAY_ONLY=1
else
    docker run -d --name "$NAME" -p "127.0.0.1:$PORT:8080" \
        --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
        -e REMVANTA_ORGANIZATION="${REMVANTA_E2E_ORGANIZATION:-Remvanta}" \
        -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
fi
URL="http://127.0.0.1:$PORT"
i=0
until curl -fsS "$URL/readyz" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 120 ] || fail "the server did not become ready"
    sleep 0.5
done

owner() { "$WORK/testowner" -state "$WORK/owner.json" "$@"; }
owner -server "$URL" -password "$PASSWORD" setup
# A new server's policy allows viewing only. The owner allows control, as in the console.
owner allow view control clipboard files

# The host is added the way a person does it: one pasted line with the server's address and
# the code. That also turns on its switch for connecting when nobody is there. The
# controller goes the older way, address first and then the code.
"$AGENT" --state "$WORK/host" join " \"$URL#$(owner code)\" " "Test host" >>"$WORK/host.log" 2>&1 || fail "host: the pasted line was not accepted"
grep -q '"unattended": *true' "$WORK/host/identity.json" || fail "the pasted line did not turn on the host's switch for unattended access"
if "$AGENT" --state "$WORK/spare3" join "$URL" >"$WORK/join.log" 2>&1; then fail "a line without a code was accepted"; fi
grep -q 'BAD_LINE' "$WORK/join.log" || fail "a line without a code failed for another reason: $(tail -2 "$WORK/join.log")"
"$AGENT" --state "$WORK/controller" server "$URL" >>"$WORK/controller.log" 2>&1 || fail "controller: the server was not accepted"
"$AGENT" --state "$WORK/controller" enroll "$(owner code)" "Test controller" >>"$WORK/controller.log" 2>&1 || fail "controller: enrollment failed"
for device in host controller; do
    [ "$(stat -f '%Lp' "$WORK/$device/device.key" 2>/dev/null || stat -c '%a' "$WORK/$device/device.key")" = "600" ] || fail "$device: the device key is readable by others"
done
pass "one pasted line adds a computer and turns on its unattended switch; both devices keep their key private"

# A second use of a code must fail.
used=$(owner code)
"$AGENT" --state "$WORK/spare" server "$URL" >/dev/null 2>&1
"$AGENT" --state "$WORK/spare" enroll "$used" >/dev/null 2>&1 || fail "a fresh code was refused"
"$AGENT" --state "$WORK/spare2" server "$URL" >/dev/null 2>&1
if "$AGENT" --state "$WORK/spare2" enroll "$used" >/dev/null 2>&1; then fail "an enrollment code worked twice"; fi
pass "an enrollment code works once"

# The person signs in through the browser; here the test owner plays the browser.
"$AGENT" --state "$WORK/controller" sign-in >"$WORK/signin.log" 2>&1 &
SIGNIN_PID=$!
i=0
until grep -q '^OPEN ' "$WORK/signin.log" 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 100 ] || fail "the app did not ask to open the sign-in page"
    sleep 0.2
done
owner approve "$(sed -n 's/^OPEN //p' "$WORK/signin.log")"
wait "$SIGNIN_PID" || fail "sign-in did not finish: $(tail -3 "$WORK/signin.log")"
SIGNIN_PID=""
[ "$(stat -f '%Lp' "$WORK/controller/refresh.token" 2>/dev/null || stat -c '%a' "$WORK/controller/refresh.token")" = "600" ] || fail "the refresh token is readable by others"
pass "the controller signed a person in with the authorization code flow"

PATTERN=""
[ "${REMVANTA_E2E_PATTERN:-}" != 1 ] || PATTERN="--test-pattern"
# shellcheck disable=SC2086
"$AGENT" --state "$WORK/host" host --approve --input-log "$WORK/input.log" $PATTERN >>"$WORK/host.log" 2>&1 &
HOST_PID=$!
HOST_ID=$(sed -n 's/.*"device_id": *"\([0-9a-f-]*\)".*/\1/p' "$WORK/host/identity.json")
[ -n "$HOST_ID" ] || fail "the host has no device id"

# Without a signed-in person a device cannot start a session.
if "$AGENT" --state "$WORK/spare" connect "$HOST_ID" --frames 1 >"$WORK/spare.log" 2>&1; then fail "a device with nobody signed in started a session"; fi
grep -q 'SIGNED_OUT' "$WORK/spare.log" || fail "unexpected refusal: $(tail -2 "$WORK/spare.log")"
pass "a device with nobody signed in cannot start a session"

"$AGENT" --state "$WORK/controller" connect "$HOST_ID" --control --frames 90 --snapshot "$WORK/frame.png" >>"$WORK/controller.log" 2>&1 \
    || fail "the session did not work"
result=$(grep '"result":"frames"' "$WORK/controller.log" | tail -1)
echo "    $result"
echo "    picture: $(grep '"state":"connected"' "$WORK/controller.log" | tail -1 | sed -n 's/.*"width":\([0-9]*\),"height":\([0-9]*\).*/\1 x \2/p')"
want_route=direct
[ -z "$RELAY" ] || want_route=relay
grep '"state":"connected"' "$WORK/controller.log" | grep -q "\"route\":\"$want_route\"" || fail "the controller's route is not $want_route"
grep '"state":"connected"' "$WORK/host.log" | grep -q "\"route\":\"$want_route\"" || fail "the host's route is not $want_route"
pass "the controller received 90 frames of the host's screen ($want_route)"

colours=$(echo "$result" | sed -n 's/.*"distinct_colours":\([0-9]*\).*/\1/p')
[ "${colours:-0}" -ge 8 ] || fail "the received picture is blank ($colours colours): screen capture was probably refused"
pass "the picture is a real screen, not a blank one ($colours colour groups)"

grep '"state":"connected"' "$WORK/controller.log" | grep -q '"trust":"unverified"' || fail "a first connection must be shown as not yet verified"
code_seen=$(grep '"state":"connected"' "$WORK/controller.log" | tail -1 | sed -n 's/.*"verification_code":"\([A-Z2-7-]*\)".*/\1/p')
code_own=$(grep '"event":"state"' "$WORK/host.log" | tail -1 | sed -n 's/.*"verification_code":"\([A-Z2-7-]*\)".*/\1/p')
[ -n "$code_seen" ] && [ "$code_seen" = "$code_own" ] || fail "the code the controller shows ($code_seen) is not the host's own ($code_own)"
pass "first connection is 'not yet verified' and both sides show the same code"

sleep 1
for want in '"t":"move","x":0.25' '"t":"button","button":"left","down":true' '"t":"button","button":"left","down":false' '"t":"key","code":"KeyA","down":true' '"t":"key","code":"KeyA","down":false' '"t":"release_all"'; do
    grep -q "$want" "$WORK/input.log" || fail "the host did not get input $want: $(cat "$WORK/input.log" 2>/dev/null)"
done
if grep -q '"x":7' "$WORK/input.log"; then fail "an out-of-range pointer position reached the host"; fi
pass "approved input reached the host, in order, and everything was released at the end"

grep -q '"state":"ended"' "$WORK/host.log" || fail "the host did not see the session end"
status=$(curl -sS -o /dev/null -w '%{http_code}' "$URL/readyz")
[ "$status" = 200 ] || fail "the server is not healthy after the session"

# View only: the person did not ask for control, so input must not arrive.
: >"$WORK/input.log"
"$AGENT" --state "$WORK/controller" connect "$HOST_ID" --frames 20 >>"$WORK/controller.log" 2>&1 || fail "the second session did not work"
[ ! -s "$WORK/input.log" ] || fail "a view-only session delivered input"
pass "a second, view-only session works and carries no input"

# A device signs in to the server again when its token runs out (every 8 minutes; every 4
# seconds here). A running session must live through that on both sides, and the server's
# repeated "authorized" must not start or judge it a second time.
kill "$HOST_PID" 2>/dev/null || true
wait "$HOST_PID" 2>/dev/null || true
before=$(grep -c 'signing in to the server again' "$WORK/host.log" || true)
# shellcheck disable=SC2086
REMVANTA_TOKEN_LIFE=4 "$AGENT" --state "$WORK/host" host --approve --input-log "$WORK/input.log" $PATTERN >>"$WORK/host.log" 2>&1 &
HOST_PID=$!
sleep 3
REMVANTA_TOKEN_LIFE=4 "$AGENT" --state "$WORK/controller" connect "$HOST_ID" --frames 20 --stay 16 >"$WORK/stay.log" 2>&1 \
    || fail "the session did not live through signing in again: $(tail -5 "$WORK/stay.log")"
cat "$WORK/stay.log" >>"$WORK/controller.log"
after=$(grep -c 'signing in to the server again' "$WORK/host.log" || true)
renewed=$((after - before))
[ "$renewed" -ge 2 ] || fail "the host signed in again only $renewed times during the session"
[ "$(grep -c 'signing in to the server again' "$WORK/stay.log")" -ge 2 ] || fail "the controller did not sign in again during the session"
if grep -q 'PEER_UNVERIFIED\|UNATTENDED_REFUSED' "$WORK/stay.log"; then fail "the session was judged again after signing in again"; fi
pass "a session lives through both devices signing in again ($renewed times on the host)"

# Starts the host again with other options. It runs until the test ends or the next call.
start_host() {
    kill "$HOST_PID" 2>/dev/null || true
    wait "$HOST_PID" 2>/dev/null || true
    # shellcheck disable=SC2086
    "$AGENT" --state "$WORK/host" host "$@" --input-log "$WORK/input.log" $PATTERN >>"$WORK/host.log" 2>&1 &
    HOST_PID=$!
    sleep 3 # time to sign in to the server again
}

# The clipboard: text only, only when asked, at most 64 KiB. A file stands in for each
# device's clipboard, so the real one is never touched.
start_host --approve --clipboard-file "$WORK/host.clip"
clip() { "$AGENT" --state "$WORK/controller" connect "$HOST_ID" --frames 5 --clipboard-file "$WORK/ctl.clip" "$@" >"$WORK/clip.log" 2>&1; }
printf 'from the controller: caf\303\251 "quoted"\nline two' >"$WORK/ctl.clip"
sent_bytes=$(($(wc -c <"$WORK/ctl.clip")))
i=0
until clip --clipboard-send; do
    i=$((i + 1))
    [ "$i" -le 10 ] || fail "the clipboard was not sent: $(tail -2 "$WORK/clip.log")"
    grep -q 'OFFLINE\|CLIPBOARD_NOT_ALLOWED' "$WORK/clip.log" || fail "sending the clipboard failed: $(tail -2 "$WORK/clip.log")"
    sleep 1
done
cmp -s "$WORK/ctl.clip" "$WORK/host.clip" || fail "the host's clipboard is not the text that was sent"
printf 'from the host' >"$WORK/host.clip"
clip --clipboard-fetch || fail "the clipboard was not fetched: $(tail -2 "$WORK/clip.log")"
[ "$(cat "$WORK/ctl.clip")" = "from the host" ] || fail "the controller's clipboard is not the host's text"
pass "clipboard text goes to the host and comes from the host, each only when asked"

# The host's report of the second transfer can reach the server a moment after the session ended.
i=0
until [ "$(owner audit session.clipboard | sort | tr '\n' ' ')" = "from_host 13 to_host $sent_bytes " ]; do
    i=$((i + 1))
    [ "$i" -le 10 ] || fail "the audit log does not have the two transfers: $(owner audit session.clipboard | tr '\n' ' ')"
    sleep 0.5
done
if grep -rq 'from the host\|line two' "$WORK/server.log" 2>/dev/null; then fail "clipboard text reached the server log"; fi
pass "both transfers are in the audit log, with direction and size and without the text"

head -c 70000 /dev/zero | tr '\0' a >"$WORK/ctl.clip"
printf 'kept' >"$WORK/host.clip"
if clip --clipboard-send; then fail "70000 bytes of clipboard text were sent"; fi
grep -q 'CLIPBOARD_TOO_LARGE' "$WORK/clip.log" || fail "expected CLIPBOARD_TOO_LARGE: $(tail -2 "$WORK/clip.log")"
: >"$WORK/host.clip"
if clip --clipboard-fetch; then fail "an empty clipboard was fetched"; fi
grep -q 'CLIPBOARD_NOT_TEXT' "$WORK/clip.log" || fail "expected CLIPBOARD_NOT_TEXT: $(tail -2 "$WORK/clip.log")"
pass "text over 64 KiB is refused, and an empty clipboard gives nothing"

# A host that does not offer its clipboard: asking for it changes nothing.
start_host --approve
printf 'must not arrive' >"$WORK/ctl.clip"
printf 'kept' >"$WORK/host.clip"
i=0
while :; do
    if clip --clipboard-send; then fail "the clipboard went to a host that does not offer it"; fi
    grep -q 'OFFLINE' "$WORK/clip.log" || break
    i=$((i + 1))
    [ "$i" -le 10 ] || fail "the host did not come back"
    sleep 1
done
grep -q 'CLIPBOARD_NOT_ALLOWED' "$WORK/clip.log" || fail "expected CLIPBOARD_NOT_ALLOWED: $(tail -2 "$WORK/clip.log")"
[ "$(cat "$WORK/host.clip")" = "kept" ] || fail "the host's clipboard changed"
pass "a session without the clipboard capability cannot pass the clipboard"

# Files: offered by name and size, written under a temporary name, checked, then named.
mkdir -p "$WORK/outbox"
head -c 3000000 /dev/urandom >"$WORK/outbox/three megabytes.bin"
printf 'a note from the host\n' >"$WORK/outbox/note.txt"
start_host --approve --files-dir "$WORK/host-files"
xfer() { "$AGENT" --state "$WORK/controller" connect "$HOST_ID" --frames 5 --files-dir "$WORK/ctl-files" "$@" >"$WORK/file.log" 2>&1; }
i=0
until xfer --send-file "$WORK/outbox/three megabytes.bin"; do
    i=$((i + 1))
    [ "$i" -le 10 ] || fail "the file was not sent: $(tail -2 "$WORK/file.log")"
    grep -q 'OFFLINE\|FILE_NOT_ALLOWED' "$WORK/file.log" || fail "sending the file failed: $(tail -2 "$WORK/file.log")"
    sleep 1
done
cmp -s "$WORK/outbox/three megabytes.bin" "$WORK/host-files/three megabytes.bin" || fail "the file on the host is not the file that was sent"
xfer --send-file "$WORK/outbox/three megabytes.bin" || fail "the file was not sent a second time: $(tail -2 "$WORK/file.log")"
cmp -s "$WORK/outbox/three megabytes.bin" "$WORK/host-files/three megabytes (2).bin" || fail "the second copy did not get a name of its own"
[ "$(find "$WORK/host-files" -type f | wc -l | tr -d ' ')" = 2 ] || fail "the host's folder has something else in it: $(ls -a "$WORK/host-files")"
pass "a 3 MB file arrives whole on the host, and a second one with the same name replaces nothing"

start_host --approve --files-dir "$WORK/host-files" --offer-file "$WORK/outbox/note.txt"
i=0
until xfer --receive-file; do
    i=$((i + 1))
    [ "$i" -le 10 ] || fail "the host's file was not received: $(tail -2 "$WORK/file.log")"
    grep -q 'OFFLINE' "$WORK/file.log" || fail "receiving the file failed: $(tail -2 "$WORK/file.log")"
    sleep 1
done
grep -q '"state":"offered"' "$WORK/file.log" || fail "the controller was not asked before the file came"
cmp -s "$WORK/outbox/note.txt" "$WORK/ctl-files/note.txt" || fail "the controller did not get the host's file"
pass "a file the host offers reaches the controller after the controller accepts it"

i=0
until [ "$(owner audit session.file | sort | tr '\n' ' ')" = "from_host 21 to_host 3000000 to_host 3000000 " ]; do
    i=$((i + 1))
    [ "$i" -le 10 ] || fail "the audit log does not have the three files: $(owner audit session.file | tr '\n' ' ')"
    sleep 0.5
done
pass "each file is in the audit log with its direction and size"

# A host with no folder for files: nothing can be sent to it.
start_host --approve
i=0
while :; do
    if xfer --send-file "$WORK/outbox/note.txt"; then fail "a file went to a host that takes none"; fi
    grep -q 'OFFLINE' "$WORK/file.log" || break
    i=$((i + 1))
    [ "$i" -le 10 ] || fail "the host did not come back"
    sleep 1
done
grep -q 'FILE_NOT_ALLOWED' "$WORK/file.log" || fail "expected FILE_NOT_ALLOWED: $(tail -2 "$WORK/file.log")"
pass "a session without the files capability cannot pass a file"

# Sound: the host plays a steady 440 Hz tone in place of the computer's sound, so nothing a
# person listens to is recorded. The controller plays nothing; it measures what arrives.
hear() {
    i=0
    until "$AGENT" --state "$WORK/controller" connect "$HOST_ID" --frames 5 "$@" >"$WORK/sound.log" 2>&1; do
        i=$((i + 1))
        grep -q 'OFFLINE' "$WORK/sound.log" && [ "$i" -le 10 ] || return 1
        sleep 1
    done
}
start_host --approve --audio-tone
if hear --hear; then fail "the sound was passed although the policy does not allow it"; fi
grep -q 'SOUND_NOT_GRANTED' "$WORK/sound.log" || fail "asking for sound outside the policy failed for another reason: $(tail -2 "$WORK/sound.log")"
pass "a policy without sound gives a session without it"
owner allow view control clipboard files audio
hear --hear || fail "the sound did not arrive: $(tail -2 "$WORK/sound.log")"
hertz=$(sed -n 's/.*"hertz":\([0-9]*\).*"result":"sound".*/\1/p' "$WORK/sound.log" | tail -1)
[ "${hertz:-0}" -ge 435 ] && [ "${hertz:-0}" -le 445 ] || fail "the sound that arrived is not the 440 Hz tone: ${hertz:-nothing} Hz"
pass "a session that was granted the sound hears the host's 440 Hz tone ($hertz Hz)"
hear || fail "a session without sound did not work: $(tail -2 "$WORK/sound.log")"
if grep -q '"event":"audio"' "$WORK/sound.log"; then fail "a session that did not ask for sound heard it"; fi
pass "a session that did not ask for the sound gets none"
start_host --approve
if hear --hear; then fail "a host that offers no sound was asked for it and agreed"; fi
grep -q 'SOUND_NOT_GRANTED' "$WORK/sound.log" || fail "asking a host without sound failed for another reason: $(tail -2 "$WORK/sound.log")"
pass "a host that offers no sound cannot be asked for it"
owner allow view control clipboard files

# Unattended access: nobody answers at the host. The policy (the owner) and the host's own
# switch (someone at that computer) must both say yes, and the person must have proved a
# second sign-in step recently. From here on the host runs WITHOUT --approve.
unattended() { "$AGENT" --state "$WORK/$1" connect "$HOST_ID" --unattended --frames 20 >"$WORK/unattended.log" 2>&1; }
refused_with() { grep -q "$1" "$WORK/unattended.log" || fail "expected $1, got: $(tail -2 "$WORK/unattended.log")"; }
# A new server's first policy allows it, so the owner first takes that away.
owner unattended off
if unattended controller; then fail "an unattended session started although the policy does not allow it"; fi
refused_with UNATTENDED_NOT_ALLOWED
owner unattended on
if unattended controller; then fail "an unattended session started although the host's switch is off"; fi
refused_with UNATTENDED_OFF
pass "unattended access is refused until both the policy and the host's own switch allow it"

start_host --unattended
i=0
until unattended controller; do
    i=$((i + 1))
    [ "$i" -le 20 ] || fail "the unattended session did not work: $(tail -3 "$WORK/unattended.log")"
    grep -q 'UNATTENDED_OFF\|OFFLINE' "$WORK/unattended.log" || fail "the unattended session failed: $(tail -3 "$WORK/unattended.log")"
    sleep 1
done
grep '"state":"connected"' "$WORK/unattended.log" | grep -q '"unattended":true' || fail "the controller does not show the session as unattended"
grep '"state":"connected"' "$WORK/host.log" | tail -1 | grep -q '"unattended":true' || fail "the host does not show the session as unattended"
pass "with both switches on, a member of the group connects with nobody answering"

# Left to the server, nobody is asked either: the app does not have to say "unattended".
"$AGENT" --state "$WORK/controller" connect "$HOST_ID" --frames 20 >"$WORK/unattended.log" 2>&1 || fail "a plain connect did not work: $(tail -3 "$WORK/unattended.log")"
grep '"state":"connected"' "$WORK/unattended.log" | grep -q '"unattended":true' || fail "a plain connect asked someone although nobody had to be asked"
pass "a plain connect goes straight in when the policy and the computer allow it"

# A controller this host has never met is let in too: what counts since 0.3.0 is who the
# person is, which the server signs, not which computer they sit at.
"$AGENT" --state "$WORK/spare" sign-in >"$WORK/signin2.log" 2>&1 &
SIGNIN_PID=$!
i=0
until grep -q '^OPEN ' "$WORK/signin2.log" 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 100 ] || fail "the second app did not ask to open the sign-in page"
    sleep 0.2
done
owner approve "$(sed -n 's/^OPEN //p' "$WORK/signin2.log")"
wait "$SIGNIN_PID" || fail "the second sign-in did not finish"
SIGNIN_PID=""
unattended spare || fail "a controller the host has never met could not connect unattended: $(tail -3 "$WORK/unattended.log")"
if grep -q 'UNATTENDED_REFUSED' "$WORK/host.log"; then fail "the host refused a controller it has not met: $(grep UNATTENDED_REFUSED "$WORK/host.log" | tail -1)"; fi
pass "a controller the host has never met connects with nobody answering, on the server's signed word about the person"

# The server goes away for a while (a restart, an update, the network). The host comes back
# by itself: nobody starts anything on it, and it can be connected to again.
if [ -z "$BASE_DB" ]; then
    docker stop "$NAME" >/dev/null
    sleep 40
    docker start "$NAME" >/dev/null
    i=0
    until curl -fsS "$URL/readyz" >/dev/null 2>&1; do
        i=$((i + 1))
        [ "$i" -le 120 ] || fail "the server did not come back"
        sleep 0.5
    done
    i=0
    until unattended controller; do
        i=$((i + 1))
        [ "$i" -le 45 ] || fail "the host did not come back by itself: $(tail -3 "$WORK/unattended.log")"
        grep -q 'OFFLINE' "$WORK/unattended.log" || fail "connecting after the server came back failed: $(tail -3 "$WORK/unattended.log")"
        sleep 1
    done
    pass "after the server was away for 40 seconds the host is back by itself and is connected to with nobody there"
fi

# The switch goes off at the host: the server learns it at once and refuses.
start_host
i=0
while unattended controller; do
    i=$((i + 1))
    [ "$i" -le 5 ] || fail "unattended sessions still start after the host's switch went off"
    sleep 1
done
refused_with UNATTENDED_OFF
pass "turning the host's switch off stops unattended access"

# A host that cannot capture its screen says so, and both sides and the server name it.
want_end=capture_failed
start_host --approve --fail-capture
# The controller stays: black pictures arrive before any real one, so counting pictures
# alone would not notice that the host never showed its screen.
if "$AGENT" --state "$WORK/controller" connect "$HOST_ID" --frames 1 --stay 8 >"$WORK/nocapture.log" 2>&1; then fail "a session with no picture counted as working"; fi
[ "$(grep -c '"state":"ended"' "$WORK/nocapture.log")" = 1 ] || fail "the controller saw the end $(grep -c '"state":"ended"' "$WORK/nocapture.log") times: $(tail -3 "$WORK/nocapture.log")"
grep '"state":"ended"' "$WORK/nocapture.log" | grep -q "\"reason\":\"$want_end\"" || fail "the controller was not told why: $(grep '"state":"ended"' "$WORK/nocapture.log")"
[ "$(owner lastend)" = "ended_by_host $want_end" ] || fail "the server recorded: $(owner lastend)"
for device in host controller; do
    [ -s "$WORK/$device/logs/remvanta.log" ] || fail "$device wrote no log file"
done
grep -q "session .* ended as host: $want_end" "$WORK/host/logs/remvanta.log" || fail "the host's log does not name the failed capture"
grep -q "session .* ended as controller: $want_end" "$WORK/controller/logs/remvanta.log" || fail "the controller's log does not name the failed capture"
pass "a failed capture is named on both sides, on the server and in both logs ($want_end)"

# The logs hold no secret. The ones this test can know by value: the owner's password and
# each refresh token. The device key is raw bytes and the other tokens only ever live in
# memory, so the usual wrappings of such things are searched for instead.
for device in host controller; do
    for log in "$WORK/$device"/logs/remvanta.log*; do
        if grep -qF "$PASSWORD" "$log"; then fail "$log holds the owner's password"; fi
        if [ -s "$WORK/$device/refresh.token" ] && grep -qF "$(tr -d '\n' <"$WORK/$device/refresh.token")" "$log"; then
            fail "$log holds the refresh token"
        fi
        if grep -qiE 'bearer |"credential"|refresh_token|access_token|password|BEGIN [A-Z ]*PRIVATE KEY' "$log"; then
            fail "$log holds something that looks like a secret: $(grep -iE 'bearer |"credential"|refresh_token|access_token|password|BEGIN [A-Z ]*PRIVATE KEY' "$log" | head -1 | cut -c1-80)"
        fi
    done
done
pass "the log files hold no password, key or token"
start_host --approve

# A pinned key that changes must stop the connection before any media.
python3 - "$WORK/controller/pins.json" <<'PY'
import json, sys
p = sys.argv[1]
pins = json.load(open(p))
for pin in pins.values():
    k = pin["public_key"]
    pin["public_key"] = k[:-2] + ("AA" if not k.endswith("AA") else "BB")
json.dump(pins, open(p, "w"))
PY
if "$AGENT" --state "$WORK/controller" connect "$HOST_ID" --frames 1 >"$WORK/changed.log" 2>&1; then fail "a changed device key was accepted"; fi
grep -q 'PEER_UNVERIFIED' "$WORK/changed.log" || fail "a changed key gave another error: $(tail -2 "$WORK/changed.log")"
pass "a device whose key changed is refused (PEER_UNVERIFIED)"

# The Mac app itself, with its key in the Secure Enclave (only when asked for: it opens a
# window). It enrolls, signs in to the server and connects to the test host, so the server
# and another device both check signatures that the Secure Enclave made.
#   REMVANTA_E2E_MAC_APP=apps/macos/build/Debug/Remvanta.app
#   REMVANTA_E2E_MAC_SHOT=<file.png>   also saves a picture of the app's "This Mac" pane
#   REMVANTA_E2E_MAC_SHOT_ADD=<file.png>   and one of its first page, where the console's line is pasted
#   REMVANTA_E2E_MAC_NAME, REMVANTA_E2E_ORGANIZATION   the names that picture shows
if [ -n "${REMVANTA_E2E_MAC_APP:-}" ]; then
    APP_BIN="$REMVANTA_E2E_MAC_APP/Contents/MacOS/Remvanta"
    [ -x "$APP_BIN" ] || fail "no app at $REMVANTA_E2E_MAC_APP (build it with apps/macos/build.sh)"
    start_host --approve
    if [ -n "${REMVANTA_E2E_MAC_SHOT_ADD:-}" ]; then
        # The first page of a new installation, before anything is typed.
        REMVANTA_STATE_DIR="$WORK/macapp" REMVANTA_WINDOW_IDS="$WORK/windows.ids" "$APP_BIN" >"$WORK/macapp.log" 2>&1 &
        APP_PID=$!
        i=0
        until [ -s "$WORK/windows.ids" ]; do
            i=$((i + 1))
            [ "$i" -le 40 ] || { kill "$APP_PID" 2>/dev/null; fail "the app showed no window"; }
            sleep 0.5
        done
        sleep 2
        screencapture -x -o -l "$(head -1 "$WORK/windows.ids" | cut -f2)" "$REMVANTA_E2E_MAC_SHOT_ADD" || fail "the window could not be captured"
        kill "$APP_PID" 2>/dev/null || true
        wait "$APP_PID" 2>/dev/null || true
        rm -f "$WORK/windows.ids"
        sips -Z 900 "$REMVANTA_E2E_MAC_SHOT_ADD" >/dev/null
        pass "saved a picture of the app's first page"
    fi
    # The app is added as a person does it: the console's line, pasted into its first page.
    REMVANTA_STATE_DIR="$WORK/macapp" REMVANTA_AUTOJOIN="$URL#$(owner code) ${REMVANTA_E2E_MAC_NAME:-Test Mac app}" "$APP_BIN" >>"$WORK/macapp.log" 2>&1 &
    APP_PID=$!
    i=0
    until [ -s "$WORK/macapp/device.hwkey" ] && grep -q '"device_id": *"' "$WORK/macapp/identity.json" 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le 60 ] || { kill "$APP_PID" 2>/dev/null; fail "the app did not enroll with a hardware key: $(tail -3 "$WORK/macapp.log")"; }
        sleep 0.5
    done
    [ ! -e "$WORK/macapp/device.key" ] || { kill "$APP_PID" 2>/dev/null; fail "the app also left a key in a file"; }
    i=0
    until grep -q '"unattended": *true' "$WORK/macapp/identity.json"; do
        i=$((i + 1))
        [ "$i" -le 10 ] || { kill "$APP_PID" 2>/dev/null; fail "the pasted line did not turn on the app's switch for unattended access"; }
        sleep 0.5
    done
    kill "$APP_PID" 2>/dev/null || true
    wait "$APP_PID" 2>/dev/null || true
    pass "the Mac app was added with one pasted line, with a key made in the Secure Enclave; only a sealed handle is on disk"

    # A person signs in on that installation (the agent stands in for the app's sign-in page).
    "$AGENT" --state "$WORK/macapp" sign-in >"$WORK/signin2.log" 2>&1 &
    SIGNIN_PID=$!
    i=0
    until grep -q '^OPEN ' "$WORK/signin2.log" 2>/dev/null; do
        i=$((i + 1))
        [ "$i" -le 100 ] || fail "the sign-in page was not asked for"
        sleep 0.2
    done
    owner approve "$(sed -n 's/^OPEN //p' "$WORK/signin2.log")"
    wait "$SIGNIN_PID" || fail "sign-in did not finish: $(tail -3 "$WORK/signin2.log")"
    SIGNIN_PID=""
    before=$(grep -c '"state":"connected"' "$WORK/host.log" || true)
    REMVANTA_STATE_DIR="$WORK/macapp" REMVANTA_AUTOCONNECT="$HOST_ID" "$APP_BIN" >>"$WORK/macapp.log" 2>&1 &
    APP_PID=$!
    i=0
    until [ "$(grep -c '"state":"connected"' "$WORK/host.log" || true)" -gt "$before" ]; do
        i=$((i + 1))
        [ "$i" -le 80 ] || { kill "$APP_PID" 2>/dev/null; fail "the app did not connect to the host: $(tail -3 "$WORK/macapp.log") $(tail -3 "$WORK/host.log")"; }
        sleep 0.5
    done
    kill "$APP_PID" 2>/dev/null || true
    wait "$APP_PID" 2>/dev/null || true
    grep '"state":"connected"' "$WORK/host.log" | tail -1 | grep -q '"key_protection":"hardware"' \
        || fail "the host was not told the app's key is in hardware: $(grep '"state":"connected"' "$WORK/host.log" | tail -1)"
    pass "the server and the host both accepted signatures from the Secure Enclave key (sign-in to the server, and the session)"

    if [ -n "${REMVANTA_E2E_MAC_SHOT:-}" ]; then
        REMVANTA_STATE_DIR="$WORK/macapp" REMVANTA_OPEN_PANE=thisMac REMVANTA_WINDOW_IDS="$WORK/windows.ids" "$APP_BIN" >>"$WORK/macapp.log" 2>&1 &
        APP_PID=$!
        i=0
        until [ -s "$WORK/windows.ids" ]; do
            i=$((i + 1))
            [ "$i" -le 40 ] || { kill "$APP_PID" 2>/dev/null; fail "the app showed no window"; }
            sleep 0.5
        done
        sleep 4 # the pane fills in once the app has reached the server
        screencapture -x -o -l "$(head -1 "$WORK/windows.ids" | cut -f2)" "$REMVANTA_E2E_MAC_SHOT" || fail "the window could not be captured"
        kill "$APP_PID" 2>/dev/null || true
        wait "$APP_PID" 2>/dev/null || true
        sips -Z 900 "$REMVANTA_E2E_MAC_SHOT" >/dev/null
        pass "saved a picture of the This Mac pane"
    fi
fi

echo "all checks passed"
