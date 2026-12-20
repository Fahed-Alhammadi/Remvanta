#!/bin/sh
# End-to-end test of RDP and VNC from the browser: a real image, a real computer with Remote
# Desktop (xrdp), a real one with VNC (TigerVNC), and a real browser that connects to both,
# types on them and checks that the typing arrived.
#
#   sh scripts/e2e-gateway.sh remvanta:test
#
# The browser runs on this machine (pnpm and Playwright's Chromium, as for e2e-console.sh),
# or in a container when this machine has neither (Linux only):
#   REMVANTA_E2E_BROWSER_IMAGE=mcr.microsoft.com/playwright:v1.66.1-noble sh scripts/e2e-gateway.sh remvanta:test
#
# It builds two small test images (remvanta-e2e-gw-xrdp, remvanta-e2e-gw-vnc) and keeps them
# for the next run. It uses ports 18086 to 18088 on this machine's loopback address, and only
# containers and a network whose names start with remvanta-e2e-gw. It removes those when it ends.
# REMVANTA_E2E_SHOTS=<folder> keeps screenshots there.
set -eu

IMAGE=${1:?give the image to test, for example remvanta:test}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
NET=remvanta-e2e-gw
SERVER=remvanta-e2e-gw
RDP=remvanta-e2e-gw-xrdp
VNC=remvanta-e2e-gw-vnc
BROWSER=remvanta-e2e-gw-browser
PORT=18086
RDP_PROOF=18087
VNC_PROOF=18088
LOGS=$(mktemp -d)

random() { od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'; }
ADMIN_PASSWORD="e2e-$(random 12)"
RDP_PASSWORD="rdp-$(random 8)"
# VNC compares only eight characters.
VNC_PASSWORD="v$(random 4 | cut -c1-7)"

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        for c in "$SERVER" "$RDP" "$VNC"; do
            echo "---- $c" >&2
            docker logs "$c" 2>&1 | tail -40 >&2 || true
        done
    fi
    docker rm -fv "$BROWSER" "$SERVER" "$RDP" "$VNC" >/dev/null 2>&1 || true
    docker network rm "$NET" >/dev/null 2>&1 || true
    rm -rf "${LOGS:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM

echo "building the test computers"
docker build -q -t "$RDP" -f "$ROOT/scripts/gateway/xrdp.Dockerfile" "$ROOT/scripts/gateway" >/dev/null
docker build -q -t "$VNC" -f "$ROOT/scripts/gateway/vnc.Dockerfile" "$ROOT/scripts/gateway" >/dev/null

docker rm -fv "$BROWSER" "$SERVER" "$RDP" "$VNC" >/dev/null 2>&1 || true
docker network rm "$NET" >/dev/null 2>&1 || true
docker network create "$NET" >/dev/null
docker run -d --name "$RDP" --network "$NET" -p "127.0.0.1:$RDP_PROOF:8000" -e TEST_PASSWORD="$RDP_PASSWORD" "$RDP" >/dev/null
docker run -d --name "$VNC" --network "$NET" -p "127.0.0.1:$VNC_PROOF:8000" -e TEST_PASSWORD="$VNC_PASSWORD" "$VNC" >/dev/null
echo "starting $IMAGE"
docker run -d --name "$SERVER" --network "$NET" -p "127.0.0.1:$PORT:8080" \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_ORGANIZATION="Home Lab" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$ADMIN_PASSWORD" \
    "$IMAGE" >/dev/null

wait_for() {
    i=0
    until curl -fsS "$1" >/dev/null 2>&1; do
        i=$((i + 1))
        [ "$i" -gt 120 ] && { echo "$2 did not become ready" >&2; exit 1; }
        sleep 0.5
    done
}
wait_for "http://127.0.0.1:$PORT/readyz" "the server"
wait_for "http://127.0.0.1:$RDP_PROOF/" "the RDP test computer"
wait_for "http://127.0.0.1:$VNC_PROOF/" "the VNC test computer"

# The test reads these. localhost, not 127.0.0.1, as for the console's own test.
cat >"$LOGS/env" <<VARS
REMVANTA_E2E_URL=http://localhost:$PORT
REMVANTA_E2E_PASSWORD=$ADMIN_PASSWORD
REMVANTA_E2E_RDP_HOST=$RDP
REMVANTA_E2E_RDP_PASSWORD=$RDP_PASSWORD
REMVANTA_E2E_RDP_PROOF=http://127.0.0.1:$RDP_PROOF
REMVANTA_E2E_VNC_HOST=$VNC
REMVANTA_E2E_VNC_PASSWORD=$VNC_PASSWORD
REMVANTA_E2E_VNC_PROOF=http://127.0.0.1:$VNC_PROOF
VARS

if [ -n "${REMVANTA_E2E_BROWSER_IMAGE:-}" ]; then
    PNPM=$(sed -n 's/.*"packageManager": *"pnpm@\([^"]*\)".*/\1/p' "$ROOT/apps/console/package.json")
    docker volume create remvanta-pnpm-store >/dev/null
    set -- --rm --name "$BROWSER" --network host --ipc host --env-file "$LOGS/env" -e PNPM="$PNPM" -e CI=1 \
        -v "$ROOT":/src:ro -v remvanta-pnpm-store:/store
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
        pnpm exec playwright test e2e/gateway.spec.ts --trace off || status=$?
        # After a failure the page as it was is kept next to the screenshots.
        if [ -n "${SHOTS_OWNER:-}" ] && [ "$status" -ne 0 ] && [ -d test-results ]; then cp -r test-results /shots/failure; fi
        [ -z "${SHOTS_OWNER:-}" ] || chown -R "$SHOTS_OWNER" /shots
        exit "$status"'
else
    cd "$ROOT/apps/console"
    pnpm install --frozen-lockfile >/dev/null
    set -a
    # shellcheck source=/dev/null
    . "$LOGS/env"
    set +a
    # With screenshots asked for, they are taken at twice the size, as for the console's own.
    REMVANTA_SCREENSHOTS=${REMVANTA_E2E_SHOTS:+1} pnpm exec playwright test e2e/gateway.spec.ts --trace off
fi
echo "RDP and VNC from the browser: passed"
