#!/bin/sh
# End-to-end test of controlling a computer from the browser: a real image, real hosts (the
# test agent, which draws a picture instead of capturing a screen and writes down the input
# it is given), and a real browser that connects to them, clicks, types and uses the
# clipboard. The main case is the one this project exists for: a computer that was added
# with one pasted line is used from the browser with nobody there to say yes.
#
#   sh scripts/e2e-browser-control.sh remvanta:test
#
# Linux only, and Docker must be on this machine: the hosts run in the Linux build image on
# this machine's network, from the agent that `apps/linux/build.sh core` (or `app`) built.
# The browser runs on this machine (pnpm and Playwright's Chromium), or in a container when
# this machine has neither:
#   REMVANTA_E2E_BROWSER_IMAGE=mcr.microsoft.com/playwright:v1.66.1-noble sh scripts/e2e-browser-control.sh remvanta:test
#
# It uses port 18089 on this machine's loopback address and only containers whose names
# start with remvanta-e2e-bc. It removes those when it ends. Needs Go for the test owner.
# REMVANTA_E2E_SHOTS=<folder> keeps screenshots there.
set -eu

IMAGE=${1:?give the image to test, for example remvanta:test}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
SERVER=remvanta-e2e-bc
HOSTS=remvanta-e2e-bc-hosts
BROWSER=remvanta-e2e-bc-browser
PORT=18089
URL="http://127.0.0.1:$PORT"
AGENT=/target/debug/remvanta-agent
WORK=$(mktemp -d)
chmod 755 "$WORK"

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        for host in asked den old; do
            echo "---- the host '$host'" >&2
            grep -v OpenH264 "$WORK/$host.log" 2>/dev/null | tail -8 | cut -c1-400 >&2 || true
        done
        echo "---- $SERVER" >&2
        docker logs "$SERVER" 2>&1 | tail -30 >&2 || true
    fi
    docker rm -fv "$BROWSER" "$HOSTS" "$SERVER" >/dev/null 2>&1 || true
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$BROWSER" "$HOSTS" "$SERVER" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }

gobuild "$WORK/testowner" ./cmd/remvanta-testowner
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"

echo "starting $IMAGE"
docker run -d --name "$SERVER" -p "127.0.0.1:$PORT:8080" \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_ORGANIZATION="Home Lab" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" \
    "$IMAGE" >/dev/null
# The hosts: one container on this machine's network, running as the caller so that what
# they write into the work folder can be read and removed from here.
docker run -d --name "$HOSTS" --network host --user "$(id -u):$(id -g)" -e HOME=/work \
    -v "$WORK":/work -v remvanta-linux-target:/target:ro remvanta-linux-build sleep infinity >/dev/null
docker exec "$HOSTS" test -x "$AGENT" || fail "the test agent is missing: run apps/linux/build.sh core"
i=0
until curl -fsS "$URL/readyz" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 120 ] || fail "the server did not become ready"
    sleep 0.5
done

owner() { "$WORK/testowner" -state "$WORK/owner.json" "$@"; }
owner -server "$URL" -password "$PASSWORD" setup
owner allow view control clipboard

agent() { # state folder, arguments
    state=$1
    shift
    docker exec "$HOSTS" "$AGENT" --state "/work/$state" "$@"
}
# Three computers, each added with one pasted line, as the console's dialog gives it.
#   asked: its owner turned the switch off, so someone there is asked (the agent says yes).
#   den:   added and left alone. Nobody is there, and nothing ever says yes.
#   old:   runs a version from before browsers could control.
agent asked join "$URL#$(owner code)" "Front desk PC" --ask >"$WORK/asked.log" 2>&1 || fail "the first computer could not be added: $(tail -2 "$WORK/asked.log")"
agent den join "$URL#$(owner code)" "Den PC" >"$WORK/den.log" 2>&1 || fail "the second computer could not be added: $(tail -2 "$WORK/den.log")"
agent old --update-version 0.2.0 join "$URL#$(owner code)" "Old laptop" --ask >"$WORK/old.log" 2>&1 || fail "the third computer could not be added: $(tail -2 "$WORK/old.log")"
printf 'from the front desk' >"$WORK/asked-clipboard.txt"
# The test agent's `host` sets the switch each time it starts: on only with --unattended.
docker exec -d "$HOSTS" sh -c "exec $AGENT --state /work/asked host --approve --test-pattern --input-log /work/asked-input.log --clipboard-file /work/asked-clipboard.txt >>/work/asked.log 2>&1"
docker exec -d "$HOSTS" sh -c "exec $AGENT --state /work/den host --unattended --test-pattern --input-log /work/den-input.log --clipboard-file /work/den-clipboard.txt >>/work/den.log 2>&1"
docker exec -d "$HOSTS" sh -c "exec $AGENT --state /work/old --update-version 0.2.0 host --approve --test-pattern --input-log /work/old-input.log >>/work/old.log 2>&1"

# The test reads these. localhost, not 127.0.0.1, as for the console's own test.
SECRET=$(sed -n 's/.*"secret": *"\([A-Z2-7=]*\)".*/\1/p' "$WORK/owner.json")
[ -n "$SECRET" ] || fail "the test owner's second step was not set up"
cat >"$WORK/env" <<VARS
REMVANTA_E2E_URL=http://localhost:$PORT
REMVANTA_E2E_PASSWORD=$PASSWORD
REMVANTA_E2E_TOTP=$SECRET
VARS

if [ -n "${REMVANTA_E2E_BROWSER_IMAGE:-}" ]; then
    PNPM=$(sed -n 's/.*"packageManager": *"pnpm@\([^"]*\)".*/\1/p' "$ROOT/apps/console/package.json")
    docker volume create remvanta-pnpm-store >/dev/null
    set -- --rm --name "$BROWSER" --network host --ipc host --env-file "$WORK/env" -e PNPM="$PNPM" -e CI=1 \
        -e REMVANTA_E2E_WORK=/hosts -v "$ROOT":/src:ro -v "$WORK":/hosts:ro -v remvanta-pnpm-store:/store
    if [ -n "${REMVANTA_E2E_SHOTS:-}" ]; then
        mkdir -p "$REMVANTA_E2E_SHOTS"
        set -- "$@" -v "$REMVANTA_E2E_SHOTS":/shots -e REMVANTA_E2E_SHOTS=/shots -e REMVANTA_SCREENSHOTS=1 -e SHOTS_OWNER="$(id -u):$(id -g)"
    fi
    # The source is mounted read only and copied inside, so nothing is written into the project.
    docker run "$@" "$REMVANTA_E2E_BROWSER_IMAGE" sh -c '
        set -eu
        mkdir -p /work/apps && cd /work
        tar -C /src/apps --exclude node_modules --exclude dist -cf - console | tar -C /work/apps -xf -
        npm install -g --silent "pnpm@$PNPM"
        cd /work/apps/console
        pnpm config set store-dir /store
        pnpm install --frozen-lockfile >/dev/null
        status=0
        pnpm exec playwright test e2e/control.spec.ts --trace off || status=$?
        # After a failure the page as it was is kept next to the screenshots.
        if [ -n "${SHOTS_OWNER:-}" ] && [ "$status" -ne 0 ] && [ -d test-results ]; then cp -r test-results /shots/failure; fi
        [ -z "${SHOTS_OWNER:-}" ] || chown -R "$SHOTS_OWNER" /shots
        exit "$status"'
else
    cd "$ROOT/apps/console"
    pnpm install --frozen-lockfile >/dev/null
    set -a
    # shellcheck source=/dev/null
    . "$WORK/env"
    set +a
    REMVANTA_E2E_WORK="$WORK" REMVANTA_SCREENSHOTS=${REMVANTA_E2E_SHOTS:+1} pnpm exec playwright test e2e/control.spec.ts --trace off
fi
echo "controlling a computer from the browser: passed"
