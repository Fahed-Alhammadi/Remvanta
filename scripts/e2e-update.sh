#!/bin/sh
# Tests the updater of the Windows and Linux apps (docs/adr/0010) on Linux, against a feed
# on 127.0.0.1 inside one container, with a key made for this run and thrown away.
#
#   sh scripts/e2e-update.sh
#
# Needs Docker, Go and openssl, and the core built for Linux first
# (`core/build.sh`): it uses the image remvanta-linux-build and the volume
# remvanta-linux-target. Starts one container named remvanta-e2e-update and removes it.
# It never reads Keys/ and never reaches the internet.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
NAME=remvanta-e2e-update
WORK=$(mktemp -d)
PORT=18085

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        for log in "$WORK"/*.log; do
            [ -f "$log" ] && { echo "---- $log"; tail -5 "$log"; }
        done
    fi
    # What the container wrote belongs to its root user: let it remove that itself.
    docker exec "$NAME" sh -c 'rm -rf /work/state /work/app' >/dev/null 2>&1 || true
    docker rm -fv "$NAME" >/dev/null 2>&1 || true
    rm -rf "$WORK"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }

gobuild "$WORK/updatesign" ./cmd/remvanta-updatesign
openssl genpkey -algorithm ed25519 -out "$WORK/test.pem" 2>/dev/null
openssl genpkey -algorithm ed25519 -out "$WORK/other.pem" 2>/dev/null
PUBLIC=$("$WORK/updatesign" public -key "$WORK/test.pem")
OTHER=$("$WORK/updatesign" public -key "$WORK/other.pem")

mkdir -p "$WORK/feed" "$WORK/app" "$WORK/state"
# The updater replaces a file; what is in it does not matter to it.
printf '#!/bin/sh\necho "Remvanta 0.2.0"\n' >"$WORK/feed/Remvanta-0.2.0.AppImage"
URL="http://127.0.0.1:$PORT/Remvanta-0.2.0.AppImage"
old() {
    # The file the updater wrote belongs to the container's user; the folder is open.
    rm -f "$WORK/app/Remvanta.AppImage"
    printf '#!/bin/sh\necho "Remvanta 0.1.0"\n' >"$WORK/app/Remvanta.AppImage"
    chmod 755 "$WORK/app/Remvanta.AppImage"
}
publish() { # key, public key
    "$WORK/updatesign" sign -key "$1" -public "$2" -version 0.2.0 -notes "A test release." -out "$WORK/feed/latest.json" \
        "linux-x86_64,appimage,$URL,$WORK/feed/Remvanta-0.2.0.AppImage" "linux-aarch64,appimage,$URL,$WORK/feed/Remvanta-0.2.0.AppImage"
}
chmod -R a+rwX "$WORK"

docker run -d --name "$NAME" -v "$WORK:/work" -v remvanta-linux-target:/target:ro remvanta-linux-build \
    python3 -m http.server "$PORT" --bind 127.0.0.1 --directory /work/feed >/dev/null
i=0
until docker exec "$NAME" python3 -c "import socket; socket.create_connection(('127.0.0.1', $PORT), 1).close()" 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -le 40 ] || fail "the test feed did not start"
    sleep 0.25
done
update() { # version, then extra options
    version=$1
    shift
    docker exec "$NAME" /target/debug/remvanta-agent --state /work/state update --update-feed "http://127.0.0.1:$PORT/latest.json" \
        --update-file /work/app/Remvanta.AppImage --update-version "$version" "$@" >"$WORK/update.log" 2>&1
}
installed() { grep -q 'Remvanta 0.2.0' "$WORK/app/Remvanta.AppImage"; }

if "$WORK/updatesign" sign -key "$WORK/other.pem" -public "$PUBLIC" -version 0.2.0 -out "$WORK/feed/latest.json" \
    "linux-x86_64,appimage,$URL,$WORK/feed/Remvanta-0.2.0.AppImage" 2>/dev/null; then
    fail "the release tool signed with a key that does not fit the public key"
fi
pass "the release tool refuses a private key that does not fit the public key in the apps"

old
publish "$WORK/test.pem" "$PUBLIC"
update 0.1.0 --update-key "$PUBLIC" || fail "the update did not go through: $(grep -v '^{' "$WORK/update.log" | tail -1)"
grep -q '"state":"downloading"' "$WORK/update.log" || fail "no download was reported"
grep -q '"state":"ready","version":"0.2.0","notes":"A test release."' "$WORK/update.log" || fail "the downloaded version was not reported as ready"
installed || fail "the new version is not in place"
[ -x "$WORK/app/Remvanta.AppImage" ] || fail "the new file cannot be started"
pass "version 0.1.0 finds 0.2.0, downloads it, checks it and puts it in place, still startable"

update 0.2.0 --update-key "$PUBLIC" || fail "looking again failed: $(grep -v '^{' "$WORK/update.log" | tail -1)"
grep -q '"state":"current"' "$WORK/update.log" || fail "the newest version did not say it is current"
grep -q '"installed":false' "$WORK/update.log" || fail "something was installed over the newest version"
pass "the newest version finds nothing to do"

# A file changed after it was signed.
old
printf 'x' >>"$WORK/feed/Remvanta-0.2.0.AppImage"
if update 0.1.0 --update-key "$PUBLIC"; then fail "a file changed after signing was accepted"; fi
grep -q 'UPDATE_FAILED' "$WORK/update.log" || fail "a changed file failed for another reason: $(tail -1 "$WORK/update.log")"
if installed; then fail "a file changed after signing was put in place"; fi
pass "a download that was changed after signing is refused and nothing is replaced"

# A release signed by someone else's key.
printf '#!/bin/sh\necho "Remvanta 0.2.0"\n' >"$WORK/feed/Remvanta-0.2.0.AppImage"
publish "$WORK/other.pem" "$OTHER"
if update 0.1.0 --update-key "$PUBLIC"; then fail "a release signed with another key was accepted"; fi
if installed; then fail "a release signed with another key was put in place"; fi
pass "a release signed with another key is refused"

# Without --update-key the agent uses the key built into the core, as the apps do.
publish "$WORK/test.pem" "$PUBLIC"
if update 0.1.0; then fail "the core's own key accepted a release signed with a test key"; fi
if installed; then fail "a release the core's key does not know was put in place"; fi
pass "the key built into the core refuses a release it did not sign"

echo "PASS: updates are found, checked against the key and put in place"
