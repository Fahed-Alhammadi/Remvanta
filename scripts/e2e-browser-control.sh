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
# this machine's network, from the agent that `core/build.sh` built.
# The browser runs on this machine (pnpm and Playwright's Chromium), or in a container when
# this machine has neither:
#   REMVANTA_E2E_BROWSER_IMAGE=mcr.microsoft.com/playwright:v1.66.1-noble sh scripts/e2e-browser-control.sh remvanta:test
#
# It uses port 18089 on this machine's loopback address and only containers whose names
# start with remvanta-e2e-bc. It removes those when it ends. Needs Go for the test owner.
# REMVANTA_E2E_SHOTS=<folder> keeps screenshots there.
#
# REMVANTA_E2E_PROXY=caddy (or nginx) runs the same test the way a home server is meant to
# be used from a browser: behind a reverse proxy with HTTPS, with a certificate from an
# authority of the owner's own, as a home network without a public name has. The computers
# are added with the line the server itself gives, which must name the https address, and
# trust that authority the way a PC does: through the system's own certificates. nginx is
# set up without a word about the Host header, so the server sees the proxy's name for it.
# Also uses port 18443, and the browser must run in a container.
#
# REMVANTA_E2E_OLD=<volume> takes the agent of an older version from another volume, for a test by
# hand before a release that an app from before 0.14, which has no way through the server, works
# with this server and page as it did. The other way round, this agent with a published server and
# its own page, is the older version's own copy of this script. An old agent is built with:
#   git archive --prefix=old/ v0.13.1 | tar -x -C ..
#   docker run --rm -v "$PWD/../old/core":/src/core:ro -v remvanta-e2e-old-target:/target \
#       -v remvanta-linux-cargo:/opt/cargo/registry -e CARGO_TARGET_DIR=/target -w /src/core \
#       remvanta-linux-build cargo build --locked -p remvanta-agent
set -eu

IMAGE=${1:?give the image to test, for example remvanta:test}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=scripts/lib/go.sh
. "$ROOT/scripts/lib/go.sh"
SERVER=remvanta-e2e-bc
HOSTS=remvanta-e2e-bc-hosts
BROWSER=remvanta-e2e-bc-browser
PROXY=remvanta-e2e-bc-proxy
PORT=18089
URL="http://127.0.0.1:$PORT"
BEHIND=${REMVANTA_E2E_PROXY:-}
PUBLIC_NAME=remvanta.test
PUBLIC="https://$PUBLIC_NAME:18443"
CADDY=caddy:2.11.9
NGINX=nginx:1.30.9-alpine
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
        if [ -n "$BEHIND" ]; then
            echo "---- $PROXY" >&2
            docker logs "$PROXY" 2>&1 | tail -10 | cut -c1-400 >&2 || true
        fi
    fi
    docker rm -fv "$BROWSER" "$HOSTS" "$PROXY" "$SERVER" >/dev/null 2>&1 || true
    rm -rf "${WORK:?}"
    exit "$status"
}
trap cleanup EXIT INT TERM
docker rm -fv "$BROWSER" "$HOSTS" "$PROXY" "$SERVER" >/dev/null 2>&1 || true

fail() { echo "FAIL: $*" >&2; exit 1; }

gobuild "$WORK/testowner" ./cmd/remvanta-testowner
PASSWORD="e2e-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"

echo "starting $IMAGE"
# Behind the proxy the server is told the address people use, as the README says to.
set -- -e REMVANTA_ORGANIZATION="Home Lab" -e REMVANTA_ADMIN_USERNAME=admin -e REMVANTA_ADMIN_PASSWORD="$PASSWORD"
[ -z "$BEHIND" ] || set -- "$@" -e REMVANTA_PUBLIC_URL="$PUBLIC" -e REMVANTA_TRUSTED_PROXIES=172.16.0.0/12
docker run -d --name "$SERVER" -p "127.0.0.1:$PORT:8080" \
    --security-opt no-new-privileges:true --cap-drop ALL --cap-add CHOWN --cap-add SETUID --cap-add SETGID \
    "$@" "$IMAGE" >/dev/null
set --
# Behind the proxy the hosts know its name, and trust what a PC would trust (set below).
[ -z "$BEHIND" ] || set -- --add-host "$PUBLIC_NAME:127.0.0.1" -e SSL_CERT_FILE=/work/roots.pem
# The hosts: one container on this machine's network, running as the caller so that what
# they write into the work folder can be read and removed from here.
docker run -d --name "$HOSTS" --network host --user "$(id -u):$(id -g)" -e HOME=/work "$@" \
    -v "$WORK":/work -v "${REMVANTA_E2E_OLD:-remvanta-linux-target}":/target:ro remvanta-linux-build sleep infinity >/dev/null
set --
docker exec "$HOSTS" test -x "$AGENT" || fail "the test agent is missing: run core/build.sh"
case $BEHIND in
'') ;;
nginx)
    # nginx as it behaves when nothing is said about the Host header: the server sees the
    # proxy's own name for it there. The certificate is signed by an authority made here.
    docker exec -w /work -e NAME="$PUBLIC_NAME" "$HOSTS" sh -c '
        set -eu
        openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 2 -subj "/CN=Remvanta test authority" \
            -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign" -keyout authority.key -out proxy-root.crt
        openssl req -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -subj "/CN=$NAME" -keyout proxy.key -out proxy.csr
        printf "subjectAltName=DNS:%s\nextendedKeyUsage=serverAuth\n" "$NAME" > proxy.ext
        openssl x509 -req -in proxy.csr -CA proxy-root.crt -CAkey authority.key -CAcreateserial -days 2 -extfile proxy.ext -out proxy.crt
        chmod 644 proxy.key' >/dev/null 2>&1 || fail "the test certificate could not be made"
    cat >"$WORK/nginx.conf" <<PROXYFILE
events {}
http {
    access_log off;
    map \$http_upgrade \$connection_upgrade { default upgrade; '' close; }
    server {
        listen 127.0.0.1:18443 ssl;
        server_name $PUBLIC_NAME;
        ssl_certificate /work/proxy.crt;
        ssl_certificate_key /work/proxy.key;
        location / {
            proxy_pass http://127.0.0.1:$PORT;
            proxy_http_version 1.1;
            proxy_set_header X-Forwarded-Proto \$scheme;
            proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
            proxy_set_header Upgrade \$http_upgrade;
            proxy_set_header Connection \$connection_upgrade;
            proxy_read_timeout 1h;
        }
    }
}
PROXYFILE
    docker run -d --name "$PROXY" --network host -v "$WORK":/work:ro -v "$WORK/nginx.conf":/etc/nginx/nginx.conf:ro "$NGINX" >/dev/null
    ;;
*)
    # Caddy, on this machine's loopback address only. Its certificate comes from an
    # authority it makes for itself; its data goes with the container.
    cat >"$WORK/Caddyfile" <<PROXYFILE
{
	admin off
	auto_https disable_redirects
}
$PUBLIC {
	bind 127.0.0.1
	tls internal
	reverse_proxy 127.0.0.1:$PORT
}
PROXYFILE
    docker run -d --name "$PROXY" --network host -v "$WORK/Caddyfile":/etc/caddy/Caddyfile:ro "$CADDY" >/dev/null
    ;;
esac
i=0
until curl -fsS "$URL/readyz" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -le 120 ] || fail "the server did not become ready"
    sleep 0.5
done

owner() { "$WORK/testowner" -state "$WORK/owner.json" "$@"; }
owner -server "$URL" -password "$PASSWORD" setup
owner allow view control clipboard files browse audio

# The line a computer is added with: the address and a fresh code.
line() { echo "$URL#$(owner code)"; }
if [ -n "$BEHIND" ]; then
    i=0
    until curl -fsSk --resolve "$PUBLIC_NAME:18443:127.0.0.1" "$PUBLIC/readyz" >/dev/null 2>&1; do
        i=$((i + 1))
        [ "$i" -le 60 ] || fail "the proxy did not answer"
        sleep 0.5
    done
    # What a PC would have: the system's certificates and, added to them, the authority
    # that signed the proxy's certificate.
    [ "$BEHIND" = nginx ] || docker cp "$PROXY":/data/caddy/pki/authorities/local/root.crt "$WORK/proxy-root.crt" >/dev/null
    docker exec "$HOSTS" sh -c 'cat /etc/ssl/certs/ca-certificates.crt /work/proxy-root.crt > /work/roots.pem'
    # The line is the server's own: it must name the address people use, not the one behind the proxy.
    line() { owner line; }
    case $(line) in "$PUBLIC#"*) echo "ok: behind the proxy the server gives the https address in the line for adding a computer" ;; *) fail "the line does not name $PUBLIC" ;; esac
fi

agent() { # state folder, arguments
    state=$1
    shift
    docker exec "$HOSTS" "$AGENT" --state "/work/$state" "$@"
}
# Three computers. The second one asks, as the app does, and the owner accepts it; the others are added with a code.
#   asked: its owner turned the switch off, so someone there is asked (the agent says yes).
#   den:   added and left alone. Nobody is there, and nothing ever says yes.
#   old:   runs a version from before browsers could control.
agent asked join "$(line)" "Front desk PC" --ask >"$WORK/asked.log" 2>&1 || fail "the first computer could not be added: $(tail -2 "$WORK/asked.log")"
# Behind the proxy it types the address people use.
ASKED=$URL
[ -z "$BEHIND" ] || ASKED=$PUBLIC
agent refused ask "$ASKED" "Refused PC" >"$WORK/refused.log" 2>&1 &
owner reject "Refused PC" >/dev/null || fail "the owner could not reject a computer"
if wait $!; then fail "a rejected computer was added"; fi
grep -q JOIN_REJECTED "$WORK/refused.log" || fail "a rejected computer is not told so: $(tail -2 "$WORK/refused.log")"
agent den ask "$ASKED" "Den PC" >"$WORK/den.log" 2>&1 &
CODE=$(owner accept "Den PC") || fail "the owner could not accept the second computer: $(tail -2 "$WORK/den.log")"
wait $! || fail "the second computer could not be added: $(tail -2 "$WORK/den.log")"
grep -q "code $CODE\$" "$WORK/den.log" || fail "the computer showed another code than the console ($CODE): $(grep code "$WORK/den.log")"
echo "ok: a computer that asks is added when the owner accepts it, both show the code $CODE, and a rejected one is not added"
agent old --update-version 0.2.0 join "$(line)" "Old laptop" --ask >"$WORK/old.log" 2>&1 || fail "the third computer could not be added: $(tail -2 "$WORK/old.log")"
# A program that ends while it waits goes on with the same request, as the service's helper does when someone signs in.
docker exec -d "$HOSTS" sh -c "exec $AGENT --state /work/kept ask $ASKED 'Kept PC' >/work/kept-1.log 2>&1"
i=0
until grep -q '^code ' "$WORK/kept-1.log" 2>/dev/null; do i=$((i + 1)); [ "$i" -le 60 ] || fail "the computer that is to be stopped shows no code"; sleep 0.5; done
docker exec "$HOSTS" pkill -9 -f '[s]tate /work/kept'
docker exec -d "$HOSTS" sh -c "exec $AGENT --state /work/kept host --unattended --test-pattern >/work/kept-2.log 2>&1"
CODE=$(owner accept "Kept PC") || fail "the request was gone after the program ended"
grep -q "^code $CODE\$" "$WORK/kept-1.log" || fail "the request that went on has another code"
i=0
until grep -q '"device_id": *"' "$WORK/kept/identity.json" 2>/dev/null; do i=$((i + 1)); [ "$i" -le 60 ] || fail "the program that was started again did not hear the yes: $(tail -2 "$WORK/kept-2.log" | cut -c1-300)"; sleep 0.5; done
[ ! -e "$WORK/kept/asking.json" ] || fail "the request was not forgotten once the computer was added"
docker exec "$HOSTS" pkill -f '[s]tate /work/kept'
echo "ok: a program that ended while it waited went on with the same code and was added"
printf 'from the front desk' >"$WORK/asked-clipboard.txt"
mkdir -p "$WORK/den-disk/A folder"
head -c 5000000 /dev/urandom >"$WORK/den-disk/A folder/photo.bin"
echo hello >"$WORK/den-disk/A folder/note 1.txt"
ln -s /etc/shadow "$WORK/den-disk/A folder/not yours"
# The test agent's `host` sets the switch each time it starts: on only with --unattended.
docker exec -d "$HOSTS" sh -c "exec $AGENT --state /work/asked host --approve --test-pattern --input-log /work/asked-input.log --clipboard-file /work/asked-clipboard.txt >>/work/asked.log 2>&1"
docker exec -d "$HOSTS" sh -c "exec $AGENT --state /work/den host --unattended --test-pattern --audio-tone --files-dir /work/den-received --input-log /work/den-input.log --clipboard-file /work/den-clipboard.txt >>/work/den.log 2>&1"
docker exec -d "$HOSTS" sh -c "exec $AGENT --state /work/old --update-version 0.2.0 host --approve --test-pattern --input-log /work/old-input.log >>/work/old.log 2>&1"

# The test reads these. localhost, not 127.0.0.1, as for the console's own test.
SECRET=$(sed -n 's/.*"secret": *"\([A-Z2-7=]*\)".*/\1/p' "$WORK/owner.json")
[ -n "$SECRET" ] || fail "the test owner's second step was not set up"
cat >"$WORK/env" <<VARS
REMVANTA_E2E_URL=${BEHIND:+$PUBLIC}
REMVANTA_E2E_PASSWORD=$PASSWORD
REMVANTA_E2E_TOTP=$SECRET
REMVANTA_E2E_PROXY_NAME=${BEHIND:+$PUBLIC_NAME}
REMVANTA_E2E_OLD=${REMVANTA_E2E_OLD:-}
VARS
[ -n "$BEHIND" ] || sed -i.bak "s|^REMVANTA_E2E_URL=.*|REMVANTA_E2E_URL=http://localhost:$PORT|" "$WORK/env"

if [ -n "${REMVANTA_E2E_BROWSER_IMAGE:-}" ]; then
    PNPM=$(sed -n 's/.*"packageManager": *"pnpm@\([^"]*\)".*/\1/p' "$ROOT/apps/console/package.json")
    docker volume create remvanta-pnpm-store >/dev/null
    set -- --rm --name "$BROWSER" --network host --ipc host --env-file "$WORK/env" -e PNPM="$PNPM" -e CI=1 \
        -e REMVANTA_E2E_WORK=/hosts -v "$ROOT":/src:ro -v "$WORK":/hosts:ro -v remvanta-pnpm-store:/store
    # The test also asks the server things itself, outside the browser: it needs the name too.
    [ -z "$BEHIND" ] || set -- "$@" --add-host "$PUBLIC_NAME:127.0.0.1"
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
    [ -z "$BEHIND" ] || fail "behind the proxy the browser runs in a container: set REMVANTA_E2E_BROWSER_IMAGE"
    cd "$ROOT/apps/console"
    pnpm install --frozen-lockfile >/dev/null
    set -a
    # shellcheck source=/dev/null
    . "$WORK/env"
    set +a
    REMVANTA_E2E_WORK="$WORK" REMVANTA_SCREENSHOTS=${REMVANTA_E2E_SHOTS:+1} pnpm exec playwright test e2e/control.spec.ts --trace off
fi
echo "controlling a computer from the browser${BEHIND:+, behind $BEHIND with HTTPS}${REMVANTA_E2E_OLD:+, with an older app}: passed"
