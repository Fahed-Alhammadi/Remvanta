#!/bin/sh
# End-to-end test of the web console: builds the console into the server, starts the server
# on a fresh database, and drives it with a real browser and simulated devices.
#
#   REMVANTA_TEST_DATABASE_URL=postgres://postgres:test@127.0.0.1:55432/remvanta_test sh scripts/e2e-console.sh
#
# It makes and drops its own database (remvanta_e2e) on that PostgreSQL server, uses port
# 18081 (REMVANTA_E2E_PORT changes it), and stops everything it started. REMVANTA_SCREENSHOTS=1
# also writes screenshots/web.
#
# To test a built image instead (with its own database and relay inside):
#   REMVANTA_E2E_IMAGE=remvanta:test sh scripts/e2e-console.sh
# That starts one container named remvanta-e2e and removes it afterwards.
set -eu

IMAGE=${REMVANTA_E2E_IMAGE:-}
[ -n "$IMAGE" ] || : "${REMVANTA_TEST_DATABASE_URL:?set it to a PostgreSQL the tests may use, or set REMVANTA_E2E_IMAGE}"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
WORK=$(mktemp -d)
PORT=${REMVANTA_E2E_PORT:-18081}
BASE_DB=${REMVANTA_TEST_DATABASE_URL:-}
BASE_DB=${BASE_DB%/*}
SERVER_PID=""

cleanup() {
    status=$?
    [ -n "$SERVER_PID" ] && kill "$SERVER_PID" 2>/dev/null || true
    # The simulated devices are started by the test and write their process ids here.
    for f in "$WORK"/sim/*/pid; do
        [ -f "$f" ] && kill "$(cat "$f")" 2>/dev/null || true
    done
    wait 2>/dev/null || true
    if [ -n "$IMAGE" ]; then
        [ "$status" -eq 0 ] || docker logs remvanta-e2e >"$WORK/server.log" 2>&1 || true
        docker rm -fv remvanta-e2e >/dev/null 2>&1 || true
    else
        if [ -x "$WORK/e2edb" ]; then "$WORK/e2edb" drop "$BASE_DB" remvanta_e2e || true; fi
    fi
    if [ "$status" -ne 0 ] && [ -f "$WORK/server.log" ]; then
        echo "---- server log" >&2
        tail -40 "$WORK/server.log" >&2
    fi
    if [ "$status" -ne 0 ]; then
        for f in "$WORK"/sim/*/log; do
            [ -s "$f" ] && { echo "---- simulated device $(basename "$(dirname "$f")")" >&2; tail -10 "$f" >&2; }
        done
        # What the page showed at that moment, as Playwright wrote it down.
        find "$ROOT/apps/console/test-results" -name error-context.md -exec head -150 {} + >&2 2>/dev/null || true
    fi
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM

mkdir -p "$WORK/data" "$WORK/sim"
E2E_PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
(cd "$ROOT/apps/console" && pnpm install --frozen-lockfile >/dev/null)
gobuild "$WORK/remvanta-sim" ./cmd/remvanta-sim

if [ -n "$IMAGE" ]; then
    echo "starting $IMAGE"
    docker run -d --name remvanta-e2e -p "127.0.0.1:$PORT:8080" \
        --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
        -e REMVANTA_ORGANIZATION="Home Lab" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$E2E_PASSWORD" \
        "$IMAGE" >/dev/null
else
    echo "building the console and the server"
    (cd "$ROOT/apps/console" && pnpm build >/dev/null)
    gobuild "$WORK/remvanta" ./cmd/remvanta && gobuild "$WORK/e2edb" ./cmd/remvanta-e2edb && "$WORK/e2edb" create "$BASE_DB" remvanta_e2e
    REMVANTA_LISTEN="127.0.0.1:$PORT" REMVANTA_DATABASE_URL="$BASE_DB/remvanta_e2e" REMVANTA_DATA_DIR="$WORK/data" \
        REMVANTA_ORGANIZATION="Home Lab" REMVANTA_ADMIN_USERNAME=admin REMVANTA_ADMIN_PASSWORD="$E2E_PASSWORD" \
        "$WORK/remvanta" serve >"$WORK/server.log" 2>&1 &
    SERVER_PID=$!
    # The test loses its password on purpose at the end. In the image the command finds these by itself.
    printf '#!/bin/sh\nREMVANTA_DATABASE_URL="%s" REMVANTA_DATA_DIR="%s" exec "%s" reset-owner\n' "$BASE_DB/remvanta_e2e" "$WORK/data" "$WORK/remvanta" >"$WORK/reset"
    chmod +x "$WORK/reset"
    export REMVANTA_E2E_RESET="$WORK/reset"
fi

i=0
until curl -fsS "http://127.0.0.1:$PORT/readyz" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -gt 120 ] && { echo "the server did not become ready" >&2; exit 1; }
    [ -z "$SERVER_PID" ] || kill -0 "$SERVER_PID" 2>/dev/null || { echo "the server stopped" >&2; exit 1; }
    sleep 0.5
done

cd "$ROOT/apps/console"
# localhost, not 127.0.0.1: browsers offer passkeys on localhost and on HTTPS only.
REMVANTA_E2E_URL="http://localhost:$PORT" REMVANTA_E2E_PASSWORD="$E2E_PASSWORD" REMVANTA_E2E_SIM="$WORK/remvanta-sim" \
    REMVANTA_E2E_WORK="$WORK/sim" pnpm exec playwright test e2e/console.spec.ts --trace off "$@"
