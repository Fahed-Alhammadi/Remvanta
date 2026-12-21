#!/bin/sh
# The Windows system service, end to end. By hand before a release: it needs a Windows PC
# with a desktop, so it is not in CI. Run it on the Mac (or any machine with SSH to both).
#
# What it shows: the installer sets the service up and adds the PC in one step; another
# computer then controls the PC with nobody asked, sends Ctrl+Alt+Del, leaves Windows'
# protected screen again with Escape, and a click on the banner ends the session; clipboard
# text and a file arrive; the app can read the service's state; an administrator's switch
# turns nobody-is-here off, and the person signed in is then asked; and uninstalling
# removes all of it. It uses the DEVELOPMENT build, an app of its own.
#
# It does not lock the PC or restart it: the lock screen, the sign-in screen after a
# restart and typing a password are tried by a person.
#
# Before it:
#   - the project is copied to both machines (see CLAUDE.md or the README's build notes);
#   - on the Linux machine: the server image, and the test agent (core/build.sh);
#   - on the Windows PC: pwsh apps\desktop\build.ps1 -Configuration Debug -Installer
#
#   REMVANTA_LINUX_ADDRESS=192.168.1.7 sh scripts/e2e-windows-service.sh remvanta:test
#
# REMVANTA_LINUX_HOST and REMVANTA_WINDOWS_HOST are the SSH names (claude-vm, claude-win-vm),
# REMVANTA_E2E_PORT the port the test server is published on (18094).
# The values put into the SSH commands are meant to be filled in here, on this side.
# shellcheck disable=SC2029
set -eu

IMAGE=${1:?usage: e2e-windows-service.sh <server image>}
LINUX=${REMVANTA_LINUX_HOST:-claude-vm}
WINDOWS=${REMVANTA_WINDOWS_HOST:-claude-win-vm}
ADDRESS=${REMVANTA_LINUX_ADDRESS:?give REMVANTA_LINUX_ADDRESS: the address of the Linux machine as the Windows PC sees it}
PORT=${REMVANTA_E2E_PORT:-18094}
NAME=remvanta-e2e-winsvc

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
windows() { ssh "$WINDOWS" "pwsh -NoProfile -File C:\\work\\Remvanta\\apps\\desktop\\windows\\service-test.ps1 $*"; }

cleanup() {
    windows remove >/dev/null 2>&1 || true
    ssh "$LINUX" "docker rm -fv $NAME $NAME-b >/dev/null 2>&1; docker network rm $NAME >/dev/null 2>&1; rm -rf ~/Remvanta/_vm/winsvc" || true
}
trap cleanup EXIT INT TERM

# A server the Windows PC can reach, an owner whose group lets people in with nobody
# asked, and a second computer (the test agent) that is signed in as that owner.
LINE=$(ssh "$LINUX" "IMAGE='$IMAGE' ADDRESS='$ADDRESS' PORT='$PORT' NAME='$NAME' sh -s" <<'REMOTE'
set -eu
cd ~/Remvanta && export PATH=$HOME/tools/go/bin:$PATH
ROOT=$PWD
. scripts/lib/go.sh
WORK=~/Remvanta/_vm/winsvc
mkdir -p "$WORK"
docker rm -fv "$NAME" "$NAME-b" >/dev/null 2>&1 || true
docker network rm "$NAME" >/dev/null 2>&1 || true
gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux amd64
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://$ADDRESS:$PORT"
docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" -p "$ADDRESS:$PORT:8080" --security-opt no-new-privileges:true \
    --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$ADDRESS" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
# On the machine's own network: a bridged container gets no direct route to the Windows PC.
docker run -d --name "$NAME-b" --network host -v remvanta-linux-target:/target:ro remvanta-linux-build \
    sh -c 'mkdir -p /work && sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$NAME-b:/work/testowner"
i=0
until docker exec "$NAME-b" curl -fsS "$URL/readyz" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 120 ] || { echo "the server did not start" >&2; exit 1; }
    sleep 0.5
done
owner() { docker exec "$NAME-b" /work/testowner -state /work/owner.json "$@"; }
agent() { docker exec "$NAME-b" /target/debug/remvanta-agent --state /work/controller "$@"; }
owner -server "$URL" -password "$PASSWORD" setup >/dev/null
owner allow view control clipboard files >/dev/null
owner unattended on >/dev/null
agent server "$URL" >/dev/null 2>&1
agent enroll "$(owner code)" "Test controller" >/dev/null 2>&1
docker exec -d "$NAME-b" sh -c '/target/debug/remvanta-agent --state /work/controller sign-in > /work/sign-in 2>&1'
sleep 3
owner approve "$(docker exec "$NAME-b" sed -n 's/^OPEN //p' /work/sign-in)" >/dev/null
sleep 2
echo "$URL#$(owner code)"
REMOTE
)
case $LINE in http*'#'*) pass "a test server at ${LINE%%#*} and a second computer signed in to it" ;; *) fail "no line from the test server" ;; esac

windows install "'$LINE'" || fail "the service was not set up"

DEVICE=$(windows device | tr -d '\r\n')
[ -n "$DEVICE" ] || fail "the Windows PC has no device id"

# Ctrl+Alt+Del, a look, Escape, then a click on the banner at the top of the screen. The
# banner ends the session, so the agent must report that the host ended it.
KEYS="ControlLeft+AltLeft+Delete,wait:3000,Escape,wait:1500,click:0.5:0.02,wait:4000"
ENDED=$(ssh "$LINUX" "docker exec $NAME-b sh -c 'timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --unattended --keys $KEYS --frames 100000 > /work/session.log 2>&1; grep -o ended_by_host /work/session.log | head -1'" | tr '\n' ' ')
case $ENDED in *ended_by_host*) pass "the second computer controlled the PC with nobody asked, until the banner ended it" ;; *) fail "the session did not go as expected: $ENDED" ;; esac

windows session || fail "the PC's own log does not show the session"

# Clipboard text and a file, sent from far with nobody asked.
TEXT="sent by the test $(date +%s)"
FILE="remvanta-test-$(date +%s).txt"
ssh "$LINUX" "docker exec $NAME-b sh -c 'printf %s \"$TEXT\" > /work/clip; echo hello > /work/$FILE; \
    timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --unattended --frames 5 --clipboard-file /work/clip --clipboard-send > /work/clip.log 2>&1; \
    timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --unattended --frames 5 --files-dir /work/files --send-file /work/$FILE > /work/file.log 2>&1'" ||
    fail "the clipboard or the file was not sent: $(ssh "$LINUX" "docker exec $NAME-b sh -c 'grep -v OpenH264 /work/clip.log | tail -2; grep -v OpenH264 /work/file.log 2>/dev/null | tail -2'" | cut -c1-300)"
windows transfer "'$TEXT'" "$FILE" || fail "the clipboard or the file did not arrive"

# What the app is told, the administrator's switch, and the question a person answers.
windows status on || fail "the service's state"
windows switch off || fail "the switch"
windows status off || fail "the service's state after the switch"
ssh "$LINUX" "docker exec -d $NAME-b sh -c 'timeout 60 /target/debug/remvanta-agent --state /work/controller connect $DEVICE --frames 5 > /work/asked.log 2>&1'"
windows yes || fail "the question"
sleep 6
windows asked || fail "the answer"
windows switch on || fail "the switch back"
windows status on || fail "the service's state after the switch back"
windows remove || fail "removing it left something"
trap - EXIT INT TERM
ssh "$LINUX" "docker rm -fv $NAME $NAME-b >/dev/null; docker network rm $NAME >/dev/null; rm -rf ~/Remvanta/_vm/winsvc"
pass "the test server and the second computer are removed"
echo "all checks passed"
