#!/bin/sh
# Checks the web console in a container, for a machine that has Docker and need not have
# Node: type check, unit tests, a build and the dependency audit.
#
#   sh scripts/test-console-in-docker.sh
#
# The source is mounted read only and copied inside the container, so nothing is written
# into the project. Downloads are kept in the volume remvanta-pnpm-store. It leaves no
# container behind. The browser test is scripts/e2e-console.sh.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
PNPM=$(sed -n 's/.*"packageManager": *"pnpm@\([^"]*\)".*/\1/p' "$ROOT/apps/console/package.json")
[ -n "$PNPM" ] || { echo "apps/console/package.json names no pnpm version" >&2; exit 1; }
docker volume create remvanta-pnpm-store >/dev/null
exec docker run --rm -v "$ROOT":/src:ro -v remvanta-pnpm-store:/store -e PNPM="$PNPM" -e CI=1 node:26.15.1-trixie-slim sh -c '
    set -eu
    mkdir -p /work/apps && cd /work
    cp -R /src/contracts /work/contracts
    tar -C /src/apps --exclude node_modules --exclude dist -cf - console | tar -C /work/apps -xf -
    npm install -g --silent "pnpm@$PNPM"
    cd /work/apps/console
    pnpm config set store-dir /store
    pnpm install --frozen-lockfile
    pnpm exec tsc --noEmit
    pnpm test
    pnpm exec vite build
    pnpm audit'
