#!/bin/sh
# Starts the image of a release on data the published version before it wrote, as an update of a server does.
#
#   scripts/release-server.sh <new image> <published image before>
#
# The old version gets an owner, a group and a computer. The new one starts on that data: the owner signs in with
# the old password and the old two-step secret, the group is there, and the computer comes online with its old key.
# Then one more computer is added, and after a restart everything is still there.
#
# Used by .github/workflows/release-server.yml with exactly the image that is published afterwards. Needs Docker and
# Go. Starts a container and a volume named remvanta-release-server, publishes nothing, and removes them.
set -eu

NEW="${1:?usage: scripts/release-server.sh <new image> <published image before>}"
OLD="${2:?usage: scripts/release-server.sh <new image> <published image before>}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-release-server
PORT=18098
URL="http://127.0.0.1:$PORT"
WORK=$(mktemp -d)
SIM=""

cleanup() {
    status=$?
    [ "$status" -eq 0 ] || docker logs "$NAME" 2>&1 | tail -40 >&2 || true
    [ -z "$SIM" ] || kill "$SIM" 2>/dev/null || true
    docker rm -fv "$NAME" >/dev/null 2>&1 || true
    docker volume rm "$NAME" >/dev/null 2>&1 || true
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$NAME" >/dev/null 2>&1 || true
docker volume rm "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
within() { # seconds, command
    left=$1
    shift
    until "$@" >/dev/null 2>&1; do
        left=$((left - 1))
        [ "$left" -gt 0 ] || return 1
        sleep 1
    done
}
PASSWORD="release-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
owner() { "$WORK/testowner" -state "$WORK/owner.json" -password "$PASSWORD" "$@"; }
server() { # image
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    docker run -d --name "$NAME" -p "127.0.0.1:$PORT:8080" --security-opt no-new-privileges:true \
        --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID -v "$NAME:/data" \
        -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$1" >/dev/null
    within 120 curl -fsS "$URL/readyz" || fail "$1 did not become ready"
}
devices() { owner devices | sort | tr '\n' ' '; }
online() { owner call GET /devices | grep -q '"status":"ONLINE"'; }
group() { owner call GET /groups | grep -q '"name":"Made before the update"'; }

gobuild "$WORK/testowner" ./cmd/remvanta-testowner
gobuild "$WORK/sim" ./cmd/remvanta-sim

server "$OLD"
owner -server "$URL" setup >/dev/null
POLICY=$(owner call GET /policies | sed -n 's/.*"id":"\([0-9a-f-]*\)".*/\1/p')
owner call POST /groups "{\"name\":\"Made before the update\",\"policy_id\":\"$POLICY\"}" >/dev/null || fail "the old version made no group"
"$WORK/sim" -server "$URL" -state "$WORK/pc" -code "$(owner code)" -name "Old PC" -enroll-only || fail "the old version added no computer"
docker stop -t 30 "$NAME" >/dev/null
pass "$OLD has an owner, a group and a computer"

server "$NEW"
owner login || fail "the owner of the old version cannot sign in"
group || fail "the group made before the update is gone"
[ "$(devices)" = "Old PC|pc " ] || fail "the list of computers after the update is: $(devices)"
"$WORK/sim" -server "$URL" -state "$WORK/pc" >"$WORK/sim.log" 2>&1 &
SIM=$!
within 30 online || { cat "$WORK/sim.log" >&2; fail "the computer added before the update does not come online"; }
pass "on that data the new version lets the owner sign in, and the group and the computer are there and work"

"$WORK/sim" -server "$URL" -state "$WORK/pc2" -code "$(owner code)" -name "New PC" -enroll-only || fail "the new version adds no computer"
docker stop -t 30 "$NAME" >/dev/null
docker start "$NAME" >/dev/null
within 120 curl -fsS "$URL/readyz" || fail "the new version does not start a second time"
owner login || fail "the owner cannot sign in after a restart"
group || fail "the group is gone after a restart"
[ "$(devices)" = "New PC|pc Old PC|pc " ] || fail "the list of computers after a restart is: $(devices)"
pass "a computer is added, and after a restart everything is still there"
