#!/bin/sh
# End-to-end test of direct connections: computers that reach each other by address and
# password, with no server anywhere (docs/adr/0018, contracts/direct.md).
#
#   sh scripts/e2e-direct.sh [<server image>]
#
# With a server image (and Go) it also checks that leaving a server does not touch a direct
# session.
#
# Needs Docker and the test agent built for Linux (`core/build.sh`). It starts containers and
# a network whose names begin with remvanta-e2e-direct, publishes no ports, and removes all
# of it afterwards. The computers share a drawn picture, never a real screen.
set -eu

IMAGE="${1:-}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-direct
FAR=$NAME-far
NEAR=$NAME-near
OTHER=$NAME-other
CUT=$NAME-cut # the far computer that loses its network
SERVER=$NAME-server
AGENT=/target/debug/remvanta-agent
WORK=$(mktemp -d)
WORD="far-$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')"
CUT_PID=""

remove() {
    docker rm -fv "$FAR" "$NEAR" "$OTHER" "$CUT" "$SERVER" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
}
cleanup() {
    status=$?
    [ -n "$CUT_PID" ] && kill "$CUT_PID" 2>/dev/null || true
    if [ "$status" -ne 0 ]; then
        for box in "$FAR" "$NEAR" "$OTHER" "$CUT"; do
            echo "---- $box" >&2
            docker exec "$box" sh -c 'tail -qn 6 /work/*.log | cut -c1-400' >&2 2>/dev/null || true
        done
        cat "$WORK"/*.log >&2 2>/dev/null || true
    fi
    remove
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
remove

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
until_true() { # seconds, what, command...
    left=$(($1 * 5)); what=$2
    shift 2
    until "$@" >/dev/null 2>&1; do
        left=$((left - 1))
        [ "$left" -gt 0 ] || fail "$what"
        sleep 0.2
    done
}

# A range of its own: a computer gets another address below.
docker network create --subnet 10.213.77.0/24 "$NAME" >/dev/null
for box in "$FAR" "$NEAR" "$OTHER" "$CUT"; do
    docker run -d --name "$box" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sleep 900 >/dev/null
    docker exec "$box" mkdir -p /work/files
    printf '%s\n' "$WORD" | docker exec -i "$box" sh -c 'cat > /work/word'
    printf 'not-%s\n' "$WORD" | docker exec -i "$box" sh -c 'cat > /work/wrong'
done
docker exec "$FAR" test -x "$AGENT" || fail "the Linux build is missing: run core/build.sh"
address() { docker inspect -f "{{(index .NetworkSettings.Networks \"$NAME\").IPAddress}}" "$1"; }

# host <box> <state> [options]: a computer that others may use. Its log is /work/<state>.log.
host() {
    box=$1; state=$2
    shift 2
    docker exec -d -e REMVANTA_AGENT_NAME="Far $state" "$box" sh -c \
        "exec $AGENT --state /work/$state host --direct --test-pattern --commands /work/$state.do --input-log /work/$state.input --clipboard-file /work/$state.clip --files-dir /work/files $* >> /work/$state.log 2>&1"
    until_true 20 "$state does not wait for callers" docker exec "$box" grep -q '"listening":true' "/work/$state.log"
}
# opened <box> <state> <times>: an agent that was started before opens the port by itself, and
# then carries out its options, each of which closes the port and opens it again. Someone who
# calls in between is cut off, so this waits for the last opening.
opened() {
    until_true 20 "$2 did not open its port $3 times" \
        docker exec "$1" sh -c "[ \"\$(grep -c '^remvanta: direct: other computers can connect on port' /work/$2.log)\" -ge $3 ]"
}
stop_host() { # box, state
    # The brackets keep pkill from ending this shell too, whose own line holds the pattern.
    docker exec "$1" sh -c "pkill -f '[s]tate /work/$2 ' ; sleep 0.5; rm -f /work/$2.log" || true
}
# connect <box> <state> <address> [options]
connect() {
    box=$1; state=$2; to=$3
    shift 3
    docker exec -e REMVANTA_AGENT_NAME="Near $state" "$box" timeout 60 "$AGENT" --state "/work/$state" connect --direct "$to" --frames 10 "$@" >"$WORK/$state.log" 2>&1
}
refused() { # code, then as connect
    code=$1; state=$3
    shift
    if connect "$@"; then fail "a connection that should be refused as $code was let in"; fi
    grep -q "DIRECT_$code" "$WORK/$state.log" || fail "expected $code, got: $(tail -1 "$WORK/$state.log")"
}
# Each look takes up to 15 seconds by itself: `until_true 1` with it looks five times.
found() { # box, name: whether the box finds a computer with this name
    docker exec "$1" timeout 30 "$AGENT" --state /work/finder find "$2" >"$WORK/find.log" 2>&1
}
tell_host() { # box, state, json
    printf '%s\n' "$3" | docker exec -i "$1" sh -c "cat > /work/$2.new && mv /work/$2.new /work/$2.do"
    until_true 5 "the host did not take a command" docker exec "$1" test ! -e "/work/$2.do"
}

# In the background, with computers of its own: the network is pulled out of the far one.
(
    host "$CUT" cut "--direct-password-file /work/word"
    docker exec -d "$OTHER" sh -c "$AGENT --state /work/cutter connect --direct $(address "$CUT") --direct-password-file /work/word --stay 100 > /work/cutter.log 2>&1"
    until_true 30 "no session to cut" docker exec "$OTHER" grep -q '"state":"connected"' /work/cutter.log
    docker network disconnect "$NAME" "$CUT"
    until_true 40 "the near side did not end after the network was cut" docker exec "$OTHER" grep -q '"state":"ended"' /work/cutter.log
    until_true 15 "the far side did not end after the network was cut" docker exec "$CUT" grep -q '"state":"ended"' /work/cut.log
) >"$WORK/cut.log" 2>&1 &
CUT_PID=$!

IP=$(address "$FAR")
host "$FAR" far "--direct-password-file /work/word"
refused WRONG_PASSWORD "$NEAR" near "$IP" --direct-password-file /work/wrong
connect "$NEAR" near "$IP" --direct-password-file /work/word || fail "the right password did not connect: $(tail -1 "$WORK/near.log")"
grep -q '"result":"frames"' "$WORK/near.log" || fail "no picture arrived"
grep -q '"route":"direct"' "$WORK/near.log" || fail "the session did not go directly"
pass "a wrong password is refused; the right one connects and shows the screen, with no server anywhere"

docker exec "$NEAR" sh -c 'echo "from the near one" > /work/near.clip; echo "a small file" > /work/note.txt'
connect "$NEAR" near "$IP" --control --clipboard-file /work/near.clip --clipboard-send --files-dir /work/files --send-file /work/note.txt \
    || fail "connecting again without a password failed: $(tail -1 "$WORK/near.log")"
docker exec "$FAR" grep -q KeyA /work/far.input || fail "the key press did not arrive"
docker exec "$FAR" grep -q "from the near one" /work/far.clip || fail "the clipboard text did not arrive"
docker exec "$FAR" grep -q "a small file" /work/files/note.txt || fail "the file did not arrive"
pass "the second time no password is needed; keys, clipboard text and a file arrive"

stop_host "$FAR" far
host "$FAR" far
opened "$FAR" far 2
connect "$NEAR" near "$IP" || fail "after a restart the far computer did not know the near one: $(tail -1 "$WORK/near.log")"
pass "after a restart the far computer still listens and still knows who may connect"

docker exec -d -e REMVANTA_AGENT_NAME="Near near" "$NEAR" sh -c "$AGENT --state /work/near connect --direct $IP --stay 200 > /work/stay.log 2>&1"
until_true 20 "the long session did not start" docker exec "$NEAR" grep -q '"state":"connected"' /work/stay.log
refused BUSY "$OTHER" other "$IP" --direct-password-file /work/word
connect "$NEAR" near "$IP" || fail "the same computer could not take its own place: $(tail -1 "$WORK/near.log")"
until_true 5 "the old session of the same computer did not end" docker exec "$NEAR" grep -q '"state":"ended"' /work/stay.log
pass "a second computer hears that this one is in use; the same one takes its own place again"

docker exec -d "$NEAR" sh -c "$AGENT --state /work/near connect --direct $IP --stay 200 > /work/stay.log 2>&1"
until_true 20 "the long session did not start" docker exec "$NEAR" sh -c 'tail -n 3 /work/stay.log | grep -q "\"state\":\"connected\""'
ID=$(docker exec "$NEAR" sed -n 's/^  "device_id": "\([0-9a-f-]*\)".*/\1/p' /work/near/direct/book.json)
tell_host "$FAR" far "{\"cmd\":\"direct_forget\",\"device_id\":\"$ID\"}"
until_true 5 "removing the computer did not end its session" docker exec "$NEAR" grep -q '"state":"ended"' /work/stay.log
refused NOT_KNOWN "$NEAR" near "$IP"
pass "removing a computer ends its session, and it needs the password again"

connect "$NEAR" near "$IP" --direct-password-file /work/word || fail "the password did not bring the computer back"
for _ in 1 2 3 4 5; do refused WRONG_PASSWORD "$OTHER" other "$IP" --direct-password-file /work/wrong; done
refused TOO_MANY "$OTHER" other "$IP" --direct-password-file /work/word
connect "$NEAR" near "$IP" || fail "a known computer was held up by someone else's wrong passwords"
pass "after five wrong passwords that address waits, and a known computer still gets in"

stop_host "$FAR" far
host "$FAR" stranger "--direct-password-file /work/word"
refused CHANGED "$NEAR" near "$IP"
stop_host "$FAR" stranger
refused NO_ANSWER "$NEAR" near "$IP"
host "$FAR" far "--direct-port 5000"
opened "$FAR" far 3
FAR_ID=$(docker exec "$FAR" sed -n 's/^  "device_id": "\([0-9a-f-]*\)".*/\1/p' /work/far/direct/book.json)
docker exec "$NEAR" "$AGENT" --state /work/near tell "{\"cmd\":\"direct_saved\",\"device_id\":\"$FAR_ID\",\"address\":\"$IP:5000\"}" >/dev/null 2>&1
connect "$NEAR" near "$IP:5000" || fail "the new address did not repair the saved computer: $(tail -1 "$WORK/near.log")"
pass "another computer at the old address is noticed, and a new address repairs it"

if [ -n "$IMAGE" ]; then
    gobuild "$WORK/testowner" ./cmd/remvanta-testowner
    PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
    docker run -d --name "$SERVER" --network "$NAME" --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID \
        --cap-add SETGID -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
    URL="http://$(address "$SERVER"):8080"
    until_true 60 "the server did not become ready" curl -fsS "$URL/readyz"
    owner() { "$WORK/testowner" -state "$WORK/owner.json" "$@"; }
    owner -server "$URL" -password "$PASSWORD" setup >/dev/null
    tell_host "$FAR" far "{\"cmd\":\"join\",\"line\":\"$(owner line)\",\"name\":\"Far\"}"
    until_true 20 "the far computer did not join the server" docker exec "$FAR" grep -q '"enrolled":true.*"online":true' /work/far.log
    docker exec -d "$NEAR" sh -c "$AGENT --state /work/near connect --direct $IP:5000 --stay 5 > /work/both.log 2>&1"
    until_true 20 "no direct session next to the server" docker exec "$NEAR" grep -q '"state":"connected"' /work/both.log
    tell_host "$FAR" far '{"cmd":"unenroll"}'
    until_true 20 "the direct session did not go on after the far computer left its server" docker exec "$NEAR" grep -q '"result":"stayed"' /work/both.log
    connect "$NEAR" near "$IP:5000" || fail "the far computer forgot who may connect when it left its server"
    pass "joining and leaving a server leaves a direct session and the known computers alone"
fi

found "$OTHER" "Far far" || fail "the far computer was not found: $(tail -2 "$WORK/find.log")"
grep '"event":"direct_found"' "$WORK/find.log" | tail -1 | grep -q "\"address\":\"$IP:5000\"" || fail "it was found at a wrong address: $(tail -1 "$WORK/find.log")"
tell_host "$FAR" far '{"cmd":"direct_discoverable","enabled":false}'
if found "$OTHER" "Far far"; then fail "it was found with the switch off"; fi
tell_host "$FAR" far '{"cmd":"direct_discoverable","enabled":true}'
pass "a computer on the network is found with its address, and not when its owner does not want that"

docker network disconnect "$NAME" "$FAR"
docker network connect --ip 10.213.77.99 "$NAME" "$FAR"
until_true 1 "it is not found at its new address" sh -c "docker exec $OTHER timeout 20 $AGENT --state /work/finder find 'Far far' | grep -q '10.213.77.99:5000'"
connect "$NEAR" near "$IP:5000" --look || fail "a saved computer with a new address was not reached: $(tail -1 "$WORK/near.log")"
docker exec "$NEAR" grep -q '"address": "10.213.77.99:5000"' /work/near/direct/book.json || fail "the new address was not kept"
IP=10.213.77.99
connect "$NEAR" near "$IP:5000" || fail "the new address does not work: $(tail -1 "$WORK/near.log")"
pass "a saved computer that got another address is reached, and the new address is kept"

# Another computer says it is the far one, with a password of its own.
host "$OTHER" liar "--direct-password-file /work/wrong"
stop_host "$OTHER" liar
docker exec "$OTHER" sed -i "s/^  \"device_id\": \".*\"/  \"device_id\": \"$FAR_ID\"/" /work/liar/direct/book.json
host "$OTHER" liar
# With one id only the one heard first is listed: the true one is silent while the false one is looked for.
tell_host "$FAR" far '{"cmd":"direct_discoverable","enabled":false}'
until_true 1 "the false computer does not show itself" sh -c "docker exec $NEAR timeout 20 $AGENT --state /work/finder find 'Far liar' | grep -q '\"address\":\"$(address "$OTHER")\"'"
tell_host "$FAR" far '{"cmd":"direct_discoverable","enabled":true}'
connect "$NEAR" near "$IP:5000" --look || fail "a false computer kept the near one from the true one: $(tail -1 "$WORK/near.log")"
stop_host "$FAR" far
refused NO_ANSWER "$NEAR" near "$IP:5000" --look
docker exec "$OTHER" grep -q "a caller from" /work/liar.log || fail "the false computer was not even called: this shows nothing"
docker exec "$NEAR" grep -q '"address": "10.213.77.99:5000"' /work/near/direct/book.json || fail "a false computer's address was kept"
stop_host "$OTHER" liar
host "$FAR" far
opened "$FAR" far 2
pass "a computer that only says it is a saved one is not used, and its address is not kept"

refused NOT_OWN_NETWORK "$NEAR" near 8.8.8.8 --direct-password-file /work/word
tell_host "$FAR" far '{"cmd":"direct_host","enabled":false}'
refused NO_ANSWER "$NEAR" near "$IP:5000"
pass "an address on the internet is not called, and with the switch off nobody is let in"

wait "$CUT_PID" || fail "the cut network: $(tail -1 "$WORK/cut.log")"
CUT_PID=""
pass "when the network is cut, both sides end the session by themselves"

for box in "$FAR" "$NEAR" "$OTHER" "$CUT"; do
    docker exec "$box" rm -f /work/word /work/wrong
    if docker exec "$box" grep -rqF "$WORD" /work; then fail "the password is written somewhere on $box"; fi
done
pass "the password is in no file and no log"
