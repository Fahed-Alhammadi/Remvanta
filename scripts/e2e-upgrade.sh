#!/bin/sh
# Takes the app of an OLDER release through the update to the version in this folder, and then
# connects to the computer. The other update tests compare a program with itself; this one shows that
# the check an installed version makes before it installs a new one lets the new one in, and that
# the computer can still be reached afterwards.
#
#   sh scripts/e2e-upgrade.sh remvanta:test ../Remvanta-v0.10.0 [../Remvanta-v0.8.0 ...]
#
# By hand before a release: it builds each old version as a development build, which takes a while. An old
# folder is made with, for example:
#   git archive --prefix=Remvanta-v0.10.0/ v0.10.0 | tar -x -C ..
# The AppImage that was made from it before (Remvanta-Dev-0.10.0-x86_64.AppImage) does as well.
# (A released program cannot be used: only development builds take a test's feed and key.)
#
# REMVANTA_E2E_BUILT=1 uses the 99.0.0 package that was built before (REMVANTA_TEST_VERSION=99.0.0 sh apps/desktop/package.sh debug)
# and builds nothing, so that another test can use the build volume at the same time. The old versions must then be AppImages.
#
# Four computers for each old version before 0.11 (one, on a server, for a newer one): one that is on a server; one that others also reach by its address (the
# old version then asks the new one to open its port, which 0.11 does not have any more, and the new one must still go in); and
# one that is on no server and only reached by its address, and one whose server would ask somebody first: both must keep their
# old version. Needs Docker, Go
# and openssl, the server image and the test agent (core/build.sh). Starts containers named
# remvanta-e2e-upgrade*, publishes nothing, and removes them. It never reads Keys/.
set -eu

IMAGE="${1:?usage: scripts/e2e-upgrade.sh <image> <folder of an old version>...}"
shift
[ "$#" -gt 0 ] || { echo "give the folder of an old version" >&2; exit 64; }
BUILT=${REMVANTA_E2E_BUILT:-0}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
# shellcheck source=scripts/lib/screen.sh
. "$ROOT/scripts/lib/screen.sh"
NAME=remvanta-e2e-upgrade
A=$NAME-a
B=$NAME-b
AGENT=/target/debug/remvanta-agent
WORK=$(mktemp -d)
PORT=18089

cleanup() {
    status=$?
    if [ "$status" -ne 0 ]; then
        echo "---- the app" >&2
        docker exec "$A" sh -c 'tail -15 /work/state/logs/remvanta.log; tail -5 /work/app.log; cat /work/page.txt' 2>/dev/null | cut -c1-300 >&2 || true
    fi
    docker rm -fv "$A" "$B" "$NAME" >/dev/null 2>&1 || true
    docker network rm "$NAME" >/dev/null 2>&1 || true
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$A" "$B" "$NAME" >/dev/null 2>&1 || true
docker network rm "$NAME" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok: $*"; }
a() { docker exec -e DISPLAY=:7 "$A" "$@"; }
b() { docker exec "$B" "$@"; }
within() { # seconds, command
    left=$1
    shift
    until "$@" >/dev/null 2>&1; do
        left=$((left - 1))
        [ "$left" -gt 0 ] || return 1
        sleep 1
    done
}
# An old version is given as its folder, or as the development AppImage that was made from it.
version_of() {
    case "$1" in *.AppImage) basename "$1" | sed -n 's/^Remvanta-Dev-\(.*\)-[^-]*\.AppImage$/\1/p'; return ;; esac
    sed -n 's/^version = "\(.*\)"/\1/p' "$1/apps/desktop/src-tauri/Cargo.toml" | head -1
}
ARCH=$(docker version --format '{{.Server.Arch}}' | sed 's/amd64/x86_64/; s/arm64/aarch64/')
mkdir -p "$WORK/feed" "$WORK/old"

# The old ones first: what stays in the build volume is this version's.
for folder in "$@"; do
    version=$(version_of "$folder")
    [ -n "$version" ] || fail "$folder is no Remvanta"
    case "$folder" in *.AppImage) cp "$folder" "$WORK/old/$version.AppImage"; continue ;; esac
    [ "$BUILT" != 1 ] || fail "REMVANTA_E2E_BUILT=1 builds nothing: give the AppImage of $version, not its folder"
    (cd "$folder" && sh apps/desktop/package.sh debug) >"$WORK/old.log" 2>&1 || { tail -20 "$WORK/old.log" >&2; fail "version $version was not built"; }
    docker run --rm -v remvanta-desktop-target:/target:ro -v "$WORK":/out remvanta-desktop-build \
        sh -c "cp /target/appimage/Remvanta-Dev-$version-$ARCH.AppImage /out/old/$version.AppImage && chown -R $(id -u):$(id -g) /out/old"
    echo "built $version"
done
if [ "$BUILT" != 1 ]; then
    REMVANTA_TEST_VERSION=99.0.0 sh "$ROOT/apps/desktop/package.sh" debug >"$WORK/new.log" 2>&1 || { tail -20 "$WORK/new.log" >&2; fail "the new version was not built"; }
fi
NEW="Remvanta-Dev-99.0.0-$ARCH.AppImage"
docker run --rm -v remvanta-desktop-target:/target:ro -v "$WORK":/out remvanta-desktop-build \
    sh -c "cp /target/appimage/$NEW /out/feed/ && chown -R $(id -u):$(id -g) /out/feed"
gobuild "$WORK/testowner" ./cmd/remvanta-testowner linux "$(docker version --format '{{.Server.Arch}}')"
gobuild "$WORK/updatesign" ./cmd/remvanta-updatesign
openssl genpkey -algorithm ed25519 -out "$WORK/test.pem" 2>/dev/null
PUBLIC=$("$WORK/updatesign" public -key "$WORK/test.pem")
"$WORK/updatesign" sign -key "$WORK/test.pem" -public "$PUBLIC" -version 99.0.0 -notes "A test release." -out "$WORK/feed/latest.json" \
    "linux-$ARCH,appimage,http://127.0.0.1:$PORT/$NEW,$WORK/feed/$NEW"
NEW_SUM=$(sha256sum "$WORK/feed/$NEW" | cut -d' ' -f1)
docker build -q -t remvanta-appimage-test -f "$ROOT/scripts/lib/appimage-test.Dockerfile" "$ROOT/scripts/lib" >/dev/null

PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
URL="http://$NAME:8080"
docker network create "$NAME" >/dev/null
docker run -d --name "$NAME" --network "$NAME" --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    -e REMVANTA_RELAY_HOST="$NAME" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
docker run -d --name "$B" --network "$NAME" -v remvanta-linux-target:/target:ro remvanta-linux-build sh -c 'mkdir -p /work && sleep infinity' >/dev/null
docker cp -q "$WORK/testowner" "$B:/work/testowner"
within 60 b curl -fsS "$URL/readyz" || fail "the server did not become ready"
owner() { b /work/testowner -state /work/owner.json "$@"; }
owner -server "$URL" -password "$PASSWORD" setup >/dev/null
owner allow view control clipboard files browse >/dev/null
owner unattended on >/dev/null
b "$AGENT" --state /work/controller server "$URL" >/dev/null 2>&1
b "$AGENT" --state /work/controller enroll "$(owner code)" "Test controller" >/dev/null 2>&1
docker exec -d "$B" sh -c "$AGENT --state /work/controller sign-in > /work/sign-in 2>&1"
within 20 b grep -q '^OPEN ' /work/sign-in || fail "no sign-in page was asked for"
owner approve "$(b sed -n 's/^OPEN //p' /work/sign-in)" >/dev/null
sleep 2

app_start() { # options for the environment
    a rm -f /work/page.txt
    docker exec -d -e DISPLAY=:7 -e LANG=C.UTF-8 -e XDG_RUNTIME_DIR=/work/run -e WEBKIT_DISABLE_COMPOSITING_MODE=1 -e APPIMAGE_EXTRACT_AND_RUN=1 \
        -e REMVANTA_STATE_DIR=/work/state -e REMVANTA_WINDOW_DUMP=/work/page.txt -e REMVANTA_UPDATE_KEY="$PUBLIC" \
        -e REMVANTA_UPDATE_FEED="http://127.0.0.1:$PORT/latest.json" "$@" "$A" sh -c "/work/app/Remvanta.AppImage >> /work/app.log 2>&1"
}
app_stop() {
    a pkill -x 'remvanta|AppRun.wrapped' || true
    sleep 2
}
on_disk() { a sha256sum /work/app/Remvanta.AppImage | cut -d' ' -f1; }
is_new() { [ "$(on_disk)" = "$NEW_SUM" ]; }
heard() { a grep -q "$1" /work/state/logs/remvanta.log; }
reach() { b timeout 60 "$AGENT" --state /work/controller connect "$DEVICE" --unattended --frames 10; }

PORT_OPEN='grep -qi ":BACC .* 0A " /proc/net/tcp /proc/net/tcp6'
# A computer with an old version that looks for nothing yet.
computer() { # old version
    docker rm -fv "$A" >/dev/null 2>&1 || true
    docker run -d --name "$A" --network "$NAME" remvanta-appimage-test sh -c '
        mkdir -p /work/run /work/state /work/app /work/feed && chmod 700 /work/run
        Xvfb :7 -screen 0 1280x800x24 -nolisten tcp >/work/xvfb.log 2>&1 &
        exec python3 -m http.server '"$PORT"' --bind 127.0.0.1 --directory /work/feed' >/dev/null
    screen_ready "$A" :7 /work/xvfb.log || fail "the virtual screen did not start"
    docker cp -q "$WORK/feed/." "$A:/work/feed/"
    docker cp -q "$WORK/old/$1.AppImage" "$A:/work/app/Remvanta.AppImage"
    a chmod -R a+rwX /work/app
    # Not before it stands as it should: a version that finds an update at once would skip the test.
    a sh -c 'echo "{\"automatic_updates\":false}" > /work/state/app.json'
}

# The old version is added to the server and takes the new one by itself.
upgrade() { # old version, "" or "direct"
    computer "$1"
    commands="{\"cmd\":\"join\",\"line\":\"$URL#$(owner code)\",\"name\":\"PC from $1 $2\",\"unattended\":true}"
    [ -z "$2" ] || commands="$commands,{\"cmd\":\"direct_password\",\"password\":\"meadow-lamp-river\"},{\"cmd\":\"direct_host\",\"enabled\":true}"
    app_start -e REMVANTA_COMMANDS="[$commands]"
    within 90 a grep -q '"device_id": *"' /work/state/identity.json || fail "version $1 was not added to the server"
    DEVICE=$(a sed -n 's/.*"device_id": *"\([0-9a-f-]*\)".*/\1/p' /work/state/identity.json)
    [ -z "$2" ] || within 30 a sh -c "$PORT_OPEN" || fail "version $1 did not open its port"
    within 60 reach || fail "version $1 could not be reached before the update"
    sleep 5
    app_stop
    a sh -c ': > /work/state/logs/remvanta.log; echo "{}" > /work/state/app.json'
    app_start
    within 300 is_new || fail "version $1 did not take the new version: $(a grep -i 99.0.0 /work/state/logs/remvanta.log | tail -3)"
    heard "version 99.0.0 works on this computer" || fail "version $1 did not try the new version first"
    within 60 heard "Remvanta 99.0.0 starting" || fail "the new version did not start by itself"
    [ "$(a sed -n 's/.*"device_id": *"\([0-9a-f-]*\)".*/\1/p' /work/state/identity.json)" = "$DEVICE" ] || fail "it is another computer after the update"
    within 90 reach || fail "after the update from $1 nobody can reach the computer"
    within 30 a grep -qF "is connected to" /work/page.txt || fail "the new window does not say that the computer is connected"
    # And once more after a start of its own, as after a restart of the computer.
    app_stop
    app_start
    within 90 reach || fail "after the update from $1 and a restart nobody can reach the computer"
    app_stop
    # Direct connections went with 0.11, and what they kept with them.
    if a test -e /work/state/direct; then fail "what direct connections kept is still there after the update from $1"; fi
    pass "version $1${2:+ with an open port} took the new version by itself, and the computer is reached as before, also after a restart"
}
# A computer that is on no server and is only reached by its address: the new version has no such way in, so the old one
# must stay, with its port open.
alone() { # old version
    computer "$1"
    app_start -e REMVANTA_COMMANDS='[{"cmd":"direct_password","password":"meadow-lamp-river"},{"cmd":"direct_host","enabled":true}]'
    within 60 a sh -c "$PORT_OPEN" || fail "version $1 did not open its port"
    sleep 3
    app_stop
    a sh -c ': > /work/state/logs/remvanta.log; echo "{}" > /work/state/app.json'
    app_start
    within 300 heard "99.0.0 does not work on this computer and is not installed" || fail "version $1 took a version with which nobody can reach the computer"
    if is_new; then fail "version $1 was replaced although the computer cannot be reached with the new one"; fi
    within 90 a sh -c "$PORT_OPEN" || fail "version $1 does not wait for callers any more"
    app_stop
    pass "version $1 on no server, reached only by its address, stays as it is"
}
# On the server, but there somebody at the computer is asked; by its address nobody is. The old version must stay until the
# switch is on, else somebody would have to walk to it.
asks() { # old version
    computer "$1"
    app_start -e REMVANTA_COMMANDS="[{\"cmd\":\"join\",\"line\":\"$URL#$(owner code)\",\"name\":\"PC that asks $1\",\"unattended\":false},{\"cmd\":\"direct_password\",\"password\":\"meadow-lamp-river\"},{\"cmd\":\"direct_host\",\"enabled\":true}]"
    within 90 a grep -q '"device_id": *"' /work/state/identity.json || fail "version $1 was not added to the server"
    within 60 a sh -c "$PORT_OPEN" || fail "version $1 did not open its port"
    sleep 3
    app_stop
    a sh -c ': > /work/state/logs/remvanta.log; echo "{}" > /work/state/app.json'
    app_start
    within 300 heard "99.0.0 does not work on this computer and is not installed" || fail "version $1 took a version with which somebody has to be at the computer"
    if is_new; then fail "version $1 was replaced although nobody could reach the computer any more"; fi
    within 90 a sh -c "$PORT_OPEN" || fail "version $1 does not wait for callers any more"
    app_stop
    pass "version $1 whose server would ask somebody, but whose address does not, stays as it is"
}
for folder in "$@"; do
    # Only the versions before 0.11 could be reached by their address.
    case "$(version_of "$folder")" in
        0.8.* | 0.9.* | 0.10.*)
            alone "$(version_of "$folder")"
            asks "$(version_of "$folder")"
            upgrade "$(version_of "$folder")" direct ;;
    esac
    upgrade "$(version_of "$folder")" ""
done
echo "all checks passed"
