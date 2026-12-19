#!/bin/sh
# Runs the server tests with the race detector in containers, for a machine that has Docker
# and no Go or PostgreSQL of its own:
#
#   sh scripts/test-server-in-docker.sh
#
# It starts the container remvanta-test-pg on the network remvanta-test-net and removes both
# afterwards. Go's caches are kept in the volumes remvanta-go-cache and remvanta-go-mod.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cleanup() {
    status=$?
    docker rm -fv remvanta-test-pg >/dev/null 2>&1 || true
    docker network rm remvanta-test-net >/dev/null 2>&1 || true
    exit "$status"
}
trap cleanup EXIT INT TERM
docker network create remvanta-test-net >/dev/null
docker run -d --name remvanta-test-pg --network remvanta-test-net -e POSTGRES_PASSWORD=test -e POSTGRES_DB=remvanta_test postgres:17.12 >/dev/null
i=0
until docker exec remvanta-test-pg pg_isready -q -U postgres -d remvanta_test; do
    i=$((i + 1))
    [ "$i" -le 60 ] || { echo "PostgreSQL did not start" >&2; exit 1; }
    sleep 0.5
done
# The backup tests need pg_dump and pg_restore 17, which Debian 13 has.
docker run --rm --network remvanta-test-net -v "$ROOT":/src:ro -v remvanta-go-cache:/root/.cache -v remvanta-go-mod:/go/pkg/mod -w /src/server \
    -e REMVANTA_TEST_DATABASE_URL=postgres://postgres:test@remvanta-test-pg:5432/remvanta_test golang:1.27 sh -c '
        apt-get update -qq >/dev/null && apt-get install -y -qq postgresql-client >/dev/null
        go vet ./... && go test -race -count=1 -p 1 "$@" ./...' sh "$@"
