#!/bin/sh
# Smoke test of the image: starts it with only the required settings and the hardened flags
# from docker-compose.yaml, and checks what a first-time user depends on.
#
#   scripts/smoke.sh <image> [<version> [<the newest apps, as in the Dockerfile>]]
#
# With a version it also checks that the image says it is that version (for a release).
#
# It creates only containers and volumes named remvanta-smoke*, and removes them at the end.
set -eu

IMAGE="${1:?usage: scripts/smoke.sh <image> [<version>]}"
VERSION="${2:-}"
APPS="${3:-}"
NAME=remvanta-smoke
PORT=18080
PASSWORD=smoke-test-password-1234
HARDENED="--security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID"

cleanup() {
    docker rm -fv "$NAME" >/dev/null 2>&1 || true
    docker volume rm "$NAME-data" "$NAME-secrets" >/dev/null 2>&1 || true
    [ -z "$TMP" ] || rm -rf "${TMP:?}"
}
TMP=""
trap cleanup EXIT
cleanup

fail() {
    echo "FAIL: $*" >&2
    docker logs "$NAME" 2>&1 | tail -40 >&2 || true
    exit 1
}
pass() { echo "ok: $*"; }

wait_ready() {
    i=0
    until curl -fsS "http://127.0.0.1:$PORT/readyz" >/dev/null 2>&1; do
        i=$((i + 1))
        [ "$i" -le 90 ] || fail "the server did not become ready"
        [ "$(docker inspect -f '{{.State.Running}}' "$NAME" 2>/dev/null)" = "true" ] || fail "the container stopped"
        sleep 1
    done
}

login() { # login <username> <password>: prints "<http status> <body>" and saves headers
    curl -sS -o "$TMP/body" -D "$TMP/headers" -w '%{http_code}' -H 'Content-Type: application/json' \
        -d "{\"identifier\":\"$1\",\"password\":\"$2\"}" "http://127.0.0.1:$PORT/api/v1/auth/login"
}

TMP=$(mktemp -d)

# ---- 1. required settings only, hardened, a PUID that is not the image's default
# shellcheck disable=SC2086
docker run -d --name "$NAME" $HARDENED -p "127.0.0.1:$PORT:8080" -v "$NAME-data:/data" \
    -e PUID=1234 -e PGID=1234 -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
wait_ready
pass "starts with the hardened flags and becomes ready"

if [ -n "$VERSION" ]; then
    said=$(docker exec --user 1234:1234 "$NAME" remvanta version)
    [ "$said" = "$VERSION" ] || fail "the image says it is version '$said', expected '$VERSION'"
    said=$(docker inspect -f '{{index .Config.Labels "org.opencontainers.image.version"}}' "$IMAGE")
    [ "$said" = "$VERSION" ] || fail "the image is labelled as version '$said', expected '$VERSION'"
    curl -fsS "http://127.0.0.1:$PORT/api/v1/server/info" | grep -q "\"version\":\"$VERSION\"" || fail "the server does not tell apps version $VERSION"
    for app in $APPS; do
        curl -fsS "http://127.0.0.1:$PORT/api/v1/server/info" | grep -q "\"${app%%=*}\":\"${app#*=}\"" || fail "the server does not know the app $app"
    done
    pass "the image and the server say they are version $VERSION${APPS:+, and know the apps $APPS}"
fi

# Looked at from inside, as PUID, so the looking shell is not itself a root process.
users=$(docker exec --user 1234:1234 "$NAME" sh -c 'for p in /proc/[0-9]*; do awk "/^Uid:/{print \$2}" "$p/status" 2>/dev/null; done | sort -u | tr "\n" " "')
[ "$users" = "1234 " ] || fail "processes run as '$users', expected only 1234"
pass "every process runs as PUID 1234"

caps=$(docker exec --user 1234:1234 "$NAME" sh -c "sed -n 's/^CapEff:[[:space:]]*//p' /proc/1/status")
[ "$caps" = "0000000000000000" ] || fail "process 1 still has capabilities: $caps"
pass "no capabilities are left after startup"

names=$(docker exec --user 1234:1234 "$NAME" sh -c 'cat /proc/[0-9]*/comm 2>/dev/null')
for proc in postgres turnserver remvanta; do
    echo "$names" | grep -qx "$proc" || fail "$proc is not running"
done
pass "PostgreSQL, coturn and the server are running"

# Up to 0.10 the image also had guacd, which spoke RDP and VNC. Nothing of it may be left. Its
# port 4822 is 12D6; state 0A is listening.
listening=$(docker exec --user 1234:1234 "$NAME" sh -c "awk '\$4 == \"0A\" {print \$2}' /proc/net/tcp /proc/net/tcp6 2>/dev/null")
[ -n "$listening" ] || fail "could not see what listens in the container"
if echo "$listening" | grep -q ':12D6$'; then
    fail "something listens on port 4822"
fi
if docker exec --user 1234:1234 "$NAME" sh -c 'test -e /opt/guacd || command -v guacd' >/dev/null 2>&1; then
    fail "guacd is still in the image"
fi
pass "nothing of guacd is left in the image"

# The web console is part of the image and is served with the strict content policy.
page=$(curl -sS -D "$TMP/console-headers" "http://127.0.0.1:$PORT/devices")
echo "$page" | grep -q '<div id="root">' || fail "the web console is not served"
grep -qi "^content-security-policy: default-src 'self'" "$TMP/console-headers" || fail "the console has no content security policy"
asset=$(echo "$page" | sed -n 's/.*src="\(\/assets\/[^"]*\.js\)".*/\1/p' | head -1)
[ -n "$asset" ] || fail "the console page names no script"
[ "$(curl -sS -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT$asset")" = 200 ] || fail "the console script $asset is not served"
[ "$(curl -sS -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/assets/none.js")" = 404 ] || fail "a missing asset is not a 404"
pass "the web console is served, with its content policy"

# The relay: coturn's own test client allocates a relay and sends packets through it, with
# credentials made by the server from the shared secret. A wrong password must get nothing.
relay() { # relay <password or empty for the real one>: prints the test client's output
    docker exec --user 1234:1234 "$NAME" sh -c '
        set -- $(remvanta relay-credentials) "$1"
        turnutils_uclient -u "$1" -w "${3:-$2}" -y -n 5 -m 1 "$(hostname -i | cut -d" " -f1)" 2>&1' sh "${1:-}"
}
out=$(relay "") || true
echo "$out" | grep -q 'tot_recv_msgs=[1-9]' || fail "nothing came back through the relay: $out"
echo "$out" | grep -q 'Total lost packets 0 ' || fail "packets were lost in the relay: $out"
pass "the relay carries traffic for credentials the server issues"
out=$(relay wrong-password) || true
echo "$out" | grep -q 'Cannot complete Allocation' || fail "the relay accepted a wrong password: $out"
pass "the relay refuses a wrong password"

status=$(login admin "$PASSWORD")
[ "$status" = "200" ] || fail "sign-in over HTTP returned $status: $(cat "$TMP/body")"
grep -q '"status":"mfa_setup_required"' "$TMP/body" || fail "the owner was not asked to set up two-step sign-in: $(cat "$TMP/body")"
grep -i '^set-cookie:' "$TMP/headers" | grep -qi 'httponly' || fail "the session cookie is not HttpOnly"
if grep -i '^set-cookie:' "$TMP/headers" | grep -qi '; *secure'; then
    fail "the cookie is marked Secure on plain HTTP, so sign-in on a LAN would not work"
fi
pass "the owner signs in over plain HTTP and must set up two-step sign-in"

status=$(login admin wrong-password-000)
[ "$status" = "401" ] || fail "a wrong password returned $status"
pass "a wrong password is refused"

mode=$(docker exec --user 1234:1234 "$NAME" stat -c '%a %u' /data/secrets/master.key)
[ "$mode" = "600 1234" ] || fail "master.key has mode/owner '$mode', expected '600 1234'"
mode=$(docker exec --user 1234:1234 "$NAME" stat -c '%a %u' /data/secrets/turn.secret)
[ "$mode" = "600 1234" ] || fail "turn.secret has mode/owner '$mode', expected '600 1234'"
pass "generated secrets are private to the server's user"

# The server itself needs it; PostgreSQL and coturn must not have it.
for proc in postgres turnserver; do
    pid=$(docker exec --user 1234:1234 "$NAME" sh -c "for p in /proc/[0-9]*; do [ \"\$(cat \$p/comm 2>/dev/null)\" = $proc ] && echo \${p#/proc/} && break; done")
    if docker exec --user 1234 "$NAME" sh -c "tr '\\0' '\\n' </proc/$pid/environ" | grep -q '^REMVANTA_ADMIN_PASSWORD='; then
        fail "$proc has the owner's password in its environment"
    fi
done
pass "the owner's password is not passed to PostgreSQL or coturn"

# ---- 2. a restart keeps the data and ignores a changed password in the environment
docker stop -t 30 "$NAME" >/dev/null
code=$(docker inspect -f '{{.State.ExitCode}}' "$NAME")
[ "$code" = "0" ] || fail "a normal stop exited with $code"
docker rm -v "$NAME" >/dev/null
# shellcheck disable=SC2086
docker run -d --name "$NAME" $HARDENED -p "127.0.0.1:$PORT:8080" -v "$NAME-data:/data" \
    -e PUID=1234 -e PGID=1234 -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD=another-password-5678 "$IMAGE" >/dev/null
wait_ready
[ "$(login admin "$PASSWORD")" = "200" ] || fail "the owner cannot sign in after a restart"
[ "$(login admin another-password-5678)" = "401" ] || fail "a restart with a new password in the environment changed the owner's password"
pass "a clean stop exits 0, and a restart keeps the data and the owner's password"

# An owner who lost the password: a command on the server prints a link that works once.
reset_link() { # reset_link <docker exec arguments...>: prints the link's token
    docker exec "$@" >"$TMP/reset" || fail "remvanta reset-owner failed"
    sed -n 's,^/reset#,,p' "$TMP/reset"
}
use_link() { # use_link <token>: prints the http status
    curl -sS -o "$TMP/body" -w '%{http_code}' -H 'Content-Type: application/json' \
        -d "{\"token\":\"$1\",\"password\":\"a-password-after-the-reset\"}" "http://127.0.0.1:$PORT/api/v1/owner-reset"
}
first=$(reset_link "$NAME" remvanta reset-owner)
token=$(reset_link --user 1234:1234 "$NAME" remvanta reset-owner admin)
if [ -z "$first" ] || [ -z "$token" ]; then
    fail "reset-owner printed no link: $(cat "$TMP/reset")"
fi
if docker exec "$NAME" remvanta reset-owner nobody >/dev/null 2>&1; then
    fail "reset-owner made a link for someone who is no owner"
fi
[ "$(login admin "$PASSWORD")" = "200" ] || fail "the command alone changed the owner's password"
[ "$(use_link "$first")" = "400" ] || fail "a link still works after a newer one was made"
[ "$(use_link "$token")" = "204" ] || fail "the link does not work: $(cat "$TMP/body")"
[ "$(use_link "$token")" = "400" ] || fail "the link works twice"
[ "$(login admin "$PASSWORD")" = "401" ] || fail "the old password still works after the reset"
[ "$(login admin a-password-after-the-reset)" = "200" ] || fail "the owner cannot sign in with the new password: $(cat "$TMP/body")"
if docker logs "$NAME" 2>&1 | grep -qF -e "$first" -e "$token"; then
    fail "the link is in the log"
fi
pass "remvanta reset-owner, as root and as PUID, gives the owner a way back in that works once"
docker rm -fv "$NAME" >/dev/null
docker volume rm "$NAME-data" >/dev/null

# ---- 3. secrets from files
docker run --rm -v "$NAME-secrets:/s" --tmpfs /data --entrypoint sh "$IMAGE" -c \
    "printf 'fileadmin\r\n' >/s/username; printf '%s\n' '$PASSWORD' >/s/password; : >/s/empty; chmod 600 /s/*" >/dev/null
# shellcheck disable=SC2086
docker run -d --name "$NAME" $HARDENED -p "127.0.0.1:$PORT:8080" -v "$NAME-data:/data" -v "$NAME-secrets:/run/secrets:ro" \
    -e REMVANTA_ADMIN_USERNAME_FILE=/run/secrets/username -e REMVANTA_ADMIN_PASSWORD_FILE=/run/secrets/password "$IMAGE" >/dev/null
wait_ready
[ "$(login fileadmin "$PASSWORD")" = "200" ] || fail "sign-in with credentials from root-only secret files failed: $(cat "$TMP/body")"
pass "credentials are read from root-only secret files (line endings stripped)"
docker rm -fv "$NAME" >/dev/null
docker volume rm "$NAME-data" >/dev/null

expect_refused() { # expect_refused <description> <exit code> <docker run arguments...>
    what=$1
    want=$2
    shift 2
    set +e
    # shellcheck disable=SC2086
    timeout 120 docker run --name "$NAME" ${CAPS:-$HARDENED} -v "$NAME-secrets:/run/secrets:ro" "$@" "$IMAGE" >"$TMP/out" 2>&1
    got=$?
    set -e
    docker rm -fv "$NAME" >/dev/null 2>&1 || true
    [ "$got" = "$want" ] || fail "$what: exit code $got, expected $want: $(cat "$TMP/out")"
    if grep -q "$PASSWORD" "$TMP/out"; then
        fail "$what: the password was printed"
    fi
    pass "$what is refused: $(head -1 "$TMP/out")"
}
expect_refused "a variable and its _FILE together" 64 -e REMVANTA_ADMIN_PASSWORD=x -e REMVANTA_ADMIN_PASSWORD_FILE=/run/secrets/password
expect_refused "a missing secret file" 1 -e REMVANTA_ADMIN_PASSWORD_FILE=/run/secrets/nope
expect_refused "an empty secret file" 64 -e REMVANTA_ADMIN_PASSWORD_FILE=/run/secrets/empty
expect_refused "the example password" 1 -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD=change-me-to-a-long-password
CAPS="--security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETGID"
expect_refused "a missing capability" 1 -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD"

# ---- 4. backup, then restore into a server that has other data
# shellcheck disable=SC2086
docker run -d --name "$NAME" $HARDENED -p "127.0.0.1:$PORT:8080" -v "$NAME-data:/data" \
    -e PUID=1234 -e PGID=1234 -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
wait_ready
# docker exec runs as root, which may not read the data folder: the command must step down by itself.
file=$(docker exec "$NAME" remvanta backup) || fail "remvanta backup failed"
owner=$(docker exec --user 1234:1234 "$NAME" stat -c '%u:%g %a' "/data/$file")
[ "$owner" = "1234:1234 600" ] || fail "the backup file is '$owner', expected 1234:1234 600"
docker exec "$NAME" remvanta backup - >"$TMP/backup.tar" || fail "remvanta backup - failed"
tar -tf "$TMP/backup.tar" >"$TMP/list" || fail "the backup is not a tar file"
for part in manifest.json database.dump master.key signing.key turn.secret; do
    grep -q "$part" "$TMP/list" || fail "the backup has no $part"
done
pass "a backup is written as the data's owner (mode 600) and can be streamed out"
# While an update waits, the database is older than the program. The file must say so, else the
# older version refuses it.
docker exec --user 1234:1234 "$NAME" psql -h /run/remvanta -U remvanta -d remvanta -qc \
    "DELETE FROM schema_migrations WHERE version > 11" >/dev/null || fail "could not mark the database as older"
file=$(docker exec "$NAME" remvanta backup) || fail "remvanta backup failed on an older database"
for part in "$(docker exec "$NAME" remvanta backup - | tar -xOf - manifest.json)" \
    "$(docker exec --user 1234:1234 "$NAME" tar -xOf "/data/$file" manifest.json)"; do
    echo "$part" | grep -q '"schema":11[,}]' || fail "a backup of an older database says: $part"
done
pass "a backup names the schema the database has"
docker rm -fv "$NAME" >/dev/null
docker volume rm "$NAME-data" >/dev/null

# shellcheck disable=SC2086
docker run -d --name "$NAME" $HARDENED -p "127.0.0.1:$PORT:8080" -v "$NAME-data:/data" \
    -e PUID=1234 -e PGID=1234 -e REMVANTA_ADMIN_USERNAME=someone -e REMVANTA_ADMIN_PASSWORD=a-different-password-99 "$IMAGE" >/dev/null
wait_ready
[ "$(login admin "$PASSWORD")" = "401" ] || fail "the new server already knows the old owner"
if docker exec -i "$NAME" remvanta restore - <"$TMP/headers" >/dev/null 2>&1; then
    fail "a file that is not a backup was accepted for restore"
fi
docker exec -i "$NAME" remvanta restore - <"$TMP/backup.tar" >/dev/null || fail "remvanta restore failed"
[ "$(login someone a-different-password-99)" = "200" ] || fail "staging a restore changed the running server"
docker restart "$NAME" >/dev/null
sleep 2
wait_ready
[ "$(login admin "$PASSWORD")" = "200" ] || fail "the restored owner cannot sign in: $(cat "$TMP/body")"
[ "$(login someone a-different-password-99)" = "401" ] || fail "the data from before the restore is still there"
docker logs "$NAME" 2>&1 | grep -q "the restored data is in place" || fail "the log does not say the restore was applied"
docker restart "$NAME" >/dev/null
sleep 2
wait_ready
[ "$(login admin "$PASSWORD")" = "200" ] || fail "the restored owner cannot sign in after another restart"
pass "a backup restores into another server at its next start, and replaces what was there"
docker rm -fv "$NAME" >/dev/null
docker volume rm "$NAME-data" >/dev/null

# ---- relay over TLS: with a certificate in /certs the relay also answers on 5349
command -v openssl >/dev/null || fail "openssl is needed for the relay TLS check"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 1 -subj "/CN=relay.test" \
    -keyout "$TMP/privkey.pem" -out "$TMP/fullchain.pem" >/dev/null 2>&1 || fail "could not make a test certificate"
chmod 644 "$TMP/privkey.pem" "$TMP/fullchain.pem"
mkdir "$TMP/certs" && mv "$TMP/privkey.pem" "$TMP/fullchain.pem" "$TMP/certs/"
# Copied in before the start, so this also works with a Docker on another computer.
# shellcheck disable=SC2086
docker create --name "$NAME" $HARDENED -p "127.0.0.1:$PORT:8080" -v "$NAME-data:/data" \
    -e PUID=1234 -e PGID=1234 -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD" "$IMAGE" >/dev/null
docker cp "$TMP/certs" "$NAME:/certs" >/dev/null
docker start "$NAME" >/dev/null
wait_ready
docker logs "$NAME" 2>&1 | grep -q "listens with TLS on port 5349" || fail "the log does not say the relay uses TLS"
tls_relay() { # tls_relay <password or empty for the real one>
    docker exec --user 1234:1234 "$NAME" sh -c '
        set -- $(remvanta relay-credentials) "$1"
        turnutils_uclient -S -t -p 5349 -u "$1" -w "${3:-$2}" -y -n 5 -m 1 "$(hostname -i | cut -d" " -f1)" 2>&1' sh "${1:-}"
}
out=$(tls_relay "") || true
echo "$out" | grep -q 'tot_recv_msgs=[1-9]' || fail "nothing came back through the relay over TLS: $out"
pass "the relay carries traffic over TLS on port 5349"
out=$(tls_relay wrong-password) || true
echo "$out" | grep -q 'Cannot complete Allocation' || fail "the relay over TLS accepted a wrong password: $out"
pass "the relay over TLS refuses a wrong password"
shown=$(docker exec --user 1234:1234 "$NAME" sh -c 'echo | openssl s_client -connect 127.0.0.1:5349 2>/dev/null | grep -c "CN *= *relay.test"' || true)
[ "${shown:-0}" -ge 1 ] || fail "port 5349 does not show the certificate that was given"
pass "port 5349 shows the given certificate"
# A renewed certificate is read without a restart.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 1 -subj "/CN=renewed.test" \
    -keyout "$TMP/certs/privkey.pem" -out "$TMP/certs/fullchain.pem" >/dev/null 2>&1 || fail "could not make a second test certificate"
chmod 644 "$TMP/certs/privkey.pem" "$TMP/certs/fullchain.pem"
sleep 1
docker cp "$TMP/certs/." "$NAME:/certs/" >/dev/null
i=0
until [ "$(docker exec --user 1234:1234 "$NAME" sh -c 'echo | openssl s_client -connect 127.0.0.1:5349 2>/dev/null | grep -c "CN *= *renewed.test"' || true)" -ge 1 ]; do
    i=$((i + 1))
    [ "$i" -le 15 ] || fail "the relay still shows the old certificate"
    sleep 1
done
pass "a renewed certificate is used without a restart"
docker rm -fv "$NAME" >/dev/null
docker volume rm "$NAME-data" >/dev/null

echo "smoke test passed"
