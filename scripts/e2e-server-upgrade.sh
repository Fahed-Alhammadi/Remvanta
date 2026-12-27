#!/bin/sh
# Updates a server from a RELEASED older image to the image given here, on the same data, and goes back again.
#
#   sh scripts/e2e-server-upgrade.sh remvanta:test [ghcr.io/fahed-alhammadi/remvanta:0.10.0]
#
#   1. The old server gets an owner, a computer with the app, and computers it reaches by RDP and VNC with stored
#      sign-ins (0.10.0 still had those).
#   2. The new image starts on that data: the owner and the computer with the app are there, the others are gone from the list,
#      no stored sign-in is left in the database, and the log of what happened says so. It made a backup before it changed
#      the database, and a second start makes no other.
#   3. The way back: the old image, that backup, and everything is as before.
#   4. A backup of the old server restores into a new one.
#
# By hand before a release. Needs Docker, Go and the test agent (core/build.sh); pulls the old image when it is not there.
# Starts containers and volumes named remvanta-e2e-srvup*, publishes nothing, and removes them.
set -eu

NEW="${1:?usage: scripts/e2e-server-upgrade.sh <new image> [<old image>]}"
OLD="${2:-ghcr.io/fahed-alhammadi/remvanta:0.10.0}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-srvup
B=$NAME-b
AGENT=/target/debug/remvanta-agent
WORK=$(mktemp -d)

cleanup() {
    status=$?
    [ "$status" -eq 0 ] || docker logs "$NAME" 2>&1 | tail -15 >&2 || true
    docker rm -fv "$NAME" "$B" >/dev/null 2>&1 || true
    docker volume rm "$NAME" "$NAME-second" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$NAME" "$B" >/dev/null 2>&1 || true
docker volume rm "$NAME" "$NAME-second" >/dev/null 2>&1 || true
docker network rm "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
b() { docker exec "$B" "$@"; }
owner() { b /work/testowner -state /work/owner.json "$@"; }
within() { # seconds, command
    left=$1
    shift
    until "$@" >/dev/null 2>&1; do
        left=$((left - 1))
        [ "$left" -gt 0 ] || return 1
        sleep 1
    done
}
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://remvanta.home:8080"
server() { # image, volume
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    docker run -d --name "$NAME" --network "$NAME" --network-alias remvanta.home --security-opt no-new-privileges:true \
        --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID -v "$2:/data" \
        -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$1" >/dev/null
    within 120 b curl -fsS "$URL/readyz" || fail "$1 did not start"
}
# One number from the server's own database.
# The container's root has few rights: the data is read as its owner, the image's usual 1000.
inside() { docker exec --user 1000:1000 "$NAME" sh -c "$1"; }
count() { docker exec --user 1000:1000 -e SQL="$1" "$NAME" sh -c 'psql "$REMVANTA_DATABASE_URL" -Atc "$SQL"'; }
backups() { inside 'ls /data/backups 2>/dev/null' | grep '^remvanta-update-' || true; }

gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux "$(docker version --format '{{.Server.Arch}}')"
docker network create "$NAME" >/dev/null
docker run -d --name "$B" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sh -c 'mkdir -p /work && sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$B:/work/testowner"

# 1. The old server.
server "$OLD" "$NAME"
owner -server "$URL" -password "$PASSWORD" setup >/dev/null
b "$AGENT" --state /work/pc server "$URL" >/dev/null 2>&1
b "$AGENT" --state /work/pc enroll "$(owner code)" "PC with the app" >/dev/null 2>&1 || fail "the computer with the app was not added"
# 0.10.0 also reached computers by RDP and VNC.
case "$OLD" in *:0.10.*) GATEWAY=2 ;; *) GATEWAY=0 ;; esac
if [ "$GATEWAY" = 2 ]; then
    GROUP=$(owner call GET /groups | sed -n 's/.*"id":"\([0-9a-f-]*\)".*/\1/p' | head -1)
    [ -n "$GROUP" ] || fail "the old server names no group"
    owner call POST /devices "{\"name\":\"Old by RDP\",\"group_id\":\"$GROUP\",\"connection\":\"rdp\",\"host\":\"192.0.2.10\",\"domain\":\"HOME\",\"username\":\"mona\",\"password\":\"not-a-real-one\"}" >/dev/null || fail "no RDP computer on the old server"
    owner call POST /devices "{\"name\":\"Old by VNC\",\"group_id\":\"$GROUP\",\"connection\":\"vnc\",\"host\":\"192.0.2.11\",\"password\":\"not-a-real-one\"}" >/dev/null || fail "no VNC computer on the old server"
    [ "$(count "SELECT count(*) FROM devices WHERE gateway_secret IS NOT NULL")" = 2 ] || fail "the old server did not store the two sign-ins"
fi
FROM=$(count "SELECT max(version) FROM schema_migrations")
docker exec "$NAME" remvanta backup - >"$WORK/old.tar" || fail "the old server made no backup"
pass "a server of $OLD with a computer that has the app, and $GATEWAY that it reaches by RDP and VNC"

# 2. The new image on its data.
server "$NEW" "$NAME"
LIST=$(owner devices)
echo "$LIST" | grep -q '^PC with the app|pc$' || fail "the computer with the app is not on the list: $LIST"
if echo "$LIST" | grep -q 'Old by'; then fail "computers reached by RDP or VNC are still on the list: $LIST"; fi
[ "$(count "SELECT count(*) FROM devices WHERE gateway_secret IS NOT NULL OR gateway_options ? 'domain'")" = 0 ] || fail "a stored sign-in is still in the database"
[ "$(count "SELECT count(*) FROM audit_events WHERE event='device.revoked' AND metadata->>'reason'='rdp_vnc_removed'")" = "$GATEWAY" ] || fail "the audit log does not say that the two were removed"
# Only a change of the database needs a backup first.
CHANGED=0
[ "$(count "SELECT max(version) FROM schema_migrations")" = "$FROM" ] || CHANGED=1
[ "$(backups | wc -l | tr -d ' ')" = "$CHANGED" ] || fail "there should be $CHANGED backups from before the update: $(backups)"
UPDATE=$(backups)
b timeout 40 "$AGENT" --state /work/pc host --test-pattern >/dev/null 2>&1 &
within 30 sh -c "docker exec $B /work/testowner -state /work/owner.json call GET /devices | grep -q '\"status\":\"ONLINE\"'" || fail "the computer with the app does not connect to the updated server"
docker restart -t 15 "$NAME" >/dev/null
within 90 b curl -fsS "$URL/readyz" || fail "the updated server does not start a second time"
[ "$(backups)" = "$UPDATE" ] || fail "a start without an update made a backup: $(backups)"
pass "the new image took the data over: the computer with the app is there and connects, the others and their sign-ins are gone, and $CHANGED backup was made first"

# 3. The way back.
server "$OLD" "$NAME"
if [ "$CHANGED" = 1 ]; then
    docker exec "$NAME" remvanta restore "/data/backups/$UPDATE" >/dev/null || fail "the old version does not take the backup made before the update"
fi
docker restart -t 15 "$NAME" >/dev/null
within 90 b curl -fsS "$URL/readyz" || fail "the old version does not start with the backup"
LIST=$(owner devices)
for one in 'PC with the app' 'Old by RDP' 'Old by VNC'; do [ "$GATEWAY" = 2 ] || [ "$one" = 'PC with the app' ] || continue; echo "$LIST" | grep -q "^$one|" || fail "after going back \"$one\" is missing: $LIST"; done
[ "$(count "SELECT count(*) FROM devices WHERE gateway_secret IS NOT NULL")" = "$GATEWAY" ] || fail "after going back the sign-ins are missing"
pass "going back works: the old image, with the backup made before the update if there was one, brings everything back"

# 4. An old backup in a new server.
server "$NEW" "$NAME-second"
docker exec -i "$NAME" remvanta restore - <"$WORK/old.tar" >/dev/null || fail "the new server does not take a backup of the old one"
docker restart -t 15 "$NAME" >/dev/null
within 90 b curl -fsS "$URL/readyz" || fail "the new server does not start with the old backup"
LIST=$(owner devices) || fail "the owner's sign-in of the old server does not count after the restore"
[ "$(echo "$LIST" | sort | tr '\n' ' ')" = "PC with the app|pc " ] || fail "after restoring an old backup the list is: $LIST"
[ "$(count "SELECT count(*) FROM devices WHERE gateway_secret IS NOT NULL")" = 0 ] || fail "a restored backup brought a stored sign-in back"
pass "a backup of the old server restores into a new one, without the stored sign-ins"

echo "all checks passed"
