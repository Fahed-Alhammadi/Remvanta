#!/bin/sh
# Opens the AppImage of a release and uses it, once on a computer that never had Remvanta and once in the place
# of the published version before.
#
#   scripts/release-appimage.sh <new AppImage> <its version> <published AppImage before> <server image>
#
# Each computer is a container without WebKitGTK and with a screen of its own. The app opens its window, a server's
# address is typed into it, the owner accepts the computer on that server, and the computer comes online and says
# it runs the new version. In the second one the old version is added like that, then the new file takes its
# place: it must come online as the same computer with nobody asked, and with the settings from before.
#
# A release build has no test hooks, so this sees what a person and the server see. Used by
# .github/workflows/release-check.yml with exactly the files that are published afterwards. Needs Docker and Go.
# Starts containers and a network named remvanta-release-app*, publishes nothing, and removes them.
# REMVANTA_E2E_SHOTS=<dir> keeps the pictures.
set -eu

usage="usage: scripts/release-appimage.sh <new AppImage> <version> <published AppImage before> <server image>"
NEW="${1:?$usage}"
VERSION="${2:?$usage}"
OLD="${3:?$usage}"
IMAGE="${4:?$usage}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-release-app
S=$NAME-server
FRESH=$NAME-fresh
OVER=$NAME-over
WORK=$(mktemp -d)
# Where the app of a release keeps this computer's identity and settings (src-tauri/src/paths.rs).
STATE=/root/.local/share/Remvanta/Remvanta

clear_up() {
    docker rm -fv "$S" "$FRESH" "$OVER" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
}
cleanup() {
    status=$?
    for pc in "$FRESH" "$OVER"; do
        docker exec -e DISPLAY=:7 "$pc" import -window root /root/screen.png >/dev/null 2>&1 || continue
        [ "$status" -eq 0 ] || { echo "---- $pc" >&2; docker exec "$pc" sh -c "tail -20 /root/app.log; tail -20 $STATE/logs/remvanta.log" >&2 || true; }
        [ -z "${REMVANTA_E2E_SHOTS:-}" ] || docker cp -q "$pc:/root/screen.png" "$REMVANTA_E2E_SHOTS/$pc.png" || true
    done
    clear_up
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
clear_up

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
owner() { docker exec "$S" /tmp/testowner -state /tmp/owner.json "$@"; }

docker build -q -t remvanta-appimage-test -f "$ROOT/scripts/lib/appimage-test.Dockerfile" "$ROOT/scripts/lib" >/dev/null
CGO_ENABLED=0 gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux "$(docker version --format '{{.Server.Arch}}')"
docker network create "$NAME" >/dev/null
docker run -d --name "$S" --network "$NAME" --network-alias remvanta.home --security-opt no-new-privileges:true \
    --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
within 120 docker exec "$S" remvanta healthcheck || fail "the server did not start"
docker cp -q "$WORK/testowner" "$S:/tmp/testowner"
owner -server http://remvanta.home:8080 -password "$PASSWORD" setup >/dev/null

computer() { # container
    docker run -d --name "$1" --hostname "$1" --network "$NAME" remvanta-appimage-test \
        sh -c 'mkdir -p -m 700 /run/user/0 && exec Xvfb :7 -screen 0 1280x800x24 -nolisten tcp' >/dev/null
}
put() { # AppImage, container
    docker cp -q "$1" "$2:/root/Remvanta.AppImage"
    docker exec "$2" chmod +x /root/Remvanta.AppImage
}
# No FUSE in a container: the AppImage unpacks itself to run.
start() { # container
    docker exec -d -e DISPLAY=:7 -e LANG=C.UTF-8 -e XDG_RUNTIME_DIR=/run/user/0 -e APPIMAGE_EXTRACT_AND_RUN=1 \
        -e WEBKIT_DISABLE_COMPOSITING_MODE=1 "$1" sh -c 'exec /root/Remvanta.AppImage >>/root/app.log 2>&1'
    within 60 window "$1" || fail "$1: the app opened no window"
}
window() { docker exec -e DISPLAY=:7 "$1" xdotool search --onlyvisible --name '^Remvanta$'; }
running() { docker exec "$1" pgrep -x 'remvanta|AppRun.wrapped' >/dev/null; }
stop() {
    docker exec "$1" pkill -x 'remvanta|AppRun.wrapped' || true
    within 20 sh -c "! docker exec $1 pgrep -x 'remvanta|AppRun.wrapped'" || fail "$1: the app does not end"
}
key() { # container, keys of xdotool
    pc=$1
    shift
    docker exec -e DISPLAY=:7 "$pc" sh -c 'xdotool windowfocus "$(xdotool search --onlyvisible --name "^Remvanta$" | tail -1)" key "$@"' sh "$@"
}
# The field for the address has the keyboard when the page opens. Typed again when the page was not there yet.
add() { # container, version
    tries=0
    until owner call GET /join-requests | grep -q "\"name\":\"$1\""; do
        tries=$((tries + 1))
        [ "$tries" -le 6 ] || fail "$1: the server was not asked to add this computer"
        sleep 3
        key "$1" ctrl+a
        docker exec -e DISPLAY=:7 "$1" xdotool type --delay 40 http://remvanta.home:8080
        key "$1" Return
        sleep 3
    done
    owner accept "$1" >/dev/null || fail "$1: the computer could not be accepted"
    # The address has no https, so the app asks whether it was really the owner: "No", then "Yes, the same code".
    sleep 5
    key "$1" Tab Tab Return
    within 60 online "$1" "$2" || fail "$1 does not come online with $2: $(list)"
}
# One line for each computer: name, id, status and the version of its app.
list() { owner call GET /devices | python3 -c 'import json, sys
for d in json.load(sys.stdin)["items"]: print(d["name"], d["id"], d["status"], d.get("agent_version"))'; }
online() { list | grep -q "^$1 [0-9a-f-]* ONLINE $2\$"; }
id_of() { list | sed -n "s/^$1 \([0-9a-f-]*\) .*/\1/p"; }

computer "$FRESH"
put "$NEW" "$FRESH"
start "$FRESH"
add "$FRESH" "$VERSION"
sleep 10
running "$FRESH" || fail "the app ended by itself"
pass "on a computer that never had it, $VERSION opens, asks the server, and is online once it is accepted"

computer "$OVER"
put "$OLD" "$OVER"
start "$OVER"
add "$OVER" '[0-9.]*'
within 60 sh -c "docker exec $OVER test -s $STATE/identity.json" || fail "the version before did not keep who this computer is"
if online "$OVER" "$VERSION"; then fail "the version before says it is $VERSION too"; fi
ID=$(id_of "$OVER")
stop "$OVER"
# What a person turned off, in the words of the app itself (src-tauri/src/settings.rs).
docker exec "$OVER" sh -c "printf '%s' '{\"automatic_updates\":false,\"start_with_computer\":false}' >$STATE/app.json"
put "$NEW" "$OVER"
start "$OVER"
within 60 online "$OVER" "$VERSION" || fail "in the place of the version before, $VERSION does not come online: $(list)"
[ "$(id_of "$OVER")" = "$ID" ] || fail "after the update it is another computer: $(list)"
sleep 10
running "$OVER" || fail "the app ended by itself after the update"
[ "$(docker exec "$OVER" python3 -c "import json; d = json.load(open('$STATE/app.json')); print(d['automatic_updates'], d['start_with_computer'])")" = "False False" ] \
    || fail "the settings from before the update are gone"
pass "in the place of the version before, $VERSION is the same computer, online with nobody asked, with its settings"
